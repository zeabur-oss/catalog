---
default: minor
---

# The format and the API move to v2

Component and template files now start with `apiVersion: catalog.zeabur.com/v2`, and the schemas are in `schema/v2/`. A release writes its API to `v2/`, publishes `api-v2.tar.gz`, and its pages go to `https://oss-catalog.zeabur.com/v2/`.

`https://oss-catalog.zeabur.com/v1/` keeps the last v0.6 release and does not change again. A reader of `/v1/` keeps working, and moves to `/v2/` when it reads the new format.
