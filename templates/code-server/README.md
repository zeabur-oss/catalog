## Introduction

[code-server](https://github.com/coder/code-server) runs Visual Studio Code on a remote server so you can edit code, install extensions from Open VSX, and use an integrated terminal directly in your browser.

This template runs one password-protected `code-server` instance behind HTTPS and stores `/home/coder` (your `/home/coder/workspace` folder, editor settings, and installed extensions) on a `10Gi` PersistentVolumeClaim.

## Getting started

1. In Zeabur OSS, open the `code-server` service. When **Overview** shows its replica as ready, the service is up. Its domain is on the **Networking** tab under **Public domains**; it is the domain you entered in the install form.
2. Read the generated sign-in password from Secret `code-server-secrets`, key `password`. Open **Variables** and click the eye icon next to `PASSWORD`. Without Zeabur OSS, read Secret `code-server-secrets`, key `password`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret code-server-secrets -o jsonpath='{.data.password}' | base64 -d
   ```

3. Open `https://<your domain>/` in your browser, paste the password, and start working in `/home/coder/workspace`.

## Configuration

### Install tools without sudo or apt

This template runs under the Restricted Pod Security Standard with a read-only root filesystem, so `sudo` and `apt` are disabled. Tools such as `git`, `git-lfs`, `curl`, `wget`, `ssh`, `zsh`, `vim`, and `nano` are preinstalled. To add language runtimes or CLIs (such as `uv`, `rustup`, `fnm`, or `mise`), install them into `/home/coder` (for example `~/.local/bin`) so they persist across restarts without root privileges.

### Preview a local dev server

When you start a web server inside the integrated terminal (for example on port `3000`), open `https://<your domain>/proxy/3000/` in your browser to reach it through your authenticated `code-server` session. See [Accessing web services](https://coder.com/docs/code-server/guide#accessing-web-services).

### Rotate the sign-in password

Update key `password` in Secret `code-server-secrets`, then restart the `code-server` service so the Pod loads the new environment variable.

### Back up and restore

- Volume `code-server-data` at `/home/coder` — Workspaces, editor settings and extensions.
- Secret `code-server-secrets` — `password` grants access to the editor.

Save open files before stopping the editor.

Reopen a project and check its files and extensions.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

## Troubleshooting

### The page shows 502 or does not load

In Zeabur OSS, open the `code-server` service. Check that **Overview** shows its replica as ready, then read the **Logs** tab. If the replica keeps restarting, open **Deployments**, then **Events**. If the events show `OOMKilled` (common with heavy language servers), raise **Maximum memory** in **Settings** → **Compute**. See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/).

If the domain or its certificate stays pending, see [Add public domains and HTTPS](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting).

### sudo or apt-get fails with Operation not permitted or Read-only file system

Privilege escalation is turned off (`allowPrivilegeEscalation: false`) and `/` is mounted read-only. Install user-space packages and language version managers under `/home/coder` instead of modifying system directories.
