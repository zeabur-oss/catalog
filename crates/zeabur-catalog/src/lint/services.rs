//! The rendered objects read as the services that `templates/<id>.json` publishes: each
//! Deployment, StatefulSet and database is a service, each Service selects one of them and reaches
//! a container port by a named port, and each route host reaches a Service.

use zeabur_catalog_engine::services::Derived;

use super::Found;

/// Adds each problem of `derived` that the safety rules did not add first.
pub(super) fn check(derived: &Derived, found: &mut Found) {
    for problem in &derived.problems {
        if !found.0.contains(problem) {
            found.0.push(problem.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use zeabur_catalog_engine::services::derive;
    use zeabur_catalog_format::common::PodSecurity;
    use zeabur_catalog_format::problem::LintRule;
    use zeabur_catalog_format::template::{Port, Service};

    use super::super::tests::{SAFE, assert_breaks, docs, replace, template};

    /// The services that the objects of `manifest` give.
    fn services(manifest: &str) -> Vec<Service> {
        derive(&docs(manifest)).services
    }

    /// The rules the objects of `manifest` break of all the lint rules.
    fn rules(manifest: &str) -> Vec<LintRule> {
        let template = template(&[], &[]);
        let subject = super::super::tests::subject(&template);
        super::super::lint(&subject, &docs(manifest))
            .into_iter()
            .map(|p| p.rule)
            .collect()
    }

    /// A Service named `name` that selects `selector` with the ports `ports`.
    fn service(name: &str, selector: &str, ports: &str) -> String {
        format!(
            "---\napiVersion: v1\nkind: Service\nmetadata: {{name: {name}}}\n\
             spec: {{selector: {selector}, ports: {ports}}}\n"
        )
    }

    /// [`SAFE`] with the container port `http`, 8080.
    fn app() -> String {
        replace(
            SAFE,
            "          readinessProbe",
            "          ports: [{name: http, containerPort: 8080}]\n          readinessProbe",
        )
    }

    #[test]
    fn a_workload_is_a_service_with_the_ports_of_the_services_that_select_it() {
        let manifest = app()
            + &service(
                "app",
                "{app: app}",
                "[{name: http, port: 80, targetPort: http}]",
            );
        assert_eq!(rules(&manifest), []);
        let [app] = services(&manifest).try_into().unwrap();
        assert_eq!(app.name, "app");
        assert_eq!(app.pod_security, PodSecurity::Restricted);
        assert_eq!(
            app.ports,
            [Port {
                name: "http".to_owned(),
                port: 80
            }]
        );
        assert_eq!(app.resources.requests.cpu, "10m");
        assert_eq!(app.resources.limits.memory, "32Mi");
        assert_eq!(app.domains, Vec::<String>::new());
    }

    #[test]
    fn a_service_that_selects_no_workload_breaks_a_rule() {
        let manifest = app() + &service("web", "{app: web}", "[{name: http, port: 80}]");
        assert_breaks!(rules(&manifest), LintRule::UnselectedService);
        assert_eq!(services(&manifest)[0].ports, []);
    }

    #[test]
    fn a_service_port_has_a_name_and_reaches_a_container_port() {
        let unnamed = app() + &service("app", "{app: app}", "[{port: 80, targetPort: http}]");
        assert_breaks!(rules(&unnamed), LintRule::UnnamedPort { port: 80 });
        let unrouted = app()
            + &service(
                "app",
                "{app: app}",
                "[{name: web, port: 80, targetPort: web}]",
            );
        assert_breaks!(rules(&unrouted), LintRule::UnroutedPort { port } if port == "web");
        let by_number = app() + &service("app", "{app: app}", "[{name: http, port: 8080}]");
        assert_eq!(rules(&by_number), []);
    }

    #[test]
    fn a_pod_with_two_containers_is_their_sum() {
        let sidecar = replace(
            &app(),
            "      containers:\n",
            "      containers:
        - name: sidecar
          image: example.test/sidecar@sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
          securityContext:
            allowPrivilegeEscalation: false
            capabilities: {drop: [ALL]}
          resources:
            requests: {cpu: 5m, memory: 8Mi}
            limits: {cpu: 1, memory: 32Mi}
          readinessProbe: {tcpSocket: {port: 9090}}
          livenessProbe: {tcpSocket: {port: 9090}}
",
        );
        let [app] = services(&sidecar).try_into().unwrap();
        assert_eq!(app.resources.requests.cpu, "15m");
        assert_eq!(app.resources.requests.memory, "24Mi");
        assert_eq!(app.resources.limits.cpu, "1100m");
        assert_eq!(app.resources.limits.memory, "64Mi");
        let unbounded = replace(&sidecar, "            limits: {cpu: 1, memory: 32Mi}\n", "");
        assert_breaks!(
            rules(&unbounded),
            LintRule::PositiveResource { resource } if resource == "limits.cpu"
        );
        assert_eq!(services(&unbounded), []);
    }

    #[test]
    fn a_native_sidecar_counts_and_a_run_once_init_container_does_not() {
        let init = |name: &str, restart: &str| {
            format!(
                "        - name: {name}
          image: example.test/setup@sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
{restart}          securityContext:
            allowPrivilegeEscalation: false
            capabilities: {{drop: [ALL]}}
          resources:
            requests: {{cpu: 5m, memory: 8Mi}}
            limits: {{cpu: 1, memory: 32Mi}}
"
            )
        };
        let manifest = replace(
            &app(),
            "      containers:\n",
            &format!(
                "      initContainers:\n{}{}      containers:\n",
                init("migrate", ""),
                init("setup", "          restartPolicy: Always\n")
            ),
        );
        let [app] = services(&manifest).try_into().unwrap();
        assert_eq!(app.resources.requests.cpu, "15m");
        assert_eq!(app.resources.requests.memory, "24Mi");
        assert_eq!(app.resources.limits.cpu, "1100m");
        assert_eq!(app.resources.limits.memory, "64Mi");
    }

    #[test]
    fn a_route_host_is_a_domain_of_the_workload_behind_its_service() {
        let ingress = |backend: &str| {
            format!(
                "---\napiVersion: networking.k8s.io/v1\nkind: Ingress\nmetadata: {{name: app}}\n\
                 spec:\n  rules:\n    - host: app.example.test\n      http:\n        paths:\n          \
                 - {{path: /, pathType: Prefix, backend: {{service: {{name: {backend}, port: {{name: http}}}}}}}}\n"
            )
        };
        let base = app()
            + &service(
                "app",
                "{app: app}",
                "[{name: http, port: 80, targetPort: http}]",
            );
        let routed = base.clone() + &ingress("app");
        assert_eq!(services(&routed)[0].domains, ["app.example.test"]);
        let unrouted = base + &ingress("web");
        assert_breaks!(
            derive(&docs(&unrouted)).problems.into_iter().map(|p| p.rule).collect::<Vec<_>>(),
            LintRule::UnroutedHost { host } if host == "app.example.test"
        );
    }

    #[test]
    fn two_workloads_of_one_name_break_a_rule() {
        let twice = format!(
            "{SAFE}---\n{}",
            replace(SAFE, "kind: Deployment", "kind: StatefulSet")
        );
        assert_breaks!(rules(&twice), LintRule::DuplicateService { name } if name == "app");
    }

    #[test]
    fn a_pod_that_needs_baseline_is_a_baseline_service() {
        let root = replace(SAFE, "runAsNonRoot: true", "runAsNonRoot: false");
        assert_eq!(services(&root)[0].pod_security, PodSecurity::Baseline);
        let host = replace(
            SAFE,
            "automountServiceAccountToken: false",
            "automountServiceAccountToken: false\n      hostNetwork: true",
        );
        assert_eq!(services(&host)[0].pod_security, PodSecurity::Privileged);
    }

    #[test]
    fn a_mysql_service_is_its_mysqld_container() {
        let manifest = "apiVersion: moco.cybozu.com/v1beta2
kind: MySQLCluster
metadata: {name: db}
spec:
  podTemplate:
    spec:
      containers:
        - name: mysqld
          resources:
            requests: {cpu: 100m, memory: 256Mi}
            limits: {cpu: \"1\", memory: 1Gi}
";
        let [db] = services(manifest).try_into().unwrap();
        assert_eq!(db.name, "db");
        assert_eq!(
            db.ports,
            [Port {
                name: "mysql".to_owned(),
                port: 3306
            }]
        );
        assert_eq!(db.resources.limits.cpu, "1");
        assert_eq!(db.resources.limits.memory, "1Gi");
    }
}
