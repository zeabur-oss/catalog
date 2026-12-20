# Build the cache used by zeabur-catalog api --offline. Only upstream file
# digests are fixed outputs. The cache layout itself is an ordinary build.
{ pkgs, components }:
let
  inherit (pkgs) lib;
  # Parse YAML with the same yq as the development shell. Read only the pins
  # into Nix, so e.g. an edit to chart values does not change any download.
  pins =
    pkgs.runCommandLocal "catalog-pins.json"
      {
        nativeBuildInputs = [
          pkgs.yq-go
          pkgs.jq
        ];
      }
      ''
        set -o pipefail
        yq -o=json -I=0 '.releases[] | select(.type != "inline") |
          pick(["type", "repo", "chart", "chartDigest", "version", "urls", "urlDigests"])' \
          ${components}/*/component.yaml | jq -s . > "$out"
      '';

  sha256 =
    digest:
    if builtins.match "sha256:[0-9a-f]{64}" digest == null then
      throw "Expected a pinned SHA-256 digest, got ${digest}"
    else
      lib.removePrefix "sha256:" digest;

  fetch =
    name: digest: tool: command:
    pkgs.runCommand name
      {
        nativeBuildInputs = [ tool ];
        SSL_CERT_FILE = "${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt";
        impureEnvVars = lib.fetchers.proxyImpureEnvVars;
        outputHashMode = "flat";
        outputHashAlgo = "sha256";
        outputHash = sha256 digest;
      }
      ''
        export HOME=$TMPDIR
        ${command}
      '';

  # chartDigest pins the OCI manifest. Read the verified manifest to find
  # the chart blob, which can be preceded by a provenance layer.
  ociChart =
    r:
    let
      repo = lib.removePrefix "oci://" r.chart;
      ref = digest: lib.escapeShellArg "${repo}@${digest}";
      manifest = fetch "helm-manifest.json" r.chartDigest pkgs.crane ''
        crane manifest ${ref r.chartDigest} > "$out"
      '';
      layers = builtins.filter (
        layer: layer.mediaType == "application/vnd.cncf.helm.chart.content.v1.tar+gzip"
      ) (lib.importJSON manifest).layers;
      digest =
        if builtins.length layers == 1 then
          (builtins.head layers).digest
        else
          throw "Expected exactly one Helm chart layer in ${r.chart}";
    in
    fetch "helm-chart.tgz" digest pkgs.crane ''
      crane blob ${ref digest} > "$out"
    '';

  # Helm resolves index.yaml and relative URLs. Nix checks the archive bytes.
  httpChart =
    r:
    fetch "helm-chart.tgz" r.chartDigest pkgs.kubernetes-helm ''
      helm pull ${
        lib.escapeShellArgs [
          r.chart
          "--repo"
          r.repo
          "--version"
          r.version
        ]
      }
      mv -- *.tgz "$out"
    '';

  # Match Cache::chart in render.rs, including the NUL separators.
  chart =
    r:
    let
      repo = r.repo or "";
      archive = if repo == "" then ociChart r else httpChart r;
    in
    ''
      key=$(printf '%s\0%s\0%s\0%s' ${
        lib.escapeShellArgs [
          repo
          r.chart
          r.version
          r.chartDigest
        ]
      } | sha256sum)
      put ${archive} "charts/''${key%% *}/chart.tgz"
    '';

  manifests =
    r:
    if builtins.length r.urls != builtins.length r.urlDigests then
      throw "Each manifest URL needs a digest"
    else
      lib.concatStrings (
        lib.imap0 (
          i: template:
          let
            url = builtins.replaceStrings [ "{version}" ] [ r.version ] template;
            file = pkgs.fetchurl {
              inherit url;
              sha256 = sha256 (builtins.elemAt r.urlDigests i);
            };
          in
          ''
            put ${file} manifests/${builtins.hashString "sha256" url}
          ''
        ) r.urls
      );

  render =
    r:
    if r.type == "helm" then
      chart r
    else if r.type == "manifest" then
      manifests r
    else
      throw "Unknown release type: ${r.type}";
in
pkgs.runCommand "catalog-charts" { } ''
  mkdir "$out"
  put() {
    if test -e "$out/$2"; then
      cmp "$1" "$out/$2"
    else
      install -Dm644 "$1" "$out/$2"
    fi
  }
  ${lib.concatMapStrings render (lib.importJSON pins)}
''
