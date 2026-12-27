//! Test data for dify.

use super::TemplateTest;
use crate::checks::{Context, Http, condition, field};
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(store: &S3) -> TemplateTest {
    TemplateTest {
        inputs: [
            ("storageEndpoint".to_owned(), store.endpoint.clone()),
            ("storageRegion".to_owned(), "us-east-1".to_owned()),
            ("storageBucket".to_owned(), store.bucket.clone()),
            ("storageSecret".to_owned(), "e2e-s3".to_owned()),
            ("storageCASecret".to_owned(), "e2e-s3".to_owned()),
            ("storageCAFile".to_owned(), "/storage-ca/ca.crt".to_owned()),
        ]
        .into(),
        s3: true,
        check: Some(|ctx| Box::pin(check(ctx))),
        ..TemplateTest::default()
    }
}

/// Exercises the installed template.
async fn check(ctx: &Context<'_>) -> Result {
    // Dify-web reads system features from dify-api.
    Http {
        service: "dify-web",
        port: 3000,
        path: "/install",
        post: None,
        status: 200,
        contains: "sso_enforced_for_signin",
    }
    .check(ctx, 900)
    .await?;
    // Database ready.
    ctx.until(None, "clusters.postgresql.cnpg.io/dify-db", 900, |o| {
        condition(o, "Ready")
    })
    .await?;
    // Queue ready.
    ctx.until(
        None,
        "dragonflies.dragonflydb.io/dify-dragonfly",
        600,
        |o| field(o, "/status/phase", "Ready"),
    )
    .await?;
    // Queue-admin-port-closed.
    ctx.admin_port_closed("dify-api", "dify-dragonfly").await?;
    for database in ["dify", "dify_plugin"] {
        ctx.postgres(
            "dify-db",
            database,
            "SELECT current_database()",
            database,
            60,
        )
        .await?;
    }
    let api = ctx.app_pod("dify-api").await?;
    ctx.exec(&api, "dify-api", ["python3", "-c", RESTORE], 120)
        .await?;
    let plugin = ctx.app_pod("dify-plugin").await?;
    ctx.exec(&plugin, "dify-plugin", ["sh", "-ec", PLUGIN], 60)
        .await?;
    Ok(())
}

/// Restore a copy after removing only the file written by this trial.
const RESTORE: &str = r"
import boto3, os, uuid
from botocore.config import Config
env = os.environ
assert env['STORAGE_TYPE'] == 's3' and env['SECRET_KEY']
s3 = boto3.client('s3', endpoint_url=env['S3_ENDPOINT'], region_name=env['S3_REGION'],
    aws_access_key_id=env['S3_ACCESS_KEY'], aws_secret_access_key=env['S3_SECRET_KEY'],
    config=Config(connect_timeout=5, read_timeout=10, retries={'max_attempts': 2}))
bucket = env['S3_BUCKET_NAME']
key = 'upload_files/' + uuid.uuid4().hex
data = os.urandom(128)
s3.put_object(Bucket=bucket, Key=key, Body=data)
backup = s3.get_object(Bucket=bucket, Key=key)['Body'].read()
s3.delete_object(Bucket=bucket, Key=key)
s3.get_waiter('object_not_exists').wait(Bucket=bucket, Key=key, WaiterConfig={'Delay': 1, 'MaxAttempts': 5})
s3.put_object(Bucket=bucket, Key=key, Body=backup)
assert s3.get_object(Bucket=bucket, Key=key)['Body'].read() == data
";

const PLUGIN: &str = r#"
test "$PLUGIN_STORAGE_TYPE" = local
test "$PLUGIN_STORAGE_LOCAL_ROOT" = /app/storage
dir=$(mktemp -d /app/storage/catalog.XXXXXX)
printf 'plugin data' > "$dir/file"
cp "$dir/file" /tmp/catalog-backup
mv /tmp/catalog-backup "$dir/restored"
test "$(cat "$dir/restored")" = 'plugin data'
"#;
