---
default: minor
---

# The API publishes the values schema of each chart

The API writes the `values.schema.json` of each chart release whose chart has one to `v2/components/<id>/<release>.values.schema.json`, as the chart has it. `components/<id>.json` lists them in the new field `valuesSchemas`, each with its `release` and the `sha256:` `digest` of the file. A chart without a values schema has no entry. The API build takes the file from the chart that it already pulls and checks against `chartDigest` to render the component.

An installer can check the values that it writes against the schema before apply and name the value that fails. Helm checks the chart's own `values.yaml` with the values over it and the defaults of each subchart that is on under its key, in the draft that the schema's `$schema` names.

`zeabur-catalog render` checks each chart release the same way: the chart's `values.yaml`, then the release's values, then the test values of `e2e.yaml`, with the `values.yaml` of each subchart that its condition and tags leave on under the subchart's name or alias, against the chart's `values.schema.json`. It names the path of each value that fails, and fails on a schema that the `jsonschema` crate cannot use.

Changes in the crates:

- `api::ComponentFile::values_schemas` and `api::ValuesSchema` are added.
- The problems `RenderProblem::ValuesSchema` and `RenderProblem::ChartValues` are added.
