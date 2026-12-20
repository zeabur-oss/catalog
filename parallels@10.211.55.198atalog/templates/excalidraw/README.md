## Introduction

[Excalidraw](https://excalidraw.com/) is a whiteboard in the browser for hand-drawn style diagrams. You draw, then save to a file or export to an image.

This template runs one Excalidraw behind your domain. It serves static files, stores nothing and has no sign-in, so anyone who opens the domain can draw. Drawings stay in the visitor's browser.

## Getting started

1. In Zeabur OSS, open the `excalidraw` service. When **Overview** shows its replica as ready, the service is up. Its domain is on the **Networking** tab under **Public domains**. It is the domain you entered in the install form, for example `excalidraw.example.com`.
2. Open the domain and start drawing. Use the menu to save a drawing to a `.excalidraw` file or export it as an image.

## Configuration

### Where drawings are kept

Excalidraw keeps the current drawing in the browser's local storage. It is lost if the visitor clears site data, so save important drawings to a file.

### Services that Excalidraw hosts

The published image is built with the settings of excalidraw.com. Live collaboration, shareable links and the shape library browser connect the visitor's browser to servers hosted by Excalidraw, such as `oss-collab.excalidraw.com` and `json.excalidraw.com`. The template cannot change these addresses. Drawing, saving to a file and exporting do not use them.

### The image version

Excalidraw publishes only the tag `latest` on Docker Hub. The template pins the image by digest, and Renovate proposes a new digest in a pull request.

## Troubleshooting

### The page shows 502 or does not load

Open the `excalidraw` service in Zeabur OSS. Check that **Overview** shows its replica as ready, then read the **Logs** tab. If the replica is not ready, open **Deployments** and switch to **Events**. If Events show `OOMKilled`, the service ran out of memory. Raise **Maximum memory** under **Settings** → **Compute**. If the domain or the certificate stays pending, see [Troubleshooting](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting) on the domains page.

See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/) in the Zeabur OSS docs.

### A drawing disappeared

Drawings live in the browser that made them. Open the domain in the same browser and profile. A drawing saved to a file can be opened again with the menu.
