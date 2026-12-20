//! Test data for traefik.

use serde_json::json;
use zeabur_catalog_engine::inputs::Settings;

use super::ComponentTest;
use crate::S3;

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> ComponentTest {
    ComponentTest {
        settings: Settings {
            releases: [
                // kind has no external load balancer.
                (
                    "traefik".to_owned(),
                    json!({"service": {"spec": {"type": "NodePort"}}})
                        .as_object()
                        .cloned()
                        .unwrap_or_default(),
                ),
            ]
            .into(),
            secrets: std::collections::BTreeMap::new(),
        },
        reinstall: Some(|_| Box::pin(async { Ok(()) })),
        ..ComponentTest::default()
    }
}
