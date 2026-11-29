---
default: patch
---

# Velero keeps its `default` backup location across upgrades

The chart's `default` `BackupStorageLocation` has `helm.sh/resource-policy: keep`, so Helm does not delete it when a later release stops rendering it. Backups work as before.
