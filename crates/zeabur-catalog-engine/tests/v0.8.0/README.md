# Catalog v0.8.0 upgrade baseline

These are frozen fixtures for v0.8.0, taken from the 0.8.0 workspace at
`9fc5e93011d4515a2b36cef8e09c1e17d9e568af` in a shallow clone without the tag.
The Metrics Server file comes from `tests/api/components/metrics-server.json`.
The Dragonfly files keep the name, memory and password inputs and their targets
from `templates/dragonfly`. The next release in the tests is synthetic.

Before changing the public format, run the engine tests and the existing
`component::metrics-server` trial against this baseline. Keep the old files fixed.

The SearXNG upgrade test reuses the inputs and manifests from `templates/searxng`
at `93f6eaf1eb46fba124ac2869011a0b2d1b8c7994`.
