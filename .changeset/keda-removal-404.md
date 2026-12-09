---
default: patch
---

# Remove a component whose CRD is already gone

Removing a component no longer fails with `404 page not found` when its CRD is deleted while the
removal is planned. The `keda-http-add-on` removal on kind failed this way.
