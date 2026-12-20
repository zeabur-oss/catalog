# Helm installs crds/ before the pre-install hook. The previous hook may
# have left velero-cli owning the entire atomic spec.versions list.
def versions:
  map(select(.kind == "CustomResourceDefinition" and .spec.group == "velero.io"))
  | if length == 0 then error("no Velero CRDs")
    elif any(.[]; (.spec.versions | type) != "array" or (.spec.versions | length) == 0)
    then error("missing CRD versions")
    elif (map(.metadata.name) | unique | length) != length then error("duplicate CRD")
    else map({key: .metadata.name, value: .spec.versions}) | from_entries end;

($retained | versions) as $old | ($chart | versions) as $new
| [ (($old + $new) | keys[]) as $name
    | select($old[$name] != $new[$name]) | $name ]
