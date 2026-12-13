//! Text Stagger commands: `layer.addTextStagger` builds a Slider Control and an animator with one
//! generated Expression Selector, `layer.setTextStagger` rewrites its settings, `text.stagger`
//! reads them back.

use serde_json::{Value, json};

use crate::Session;

fn session() -> (Session, u64) {
    let mut s = Session::default();
    s.execute("comp.new", json!({"name": "C", "width": 640, "height": 360, "duration": 4})).unwrap();
    let t = s.execute("layer.newText", json!({"text": "Hello World", "size": 60})).unwrap()["layer"].as_u64().unwrap();
    (s, t)
}

fn counts(s: &Session) -> (usize, usize) {
    let l = &s.active_comp().unwrap().layers[0];
    (l.props.group("effects").unwrap().children.len(), l.props.group("text/animators").unwrap().children.len())
}

fn stagger(s: &mut Session, t: u64, animator: u64) -> Value {
    s.execute("text.stagger", json!({"layer": t, "animator": animator})).unwrap()
}

#[test]
fn a_stagger_is_a_slider_and_an_expression_selector_made_and_undone_in_one_step() {
    let (mut s, t) = session();
    let r = s
        .execute(
            "layer.addTextStagger",
            json!({"layer": t, "start": {"position": [0, 80], "opacity": 0}, "basedOn": "words", "order": "reverse", "delayFrames": 3, "bounce": {"amplitude": 0.2}}),
        )
        .unwrap();
    assert_eq!(counts(&s), (1, 1));
    let anim = r["animator"].as_u64().unwrap();
    let info = stagger(&mut s, t, anim);
    assert_eq!(info["basedOn"], "words");
    assert_eq!(info["settings"]["order"], "reverse");
    assert_eq!(info["settings"]["delayFrames"], 3.0);
    assert_eq!(info["settings"]["bounce"]["enabled"], true);
    assert_eq!(info["settings"]["bounce"]["amplitude"], 0.2);
    let mut start: Vec<&str> = info["start"].as_array().unwrap().iter().filter_map(|p| p["property"].as_str()).collect();
    start.sort_unstable();
    assert_eq!(start, ["opacity", "position"]);
    // Progress is keyed up to rest and comes in at speed, so the bounce has something to swing.
    assert_eq!(info["progress"]["keys"], 2);
    assert_eq!(info["progress"]["hasBounceSpeed"], true);
    let l = &s.active_comp().unwrap().layers[0];
    let keys = &l.props.prop(info["progress"]["path"].as_str().unwrap()).unwrap().keys;
    assert!(keys[0].time < keys[1].time && keys[0].value.as_f64() < keys[1].value.as_f64());
    // A second one gets its own name and its own Progress.
    let second = s.execute("layer.addTextStagger", json!({"layer": t})).unwrap();
    assert_ne!(second["name"], r["name"]);
    assert_eq!(counts(&s), (2, 2));
    assert!(s.execute("layer.addTextStagger", json!({"layer": t, "name": second["name"]})).is_err(), "its Progress effect name is taken");
    s.execute("edit.undo", json!({})).unwrap();
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(counts(&s), (0, 0));
}

#[test]
fn changing_a_stagger_rewrites_its_settings_unless_the_expression_was_edited_by_hand() {
    let (mut s, t) = session();
    let r = s.execute("layer.addTextStagger", json!({"layer": t})).unwrap();
    let anim = r["animator"].as_u64().unwrap();
    s.execute("layer.setTextStagger", json!({"layer": t, "animator": anim, "delayFrames": 5, "order": "fromCenter", "basedOn": "lines", "animateOut": true}))
        .unwrap();
    let info = stagger(&mut s, t, anim);
    assert_eq!(
        (info["settings"]["delayFrames"].as_f64(), info["settings"]["order"].as_str(), info["basedOn"].as_str(), info["settings"]["animateOut"].as_bool()),
        (Some(5.0), Some("fromCenter"), Some("lines"), Some(true))
    );
    let path = format!("{}/selectors/#1/amount", r["animatorPath"].as_str().unwrap());
    s.execute("prop.setExpression", json!({"layer": t, "path": path, "expression": "/* EffectCraft Stagger v1. The Text Stagger panel reads and rewrites the settings below. */\nselectorValue"})).unwrap();
    assert_eq!(stagger(&mut s, t, anim)["editedByHand"], true);
    let e = s.execute("layer.setTextStagger", json!({"layer": t, "animator": anim, "delayFrames": 1})).unwrap_err().to_string();
    assert!(e.contains("edited by hand"), "{e}");
    s.execute("layer.setTextStagger", json!({"layer": t, "animator": anim, "delayFrames": 1, "rebuild": true})).unwrap();
    let info = stagger(&mut s, t, anim);
    assert_eq!(info["editedByHand"], false);
    assert_eq!(info["settings"]["delayFrames"], 1.0);
    assert!(info["progress"]["path"].is_string(), "the rebuilt expression finds the Progress effect again: {info}");
}

#[test]
fn bad_stagger_settings_are_refused_without_a_change() {
    let (mut s, t) = session();
    for p in [
        json!({"layer": t, "start": {"transformAll": 1}}),
        json!({"layer": t, "start": {"nope": 1}}),
        json!({"layer": t, "order": "sideways"}),
        json!({"layer": t, "basedOn": "paragraphs"}),
        json!({"layer": t, "duration": 0}),
        json!({"layer": t, "name": "Say \"hi\""}),
        // Inter, the bundled face, has no variation axes.
        json!({"layer": t, "axes": {"wght": 700}}),
    ] {
        assert!(s.execute("layer.addTextStagger", p.clone()).is_err(), "{p}");
    }
    assert_eq!(counts(&s), (0, 0));
}

#[test]
fn a_stagger_starts_a_variable_axis_at_the_value_given() {
    let (mut s, t) = session();
    let Some((face, axes)) = effectcraft_text::variable::find_variable_face() else {
        eprintln!("no variable font installed: skipped");
        return;
    };
    let info = effectcraft_text::fonts::face(face).info.clone();
    s.execute("layer.setText", json!({"layer": t, "font": info.family, "style": info.style})).unwrap();
    let Some(axis) = axes.iter().find(|a| a.max > a.min) else { return };
    let listed = s.execute("text.animatorFontAxes", json!({"layer": t})).unwrap();
    if listed["axes"].as_array().is_none_or(|a| a.is_empty()) {
        eprintln!("the variable face isn't reachable by family/style: skipped");
        return;
    }
    let mut offset = |at: f32| {
        let r = s.execute("layer.addTextStagger", json!({"layer": t, "axes": {axis.tag.trim_end(): at}})).unwrap();
        let info = stagger(&mut s, t, r["animator"].as_u64().unwrap());
        info["start"].as_array().unwrap().iter().find(|p| p["property"].as_str().is_some_and(|m| m.ends_with(axis.tag.trim_end()))).unwrap()["value"]
            .as_f64()
            .unwrap()
    };
    // The stored offset follows the value the text starts at.
    let (low, high) = (offset(axis.min), offset(axis.max));
    assert!(low < high, "{low} {high}");
    let five: serde_json::Map<String, Value> = ["a", "b", "c", "d", "e"].iter().map(|k| (k.to_string(), json!(0))).collect();
    assert!(s.execute("layer.addTextStagger", json!({"layer": t, "axes": five})).is_err());
}

fn start_of(s: &mut Session, t: u64, anim: u64) -> Vec<String> {
    let mut v: Vec<String> = stagger(s, t, anim)["start"].as_array().unwrap().iter().filter_map(|p| p["property"].as_str().map(str::to_string)).collect();
    v.sort_unstable();
    v
}

fn expression(s: &Session, path: &str) -> String {
    let l = &s.active_comp().unwrap().layers[0];
    l.props.prop(&format!("{path}/selectors/#1/amount")).unwrap().expr.as_ref().unwrap().text.clone()
}

#[test]
fn the_start_state_is_edited_without_touching_the_expression_even_one_edited_by_hand() {
    let (mut s, t) = session();
    let r = s.execute("layer.addTextStagger", json!({"layer": t})).unwrap();
    let (anim, path) = (r["animator"].as_u64().unwrap(), r["animatorPath"].as_str().unwrap().to_string());
    let hand = "/* EffectCraft Stagger v1. The Text Stagger panel reads and rewrites the settings below. */\nselectorValue";
    s.execute("prop.setExpression", json!({"layer": t, "path": format!("{path}/selectors/#1/amount"), "expression": hand})).unwrap();
    // A property added at its default, one set to a value, and Based On: none of them needs the
    // expression's settings.
    s.execute("layer.setTextStagger", json!({"layer": t, "animator": anim, "start": {"tracking": null, "position": [0, 50]}, "basedOn": "words"})).unwrap();
    assert_eq!(expression(&s, &path), hand);
    let start = start_of(&mut s, t, anim);
    assert!(["opacity", "position", "tracking", "trackingType"].iter().all(|k| start.iter().any(|p| p == k)), "{start:?}");
    let info = stagger(&mut s, t, anim);
    let setting = info["start"].as_array().unwrap().iter().find(|p| p["property"] == "trackingType").unwrap();
    assert_eq!(setting["setting"], true, "a popup that comes with Tracking is not a start value of its own");
    // Removing Tracking takes the setting that came with it; a missing one is refused.
    s.execute("layer.setTextStagger", json!({"layer": t, "animator": anim, "removeStart": "tracking"})).unwrap();
    let start = start_of(&mut s, t, anim);
    assert!(!start.iter().any(|p| p.starts_with("tracking")), "{start:?}");
    assert!(s.execute("layer.setTextStagger", json!({"layer": t, "animator": anim, "removeStart": ["tracking"]})).is_err());
    assert_eq!(start_of(&mut s, t, anim), start);
}

#[test]
fn a_dragged_start_value_is_one_undo_step() {
    let (mut s, t) = session();
    let anim = s.execute("layer.addTextStagger", json!({"layer": t})).unwrap()["animator"].as_u64().unwrap();
    let before = s.history.undo.len();
    for v in [10, 20, 30] {
        s.execute("layer.setTextStagger", json!({"layer": t, "animator": anim, "start": {"opacity": v}, "merge": "drag"})).unwrap();
    }
    assert_eq!(s.history.undo.len(), before + 1);
    s.execute("edit.undo", json!({})).unwrap();
    let opacity = |s: &mut Session| stagger(s, t, anim)["start"].as_array().unwrap().iter().find(|p| p["property"] == "opacity").unwrap()["value"].clone();
    assert_eq!(opacity(&mut s), 0.0);
}

#[test]
fn progress_says_whether_a_key_sits_at_the_current_time() {
    let (mut s, t) = session();
    let anim = s.execute("layer.addTextStagger", json!({"layer": t, "duration": 1})).unwrap()["animator"].as_u64().unwrap();
    let here = |s: &mut Session| stagger(s, t, anim)["progress"]["keyHere"].clone();
    assert_eq!(here(&mut s), true);
    s.execute("time.set", json!({"time": 0.5})).unwrap();
    assert_eq!(here(&mut s), false);
}
