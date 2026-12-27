//! The values an install starts from: what the person gives, what is on the cluster, and what the
//! engine generates.
//!
//! A release's person's layer is the given one, else the kept one: a chart release's Helm values,
//! or an inline release's input values. Each generated value
//! that the layer does not hold is the kept one, else the engine makes it. A Secret key is given,
//! else kept, else generated. The engine does no I/O: the caller reads what is kept and the
//! cluster's Service addresses, and passes the source of random bytes.

#![expect(clippy::disallowed_types, reason = "Helm values of any chart's shape")]

use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use zeabur_catalog_format::common::{Encoding, Generate, SecretRef};
use zeabur_catalog_format::component::Release;
use zeabur_catalog_format::input::{Input, InputValue, Scalar, ValueProblem};
use zeabur_catalog_format::values::{check_targets, merge as merge_values, set_input};

use crate::snapshot::{ComponentFile, Snapshot};

/// Where the values a person sets fail an input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsProblem {
    /// The dotted path of the value; empty for the values as a whole.
    pub at: String,
    /// What the value does not meet.
    pub unmet: Unmet,
}

/// What a value does not meet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unmet {
    /// A required input needs a value that is not null.
    Required,
    /// An input of the release refuses the value.
    Input(ValueProblem),
    /// An inline release has no input of this name.
    NoInput,
}

impl std::fmt::Display for SettingsProblem {
    /// `<dotted path>: <what is wrong>`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = if self.at.is_empty() {
            "the values"
        } else {
            &self.at
        };
        match &self.unmet {
            Unmet::Required => write!(f, "{name}: needs a value"),
            Unmet::Input(problem) => write!(f, "{name}: {problem}"),
            Unmet::NoInput => write!(f, "{name}: is not an input"),
        }
    }
}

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
pub fn secret_key(at: &SecretRef) -> String {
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
    /// The release's inputs, in the order a form shows them.
    pub inputs: Vec<Input>,
    /// An inline release, whose values are its inputs' and patch its objects.
    pub inline: bool,
    /// The catalog's layer: the release's values; empty for an inline release.
    pub catalog: Map<String, Value>,
    /// The person's layer the plan writes.
    pub layer: Map<String, Value>,
    /// The paths of the values the engine made in this plan.
    pub generated: Vec<String>,
    /// Where the values fail `inputs`; the install is refused until there is none.
    pub problems: Vec<SettingsProblem>,
    /// The plan writes `layer` if given, changed by generation, or in
    /// [`Inputs::unmigrated`]. Otherwise the plan does not write the person's layer.
    pub write: bool,
}

/// One Secret key of a component, with the value the plan writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretValue {
    /// The component.
    pub component: String,
    /// The key, as the catalog declares it.
    pub secret: SecretRef,
    /// Where the value comes from.
    pub state: InputState,
    /// The value to write, absent when missing or invalid.
    pub value: Option<String>,
    /// Why a given or generated value fails the input's schema.
    pub problem: Option<SettingsProblem>,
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
    order
        .iter()
        .filter_map(|id| snapshot.components.get(id))
        .flat_map(|file| {
            file.declaration
                .inputs
                .iter()
                .filter(|i| i.generate == Some(Generate::ClusterIp))
                .flat_map(move |input| {
                    [inputs.given, inputs.kept]
                        .into_iter()
                        .filter_map(move |values| held(values.get(&file.id)?, input)?.parse().ok())
                })
        })
        .collect()
}

/// A generated value already in a person's layer.
pub(crate) fn held<'a>(settings: &'a Settings, input: &Input) -> Option<&'a str> {
    input.patches.iter().find_map(|patch| {
        let layer = settings.releases.get(patch.release.as_ref()?)?;
        patch.patch.iter().find_map(|op| {
            let path = op.values_path()?;
            value_at(layer, path.iter().map(String::as_str))?
                .as_str()
                .filter(|s| !s.is_empty())
        })
    })
}

/// The person's layer of each chart release of `file` and the value of each Secret key.
///
/// A release's layer is the given one, else the kept one; each generated value it does not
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
    let mut generated = BTreeMap::new();
    for input in &file.declaration.inputs {
        let Some(how) = input.generate else { continue };
        if input.secret_ref.is_some() {
            continue;
        }
        let old = given
            .and_then(|s| held(s, input))
            .or_else(|| kept.and_then(|s| held(s, input)));
        let value = if let Some(value) = old {
            value.to_owned()
        } else if let Some(value) = generate(file, how, inputs.addresses, picked, random)? {
            value
        } else {
            continue;
        };
        generated.insert(
            &input.name,
            (InputValue::from(Scalar::String(value)), old.is_none()),
        );
    }
    for release in file.declaration.releases.iter().filter_map(Release::helm) {
        let given_layer = given.and_then(|s| s.releases.get(&release.name));
        let kept_layer = kept.and_then(|s| s.releases.get(&release.name));
        let mut layer = given_layer.or(kept_layer).cloned().unwrap_or_default();
        let fields = file.declaration.release_inputs(&release.name);
        let mut made = Vec::new();
        for input in &fields {
            let invalid = |message| InputError {
                component: file.id.clone(),
                message,
            };
            let Some((value, fresh)) = generated.get(&input.name) else {
                check_targets(&layer, &release.values, input).map_err(invalid)?;
                continue;
            };
            // Generated values can come from the kept layer even when the caller replaces it.
            if let Some(source) = kept_layer
                && given.and_then(|s| held(s, input)).is_none()
            {
                check_targets(source, &release.values, input).map_err(invalid)?;
            }
            set_input(&mut layer, &release.values, input, Some(value)).map_err(invalid)?;
            if *fresh {
                made.extend(
                    input
                        .values_paths()
                        .unwrap_or_default()
                        .iter()
                        .map(|p| p.join(".")),
                );
            }
        }
        let mut values = release.values.clone();
        merge_values(&mut values, layer.clone());
        resolved.releases.push(ReleaseSettings {
            component: file.id.clone(),
            release: release.name.clone(),
            inline: false,
            catalog: release.values.clone(),
            problems: values_problems(&fields, &values),
            inputs: fields,
            write: given_layer.is_some()
                || (!layer.is_empty() && kept_layer != Some(&layer))
                || inputs
                    .unmigrated
                    .contains(&format!("{}/{}", file.id, release.name)),
            layer,
            generated: made,
        });
    }
    resolved.releases.extend(inline_settings(file, inputs));
    resolved.secrets = resolve_secrets(file, inputs, picked, random)?;
    Ok(resolved)
}

fn resolve_secrets(
    file: &ComponentFile,
    inputs: Inputs<'_>,
    picked: &mut BTreeSet<IpAddr>,
    random: &mut impl FnMut(&mut [u8]) -> Result<(), String>,
) -> Result<Vec<SecretValue>, InputError> {
    let given = inputs.given.get(&file.id);
    let kept = inputs.kept.get(&file.id);
    let mut secrets = Vec::new();
    for (secret, at) in file.declaration.secrets() {
        let key = secret_key(at);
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
        // A tighter schema must not prevent an upgrade that keeps an existing key.
        let problem = match (&state, &value) {
            (InputState::Given | InputState::Generated, Some(text)) => secret
                .schema
                .problem(&InputValue::from(Scalar::String(text.clone())))
                .map(|why| SettingsProblem {
                    at: secret.name.clone(),
                    unmet: Unmet::Input(why),
                }),
            _ => None,
        };
        secrets.push(SecretValue {
            component: file.id.clone(),
            secret: at.clone(),
            state,
            value: value.filter(|_| problem.is_none()),
            problem,
        });
    }
    Ok(secrets)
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
        .filter_map(|release| {
            let Release::Inline(release) = release else {
                return None;
            };
            let fields = file.declaration.release_inputs(&release.name);
            if fields.is_empty() {
                return None;
            }

            let given = layer_of(inputs.given, &release.name);
            let write = given.is_some();
            let layer = given
                .or_else(|| layer_of(inputs.kept, &release.name))
                .unwrap_or_default();
            Some(ReleaseSettings {
                component: file.id.clone(),
                release: release.name.clone(),
                inline: true,
                catalog: Map::new(),
                problems: input_problems(&fields, &layer),
                inputs: fields,
                write,
                layer,
                generated: Vec::new(),
            })
        })
        .collect()
}

/// Where `values`, the merged Helm values of a chart release, fail its `inputs`, by dotted path.
#[must_use]
pub fn values_problems(inputs: &[Input], values: &Map<String, Value>) -> Vec<SettingsProblem> {
    inputs
        .iter()
        .flat_map(|input| {
            let paths = input.values_paths().unwrap_or_default();
            paths.into_iter().filter_map(move |path| {
                // Helm takes a null out of the values, and gets an empty string as it is.
                let value = value_at(values, path.iter().map(String::as_str))
                    .filter(|v| !(v.is_null() || input.required && is_empty(v)));
                let unmet = unmet(input, value)?;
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

/// The Secrets of a component's inputs, as `namespace/name`; a removal leaves them, since a
/// new install reads their keys back.
#[must_use]
pub fn input_secrets(file: &ComponentFile) -> Vec<String> {
    let mut names: Vec<String> = file
        .declaration
        .secrets()
        .map(|(_, at)| {
            format!(
                "{}/{}",
                at.namespace.as_deref().unwrap_or_default(),
                at.name
            )
        })
        .collect();
    names.sort();
    names.dedup();
    names
}

#[cfg(test)]
mod tests {
    use serde_json::json;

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

    fn velero_layer(value: &str) -> Value {
        json!({"podAnnotations": {"example": value}})
    }

    fn velero_given() -> Values {
        settings_of("velero", &[("velero", velero_layer("backups"))], &[])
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
        for name in ["service", "other"] {
            velero.declaration.inputs.push(
                serde_json::from_value(json!({
                    "name": name, "description": "Test address", "schema": {"type": "string"},
                    "generate": {"type": "clusterIP"},
                    "patches": [{"release": "velero", "patch": [
                        {"op": "add", "path": format!("/{name}/clusterIP"), "value": "$value"}
                    ]}]
                }))
                .unwrap(),
            );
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
    fn zot_keeps_its_generated_address_when_the_next_install_has_no_cidr() {
        let snapshot = fixture::snapshot();
        let id = "zeabur-builder";
        let addresses = addresses("10.43.0.0/16", &["10.43.0.1"]);
        let zot = |inputs| {
            resolved(&snapshot, id, inputs)
                .releases
                .into_iter()
                .find(|r| r.release == "zot")
                .unwrap()
        };
        let first = zot(Inputs {
            addresses: Some(&addresses),
            ..none()
        });
        assert_eq!(first.layer["service"]["clusterIP"], "10.43.0.2");
        assert!(first.write);
        let kept = settings_of(id, &[("zot", Value::Object(first.layer.clone()))], &[]);
        let again = zot(Inputs {
            kept: &kept,
            ..none()
        });
        assert_eq!(again.layer, first.layer);
        assert!(!again.write);
        assert_eq!(again.generated, Vec::<String>::new());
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
        let kept = settings_of("velero", &[("velero", kept)], &[]);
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
        let given = settings_of("velero", &[("velero", layer)], &[]);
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
    fn a_component_keeps_a_generated_key_and_a_required_oauth_secret() {
        for (id, path) in [
            ("velero", "velero/velero-backup-key/key"),
            (
                "tailscale-operator",
                "tailscale/operator-oauth/client_secret",
            ),
        ] {
            let kept = settings_of(id, &[], &[(path, "already present")]);
            let resolved = with_inputs(id, &Values::new(), &kept);
            let secret = key(&resolved, path);
            assert_eq!(secret.state, InputState::Kept);
            assert_eq!(secret.value.as_deref(), Some("already present"));
        }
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
            ["velero/velero-backup-key",]
        );
        assert_eq!(
            input_secrets(&snapshot.components["tailscale-operator"]),
            ["tailscale/operator-oauth"]
        );
    }

    /// A snapshot whose longhorn chart holds `values` and has `inputs`.
    fn with_chart_inputs(values: Value, inputs: Value) -> Snapshot {
        let mut snapshot = fixture::snapshot();
        let declaration = &mut snapshot.components.get_mut("longhorn").unwrap().declaration;
        let Some(Release::Helm(chart)) = declaration.releases.first_mut() else {
            panic!("longhorn starts with a chart release");
        };
        chart.values = map(values);
        declaration.inputs = serde_json::from_value(inputs).unwrap();
        snapshot
    }

    fn chart_input(name: &str, required: bool, schema: &Value, operation: &Value) -> Value {
        json!({
            "name": name, "description": name, "required": required, "schema": schema,
            "patches": [{"release": "longhorn", "patch": [operation]}],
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
                    "patches": [{"release": "longhorn", "patch": [replace("/web/proxies"), replace("/websecure/proxies")]}],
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
            .map(|i| i.values_paths().unwrap())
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
    fn editing_a_nested_item_copies_the_outer_list_and_preserves_other_entries() {
        let snapshot = fixture::snapshot();
        let c = &snapshot.components["local-path-provisioner"].declaration;
        let input = c.inputs.iter().find(|i| i.name == "directory").unwrap();
        let mut base = c
            .release("local-path-provisioner")
            .unwrap()
            .helm()
            .unwrap()
            .values
            .clone();
        let Some(Value::Array(nodes)) = base.get_mut("nodePathMap") else {
            panic!("no nodePathMap")
        };
        nodes.push(json!({"node":"other","paths":["/other"]}));
        let mut layer = Map::new();
        set_input(
            &mut layer,
            &base,
            input,
            Some(&input.schema.parse("/data").unwrap()),
        )
        .unwrap();
        assert_eq!(
            lookup(&layer, "nodePathMap.0.paths.0"),
            Some(&json!("/data"))
        );
        assert_eq!(
            layer["nodePathMap"][0]["node"],
            "DEFAULT_PATH_FOR_NON_LISTED_NODES"
        );
        assert_eq!(layer["nodePathMap"][1], base["nodePathMap"][1]);
        assert_eq!(values_problems(std::slice::from_ref(input), &layer), []);
        set_input(&mut layer, &base, input, None).unwrap();
        assert!(layer.is_empty());
    }

    #[test]
    fn choosing_and_clearing_projects_also_sets_and_clears_the_literal() {
        let snapshot = fixture::snapshot();
        let c = &snapshot.components["seaweedfs-operator"].declaration;
        let input = &c.inputs[0];
        let base = &c
            .release("seaweedfs-operator")
            .unwrap()
            .helm()
            .unwrap()
            .values;
        let mut layer = map(json!({"rbac":{"other":true}}));
        let original = layer.clone();
        for clear in [None, Some(input.schema.parse("[]").unwrap())] {
            set_input(&mut layer, base, input, clear.as_ref()).unwrap();
            assert_eq!(layer, original);
            set_input(
                &mut layer,
                base,
                input,
                Some(&input.schema.parse(r#"["team-a"]"#).unwrap()),
            )
            .unwrap();
            assert_eq!(layer["watchNamespaces"], json!(["team-a"]));
            assert_eq!(layer["rbac"]["clusterWide"], false);
            assert_eq!(values_problems(std::slice::from_ref(input), &layer), []);
            set_input(&mut layer, base, input, clear.as_ref()).unwrap();
            assert_eq!(layer, original);
        }
    }
}
