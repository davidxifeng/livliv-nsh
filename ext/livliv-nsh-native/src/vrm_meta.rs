//! What a VRM says of itself, as three-vrm reads it: its meta and terms, the
//! bones of its humanoid, its expressions and its look. 1.0 and 0.x say them
//! differently; here they come out in one shape.

use std::collections::{BTreeMap, BTreeSet};

use nsh_core::JsonValue;
use nsh_core::prelude::*;
use serde_json::Value;

use crate::{
    glb::{Glb, Refused},
    vrm::REQUIRED,
    vrm_mesh::Surface,
};

/// VRM 0.x's thumb bones under the names 1.0 gives them (`thumbBoneNameMap`).
const THUMBS: [(&str, &str); 4] =
    [("leftThumbProximal", "leftThumbMetacarpal"), ("leftThumbIntermediate", "leftThumbProximal"), ("rightThumbProximal", "rightThumbMetacarpal"), ("rightThumbIntermediate", "rightThumbProximal")];

/// The expressions every VRM may hold (`VRMExpressionPresetName`); any other name is the file's own.
const PRESETS: [&str; 18] = [
    "aa", "ih", "ou", "ee", "oh", "blink", "happy", "angry", "sad", "relaxed", "lookUp", "surprised", "lookDown", "lookLeft", "lookRight", "blinkLeft", "blinkRight", "neutral",
];

/// VRM 0.x's blend shape presets under the names 1.0 gives them (`v0v1PresetNameMap`).
const V0_PRESETS: [(&str, &str); 17] = [
    ("a", "aa"),
    ("e", "ee"),
    ("i", "ih"),
    ("o", "oh"),
    ("u", "ou"),
    ("blink", "blink"),
    ("joy", "happy"),
    ("angry", "angry"),
    ("sorrow", "sad"),
    ("fun", "relaxed"),
    ("lookup", "lookUp"),
    ("lookdown", "lookDown"),
    ("lookleft", "lookLeft"),
    ("lookright", "lookRight"),
    ("blink_l", "blinkLeft"),
    ("blink_r", "blinkRight"),
    ("neutral", "neutral"),
];

/// The feelings a VRM's expressions may hold (`FEELINGS`), with their labels in English (`LABELS`).
pub(crate) const FEELINGS: [(&str, &str); 5] = [("happy", "Happy"), ("angry", "Angry"), ("sad", "Sad"), ("relaxed", "Relaxed"), ("surprised", "Surprised")];

/// Who made an avatar (`VrmTerms.author`).
#[derive(Clone, Debug, Default, PartialEq, JsObject)]
pub struct VrmAuthor {
    /// Their name.
    pub name: String,
}

/// The licence an avatar is under (`VrmTerms.license`): 0.x names a licence, 1.0 links to one.
#[derive(Clone, Debug, Default, PartialEq, JsObject)]
pub struct VrmLicense {
    /// The licence's id, where it names one.
    pub id: Option<String>,
    /// Where its terms are.
    pub url: Option<String>,
}

/// The terms a VRM's author set, 1.0 and 0.x said alike (`VrmTerms`).
#[derive(Clone, Debug, Default, PartialEq, JsObject)]
pub struct VrmTerms {
    /// The spec the file follows: `1` or `0`.
    pub spec: String,
    /// Who made it.
    pub author: Option<VrmAuthor>,
    /// The licence it is under.
    pub license: Option<VrmLicense>,
    /// Who may play the avatar: `author`, `licensed`, or `everyone`.
    #[prop(rename = "use")]
    pub allowed: Option<String>,
    /// The avatar in commercial work: `disallow`, `personal non-profit`, `personal profit`, `allow` or `corporation`.
    pub commercial: Option<String>,
    /// Whether it may be used in work with violence.
    pub violence: Option<bool>,
    /// Whether it may be used in work with sex.
    pub sexual: Option<bool>,
    /// Passing the file on (1.0; none in 0.x, whose terms are in its licence).
    pub redistribution: Option<bool>,
    /// Whether it may be changed, and how.
    pub modification: Option<String>,
    /// The meta as the file wrote it.
    pub raw: JsonValue,
}

impl VrmTerms {
    /// The terms serialized in the golden JSON shape (every field present, `null` when unset).
    #[cfg(test)]
    pub fn to_json(&self) -> Value {
        use serde_json::json;
        let license = self.license.as_ref().map(|license| {
            let mut said = json!({});
            if let Some(id) = &license.id {
                said["id"] = json!(id);
            }
            if let Some(url) = &license.url {
                said["url"] = json!(url);
            }
            said
        });
        let mut out = json!({ "spec": self.spec });
        out["author"] = self.author.as_ref().map_or(Value::Null, |author| json!({ "name": author.name }));
        out["license"] = license.unwrap_or(Value::Null);
        for (key, value) in [
            ("use", self.allowed.as_ref().map(|s| json!(s))),
            ("commercial", self.commercial.as_ref().map(|s| json!(s))),
            ("violence", self.violence.map(|b| json!(b))),
            ("sexual", self.sexual.map(|b| json!(b))),
            ("redistribution", self.redistribution.map(|b| json!(b))),
            ("modification", self.modification.as_ref().map(|s| json!(s))),
        ] {
            out[key] = value.unwrap_or(Value::Null);
        }
        out["raw"] = self.raw.clone();
        out
    }
}

/// The meta of a VRM 1.0 as three-vrm hands it round (`VRMMetaLoaderPlugin`), or none when the file has none.
pub(crate) fn meta_v1(v1: &Value) -> Option<Value> {
    let meta = v1.get("meta")?;
    let mut out = serde_json::json!({ "metaVersion": "1" });
    for key in [
        "name",
        "version",
        "authors",
        "copyrightInformation",
        "contactInformation",
        "references",
        "thirdPartyLicenses",
        "licenseUrl",
        "avatarPermission",
        "allowExcessivelyViolentUsage",
        "allowExcessivelySexualUsage",
        "commercialUsage",
        "allowPoliticalOrReligiousUsage",
        "allowAntisocialOrHateUsage",
        "creditNotation",
        "allowRedistribution",
        "modification",
        "otherLicenseUrl",
    ] {
        if let Some(value) = meta.get(key) {
            out[key] = value.clone();
        }
    }
    Some(out)
}

/// The same for a VRM 0.x.
pub(crate) fn meta_v0(v0: &Value) -> Option<Value> {
    let meta = v0.get("meta")?;
    let mut out = serde_json::json!({ "metaVersion": "0" });
    for key in [
        "allowedUserName",
        "author",
        "commercialUssageName",
        "contactInformation",
        "licenseName",
        "otherLicenseUrl",
        "otherPermissionUrl",
        "reference",
        "sexualUssageName",
        "title",
        "version",
        "violentUssageName",
    ] {
        if let Some(value) = meta.get(key) {
            out[key] = value.clone();
        }
    }
    Some(out)
}

/// How an expression overrides blink, lookAt, or mouth channels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OverrideMode {
    #[default]
    None,
    Block,
    Blend,
}

impl OverrideMode {
    fn from_json(value: Option<&Value>) -> Self {
        match value.and_then(Value::as_str) {
            Some("block") => Self::Block,
            Some("blend") => Self::Blend,
            _ => Self::None,
        }
    }
}

/// An expression the page may set: its id, its label, and how the file drives the mesh with it.
#[derive(Clone, Debug, PartialEq)]
pub struct Expression {
    pub id: String,
    pub label: String,
    /// Whether it is binary: below half it is off, above it is whole.
    pub binary: bool,
    /// What it overrides: `[blink, lookAt, mouth]`.
    pub over: [OverrideMode; 3],
    /// The morph targets it bends: `(surface, target, weight)`.
    pub binds: Vec<(usize, usize, f32)>,
}

impl Expression {
    /// An expression the file says nothing of beyond its name.
    fn named(id: &str, label: &str) -> Self {
        Self { id: id.into(), label: (*label).into(), binary: false, over: [OverrideMode::None; 3], binds: Vec::new() }
    }
}

struct RawExpression {
    binary: bool,
    over: [OverrideMode; 3],
    binds: Vec<(Option<usize>, Option<usize>, usize, f32)>,
}

/// Every expression the file has, with what it overrides and the morph targets it bends (`morphTargetBinds`
/// in 1.0, `binds` in 0.x).
pub(crate) fn read_expressions(glb: &Glb, v1: Option<&Value>, surfaces: &[Surface]) -> Vec<Expression> {
    let number = |value: Option<&Value>| value.and_then(Value::as_f64).unwrap_or(1.0) as f32;
    let mut raw: BTreeMap<String, RawExpression> = BTreeMap::new();
    if let Some(v1) = v1.filter(|_| glb.list("extensionsUsed").iter().any(|used| used.as_str() == Some("VRMC_vrm"))) {
        for group in ["preset", "custom"] {
            let Some(defs) = v1.pointer(&format!("/expressions/{group}")).and_then(Value::as_object) else { continue };
            for (name, def) in defs {
                let binds = def
                    .get("morphTargetBinds")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(|bind| {
                        (
                            bind.get("node").and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()),
                            None,
                            bind.get("index").and_then(Value::as_u64).unwrap_or(0) as usize,
                            number(bind.get("weight")),
                        )
                    })
                    .collect();
                let over = [
                    OverrideMode::from_json(def.get("overrideBlink")),
                    OverrideMode::from_json(def.get("overrideLookAt")),
                    OverrideMode::from_json(def.get("overrideMouth")),
                ];
                raw.insert(
                    name.clone(),
                    RawExpression { binary: def.get("isBinary").and_then(Value::as_bool).unwrap_or(false), over, binds },
                );
            }
        }
    }
    if let Some(groups) = glb.json.pointer("/extensions/VRM/blendShapeMaster/blendShapeGroups").and_then(Value::as_array) {
        for group in groups {
            let name = group
                .get("presetName")
                .and_then(Value::as_str)
                .and_then(v0_preset)
                .map(str::to_owned)
                .or_else(|| group.get("name").and_then(Value::as_str).map(str::to_owned));
            let Some(name) = name else { continue };
            if raw.contains_key(&name) {
                continue;
            }
            let binds = group
                .get("binds")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|bind| {
                    // VRM 0.x bind weights are percentages in [0, 100] (defaulting to 100).
                    let weight = (bind.get("weight").and_then(Value::as_f64).unwrap_or(100.0) * 0.01) as f32;
                    (
                        None,
                        bind.get("mesh").and_then(Value::as_u64).and_then(|m| usize::try_from(m).ok()),
                        bind.get("index").and_then(Value::as_u64).unwrap_or(0) as usize,
                        weight,
                    )
                })
                .collect();
            raw.insert(
                name,
                RawExpression { binary: group.get("isBinary").and_then(Value::as_bool).unwrap_or(false), over: [OverrideMode::None; 3], binds },
            );
        }
    }
    raw.into_iter()
        .map(|(name, RawExpression { binary, over, binds })| {
            let binds = binds
                .iter()
                .flat_map(|(node, mesh, target, weight)| {
                    surfaces
                        .iter()
                        .enumerate()
                        .filter(|(_, surface)| node.is_some_and(|node| surface.node == node) || mesh.is_some_and(|mesh| surface.mesh == mesh))
                        .map(move |(index, _)| (index, *target, *weight))
                })
                .collect();
            Expression { id: name.clone(), label: name, binary, over, binds }
        })
        .collect()
}

/// Whether the page takes the licence a VRM 1.0 names: it does, whatever URL that is, as the web player
/// has it; a meta with no URL to take is refused as three-vrm refuses it.
pub(crate) fn license_taken(v1: &Value, file: &str) -> Result<(), Refused> {
    let license = v1.pointer("/meta/licenseUrl");
    if license.is_some_and(Value::is_string) {
        return Ok(());
    }
    Err(Refused::new(
        "not-a-model",
        file,
        format!("is not a VRM this player can read (VRMMetaLoaderPlugin: The license url \"{}\" is not accepted)", said(license)),
    ))
}

/// The terms in one shape, whichever spec wrote them (`vrmTerms`).
pub(crate) fn terms(meta: &Value) -> Option<VrmTerms> {
    // a string that says something: an exporter's placeholder ("undefined") is none
    let text = |v: Option<&Value>| v.and_then(Value::as_str).filter(|s| !s.trim().is_empty() && *s != "undefined").map(|s| s.trim().to_owned());
    let yes = |v: Option<&Value>| match v {
        Some(Value::Bool(b)) => Some(*b),
        Some(Value::String(s)) if s == "Allow" => Some(true),
        Some(Value::String(s)) if s == "Disallow" => Some(false),
        _ => None,
    };
    let field = |key: &str| meta.get(key);
    if field("metaVersion").and_then(Value::as_str) == Some("0") {
        let url = text(field("otherLicenseUrl"));
        let id = text(field("licenseName"));
        return Some(VrmTerms {
            spec: "0".into(),
            author: text(field("author")).map(|name| VrmAuthor { name }),
            license: (id.is_some() || url.is_some()).then_some(VrmLicense { id, url }),
            allowed: match field("allowedUserName").and_then(Value::as_str) {
                Some("Everyone") => Some("everyone".into()),
                Some("ExplicitlyLicensedPerson") => Some("licensed".into()),
                Some("OnlyAuthor") => Some("author".into()),
                _ => None,
            },
            commercial: match field("commercialUssageName").and_then(Value::as_str) {
                Some("Allow") => Some("allow".into()),
                Some("Disallow") => Some("disallow".into()),
                _ => None,
            },
            violence: yes(field("violentUssageName")),
            sexual: yes(field("sexualUssageName")),
            redistribution: None,
            modification: None,
            raw: meta.clone(),
        });
    }
    let authors: Vec<String> = field("authors").and_then(Value::as_array).into_iter().flatten().filter_map(|a| text(Some(a))).collect();
    let url = text(field("licenseUrl"));
    Some(VrmTerms {
        spec: "1".into(),
        author: (!authors.is_empty()).then(|| VrmAuthor { name: authors.join(", ") }),
        license: url.is_some().then_some(VrmLicense { id: None, url }),
        allowed: match field("avatarPermission").and_then(Value::as_str) {
            Some("everyone") => Some("everyone".into()),
            Some("onlySeparatelyLicensedPerson") => Some("licensed".into()),
            Some("onlyAuthor") => Some("author".into()),
            _ => None,
        },
        commercial: match field("commercialUsage").and_then(Value::as_str) {
            Some("corporation") => Some("corporation".into()),
            Some("personalProfit") => Some("personal profit".into()),
            Some("personalNonProfit") => Some("personal non-profit".into()),
            _ => None,
        },
        violence: yes(field("allowExcessivelyViolentUsage")),
        sexual: yes(field("allowExcessivelySexualUsage")),
        redistribution: yes(field("allowRedistribution")),
        modification: text(field("modification")),
        raw: meta.clone(),
    })
}

/// What `String()` makes of a JSON value.
fn said(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Array(_)) => "object Array".into(),
        Some(Value::Object(_)) => "[object Object]".into(),
        Some(Value::Null) | None => "undefined".into(),
    }
}

/// The bones of a VRM 1.0's humanoid: each bone's name, and the node it is bound to; none when the file has
/// no humanoid at all. One without the bones VRM requires is refused, naming them.
pub(crate) fn humanoid_v1(glb: &Glb, v1: &Value, file: &str) -> Result<Option<BTreeMap<String, usize>>, Refused> {
    let Some(bones) = v1.pointer("/humanoid/humanBones").and_then(Value::as_object) else {
        return Ok(None);
    };
    // a file written with the old names of the thumb bones: read with the new ones
    let old_thumbs = bones.contains_key("leftThumbIntermediate") || bones.contains_key("rightThumbIntermediate");
    let count = glb.list("nodes").len();
    let mut named = BTreeMap::new();
    for (name, bone) in bones {
        let name = if old_thumbs { THUMBS.iter().find(|(old, _)| old == name).map_or(name.as_str(), |(_, new)| *new) } else { name.as_str() };
        if let Some(node) = bone.get("node").and_then(Value::as_u64).filter(|node| (*node as usize) < count) {
            named.insert(name.to_owned(), node as usize);
        }
    }
    required(&named, file)?;
    Ok(Some(named))
}

/// The same for a VRM 0.x, whose bones are a list.
pub(crate) fn humanoid_v0(glb: &Glb, v0: &Value, file: &str) -> Result<Option<BTreeMap<String, usize>>, Refused> {
    let Some(bones) = v0.pointer("/humanoid/humanBones") else {
        return Ok(None);
    };
    let count = glb.list("nodes").len();
    let mut named = BTreeMap::new();
    for bone in bones.as_array().into_iter().flatten() {
        let (Some(name), Some(node)) = (bone.get("bone").and_then(Value::as_str), bone.get("node").and_then(Value::as_u64)) else { continue };
        let name = THUMBS.iter().find(|(old, _)| *old == name).map_or(name, |(_, new)| *new);
        // a bone twice is the first one's
        if node as usize >= count || named.contains_key(name) {
            continue;
        }
        named.insert(name.to_owned(), node as usize);
    }
    required(&named, file)?;
    Ok(Some(named))
}

/// A humanoid without the bones VRM requires is no VRM (`_ensureRequiredBonesExist`), said in words for the
/// person who exported it (`unreadable`).
fn required(named: &BTreeMap<String, usize>, file: &str) -> Result<(), Refused> {
    let missing: Vec<&str> = REQUIRED.iter().copied().filter(|bone| !named.contains_key(*bone)).collect();
    if missing.is_empty() {
        return Ok(());
    }
    let missing: String = missing.join(", ").chars().take(200).collect();
    Err(Refused::new(
        "invalid",
        file,
        format!("lacks humanoid bones VRM requires ({missing}): assign them in the exporter (VRM Add-on for Blender: the VRM Humanoid panel) and export again"),
    ))
}

/// The names of the file's expressions, in the order three-vrm lists them.
pub(crate) fn expression_names(glb: &Glb, v1: Option<&Value>) -> Vec<String> {
    if let Some(expressions) = v1.and_then(|v1| v1.get("expressions")) {
        let mut names = Vec::new();
        // the presets first, by their preset names; then the file's own, which may not take a preset's name
        for (own, kind) in [(false, "preset"), (true, "custom")] {
            for (name, expression) in expressions.get(kind).and_then(Value::as_object).into_iter().flatten() {
                if !expression.is_null() && PRESETS.contains(&name.as_str()) != own && !names.contains(name) {
                    names.push(name.clone());
                }
            }
        }
        return names;
    }
    // 0.x: blend shape groups, each by the preset it is or else by its own name
    let mut names: Vec<String> = Vec::new();
    for group in glb.at("/extensions/VRM/blendShapeMaster/blendShapeGroups").and_then(Value::as_array).into_iter().flatten() {
        let preset = group.get("presetName").and_then(Value::as_str);
        let name = match V0_PRESETS.iter().find(|(old, _)| Some(*old) == preset) {
            Some((_, new)) => Some((*new).to_owned()),
            None => group.get("name").and_then(Value::as_str).map(str::to_owned),
        };
        if let Some(name) = name.filter(|name| !names.contains(name)) {
            names.push(name);
        }
    }
    names
}

/// The expressions the page may set (`load`), and what the file adds of its own: the id it goes by here and
/// its name in the file. A feeling 0.x has no preset for (VRoid's Surprised) goes by our id.
pub(crate) fn expressions(has: &BTreeSet<String>) -> (Vec<Expression>, Vec<(String, String)>) {
    let mut custom: Vec<(String, String)> = Vec::new();
    for name in has.iter().filter(|name| !PRESETS.contains(&name.as_str())) {
        let lower = name.to_lowercase();
        let id = if FEELINGS.iter().any(|(feeling, _)| feeling == &lower) { lower } else { name.clone() };
        if !custom.iter().any(|(seen, _)| *seen == id) {
            custom.push((id, name.clone()));
        }
    }
    let mut listed: Vec<Expression> = FEELINGS
        .iter()
        .filter(|(feeling, _)| *feeling != "happy" && has.contains(*feeling) && !custom.iter().any(|(id, _)| id == *feeling))
        .map(|(feeling, label)| Expression::named(feeling, label))
        .collect();
    if has.contains("happy") {
        listed.insert(0, Expression::named("happy", "Happy"));
    }
    for (id, name) in &custom {
        if !listed.iter().any(|e| &e.id == id) {
            let lower = name.to_lowercase();
            let label = FEELINGS.iter().find(|(feeling, _)| *feeling == lower && id == &lower).map_or(name.clone(), |(_, label)| (*label).to_owned());
            listed.push(Expression::named(id, &label));
        }
    }
    (listed, custom)
}

/// A VRM 0.x blend shape preset under the name 1.0 gives it (`v0v1PresetNameMap`).
fn v0_preset(preset: &str) -> Option<&'static str> {
    V0_PRESETS.iter().find(|(from, _)| *from == preset).map(|(_, to)| *to)
}

/// Whether the file's look is done with the eye bones (`true`), with expressions (`false`), or is not there.
pub(crate) fn look_bones(glb: &Glb, v1: Option<&Value>) -> Option<bool> {
    match v1 {
        Some(v1) => v1.get("lookAt")?.get("type").and_then(Value::as_str).map(|kind| kind == "bone"),
        None => glb.at("/extensions/VRM/firstPerson/lookAtTypeName").and_then(Value::as_str).map(|kind| kind == "Bone"),
    }
}

/// The four look range maps (inner, outer, down, up), each its input maximum and output scale, as three-vrm
/// reads them: 1.0's `rangeMap*`, 0.x's degree maps (whose curve it reads as a straight line).
pub(crate) fn look_map(glb: &Glb, v1: Option<&Value>) -> [[f64; 2]; 4] {
    let mut out = [[90.0, 1.0]; 4];
    let read = |value: Option<&Value>, into: &mut [f64; 2]| {
        let Some(value) = value else { return };
        if let Some(max) = value.get("inputMaxValue").and_then(Value::as_f64).or_else(|| value.get("xRange").and_then(Value::as_f64)) {
            into[0] = max.max(0.01);
        }
        if let Some(scale) = value.get("outputScale").and_then(Value::as_f64).or_else(|| value.get("yRange").and_then(Value::as_f64)) {
            into[1] = scale;
        }
    };
    match v1 {
        Some(v1) => {
            read(v1.pointer("/lookAt/rangeMapHorizontalInner"), &mut out[0]);
            read(v1.pointer("/lookAt/rangeMapHorizontalOuter"), &mut out[1]);
            read(v1.pointer("/lookAt/rangeMapVerticalDown"), &mut out[2]);
            read(v1.pointer("/lookAt/rangeMapVerticalUp"), &mut out[3]);
        }
        None => {
            read(glb.at("/extensions/VRM/firstPerson/lookAtHorizontalInner"), &mut out[0]);
            read(glb.at("/extensions/VRM/firstPerson/lookAtHorizontalOuter"), &mut out[1]);
            read(glb.at("/extensions/VRM/firstPerson/lookAtVerticalDown"), &mut out[2]);
            read(glb.at("/extensions/VRM/firstPerson/lookAtVerticalUp"), &mut out[3]);
        }
    }
    out
}

/// Why a file with VRM data in it is yet no VRM this player plays (`load`, after three-vrm has said nothing
/// of it): said as the web player says it.
pub(crate) fn no_vrm(file: &str, v1: Option<&Value>, v0: Option<&Value>) -> Refused {
    let spec = v1.and_then(|v1| v1.get("specVersion"));
    if v1.is_some() && !matches!(spec.and_then(Value::as_str), Some("1.0") | Some("1.0-beta")) {
        return Refused::new("not-a-model", file, format!("is VRM {}, and this player reads VRM 1.0 and 0.x", said(spec)));
    }
    let ext = v1.or(v0);
    match ext {
        Some(ext) if ext.get("meta").is_none() => Refused::new(
            "invalid",
            file,
            "is a VRM without its meta (the avatar's name, author and terms), which a VRM must have: fill it in in the exporter (VRM Add-on for Blender: the VRM Meta panel) and export again",
        ),
        Some(ext) if ext.get("humanoid").is_none() => Refused::new(
            "invalid",
            file,
            "is a VRM without a humanoid (its bones by name), which a VRM must have: set it up in the exporter and export again",
        ),
        Some(_) => Refused::new("not-a-model", file, "has VRM data this player cannot read"),
        None => Refused::new("not-a-model", file, "is a glTF without VRM data (exported as plain glTF? VRM exporters write a .vrm)"),
    }
}
