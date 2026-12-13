//! Text Stagger presets and the default Stagger.
//!
//! A Stagger preset is an animation preset file (`<name>.ecpreset`, [`PRESET_TAG`]) whose `stagger`
//! block holds a Stagger's look: Based On, the expression's settings (`delayFrames`, `order`,
//! `seed`, `bounce`, `animateOut`), the start state (`start`: animator property -> value; `axes`: variable font
//! axis tag -> the value the text starts at) and the Progress keys from 0 s (`progress`). Where in
//! time a Stagger starts and what its parts are named are not part of the look.
//!
//! A Stagger made from a preset follows it: its expression names the preset and the revision (a
//! hash of the `stagger` block) it was made from ([`PresetLink`]). `text.updateStaggers` makes every
//! Stagger whose preset has changed since again from the preset, keeping where its Progress starts.
//! Presets are found by name in the folder the caller gives (the Presets folder), so a project
//! opened elsewhere finds the preset of the same name there.
//!
//! The default Stagger (`text.setStaggerDefault`) is a look kept in Settings; `layer.addTextStagger`
//! starts from it.

use effectcraft_keyframe::Value as KV;
use effectcraft_project::build::Ids;
use effectcraft_project::text_stagger::{self, PresetLink, StaggerSettings};
use effectcraft_project::{Expression, ItemId, Layer, LayerId, LayerSource, Node};
use effectcraft_time::Tick;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use super::animation::{PRESET_TAG, PRESET_VERSION};
use super::text_anim::layer_font_axes;
use super::text_stagger::{
    AxisStart, BASED_ON, NewStagger, axes_from, axis_base, based_on_p, build_stagger, builtin_keys, find, has_stagger, keys_span, look_keys, place_keys,
    progress_of, put_start, settings_p, start_p,
};
use super::{CommandSpec, bad, layer_mut, layer_p, layers_p, str_p};
use crate::{Result, Session, cmd, query};

/// The largest preset file read.
const MAX_PRESET_BYTES: u64 = 4 << 20;

/// The revision of a look: the first 16 hex digits of the SHA-256 of its JSON text.
fn revision(look: &Value) -> String {
    let digest = Sha256::digest(serde_json::to_string(look).unwrap_or_default().as_bytes());
    digest.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

fn preset_path(dir: &str, name: &str) -> String {
    std::path::Path::new(dir).join(format!("{name}.ecpreset")).to_string_lossy().into_owned()
}

/// The look of the Stagger `auid` on `l`: what a preset or the default keeps.
fn look_of(s: &Session, l: &Layer, auid: u64, cmd: &str) -> Result<Value> {
    let anim = l.props.find_group(auid).ok_or_else(|| bad(cmd, "no such animator"))?;
    let (sel, set) = text_stagger::selector(anim).ok_or_else(|| bad(cmd, format!("the animator `{}` is not a Stagger", anim.name)))?;
    let set = set.ok_or_else(|| bad(cmd, "this Stagger's expression was edited by hand, so its settings cannot be read; rebuild it first"))?;
    let based = sel.get("basedOn").map(|p| p.value.as_enum()).unwrap_or(0) as usize;
    let prefix = effectcraft_render::text::AXIS_PREFIX;
    let props: Vec<&effectcraft_project::Property> = anim.sub("properties").map(|g| g.props().collect()).unwrap_or_default();
    let font = props.iter().any(|p| p.match_id.starts_with(prefix)).then(|| layer_font_axes(s, l, cmd)).transpose()?;
    let (mut start, mut axes) = (Map::new(), Map::new());
    for p in props {
        match p.match_id.strip_prefix(prefix) {
            Some(tag) => {
                // Kept as the value the text starts at, so it means the same on another font.
                let base = font.as_ref().and_then(|(doc, list)| list.iter().find(|a| a.tag.trim_end() == tag).map(|a| f64::from(axis_base(doc, a))));
                if let Some(base) = base {
                    axes.insert(tag.to_string(), json!(base + p.value.as_f64()));
                }
            }
            None => {
                start.insert(p.match_id.clone(), p.value.to_json());
            }
        }
    }
    let keys: Vec<effectcraft_keyframe::Keyframe> = progress_of(l, &set.progress_effect).map(|(_, pr)| place_keys(&pr.keys, Tick(0), None)).unwrap_or_default();
    Ok(json!({
        "basedOn": BASED_ON.get(based).copied().unwrap_or("characters"),
        "delayFrames": set.delay_frames,
        "order": set.order.id(),
        "seed": set.seed,
        "bounce": {"enabled": set.bounce, "amplitude": set.amplitude, "frequency": set.frequency, "decay": set.decay},
        "animateOut": set.animate_out,
        "start": start,
        "axes": axes,
        "progress": serde_json::to_value(&keys).unwrap_or_default(),
    }))
}

/// A look read for `layer`: what a new or updated Stagger is made of.
struct Parts {
    set: StaggerSettings,
    based: u32,
    start: Map<String, Value>,
    axes: Vec<AxisStart>,
    /// Axes the layer's font does not have.
    skipped: Vec<String>,
    /// Progress keys from 0 s.
    keys: Vec<effectcraft_keyframe::Keyframe>,
}

fn parts(s: &Session, layer: &Layer, look: &Value, cmd: &str) -> Result<Parts> {
    let mut set = StaggerSettings::default();
    settings_p(look, &mut set, cmd)?;
    let based = based_on_p(look, cmd)?.unwrap_or(0);
    let start = start_p(look, cmd)?.unwrap_or_default();
    let (axes, skipped) = match look.get("axes") {
        None => (vec![], vec![]),
        Some(Value::Object(req)) => axes_from(s, layer, req, false, cmd)?,
        Some(v) => return Err(bad(cmd, format!("`axes` is an object of axis tag -> value, not {v}"))),
    };
    let keys = look_keys(look, cmd)?;
    let keys = if keys.is_empty() { builtin_keys(1.0) } else { keys };
    Ok(Parts { set, based, start, axes, skipped, keys })
}

/// A Stagger preset file: (name, look), or `None` when the file is another kind of preset.
fn read_preset(s: &Session, path: &str, cmd: &str) -> Result<Option<(String, Value)>> {
    let bytes = s.services.read_file_bounded(path, MAX_PRESET_BYTES).map_err(|e| bad(cmd, format!("cannot read {path}: {e}")))?;
    let doc: Value = serde_json::from_slice(&bytes).map_err(|e| bad(cmd, format!("{path} is not a preset: {e}")))?;
    Ok(stagger_doc(&doc, std::path::Path::new(path).file_stem().map(|n| n.to_string_lossy().into_owned())))
}

/// The name and look of a preset document, when it is a Stagger preset. A file's name names it.
fn stagger_doc(doc: &Value, file_name: Option<String>) -> Option<(String, Value)> {
    doc.get(PRESET_TAG)?;
    let look = doc.get("stagger").filter(|v| v.is_object())?.clone();
    let name = file_name.or_else(|| doc.get("name").and_then(Value::as_str).map(str::to_string))?;
    Some((name, look))
}

/// The first free (animator, Progress effect) names for a Stagger called `base`: `base`, `base 2`, ...
fn free_names(l: &Layer, base: &str) -> (String, String) {
    let anims: Vec<&str> = l.props.group("text/animators").map(|a| a.groups().map(|g| g.name.as_str()).collect()).unwrap_or_default();
    let effects: Vec<&str> = l.props.group("effects").map(|fx| fx.groups().map(|g| g.name.as_str()).collect()).unwrap_or_default();
    (1..)
        .map(|i| if i == 1 { base.to_string() } else { format!("{base} {i}") })
        .map(|n| {
            let fx = format!("{n} Progress");
            (n, fx)
        })
        .find(|(n, fx)| !anims.contains(&n.as_str()) && !effects.contains(&fx.as_str()))
        .unwrap_or_else(|| (base.to_string(), format!("{base} Progress")))
}

/// Save a Stagger as a preset and make it follow the preset.
fn save(s: &mut Session, p: &Value) -> Result<Value> {
    const C: &str = "text.saveStaggerPreset";
    let dir = str_p(p, "dir").ok_or_else(|| bad(C, "missing `dir` (the presets folder)"))?.to_string();
    let name = str_p(p, "name").ok_or_else(|| bad(C, "missing `name`"))?.to_string();
    text_stagger::check_preset_name(&name).map_err(|e| bad(C, e))?;
    let (cid, lid) = layer_p(s, p, C)?;
    let layer = s.project.comp(cid).and_then(|c| c.layer(lid)).cloned().ok_or_else(|| bad(C, "no layer"))?;
    let (auid, suid, set) = find(s, &layer, p, C)?;
    let mut set = set.ok_or_else(|| bad(C, "this Stagger's expression was edited by hand, so its settings cannot be read; rebuild it first"))?;
    let look = look_of(s, &layer, auid, C)?;
    let path = preset_path(&dir, &name);
    let replaced = s.services.exists(&path);
    if replaced && read_preset(s, &path, C).ok().flatten().is_none() {
        return Err(bad(C, format!("{path} is another kind of preset; pick another name")));
    }
    let doc = json!({PRESET_TAG: PRESET_VERSION, "name": name, "stagger": look});
    s.write_output(&path, serde_json::to_string_pretty(&doc).unwrap_or_default().as_bytes())?;
    let rev = revision(&look);
    set.preset = Some(PresetLink { name: name.clone(), revision: rev.clone() });
    let text = text_stagger::generate(&set);
    s.edit("Link Stagger to Preset", None, |proj, _| {
        let l = layer_mut(proj, cid, lid)?;
        let amount = l.props.find_group_mut(suid).and_then(|sel| sel.get_mut("amount")).ok_or_else(|| bad(C, "the selector has no Amount"))?;
        amount.expr = Some(Expression { text, enabled: true });
        Ok(())
    })?;
    Ok(json!({"path": path, "name": name, "revision": rev, "replaced": replaced}))
}

/// The Stagger presets in a folder.
fn list(s: &mut Session, p: &Value) -> Result<Value> {
    const C: &str = "text.staggerPresets";
    let dir = str_p(p, "dir").ok_or_else(|| bad(C, "missing `dir` (the presets folder)"))?;
    let mut out: Vec<Value> = s
        .services
        .list_dir(dir)
        .into_iter()
        .filter(|f| f.to_ascii_lowercase().ends_with(".ecpreset"))
        .filter_map(|f| {
            let (name, look) = read_preset(s, &f, C).ok().flatten()?;
            Some(json!({"name": name, "path": f, "revision": revision(&look), "duration": keys_span(&look_keys(&look, C).unwrap_or_default())}))
        })
        .collect();
    out.sort_by_key(|v| v["name"].as_str().unwrap_or("").to_lowercase());
    Ok(json!({"presets": out}))
}

/// `layer.applyStaggerPreset`, and `anim.applyPreset` given a Stagger preset: a new Stagger that
/// follows the preset on each selected text layer.
fn apply(s: &mut Session, p: &Value) -> Result<Value> {
    const C: &str = "layer.applyStaggerPreset";
    let doc: Value = match (p.get("preset"), str_p(p, "path")) {
        (Some(v), _) => v.clone(),
        (None, Some(path)) => {
            let bytes = s.services.read_file_bounded(path, MAX_PRESET_BYTES).map_err(|e| bad(C, format!("cannot read {path}: {e}")))?;
            serde_json::from_slice(&bytes).map_err(|e| bad(C, format!("{path} is not a preset: {e}")))?
        }
        _ => return Err(bad(C, "missing `path` (or inline `preset`)")),
    };
    apply_doc(s, p, &doc, C)
}

pub(super) fn apply_doc(s: &mut Session, p: &Value, doc: &Value, cmd: &str) -> Result<Value> {
    let file = str_p(p, "path").and_then(|f| std::path::Path::new(f).file_stem()).map(|n| n.to_string_lossy().into_owned());
    let (name, look) = stagger_doc(doc, file).ok_or_else(|| bad(cmd, "not a Stagger preset"))?;
    text_stagger::check_preset_name(&name).map_err(|e| bad(cmd, e))?;
    let link = PresetLink { name: name.clone(), revision: revision(&look) };
    let duration = match p.get("duration") {
        None => None,
        Some(v) => Some(v.as_f64().filter(|d| d.is_finite() && *d > 0.0).ok_or_else(|| bad(cmd, "`duration` must be more than 0 seconds"))?),
    };
    let (cid, ids) = layers_p(s, p)?;
    let comp = s.project.comp(cid).ok_or_else(|| bad(cmd, "no composition"))?;
    let layers: Vec<Layer> = ids.iter().filter_map(|id| comp.layer(*id)).filter(|l| matches!(l.source, LayerSource::Text)).cloned().collect();
    if layers.is_empty() {
        return Err(bad(cmd, "select a text layer"));
    }
    let mut plans = vec![];
    let mut skipped = vec![];
    for l in &layers {
        let mut parts = parts(s, l, &look, cmd)?;
        let (anim, effect) = free_names(l, &name);
        parts.set.progress_effect = effect;
        parts.set.preset = Some(link.clone());
        skipped.extend(parts.skipped.iter().map(|a| json!({"layer": l.id.0, "axis": a})));
        plans.push((l.id, anim, parts));
    }
    let now = s.time();
    let made = s.edit("Apply Stagger Preset", None, |proj, _| {
        let mut next = proj.next_id;
        let mut ids = Ids(&mut next);
        let mut made = vec![];
        for (lid, anim, parts) in &plans {
            let l = layer_mut(proj, cid, *lid)?;
            let keys = place_keys(&parts.keys, l.layer_time(now), duration);
            let n = NewStagger { name: anim, set: &parts.set, based: parts.based, start: &parts.start, axes: &parts.axes, keys };
            let (auid, ..) = build_stagger(&mut ids, l, n, cmd)?;
            made.push(json!({"layer": lid.0, "animator": auid, "name": anim}));
        }
        proj.next_id = next;
        Ok(made)
    })?;
    Ok(json!({"preset": name, "revision": link.revision, "staggers": made, "skippedAxes": skipped}))
}

/// A linked Stagger `text.updateStaggers` looks at.
struct Linked {
    comp: ItemId,
    layer: LayerId,
    animator: u64,
    selector: u64,
    set: StaggerSettings,
}

fn linked_in(comp: ItemId, l: &Layer) -> Vec<Linked> {
    let Some(anims) = l.props.group("text/animators") else { return vec![] };
    anims
        .groups()
        .filter_map(|g| {
            let (sel, set) = text_stagger::selector(g)?;
            let set = set.filter(|s| s.preset.is_some())?;
            Some(Linked { comp, layer: l.id, animator: g.uid, selector: sel.uid, set })
        })
        .collect()
}

/// Make the Staggers whose preset changed again from it.
fn update(s: &mut Session, p: &Value) -> Result<Value> {
    update_or_check(s, p, p.get("dryRun").and_then(Value::as_bool).unwrap_or(false), "text.updateStaggers")
}

/// What `text.updateStaggers` would update, without changing anything (a query, for panels that
/// look often).
fn status(s: &mut Session, p: &Value) -> Result<Value> {
    update_or_check(s, p, true, "text.staggerPresetStatus")
}

fn update_or_check(s: &mut Session, p: &Value, dry: bool, c: &'static str) -> Result<Value> {
    let dir = str_p(p, "dir").ok_or_else(|| bad(c, "missing `dir` (the presets folder)"))?.to_string();
    let force = p.get("force").and_then(Value::as_bool).unwrap_or(false);
    let only = str_p(p, "preset").map(str::to_string);
    let scope = str_p(p, "scope").unwrap_or("project");
    let mut found: Vec<Linked> = vec![];
    match scope {
        "project" => {
            for (cid, comp) in s.project.comps() {
                for l in comp.layers.iter() {
                    found.extend(linked_in(*cid, l));
                }
            }
        }
        "comp" => {
            let cid = s.active_comp_id().ok_or_else(|| bad(c, "no composition is open"))?;
            let comp = s.project.comp(cid).ok_or_else(|| bad(c, "no composition"))?;
            for l in comp.layers.iter() {
                found.extend(linked_in(cid, l));
            }
        }
        "layer" => {
            let (cid, lid) = layer_p(s, p, c)?;
            let l = s.project.comp(cid).and_then(|c| c.layer(lid)).ok_or_else(|| bad(c, "no layer"))?;
            let want = p.get("animator").is_some().then(|| find(s, l, p, c)).transpose()?.map(|(a, ..)| a);
            found.extend(linked_in(cid, l).into_iter().filter(|x| want.is_none_or(|a| a == x.animator)));
        }
        other => return Err(bad(c, format!("`scope` is project, comp or layer, not `{other}`"))),
    }
    found.retain(|x| only.as_ref().is_none_or(|n| x.set.preset.as_ref().is_some_and(|l| &l.name == n)));
    // Each preset is read once.
    let mut presets: std::collections::BTreeMap<String, Option<(String, Value)>> = Default::default();
    let (mut due, mut up_to_date, mut missing) = (vec![], 0, std::collections::BTreeSet::new());
    for x in found {
        let Some(link) = x.set.preset.clone() else { continue };
        let entry = presets.entry(link.name.clone()).or_insert_with(|| {
            let path = preset_path(&dir, &link.name);
            s.services.exists(&path).then(|| read_preset(s, &path, c).ok().flatten()).flatten().map(|(_, look)| (revision(&look), look))
        });
        match entry {
            None => {
                missing.insert(link.name);
            }
            Some((rev, look)) if force || *rev != link.revision => due.push((x, rev.clone(), look.clone())),
            Some(_) => up_to_date += 1,
        }
    }
    let describe = |x: &Linked| json!({"comp": x.comp.0, "layer": x.layer.0, "animator": x.animator, "preset": x.set.preset.as_ref().map(|l| l.name.clone())});
    if dry || due.is_empty() {
        return Ok(json!({"outOfDate": due.iter().map(|(x, ..)| describe(x)).collect::<Vec<_>>(), "updated": [], "upToDate": up_to_date, "missing": missing}));
    }
    let mut plans = vec![];
    let mut skipped = vec![];
    for (x, rev, look) in due {
        let l = s.project.comp(x.comp).and_then(|c| c.layer(x.layer)).ok_or_else(|| bad(c, "no layer"))?;
        let mut parts = parts(s, l, &look, c)?;
        // The Stagger keeps its names and where its Progress starts.
        parts.set.progress_effect = x.set.progress_effect.clone();
        parts.set.preset = x.set.preset.as_ref().map(|link| PresetLink { name: link.name.clone(), revision: rev });
        let anchor =
            progress_of(l, &x.set.progress_effect).and_then(|(_, pr)| pr.keys.iter().map(|k| k.time).min()).unwrap_or_else(|| l.layer_time(l.in_point));
        skipped.extend(parts.skipped.iter().map(|a| json!({"layer": x.layer.0, "axis": a})));
        plans.push((x, parts, anchor));
    }
    let updated: Vec<Value> = plans.iter().map(|(x, ..)| describe(x)).collect();
    s.edit("Update Staggers from Presets", None, |proj, _| {
        let mut next = proj.next_id;
        let mut ids = Ids(&mut next);
        for (x, parts, anchor) in &plans {
            let l = layer_mut(proj, x.comp, x.layer)?;
            let three = super::text_anim::per_char_on(l);
            if let Some(fx) = l.props.group_mut("effects").and_then(|fx| {
                fx.children.iter_mut().find_map(|c| match c {
                    Node::Group(g) if g.name == x.set.progress_effect => Some(g),
                    _ => None,
                })
            }) && let Some(pr) = fx.get_mut("slider")
            {
                pr.keys = place_keys(&parts.keys, *anchor, None);
                if let Some(k) = pr.keys.first() {
                    pr.value = k.value.clone();
                }
            }
            let anim = l.props.find_group_mut(x.animator).ok_or_else(|| bad(c, "no such animator"))?;
            if let Some(props) = anim.sub_mut("properties") {
                props.children.clear();
            }
            put_start(&mut ids, anim, &parts.start, &parts.axes, three, c)?;
            let sel = anim.find_group_mut(x.selector).ok_or_else(|| bad(c, "no such selector"))?;
            if let Some(b) = sel.get_mut("basedOn") {
                b.value = KV::Enum(parts.based);
            }
            let amount = sel.get_mut("amount").ok_or_else(|| bad(c, "the selector has no Amount"))?;
            amount.expr = Some(Expression { text: text_stagger::generate(&parts.set), enabled: true });
        }
        proj.next_id = next;
        Ok(())
    })?;
    Ok(json!({"outOfDate": [], "updated": updated, "upToDate": up_to_date, "missing": missing, "skippedAxes": skipped}))
}

fn set_default(s: &mut Session, p: &Value) -> Result<Value> {
    const C: &str = "text.setStaggerDefault";
    let (cid, lid) = layer_p(s, p, C)?;
    let layer = s.project.comp(cid).and_then(|c| c.layer(lid)).cloned().ok_or_else(|| bad(C, "no layer"))?;
    let (auid, ..) = find(s, &layer, p, C)?;
    let look = look_of(s, &layer, auid, C)?;
    s.prefs.text_stagger_default = Some(look.clone());
    s.save_prefs();
    s.prefs_revision += 1;
    Ok(json!({"default": look}))
}

fn reset_default(s: &mut Session, _: &Value) -> Result<Value> {
    s.prefs.text_stagger_default = None;
    s.save_prefs();
    s.prefs_revision += 1;
    Ok(json!({"default": null}))
}

fn get_default(s: &mut Session, _: &Value) -> Result<Value> {
    let look = s.prefs.text_stagger_default.clone();
    let keys = look.as_ref().and_then(|d| look_keys(d, "text.staggerDefault").ok()).filter(|k| k.len() >= 2);
    Ok(json!({"default": look, "duration": keys.map_or(1.0, |k| keys_span(&k))}))
}

fn has_default(s: &Session) -> std::result::Result<(), String> {
    if s.prefs.text_stagger_default.is_some() { Ok(()) } else { Err("the default Stagger is the built-in one".into()) }
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "text.saveStaggerPreset",
            "Save Stagger Preset",
            [],
            None,
            "{dir (the presets folder), name (the file name; an existing Stagger preset of that name is replaced, and the Staggers that follow it are then out of date), layer?, animator?} — the Stagger follows the preset from then on",
            has_stagger,
            save
        ),
        cmd!(
            "layer.applyStaggerPreset",
            "Apply Stagger Preset",
            [],
            None,
            "{path (.ecpreset) | preset (its contents, with `name`), layers?, duration? (s: stretch Progress to this length)} — a new Stagger that follows the preset on each selected text layer, starting at the current time",
            super::text_anim::has_text_layer,
            apply
        ),
        cmd!(
            "text.updateStaggers",
            "Update Staggers from Presets",
            [],
            None,
            "{dir (the presets folder), scope?: project|comp|layer (project), layer?, animator?, preset? (only this preset's), dryRun?: bool (only report), force?: bool (also the up-to-date ones)} — each Stagger that follows a preset whose file changed is made again from it, keeping where its Progress starts",
            super::enabled::always,
            update
        ),
        query!("text.staggerPresets", "Stagger Presets", "{dir (the presets folder)}", list),
        query!(
            "text.staggerPresetStatus",
            "Stagger Preset Status",
            "{dir, scope?, layer?, animator?, preset?} — what text.updateStaggers would update (outOfDate, upToDate, missing)",
            status
        ),
        cmd!(
            "text.setStaggerDefault",
            "Set Stagger as Default",
            [],
            None,
            "{layer?, animator?} — new Staggers (layer.addTextStagger, New Stagger) start from this one's look",
            has_stagger,
            set_default
        ),
        cmd!("text.resetStaggerDefault", "Reset Default Stagger", [], None, "{} — new Staggers start from the built-in look again", has_default, reset_default),
        query!("text.staggerDefault", "Default Stagger", "{}", get_default),
    ]
}
