---
default: patch
---

# Ghost and Mattermost create the administrator before they get traffic

Ghost and Mattermost no longer have a setup Job. A setup container in the application Pod creates the site owner or the administrator on loopback, and is ready only after the application reports that the account exists. The Pod is not ready until then, so the Service and the domain send it no traffic, and nobody can create the account first. The generated passwords stay in `ghost-secrets` and `mattermost-secrets`.

A template smoke check with `http` can now send a `POST` with a JSON `body`.

The resources of a template service now include its native sidecars, init containers with `restartPolicy: Always`, because they run as long as the pod.
