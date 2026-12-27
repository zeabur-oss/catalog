#!/usr/bin/env bash
# Cluster setup for the disposable e2e runner. Sourced by e2e.sh.
# shellcheck shell=bash
# e2e.sh sets the work directory and kind cluster name.
# shellcheck disable=SC2154

pin() {
  yq -er "$1" config/kubernetes.yaml
}

# Files by their SHA-256, which every read checks. e2e-files.sh fills it.
kept="$HOME/.cache/catalog/cluster"

download() {
  local url=$1 sha=$2 file=$3
  if [[ -f $kept/$sha ]]; then
    cp "$kept/$sha" "$file"
  else
    curl -fsSL --connect-timeout 15 --max-time 300 --retry 7 --retry-max-time 300 -o "$file" "$url" || {
      echo "Could not download $url (300 s per attempt). Check connectivity and retry with the same pins." >&2
      return 1
    }
  fi
  printf '%s  %s\n' "$sha" "$file" | sha256sum --check
}

helm_controller_manifest() {
  download "https://github.com/k3s-io/helm-controller/releases/download/$(pin '.helmController.version')/deploy-cluster-scoped.yaml" \
    "$(pin '.helmController.sha256')" "$1"
}

k3s_install_script() {
  local version
  version=$(pin '.k3s.version')
  download "https://raw.githubusercontent.com/k3s-io/k3s/${version//+/%2B}/install.sh" "$(pin '.k3s.installScript')" "$1"
}

local_path_manifest() {
  download "https://raw.githubusercontent.com/rancher/local-path-provisioner/$(pin '.rke2.localPath.version')/deploy/local-path-storage.yaml" \
    "$(pin '.rke2.localPath.sha256')" "$1"
}

helm_controller() {
  helm_controller_manifest "$work/helm-controller.yaml"
  kubectl apply --server-side -f "$work/helm-controller.yaml"
  kubectl -n helm-controller rollout status deployment/helm-controller --timeout=5m
}

start_kind() {
  local nodes=$1 config="$work/kind.yaml" mirror='' index role
  if [[ -n ${ZEABUR_REGISTRY_MIRRORS:-} ]]; then
    kind_mirrors
    mirror="$work/certs.d"
  fi
  {
    printf 'apiVersion: kind.x-k8s.io/v1alpha4\nkind: Cluster\nnodes:\n'
    for ((index = 0; index < nodes; index++)); do
      role=worker
      if (( index == 0 )); then role=control-plane; fi
      printf '  - role: %s\n' "$role"
      if [[ -n $mirror ]]; then
        cat <<YAML
    extraMounts:
      - hostPath: $mirror
        containerPath: /etc/containerd/certs.d
        readOnly: true
YAML
      fi
    done
    if [[ -n $mirror ]]; then
      # kind's containerd reads no hosts directory by default.
      cat <<'YAML'
containerdConfigPatches:
  - |
    [plugins."io.containerd.grpc.v1.cri".registry]
      config_path = "/etc/containerd/certs.d"
YAML
    fi
  } > "$config"
  kind create cluster --name "$cluster" --image "kindest/node:$(pin '.e2e.version')" \
    --kubeconfig "$KUBECONFIG" --config "$config" --wait 5m
  helm_controller
}

kind_mirrors() {
  local entry registry endpoint endpoint_toml
  local -a mirrors
  IFS=, read -ra mirrors <<< "$ZEABUR_REGISTRY_MIRRORS"
  for entry in "${mirrors[@]}"; do
    entry="${entry#"${entry%%[![:space:]]*}"}"
    entry="${entry%"${entry##*[![:space:]]}"}"
    registry=${entry%%=*}
    endpoint=${entry#*=}
    if [[ $entry != *=* || ! $registry =~ ^[a-zA-Z0-9][a-zA-Z0-9.:-]*$ || -z $endpoint ]]; then
      echo "ZEABUR_REGISTRY_MIRRORS expects registry=endpoint" >&2
      return 2
    fi
    mkdir -p "$work/certs.d/$registry"
    endpoint_toml=$(jq -n --arg endpoint "$endpoint" '$endpoint')
    printf 'server = "https://%s"\n\n[host.%s]\n  capabilities = ["pull", "resolve"]\n' \
      "$registry" "$endpoint_toml" > "$work/certs.d/$registry/hosts.toml"
  done
}

start_host() {
  local distribution=$1 arch
  case $(uname -m) in
    x86_64) arch=amd64 ;;
    aarch64) arch=arm64 ;;
    *) echo "Unsupported host architecture" >&2; return 2 ;;
  esac
  if sudo iptables -S FORWARD | rg -qx -- '-P FORWARD DROP'; then
    echo "Host FORWARD policy is DROP. Remove Docker's rules as e2e.yml does." >&2
    return 1
  fi
  reset_host "$distribution"
  # e2e.sh uses this flag in its EXIT trap.
  # shellcheck disable=SC2034
  host_started=true
  if [[ -r /proc/sys/kernel/apparmor_restrict_unprivileged_unconfined ]] &&
     [[ $(< /proc/sys/kernel/apparmor_restrict_unprivileged_unconfined) == 1 ]]; then
    # The kernel stacks unconfined containers under containerd's profile.
    # Load the profile with the signal rules before containerd adds its own.
    sudo install -m 0644 scripts/ci/cri-containerd.apparmor.d /etc/apparmor.d/cri-containerd.apparmor.d
    sudo apparmor_parser -r /etc/apparmor.d/cri-containerd.apparmor.d
  fi
  case $distribution in
    k3s) start_k3s "$arch" ;;
    rke2) start_rke2 "$arch" ;;
    kubesolo) start_kubesolo "$arch" ;;
  esac
}

start_k3s() {
  local arch=$1 version tag file=k3s
  version=$(pin '.k3s.version')
  tag=${version//+/%2B}
  if [[ $arch != amd64 ]]; then file+="-$arch"; fi
  download "https://github.com/k3s-io/k3s/releases/download/$tag/$file" "$(pin ".k3s.sha256.$arch")" "$work/k3s"
  k3s_install_script "$work/install.sh"
  sudo install -m 0755 "$work/k3s" /usr/local/bin/k3s
  # The catalog installs Traefik and metrics-server itself, unless the run keeps the packaged
  # Traefik.
  local disable=traefik,metrics-server
  if [[ ${ZEABUR_CATALOG_PACKAGED_TRAEFIK:-} == true ]]; then disable=metrics-server; fi
  sudo env INSTALL_K3S_SKIP_DOWNLOAD=true INSTALL_K3S_EXEC="server --disable=$disable" sh "$work/install.sh"
  host_ready /etc/rancher/k3s/k3s.yaml
  rollout kube-system coredns
  rollout kube-system local-path-provisioner
  host_charts
}

start_rke2() {
  local arch=$1 version tag ingress=none
  version=$(pin '.rke2.version')
  tag=${version//+/%2B}
  download "https://github.com/rancher/rke2/releases/download/$tag/rke2.linux-$arch.tar.gz" \
    "$(pin ".rke2.sha256.$arch")" "$work/rke2.tar.gz"
  if [[ ${ZEABUR_CATALOG_PACKAGED_TRAEFIK:-} == true ]]; then ingress=traefik; fi
  printf 'ingress-controller: %s\ndisable: [rke2-metrics-server]\n' "$ingress" > "$work/rke2.yaml"
  sudo tar -xzf "$work/rke2.tar.gz" -C /usr/local
  sudo install -D -m 0600 "$work/rke2.yaml" /etc/rancher/rke2/config.yaml
  sudo systemctl daemon-reload
  sudo systemctl start rke2-server
  host_ready /etc/rancher/rke2/rke2.yaml
  rollout kube-system rke2-coredns-rke2-coredns
  host_charts

  local_path_manifest "$work/local-path.yaml"
  kubectl apply --server-side -f "$work/local-path.yaml"
  kubectl annotate storageclass local-path storageclass.kubernetes.io/is-default-class=true
  rollout local-path-storage local-path-provisioner
}

start_kubesolo() {
  local arch=$1 version
  local config=/var/lib/kubesolo/pki/admin/admin.kubeconfig
  version=$(pin '.kubesolo.version')
  download "https://github.com/portainer/kubesolo/releases/download/$version/kubesolo-$version-linux-$arch.tar.gz" \
    "$(pin ".kubesolo.sha256.$arch")" "$work/kubesolo.tar.gz"
  tar -xzf "$work/kubesolo.tar.gz" -C "$work" kubesolo
  sudo install -m 0755 "$work/kubesolo" /usr/local/bin/kubesolo
  # The API server must reach the kubelet by hostname on the runner's IP.
  local -a addresses
  read -ra addresses <<< "$(hostname -I)"
  rg -v '^127[.]0[.]1[.]1[[:space:]]' /etc/hosts > "$work/hosts" || [[ $? == 1 ]]
  printf '%s %s\n' "${addresses[0]}" "$(hostname)" >> "$work/hosts"
  # Only the destination needs root access.
  # shellcheck disable=SC2024
  sudo tee /etc/hosts < "$work/hosts" >/dev/null
  # These are the process and cgroup settings of KubeSolo's own unit.
  sudo systemd-run --unit=kubesolo -p KillMode=process -p Delegate=yes -p OOMScoreAdjust=-500 \
    /usr/local/bin/kubesolo --path=/var/lib/kubesolo
  host_ready "$config"
  rollout kube-system coredns
  rollout local-path-storage local-path-provisioner
  # KubeSolo's webhook adds kubernetes.io/hostname to the nodeSelector of each new Job.
  # helm-controller then finds its install Job changed and replaces it again and again, so no
  # chart installs. The webhook also sets a Pod's nodeName, so Jobs need no rule. KubeSolo
  # writes its rules again when it starts. zeabur-installer does the same after each start.
  kubectl wait --for=create mutatingwebhookconfiguration/webhook.kubesolo.io --timeout=5m
  kubectl patch mutatingwebhookconfiguration webhook.kubesolo.io --type=json -p '[
    {"op": "test", "path": "/webhooks/0/rules/0/resources", "value": ["pods", "persistentvolumeclaims", "jobs"]},
    {"op": "replace", "path": "/webhooks/0/rules/0/resources", "value": ["pods", "persistentvolumeclaims"]}
  ]'
  helm_controller
}

host_ready() {
  local config=$1 line fd watch_pid
  sudo install -d "$(dirname "$config")"
  # Recheck after inotify registers its watch so an early write cannot be missed.
  exec {fd}< <(exec timeout 300 sudo "$(command -v inotifywait)" --monitor -e close_write,moved_to --format '%f' "$(dirname "$config")" 2>&1)
  watch_pid=$!
  while IFS= read -ru "$fd" line; do
    if [[ $line == "${config##*/}" || $line == "Watches established." ]] && sudo test -s "$config"; then
      break
    fi
  done
  kill "$watch_pid" 2>/dev/null || true
  wait "$watch_pid" 2>/dev/null || true
  exec {fd}<&-
  # Read the distribution config as root and write the copy as the runner.
  (umask 077; sudo cat "$config" | tee "$KUBECONFIG" >/dev/null)
  # The API server can write the admin kubeconfig before it serves; nothing can
  # be watched until it does.
  timeout 300 bash -c 'until kubectl get --raw /readyz >/dev/null 2>&1; do sleep 1; done'
  # The node can register after the API server writes the admin kubeconfig.
  kubectl wait --for=create --for=condition=Ready node --all --timeout=5m
}

rollout() {
  kubectl -n "$1" wait --for=create "deployment/$2" --timeout=5m
  kubectl -n "$1" rollout status "deployment/$2" --timeout=5m
}

host_charts() {
  local chart_list ns chart job
  # Wait for bundled charts before the trial takes its inventory. RKE2's
  # snapshot controller can finish after the node and CoreDNS are ready.
  kubectl wait --for=create --for=condition=Established crd/helmcharts.helm.cattle.io --timeout=5m
  chart_list=$(kubectl get helmcharts.helm.cattle.io -A -o json | jq -r '.items[] | [.metadata.namespace,.metadata.name] | @tsv')
  if [[ -z $chart_list ]]; then return; fi
  while IFS=$'\t' read -r ns chart; do
    job=$(kubectl -n "$ns" wait --for='jsonpath={.status.jobName}' "helmchart/$chart" --timeout=5m -o 'jsonpath={.status.jobName}')
    kubectl -n "$ns" wait --for=create --for=condition=Complete "job/$job" --timeout=5m
  done <<< "$chart_list"
}

reset_host() {
  local failed=0
  case $1 in
    k3s) sudo sh -c '[ ! -x /usr/local/bin/k3s-uninstall.sh ] || /usr/local/bin/k3s-uninstall.sh' || failed=1 ;;
    rke2) sudo sh -c '[ ! -x /usr/local/bin/rke2-uninstall.sh ] || /usr/local/bin/rke2-uninstall.sh' || failed=1 ;;
    kubesolo)
      # KillMode=process can leave containerd shims in the unit's cgroup.
      sudo systemctl kill --signal=KILL kubesolo 2>/dev/null || true
      sudo systemctl stop kubesolo 2>/dev/null || true
      sudo systemctl reset-failed kubesolo 2>/dev/null || true
      ;;
  esac
  if [[ -f /etc/apparmor.d/cri-containerd.apparmor.d ]]; then
    sudo apparmor_parser -R /etc/apparmor.d/cri-containerd.apparmor.d || true
    sudo rm -f /etc/apparmor.d/cri-containerd.apparmor.d || failed=1
  fi
  # The distribution uninstallers can leave Pod mounts and CNI state behind.
  sudo env "PATH=$PATH" bash -s <<'CLEANUP' || failed=1
findmnt -rno TARGET | rg '^(/var/lib/kubesolo|/var/lib/kubelet|/run/netns|/var/run/netns)(/|$)' | sort -r |
  while read -r mount; do umount -l "$mount" || true; done
ip -all netns delete 2>/dev/null || true
ip -j link show | jq -r '.[].ifname' |
  rg '^(cni0|flannel[.][0-9]+|flannel-v6[.][0-9]+|vxlan[.]calico|vxlan-v6[.]calico|cali[0-9a-f]+|veth[0-9a-f]+|kube-ipvs0)$' |
  while read -r link; do ip link delete "$link" || true; done
for family in -4 -6; do
  ip "$family" route show type blackhole |
    while read -r _ dst _; do ip "$family" route del blackhole "$dst" || true; done
done
nft -j list tables | jq -r '.nftables[].table | select(.name | strings | test("^(cali|kube-proxy)")) | [.family, .name] | @tsv' |
  while read -r family name; do nft delete table "$family" "$name" || true; done
for ipt in iptables ip6tables; do
  for table in filter nat mangle raw; do
    if rules=$("$ipt-save" -t "$table"); then
      printf '%s\n' "$rules" | rg -v 'kubesolo|KUBE-|CNI-|FLANNEL|flannel|cali-' | "$ipt-restore"
    fi
  done
done
rm -rf /var/lib/kubesolo /var/lib/cni /etc/cni/net.d /run/flannel
CLEANUP
  return "$failed"
}
