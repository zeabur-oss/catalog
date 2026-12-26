English | [繁體中文](README.zh-TW.md) | [简体中文](README.zh-CN.md)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/cover-dark.avif">
  <img alt="Zeabur Catalog: every template is installed and tested first. It just runs. Logos of WordPress, n8n, Ghost, Uptime Kuma, Vaultwarden, Umami, Gitea, Ollama, SearXNG and ntfy." src="docs/images/cover-light.avif">
</picture>

# Zeabur Catalog

One-click templates for your own server: n8n, WordPress, Dify, OpenClaw and more, each installed
and tested before it ships. It is the open-source counterpart of Zeabur's template
marketplace.

## Using Zeabur OSS?

The catalog is already built into Zeabur OSS. In a project, select **Add** → **App template**, pick
an application and deploy it. See
[Deploy from an application template](https://oss.zeabur.com/docs/zeabur/deploy/templates/) in
the Zeabur OSS docs.

Coming from Zeabur? [Templates from Zeabur](docs/get-started/zeabur-com-templates.mdx)
lists the catalog template for each popular Zeabur template. The
[Zeabur OSS docs](https://oss.zeabur.com/docs/zeabur/) cover moving your services to your own
server.

If you use Zeabur OSS, you can stop reading here.

## What it does for you

- **Tested before it ships.** Before any change to a template is merged, CI installs it on a
  Kubernetes cluster and checks that the application answers.
- **Fixed versions.** Each template pins its images, so the same template installs the same
  application every time. A new version arrives when you upgrade Zeabur OSS.
- **Passwords generated for you.** Passwords and keys are generated when you deploy and stored as
  Kubernetes Secrets, never written into the template.
- **Known resource needs.** Each template states the CPU and memory it needs, and runs without
  root where the application allows.

## Use it on its own

Without Zeabur OSS, the catalog is tested component and template data for Kubernetes clusters, with
one signed bundle and a static API per release. A component is installed once for the whole
cluster and used by every project; a template is installed per project and can be installed many
times.

- **Components** are what a cluster administrator installs once per cluster:
  ingress, certificates, metrics, database operators. For each capability the
  catalog says which upstream chart, which version, which values, and why.
- **Templates** are applications a project member installs into one namespace:
  n8n, Dify, WordPress, PostgreSQL. Each pins its images, sets
  resource requests and limits, and runs under the Restricted Pod Security
  Standard where the application allows it. A template names the components
  it needs in `requires`.

The catalog is data. CI installs and tests every component and template, and
each release publishes one signed bundle and a static API that any tool can read to generate
`helm install` commands, Flux or Argo CD manifests, k3s `HelmChart` objects or
template installs.

[Zeabur OSS](https://github.com/zeabur-oss/zeabur) reads this catalog to suggest what
a cluster is missing; it never installs components itself.

### Layout

```text
components/<id>/component.yaml            One upstream; provides names its capability
components/<id>/README*.md                Its READMEs: README.md, README.zh-TW.md, README.zh-CN.md
templates/<id>/template.yaml              one application: inputs, security
templates/<id>/manifests.yaml             its Kubernetes objects
schema/v4/                                JSON Schemas for both, generated from crates/
config/licenses.yaml                      OSI-approved SPDX identifiers; opt-in-only exceptions
config/kubernetes.yaml                    Kubernetes versions; kind node version for e2e
config/budget.yaml                        memory budget of one node for the listed components (MiB)
crates/zeabur-catalog-e2e/                  Rust cluster tests and optional subject fixtures
conformance/                              test cases for installers and template clients
measurements/                             idle memory and CPU, in the release files only
crates/                                   the format types and the `zeabur-catalog` command (Rust)
docs/                                     the documentation
```

Both kinds of file share one envelope:

```yaml
apiVersion: catalog.zeabur.com/v4
kind: Component                   # or Template
metadata:
  name: Traefik Proxy
  license: MIT                    # SPDX
  homepage: https://traefik.io/traefik/
requires: [{capability: certificates}]   # or {component: <id>}
inputs: []
groups: []
```

Components and templates share top-level `inputs` and `groups`. A component patch names a `release`. A template patch names only its object in `target`. Render checks read exceptions from `config/lint.yaml`, which stays out of the API.

The directory name is the ID: `components/traefik/` is `traefik`, `templates/n8n/` is
`n8n`. A component names the capability it offers in `provides`, such as
`provides: {capability: ingress}`. No component ID is also a template ID.

## Documentation

For Zeabur OSS users:

- [Deploy from an application template](https://oss.zeabur.com/docs/zeabur/deploy/templates/) and
  [view and install cluster components](https://oss.zeabur.com/docs/zeabur/cluster/components/), in the Zeabur OSS docs
- [Templates from Zeabur](docs/get-started/zeabur-com-templates.mdx)
- [Template list](docs/reference/templates.mdx)

For using the catalog on its own:

- [Install a component](docs/use-the-catalog/install-a-component.mdx), [deploy a template](docs/use-the-catalog/deploy-a-template.mdx), [change settings](docs/use-the-catalog/change-settings.mdx), [upgrade](docs/use-the-catalog/upgrade.mdx), [remove](docs/use-the-catalog/remove.mdx), [packaged components](docs/use-the-catalog/packaged-components.mdx) and [when something fails](docs/use-the-catalog/troubleshoot.mdx)
- The [`zeabur-catalog` skill](skills/zeabur-catalog/SKILL.md) for a coding agent
- [Components](docs/reference/components.mdx), [templates](docs/reference/templates.mdx) and [distributions](docs/reference/distributions.mdx)
- [Component format](docs/reference/component-format.mdx) and [template format](docs/reference/template-format.mdx)
- [Template standards](docs/reference/template-standards.mdx)
- [Releases and the API](docs/reference/releases.mdx)
- [Add a component](docs/contribute/add-component.mdx), [add a template](docs/contribute/add-template.mdx) and [tests and CI](docs/contribute/tests.mdx)

## License

The tools and original files are licensed under Apache-2.0. Each upstream,
application, image and chart keeps its own license, named in
`metadata.license`. Some use source-available licenses such as BUSL-1.1 or
SSPL; those components are opt-in only, and those templates name and link the
license in a comment at the top of `template.yaml`. Contributions use the
[Developer Certificate of Origin](https://developercertificate.org/); see
[CONTRIBUTING.md](CONTRIBUTING.md).
