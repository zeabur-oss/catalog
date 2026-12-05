---
default: minor
---

# A template can gate its route on its setup Job

The new `setup` field of `template.yaml` names a Job of the manifests and the objects that wait for it: `setup: {job: <name>, gates: [{apiVersion, kind, name}]}`. An installer applies the gated objects only after the Job is `Complete`, and at once when the Job is already complete, as on a reinstall or an update. Until then the service has no route. The template lint checks that the Job and each gated object are in the render, that the Job is not gated, and that the Job needs no gated object.

Ghost and Mattermost gate their Ingress on the Job that creates the administrator, so a visitor can no longer take the administrator account before the Job runs. The risk that described this window is gone.
