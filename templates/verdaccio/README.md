## Introduction

[Verdaccio](https://verdaccio.org/) is a private npm registry. You publish your own packages to it and install them with npm, pnpm, Yarn or Bun. It also passes on the packages of npmjs.org and keeps a copy of them, so one registry address is enough.

This template runs one Verdaccio behind your domain, with the packages on a volume. The user `admin` exists, nobody can sign up, and people must sign in to see or install packages.

## Getting started

1. In Zeabur OSS, open the `verdaccio` service. When **Overview** shows its replica as ready, the registry is up. Its domain is on the **Networking** tab under **Public domains**, for example `npm.example.com`.
2. Get the password of `admin`. Open **Variables** and click the eye icon next to `ADMIN_PASSWORD`. Without Zeabur OSS, read Secret `verdaccio-secrets`, key `password`, with kubectl:

   ```sh
   kubectl -n <namespace> get secret verdaccio-secrets -o jsonpath='{.data.password}' | base64 -d
   ```

3. Sign in on your computer. Enter the user `admin` and the password:

   ```sh
   npm login --registry https://npm.example.com
   ```

4. Publish a package. In its folder, with a name such as `@yourcompany/hello` in `package.json`, run:

   ```sh
   npm publish --registry https://npm.example.com
   ```

5. Install it in a project. Put this line into the file `.npmrc` of the project, so that npm always uses your registry:

   ```ini
   registry=https://npm.example.com/
   ```

   ```sh
   npm install @yourcompany/hello
   ```

Open the domain in your browser and sign in as `admin` to see your packages. Apps and build jobs in the same project can also use the address `http://verdaccio:4873`.

## Configuration

### Use the registry in CI

`npm login` writes a token into the file `~/.npmrc` of your computer, in the line that ends with `_authToken=...`. Save the token as a secret variable of your CI, for example `NPM_TOKEN`, and put these lines into the `.npmrc` of the project:

```ini
registry=https://npm.example.com/
//npm.example.com/:_authToken=${NPM_TOKEN}
```

### Add a user

Open the **Terminal** of the `verdaccio` service and run this with the new name and password:

```sh
node -e 'const [name, password] = process.argv.slice(1);
require("fs").appendFileSync("/verdaccio/storage/htpasswd", name + ":" +
  require("/usr/local/lib/node_modules/verdaccio/node_modules/bcryptjs").hashSync(password, 10) + "\n")' \
  alice 'her-password'
```

The user can sign in at once.

### Change the password of admin

Change `password` in Secret `verdaccio-secrets` and restart the service. Tokens that were made with the old password stop working.

### Keep a scope private

By default, Verdaccio also asks npmjs.org for packages with your names. To stop this for your scope, open the project's **Objects** page, open ConfigMap `verdaccio-config`, switch to the YAML view and click **Edit**. Add this entry as the first one under `packages`, review and apply, then restart the `verdaccio` service:

```yaml
      '@yourcompany/*':
        access: $authenticated
        publish: $authenticated
        unpublish: $authenticated
```

See [Protecting packages](https://verdaccio.org/docs/packages).

### Let everyone install packages

In the same ConfigMap, change `access: $authenticated` to `access: $all`. People still have to sign in to publish.

### Back up and restore

- Volume `verdaccio-storage` at `/verdaccio/storage` — Packages in `data` and user accounts in `htpasswd`.
- Secret `verdaccio-secrets` — Changing `password` invalidates tokens made with the old admin password.

Pause publishing before copying the registry.

Download an existing private package version without upstream access and compare its checksum.

[How to back up and restore a template](https://oss.zeabur.com/docs/catalog/use-the-catalog/back-up-and-restore/)

## Troubleshooting

### npm reports E401 or "authorization required"

You are not signed in to this registry. Run `npm login` again with `--registry` and your domain. In CI, check that `NPM_TOKEN` is set and that the address in `.npmrc` matches your domain.

### npm publish reports "You cannot publish over the previously published versions"

This version is already in the registry. Raise `version` in `package.json` and publish again.

### The page shows 502 or does not load

Open the `verdaccio` service in Zeabur OSS. Check that **Overview** shows its replica as ready, then read the **Logs** tab. If the replica is not ready, open **Deployments** and switch to **Events**. If Events show `OOMKilled`, the service ran out of memory. Raise **Maximum memory** under **Settings** → **Compute**. If the domain or the certificate stays pending, see [Troubleshooting](https://oss.zeabur.com/docs/zeabur/configure/domains/#troubleshooting) on the domains page.

See [Adjust replicas, resources, and health checks](https://oss.zeabur.com/docs/zeabur/configure/service-settings/) and [View logs, events, and usage, and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/) in the Zeabur OSS docs.
