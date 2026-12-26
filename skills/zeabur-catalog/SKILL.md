---
name: zeabur-catalog
description: Install, change the settings of, upgrade or remove a Zeabur Catalog component or template by hand on a person's cluster, with zeaburctl and kubectl. Use when the person asks for any of these and does not use the Zeabur OSS web interface.
---

# Zeabur Catalog by hand

With the default `helmchart` format, a chart component is a K3s/RKE2 `HelmChart` in `kube-system` that helm-controller runs. The person's settings are the `spec.values` of the `HelmChartConfig` with the same name. Templates are plain objects. The steps are in the guide; this skill says what to check before each write.

Guide: https://github.com/zeabur-oss/catalog/blob/main/docs/use-the-catalog/

Rules for every task:

- Ask which kubeconfig context to use, and pass it to every `kubectl` and `helm` command (`--context`, or `--kube-context` for `helm`).
- Use a `zeaburctl` of the same version as the person's Zeabur OSS: `zeaburctl --version`.
- Run `kubectl diff --server-side --field-manager zeabur -f <file>` before each `apply`, show the person the difference, and wait for a yes.
- Ask the person for the value of each `<name>` placeholder in the output. Put their answer in its place.
- Write only what `zeaburctl` prints. Choose no chart version, edit no `HelmChart` and run no `helm install` of your own.
- The steps after "Install a component" are for the `helmchart` format. For a component installed with `helm`, `flux` or `argocd`, there is no `HelmChart`, `HelmChartConfig` or `helm-install-<name>` Job: change, upgrade or remove it with that tool, and still follow the rules about CRDs, data and asking first.

Use `catalog.zeabur.com/v4` and `/v4/`. Components and templates share top-level `inputs` and `groups`. A component patch names a `release`. A template patch names only its object in `target`. Render checks read exceptions from `config/lint.yaml`, which stays out of the API. For Helm, keep the entire outer list when changing an element. Reuse existing Secret keys and generated values.

## Install a component

Steps: [install-a-component](https://github.com/zeabur-oss/catalog/blob/main/docs/use-the-catalog/install-a-component.mdx).

1. If the cluster is K3s or RKE2 and the component is one the distribution packages (Traefik, metrics-server), read [packaged-components](https://github.com/zeabur-oss/catalog/blob/main/docs/use-the-catalog/packaged-components.mdx). Turning the packaged one off deletes its CRDs and objects: ask first.
2. If the file names a `requires` component the cluster lacks, install it first.
3. Ask for the format: `helmchart` on K3s and RKE2, `flux` or `argocd` when the cluster is managed by them, else `helm`.
4. Check that nobody else installed it. Run `kubectl get helmchart -n kube-system <name>` if the cluster has that kind, and `helm list -A`. If a `HelmChart` exists and `app.kubernetes.io/managed-by` is not `zeabur`, or a Helm release of the same chart exists with no `HelmChart`, someone else owns it: stop and ask.
5. Install and check it, by format:
   - `helmchart`: diff and apply. A first install can report `no matches for kind` for objects of the chart's CRDs: wait for the Job, then diff and apply again. Check that the Job `helm-install-<name>` is `Complete`.
   - `helm`: show the person the printed commands, and run them after a yes. Check that `helm status <name> -n <ns>` says `deployed`.
   - `flux`: commit the output to the repository the cluster reads, after a yes. Check that the `HelmRelease` is `Ready`.
   - `argocd`: commit the output the same way. Check that the `Application` is `Synced` and `Healthy`.
6. Check that the pods run.

## Change settings

Steps: [change-settings](https://github.com/zeabur-oss/catalog/blob/main/docs/use-the-catalog/change-settings.mdx).

1. Write to the `HelmChartConfig` `spec.values`, and set `spec.failurePolicy: retry` there too (`abort` if the API server refuses `retry`). Leave the `HelmChart` alone and run no `helm upgrade`: helm-controller overwrites it on the next change.
2. Read the owners first: `kubectl -n kube-system get helmchartconfig <name> -o yaml --show-managed-fields`. `zeabur-settings` is Zeabur OSS's. Keep the keys another manager owns, and add yours.
3. On a conflict, show it and ask. Use `--force-conflicts` only after a yes.
4. After the apply, check that a new `helm-install-<name>` Job is `Complete`.

## Upgrade

Steps: [upgrade](https://github.com/zeabur-oss/catalog/blob/main/docs/use-the-catalog/upgrade.mdx).

1. Check that no `HelmChart` has a failing Job: [troubleshoot](https://github.com/zeabur-oss/catalog/blob/main/docs/use-the-catalog/troubleshoot.mdx).
2. Show the person the diff of the export, read the upstream notes for the new version, and ask whether a backup exists.
3. If the chart has a `crds/` directory, apply its new CRDs before the chart. Helm never upgrades them. Skip this for Argo CD, which syncs the CRDs it renders.
4. For a template, remove the generated Secrets from the new export before you apply it. If the export changes the image of a finished `Job`, the apply fails with `field is immutable`: tell the person what the `Job` does, and delete it only after a yes. Remove an unchanged `Job` from the export.

## Remove

Steps: [remove](https://github.com/zeabur-oss/catalog/blob/main/docs/use-the-catalog/remove.mdx).

1. Refuse to go on while another installed component needs it, objects of its custom resources exist outside its namespaces, or volumes use its CSI drivers. Name them.
2. Delete the objects of the export that are not Namespaces, CRDs or Secrets (a StorageClass or NetworkPolicy of an inline release too), then the `HelmChartConfig` and the `HelmChart`. Keep the namespace, CRDs, Secrets, volumes and the `leftovers` of the component file; list them for the person and delete one only on their word.
3. A template's `kubectl delete -f` deletes its volumes and data: ask first, and name the volumes.

## When a Job fails

Steps: [troubleshoot](https://github.com/zeabur-oss/catalog/blob/main/docs/use-the-catalog/troubleshoot.mdx).

1. Read `kubectl -n kube-system logs job/helm-install-<name>`. Show the person Helm's error.
2. The release stays as it was because of `failurePolicy: retry` or `abort`. A `HelmChartConfig` needs its own `failurePolicy`, or its Job runs with `reinstall`, which uninstalls the component.
3. Run `helm -n <ns> history <name>`. If no revision is `failed`, fix the cause, then apply the fix or delete the Job. If the last revision is `failed` and the policy is `retry`, apply the fix. With `abort`, no fix of the values starts an install: roll back to the last good revision (`helm rollback`) or, after a failed first install, `helm uninstall`, and then delete the Job. Ask before either.
