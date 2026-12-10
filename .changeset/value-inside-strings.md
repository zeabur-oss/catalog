---
default: patch
---

# A patch value may hold $value inside a string, and the `name` input renames a template's instance

A string `value` of a patch may hold `$value` inside it, such as `$value-auth` or `moco-$value-primary`. A patch may also rename the Secret of a generated input by targeting it as `{kind: Secret, name: <secretRef name>}`. The `app.kubernetes.io/instance` label takes the value of the input `name` when it is given. The `mysql` template gets a `name` input, and the `dragonfly` template's `name` input now also renames its password Secret to `<name>-auth`, so a namespace holds two of each with different names. A reader older than this release refuses a deploy that gives those inputs a value.
