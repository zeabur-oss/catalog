---
default: minor
---

# Add Local Path Provisioner

The new `local-path-provisioner` component, which provides the `local-storage` capability, installs Rancher's Local Path Provisioner 0.0.37 and a `local-path` StorageClass that binds when the first pod uses the claim. Inputs set the data path on each node, whether the class is the default, and the reclaim policy. Volumes live on one node with no replication, as its README says.
