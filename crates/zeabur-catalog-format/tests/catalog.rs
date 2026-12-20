//! Reads the catalog of this checkout strictly.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::Path;

    use zeabur_catalog_format::check::StrictProblem;
    use zeabur_catalog_format::common::Distribution;
    use zeabur_catalog_format::component::{Release, default_accounts};
    use zeabur_catalog_format::order::install_order;
    use zeabur_catalog_format::problem::{FieldPath, ProblemKind};
    use zeabur_catalog_format::{Catalog, Component, Contributions, check, values};

    fn catalog() -> Catalog {
        Catalog::read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")).unwrap()
    }

    #[test]
    fn every_component_and_template_reads() {
        let catalog = catalog();
        assert!(catalog.components.contains_key("cert-manager"));
        assert!(catalog.templates.values().all(|t| !t.manifests.is_empty()));
    }

    #[test]
    fn every_component_has_an_install_order_and_values() {
        let catalog = catalog();
        let components: &BTreeMap<_, _> = &catalog.components;
        for (id, component) in components {
            let order = install_order(components, id).unwrap().unwrap();
            assert_eq!(order.last(), Some(id), "{id}");
            let contributed = Contributions::before(components, &order, id);
            for release in component.releases.iter().filter_map(|r| r.helm()) {
                let values = values::release_values(release, contributed.to(id, &release.name));
                assert!(
                    release.values.keys().all(|k| values.contains_key(k)),
                    "{id}/{}",
                    release.name
                );
            }
        }
    }

    /// The CRD files that Helm creates once from `crds/` are applied again by a manifest release
    /// at the chart's version, so an update of the chart updates them.
    #[test]
    fn the_crds_of_a_chart_follow_its_version() {
        // Component, CRD release, chart release and the tag prefix of the CRD version.
        // Trivy Operator's CRDs come from the operator's tag, which its image carries.
        let cases = [
            ("traefik", "traefik-crds", "traefik", "v"),
            ("k8up", "k8up-crds", "k8up", "k8up-"),
            (
                "percona-mongodb",
                "psmdb-operator-crds",
                "psmdb-operator",
                "psmdb-operator-",
            ),
        ];
        let catalog = catalog();
        let release = |id: &str, name: &str| {
            catalog.components[id]
                .releases
                .iter()
                .find(|r| r.name() == Some(name))
                .unwrap_or_else(|| panic!("{id} has no release {name}"))
        };
        for (id, crds, chart, prefix) in cases {
            let (Release::Manifest(crds), Release::Helm(chart)) =
                (release(id, crds), release(id, chart))
            else {
                panic!("{id}: wrong release types");
            };
            assert_eq!(crds.version, format!("{prefix}{}", chart.version), "{id}");
            assert!(crds.urls.iter().all(|u| u.contains("{version}")), "{id}");
            assert_eq!(crds.urls.len(), crds.url_digests.len(), "{id}");
        }

        let (Release::Manifest(crds), Release::Helm(chart)) = (
            release("trivy-operator", "trivy-operator-crds"),
            release("trivy-operator", "trivy-operator"),
        ) else {
            panic!("trivy-operator: wrong release types");
        };
        let tag = chart.values["image"]["tag"].as_str().unwrap();
        assert_eq!(crds.version, format!("v{}", tag.split('@').next().unwrap()));
    }

    #[test]
    fn a_default_account_reads_as_yaml() {
        #[derive(serde::Deserialize, Debug, PartialEq)]
        #[serde(rename_all = "camelCase")]
        struct Account {
            kind: String,
            metadata: Metadata,
            automount_service_account_token: bool,
        }
        #[derive(serde::Deserialize, Debug, PartialEq)]
        struct Metadata {
            name: String,
            namespace: String,
        }
        let catalog = catalog();
        let accounts = default_accounts(&catalog.components["cert-manager"]);
        let Some(Release::Inline(release)) = accounts.first() else {
            panic!("cert-manager has no default account");
        };
        let account: Account = serde_saphyr::from_str(&release.manifests).unwrap();
        assert_eq!(
            account,
            Account {
                kind: "ServiceAccount".to_owned(),
                metadata: Metadata {
                    name: "default".to_owned(),
                    namespace: release.namespace.clone(),
                },
                automount_service_account_token: false,
            }
        );
    }

    /// The Velero chart's version and its `appVersion`, from the chart's `Chart.yaml`. The chart
    /// writes the CRDs of its `appVersion`, so the server image must be that release.
    const VELERO_CHART: (&str, &str) = ("12.2.6", "1.18.2");

    /// A chart or image update that splits the server from the chart's CRDs fails here; update
    /// [`VELERO_CHART`] from the new chart's `Chart.yaml`.
    #[test]
    fn the_velero_image_is_the_app_version_of_its_chart() {
        let catalog = catalog();
        let chart = catalog.components["velero"]
            .releases
            .iter()
            .find_map(Release::helm)
            .unwrap();
        let tag = chart.values["image"]["tag"].as_str().unwrap();
        let (chart_version, app_version) = VELERO_CHART;
        assert_eq!(chart.version, chart_version);
        assert_eq!(
            tag.split_once('@').map(|(tag, _)| tag),
            Some(&*format!("v{app_version}"))
        );
    }

    fn traefik() -> String {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../components/traefik/component.yaml");
        std::fs::read_to_string(path).unwrap()
    }

    /// Where strict reading finds each problem of `text`, and what.
    fn strict_problems(text: &str) -> Vec<(FieldPath, ProblemKind)> {
        check::from_yaml::<Component>(Path::new("component.yaml"), text)
            .unwrap_err()
            .into_iter()
            .map(|p| (p.at, p.kind))
            .collect()
    }

    fn found(at: FieldPath, kind: StrictProblem) -> (FieldPath, ProblemKind) {
        (at, kind.into())
    }

    #[test]
    fn the_check_names_an_unknown_field_by_its_path() {
        let text = traefik().replace("    condition: Accepted", "    conditon: Accepted");
        let at = FieldPath::root().key("health").index(1).key("conditon");
        assert!(strict_problems(&text).contains(&found(at, StrictProblem::UnknownField)));
    }

    #[test]
    fn the_check_sees_unknown_fields_inside_a_release() {
        let text = traefik().replace(
            "    chart: oci://",
            "    chartVersion: 1\n    chart: oci://",
        );
        let at = FieldPath::root()
            .key("releases")
            .index(2)
            .key("chartVersion");
        let problems = strict_problems(&text);
        assert!(
            problems.contains(&found(at, StrictProblem::UnknownField)),
            "{problems:?}"
        );
    }

    #[test]
    fn the_check_sees_unknown_fields_inside_a_manifest_and_an_inline_release() {
        let manifest =
            traefik().replace("    type: manifest\n", "    type: manifest\n    bogus: 1\n");
        let at = FieldPath::root().key("releases").index(0).key("bogus");
        assert!(strict_problems(&manifest).contains(&found(at, StrictProblem::UnknownField)));

        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../components/cert-manager/component.yaml");
        let text = std::fs::read_to_string(path).unwrap();
        let inline = text.replace("    type: inline\n", "    type: inline\n    bogus: 1\n");
        let at = FieldPath::root().key("releases").index(1).key("bogus");
        let problems = strict_problems(&inline);
        assert!(
            problems.contains(&found(at, StrictProblem::UnknownField)),
            "{problems:?}"
        );
    }

    #[test]
    fn the_check_refuses_an_unknown_value() {
        let text = traefik().replace(
            "distributions: [k3s, rke2, kubesolo]",
            "distributions: [k3s, k0s]",
        );
        let at = FieldPath::root().key("distributions").index(1);
        assert!(strict_problems(&text).contains(&found(at, StrictProblem::UnknownValue)));
    }

    #[test]
    fn a_reader_ignores_what_it_does_not_know() {
        let text = traefik().replace(
            "distributions: [k3s, rke2, kubesolo]",
            "distributions: [k3s, k0s]",
        ) + "\nnewField: 1\n";
        let read: Component = serde_saphyr::from_str(&text).unwrap();
        assert_eq!(
            read.distributions,
            [Distribution::K3s, Distribution::Unknown]
        );
        assert!(read.known());

        let text = traefik().replace("type: helm", "type: kustomize");
        let read: Component = serde_saphyr::from_str(&text).unwrap();
        assert!(
            !read.known(),
            "a component with an unknown release type is not offered"
        );
    }
}
