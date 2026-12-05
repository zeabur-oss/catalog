---
default: minor
---

# Settings and secrets replace component inputs

A component no longer has `inputs`. A Helm release's `values` are the catalog's layer, which Zeabur writes into the component's `HelmChart`. A person's changes go into a `HelmChartConfig` with the same name, which helm-controller merges over that layer.

`releases[].settings` is a JSON Schema (draft 2020-12) object over the values a person may set. Zeabur draws its form from it. A default is now in `values`, with a comment. A `required` setting is one that a person sets before the install. `zeabur-catalog check` refuses settings that are no valid schema, a setting without a `description`, and release values that do not pass the settings with the test values over them.

`releases[].generated` lists values that Zeabur makes once, at the first install, such as the fixed ClusterIP of Zeabur Builder's registry. `secrets` lists the Secret keys of a component: a person gives a `required` one, and Zeabur generates one with `generate`. A secret is not both.

A component file holds no test value. Its test data is in `components/<id>/e2e.yaml`, which the API does not publish. `config/e2e.yaml` has no `inputs` section. The `catalog.zeabur.com/inputs` annotation is removed.

Changes in the crates:

- `Component::inputs`, `component::Input`, its value type and `Component::input_release` are removed. `Component::secrets` and `component::Secret` are added.
- `HelmRelease` has `settings` and `generated`, a list of `component::Generated`.
- `values::release_values` takes the release and the contributions only, and returns no error. `values::set_path` sets one value at a dotted path.
- `ValuesError::Path` and `ValuesError::NotIndex` have no input name.
- The problems `InputWithoutRelease`, `InputWithoutValue`, `MapInSecret` and `ClusterIpWithoutPath` are removed. `Settings`, `OutsideSettings`, `SettingWithoutDescription`, `GeneratedPath`, `SecretNotRandom`, `SecretWithoutTestValue`, `UnknownTestRelease` and `UnknownTestSecret` are added.
- `objects::INPUTS` is removed from the engine.
