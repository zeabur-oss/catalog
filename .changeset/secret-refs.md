---
default: minor
---

# One SecretRef type, caSecretRef, secretRef and measuredOn

Components and templates now use one type for a key of a Secret, `SecretRef {name, key, namespace}`. A component's reference gives `namespace`. A template's reference leaves it out, because the Secret is in the template's namespace. The schemas refuse a reference that does not follow this rule.

These keys are renamed in the files and in the API:

- `inputs[].secret` is now `inputs[].secretRef`, in components and in templates.
- `provides.registry.ca` is now `provides.registry.caSecretRef`.
- `measuredAt` of a measurement environment is now `measuredOn`. It is still a day, `YYYY-MM-DD`.

Changes in the crate:

- `InputSecret` is removed. `template::Input::secret_ref` is a `SecretRef`.
- `SecretRef::namespace` is an `Option<String>`.
- `component::Input::secret`, `Registry::ca` and `api::Environment::measured_at` are now `secret_ref`, `ca_secret_ref` and `measured_on`.
