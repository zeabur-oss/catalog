//! Test data for pgadmin.

use k8s_openapi::api::apps::v1::Deployment;
use k8s_openapi::api::batch::v1::Job;
use k8s_openapi::api::core::v1::Service;

use super::TemplateTest;
use crate::checks::Context;
use crate::{Result, S3};

/// The test fixture and its functional check.
pub(super) fn test(_store: &S3) -> TemplateTest {
    TemplateTest {
        check: Some(|ctx| Box::pin(check(ctx))),
        ..TemplateTest::default()
    }
}

/// Exercises the installed template.
async fn check(ctx: &mut Context<'_>) -> Result {
    ctx.apply::<Service>(DATABASE_SERVICE).await?;
    ctx.apply::<Deployment>(DATABASE).await?;
    ctx.ready(None, "deployment/e2e-postgresql", 300).await?;
    ctx.apply::<Job>(BROWSE).await?;
    ctx.ready(None, "job/e2e-pgadmin-browse", 300).await?;
    Ok(())
}

/// The address that the template lists by default.
const DATABASE_SERVICE: &str = r"apiVersion: v1
kind: Service
metadata: {name: postgresql-rw}
spec:
  selector: {app.kubernetes.io/name: e2e-postgresql}
  ports: [{port: 5432}]
";

/// A PostgreSQL with the database, the user and the password `app`.
const DATABASE: &str = r#"apiVersion: apps/v1
kind: Deployment
metadata: {name: e2e-postgresql}
spec:
  selector:
    matchLabels: {app.kubernetes.io/name: e2e-postgresql}
  template:
    metadata:
      labels: {app.kubernetes.io/name: e2e-postgresql, templates.zeabur.com/template: pgadmin}
    spec:
      automountServiceAccountToken: false
      securityContext:
        runAsNonRoot: true
        runAsUser: 26
        runAsGroup: 26
        fsGroup: 26
        seccompProfile: {type: RuntimeDefault}
      containers:
        - name: postgresql
          image: ghcr.io/cloudnative-pg/postgresql:19.0-202611300810-standard-trixie@sha256:9a7265791a44b34f03d87782b3e727b2b5ced6e0cad518ed14818bd25265a587
          command:
            - bash
            - -ec
            - |
              PATH=$PATH:/usr/lib/postgresql/19/bin
              initdb -D /data/pg -U app --pwfile=<(echo app) --auth-local=trust --auth-host=scram-sha-256
              # Not `postgres --single`: pgAdmin hides the databases that it makes, as system objects.
              pg_ctl -D /data/pg -w -o "-h '' -k /tmp" start
              createdb -h /tmp -U app app
              pg_ctl -D /data/pg -w stop
              echo 'host all all all scram-sha-256' >> /data/pg/pg_hba.conf
              exec postgres -D /data/pg -h '*' -k /tmp
          securityContext:
            allowPrivilegeEscalation: false
            capabilities: {drop: [ALL]}
          readinessProbe:
            tcpSocket: {port: 5432}
          volumeMounts:
            - {name: data, mountPath: /data}
      volumes:
        - name: data
          emptyDir: {}
"#;

/// The Job that signs in, connects to the listed server and lists its databases.
const BROWSE: &str = r#"apiVersion: batch/v1
kind: Job
metadata: {name: e2e-pgadmin-browse}
spec:
  backoffLimit: 3
  activeDeadlineSeconds: 240
  template:
    metadata:
      labels: {templates.zeabur.com/template: pgadmin}
    spec:
      restartPolicy: Never
      automountServiceAccountToken: false
      securityContext:
        runAsNonRoot: true
        runAsUser: 5050
        runAsGroup: 5050
        seccompProfile: {type: RuntimeDefault}
      containers:
        - name: browse
          image: docker.io/dpage/pgadmin4:9.20@sha256:be5b963a2c81bef2aef121e88d0258842b9594f096d83eb95ab6b11f071e1077
          command:
            - /venv/bin/python3
            - -c
            - |
              import json, os, re, urllib.error, urllib.parse, urllib.request
              from http.cookiejar import CookieJar

              def client():
                  return urllib.request.build_opener(urllib.request.HTTPCookieProcessor(CookieJar()))

              def call(browser, path, form=None, token=None):
                  data = urllib.parse.urlencode(form).encode() if form is not None else None
                  headers = {"X-pgA-CSRFToken": token} if token else {}
                  request = urllib.request.Request("http://pgadmin" + path, data, headers)
                  try:
                      with browser.open(request, timeout=60) as answer:
                          return answer.status, answer.geturl(), answer.read().decode()
                  except urllib.error.HTTPError as error:
                      return error.code, error.geturl(), error.read().decode()

              def sign_in(password):
                  browser = client()
                  page = call(browser, "/login")[2]
                  token = re.search(r'csrfToken\W+([\w.-]{20,})', page).group(1)
                  form = {"email": "admin@example.test", "password": password, "csrf_token": token}
                  return browser, call(browser, "/authenticate/login", form)[1]

              browser, url = sign_in("wrong-password")
              print("wrong password:", url)
              assert "/login" in url, url
              assert call(browser, "/browser/server/nodes/1/")[0] == 401

              browser, url = sign_in(os.environ["PASSWORD"])
              print("password:", url)
              assert "/browser" in url, url
              script = call(browser, "/browser/js/utils.js")[2]
              token = re.search(r"\['csrf_token'\] = '([^']+)'", script).group(1)
              servers = json.loads(call(browser, "/browser/server/nodes/1/", token=token)[2])["result"]
              print("servers:", [server["label"] for server in servers])
              server = next(s for s in servers if s["label"].startswith("postgresql-rw"))["_id"]
              status, _, text = call(
                  browser, f"/browser/server/connect/1/{server}", {"password": "app"}, token)
              assert status == 200, text
              databases = json.loads(call(
                  browser, f"/browser/database/nodes/1/{server}/", token=token)[2])["data"]
              print("databases:", [database["label"] for database in databases])
              assert "app" in [database["label"] for database in databases]
          env:
            - name: PASSWORD
              valueFrom:
                secretKeyRef: {name: pgadmin-secrets, key: password}
          securityContext:
            allowPrivilegeEscalation: false
            readOnlyRootFilesystem: true
            capabilities: {drop: [ALL]}
"#;
