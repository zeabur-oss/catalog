---
default: minor
---

# Helm values are YAML mappings, not YAML text

`values`, each profile under `profiles` and the `values` of each entry of `contributes` are now YAML mappings in component files, and objects in the API. Before, each was a string that held YAML. A file that still writes `values: |` fails the schema.

A reader no longer parses these values itself, and a component can no longer hold values that do not read. `Contributions::of`, `Contributions::before` and `values::profile_values` no longer return errors. `ContributionError`, `values::parse` and `ValuesError::Parse` are removed.

Every value still needs a comment that says why. A comment after `values:` on its line explains no value.
