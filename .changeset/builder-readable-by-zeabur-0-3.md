---
default: patch
---

# Zeabur Builder shows again in Zeabur v0.3.5 and earlier

v0.6.6 published a map as the test value of Builder's `agentAuth` input. Zeabur v0.3.5 and earlier read the catalog with the v0.6.3 format, which has no map values, so they left Builder out of the Components page. The test value is gone again: the e2e turns the agent on in `config/e2e.yaml`, as before v0.6.6. Each release now also checks the API against the formats that released Zeabur reads, listed in `config/readers.txt`.
