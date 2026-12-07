//! The engine's cluster calls over a Kubernetes client.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use http::{HeaderMap, StatusCode};
use k8s_openapi::Resource as _;
use k8s_openapi::api::core::v1::Secret;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use kube::config::{KubeConfigOptions, Kubeconfig};
use kube::discovery::{self, ApiGroup, Discovery, Scope};
use kube::{Api, Client, Config};
use kube_core::params::{DeleteParams, ListParams, Patch, PatchParams, Preconditions};
use kube_core::response::StatusSummary;
use kube_core::{ApiResource, DynamicObject, GroupVersion, Request, Status, Version};
use serde::Deserialize;
use zeabur_catalog_engine::cluster::{Cluster, ClusterError, Written};
use zeabur_catalog_engine::objects::{FIELD_MANAGER, SETTINGS_FIELD_MANAGER, ServedResource};

/// The engine's cluster calls over a Kubernetes client.
#[derive(Clone)]
pub struct KubeCluster {
    client: Client,
}

impl std::fmt::Debug for KubeCluster {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KubeCluster").finish_non_exhaustive()
    }
}

impl KubeCluster {
    /// Uses the current context of the kubeconfig at `path`.
    ///
    /// # Errors
    ///
    /// The file, its current context or the client configuration cannot be read.
    pub async fn from_kubeconfig(path: impl AsRef<Path>) -> Result<Self, ClusterError> {
        let path = path.as_ref();
        let config = Kubeconfig::read_from(path)
            .map_err(|e| ClusterError::Decode(format!("{}: {e}", path.display())))?;
        let config = Config::from_custom_kubeconfig(config, &KubeConfigOptions::default())
            .await
            .map_err(|e| ClusterError::Decode(format!("{}: {e}", path.display())))?;
        Ok(Self::new(Client::try_from(config).map_err(client_error)?))
    }

    /// Uses an existing client.
    #[must_use]
    pub const fn new(client: Client) -> Self {
        Self { client }
    }

    /// The client for calls such as port forwarding.
    #[must_use]
    pub const fn client(&self) -> &Client {
        &self.client
    }

    /// The dynamic API for a collection in one namespace or across the cluster.
    #[must_use]
    pub fn api(&self, resource: &ApiResource, namespace: Option<&str>) -> Api<DynamicObject> {
        namespace.map_or_else(
            || Api::all_with(self.client.clone(), resource),
            |ns| Api::namespaced_with(self.client.clone(), ns, resource),
        )
    }

    /// The preferred version of each group that answers discovery.
    ///
    /// Discovery normally queries all groups. If any query fails, read each preferred version
    /// separately and log the groups that do not answer. The core API and group list must answer.
    async fn discover(&self) -> Result<Vec<ServedResource>, kube::Error> {
        match Discovery::new(self.client.clone()).run().await {
            Ok(all) => Ok(all.groups().flat_map(served).collect()),
            Err(error) => {
                tracing::debug!(%error, "retrying discovery by preferred group version");
                let groups = self.client.list_api_groups().await?;
                let mut resources =
                    served(&discovery::group(&self.client, ApiGroup::CORE_GROUP).await?);
                for group in groups.groups {
                    let preferred = group.preferred_version.as_ref().or_else(|| {
                        group
                            .versions
                            .iter()
                            .max_by_key(|v| Version::parse(&v.version).priority())
                    });
                    let Some(version) = preferred else {
                        tracing::warn!(group = %group.name, "API group advertises no versions");
                        continue;
                    };
                    let gv = GroupVersion {
                        group: group.name.clone(),
                        version: version.version.clone(),
                    };
                    let result = discovery::pinned_group(&self.client, &gv).await;
                    match result {
                        Ok(group) => resources.extend(served(&group)),
                        Err(error) => {
                            tracing::warn!(group = %group.name, %error, "API discovery failed");
                        }
                    }
                }
                Ok(resources)
            }
        }
    }

    async fn patch(
        &self,
        resource: &ApiResource,
        object: &DynamicObject,
        manager: &str,
        dry_run: bool,
    ) -> Result<Written, ClusterError> {
        let name = object.metadata.name.as_deref().ok_or_else(|| {
            ClusterError::Decode(format!("{} has no metadata.name", resource.kind))
        })?;
        let api = self.api(resource, object.metadata.namespace.as_deref());
        let params = PatchParams {
            dry_run,
            ..PatchParams::apply(manager)
        };
        let request = Request::new(api.resource_url())
            .patch(name, &params, &Patch::Apply(object))
            .map_err(|e| ClusterError::Decode(e.to_string()))?;
        // A webhook's Deployment can be ready before its server listens: controller-runtime's
        // readyz leaves the webhook server out by default. kube-apiserver then answers 500
        // "failed calling webhook" until it does. The caller's deadline bounds the retries.
        let mut delay = Duration::from_millis(500);
        loop {
            match self.send(request.clone()).await {
                Err(error)
                    if error.status().is_some_and(|status| {
                        status.code == 500 && status.message.contains("failed calling webhook")
                    }) =>
                {
                    tracing::debug!(%error, name, "admission webhook not answering yet");
                    tokio::time::sleep(delay).await;
                    delay = (delay * 2).min(Duration::from_secs(5));
                }
                result => return result,
            }
        }
    }

    pub(crate) async fn delete_with(
        &self,
        resource: &ApiResource,
        namespace: Option<&str>,
        name: &str,
        params: &DeleteParams,
    ) -> Result<Written, ClusterError> {
        let api = self.api(resource, namespace);
        let request = Request::new(api.resource_url())
            .delete(name, params)
            .map_err(|e| ClusterError::Decode(e.to_string()))?;
        self.send(request).await
    }

    async fn send(&self, request: http::Request<Vec<u8>>) -> Result<Written, ClusterError> {
        let response = self
            .client
            .send(request.map(Into::into))
            .await
            .map_err(client_error)?;
        let (parts, body) = response.into_parts();
        let bytes = body.collect_bytes().await.map_err(client_error)?;
        if !parts.status.is_success() {
            return Err(decode_status(parts.status, &bytes));
        }
        let metadata = write_metadata(&bytes)?;
        Ok(Written {
            uid: metadata.uid,
            resource_version: metadata.resource_version,
            generation: metadata.generation,
            warnings: warnings(&parts.headers),
        })
    }
}

impl Cluster for KubeCluster {
    async fn version(&self) -> Result<String, ClusterError> {
        Ok(self
            .client
            .apiserver_version()
            .await
            .map_err(client_error)?
            .git_version)
    }

    async fn served_resources(&self) -> Result<Vec<ServedResource>, ClusterError> {
        self.discover().await.map_err(client_error)
    }

    async fn get(
        &self,
        resource: &ApiResource,
        namespace: Option<&str>,
        name: &str,
    ) -> Result<Option<DynamicObject>, ClusterError> {
        let mut object = self
            .api(resource, namespace)
            .get_opt(name)
            .await
            .map_err(client_error)?;
        if let Some(object) = &mut object {
            redact(resource, object);
        }
        Ok(object)
    }

    async fn list(
        &self,
        resource: &ApiResource,
        namespace: Option<&str>,
        label_selector: Option<&str>,
    ) -> Result<Vec<DynamicObject>, ClusterError> {
        let mut items = self
            .api(resource, namespace)
            .list(&list_params(label_selector))
            .await
            .map_err(client_error)?
            .items;
        for object in &mut items {
            redact(resource, object);
        }
        Ok(items)
    }

    async fn list_metadata(
        &self,
        resource: &ApiResource,
        namespace: Option<&str>,
        label_selector: Option<&str>,
    ) -> Result<Vec<ObjectMeta>, ClusterError> {
        let list = self
            .api(resource, namespace)
            .list_metadata(&list_params(label_selector))
            .await
            .map_err(client_error)?;
        Ok(list
            .items
            .into_iter()
            .map(|object| object.metadata)
            .collect())
    }

    async fn secret_data(
        &self,
        namespace: &str,
        name: &str,
    ) -> Result<Option<BTreeMap<String, Vec<u8>>>, ClusterError> {
        let api = Api::<Secret>::namespaced(self.client.clone(), namespace);
        Ok(api
            .get_opt(name)
            .await
            .map_err(client_error)?
            .map(|secret| {
                secret
                    .data
                    .into_iter()
                    .flatten()
                    .map(|(key, bytes)| (key, bytes.0))
                    .chain(
                        secret
                            .string_data
                            .into_iter()
                            .flatten()
                            .map(|(key, text)| (key, text.into_bytes())),
                    )
                    .collect()
            }))
    }

    async fn apply(
        &self,
        resource: &ApiResource,
        object: &DynamicObject,
        dry_run: bool,
    ) -> Result<Written, ClusterError> {
        self.patch(resource, object, FIELD_MANAGER, dry_run).await
    }

    async fn apply_settings(
        &self,
        resource: &ApiResource,
        object: &DynamicObject,
        dry_run: bool,
    ) -> Result<Written, ClusterError> {
        self.patch(resource, object, SETTINGS_FIELD_MANAGER, dry_run)
            .await
    }

    async fn delete(
        &self,
        resource: &ApiResource,
        namespace: Option<&str>,
        name: &str,
        preconditions: &Preconditions,
        dry_run: bool,
    ) -> Result<Written, ClusterError> {
        let params = DeleteParams {
            dry_run,
            preconditions: Some(preconditions.clone()),
            ..DeleteParams::background()
        };
        self.delete_with(resource, namespace, name, &params).await
    }
}

fn served(group: &ApiGroup) -> Vec<ServedResource> {
    group
        .recommended_resources()
        .into_iter()
        .map(|(resource, caps)| ServedResource {
            group: resource.group,
            version: resource.version,
            kind: resource.kind,
            resource: resource.plural,
            namespaced: caps.scope == Scope::Namespaced,
            verbs: caps.operations,
        })
        .collect()
}

fn list_params(label_selector: Option<&str>) -> ListParams {
    ListParams {
        label_selector: label_selector.map(str::to_owned),
        ..ListParams::default()
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "a dynamic Secret keeps its other fields"
)]
fn redact(resource: &ApiResource, object: &mut DynamicObject) {
    if resource.group == Secret::GROUP
        && resource.kind == Secret::KIND
        && let Some(fields) = object.data.as_object_mut()
    {
        fields.remove("data");
        fields.remove("stringData");
    }
}

pub(crate) fn client_error(error: kube::Error) -> ClusterError {
    match error {
        kube::Error::Api(status) => ClusterError::Status(status),
        kube::Error::SerdeError(_)
        | kube::Error::FromUtf8(_)
        | kube::Error::BuildRequest(_)
        | kube::Error::HttpError(_)
        | kube::Error::Discovery(_) => ClusterError::Decode(error.to_string()),
        kube::Error::HyperError(_)
        | kube::Error::Service(_)
        | kube::Error::ProxyProtocolUnsupported { .. }
        | kube::Error::ProxyProtocolDisabled { .. }
        | kube::Error::LinesCodecMaxLineLengthExceeded
        | kube::Error::ReadEvents(_)
        | kube::Error::InferConfig(_)
        | kube::Error::RustlsTls(_)
        | kube::Error::TlsRequired
        | kube::Error::UpgradeConnection(_)
        | kube::Error::Auth(_)
        | kube::Error::InferKubeconfig(_) => ClusterError::Transport(error.to_string()),
    }
}

fn decode_status(code: StatusCode, bytes: &[u8]) -> ClusterError {
    match serde_json::from_slice::<Status>(bytes) {
        Ok(mut status)
            if status.status.is_some() || status.code != 0 || !status.reason.is_empty() =>
        {
            status.code = code.as_u16();
            status.into()
        }
        Ok(_) => ClusterError::Decode(format!("HTTP {code}: missing Kubernetes status")),
        Err(error) => ClusterError::Decode(format!("HTTP {code}: {error}")),
    }
}

/// A delete can return a Status in place of the object.
fn write_metadata(bytes: &[u8]) -> Result<ObjectMeta, ClusterError> {
    #[derive(Deserialize)]
    struct Body {
        kind: String,
        metadata: Option<ObjectMeta>,
    }

    let body: Body =
        serde_json::from_slice(bytes).map_err(|e| ClusterError::Decode(e.to_string()))?;
    if body.kind == "Status" {
        let status: Status =
            serde_json::from_slice(bytes).map_err(|e| ClusterError::Decode(e.to_string()))?;
        return match status.status {
            Some(StatusSummary::Success) => Ok(ObjectMeta::default()),
            Some(StatusSummary::Failure) => Err(status.into()),
            None => Err(ClusterError::Decode(
                "missing status in write response".to_owned(),
            )),
        };
    }
    body.metadata
        .ok_or_else(|| ClusterError::Decode("missing metadata in write response".to_owned()))
}

fn warnings(headers: &HeaderMap) -> Vec<String> {
    headers
        .get_all(http::header::WARNING)
        .iter()
        .filter_map(|value| std::str::from_utf8(value.as_bytes()).ok())
        .flat_map(warning_texts)
        .collect()
}

/// Reads quoted warning text and skips the optional date and separators between warnings.
fn warning_texts(mut header: &str) -> Vec<String> {
    let mut warnings = Vec::new();
    while let Some((prefix, quoted)) = header.split_once('"') {
        let mut fields = prefix.split_ascii_whitespace();
        if !matches!(
            (fields.next(), fields.next(), fields.next()),
            (Some("299"), Some(_), None)
        ) {
            break;
        }
        let Some((text, rest)) = quoted_text(quoted) else {
            break;
        };
        warnings.push(text);
        let mut rest = rest.trim_start();
        if let Some(date) = rest.strip_prefix('"') {
            let Some((_, after_date)) = quoted_text(date) else {
                break;
            };
            rest = after_date.trim_start();
        }
        let Some(next) = rest.strip_prefix(',') else {
            break;
        };
        header = next;
    }
    warnings
}

fn quoted_text(quoted: &str) -> Option<(String, &str)> {
    let mut text = String::new();
    let mut chars = quoted.char_indices();
    while let Some((i, ch)) = chars.next() {
        match ch {
            '"' => return Some((text, quoted.get(i + 1..)?)),
            '\\' => text.push(chars.next()?.1),
            _ => text.push(ch),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_repeated_and_combined_warning_headers() {
        let mut headers = HeaderMap::new();
        headers.append(
            http::header::WARNING,
            r#"299 - "first, with \"quotes\"", 299 kube "second" "Sat, 01 Jan 2000 00:00:00 GMT""#
                .parse()
                .unwrap(),
        );
        headers.append(http::header::WARNING, r#"299 - "third""#.parse().unwrap());
        assert_eq!(
            warnings(&headers),
            ["first, with \"quotes\"", "second", "third"]
        );
    }

    #[test]
    fn reads_utf8_warning_text() {
        let mut headers = HeaderMap::new();
        let warning = http::HeaderValue::from_bytes(r#"299 - "測試""#.as_bytes()).unwrap();
        headers.append(http::header::WARNING, warning);
        assert_eq!(warnings(&headers), ["測試"]);
    }

    #[test]
    fn decodes_status_and_uses_the_http_code() {
        let error = decode_status(StatusCode::CONFLICT, br#"{"kind":"Status","status":"Failure","reason":"Conflict","message":"field is owned"}"#);
        let status = error.status().unwrap();
        assert_eq!(status.code, 409);
        assert_eq!(status.reason, "Conflict");
        assert_eq!(status.message, "field is owned");
    }

    #[test]
    fn rejects_bodies_without_a_status() {
        for bytes in [b"<html>".as_slice(), b"{}"] {
            assert!(matches!(
                decode_status(StatusCode::BAD_GATEWAY, bytes),
                ClusterError::Decode(_)
            ));
        }
    }
}
