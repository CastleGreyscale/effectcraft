//! Text Stagger (`effectcraft_project::text_stagger`): a text animator whose properties are the
//! text's start state, played by a keyed Progress (a Slider Control) once per character, word or
//! line, each unit a set number of frames after the one before it. Only standard parts are made,
//! so the result keeps working without these commands or the Text Stagger panel.

use effectcraft_keyframe::{Interp, Keyframe, Value as KV};
use effectcraft_project::build::Ids;
use effectcraft_project::text_stagger::{self, StaggerOrder, StaggerSettings};
use effectcraft_project::{Expression, Layer, LayerSource, Node, PropGroup};
use effectcraft_time::Tick;
use serde_json::{Map, Value, json};

use super::text_anim::{add_props, animator_uid, has_text_layer, json_value, layer_font_axes, per_char_on};
use super::{CommandSpec, bad, layer_mut, layer_p, str_p};
use crate::{Result, Session, cmd, query};

/// The ids `basedOn` accepts, in the selectors' order.
pub(super) const BASED_ON: [&str; 4] = ["characters", "charactersExcludingSpaces", "words", "lines"];

/// The most variable font axes one glyph takes from all its animators together.
pub(super) const MAX_AXES: usize = 4;

pub(super) fn based_on_p(p: &Value, cmd: &str) -> Result<Option<u32>> {
    let Some(v) = p.get("basedOn") else { return Ok(None) };
    let i = match v {
        Value::Number(n) => n.as_u64().filter(|i| *i < 4).map(|i| i as u32),
        Value::String(s) => BASED_ON.iter().position(|b| b.eq_ignore_ascii_case(s)).map(|i| i as u32),
        _ => None,
    };
    i.map(Some).ok_or_else(|| bad(cmd, format!("`basedOn` is one of {} (or 0-3), not {v}", BASED_ON.join(", "))))
}

pub(super) fn finite(p: &Value, k: &str, cmd: &str) -> Result<Option<f64>> {
    match p.get(k) {
        None => Ok(None),
        Some(v) => v.as_f64().filter(|x| x.is_finite()).map(Some).ok_or_else(|| bad(cmd, format!("`{k}` must be a number, not {v}"))),
    }
}

/// `delayFrames`, `order`, `seed`, `bounce` (true / false, or `{enabled?, amplitude?,
/// frequency?, decay?}`; an object without `enabled` switches the bounce on) and `animateOut` into
/// `s`.
pub(super) fn settings_p(p: &Value, s: &mut StaggerSettings, cmd: &str) -> Result<()> {
    if let Some(d) = finite(p, "delayFrames", cmd)? {
        s.delay_frames = d;
    }
    if let Some(v) = p.get("order") {
        let o = match v {
            Value::Number(n) => n.as_u64().and_then(|i| StaggerOrder::from_index(i as u32)),
            Value::String(x) => StaggerOrder::from_id(x),
            _ => None,
        };
        let ids: Vec<&str> = StaggerOrder::ALL.iter().map(|o| o.id()).collect();
        s.order = o.ok_or_else(|| bad(cmd, format!("`order` is one of {}, not {v}", ids.join(", "))))?;
    }
    if let Some(x) = finite(p, "seed", cmd)? {
        s.seed = x;
    }
    if let Some(v) = p.get("animateOut") {
        s.animate_out = v.as_bool().ok_or_else(|| bad(cmd, format!("`animateOut` must be true or false, not {v}")))?;
    }
    match p.get("bounce") {
        None => {}
        Some(Value::Bool(b)) => s.bounce = *b,
        Some(b @ Value::Object(_)) => {
            s.bounce = b.get("enabled").map_or(Some(true), Value::as_bool).ok_or_else(|| bad(cmd, "`bounce.enabled` must be true or false"))?;
            if let Some(x) = finite(b, "amplitude", cmd)? {
                s.amplitude = x;
            }
            if let Some(x) = finite(b, "frequency", cmd)? {
                s.frequency = x;
            }
            if let Some(x) = finite(b, "decay", cmd)? {
                s.decay = x;
            }
        }
        Some(v) => return Err(bad(cmd, format!("`bounce` is true, false or {{amplitude, frequency, decay}}, not {v}"))),
    }
    Ok(())
}

fn effect_names(l: &Layer) -> Vec<String> {
    l.props.group("effects").map(|fx| fx.groups().map(|g| g.name.clone()).collect()).unwrap_or_default()
}

fn animator_names(l: &Layer) -> Vec<String> {
    l.props.group("text/animators").map(|a| a.groups().map(|g| g.name.clone()).collect()).unwrap_or_default()
}

/// (animator name, Progress effect name): `name` and "`name` Progress", or the first free
/// "Stagger N".
fn stagger_names(l: &Layer, name: Option<&str>, cmd: &str) -> Result<(String, String)> {
    let (anims, effects) = (animator_names(l), effect_names(l));
    if let Some(n) = name {
        let fx = format!("{n} Progress");
        text_stagger::check_effect_name(&fx).map_err(|e| bad(cmd, e))?;
        if effects.contains(&fx) {
            return Err(bad(cmd, format!("the layer already has an effect named `{fx}`; pick another `name`")));
        }
        return Ok((n.to_string(), fx));
    }
    (1..)
        .map(|i| (format!("Stagger {i}"), format!("Stagger {i} Progress")))
        .find(|(a, fx)| !anims.contains(a) && !effects.contains(fx))
        .ok_or_else(|| bad(cmd, "no free Stagger name"))
}

/// One axis a Stagger offsets: tag, display name, offset from the text's own value.
pub(super) struct AxisStart {
    pub(super) tag: String,
    pub(super) name: String,
    pub(super) delta: f64,
}

/// The value of `axis` the text is set in: its Variable Font Axes setting, else the axis default.
pub(super) fn axis_base(doc: &effectcraft_keyframe::TextDoc, axis: &effectcraft_text::variable::FontAxis) -> f32 {
    doc.variations.iter().find(|(t, _)| t.trim_end() == axis.tag.trim_end()).map_or(axis.default, |(_, v)| *v)
}

/// `axes: {tag|name: absolute value, or null for the text's own value}` as offsets from the value the text already has (its
/// Variable Font Axes setting, else the axis default).
fn axes_p(s: &Session, layer: &Layer, p: &Value, cmd: &str) -> Result<Vec<AxisStart>> {
    let Some(req) = p.get("axes") else { return Ok(vec![]) };
    let req = req.as_object().ok_or_else(|| bad(cmd, "`axes` is an object of axis tag or name -> value"))?;
    Ok(axes_from(s, layer, req, true, cmd)?.0)
}

/// [`axes_p`] over `req`. With `strict` false (a preset or the default, made on another font), an
/// axis the layer's font does not have, or one past the limit, is skipped and named in the second
/// list instead of refused.
pub(super) fn axes_from(s: &Session, layer: &Layer, req: &Map<String, Value>, strict: bool, cmd: &str) -> Result<(Vec<AxisStart>, Vec<String>)> {
    if req.is_empty() {
        return Ok((vec![], vec![]));
    }
    if strict && req.len() > MAX_AXES {
        return Err(bad(cmd, format!("a glyph takes at most {MAX_AXES} variable font axes from its animators; {} were given", req.len())));
    }
    let (doc, axes) = match layer_font_axes(s, layer, cmd) {
        Ok(f) => f,
        Err(_) if !strict => return Ok((vec![], req.keys().cloned().collect())),
        Err(e) => return Err(e),
    };
    if axes.is_empty() {
        if !strict {
            return Ok((vec![], req.keys().cloned().collect()));
        }
        return Err(bad(cmd, format!("{} {} has no variation axes (not a variable font)", doc.font, doc.style)));
    }
    let (mut out, mut skipped) = (vec![], vec![]);
    for (k, v) in req {
        let Some(axis) = axes.iter().find(|a| a.tag.trim_end() == k.as_str() || a.name.eq_ignore_ascii_case(k)) else {
            if strict {
                let have: Vec<&str> = axes.iter().map(|a| a.tag.as_str()).collect();
                return Err(bad(cmd, format!("no axis `{k}`; the font has {}", have.join(", "))));
            }
            skipped.push(k.clone());
            continue;
        };
        if !strict && out.len() == MAX_AXES {
            skipped.push(k.clone());
            continue;
        }
        let at = f64::from(axis_base(&doc, axis));
        let delta = match v {
            Value::Null => 0.0,
            v => v.as_f64().filter(|x| x.is_finite()).ok_or_else(|| bad(cmd, format!("axis `{k}` needs a number, not {v}")))? - at,
        };
        out.push(AxisStart { tag: axis.tag.trim_end().to_string(), name: axis.name.clone(), delta });
    }
    Ok((out, skipped))
}

/// The 1-based position of the child `uid` in the group at `path`.
pub(super) fn index_in(l: &Layer, path: &str, uid: u64) -> Option<usize> {
    l.props.group(path)?.children.iter().position(|c| c.uid() == uid).map(|i| i + 1)
}

/// The properties After Effects adds with `kind` (`text_anim_props`), removed with it.
fn companions(kind: &str) -> &'static [&'static str] {
    match kind {
        "skew" => &["skewAxis"],
        "tracking" => &["trackingType"],
        "characterOffset" => &["characterAlignment", "characterRange"],
        "rotation" => &["rotationX", "rotationY"],
        _ => &[],
    }
}

/// Settings that come with another property and are not a start value of their own (popups).
const SETTINGS: [&str; 3] = ["trackingType", "characterAlignment", "characterRange"];

/// Add or set the start state of the animator `g`: `start` (animator property -> value, or null
/// to add it at its default) and `axes`.
pub(super) fn put_start(ids: &mut Ids, g: &mut PropGroup, start: &Map<String, Value>, axes: &[AxisStart], three: bool, cmd: &str) -> Result<()> {
    // A setting that comes with another property (Tracking Type with Tracking) is set after it.
    let is_companion = |k: &str| ["skew", "tracking", "characterOffset", "rotation"].iter().any(|m| companions(m).contains(&k));
    let ordered = start.iter().filter(|(k, _)| !is_companion(k)).chain(start.iter().filter(|(k, _)| is_companion(k)));
    for (kind, v) in ordered {
        add_props(ids, g, kind, three);
        let pr = g.prop_mut(&format!("properties/{kind}")).ok_or_else(|| {
            bad(cmd, format!("`start` takes single animator properties (position, scale, rotation, opacity, blur, tracking, fillColor, ...), not `{kind}`"))
        })?;
        if !v.is_null() {
            pr.value = json_value(v, &pr.value).ok_or_else(|| bad(cmd, format!("`start.{kind}` cannot be {v}")))?;
        }
    }
    let props = g.sub_mut("properties").ok_or_else(|| bad(cmd, "the animator has no Properties group"))?;
    for a in axes {
        let m = format!("{}{}", effectcraft_render::text::AXIS_PREFIX, a.tag);
        match props.get_mut(&m) {
            Some(pr) => pr.value = KV::Scalar(a.delta),
            None => props.children.push(ids.prop(&m, &a.name, KV::Scalar(a.delta)).with_ui(effectcraft_project::ParamUi::Number).into()),
        }
    }
    let n = props.props().filter(|p| p.match_id.starts_with(effectcraft_render::text::AXIS_PREFIX)).count();
    if n > MAX_AXES {
        return Err(bad(cmd, format!("a glyph takes at most {MAX_AXES} variable font axes from its animators; this Stagger would have {n}")));
    }
    Ok(())
}

pub(super) fn start_p(p: &Value, cmd: &str) -> Result<Option<Map<String, Value>>> {
    match p.get("start") {
        None => Ok(None),
        Some(Value::Object(m)) => Ok(Some(m.clone())),
        Some(v) => Err(bad(cmd, format!("`start` is an object of animator property -> value, not {v}"))),
    }
}

/// The Progress keys of a new Stagger, from 0 s: 0 eased out, 100 at `duration` seconds coming in
/// at speed, so a bounce after it has something to swing with.
pub(super) fn builtin_keys(duration: f64) -> Vec<Keyframe> {
    let mut first = Keyframe::new(Tick(0), KV::Scalar(0.0)).eased();
    first.in_interp = Interp::Linear;
    first.in_ease.clear();
    vec![first, Keyframe::new(Tick::from_seconds_f64(duration), KV::Scalar(100.0))]
}

/// `keys` moved so the first starts at `at`, and stretched so the last is `duration` seconds after
/// it when given (the ease speeds scaled to match, so the curve keeps its shape).
pub(super) fn place_keys(keys: &[Keyframe], at: Tick, duration: Option<f64>) -> Vec<Keyframe> {
    let Some(first) = keys.iter().map(|k| k.time).min() else { return vec![] };
    let span = keys.iter().map(|k| k.time).max().map_or(0, |last| (last - first).0);
    let f = match duration {
        Some(d) if span > 0 => Tick::from_seconds_f64(d).0 as f64 / span as f64,
        _ => 1.0,
    };
    keys.iter()
        .map(|k| {
            let mut k = k.clone();
            k.time = at + Tick(((k.time - first).0 as f64 * f).round() as i64);
            if f != 1.0 {
                for e in k.in_ease.iter_mut().chain(k.out_ease.iter_mut()) {
                    e.speed /= f;
                }
            }
            k
        })
        .collect()
}

/// The length in seconds from the first Progress key to the last.
pub(super) fn keys_span(keys: &[Keyframe]) -> f64 {
    let (Some(a), Some(b)) = (keys.iter().map(|k| k.time).min(), keys.iter().map(|k| k.time).max()) else { return 0.0 };
    (b - a).seconds()
}

/// What a new Stagger is made of.
pub(super) struct NewStagger<'a> {
    pub(super) name: &'a str,
    /// Holds the Progress effect's name (and the preset link, if any).
    pub(super) set: &'a StaggerSettings,
    pub(super) based: u32,
    pub(super) start: &'a Map<String, Value>,
    pub(super) axes: &'a [AxisStart],
    /// Progress keys in layer time.
    pub(super) keys: Vec<Keyframe>,
}

/// Add a Stagger to `l`: its Slider Control and its animator. Returns (animator, selector, effect,
/// Progress) uids.
pub(super) fn build_stagger(ids: &mut Ids, l: &mut Layer, n: NewStagger<'_>, cmd: &str) -> Result<(u64, u64, u64, u64)> {
    let spec = effectcraft_effects::find("ec.control.slider").ok_or_else(|| bad(cmd, "the Slider Control effect is missing"))?;
    let three = per_char_on(l);
    let mut fx = effectcraft_effects::instantiate(spec, ids, &n.set.progress_effect, [0.0, 0.0]);
    let progress = fx.get_mut("slider").ok_or_else(|| bad(cmd, "the Slider Control has no Slider"))?;
    progress.value = n.keys.first().map_or(KV::Scalar(0.0), |k| k.value.clone());
    progress.keys = n.keys;
    let progress_uid = progress.uid;
    let mut g = text_stagger::animator(ids, n.name, n.set, n.based, vec![]);
    put_start(ids, &mut g, n.start, n.axes, three, cmd)?;
    let sel_uid = text_stagger::selector(&g).map(|(sg, _)| sg.uid).unwrap_or(0);
    let (anim_uid, fx_uid) = (g.uid, fx.uid);
    l.props.sub_mut("effects").ok_or_else(|| bad(cmd, "this layer has no effects"))?.children.push(fx.into());
    l.props.group_mut("text/animators").ok_or_else(|| bad(cmd, "not a text layer"))?.children.push(g.into());
    Ok((anim_uid, sel_uid, fx_uid, progress_uid))
}

/// The Progress keys a look holds (`progress`, from 0 s), or none.
pub(super) fn look_keys(look: &Value, cmd: &str) -> Result<Vec<Keyframe>> {
    let Some(v) = look.get("progress") else { return Ok(vec![]) };
    let keys: Vec<Keyframe> = serde_json::from_value(v.clone()).map_err(|e| bad(cmd, format!("bad Progress keyframes: {e}")))?;
    if keys.len() > 256 {
        return Err(bad(cmd, "more than 256 Progress keyframes"));
    }
    if keys.iter().any(|k| !matches!(k.value, KV::Scalar(x) if x.is_finite())) {
        return Err(bad(cmd, "a Progress keyframe is not a number"));
    }
    Ok(keys)
}

fn add(s: &mut Session, p: &Value) -> Result<Value> {
    const C: &str = "layer.addTextStagger";
    let (cid, lid) = layer_p(s, p, C)?;
    let layer = s.project.comp(cid).and_then(|c| c.layer(lid)).cloned().ok_or_else(|| bad(C, "no layer"))?;
    if !matches!(layer.source, LayerSource::Text) {
        return Err(bad(C, "not a text layer"));
    }
    // The default (Text Stagger ▸ Set as Default), under what `p` sets.
    let look = s.prefs.text_stagger_default.clone();
    let damaged = |e: crate::EngineError| bad(C, format!("the default Stagger in Settings cannot be read ({e}); reset it with text.resetStaggerDefault"));
    let mut set = StaggerSettings::default();
    if let Some(d) = &look {
        settings_p(d, &mut set, C).map_err(damaged)?;
    }
    settings_p(p, &mut set, C)?;
    let based = match (based_on_p(p, C)?, &look) {
        (Some(b), _) => b,
        (None, Some(d)) => based_on_p(d, C).map_err(damaged)?.unwrap_or(0),
        (None, None) => 0,
    };
    let duration = finite(p, "duration", C)?;
    if duration.is_some_and(|d| d <= 0.0) {
        return Err(bad(C, "`duration` must be more than 0 seconds"));
    }
    let start = match (start_p(p, C)?, &look) {
        (Some(m), _) => m,
        (None, Some(d)) => start_p(d, C).map_err(damaged)?.unwrap_or_default(),
        (None, None) => [("opacity".to_string(), json!(0))].into_iter().collect(),
    };
    let (axes, skipped) = match (p.get("axes"), look.as_ref().and_then(|d| d.get("axes")).and_then(Value::as_object)) {
        (Some(_), _) => (axes_p(s, &layer, p, C)?, vec![]),
        (None, Some(req)) => axes_from(s, &layer, req, false, C)?,
        (None, None) => (vec![], vec![]),
    };
    let rel = match &look {
        Some(d) => look_keys(d, C).map_err(damaged)?,
        None => vec![],
    };
    let rel = if rel.len() >= 2 { rel } else { builtin_keys(duration.unwrap_or(1.0)) };
    let (name, effect) = stagger_names(&layer, str_p(p, "name"), C)?;
    set.progress_effect = effect;
    set.preset = None;
    let now = s.time();
    let (anim_uid, sel_uid, fx_uid, progress_uid) = s.edit("Add Text Stagger", None, |proj, _| {
        let mut next = proj.next_id;
        let mut ids = Ids(&mut next);
        let l = layer_mut(proj, cid, lid)?;
        let keys = place_keys(&rel, l.layer_time(now), duration);
        let out = build_stagger(&mut ids, l, NewStagger { name: &name, set: &set, based, start: &start, axes: &axes, keys }, C)?;
        proj.next_id = next;
        Ok(out)
    })?;
    let l = s.project.comp(cid).and_then(|c| c.layer(lid));
    let fx_at = l.and_then(|l| index_in(l, "effects", fx_uid));
    let anim_at = l.and_then(|l| index_in(l, "text/animators", anim_uid));
    Ok(json!({
        "animator": anim_uid,
        "selector": sel_uid,
        "progressEffect": fx_uid,
        "progress": progress_uid,
        "animatorPath": anim_at.map(|i| format!("text/animators/#{i}")),
        "progressPath": fx_at.map(|i| format!("effects/#{i}/slider")),
        "name": name,
        "skippedAxes": skipped,
    }))
}

/// The Stagger animator `p` names (`animator`: uid or 1-based index; default: the animator holding
/// a selected property, else the last one), with its selector uid and settings (`None` when the
/// expression was edited by hand).
pub(super) fn find(s: &Session, l: &Layer, p: &Value, cmd: &str) -> Result<(u64, u64, Option<StaggerSettings>)> {
    let auid = animator_uid(s, l, p, cmd)?;
    let anim = l.props.find_group(auid).ok_or_else(|| bad(cmd, "no such animator"))?;
    let (sel, set) = text_stagger::selector(anim).ok_or_else(|| bad(cmd, format!("the animator `{}` is not a Stagger", anim.name)))?;
    Ok((auid, sel.uid, set))
}

fn change(s: &mut Session, p: &Value) -> Result<Value> {
    const C: &str = "layer.setTextStagger";
    let (cid, lid) = layer_p(s, p, C)?;
    let layer = s.project.comp(cid).and_then(|c| c.layer(lid)).cloned().ok_or_else(|| bad(C, "no layer"))?;
    let (auid, suid, set) = find(s, &layer, p, C)?;
    let rebuild = p.get("rebuild").and_then(Value::as_bool).unwrap_or(false);
    // Only the expression's own settings need it read; Based On and the start state do not.
    let unlink = p.get("unlink").and_then(Value::as_bool).unwrap_or(false);
    let text = if rebuild || unlink || ["delayFrames", "order", "seed", "bounce", "animateOut", "progressEffect"].iter().any(|k| p.get(k).is_some()) {
        let mut set = match set {
            Some(set) => set,
            None if rebuild => {
                // The Progress effect is the one named after the animator, if it is still there.
                let name = layer.props.find_group(auid).map(|g| format!("{} Progress", g.name)).unwrap_or_default();
                StaggerSettings { progress_effect: name, ..Default::default() }
            }
            None => {
                return Err(bad(
                    C,
                    "this Stagger's expression was edited by hand, so its settings cannot be read; pass `rebuild: true` to write a new one over it",
                ));
            }
        };
        settings_p(p, &mut set, C)?;
        if let Some(fx) = str_p(p, "progressEffect") {
            text_stagger::check_effect_name(fx).map_err(|e| bad(C, e))?;
            set.progress_effect = fx.to_string();
        }
        if unlink {
            set.preset = None;
        }
        Some(text_stagger::generate(&set))
    } else {
        None
    };
    let based = based_on_p(p, C)?;
    let start = start_p(p, C)?.unwrap_or_default();
    let axes = axes_p(s, &layer, p, C)?;
    let remove: Vec<String> = match p.get("removeStart") {
        None => vec![],
        Some(Value::String(x)) => vec![x.clone()],
        Some(Value::Array(a)) => {
            a.iter().map(|v| v.as_str().map(str::to_string).ok_or_else(|| bad(C, "`removeStart` lists start setting names"))).collect::<Result<_>>()?
        }
        Some(v) => return Err(bad(C, format!("`removeStart` is a start setting name or a list of them, not {v}"))),
    };
    let merge = str_p(p, "merge").map(str::to_string);
    s.edit("Change Text Stagger", merge.as_deref(), |proj, _| {
        let mut next = proj.next_id;
        let mut ids = Ids(&mut next);
        let l = layer_mut(proj, cid, lid)?;
        let three = per_char_on(l);
        let anim = l.props.find_group_mut(auid).ok_or_else(|| bad(C, "no such animator"))?;
        put_start(&mut ids, anim, &start, &axes, three, C)?;
        if !remove.is_empty() {
            let props = anim.sub_mut("properties").ok_or_else(|| bad(C, "the animator has no Properties group"))?;
            for r in &remove {
                if props.get(r).is_none() {
                    return Err(bad(C, format!("this Stagger has no start setting `{r}`")));
                }
                let gone: Vec<&str> = std::iter::once(r.as_str()).chain(companions(r).iter().copied()).collect();
                props.children.retain(|c| !matches!(c, Node::Prop(p) if gone.contains(&p.match_id.as_str())));
            }
        }
        let sel = anim.find_group_mut(suid).ok_or_else(|| bad(C, "no such selector"))?;
        if let (Some(b), Some(pr)) = (based, sel.get_mut("basedOn")) {
            pr.value = KV::Enum(b);
        }
        if let Some(text) = &text {
            let amount = sel.get_mut("amount").ok_or_else(|| bad(C, "the selector has no Amount"))?;
            amount.expr = Some(Expression { text: text.clone(), enabled: true });
        }
        proj.next_id = next;
        Ok(())
    })?;
    Ok(json!({"animator": auid, "selector": suid}))
}

/// The keyed Progress of a Stagger: its Slider Control's Slider, found by effect name.
pub(super) fn progress_of<'l>(l: &'l Layer, effect: &str) -> Option<(&'l PropGroup, &'l effectcraft_project::Property)> {
    let fx = l.props.group("effects")?.groups().find(|g| g.name == effect)?;
    Some((fx, fx.props().next()?))
}

/// Whether the key the bounce starts from comes in with speed (a key eased in to a stop leaves
/// nothing to bounce).
fn has_bounce_speed(keys: &[Keyframe]) -> bool {
    let Some(last) = keys.iter().rev().find(|k| !k.muted) else { return false };
    let before = last.time - Tick::from_seconds_f64(0.01);
    effectcraft_keyframe::velocity(keys, before, false).first().is_some_and(|v| v.abs() > 1e-6)
}

fn describe(s: &Session, l: &Layer, anim: &PropGroup, index: usize, half_frame: Tick) -> Option<Value> {
    let (sel, set) = text_stagger::selector(anim)?;
    let based = sel.get("basedOn").map(|p| p.value.as_enum()).unwrap_or(0);
    let prefix = effectcraft_render::text::AXIS_PREFIX;
    let props: Vec<&effectcraft_project::Property> = anim.sub("properties").map(|g| g.props().collect()).unwrap_or_default();
    // The font is read only when the Stagger starts a variable axis.
    let font = props.iter().any(|p| p.match_id.starts_with(prefix)).then(|| layer_font_axes(s, l, "text.stagger").ok()).flatten();
    let start: Vec<Value> = props
        .iter()
        .map(|p| {
            let n = p.value.components().len();
            let dims = if p.shown_dims > 0 && !l.is_3d() { (p.shown_dims as usize).min(n) } else { n };
            let mut o = json!({"property": p.match_id, "name": p.name, "uid": p.uid, "value": p.value.to_json(), "dims": dims, "setting": SETTINGS.contains(&p.match_id.as_str())});
            if let Some(tag) = p.match_id.strip_prefix(prefix)
                && let Some((doc, axes)) = &font
                && let Some(axis) = axes.iter().find(|a| a.tag.trim_end() == tag)
            {
                o["axis"] = json!({"tag": tag, "base": axis_base(doc, axis), "min": axis.min, "max": axis.max});
            }
            o
        })
        .collect();
    let progress = set.as_ref().map(|set| match progress_of(l, &set.progress_effect) {
        Some((fx, pr)) => json!({
            "effect": fx.uid,
            "uid": pr.uid,
            "path": index_in(l, "effects", fx.uid).map(|i| format!("effects/#{i}/slider")),
            "value": pr.value_at(l.layer_time(s.time())).as_f64(),
            "keyHere": pr.keys.iter().any(|k| (l.comp_time(k.time).0 - s.time().0).abs() <= half_frame.0),
            "keys": pr.keys.len(),
            "hasBounceSpeed": has_bounce_speed(&pr.keys),
        }),
        None => json!({"missing": format!("the layer has no effect named `{}` (renamed or deleted?)", set.progress_effect)}),
    });
    Some(json!({
        "animator": anim.uid,
        "index": index,
        "name": anim.name,
        "selector": sel.uid,
        "basedOn": BASED_ON.get(based as usize),
        "editedByHand": set.is_none(),
        "settings": set.as_ref().map(|set| json!({
            "progressEffect": set.progress_effect,
            "delayFrames": set.delay_frames,
            "order": set.order.id(),
            "seed": set.seed,
            "bounce": {"enabled": set.bounce, "amplitude": set.amplitude, "frequency": set.frequency, "decay": set.decay},
            "animateOut": set.animate_out,
        })),
        "preset": set.as_ref().and_then(|set| set.preset.as_ref()).map(|l| json!({"name": l.name, "revision": l.revision})),
        "progress": progress,
        "start": start,
    }))
}

fn info(s: &mut Session, p: &Value) -> Result<Value> {
    const C: &str = "text.stagger";
    let (cid, lid) = layer_p(s, p, C)?;
    let comp = s.project.comp(cid).ok_or_else(|| bad(C, "no composition"))?;
    let half = Tick(comp.frame_duration().0 / 2);
    let l = comp.layer(lid).ok_or_else(|| bad(C, "no layer"))?;
    let anims = l.props.group("text/animators").ok_or_else(|| bad(C, "not a text layer"))?;
    if p.get("animator").is_some() {
        let (auid, _, _) = find(s, l, p, C)?;
        let (i, anim) = anims.groups().enumerate().find(|(_, g)| g.uid == auid).ok_or_else(|| bad(C, "no such animator"))?;
        return describe(s, l, anim, i + 1, half).ok_or_else(|| bad(C, "not a Stagger"));
    }
    let list: Vec<Value> = anims.groups().enumerate().filter_map(|(i, g)| describe(s, l, g, i + 1, half)).collect();
    Ok(json!({"staggers": list}))
}

/// Enabled when a selected text layer has a Stagger.
pub(super) fn has_stagger(s: &Session) -> std::result::Result<(), String> {
    has_text_layer(s)?;
    let comp = s.active_comp().ok_or("no composition is open")?;
    let any = s.state.selected_layers.iter().filter_map(|id| comp.layer(*id)).any(|l| {
        l.props.group("text/animators").is_some_and(|a| a.children.iter().any(|c| matches!(c, Node::Group(g) if text_stagger::selector(g).is_some())))
    });
    if any { Ok(()) } else { Err("add a Stagger animation first".into()) }
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "layer.addTextStagger",
            "Add Stagger Animation",
            [],
            None,
            "{layer?, name?, start?: {animator property: value} (default {opacity: 0}), axes?: {tag|name: value the text starts at}, basedOn?: characters|charactersExcludingSpaces|words|lines, order?: forward|reverse|fromCenter|fromEdges|random, delayFrames? (2), seed?, animateOut?: bool (start at rest, end at the `start` values), duration? (s; default the default Stagger's, else 1), bounce?: bool|{amplitude, frequency, decay}}; what is not given comes from the default Stagger (text.setStaggerDefault), else the built-in one",
            has_text_layer,
            add
        ),
        cmd!(
            "layer.setTextStagger",
            "Change Stagger Animation",
            [],
            None,
            "{layer?, animator?: uid|index (1-based), basedOn?, order?, delayFrames?, seed?, bounce?, animateOut?, progressEffect?, rebuild?: bool (write new settings over a hand-edited expression), unlink?: bool (stop following its preset), start?: {animator property: value|null}, axes?: {tag|name: value|null}, removeStart?: property|[property] (with its companions), merge?}",
            has_stagger,
            change
        ),
        query!("text.stagger", "Stagger Animations", "{layer?, animator?: uid|index (omit to list every Stagger of the layer)}", info),
    ]
}
