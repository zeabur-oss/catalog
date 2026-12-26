//! The values an install starts from: what the person gives, what is on the cluster, and what the
//! engine generates.
//!
//! A release's person's layer is the given one, else the kept one: a chart release's Helm values,
//! or an inline release's input values. Each `generated` value
//! that the layer does not hold is the kept one, else the engine makes it. A Secret key is given,
//! else kept, else generated. The engine does no I/O: the caller reads what is kept and the
//! cluster's Service addresses, and passes the source of random bytes.

#![expect(clippy::disallowed_types, reason = "Helm values of any chart's shape")]

use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use zeabur_catalog_format::common::{Encoding, Generate};
use zeabur_catalog_format::component::{
    HelmRelease, InlineRelease, Release, Secret as CatalogSecret,
};
use zeabur_catalog_format::input::{Input, InputValue, ValueProblem};
use zeabur_catalog_format::values::{merge as merge_values, set_path};

use crate::settings::{self, SettingsProblem, Unmet};
use crate::snapshot::{ComponentFile, Snapshot};

/// What a person sets for one component: the person's layer of each chart release and of each
/// inline release with inputs, and the value of each Secret key.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// The person's layer of each release, by release name: for a chart release, Helm values that
    /// helm-controller merges over the catalog's; for an inline release, the value of each input
    /// by name. A release given here replaces the layer on the cluster; a release left out keeps
    /// it.
    #[serde(default)]
    pub releases: BTreeMap<String, Map<String, Value>>,
    /// The value of each Secret key, by `namespace/name/key`. An empty text is no value.
    #[serde(default)]
    pub secrets: BTreeMap<String, String>,
}

/// What a person sets, by component.
pub type Values = BTreeMap<String, Settings>;

/// The values an install starts from.
#[derive(Debug, Clone, Copy)]
pub struct Inputs<'a> {
    /// What the person gives.
    pub given: &'a Values,
    /// What is on the cluster: the `HelmChartConfig` of each release the engine wrote, the
    /// [`crate::objects::INPUTS`] of each inline release, and the keys of the Secrets of each
    /// component.
    pub kept: &'a Values,
    /// The cluster's Service addresses, for a value that `generate: {type: clusterIP}`; `None`
    /// leaves such a value empty.
    pub addresses: Option<&'a ServiceAddresses>,
    /// The releases, as `component/release`, whose kept layer holds values that the caller moved
    /// there and that the cluster does not hold yet, or whose `HelmChartConfig` has another
    /// failure policy than the plan writes. A plan writes their layer.
    pub unmigrated: &'a BTreeSet<String>,
}

/// The cluster's Service CIDRs and the addresses Services hold in them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServiceAddresses {
    /// The `spec.cidrs` of every `ServiceCIDR`, such as `10.43.0.0/16`.
    pub cidrs: Vec<String>,
    /// The name of every `IPAddress`: the addresses Services hold.
    pub taken: BTreeSet<IpAddr>,
}

impl ServiceAddresses {
    /// The lowest address of the first CIDR's static band that neither a Service nor `picked`
    /// holds. Kubernetes assigns addresses from the band above it first, so the band is for fixed
    /// `ClusterIP`s; it holds `min(max(16, size / 16), 256)` addresses after the first
    /// [cluster-ip-allocation].
    ///
    /// [cluster-ip-allocation]: https://kubernetes.io/docs/concepts/services-networking/cluster-ip-allocation/
    #[must_use]
    pub fn free(&self, picked: &BTreeSet<IpAddr>) -> Option<IpAddr> {
        let (base, host_bits) = self.cidrs.first().and_then(|c| cidr(c))?;
        let size = 1_u128
            .checked_shl(u32::from(host_bits))
            .unwrap_or(u128::MAX);
        let band = (size / 16).clamp(16, 256).min(size.saturating_sub(2));
        (1..=band)
            .filter_map(|offset| plus(base, offset))
            .find(|a| !self.taken.contains(a) && !picked.contains(a))
    }
}

/// The network address and the number of host bits of a CIDR such as `10.43.0.0/16`.
fn cidr(text: &str) -> Option<(IpAddr, u8)> {
    let (address, prefix) = text.split_once('/')?;
    let base: IpAddr = address.parse().ok()?;
    let bits = if base.is_ipv4() { 32 } else { 128 };
    Some((
        base,
        bits - prefix.parse::<u8>().ok().filter(|p| *p <= bits)?,
    ))
}

/// `base` plus `offset`.
fn plus(base: IpAddr, offset: u128) -> Option<IpAddr> {
    Some(match base {
        IpAddr::V4(v4) => IpAddr::V4(
            u32::from(v4)
                .checked_add(u32::try_from(offset).ok()?)?
                .into(),
        ),
        IpAddr::V6(v6) => IpAddr::V6(u128::from(v6).checked_add(offset)?.into()),
    })
}

/// Where the value of a Secret key comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InputState {
    /// The person gives it.
    Given,
    /// The Secret on the cluster has it.
    Kept,
    /// The engine makes it: random bytes.
    Generated,
    /// None, and none is needed: the key is created empty.
    Empty,
    /// None, and the install needs one.
    Missing,
}

/// The name of a Secret key in [`Settings::secrets`]: `namespace/name/key`.
#[must_use]
pub fn secret_key(secret: &CatalogSecret) -> String {
    let at = &secret.secret_ref;
    format!(
        "{}/{}/{}",
        at.namespace.as_deref().unwrap_or_default(),
        at.name,
        at.key
    )
}

/// The person's layer of one chart release or inline release with inputs, as the plan writes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseSettings {
    /// The component.
    pub component: String,
    /// The release.
    pub release: String,
    /// The release's `settings`, or for an inline release its inputs as properties: the JSON
    /// Schema of the values a person may set.
    pub schema: Map<String, Value>,
    /// The release's inputs, in the order a form shows them.
    pub inputs: Vec<ReleaseInput>,
    /// An inline release, whose values are its inputs' and patch its objects.
    pub inline: bool,
    /// The catalog's layer: the release's values; empty for an inline release.
    pub catalog: Map<String, Value>,
    /// The person's layer the plan writes.
    pub layer: Map<String, Value>,
    /// The paths of the values the engine made in this plan.
    pub generated: Vec<String>,
    /// Where the values fail `schema` or `inputs`; the install is refused until there is none.
    pub problems: Vec<SettingsProblem>,
    /// The plan writes `layer`: the person gave it, the engine made a value in it, or it is in
    /// [`Inputs::unmigrated`]. Otherwise the plan does not write the person's layer.
    pub write: bool,
}

/// An input of a release and where a form reads and writes its value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInput {
    /// The input, as the catalog declares it.
    pub input: Input,
    /// The keys to each place of its value in [`ReleaseSettings::layer`], and in
    /// [`ReleaseSettings::catalog`] when the layer has none: one or more, which a form sets to the
    /// same value. A key indexes a list where the value there is one.
    pub paths: Vec<Vec<String>>,
}

/// One Secret key of a component, with the value the plan writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretValue {
    /// The component.
    pub component: String,
    /// The key, as the catalog declares it.
    pub secret: CatalogSecret,
    /// Where the value comes from.
    pub state: InputState,
    /// The value; `None` when [`InputState::Missing`].
    pub value: Option<String>,
}

/// What a component's install writes from the person's settings.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Resolved {
    /// The person's layer of each chart release and inline release with inputs.
    pub releases: Vec<ReleaseSettings>,
    /// The Secret keys.
    pub secrets: Vec<SecretValue>,
}

/// A value of a component that the engine cannot set.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the inputs of {component}: {message}")]
pub struct InputError {
    /// The component.
    pub component: String,
    /// Why.
    pub message: String,
}

/// The addresses that the generated `clusterIP` values of `order` already have, given or kept,
/// so that no generated address is the same.
#[must_use]
pub fn fixed_addresses(
    snapshot: &Snapshot,
    order: &[String],
    inputs: Inputs<'_>,
) -> BTreeSet<IpAddr> {
    let mut fixed = BTreeSet::new();
    for file in order.iter().filter_map(|id| snapshot.components.get(id)) {
        for release in file.declaration.releases.iter().filter_map(Release::helm) {
            for generated in &release.generated {
                if generated.generate != Generate::ClusterIp {
                    continue;
                }
                let set = [inputs.given, inputs.kept].map(|values| {
                    values
                        .get(&file.id)
                        .and_then(|s| s.releases.get(&release.name))
                        .and_then(|layer| lookup(layer, &generated.path))
                });
                for value in set.into_iter().flatten() {
                    if let Some(address) = value.as_str().and_then(|t| t.parse().ok()) {
                        fixed.insert(address);
                    }
                }
            }
        }
    }
    fixed
}

/// The value of `layer` at `path`, unless it is absent, null or empty.
fn held<'a>(layer: &'a Map<String, Value>, path: &str) -> Option<&'a Value> {
    lookup(layer, path).filter(|v| !v.is_null() && v.as_str() != Some(""))
}

/// The person's layer of each chart release of `file` and the value of each Secret key.
///
/// A release's layer is the given one, else the kept one; each `generated` value it does not
/// hold is the kept one, else is made, and goes in. A Secret key is given, else kept, else
/// generated. An address it generates goes into `picked`, so no other value takes it. `random`
/// fills its buffer with random bytes.
///
/// # Errors
///
/// `random` fails, or a generated value's `path` does not fit the layer.
pub fn resolve(
    file: &ComponentFile,
    inputs: Inputs<'_>,
    picked: &mut BTreeSet<IpAddr>,
    random: &mut impl FnMut(&mut [u8]) -> Result<(), String>,
) -> Result<Resolved, InputError> {
    let given = inputs.given.get(&file.id);
    let kept = inputs.kept.get(&file.id);
    let mut resolved = Resolved::default();
    for release in file.declaration.releases.iter().filter_map(Release::helm) {
        let given_layer = given.and_then(|s| s.releases.get(&release.name));
        let kept_layer = kept.and_then(|s| s.releases.get(&release.name));
        let mut layer = given_layer.or(kept_layer).cloned().unwrap_or_default();
        let mut made = Vec::new();
        for generated in &release.generated {
            if held(&layer, &generated.path).is_some() {
                continue;
            }
            // A given layer that leaves a generated value out keeps the one made before.
            let value = if let Some(value) = kept_layer.and_then(|k| held(k, &generated.path)) {
                value.clone()
            } else {
                let Some(value) =
                    generate(file, generated.generate, inputs.addresses, picked, random)?
                else {
                    continue;
                };
                made.push(generated.path.clone());
                Value::String(value)
            };
            set_path(&mut layer, &generated.path, value).map_err(|e| InputError {
                component: file.id.clone(),
                message: format!("{}: {e}", generated.path),
            })?;
        }
        let mut values = release.values.clone();
        merge_values(&mut values, layer.clone());
        resolved.releases.push(ReleaseSettings {
            component: file.id.clone(),
            release: release.name.clone(),
            schema: release.settings.clone(),
            inputs: chart_inputs(&release.inputs).collect(),
            inline: false,
            catalog: release.values.clone(),
            problems: chart_problems(release, &values),
            write: given_layer.is_some()
                || !made.is_empty()
                || inputs
                    .unmigrated
                    .contains(&format!("{}/{}", file.id, release.name)),
            layer,
            generated: made,
        });
    }
    resolved.releases.extend(inline_settings(file, inputs));
    for secret in &file.declaration.secrets {
        let key = secret_key(secret);
        let of = |settings: Option<&Settings>| {
            settings
                .and_then(|s| s.secrets.get(&key))
                .filter(|v| !v.is_empty())
                .cloned()
        };
        let (state, value) = if let Some(value) = of(given) {
            (InputState::Given, Some(value))
        } else if let Some(value) = of(kept) {
            (InputState::Kept, Some(value))
        } else if let Some(value) = match secret.generate {
            Some(how) => generate(file, how, None, picked, random)?,
            None => None,
        } {
            (InputState::Generated, Some(value))
        } else if secret.required {
            (InputState::Missing, None)
        } else {
            (InputState::Empty, Some(String::new()))
        };
        resolved.secrets.push(SecretValue {
            component: file.id.clone(),
            secret: secret.clone(),
            state,
            value,
        });
    }
    Ok(resolved)
}

/// The person's layer of each inline release of `file` with inputs: the given one, else the kept
/// one. The plan writes a given layer; a kept one is what the objects already hold.
#[must_use]
pub fn inline_settings(file: &ComponentFile, inputs: Inputs<'_>) -> Vec<ReleaseSettings> {
    let layer_of = |values: &Values, release: &str| {
        values
            .get(&file.id)
            .and_then(|s| s.releases.get(release))
            .cloned()
    };
    file.declaration
        .releases
        .iter()
        .filter_map(inline_with_inputs)
        .map(|release| {
            let given = layer_of(inputs.given, &release.name);
            let write = given.is_some();
            let layer = given
                .or_else(|| layer_of(inputs.kept, &release.name))
                .unwrap_or_default();
            ReleaseSettings {
                component: file.id.clone(),
                release: release.name.clone(),
                schema: inputs_schema(&release.inputs),
                inputs: (release.inputs.iter())
                    .map(|input| ReleaseInput {
                        input: input.clone(),
                        paths: vec![vec![input.name.clone()]],
                    })
                    .collect(),
                inline: true,
                catalog: Map::new(),
                problems: input_problems(&release.inputs, &layer),
                write,
                layer,
                generated: Vec::new(),
            }
        })
        .collect()
}

/// The inputs of a chart release that set Helm values, which `check` makes sure each does.
fn chart_inputs(inputs: &[Input]) -> impl Iterator<Item = ReleaseInput> {
    inputs.iter().filter_map(|input| {
        Some(ReleaseInput {
            paths: input.values_paths()?,
            input: input.clone(),
        })
    })
}

/// Where `values`, the merged Helm values of `release`, fail its `settings` or its inputs. A
/// value that both refuse is one problem.
#[must_use]
pub fn chart_problems(release: &HelmRelease, values: &Map<String, Value>) -> Vec<SettingsProblem> {
    let mut problems = settings::problems(&release.settings, values);
    let refused = values_problems(&release.inputs, values);
    let new: Vec<_> = (refused.into_iter())
        .filter(|p| !problems.iter().any(|known| known.at == p.at))
        .collect();
    problems.extend(new);
    problems
}

/// Where `values`, the merged Helm values of a chart release, fail its `inputs`, by dotted path.
#[must_use]
pub fn values_problems(inputs: &[Input], values: &Map<String, Value>) -> Vec<SettingsProblem> {
    chart_inputs(inputs)
        .flat_map(|ReleaseInput { input, paths }| {
            paths.into_iter().filter_map(move |path| {
                // Helm takes a null out of the values, and gets an empty string as it is.
                let value = value_at(values, path.iter().map(String::as_str))
                    .filter(|v| !(v.is_null() || input.required && is_empty(v)));
                let unmet = unmet(&input, value)?;
                let at = path.join(".");
                Some(SettingsProblem { at, unmet })
            })
        })
        .collect()
}

/// Why `value` does not do for `input`; `None` is no value.
fn unmet(input: &Input, value: Option<&Value>) -> Option<Unmet> {
    let Some(value) = value else {
        return input.required.then_some(Unmet::Required);
    };
    InputValue::deserialize(value)
        .map_or(Some(ValueProblem::Type(input.schema.kind)), |v| {
            input.schema.problem(&v)
        })
        .map(Unmet::Input)
}

/// Whether `value` is the empty string.
fn is_empty(value: &Value) -> bool {
    value.as_str() == Some("")
}

/// The JSON Schema of an inline release's values: an object with one property per input, with
/// the input's label as its `title` and its description, and no other property.
fn inputs_schema(inputs: &[Input]) -> Map<String, Value> {
    let properties: Map<String, Value> = inputs
        .iter()
        .map(|input| {
            let mut property = match serde_json::to_value(&input.schema) {
                Ok(Value::Object(schema)) => schema,
                _ => Map::new(),
            };
            if let Some(label) = &input.label {
                property.insert("title".to_owned(), Value::String(label.clone()));
            }
            property.insert(
                "description".to_owned(),
                Value::String(input.description.clone()),
            );
            (input.name.clone(), Value::Object(property))
        })
        .collect();
    let required: Vec<Value> = (inputs.iter())
        .filter(|i| i.required)
        .map(|i| Value::String(i.name.clone()))
        .collect();
    Map::from_iter([
        ("type".to_owned(), Value::from("object")),
        ("properties".to_owned(), Value::Object(properties)),
        ("required".to_owned(), Value::Array(required)),
        ("additionalProperties".to_owned(), Value::Bool(false)),
    ])
}

/// An inline release that has inputs.
#[must_use]
pub const fn inline_with_inputs(release: &Release) -> Option<&InlineRelease> {
    match release {
        Release::Inline(inline) if !inline.inputs.is_empty() => Some(inline),
        Release::Helm(_) | Release::Inline(_) | Release::Manifest(_) | Release::Unknown => None,
    }
}

/// Where `layer` does not fit `inputs`: a name no input has, a required input without a value, or
/// a value its schema refuses. An empty string is no value.
fn input_problems(inputs: &[Input], layer: &Map<String, Value>) -> Vec<SettingsProblem> {
    let problem = |at: &str, unmet| SettingsProblem {
        at: at.to_owned(),
        unmet,
    };
    let unknown = layer
        .keys()
        .filter(|name| !inputs.iter().any(|i| &i.name == *name))
        .map(|name| problem(name, Unmet::NoInput));
    let wrong = inputs.iter().filter_map(|i| {
        let value = layer.get(&i.name).filter(|v| !is_empty(v));
        Some(problem(&i.name, unmet(i, value)?))
    });
    unknown.chain(wrong).collect()
}

/// The value the engine makes, if it makes one: random bytes, or a free Service address that goes
/// into `picked`.
fn generate(
    file: &ComponentFile,
    how: Generate,
    addresses: Option<&ServiceAddresses>,
    picked: &mut BTreeSet<IpAddr>,
    random_bytes: &mut impl FnMut(&mut [u8]) -> Result<(), String>,
) -> Result<Option<String>, InputError> {
    match how {
        Generate::Random { bytes, encoding } => random(bytes, encoding, random_bytes)
            .map(Some)
            .map_err(|message| InputError {
                component: file.id.clone(),
                message,
            }),
        Generate::ClusterIp => {
            let free = addresses.and_then(|a| a.free(picked));
            picked.extend(free);
            Ok(free.map(|a| a.to_string()))
        }
        Generate::Unknown => Ok(None),
    }
}

/// The value at a dotted `path` of `values`, where a number indexes a list.
#[must_use]
pub fn lookup<'a>(values: &'a Map<String, Value>, path: &str) -> Option<&'a Value> {
    value_at(values, path.split('.'))
}

/// The value at `keys` of `values`, where a number indexes a list.
fn value_at<'a, 'k>(
    values: &'a Map<String, Value>,
    keys: impl IntoIterator<Item = &'k str>,
) -> Option<&'a Value> {
    let mut keys = keys.into_iter();
    let mut node = values.get(keys.next()?)?;
    for key in keys {
        node = match node {
            Value::Object(map) => map.get(key)?,
            Value::Array(list) => list.get(key.parse::<usize>().ok()?)?,
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => return None,
        };
    }
    Some(node)
}

/// `bytes` random bytes in `encoding`, from `fill`, which fills its buffer with random bytes.
///
/// # Errors
///
/// `fill` fails.
pub fn random(
    bytes: u8,
    encoding: Encoding,
    fill: impl FnOnce(&mut [u8]) -> Result<(), String>,
) -> Result<String, String> {
    let mut buffer = vec![0; usize::from(bytes)];
    fill(&mut buffer)?;
    Ok(match encoding {
        Encoding::Hex => buffer
            .iter()
            .flat_map(|b| [b >> 4, b & 0xF])
            .filter_map(|n| char::from_digit(u32::from(n), 16))
            .collect(),
        Encoding::Base64url => {
            use base64::Engine as _;
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(buffer)
        }
    })
}

/// The Secrets of a component's `secrets`, as `namespace/name`; a removal leaves them, since a
/// new install reads their keys back.
#[must_use]
pub fn input_secrets(file: &ComponentFile) -> Vec<String> {
    let mut names: Vec<String> = file
        .declaration
        .secrets
        .iter()
        .map(|s| {
            let at = &s.secret_ref;
            format!(
                "{}/{}",
                at.namespace.as_deref().unwrap_or_default(),
                at.name
            )
        })
        .collect();
    names.dedup();
    names
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use zeabur_catalog_format::component::Generated;

    use super::*;
    use crate::snapshot::fixture;

    static NO_VALUES: Values = BTreeMap::new();

    static NO_RELEASES: BTreeSet<String> = BTreeSet::new();

    const fn none() -> Inputs<'static> {
        Inputs {
            given: &NO_VALUES,
            kept: &NO_VALUES,
            addresses: None,
            unmigrated: &NO_RELEASES,
        }
    }

    #[expect(
        clippy::unnecessary_wraps,
        reason = "the shape of the random source that `resolve` takes"
    )]
    fn fixed_bytes(buffer: &mut [u8]) -> Result<(), String> {
        buffer.fill(0xAB);
        Ok(())
    }

    fn map(value: Value) -> Map<String, Value> {
        let Value::Object(m) = value else {
            unreachable!()
        };
        m
    }

    /// What a person sets for `component`: the layer of each release and the Secret keys.
    fn settings_of(
        component: &str,
        releases: &[(&str, Value)],
        secrets: &[(&str, &str)],
    ) -> Values {
        Values::from([(
            component.to_owned(),
            Settings {
                releases: releases
                    .iter()
                    .map(|(r, v)| ((*r).to_owned(), map(v.clone())))
                    .collect(),
                secrets: secrets
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                    .collect(),
            },
        )])
    }

    /// The inputs of the component `id` of `snapshot`, as an install of `id` alone resolves them.
    fn resolved(snapshot: &Snapshot, id: &str, inputs: Inputs<'_>) -> Resolved {
        let order = [id.to_owned()];
        let mut picked = fixed_addresses(snapshot, &order, inputs);
        resolve(
            &snapshot.components[id],
            inputs,
            &mut picked,
            &mut fixed_bytes,
        )
        .unwrap()
    }

    fn with_inputs(id: &str, given: &Values, kept: &Values) -> Resolved {
        let inputs = Inputs {
            given,
            kept,
            ..none()
        };
        resolved(&fixture::snapshot(), id, inputs)
    }

    /// Velero's layer with a store: the catalog's list item with a bucket and an S3 URL, since
    /// Helm replaces a list as a whole.
    fn velero_layer(bucket: &str) -> Value {
        let velero = &fixture::snapshot().components["velero"];
        let release = velero
            .declaration
            .release("velero")
            .unwrap()
            .helm()
            .unwrap();
        let mut item = release.values["configuration"]["backupStorageLocation"][0].clone();
        item["bucket"] = json!(bucket);
        item["config"]["s3Url"] = json!("https://minio.minio:9000");
        json!({"configuration": {"backupStorageLocation": [item]}})
    }

    const CLOUD: &str = "velero/velero-credentials/cloud";

    fn velero_given() -> Values {
        settings_of(
            "velero",
            &[("velero", velero_layer("backups"))],
            &[(CLOUD, "[default]\naws_access_key_id=a\n")],
        )
    }

    fn key<'a>(resolved: &'a Resolved, key: &str) -> &'a SecretValue {
        resolved
            .secrets
            .iter()
            .find(|s| secret_key(&s.secret) == key)
            .unwrap()
    }

    fn velero_settings(resolved: &Resolved) -> &ReleaseSettings {
        resolved
            .releases
            .iter()
            .find(|r| r.release == "velero")
            .unwrap()
    }

    fn addresses(cidr: &str, taken: &[&str]) -> ServiceAddresses {
        ServiceAddresses {
            cidrs: vec![cidr.to_owned()],
            taken: taken.iter().map(|a| a.parse().unwrap()).collect(),
        }
    }

    #[test]
    fn a_free_address_is_the_lowest_of_the_static_band_that_nobody_holds() {
        let k3s = addresses("10.43.0.0/16", &["10.43.0.1", "10.43.0.2", "10.43.0.10"]);
        assert_eq!(
            k3s.free(&BTreeSet::new()),
            Some("10.43.0.3".parse().unwrap())
        );
        let picked = BTreeSet::from(["10.43.0.3".parse().unwrap()]);
        assert_eq!(k3s.free(&picked), Some("10.43.0.4".parse().unwrap()));
        // A /24 keeps 16 addresses after the network address for fixed ClusterIPs.
        let full: Vec<String> = (1..=16).map(|i| format!("10.96.0.{i}")).collect();
        let full: Vec<&str> = full.iter().map(String::as_str).collect();
        assert_eq!(
            addresses("10.96.0.0/24", &full).free(&BTreeSet::new()),
            None
        );
        assert_eq!(
            addresses("fd00:10:96::/112", &["fd00:10:96::1"]).free(&BTreeSet::new()),
            Some("fd00:10:96::2".parse().unwrap())
        );
        assert_eq!(ServiceAddresses::default().free(&BTreeSet::new()), None);
    }

    /// Velero with two values that `generate: {type: clusterIP}`, as Zeabur Builder's zot does.
    fn with_cluster_ips(given: &Values, kept: &Values, at: Option<&ServiceAddresses>) -> Resolved {
        let mut snapshot = fixture::snapshot();
        let velero = snapshot.components.get_mut("velero").unwrap();
        let Some(Release::Helm(release)) = velero.declaration.releases.first_mut() else {
            unreachable!()
        };
        for path in ["service.clusterIP", "other.clusterIP"] {
            release.generated.push(Generated {
                path: path.to_owned(),
                generate: Generate::ClusterIp,
            });
        }
        let inputs = Inputs {
            given,
            kept,
            addresses: at,
            ..none()
        };
        resolved(&snapshot, "velero", inputs)
    }

    #[test]
    fn a_generated_cluster_ip_goes_into_the_layer_once_and_the_next_install_keeps_it() {
        let k3s = addresses("10.43.0.0/16", &["10.43.0.1", "10.43.0.10"]);
        let resolved = with_cluster_ips(&velero_given(), &Values::new(), Some(&k3s));
        let own = velero_settings(&resolved);
        assert_eq!(own.generated, ["service.clusterIP", "other.clusterIP"]);
        assert_eq!(own.layer["service"]["clusterIP"], "10.43.0.2");
        // Two values never take the same address.
        assert_eq!(own.layer["other"]["clusterIP"], "10.43.0.3");
        assert!(own.write);
        // The catalog's layer does not have it.
        assert!(!own.catalog.contains_key("service"));

        // Once on the cluster, the address stays, and the plan does not write the layer.
        let held = addresses("10.43.0.0/16", &["10.43.0.1", "10.43.0.2", "10.43.0.10"]);
        let mut kept = velero_layer("backups");
        kept["service"] = json!({"clusterIP": "10.43.0.2"});
        kept["other"] = json!({"clusterIP": "10.43.0.3"});
        let kept = settings_of("velero", &[("velero", kept)], &[(CLOUD, "c")]);
        let again = with_cluster_ips(&Values::new(), &kept, Some(&held));
        let own = velero_settings(&again);
        assert_eq!(own.generated, Vec::<String>::new());
        assert_eq!(own.layer["service"]["clusterIP"], "10.43.0.2");
        assert!(!own.write);
        // The same request again, whose layer has no address, keeps the kept ones and makes none.
        let again = with_cluster_ips(&velero_given(), &kept, None);
        let own = velero_settings(&again);
        assert_eq!(own.generated, Vec::<String>::new());
        assert_eq!(own.layer["service"]["clusterIP"], "10.43.0.2");
        assert_eq!(own.layer["other"]["clusterIP"], "10.43.0.3");

        // A given address that no Service holds yet is not generated for another value.
        let mut layer = velero_layer("backups");
        layer["other"] = json!({"clusterIP": "10.43.0.2"});
        let given = settings_of("velero", &[("velero", layer)], &[(CLOUD, "c")]);
        let resolved = with_cluster_ips(&given, &Values::new(), Some(&k3s));
        assert_eq!(
            velero_settings(&resolved).layer["service"]["clusterIP"],
            "10.43.0.3"
        );
    }

    #[test]
    fn a_cluster_ip_stays_unset_without_the_clusters_addresses() {
        let resolved = with_cluster_ips(&velero_given(), &Values::new(), None);
        assert_eq!(velero_settings(&resolved).generated, Vec::<String>::new());
        let full = ServiceAddresses {
            taken: (1..=14)
                .map(|i| format!("10.96.0.{i}").parse().unwrap())
                .collect(),
            ..addresses("10.96.0.0/28", &[])
        };
        let resolved = with_cluster_ips(&velero_given(), &Values::new(), Some(&full));
        assert_eq!(velero_settings(&resolved).generated, Vec::<String>::new());
    }

    #[test]
    fn a_given_key_is_used_an_unneeded_one_is_empty_and_the_rest_are_generated() {
        let resolved = with_inputs("velero", &velero_given(), &Values::new());
        let own = velero_settings(&resolved);
        assert_eq!(own.layer, map(velero_layer("backups")));
        assert!(own.write);
        assert_eq!(own.problems, []);

        let cloud = key(&resolved, CLOUD);
        assert_eq!(cloud.state, InputState::Given);
        assert_eq!(
            cloud.value.as_deref(),
            Some("[default]\naws_access_key_id=a\n")
        );
        // A key that is neither required nor generated is created empty.
        let ca = key(&resolved, "velero/velero-ca/ca.crt");
        assert_eq!(
            (ca.state, ca.value.as_deref()),
            (InputState::Empty, Some(""))
        );
        let password = key(
            &resolved,
            "velero/velero-repo-credentials/repository-password",
        );
        assert_eq!(password.state, InputState::Generated);
        let password = password.value.as_deref().unwrap();
        assert_eq!(password.len(), 128);
        assert!(password.chars().all(|c| c.is_ascii_hexdigit()));
        let backup = key(&resolved, "velero/velero-backup-key/key");
        assert_eq!(backup.state, InputState::Generated);
        assert_eq!(backup.value.as_deref().map(str::len), Some(32));
    }

    #[test]
    fn a_required_key_without_a_value_is_missing_and_a_layer_that_fails_settings_has_problems() {
        let resolved = with_inputs("velero", &Values::new(), &Values::new());
        let cloud = key(&resolved, CLOUD);
        assert_eq!(
            (cloud.state, cloud.value.as_deref()),
            (InputState::Missing, None)
        );
        // An empty text is no value.
        let given = settings_of("velero", &[], &[(CLOUD, "")]);
        let resolved = with_inputs("velero", &given, &Values::new());
        assert_eq!(key(&resolved, CLOUD).state, InputState::Missing);

        let given = settings_of("velero", &[], &[(CLOUD, "c")]);
        let resolved = with_inputs("velero", &given, &Values::new());
        assert_ne!(velero_settings(&resolved).problems, []);
    }

    #[test]
    fn a_kept_layer_and_kept_keys_are_reused_and_never_generated_again() {
        let kept = settings_of(
            "velero",
            &[("velero", velero_layer("old"))],
            &[
                (CLOUD, "old credentials"),
                (
                    "velero/velero-repo-credentials/repository-password",
                    "kept password",
                ),
            ],
        );
        let resolved = with_inputs("velero", &Values::new(), &kept);
        assert_eq!(key(&resolved, CLOUD).state, InputState::Kept);
        let password = key(
            &resolved,
            "velero/velero-repo-credentials/repository-password",
        );
        assert_eq!(
            (password.state, password.value.as_deref()),
            (InputState::Kept, Some("kept password"))
        );
        let own = velero_settings(&resolved);
        assert_eq!(own.layer, map(velero_layer("old")));
        assert!(!own.write);

        // A given layer replaces the kept one; a key left out is kept.
        let given = settings_of("velero", &[("velero", velero_layer("new"))], &[]);
        let resolved = with_inputs("velero", &given, &kept);
        let own = velero_settings(&resolved);
        assert_eq!(own.layer, map(velero_layer("new")));
        assert!(own.write);
        assert_eq!(key(&resolved, CLOUD).state, InputState::Kept);
    }

    #[test]
    fn an_unmigrated_release_writes_its_kept_layer() {
        let kept = settings_of("velero", &[("velero", velero_layer("old"))], &[]);
        let unmigrated = BTreeSet::from(["velero/velero".to_owned()]);
        let inputs = Inputs {
            kept: &kept,
            unmigrated: &unmigrated,
            ..none()
        };
        let resolved = resolved(&fixture::snapshot(), "velero", inputs);
        assert!(velero_settings(&resolved).write);
    }

    #[test]
    fn a_random_value_is_hex_or_unpadded_base64url() {
        assert_eq!(random(2, Encoding::Hex, fixed_bytes).unwrap(), "abab");
        assert_eq!(random(2, Encoding::Base64url, fixed_bytes).unwrap(), "q6s");
        let failed = random(2, Encoding::Hex, |_: &mut [u8]| {
            Err("no random bytes".to_owned())
        });
        assert_eq!(failed, Err("no random bytes".to_owned()));
    }

    #[test]
    fn a_path_indexes_maps_and_lists() {
        let values = map(json!({"a": {"b": [{"c": 1}]}, "s": "x"}));
        assert_eq!(lookup(&values, "a.b.0.c"), Some(&json!(1)));
        assert_eq!(lookup(&values, "a.b.1.c"), None);
        assert_eq!(lookup(&values, "s.t"), None);
    }

    #[test]
    fn the_input_secrets_are_named_once_each() {
        let snapshot = fixture::snapshot();
        assert_eq!(
            input_secrets(&snapshot.components["velero"]),
            [
                "velero/velero-credentials",
                "velero/velero-ca",
                "velero/velero-repo-credentials",
                "velero/velero-backup-key",
            ]
        );
        assert_eq!(
            input_secrets(&snapshot.components["tailscale-operator"]),
            ["tailscale/operator-oauth"]
        );
    }

    /// A snapshot whose longhorn chart holds `values` and has `inputs`, and no settings.
    fn with_chart_inputs(values: Value, inputs: Value) -> Snapshot {
        let mut snapshot = fixture::snapshot();
        let releases = &mut snapshot
            .components
            .get_mut("longhorn")
            .unwrap()
            .declaration
            .releases;
        let Some(Release::Helm(chart)) = releases.first_mut() else {
            panic!("longhorn starts with a chart release");
        };
        chart.values = map(values);
        chart.settings = Map::new();
        chart.inputs = serde_json::from_value(inputs).unwrap();
        snapshot
    }

    fn chart_input(name: &str, required: bool, schema: &Value, operation: &Value) -> Value {
        json!({
            "name": name, "description": name, "required": required, "schema": schema,
            "patches": [{"patch": [operation]}],
        })
    }

    #[test]
    fn an_input_of_a_chart_release_is_checked_in_the_merged_values() {
        let replace = |path: &str| json!({"op": "replace", "path": path, "value": "$value"});
        let snapshot = with_chart_inputs(
            json!({
                "persistence": {"defaultClass": false}, "watch": ["a"],
                "web": {"proxies": []}, "websecure": {"proxies": []},
            }),
            json!([
                {
                    "name": "proxies", "description": "x", "required": false,
                    "schema": {"type": "array", "items": {"type": "string", "pattern": "^[0-9.]+$"}},
                    "patches": [{"patch": [replace("/web/proxies"), replace("/websecure/proxies")]}],
                },
                chart_input(
                    "defaultClass",
                    false,
                    &json!({"type": "boolean"}),
                    &replace("/persistence/defaultClass")
                ),
                chart_input(
                    "host",
                    true,
                    &json!({"type": "string"}),
                    &json!({"op": "add", "path": "/host", "value": "$value"})
                ),
                chart_input(
                    "watch",
                    false,
                    &json!({"type": "array", "items": {"type": "string", "format": "namespace"}}),
                    &replace("/watch"),
                ),
            ]),
        );
        let of = |layer: Value| {
            let kept = settings_of("longhorn", &[("longhorn", layer)], &[]);
            let inputs = Inputs {
                kept: &kept,
                ..none()
            };
            resolved(&snapshot, "longhorn", inputs).releases.remove(0)
        };
        let problems = |layer: Value| -> Vec<String> {
            of(layer).problems.iter().map(ToString::to_string).collect()
        };
        assert_eq!(problems(json!({})), ["host: needs a value"]);
        assert_eq!(problems(json!({"host": ""})), ["host: needs a value"]);
        let fine =
            json!({"host": "a.example.com", "persistence": {"defaultClass": true}, "other": 1});
        assert_eq!(problems(fine), Vec::<String>::new());
        assert_eq!(
            problems(
                json!({"host": "a", "persistence": {"defaultClass": "yes"}, "watch": ["Not_One"]})
            ),
            [
                "persistence.defaultClass: it is not of the type Boolean",
                "watch: an item is not what the items of the list are",
            ]
        );
        assert_eq!(
            problems(json!({"host": "a", "websecure": {"proxies": ["10.0.0.1", "x"]}})),
            ["websecure.proxies: an item is not what the items of the list are"]
        );
        let paths: Vec<_> = (of(json!({})).inputs.into_iter())
            .map(|i| i.paths)
            .collect();
        assert_eq!(
            paths,
            [
                vec![vec!["web", "proxies"], vec!["websecure", "proxies"]],
                vec![vec!["persistence", "defaultClass"]],
                vec![vec!["host"]],
                vec![vec!["watch"]],
            ]
        );
    }

    #[test]
    fn a_null_is_a_problem_of_an_inline_release_and_no_value_of_a_chart_release() {
        let input: Input = serde_json::from_value(chart_input(
            "storageClass",
            false,
            &json!({"type": "string"}),
            &json!({"op": "add", "path": "/storageClass", "value": "$value"}),
        ))
        .unwrap();
        let null = map(json!({"storageClass": null}));
        let inputs = [input];
        assert_eq!(values_problems(&inputs, &null), []);
        let problems = input_problems(&inputs, &null);
        assert_eq!(
            problems.iter().map(|p| p.at.as_str()).collect::<Vec<_>>(),
            ["storageClass"]
        );
    }

    #[test]
    fn an_empty_string_reaches_helm_so_a_chart_release_takes_it_only_for_a_string() {
        let refused = |kind: &str| {
            let input: Input = serde_json::from_value(chart_input(
                "a",
                false,
                &json!({"type": kind}),
                &json!({"op": "add", "path": "/a", "value": "$value"}),
            ))
            .unwrap();
            let empty = map(json!({"a": ""}));
            assert_eq!(input_problems(std::slice::from_ref(&input), &empty), []);
            !values_problems(&[input], &empty).is_empty()
        };
        assert!(!refused("string"));
        assert!(refused("integer"));
        assert!(refused("boolean"));
    }

    #[test]
    fn a_value_that_the_settings_and_an_input_refuse_is_one_problem() {
        let snapshot = fixture::snapshot();
        let Some(Release::Helm(chart)) =
            snapshot.components["longhorn"].declaration.releases.first()
        else {
            panic!("longhorn starts with a chart release");
        };
        let mut chart = chart.clone();
        chart.settings = map(json!({"properties": {"n": {"type": "integer"}}}));
        chart.inputs = serde_json::from_value(json!([chart_input(
            "n",
            false,
            &json!({"type": "integer"}),
            &json!({"op": "add", "path": "/n", "value": "$value"}),
        )]))
        .unwrap();
        let problems = chart_problems(&chart, &map(json!({"n": "two"})));
        assert_eq!(
            problems.iter().map(|p| p.at.as_str()).collect::<Vec<_>>(),
            ["n"]
        );
    }
}
