{
  description = "Zeabur Catalog: tested Kubernetes components and application templates, with their schema and tools";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
    flake-utils.url = "github:numtide/flake-utils";
    # The nightly of rust-toolchain.toml.
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    # The base shell of every zeabur-oss repository: Bun, the release tools and the shared linters.
    oss = {
      url = "github:zeabur-oss/.github/ec95bf3a8bea0839b4d90d03aafc8c1023e9fee8";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    {
      self,
      nixpkgs,
      flake-utils,
      rust-overlay,
      oss,
    }:
    flake-utils.lib.eachDefaultSystem (
      system:
      let
        pkgs = import nixpkgs {
          inherit system;
          overlays = [ rust-overlay.overlays.default ];
        };
        # The nightly, components and targets of rust-toolchain.toml, the same file rustup reads.
        rustToolchain = pkgs.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml;
        # The release version: scripts/ci/release.sh stages VERSION, from the tag, for a release.
        version =
          if builtins.pathExists ./VERSION then
            pkgs.lib.removeSuffix "\n" (builtins.readFile ./VERSION)
          else
            "0.0.0";
        rustPlatform = pkgs.makeRustPlatform {
          cargo = rustToolchain;
          rustc = rustToolchain;
        };
        zeabur-catalog = rustPlatform.buildRustPackage {
          pname = "zeabur-catalog";
          inherit version;
          # Changing a component or its hash does not change the fetch tool.
          src = pkgs.lib.fileset.toSource {
            root = ./.;
            fileset = pkgs.lib.fileset.unions [
              ./.cargo
              ./Cargo.toml
              ./Cargo.lock
              ./crates
            ];
          };
          cargoLock.lockFile = ./Cargo.lock;
          cargoBuildFlags = [
            "-p"
            "zeabur-catalog"
          ];
          # kube's rustls uses aws-lc-rs; nixpkgs' cargo hook links aws-lc-sys to the system AWS-LC.
          nativeBuildInputs = [ pkgs.pkg-config ];
          buildInputs = [ pkgs.aws-lc ];
          doCheck = false;
        };
        # The commit the static API names. A build from a dirty checkout names its HEAD, as
        # `git rev-parse HEAD` does.
        commit = self.rev or (pkgs.lib.removeSuffix "-dirty" (self.dirtyRev or ""));
        # Each component owns its fixed output. Include the YAML hash in its name so
        # changing a pin without updating the hash cannot reuse a stale store path.
        componentIds = builtins.attrNames (
          pkgs.lib.filterAttrs (_: type: type == "directory") (builtins.readDir ./components)
        );
        componentCharts =
          id:
          let
            file = ./components + "/${id}/component.yaml";
            key = builtins.substring 0 16 (builtins.hashFile "sha256" file);
            hash = ./nix/charts + "/${id}.hash";
          in
          pkgs.stdenvNoCC.mkDerivation {
            name = "catalog-charts-${id}-${key}";
            nativeBuildInputs = [
              zeabur-catalog
              pkgs.kubernetes-helm
              pkgs.curl
            ];
            SSL_CERT_FILE = "${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt";
            impureEnvVars = pkgs.lib.fetchers.proxyImpureEnvVars;
            outputHashMode = "recursive";
            outputHashAlgo = "sha256";
            outputHash =
              if builtins.pathExists hash then
                pkgs.lib.removeSuffix "\n" (builtins.readFile hash)
              else
                throw "Run scripts/update-charts-hash.sh ${id} and git add nix/charts/${id}.hash";
            buildCommand = ''
              export HOME=$TMPDIR
              bash ${./scripts/fetch-component.sh} ${file} "$out"
            '';
          };
        # A chart or URL shared by components must have identical contents.
        charts = pkgs.runCommand "catalog-charts" { } ''
          mkdir "$out"
          for cache in ${pkgs.lib.escapeShellArgs (map componentCharts componentIds)}; do
            (cd "$cache"
              find . -type f -print0 | while IFS= read -r -d "" file; do
                if test -f "$out/$file"; then
                  cmp "$file" "$out/$file"
                else
                  install -Dm644 "$file" "$out/$file"
                fi
              done
            )
          done
        '';
        # The static API of the release: api-v<N>.tar.gz holds this directory. It renders from
        # the charts only; a chart or manifest that is not there fails the build.
        api =
          pkgs.runCommand "catalog-api-${version}"
            {
              nativeBuildInputs = [
                zeabur-catalog
                pkgs.kubernetes-helm
              ];
            }
            ''
              export HOME=$TMPDIR
              cp -r ${charts} $TMPDIR/cache
              chmod -R u+w $TMPDIR/cache
              cd ${self}
              zeabur-catalog api --version ${version} --commit ${commit} \
                --cache $TMPDIR/cache --offline --out $out
            '';
        # The check tier runs this API server with etcd and no nodes. Keep its minor
        # equal to the RKE2 release in config/kubernetes.yaml.
        kube-apiserver =
          let
            arch = if pkgs.stdenv.hostPlatform.isAarch64 then "arm64" else "amd64";
            darwin = pkgs.stdenv.hostPlatform.isDarwin;
            version = if darwin then "1.37.0" else "1.37.2";
            # Kubernetes publishes server binaries for Linux. Kubebuilder's
            # envtest release provides a native binary on macOS.
            src = pkgs.fetchurl (
              if darwin then
                {
                  url = "https://github.com/kubernetes-sigs/controller-tools/releases/download/envtest-v${version}/envtest-v${version}-darwin-${arch}.tar.gz";
                  sha256 =
                    {
                      amd64 = "76d90e9f2596194175ebc8e389a3bd8ed7416a51f397fc775f927892b4b89fa6";
                      arm64 = "23cb186d265b8c7d6cd9934f03731b4981e2c06f0fbaccc6d4803958d030fba0";
                    }
                    .${arch};
                }
              else
                {
                  url = "https://dl.k8s.io/release/v${version}/bin/linux/${arch}/kube-apiserver";
                  sha256 =
                    {
                      amd64 = "b87e5a91107cf994bfa38c6c1b28eb39f01fc040734ec9942c22738bc8b8f34b";
                      arm64 = "2047937c4733260d4c3998eb8316bd93686bd13ecfe6b77f8836c6aace6f4011";
                    }
                    .${arch};
                }
            );
          in
          pkgs.runCommand "kube-apiserver-${version}" { } (
            if darwin then
              ''
                tar -xf ${src}
                install -D -m 0755 controller-tools/envtest/kube-apiserver $out/bin/kube-apiserver
              ''
            else
              "install -D -m 0755 ${src} $out/bin/kube-apiserver"
          );
      in
      {
        packages = {
          inherit
            zeabur-catalog
            kube-apiserver
            charts
            api
            ;
          # The bundle that a release publishes: the test kit for a reader of the catalog, with
          # no catalog data, which the API holds (scripts/ci/release.sh checks this).
          release = pkgs.runCommand "catalog-release" { nativeBuildInputs = [ zeabur-catalog ]; } ''
            cp -r ${self} src
            chmod -R u+w src
            cd src
            zeabur-catalog crosscheck --out crosscheck.json
            tar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner --mode=u+w,go-w,a+rX \
              -c crosscheck.json conformance schema/v3/select-case.schema.json \
              schema/v3/template-case.schema.json LICENSE README.md |
              gzip -9n > bundle.tar.gz
            mkdir $out
            cp bundle.tar.gz $out/
          '';
        };

        devShells.default = pkgs.mkShell {
          inputsFrom = [ oss.devShells.${system}.base ];
          packages =
            with pkgs;
            [
              rustToolchain
              cargo-deny
              cargo-nextest
              kubectl
              kubeconform
              kind
              kube-apiserver
              etcd
              # The check tier's API server signs ServiceAccount tokens with a key it makes.
              openssl
              victoriametrics
              yq-go
              # Pattern rules (scripts/ci/patterns.sh)
              ripgrep
            ]
            ++ pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux [ pkgs.inotify-tools ];
          RUST_SRC_PATH = "${rustToolchain}/lib/rustlib/src/rust/library";
          # The pre-commit hook checks formatting (scripts/hooks/pre-commit).
          shellHook = ''
            git rev-parse --git-dir >/dev/null 2>&1 && git config core.hooksPath scripts/hooks
          '';
        };
      }
    );
}
