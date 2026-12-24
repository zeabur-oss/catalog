//! Test data for glitchtip.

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
    ctx.apply::<Job>(EVENT).await?;
    ctx.ready(None, "job/e2e-glitchtip-event", 300).await?;
    Ok(())
}

/// The Job that signs in, makes a project, sends an error with its key and finds the issue.
const EVENT: &str = r#"apiVersion: batch/v1
kind: Job
metadata: {name: e2e-glitchtip-event}
spec:
  backoffLimit: 3
  activeDeadlineSeconds: 280
  template:
    metadata:
      labels: {templates.zeabur.com/template: glitchtip}
    spec:
      restartPolicy: Never
      automountServiceAccountToken: false
      securityContext:
        runAsNonRoot: true
        runAsUser: 5000
        runAsGroup: 5000
        seccompProfile: {type: RuntimeDefault}
      containers:
        - name: event
          image: docker.io/glitchtip/glitchtip:7.0.3@sha256:c25e1eb4cfdab78e58a9a32e6a91e2ba883151c3424ae82673b275318436150a
          command:
            - python
            - -c
            - |
              import json, os, time, urllib.error, urllib.request, uuid
              from http.cookies import SimpleCookie

              BASE = "http://glitchtip:8000"
              # The cookies are for HTTPS only, so a cookie jar does not send them here.
              cookies = {}

              def call(path, body=None, headers=None, signed_in=True):
                  headers = {"Content-Type": "application/json", **(headers or {})}
                  if signed_in:
                      headers["Cookie"] = "; ".join(f"{name}={value}" for name, value in cookies.items())
                      headers["X-CSRFToken"] = cookies.get("csrftoken", "")
                  data = body if body is None or isinstance(body, bytes) else json.dumps(body).encode()
                  request = urllib.request.Request(BASE + path, data, headers)
                  try:
                      answer = urllib.request.urlopen(request, timeout=30)
                  except urllib.error.HTTPError as error:
                      answer = error
                  text = answer.read()
                  for line in answer.headers.get_all("Set-Cookie") or []:
                      cookies.update({name: value.value for name, value in SimpleCookie(line).items()})
                  return answer.status, json.loads(text) if text.startswith((b"{", b"[")) else text

              def expect(answer, *statuses):
                  print(answer[0], str(answer[1])[:200])
                  assert answer[0] in statuses, answer
                  return answer[1]

              admin = {"email": "admin@example.test", "password": os.environ["PASSWORD"]}
              expect(call("/api/0/organizations/", signed_in=False), 401)
              expect(call("/_allauth/browser/v1/config"), 200)
              # Nobody can sign up.
              expect(call("/_allauth/browser/v1/auth/signup", {"email": "stranger@example.test", "password": "a-long-password-1"}), 403)
              expect(call("/_allauth/browser/v1/auth/login", {**admin, "password": "wrong"}), 400)
              expect(call("/_allauth/browser/v1/auth/login", admin), 200)
              org = expect(call("/api/0/organizations/", {"name": "e2e"}), 201)["slug"]
              team = expect(call(f"/api/0/organizations/{org}/teams/", {"slug": "e2e"}), 201)["slug"]
              project = expect(call(f"/api/0/teams/{org}/{team}/projects/", {"name": "shop", "platform": "python"}), 201)
              key = expect(call(f"/api/0/projects/{org}/{project['slug']}/keys/"), 200)[0]
              print(key["dsn"])
              # Apps send their events to the domain.
              assert "@glitchtip.example.test/" in key["dsn"]["public"]
              event = uuid.uuid4().hex
              item = json.dumps({"event_id": event, "platform": "python", "level": "error",
                  "exception": {"values": [{"type": "PaymentError", "value": "card refused"}]}})
              envelope = f'{{"event_id":"{event}"}}\n{{"type":"event"}}\n{item}\n'.encode()
              path = f"/api/{project['id']}/envelope/"
              expect(call(path, envelope, {"X-Sentry-Auth": f"Sentry sentry_key={uuid.uuid4().hex}"}, signed_in=False), 403)
              expect(call(path, envelope, {"X-Sentry-Auth": f"Sentry sentry_key={key['public']}"}, signed_in=False), 200)
              for _ in range(60):
                  issues = call(f"/api/0/organizations/{org}/issues/")[1]
                  if "PaymentError" in str(issues):
                      break
                  time.sleep(2)
              print(str(issues)[:300])
              assert "PaymentError" in str(issues), issues
          env:
            - name: PASSWORD
              valueFrom:
                secretKeyRef: {name: glitchtip-secrets, key: admin-password}
          securityContext:
            allowPrivilegeEscalation: false
            readOnlyRootFilesystem: true
            capabilities: {drop: [ALL]}
"#;
