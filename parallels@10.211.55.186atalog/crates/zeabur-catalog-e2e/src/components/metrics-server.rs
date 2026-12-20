//! Test data for metrics-server.

use serde_json::json;
use zeabur_catalog_engine::inputs::Settings;

use super::ComponentTest;
use crate::S3;

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> ComponentTest {
    ComponentTest {
        settings: Settings {
            releases: [
                // kind's kubelets serve self-signed certificates.
                (
                    "metrics-server".to_owned(),
                    json!({"args": ["--metric-resolution=15s", "--kubelet-insecure-tls"]})
                        .as_object()
                        .cloned()
                        .unwrap_or_default(),
                ),
            ]
            .into(),
            secrets: std::collections::BTreeMap::new(),
        },
        ..ComponentTest::default()
    }
}
