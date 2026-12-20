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
      url = "github:zeabur-oss/.github/268f8b9e4f044aa402cf3a01710c76fcac14c786";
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
        # The image of the component Job, by digest: scripts/ci/release.sh stages JOB_IMAGE for a
        # release, after the release workflow published the image.
        jobImage =
          if builtins.pathExists ./JOB_IMAGE then
            pkgs.lib.removeSuffix "\n" (builtins.readFile ./JOB_IMAGE)
          else
            null;
        rustPlatform = pkgs.makeRustPlatform {
          cargo = rustToolchain;
          rustc = rustToolchain;
        };
        # One binary of the workspace. Catalog data changes do not require recompiling it.
        binary =
          name:
          rustPlatform.buildRustPackage {
            pname = name;
            inherit version;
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
              name
            ];
            # kube's rustls uses aws-lc-rs; nixpkgs' cargo hook links aws-lc-sys to the system AWS-LC.
            nativeBuildInputs = [ pkgs.pkg-config ];
            buildInputs = [ pkgs.aws-lc ];
            doCheck = false;
          };
        zeabur-catalog = binary "zeabur-catalog";
        zeabur-catalog-job = binary "zeabur-catalog-job";
        # The image of the component Job: the program with the helm, kubectl and curl of
        # flake.lock. It runs as 65532, the user the Job's Pod names.
        catalog-job-image = pkgs.dockerTools.buildLayeredImage {
          name = "catalog-job";
          tag = version;
          contents = [
            zeabur-catalog-job
            pkgs.kubernetes-helm
            pkgs.kubectl
            pkgs.curl
            pkgs.cacert
          ];
          config = {
            Entrypoint = [ "/bin/zeabur-catalog-job" ];
            User = "65532:65532";
            Env = [
              "SSL_CERT_FILE=/etc/ssl/certs/ca-bundle.crt"
              "HOME=/tmp"
            ];
          };
        };
        # The commit the static API names. A build from a dirty checkout names its HEAD, as
        # `git rev-parse HEAD` does.
        commit = self.rev or (pkgs.lib.removeSuffix "-dirty" (self.dirtyRev or ""));
        charts = import ./nix/charts.nix {
          inherit pkgs;
          components = ./components;
        };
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
                ${pkgs.lib.optionalString (jobImage != null) "--job-image ${jobImage}"} \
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
            zeabur-catalog-job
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
        }
        // pkgs.lib.optionalAttrs pkgs.stdenv.hostPlatform.isLinux { inherit catalog-job-image; };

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
