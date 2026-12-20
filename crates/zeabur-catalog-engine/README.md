# zeabur-catalog-engine

What an install of Zeabur Catalog does, decided from the files that `zeabur-catalog-format`
reads. Zeabur and the catalog's own tests call the same code.

- `template`: the objects of a template for one namespace. It follows
  [the rules for clients](https://github.com/zeabur-oss/catalog/blob/main/docs/reference/template-clients.mdx),
  and the tests run the cases in `conformance/template/`.
- `apply`: the next step of a plan, written to the cluster: namespaces first, a dry run before
  each write, deletes with a `uid` precondition, and each write's `uid`, `resourceVersion` and
  `generation`.
- `applyset`: the kubectl ApplySet of an inline or manifest release: its parent Secret, the
  label on each member and the group-kinds and namespaces the parent lists.
- `cluster`: the calls the engine makes to a cluster, which the caller implements over its own
  client: discovery, reads, Secret values, server-side apply, forced only where the caller takes
  fields over, the apply of the person's layer and deletes with preconditions.
- `detect`: which capabilities a cluster already has, from each component's `detection`.
- `digest`: the `sourceDigest` of a component or template directory, Go's `dirhash` `h1:`.
- `facts`: what the engine reads of a whole cluster: the facts that detect components, the
  served resources and the platform of the nodes.
- `inputs`: the values an install starts from: the person's layer of each chart release and the
  value of each Secret key, given, kept on the cluster or generated, with free Service addresses
  for `generate: {type: clusterIP}`.
- `install`: what installing or removing a component writes: the components it needs first, the
  refusals and warnings, and the steps that write again what other components add to a release.
  The caller passes its own steps and the labels of the namespaces.
- `installed`: what is installed of a component, its version and who manages it, and the
  steps the engine has not started.
- `kube_version`: whether a component's `kubeVersion` range admits a Kubernetes version.
- `namespace`: the namespaces Kubernetes keeps for itself.
- `objects`: the labels, annotations and field manager an install writes, the K3s/RKE2
  `HelmChart` and `HelmChartConfig`, and the resources discovery serves.
- `plan`: an install or a removal of one component against a cluster: each step's writes and
  state, the health checks that hold the next component, the refusals, and what a removal leaves.
  The person's layer is its own kind of write. Another write is forced only at a place the
  caller takes over. An upgrade deletes the ApplySet members its releases no longer hold.
- `pod_security`: the Pod Security Standards checks of Pod Security Admission, with its messages,
  and the levels as namespace labels name them.
- `progress`: how far a chart, an object or a health check has come.
- `quantity`: the canonical text of a resource quantity, as Kubernetes writes it.
- `readiness`: whether an object has reached the state its spec asks for, as kstatus computes it.
- `settings`: the checks of a release's `settings` schema over the values a person sets.
- `snapshot`: one catalog release, read from the files of its static API. The tests read the
  files in `tests/api/`, from `nix build .#api`.
- `steps`: the objects each release of a component writes, in order, and the files of its
  manifest releases with their digests.
