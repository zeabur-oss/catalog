#![expect(
    clippy::manual_assert_eq,
    reason = "Never print settings or Secret data on failure"
)]

use zeabur_catalog_format::component::HelmRelease;

use super::*;
use crate::objects::CATALOG_VERSION;

const ID: &str = "metrics-server";

fn released() -> Snapshot {
    let mut old = snapshot();
    old.index.catalog.version = "0.8.0".into();
    let mut file: ComponentFile =
        serde_json::from_str(include_str!("../../../tests/v0.8.0/metrics-server.json")).unwrap();
    file.declaration.health.clear();
    old.components.insert(ID.into(), file);
    old
}

fn chart(snapshot: &mut Snapshot) -> &mut HelmRelease {
    snapshot
        .components
        .get_mut(ID)
        .unwrap()
        .declaration
        .releases
        .iter_mut()
        .find_map(|r| match r {
            Release::Helm(chart) => Some(chart),
            Release::Inline(_) | Release::Manifest(_) | Release::Unknown => None,
        })
        .unwrap()
}

fn upgrade(next: &Snapshot, cluster: &FakeCluster) -> Result<Plan, PlanError> {
    plan_in(
        next,
        &Manifests::new(),
        cluster,
        Action::Install,
        ID,
        &Values::new(),
        &[],
    )
}

fn installed(old: &Snapshot, layer: &Value) -> FakeCluster {
    let cluster = k3s_serving(
        true,
        vec![
            served(
                "networking.k8s.io",
                "v1",
                "networkpolicies",
                "NetworkPolicy",
                true,
            ),
            served(
                "",
                "v1",
                "persistentvolumeclaims",
                "PersistentVolumeClaim",
                true,
            ),
            served("", "v1", "persistentvolumes", "PersistentVolume", false),
        ],
    );
    let given = serde_json::from_value(json!({(ID): {"releases": {(ID): layer}}})).unwrap();
    let first = plan_in(
        old,
        &Manifests::new(),
        &cluster,
        Action::Install,
        ID,
        &given,
        &[],
    )
    .unwrap();
    assert!(first.missing.is_none());
    write(&cluster, &first, &[ID]);
    cluster
}

#[test]
fn a_new_default_keeps_the_override_and_a_live_edit() {
    let mut next = released();
    let cluster = installed(&next, &json!({"resources":{"requests":{"cpu":"20m"}}}));
    let configs = erase::<HelmChartConfig>();
    let config = || cluster.object(&configs, Some(CHART_NAMESPACE), ID).unwrap();
    let mut edited = config();
    edited.data["spec"]["values"]["resources"]["limits"]["memory"] = json!("192Mi");
    let before = cluster.put(&configs, edited);
    let charts = erase::<HelmChart>();
    let live = || cluster.object(&charts, Some(CHART_NAMESPACE), ID).unwrap();
    let old = live().metadata;
    assert_eq!(old.annotations.unwrap()[CATALOG_VERSION], "0.8.0");
    next.index.catalog.version = "0.8.1".into();
    chart(&mut next).values["resources"]["requests"] = json!({"cpu":"30m","memory":"48Mi"});
    let change = upgrade(&next, &cluster).unwrap();
    assert_eq!(release_progress(&change, ID, ID), Progress::Pending);
    assert!(change.settings.iter().any(|s| s.release == ID
        && Some(&s.layer) == before.data["spec"]["values"].as_object()
        && !s.write));
    write(&cluster, &change, &[ID]);
    assert!(config() == before);
    let current: HelmChart = parse(&live()).unwrap();
    assert_eq!(current.metadata.uid, old.uid);
    assert_eq!(current.metadata.labels, old.labels);
    let mut effective =
        serde_saphyr::from_str(current.spec.values_content.as_deref().unwrap()).unwrap();
    zeabur_catalog_format::values::merge(
        &mut effective,
        parse::<HelmChartConfig>(&config())
            .unwrap()
            .spec
            .values
            .unwrap(),
    );
    assert!(
        effective["resources"]
            == json!({"requests":{"cpu":"20m","memory":"48Mi"},"limits":{"memory":"192Mi"}})
    );
    let again = upgrade(&next, &cluster).unwrap();
    assert!(again.done);
    assert_eq!(
        ready(apply_next(&cluster, &again)).unwrap(),
        crate::apply::Applied::default()
    );
}

#[test]
fn a_kept_list_must_still_address_the_named_item() {
    let mut next = released();
    let saved =
        json!({"extraEnv":[{"name":"MODE","value":"custom"},{"name":"LOG","value":"info"}]});
    let cluster = installed(&next, &saved);
    next.index.catalog.version = "0.8.1".into();
    chart(&mut next).values.insert(
        "extraEnv".into(),
        json!([{"name":"LOG","value":"info"},{"name":"MODE","value":"default"}]),
    );
    next.components.get_mut(ID).unwrap().declaration.inputs = serde_json::from_value(json!([{
        "name":"mode","description":"Mode","schema":{"type":"string"},
        "patches":[{"release":ID,"patch":[{"op":"replace","path":"/extraEnv/1/value","value":"$value"}]}]
    }])).unwrap();
    let declaration = &next.components[ID].declaration;
    let input = &declaration.inputs[0];
    let base = &declaration.release(ID).unwrap().helm().unwrap().values;
    let mut layer = saved.as_object().unwrap().clone();
    let value = input.schema.parse("new").unwrap();
    assert!(
        zeabur_catalog_format::values::set_input(&mut layer, base, input, Some(&value)).is_err()
    );
    assert!(saved.as_object() == Some(&layer));
    assert!(
        matches!(upgrade(&next, &cluster), Err(PlanError::Refused(Refusal::Broken { component, message })) if component == ID && message.contains("extraEnv/1/value"))
    );
    // A new layer can still read a generated value from the kept one.
    next.components.get_mut(ID).unwrap().declaration.inputs[0].generate = Some(Generate::ClusterIp);
    let given = serde_json::from_value(json!({(ID):{"releases":{(ID):{}}}})).unwrap();
    let plan = plan_in(
        &next,
        &Manifests::new(),
        &cluster,
        Action::Install,
        ID,
        &given,
        &[],
    );
    assert!(
        matches!(plan, Err(PlanError::Refused(Refusal::Broken { component, message })) if component == ID && message.contains("extraEnv/1/value"))
    );
    assert_eq!(cluster.writes(), []);
}

#[test]
fn an_upgrade_cannot_move_a_release_or_replace_its_executor() {
    let mut next = released();
    let cluster = installed(&next, &json!({"replicas":2}));
    next.index.catalog.version = "0.8.1".into();
    let mut renamed = next.clone();
    chart(&mut renamed).release_name = Some("replacement".into());
    let mut moved = next.clone();
    chart(&mut moved).namespace = "other".into();
    let mut inline = next;
    let releases = &mut inline.components.get_mut(ID).unwrap().declaration.releases;
    releases.pop();
    releases.push(Release::Inline(InlineRelease {
        name: ID.into(),
        namespace: CHART_NAMESPACE.into(),
        kube_version: None,
        manifests: "apiVersion: v1\nkind: Secret\nmetadata: {name: replacement}".into(),
    }));
    for next in [renamed, moved, inline] {
        assert!(
            matches!(upgrade(&next, &cluster), Err(PlanError::ChartChanged { component, .. }) if component == ID)
        );
        assert_eq!(cluster.writes(), []);
    }
}

#[test]
fn an_explicit_owner_supersedes_an_old_apply() {
    let mut next = released();
    let cluster = installed(&next, &json!({"replicas":2}));
    next.index.catalog.version = "0.8.1".into();
    let configs = erase::<HelmChartConfig>();
    let mut config = cluster.object(&configs, Some(CHART_NAMESPACE), ID).unwrap();
    config.metadata.labels = Some([(MANAGED_BY.into(), "elsewhere".into())].into());
    config.metadata.managed_fields = Some(vec![ManagedFieldsEntry {
        manager: Some(FIELD_MANAGER.into()),
        operation: Some("Apply".into()),
        ..ManagedFieldsEntry::default()
    }]);
    cluster.put(&configs, config);
    assert!(matches!(
        upgrade(&next, &cluster),
        Err(PlanError::Foreign { .. })
    ));
    assert_eq!(cluster.writes(), []);
}

#[test]
fn removal_keeps_declared_volumes_and_the_other_owners_object() {
    let mut old = released();
    old.components.get_mut(ID).unwrap().declaration.releases.push(Release::Inline(InlineRelease {
        name: "storage".into(), namespace: CHART_NAMESPACE.into(), kube_version: None,
        manifests: "apiVersion: v1\nkind: PersistentVolume\nmetadata: {name: disk}\n---\napiVersion: v1\nkind: PersistentVolumeClaim\nmetadata: {name: data}\n---\napiVersion: v1\nkind: Secret\nmetadata: {name: external}".into(),
    }));
    let cluster = installed(&old, &json!({"replicas":2}));
    let secrets = erase::<Secret>();
    let mut other = cluster
        .object(&secrets, Some(CHART_NAMESPACE), "external")
        .unwrap();
    other
        .metadata
        .labels
        .as_mut()
        .unwrap()
        .insert(COMPONENT.into(), "other".into());
    cluster.put(&secrets, other);
    let plan = plan_in(
        &old,
        &Manifests::new(),
        &cluster,
        Action::Remove,
        ID,
        &Values::new(),
        &[],
    )
    .unwrap();
    assert!(
        plan.leftovers
            .iter()
            .any(|name| name == "persistentvolumes/disk")
    );
    assert!(
        plan.leftovers
            .iter()
            .any(|name| name == "persistentvolumeclaims/data")
    );
    let mut deletes = plan
        .steps
        .iter()
        .flat_map(|s| &s.writes)
        .filter(|w| matches!(w.op, Op::Delete(Some(_))));
    assert!(deletes.clone().any(|w| kind(&w.object) == HelmChart::KIND));
    assert!(!deletes.any(|w| matches!(
        kind(&w.object),
        "PersistentVolume" | "PersistentVolumeClaim" | "Secret"
    )));
}

#[test]
fn a_dragonfly_upgrade_keeps_the_instance_and_its_password() {
    use zeabur_catalog_format::template::Published;

    use crate::template::{INSTANCE_LABEL, Options, generated_secrets, render};

    const TEMPLATE: &str = include_str!("../../../tests/v0.8.0/dragonfly.yaml");
    const MANIFEST: &str = include_str!("../../../tests/v0.8.0/manifests.yaml");
    let old: Published = serde_saphyr::from_str(TEMPLATE).unwrap();
    let cluster = k3s(true);
    let databases = api_resource(&served(
        "dragonflydb.io",
        "v1alpha1",
        "dragonflies",
        "Dragonfly",
        true,
    ));
    let secrets = erase::<Secret>();
    let install = |name: &str, byte| {
        let inputs = serde_json::from_value(json!({"name":name,"maxMemory":"512mb"})).unwrap();
        let options = Options {
            namespace: "shop",
            inputs: &inputs,
        };
        let objects = render("dragonfly", &old, MANIFEST, &options).unwrap();
        let generated = generated_secrets("dragonfly", &old, MANIFEST, &options, &mut |b| {
            b.fill(byte);
            Ok(())
        })
        .unwrap();
        for db in objects {
            cluster.put(&databases, object(db));
        }
        for secret in generated {
            cluster.put(&secrets, crate::steps::dynamic(&secret).unwrap());
        }
        inputs
    };
    let inputs = install("cache", 1);
    install("queue", 2);
    let database = |name| cluster.object(&databases, Some("shop"), name).unwrap();
    let secret = |name| cluster.object(&secrets, Some("shop"), name).unwrap();
    let cache = database("cache");
    let queue = database("queue");
    let auth = secret("cache-auth");
    let other_auth = secret("queue-auth");
    assert!(auth.data["data"]["password"].is_string() && auth.data != other_auth.data);
    assert!(cache.data["spec"]["env"][1]["value"] == "512mb");

    let options = Options {
        namespace: "shop",
        inputs: &inputs,
    };
    let manifest = MANIFEST
        .replace(
            "  - name: MAX_MEMORY",
            "  - name: LOG_LEVEL\n    value: info\n  - name: MAX_MEMORY",
        )
        .replace("256mb", "384mb");
    let stale = render("dragonfly", &old, &manifest, &options);
    assert!(
        matches!(stale, Err(crate::template::RenderError::Broken { detail, .. }) if detail.contains("/spec/env/1/value"))
    );

    let next: Published = serde_saphyr::from_str(
        &TEMPLATE
            .replace("/env/1/", "/env/2/")
            .replace("256mb", "384mb"),
    )
    .unwrap();
    let upgrade = || render("dragonfly", &next, &manifest, &options).unwrap();
    for db in upgrade() {
        assert!(db["kind"] == "Dragonfly" && db["metadata"]["labels"][INSTANCE_LABEL] == "cache");
        cluster.put(&databases, object(db));
    }
    let after = database("cache");
    assert_eq!(after.metadata.uid, cache.metadata.uid);
    assert!(
        after.data["spec"]["authentication"]["passwordFromSecret"]
            == json!({"name":"cache-auth","key":"password"})
    );
    assert!(after.data["spec"]["env"][1] == json!({"name":"LOG_LEVEL","value":"info"}));
    assert!(after.data["spec"]["env"][2] == json!({"name":"MAX_MEMORY","value":"512mb"}));
    assert!(secret("cache-auth") == auth && secret("queue-auth") == other_auth);
    assert!(database("queue") == queue);
    assert!(
        upgrade()
            .into_iter()
            .all(|db| object(db).data == after.data)
    );
}

#[test]
fn upgrading_searxng_from_v0_8_0_keeps_its_signing_key() {
    use zeabur_catalog_format::TemplateDir;
    use zeabur_catalog_format::template::Published;

    use crate::template::{Options, generated_secrets, publish, render};

    const ID: &str = "searxng";
    const OLD: &str = include_str!("../../../tests/v0.8.0/searxng-manifests.yaml");
    let old: Published =
        serde_saphyr::from_str(include_str!("../../../tests/v0.8.0/searxng.yaml")).unwrap();
    let values =
        serde_json::from_value(json!({"domain":"search.example.com","clusterIssuer":"issuer"}))
            .unwrap();
    let options = Options {
        namespace: "shop",
        inputs: &values,
    };
    let cluster = k3s(true);
    let secrets = erase::<Secret>();
    let deployments = erase::<Deployment>();
    let deploy = |app: &Published, manifests: &str| {
        let objects = render(ID, app, manifests, &options).unwrap();
        let deployment = objects
            .into_iter()
            .find(|o| o["kind"] == "Deployment")
            .unwrap();
        cluster.put(&deployments, object(deployment))
    };
    let secret = || {
        cluster
            .object(&secrets, Some("shop"), "app-secrets")
            .unwrap()
    };
    for generated in generated_secrets(ID, &old, OLD, &options, &mut fixed_bytes).unwrap() {
        cluster.put(&secrets, crate::steps::dynamic(&generated).unwrap());
    }
    let before = deploy(&old, OLD);
    let auth = secret();
    assert!(auth.data["data"]["signing-key"].is_string());

    let dir = TemplateDir {
        template: serde_saphyr::from_str(include_str!(
            "../../../../../templates/searxng/template.yaml"
        ))
        .unwrap(),
        manifests: include_str!("../../../../../templates/searxng/manifests.yaml").into(),
    };
    let current = publish(ID, &dir).unwrap();
    let after = deploy(&current, &dir.manifests);
    assert_eq!(after.metadata.uid, before.metadata.uid);
    let env = after.data["spec"]["template"]["spec"]["containers"][0]["env"]
        .as_array()
        .unwrap();
    let key = env.iter().find(|v| v["name"] == "SEARXNG_SECRET").unwrap();
    assert!(key["valueFrom"]["secretKeyRef"] == json!({"name":"app-secrets","key":"signing-key"}));
    assert!(secret() == auth);
}
