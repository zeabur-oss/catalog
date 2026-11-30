---
default: patch
---

# Templates link their workloads to their documentation

Every workload of a template has the annotation `org.opencontainers.image.documentation`, the template's page on oss.zeabur.com. The lint fails on a workload without it, or with a URL that is not https.
