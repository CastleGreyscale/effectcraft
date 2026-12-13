//! Text Stagger: a text animator whose one Expression Selector plays a keyed Progress value
//! (a Slider Control on the layer, 0 = the animator's properties in full, 100 = the text at
//! rest) once per character, word or line, each unit a set number of frames after the one before
//! it, with an optional bounce after each key. Animating out turns that around: 0 = the text at
//! rest, 100 = the animator's properties in full.
//!
//! Everything is a standard part (animator, Expression Selector, Slider Control), so a project
//! keeps working without the Text Stagger panel and the parts can go to an After Effects project.
//! The settings sit in a header at the top of the expression, one `var name = value;` per line;
//! [`parse`] reads them back from an expression [`generate`] wrote, also after After Effects has
//! stored its line breaks as `\r`. The expression uses only block comments, which survive that.
//!
//! A Stagger made from a preset (a `.ecpreset` file with a `stagger` block) also names the preset
//! and the revision of it the Stagger was last made from ([`PresetLink`]), so a project can tell
//! which Staggers a changed preset should update.

use effectcraft_keyframe::Value;

use crate::PropGroup;
use crate::build::{self, Ids};
use crate::props::{Expression, Property};

/// The first line of every generated expression: how a Stagger is recognised.
pub const HEADER: &str = "/* EffectCraft Stagger v1. The Text Stagger panel reads and rewrites the settings below. */";
const HEADER_END: &str = "/* ---- */";

/// The order the units start in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StaggerOrder {
    /// First unit first.
    #[default]
    Forward,
    /// Last unit first.
    Reverse,
    /// The middle unit first, out to both ends.
    FromCenter,
    /// Both ends first, in to the middle.
    FromEdges,
    /// A seeded random delay per unit.
    Random,
}

impl StaggerOrder {
    pub const ALL: [StaggerOrder; 5] = [StaggerOrder::Forward, StaggerOrder::Reverse, StaggerOrder::FromCenter, StaggerOrder::FromEdges, StaggerOrder::Random];

    /// The number the expression uses.
    pub fn index(self) -> u32 {
        match self {
            StaggerOrder::Forward => 0,
            StaggerOrder::Reverse => 1,
            StaggerOrder::FromCenter => 2,
            StaggerOrder::FromEdges => 3,
            StaggerOrder::Random => 4,
        }
    }

    pub fn from_index(i: u32) -> Option<StaggerOrder> {
        StaggerOrder::ALL.get(i as usize).copied()
    }

    /// The id commands accept.
    pub fn id(self) -> &'static str {
        match self {
            StaggerOrder::Forward => "forward",
            StaggerOrder::Reverse => "reverse",
            StaggerOrder::FromCenter => "fromCenter",
            StaggerOrder::FromEdges => "fromEdges",
            StaggerOrder::Random => "random",
        }
    }

    /// English label (the translation key).
    pub fn label(self) -> &'static str {
        match self {
            StaggerOrder::Forward => "Forward",
            StaggerOrder::Reverse => "Reverse",
            StaggerOrder::FromCenter => "From Center",
            StaggerOrder::FromEdges => "From Edges",
            StaggerOrder::Random => "Random",
        }
    }

    pub fn from_id(id: &str) -> Option<StaggerOrder> {
        StaggerOrder::ALL.into_iter().find(|o| o.id().eq_ignore_ascii_case(id) || o.label().eq_ignore_ascii_case(id))
    }
}

/// The preset a Stagger was made from: its name (the preset file's name) and the revision (a hash
/// of the preset's content) the Stagger was last made from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresetLink {
    pub name: String,
    pub revision: String,
}

/// Why a preset name cannot name a preset file or go into an expression string.
pub fn check_preset_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("the preset needs a name".into());
    }
    if name.trim() != name || name.starts_with('.') || name.chars().count() > 100 {
        return Err(format!("the preset name `{name}` cannot start or end with a space, start with a dot or be longer than 100 characters"));
    }
    if name.chars().any(|c| matches!(c, '"' | '\\' | '/' | ':' | '*' | '?' | '<' | '>' | '|') || c.is_control()) {
        return Err(format!("the preset name `{name}` cannot hold any of \" \\ / : * ? < > | or line breaks"));
    }
    Ok(())
}

/// The settings a Stagger's expression holds.
#[derive(Clone, Debug, PartialEq)]
pub struct StaggerSettings {
    /// The name of the Slider Control effect that holds Progress.
    pub progress_effect: String,
    /// Frames between one unit's start and the next one's.
    pub delay_frames: f64,
    pub order: StaggerOrder,
    /// Seed of the Random order.
    pub seed: f64,
    /// A decaying sine after each Progress key, scaled by the speed going into the key.
    pub bounce: bool,
    pub amplitude: f64,
    /// Bounces per second.
    pub frequency: f64,
    pub decay: f64,
    /// Animate out: the text starts at rest and ends at the animator's values (an animation in
    /// starts at them and ends at rest).
    pub animate_out: bool,
    /// The preset this Stagger follows, if any.
    pub preset: Option<PresetLink>,
}

impl Default for StaggerSettings {
    fn default() -> Self {
        StaggerSettings {
            progress_effect: "Stagger 1 Progress".into(),
            delay_frames: 2.0,
            order: StaggerOrder::Forward,
            seed: 0.0,
            bounce: false,
            amplitude: 0.1,
            frequency: 2.0,
            decay: 2.0,
            animate_out: false,
            preset: None,
        }
    }
}

/// Why an effect name cannot go into an expression string.
pub fn check_effect_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("the Progress effect needs a name".into());
    }
    if name.chars().any(|c| c == '"' || c == '\\' || c.is_control()) {
        return Err(format!("the Progress effect name `{name}` cannot hold quotes, backslashes or line breaks"));
    }
    Ok(())
}

/// A finite number as the header writes it (the shortest form that reads back the same).
fn num(x: f64) -> String {
    if x.is_finite() { format!("{x}") } else { "0".into() }
}

/// The Expression Selector amount for `s`.
pub fn generate(s: &StaggerSettings) -> String {
    let order = s.order.index();
    let bounce = u8::from(s.bounce);
    let mut lines = vec![
        HEADER.to_string(),
        format!("var progressEffect = \"{}\";", s.progress_effect),
        format!("var delayFrames = {};", num(s.delay_frames)),
        format!("var order = {order}; /* 0 forward, 1 reverse, 2 from center, 3 from edges, 4 random */"),
        format!("var seed = {};", num(s.seed)),
        format!("var bounce = {bounce};"),
        format!("var amp = {};", num(s.amplitude)),
        format!("var freq = {};", num(s.frequency)),
        format!("var decay = {};", num(s.decay)),
        format!("var animateOut = {}; /* 1: the text starts at rest and ends at the animator's values */", u8::from(s.animate_out)),
    ];
    if let Some(link) = &s.preset {
        lines.push(format!("var preset = \"{}\";", link.name));
        lines.push(format!("var presetRevision = \"{}\";", link.revision));
    }
    lines.push(HEADER_END.to_string());
    lines.push(BODY.to_string());
    lines.join("\n")
}

/// The part of the expression after the settings. The Slider is read by index, which does not
/// depend on the language the effect's parameter names are shown in.
const BODY: &str = "var p = effect(progressEffect)(1);
var i = textIndex - 1, n = textTotal, c = (n - 1) / 2, r = i;
if (order == 1) { r = n - 1 - i; } else if (order == 2) { r = Math.abs(i - c); } else if (order == 3) { r = c - Math.abs(i - c); }
else if (order == 4) { var h = Math.sin((i + 1) * 12.9898 + seed * 78.233) * 43758.5453; r = (h - Math.floor(h)) * (n - 1); }
var t = time - r * delayFrames * thisComp.frameDuration;
var v = p.valueAtTime(t);
if (bounce && p.numKeys > 0) {
  var k = p.nearestKey(t).index;
  if (p.key(k).time > t) { k--; }
  if (k > 0) {
    var dt = t - p.key(k).time;
    var sp = p.velocityAtTime(p.key(k).time - thisComp.frameDuration / 10);
    v += sp * amp * Math.sin(freq * dt * 2 * Math.PI) / Math.exp(decay * dt);
  }
}
selectorValue * (animateOut ? v : 100 - v) / 100;";

/// Whether `expr` is a Stagger's expression (it starts with [`HEADER`]).
pub fn is_stagger(expr: &str) -> bool {
    expr.trim_start().starts_with(HEADER)
}

/// The settings of a Stagger's expression, or `None` when it is not one or its header was edited
/// out of shape (a setting missing, repeated or not a number).
pub fn parse(expr: &str) -> Option<StaggerSettings> {
    if !is_stagger(expr) {
        return None;
    }
    let mut lines = expr.split(['\r', '\n']).map(str::trim).filter(|l| !l.is_empty());
    lines.next()?;
    let mut effect = None;
    let (mut preset, mut revision) = (None, None);
    let mut nums: Vec<(&str, f64)> = Vec::new();
    for line in lines.by_ref() {
        if line == HEADER_END {
            break;
        }
        // A trailing block comment (the order line's legend) is not part of the value.
        let line = match line.find("/*") {
            Some(at) => line[..at].trim_end(),
            None => line,
        };
        let rest = line.strip_prefix("var ")?.strip_suffix(';')?;
        let (name, value) = rest.split_once('=')?;
        let (name, value) = (name.trim(), value.trim());
        if name == "progressEffect" {
            let inner = value.strip_prefix('"')?.strip_suffix('"')?;
            check_effect_name(inner).ok()?;
            if effect.replace(inner.to_string()).is_some() {
                return None;
            }
        } else if name == "preset" || name == "presetRevision" {
            let inner = value.strip_prefix('"')?.strip_suffix('"')?;
            let slot = if name == "preset" {
                check_preset_name(inner).ok()?;
                &mut preset
            } else {
                if inner.is_empty() || !inner.chars().all(|c| c.is_ascii_alphanumeric()) {
                    return None;
                }
                &mut revision
            };
            if slot.replace(inner.to_string()).is_some() {
                return None;
            }
        } else {
            let x: f64 = value.parse().ok().filter(|x: &f64| x.is_finite())?;
            if nums.iter().any(|(n, _)| *n == name) {
                return None;
            }
            nums.push((name, x));
        }
    }
    let get = |n: &str| nums.iter().find(|(k, _)| *k == n).map(|(_, v)| *v);
    // Both preset lines, or neither.
    let preset = match (preset, revision) {
        (Some(name), Some(revision)) => Some(PresetLink { name, revision }),
        (None, None) => None,
        _ => return None,
    };
    let order = get("order")?;
    if order.fract() != 0.0 || order < 0.0 {
        return None;
    }
    Some(StaggerSettings {
        progress_effect: effect?,
        delay_frames: get("delayFrames")?,
        order: StaggerOrder::from_index(order as u32)?,
        seed: get("seed")?,
        bounce: get("bounce")? != 0.0,
        amplitude: get("amp")?,
        frequency: get("freq")?,
        decay: get("decay")?,
        // Staggers made before Animate Out animate in.
        animate_out: get("animateOut").is_some_and(|x| x != 0.0),
        preset,
    })
}

/// An animator named `name` whose only selector is an Expression Selector with the expression of
/// `s` and Based On `based_on` (the selectors' list: Characters, Characters Excluding Spaces,
/// Words, Lines), holding `props` (the start state).
pub fn animator(ids: &mut Ids, name: &str, s: &StaggerSettings, based_on: u32, props: Vec<Property>) -> PropGroup {
    let mut g = build::text_animator(ids, name, props);
    let mut sel = build::expression_selector(ids, "Expression Selector 1");
    if let Some(b) = sel.get_mut("basedOn") {
        b.value = Value::Enum(based_on.min(3));
    }
    if let Some(a) = sel.get_mut("amount") {
        a.expr = Some(Expression { text: generate(s), enabled: true });
    }
    if let Some(sels) = g.sub_mut("selectors") {
        sels.children.clear();
        sels.children.push(sel.into());
    }
    g
}

/// The Expression Selector of a Stagger animator and its settings (`None` when the expression was
/// edited by hand), or `None` when `anim` is not a Stagger.
pub fn selector(anim: &PropGroup) -> Option<(&PropGroup, Option<StaggerSettings>)> {
    anim.sub("selectors")?.groups().filter(|g| g.match_id == "expressionSelector").find_map(|g| {
        let text = g.get("amount")?.expr.as_ref()?.text.as_str();
        is_stagger(text).then(|| (g, parse(text)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_header_reads_back_what_was_written_also_with_after_effects_line_breaks() {
        let s = StaggerSettings {
            progress_effect: "Title In".into(),
            delay_frames: 1.5,
            order: StaggerOrder::FromEdges,
            seed: 7.0,
            bounce: true,
            amplitude: 0.125,
            frequency: 3.0,
            decay: 4.5,
            animate_out: true,
            preset: None,
        };
        let linked = StaggerSettings { preset: Some(PresetLink { name: "Rise Up".into(), revision: "0a1b2c".into() }), ..s.clone() };
        for s in [s, linked] {
            let text = generate(&s);
            assert_eq!(parse(&text), Some(s.clone()));
            assert_eq!(parse(&text.replace('\n', "\r")), Some(s));
        }
    }

    #[test]
    fn a_header_edited_out_of_shape_is_not_read() {
        let text = generate(&StaggerSettings::default());
        for broken in [
            text.replace("var delayFrames = 2;", "var delayFrames = two;"),
            text.replace("var seed = 0;\n", ""),
            text.replace("var seed = 0;", "var seed = 0;\nvar seed = 1;"),
            text.replace("var order = 0;", "var order = 9;"),
            text.replace(HEADER, "/* my stagger */"),
            // A preset name without its revision.
            text.replace(HEADER_END, "var preset = \"Rise Up\";\n/* ---- */"),
        ] {
            assert_eq!(parse(&broken), None, "{broken}");
        }
    }
}
