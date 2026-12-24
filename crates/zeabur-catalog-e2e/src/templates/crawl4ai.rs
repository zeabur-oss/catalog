//! Test data for crawl4ai.

use k8s_openapi::api::batch::v1::Job;

use super::TemplateTest;
use crate::checks::Context;
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> TemplateTest {
    TemplateTest {
        timeout: 900,
        check: Some(|ctx| Box::pin(check(ctx))),
        ..TemplateTest::default()
    }
}

/// Exercises the installed template.
async fn check(ctx: &mut Context<'_>) -> Result {
    ctx.apply::<Job>(CRAWL).await?;
    ctx.ready(None, "job/e2e-crawl4ai-crawl", 300).await?;
    Ok(())
}

/// The Job that needs the token, is refused an internal address and crawls a page whose text a
/// script writes. The server accepts HTML in place of an address, so the test needs no website.
const CRAWL: &str = r#"apiVersion: batch/v1
kind: Job
metadata: {name: e2e-crawl4ai-crawl}
spec:
  backoffLimit: 3
  activeDeadlineSeconds: 280
  template:
    metadata:
      labels: {templates.zeabur.com/template: crawl4ai}
    spec:
      restartPolicy: Never
      automountServiceAccountToken: false
      securityContext:
        runAsNonRoot: true
        runAsUser: 999
        runAsGroup: 999
        seccompProfile: {type: RuntimeDefault}
      containers:
        - name: crawl
          image: docker.io/unclecode/crawl4ai:0.9.6@sha256:4603d7c4d69769673dfa1214fa9abbcac2a874d4d9af07d784782af528b65c68
          command:
            - python
            - -c
            - |
              import json, os, urllib.error, urllib.request

              def call(path, body, token):
                  request = urllib.request.Request(
                      "http://crawl4ai:11235" + path, json.dumps(body).encode(),
                      {"Content-Type": "application/json", "Authorization": f"Bearer {token}"})
                  try:
                      answer = urllib.request.urlopen(request, timeout=120)
                  except urllib.error.HTTPError as error:
                      answer = error
                  text = answer.read().decode()
                  print(path, answer.status, text[:300])
                  return answer.status, text

              token = os.environ["TOKEN"]
              page = ("raw:<html><body><p id=a>before</p><script>document.getElementById('a')"
                      ".textContent = 'written by ' + 'the browser'</script></body></html>")
              crawl = {"urls": [page], "crawler_config": {
                  "type": "CrawlerRunConfig", "params": {"screenshot": True}}}
              assert call("/crawl", crawl, "wrong")[0] == 401
              internal = {"urls": ["https://kubernetes.default.svc/"]}
              status, text = call("/crawl", internal, token)
              assert status == 400 and "blocked" in text
              status, text = call("/crawl", crawl, token)
              result = json.loads(text)["results"][0]
              assert "written by the browser" in result["markdown"]["raw_markdown"]
              assert result["screenshot"]
          env:
            - name: TOKEN
              valueFrom:
                secretKeyRef: {name: crawl4ai-secrets, key: api-token}
          securityContext:
            allowPrivilegeEscalation: false
            readOnlyRootFilesystem: true
            capabilities: {drop: [ALL]}
"#;
