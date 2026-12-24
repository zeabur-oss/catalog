//! The services of a template, read from the objects of its manifests [template-format].
//!
//! A service is each Deployment and StatefulSet, in the order of the objects, then each database
//! of an operator that the catalog ships. Its ports are the ports of the Services that select its
//! pods, its requests and limits are the sum of its containers and native sidecars, and its Pod
//! Security level is the most restrictive level its pods meet. Each host of an Ingress or an
//! `HTTPRoute` routes to a service.
//!
//! [template-format]: https://github.com/zeabur-oss/catalog/blob/main/docs/reference/template-format.mdx

use std::collections::{BTreeMap, BTreeSet};

use k8s_openapi::api::core::v1::{Container, PodTemplateSpec, ResourceRequirements, Service};
use k8s_openapi::api::networking::v1::{Ingress, ServiceBackendPort};
use k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use serde::Deserialize;
#[expect(
    clippy::disallowed_types,
    reason = "a template renders objects of any kind, custom resources included"
)]
use serde_json::Value;
use zeabur_catalog_format::common::PodSecurity;
use zeabur_catalog_format::problem::{LintProblem, LintRule};
use zeabur_catalog_format::template::{
    CpuMemory, Port, Service as TemplateService, ServiceResources,
};

use crate::pod_security;
use crate::quantity::Quantity;

/// The kinds whose pods are a service.
const WORKLOADS: [&str; 2] = ["Deployment", "StatefulSet"];

/// A database custom resource of an operator that the catalog ships: its API group and kind,
/// the port of the Service that the operator creates for it, which `spec.port` may replace, and
/// where its spec gives the resources of each server of one member. The operators run the pods at
/// the `restricted` level.
struct Database {
    group: &'static str,
    kind: &'static str,
    port: (&'static str, u16),
    resources: fn(DatabaseSpec) -> Vec<Option<ResourceRequirements>>,
}

const DATABASES: [Database; 9] = [
    Database {
        group: "postgresql.cnpg.io",
        kind: "Cluster",
        port: ("postgresql", 5432),
        resources: |spec| vec![spec.resources],
    },
    Database {
        group: "dragonflydb.io",
        kind: "Dragonfly",
        port: ("redis", 6379),
        resources: |spec| vec![spec.resources],
    },
    Database {
        group: "k8s.mariadb.com",
        kind: "MariaDB",
        port: ("database", 3306),
        resources: |spec| vec![spec.resources],
    },
    Database {
        group: "moco.cybozu.com",
        kind: "MySQLCluster",
        port: ("mysql", 3306),
        resources: |spec| {
            vec![
                spec.pod_template
                    .and_then(|t| t.spec)
                    .and_then(|t| t.containers.into_iter().find(|c| c.name == "mysqld"))
                    .and_then(|c| c.resources),
            ]
        },
    },
    Database {
        group: "psmdb.percona.com",
        kind: "PerconaServerMongoDB",
        port: ("mongodb", 27017),
        resources: |spec| vec![spec.replsets.into_iter().next().and_then(|r| r.resources)],
    },
    // Object storage: the S3 gateway is the service, and each server of the cluster counts.
    // https://github.com/seaweedfs/seaweedfs-operator/blob/1.0.46/internal/controller/controller_s3.go
    Database {
        group: "seaweed.seaweedfs.com",
        kind: "Seaweed",
        port: ("s3-http", 8333),
        resources: |spec| {
            [spec.master, spec.volume, spec.filer, spec.s3]
                .into_iter()
                .flatten()
                .map(Some)
                .collect()
        },
    },
    // Metrics, logs and traces. The ports are the defaults of the operator.
    // https://github.com/VictoriaMetrics/operator/blob/v0.76.0/internal/config/config.go
    Database {
        group: "operator.victoriametrics.com",
        kind: "VMSingle",
        port: ("http", 8429),
        resources: |spec| vec![spec.resources],
    },
    Database {
        group: "operator.victoriametrics.com",
        kind: "VLSingle",
        port: ("http", 9428),
        resources: |spec| vec![spec.resources],
    },
    Database {
        group: "operator.victoriametrics.com",
        kind: "VTSingle",
        port: ("http", 10428),
        resources: |spec| vec![spec.resources],
    },
];

/// The fields of a database spec that give the resources of its server.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DatabaseSpec {
    /// `MariaDB` and the VictoriaMetrics operator: the port of the server.
    #[serde(default)]
    port: Option<IntOrString>,
    /// CloudNativePG `Cluster`, `Dragonfly`, `MariaDB` and the VictoriaMetrics operator.
    #[serde(default)]
    resources: Option<ResourceRequirements>,
    /// Percona MongoDB: the first replica set.
    #[serde(default)]
    replsets: Vec<Replset>,
    /// MOCO: the `mysqld` container.
    #[serde(default)]
    pod_template: Option<PodTemplateSpec>,
    /// SeaweedFS: each component holds its requests and limits inline.
    #[serde(default)]
    master: Option<ResourceRequirements>,
    #[serde(default)]
    volume: Option<ResourceRequirements>,
    #[serde(default)]
    filer: Option<ResourceRequirements>,
    #[serde(default)]
    s3: Option<ResourceRequirements>,
}

#[derive(Debug, Default, Deserialize)]
struct Replset {
    #[serde(default)]
    resources: Option<ResourceRequirements>,
}

#[derive(Debug, Default, Deserialize)]
struct Spec<T> {
    #[serde(default)]
    spec: Option<T>,
}

/// The API version, kind and name of an object.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Head {
    #[serde(default)]
    api_version: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    metadata: Meta,
}

#[derive(Debug, Default, Deserialize)]
struct Meta {
    #[serde(default)]
    name: String,
    #[serde(default)]
    namespace: Option<String>,
}

/// The fields of a Gateway API `HTTPRoute` that name its hosts and backends.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HttpRoute {
    #[serde(default)]
    hostnames: Vec<String>,
    #[serde(default)]
    rules: Vec<HttpRouteRule>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HttpRouteRule {
    #[serde(default)]
    backend_refs: Vec<BackendRef>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BackendRef {
    #[serde(default)]
    group: Option<String>,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    name: String,
    #[serde(default)]
    namespace: Option<String>,
    #[serde(default)]
    port: Option<i32>,
}

/// The services of a template and what the objects do not let them say.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Derived {
    /// The services, in the order of their objects.
    pub services: Vec<TemplateService>,
    /// Each object that does not read as a service, its Services or its routes.
    pub problems: Vec<LintProblem>,
}

impl Derived {
    fn push(&mut self, at: &str, rule: LintRule) {
        self.problems.push(LintProblem {
            at: at.to_owned(),
            rule,
        });
    }
}

/// A workload or database and what gives its service.
struct Source {
    name: String,
    at: String,
    /// The labels of its pods; a database has none that the manifests set.
    labels: BTreeMap<String, String>,
    /// The ports of its containers, by name and number.
    container_ports: Vec<(Option<String>, i32)>,
    resources: Vec<Option<ResourceRequirements>>,
    pod_security: PodSecurity,
    ports: Vec<Port>,
}

/// The services that `objects`, the objects of one template, give.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "a template renders objects of any kind, custom resources included"
)]
pub fn derive(objects: &[Value]) -> Derived {
    let mut derived = Derived::default();
    let heads: Vec<Head> = objects
        .iter()
        .map(|o| Head::deserialize(o).unwrap_or_default())
        .collect();
    let mut sources = workloads(objects, &heads, &mut derived);
    let services = select(objects, &heads, &mut sources, &mut derived);
    routes(objects, &heads, &services, &mut derived);
    let mut names = BTreeSet::new();
    for source in sources {
        if !names.insert(source.name.clone()) {
            let name = source.name.clone();
            derived.push(&source.at, LintRule::DuplicateService { name });
            continue;
        }
        let Some(resources) = sum(&source.resources, &source.at, &mut derived) else {
            continue;
        };
        derived.services.push(TemplateService {
            name: source.name,
            pod_security: source.pod_security,
            ports: source.ports,
            resources,
        });
    }
    derived
}

/// The Deployments and `StatefulSet` objects, then the databases, of `objects`.
#[expect(
    clippy::disallowed_types,
    reason = "a template renders objects of any kind, custom resources included"
)]
fn workloads(objects: &[Value], heads: &[Head], derived: &mut Derived) -> Vec<Source> {
    let mut found = Vec::new();
    let mut databases = Vec::new();
    for (object, head) in objects.iter().zip(heads) {
        let kind = head.kind.as_str();
        let name = head.metadata.name.clone();
        let at = format!("{kind}/{name}");
        let group = head.api_version.split_once('/').map_or("", |(g, _)| g);
        if WORKLOADS.contains(&kind) {
            let template = match pod_security::pod_template(object) {
                Ok(template) => template.unwrap_or_default(),
                Err(e) => {
                    let (kind, message) = ("pod".to_owned(), e.to_string());
                    derived.push(&at, LintRule::Invalid { kind, message });
                    continue;
                }
            };
            let meta = template.metadata.unwrap_or_default();
            let spec = template.spec.unwrap_or_default();
            let pod_security = [PodSecurity::Restricted, PodSecurity::Baseline]
                .into_iter()
                .find(|level| pod_security::check(*level, &meta, &spec).is_none())
                .unwrap_or(PodSecurity::Privileged);
            found.push(Source {
                name,
                at,
                labels: meta.labels.unwrap_or_default(),
                container_ports: container_ports(&spec.containers),
                // A native sidecar runs as long as the pod; another init container runs before.
                resources: spec
                    .containers
                    .into_iter()
                    .chain(
                        spec.init_containers
                            .unwrap_or_default()
                            .into_iter()
                            .filter(|c| c.restart_policy.as_deref() == Some("Always")),
                    )
                    .map(|c| c.resources)
                    .collect(),
                pod_security,
                ports: Vec::new(),
            });
        } else if let Some(database) = DATABASES
            .iter()
            .find(|d| d.kind == kind && d.group == group)
        {
            let spec = match Spec::<DatabaseSpec>::deserialize(object) {
                Ok(spec) => spec.spec.unwrap_or_default(),
                Err(e) => {
                    let message = e.to_string();
                    derived.push(&at, LintRule::ServiceOperandResources { message });
                    continue;
                }
            };
            let (port_name, default) = database.port;
            let port = match &spec.port {
                Some(IntOrString::Int(port)) => u16::try_from(*port).unwrap_or(default),
                Some(IntOrString::String(port)) => port.parse().unwrap_or(default),
                None => default,
            };
            databases.push(Source {
                name,
                at,
                labels: BTreeMap::new(),
                container_ports: Vec::new(),
                resources: (database.resources)(spec),
                pod_security: PodSecurity::Restricted,
                ports: vec![Port {
                    name: port_name.to_owned(),
                    port,
                }],
            });
        }
    }
    found.extend(databases);
    found
}

fn container_ports(containers: &[Container]) -> Vec<(Option<String>, i32)> {
    containers
        .iter()
        .flat_map(|c| c.ports.iter().flatten())
        .map(|p| (p.name.clone(), p.container_port))
        .collect()
}

/// A Service of the objects, with the sources it selects.
struct Selected {
    service: Service,
    sources: Vec<usize>,
}

/// Gives each source the ports of the Services that select its pods, and returns the Services by
/// name.
#[expect(
    clippy::disallowed_types,
    reason = "a template renders objects of any kind, custom resources included"
)]
fn select(
    objects: &[Value],
    heads: &[Head],
    sources: &mut [Source],
    derived: &mut Derived,
) -> BTreeMap<String, Selected> {
    let mut services = BTreeMap::new();
    for (object, head) in objects.iter().zip(heads) {
        if (head.api_version.as_str(), head.kind.as_str()) != ("v1", "Service") {
            continue;
        }
        // The safety rules report a Service that does not read.
        let Ok(service) = Service::deserialize(object) else {
            continue;
        };
        let name = head.metadata.name.clone();
        let at = format!("Service/{name}");
        let spec = service.spec.clone().unwrap_or_default();
        let selector = spec.selector.unwrap_or_default();
        let selected: Vec<usize> = sources
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                !selector.is_empty() && selector.iter().all(|(k, v)| s.labels.get(k) == Some(v))
            })
            .map(|(i, _)| i)
            .collect();
        if selected.is_empty() {
            derived.push(&at, LintRule::UnselectedService);
        }
        for port in spec.ports.iter().flatten() {
            let Some(port_name) = port.name.clone().filter(|n| !n.is_empty()) else {
                derived.push(&at, LintRule::UnnamedPort { port: port.port });
                continue;
            };
            let target = port
                .target_port
                .clone()
                .unwrap_or(IntOrString::Int(port.port));
            let reaches = |source: &Source| {
                source
                    .container_ports
                    .iter()
                    .any(|(name, number)| match &target {
                        IntOrString::Int(n) => n == number,
                        IntOrString::String(t) => name.as_ref() == Some(t),
                    })
            };
            if !selected.is_empty()
                && !selected
                    .iter()
                    .any(|i| sources.get(*i).is_some_and(reaches))
            {
                derived.push(
                    &at,
                    LintRule::UnroutedPort {
                        port: port_name.clone(),
                    },
                );
            }
            let Ok(number) = u16::try_from(port.port) else {
                continue;
            };
            let named = Port {
                name: port_name,
                port: number,
            };
            for i in &selected {
                if let Some(source) = sources.get_mut(*i)
                    && !source.ports.contains(&named)
                {
                    source.ports.push(named.clone());
                }
            }
        }
        services.insert(
            name,
            Selected {
                service,
                sources: selected,
            },
        );
    }
    services
}

/// Gives each source the hosts of the Ingresses and `HTTPRoute` objects that route to a Service
/// that selects it.
#[expect(
    clippy::disallowed_types,
    reason = "a template renders objects of any kind, custom resources included"
)]
fn routes(
    objects: &[Value],
    heads: &[Head],
    services: &BTreeMap<String, Selected>,
    derived: &mut Derived,
) {
    for (object, head) in objects.iter().zip(heads) {
        let at = format!("{}/{}", head.kind, head.metadata.name);
        let group = head.api_version.split_once('/').map_or("", |(g, _)| g);
        // Each host with the backends it routes to: a Service name and its port.
        let mut hosts: Vec<(String, Vec<(String, BackendPort)>)> = Vec::new();
        match (group, head.kind.as_str()) {
            ("networking.k8s.io", "Ingress") => {
                // The safety rules report an Ingress that does not read.
                let Ok(ingress) = Ingress::deserialize(object) else {
                    continue;
                };
                for rule in ingress.spec.and_then(|s| s.rules).into_iter().flatten() {
                    let Some(host) = rule.host.filter(|h| !h.is_empty()) else {
                        continue;
                    };
                    let backends = rule
                        .http
                        .into_iter()
                        .flat_map(|h| h.paths)
                        .map(|p| match p.backend.service {
                            Some(s) => (s.name, BackendPort::Ingress(s.port)),
                            None => (String::new(), BackendPort::Ingress(None)),
                        })
                        .collect();
                    hosts.push((host, backends));
                }
            }
            ("gateway.networking.k8s.io", "HTTPRoute") => {
                let route = match Spec::<HttpRoute>::deserialize(object) {
                    Ok(route) => route.spec.unwrap_or_default(),
                    Err(e) => {
                        let (kind, message) = ("HTTPRoute".to_owned(), e.to_string());
                        derived.push(&at, LintRule::Invalid { kind, message });
                        continue;
                    }
                };
                let backends: Vec<(String, BackendPort)> = route
                    .rules
                    .into_iter()
                    .flat_map(|r| r.backend_refs)
                    .map(|b| {
                        let core = b.group.as_deref().unwrap_or_default().is_empty()
                            && b.kind.as_deref().unwrap_or("Service") == "Service";
                        // A backend in another namespace is not a Service of the template, even
                        // when one of its Services has the same name.
                        let local = b.namespace.is_none()
                            || b.namespace.as_deref() == head.metadata.namespace.as_deref();
                        let name = if core && local { b.name } else { String::new() };
                        (name, BackendPort::Number(b.port))
                    })
                    .collect();
                for host in route.hostnames {
                    hosts.push((host, backends.clone()));
                }
            }
            _ => continue,
        }
        for (host, backends) in hosts {
            if backends.is_empty() {
                derived.push(&at, LintRule::UnroutedHost { host: host.clone() });
            }
            for (name, port) in backends {
                let routed = services
                    .get(&name)
                    .filter(|s| !s.sources.is_empty() && port.is_on(&s.service));
                if routed.is_none() {
                    derived.push(&at, LintRule::UnroutedHost { host: host.clone() });
                }
            }
        }
    }
}

/// The port a route names on its backend Service.
#[derive(Debug, Clone)]
enum BackendPort {
    /// An Ingress backend: by name or number.
    Ingress(Option<ServiceBackendPort>),
    /// An `HTTPRoute` backend: by number.
    Number(Option<i32>),
}

impl BackendPort {
    /// Whether `service` has the port.
    fn is_on(&self, service: &Service) -> bool {
        let ports = service.spec.as_ref().and_then(|s| s.ports.as_ref());
        let ports = ports.into_iter().flatten();
        match self {
            Self::Ingress(Some(ServiceBackendPort {
                name: Some(name), ..
            })) => ports.into_iter().any(|p| p.name.as_ref() == Some(name)),
            Self::Ingress(Some(ServiceBackendPort {
                number: Some(number),
                ..
            }))
            | Self::Number(Some(number)) => ports.into_iter().any(|p| p.port == *number),
            Self::Ingress(_) | Self::Number(None) => false,
        }
    }
}

/// The requests and limits of `containers`, summed. One container gives its own text. A text
/// that the `ServiceResources` schema does not take, such as `1.5Gi` or `100u`, becomes whole
/// bytes or millicores, rounded up.
fn sum(
    containers: &[Option<ResourceRequirements>],
    at: &str,
    derived: &mut Derived,
) -> Option<ServiceResources> {
    let mut quantity = |level: &'static str, resource: &'static str| -> Option<String> {
        let texts: Vec<String> = containers
            .iter()
            .filter_map(|r| {
                let list = match level {
                    "requests" => r.as_ref()?.requests.as_ref()?,
                    _ => r.as_ref()?.limits.as_ref()?,
                };
                list.get(resource).map(|q| q.0.clone())
            })
            .collect();
        if texts.len() != containers.len() || texts.is_empty() {
            let resource = format!("{level}.{resource}");
            derived.push(at, LintRule::PositiveResource { resource });
            return None;
        }
        let mut total: Option<Quantity> = None;
        for text in &texts {
            let Some(q) = Quantity::parse(text) else {
                let value = text.clone();
                derived.push(
                    at,
                    LintRule::ServiceQuantity {
                        level,
                        resource,
                        value,
                    },
                );
                return None;
            };
            total = Some(match total {
                Some(t) => t.checked_add(q)?,
                None => q,
            });
        }
        let text = match texts.as_slice() {
            [one] => one.clone(),
            _ => total?.to_string(),
        };
        published(resource, &text, total?)
    };
    let requests = (quantity("requests", "cpu"), quantity("requests", "memory"));
    let limits = (quantity("limits", "cpu"), quantity("limits", "memory"));
    match (requests, limits) {
        ((Some(rc), Some(rm)), (Some(lc), Some(lm))) => Some(ServiceResources {
            requests: CpuMemory {
                cpu: rc,
                memory: rm,
            },
            limits: CpuMemory {
                cpu: lc,
                memory: lm,
            },
        }),
        _ => None,
    }
}

/// `text`, the value `quantity` of `resource`, in a form that the `ServiceResources` schema takes:
/// as written when the schema takes it, else memory in whole bytes with the largest binary
/// suffix that divides it, and CPU in whole millicores, or cores when they divide it.
fn published(resource: &str, text: &str, quantity: Quantity) -> Option<String> {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if resource == "memory" {
        // ^[1-9][0-9]*(Ki|Mi|Gi|Ti|Pi|Ei|k|M|G|T|P|E)?$
        const SUFFIXES: [&str; 12] = [
            "Ki", "Mi", "Gi", "Ti", "Pi", "Ei", "k", "M", "G", "T", "P", "E",
        ];
        let number = SUFFIXES
            .iter()
            .find_map(|s| text.strip_suffix(s))
            .unwrap_or(text);
        if digits(number) && !number.starts_with('0') {
            return Some(text.to_owned());
        }
        let mut bytes = quantity.scaled_value(0)?;
        let mut suffix = "";
        for binary in ["Ki", "Mi", "Gi", "Ti", "Pi", "Ei"] {
            if bytes == 0 || bytes % 1024 != 0 {
                break;
            }
            bytes /= 1024;
            suffix = binary;
        }
        return Some(format!("{bytes}{suffix}"));
    }
    // ^[0-9]+(\.[0-9]+)?m?$
    let number = text.strip_suffix('m').unwrap_or(text);
    let shaped = match number.split_once('.') {
        Some((whole, fraction)) => digits(whole) && digits(fraction),
        None => digits(number),
    };
    if shaped {
        return Some(text.to_owned());
    }
    let millis = quantity.scaled_value(-3)?;
    Some(if millis % 1000 == 0 {
        (millis / 1000).to_string()
    } else {
        format!("{millis}m")
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use zeabur_catalog_format::problem::LintRule;

    use super::{Quantity, derive, published};

    #[test]
    fn a_route_to_another_namespace_routes_to_no_service_of_the_template() {
        let route = |name: &str, host: &str, namespace: Option<&str>| {
            json!({"apiVersion": "gateway.networking.k8s.io/v1", "kind": "HTTPRoute",
                   "metadata": {"name": name, "namespace": "app"},
                   "spec": {"hostnames": [host], "rules": [{"backendRefs":
                       [{"name": "web", "namespace": namespace, "port": 80}]}]}})
        };
        let objects = [
            json!({"apiVersion": "apps/v1", "kind": "Deployment",
                   "metadata": {"name": "web", "namespace": "app"},
                   "spec": {"selector": {"matchLabels": {"app": "web"}},
                            "template": {"metadata": {"labels": {"app": "web"}},
                                         "spec": {"containers": [{"name": "web", "image": "web:1",
                                             "resources": {"requests": {"cpu": "100m", "memory": "64Mi"},
                                                           "limits": {"cpu": "100m", "memory": "64Mi"}}}]}}}}),
            json!({"apiVersion": "v1", "kind": "Service",
                   "metadata": {"name": "web", "namespace": "app"},
                   "spec": {"selector": {"app": "web"}, "ports": [{"name": "http", "port": 80}]}}),
            route("local", "local.example.com", None),
            route("same", "same.example.com", Some("app")),
            route("other", "other.example.com", Some("other")),
        ];
        let derived = derive(&objects);
        let unrouted: Vec<(&str, &LintRule)> = derived
            .problems
            .iter()
            .filter(|p| matches!(p.rule, LintRule::UnroutedHost { .. }))
            .map(|p| (p.at.as_str(), &p.rule))
            .collect();
        assert_eq!(
            unrouted,
            [(
                "HTTPRoute/other",
                &LintRule::UnroutedHost {
                    host: "other.example.com".to_owned()
                }
            )]
        );
    }

    #[test]
    fn a_seaweed_is_one_service_with_the_resources_of_its_servers() {
        let server = json!({"replicas": 1, "requests": {"cpu": "50m", "memory": "128Mi"},
                            "limits": {"cpu": "500m", "memory": "512Mi"}});
        let mut volume = server.clone();
        volume["requests"]["storage"] = json!("10Gi");
        let objects = [
            json!({"apiVersion": "seaweed.seaweedfs.com/v1", "kind": "Seaweed",
            "metadata": {"name": "files"},
            "spec": {"master": server, "volume": volume, "filer": server, "s3": server}}),
        ];
        let derived = derive(&objects);
        assert_eq!(derived.problems, []);
        let [service] = derived.services.as_slice() else {
            panic!("one service: {:?}", derived.services);
        };
        assert_eq!(service.name, "files");
        assert_eq!(
            service
                .ports
                .iter()
                .map(|p| (p.name.as_str(), p.port))
                .collect::<Vec<_>>(),
            [("s3-http", 8333)]
        );
        let resources = &service.resources;
        assert_eq!(
            (
                resources.requests.cpu.as_str(),
                resources.requests.memory.as_str(),
                resources.limits.cpu.as_str(),
                resources.limits.memory.as_str()
            ),
            ("200m", "512Mi", "2", "2Gi")
        );
    }

    #[test]
    fn the_port_of_a_database_is_the_one_of_its_spec_or_the_default_of_its_operator() {
        let store = |name: &str| {
            json!({"apiVersion": "operator.victoriametrics.com/v1beta1", "kind": "VMSingle",
                "metadata": {"name": name}, "spec": {"resources": {
                    "requests": {"cpu": "50m", "memory": "128Mi"},
                    "limits": {"cpu": "1", "memory": "512Mi"}}}})
        };
        let mut chosen = store("chosen");
        chosen["spec"]["port"] = json!("8428");
        let ports: Vec<_> = derive(&[store("default"), chosen])
            .services
            .iter()
            .map(|service| service.ports[0].port)
            .collect();
        assert_eq!(ports, [8429, 8428]);
    }

    /// The schema takes `^[1-9][0-9]*(Ki|…|E)?$` for memory and `^[0-9]+(\.[0-9]+)?m?$` for
    /// CPU.
    #[test]
    fn a_quantity_takes_a_form_the_schema_takes() {
        for (resource, text, want) in [
            ("memory", "1.5Gi", "1536Mi"),
            ("memory", "0.5Gi", "512Mi"),
            ("memory", "1e9", "1000000000"),
            ("memory", "0.1Ki", "103"),
            ("memory", "1536Mi", "1536Mi"),
            ("memory", "1G", "1G"),
            ("memory", "64Mi", "64Mi"),
            ("cpu", "100u", "1m"),
            ("cpu", "1e3", "1000"),
            ("cpu", "2k", "2000"),
            ("cpu", "1.5", "1.5"),
            ("cpu", "250m", "250m"),
            ("cpu", "1005m", "1005m"),
        ] {
            let quantity = Quantity::parse(text).unwrap();
            assert_eq!(
                published(resource, text, quantity).as_deref(),
                Some(want),
                "{resource} {text}"
            );
        }
    }
}
