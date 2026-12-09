---
default: patch
---

# Templates are plain Kubernetes YAML, and the format and the API move to v3

`manifests.yaml` of a template is now plain Kubernetes YAML with working values, no `{{ }}` fields and no namespace. Each input has a JSON Schema `schema` and `patches`, a list of JSON Patch operations on the objects, where `$value` stands for its value. The domain and the cluster issuer are ordinary inputs, `domain` and `clusterIssuer`. An inline release of a component takes `inputs` the same way.

PostgreSQL lists its versions as choices and takes an optional `storageClass`, and so does VictoriaLogs for its volume.

Component and template files start with `apiVersion: catalog.zeabur.com/v3`, and the schemas are in `schema/v3/`. A release writes its API to `v3/` and publishes `api-v3.tar.gz`. `https://oss-catalog.zeabur.com/v2/` keeps the last v0.7 release before this one, so a reader of `/v2/` keeps working, and moves to `/v3/` when it reads the new format.
