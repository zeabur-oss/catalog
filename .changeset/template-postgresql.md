---
default: minor
---

# New template: PostgreSQL, on an image catalog of the CloudNativePG component

The `postgresql` template creates a CloudNativePG `Cluster` that takes its image from the `postgresql-standard-trixie` `ClusterImageCatalog`, which the CloudNativePG component now ships with one image per major version (16 to 19), pinned by digest. When you upgrade the CloudNativePG component to a release with newer images, every `Cluster` that names the catalog restarts onto the new patch release, one instance at a time. A `Cluster` with one instance stops for a short time.

The inputs are the major version, the number of members, the storage size and the CPU and memory of each member.
