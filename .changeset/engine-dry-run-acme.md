---
default: patch
---

# A namespace keeps a level another manager set, and ACME issuers wait until they are ready

The dry run that reads a namespace's Pod Security warnings is forced. When `kubectl` owns the namespace's `enforce` label, a field conflict no longer hides the warnings, so the namespace keeps its level while its Pods break the declared one. The write itself is still forced only where the caller takes the fields over.

An ACME `ClusterIssuer` or `Issuer` is ready once cert-manager sets `Ready=True`, so an install no longer finishes while its ACME account fails to register. `World::without_acme_registration` and the runner's `acme_registration: false` count it ready before then, for a cluster that cannot reach the ACME server. The e2e runs use them.
