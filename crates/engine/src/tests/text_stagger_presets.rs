//! Text Stagger presets and the default Stagger: a saved preset makes Staggers that follow it, a
//! changed preset updates them (keeping where each starts), and new Staggers start from the default.

use serde_json::{Value, json};

use crate::Session;

fn text_layer(s: &mut Session, text: &str) -> u64 {
    s.execute("layer.newText", json!({"text": text, "size": 60})).unwrap()["layer"].as_u64().unwrap()
}

fn session() -> (Session, u64) {
    let mut s = Session::default();
    s.execute("comp.new", json!({"name": "C", "width": 640, "height": 360, "duration": 4})).unwrap();
    let t = text_layer(&mut s, "Hello");
    (s, t)
}

/// The first Stagger of `layer` (in the active comp).
fn first(s: &mut Session, layer: u64) -> Value {
    s.execute("text.stagger", json!({"layer": layer})).unwrap()["staggers"][0].clone()
}

fn start_value(st: &Value, prop: &str) -> Value {
    st["start"].as_array().unwrap().iter().find(|p| p["property"] == prop).map(|p| p["value"].clone()).unwrap_or(Value::Null)
}

fn first_key(s: &Session, layer: u64, st: &Value) -> f64 {
    let l = s.active_comp().unwrap().layers.iter().find(|l| l.id.0 == layer).unwrap();
    l.props.prop(st["progress"]["path"].as_str().unwrap()).unwrap().keys[0].time.seconds()
}

#[test]
fn a_changed_preset_updates_the_staggers_that_follow_it_where_they_are() {
    let dir = tempfile::tempdir().unwrap();
    let dir_s = dir.path().to_string_lossy().to_string();
    let (mut s, a) = session();
    s.execute("layer.addTextStagger", json!({"layer": a, "start": {"position": [0, 80], "opacity": 0}, "delayFrames": 3, "order": "reverse"})).unwrap();
    let saved = s.execute("text.saveStaggerPreset", json!({"layer": a, "dir": dir_s, "name": "Rise"})).unwrap();
    assert_eq!(first(&mut s, a)["preset"]["name"], "Rise");
    // Applied later on another layer, from the file as Effects & Presets applies it.
    let b = text_layer(&mut s, "World");
    s.execute("time.set", json!({"time": 1.0})).unwrap();
    s.execute("layer.select", json!({"layers": [b]})).unwrap();
    s.execute("anim.applyPreset", json!({"path": saved["path"]})).unwrap();
    let before = first(&mut s, b);
    assert_eq!((before["settings"]["delayFrames"].as_f64(), before["preset"]["name"].as_str()), (Some(3.0), Some("Rise")));
    let b_start = first_key(&s, b, &before);
    assert_eq!(s.execute("text.updateStaggers", json!({"dir": dir_s, "dryRun": true})).unwrap()["upToDate"], 2);

    // The preset changes: saved again from the first Stagger, which stays up to date.
    s.execute("layer.setTextStagger", json!({"layer": a, "delayFrames": 6, "animateOut": true, "start": {"opacity": 50}})).unwrap();
    assert_eq!(s.execute("text.saveStaggerPreset", json!({"layer": a, "dir": dir_s, "name": "Rise"})).unwrap()["replaced"], true);
    let due = s.execute("text.updateStaggers", json!({"dir": dir_s, "dryRun": true})).unwrap();
    assert_eq!((due["outOfDate"].as_array().map(Vec::len), due["upToDate"].as_u64()), (Some(1), Some(1)));
    assert_eq!(first(&mut s, b)["settings"]["delayFrames"], 3.0, "a dry run changes nothing");

    let undo = s.history.undo.len();
    let r = s.execute("text.updateStaggers", json!({"dir": dir_s})).unwrap();
    assert_eq!(r["updated"].as_array().map(Vec::len), Some(1));
    assert_eq!(s.history.undo.len(), undo + 1);
    let after = first(&mut s, b);
    assert_eq!((after["settings"]["delayFrames"].as_f64(), after["settings"]["animateOut"].as_bool()), (Some(6.0), Some(true)));
    assert_eq!(start_value(&after, "opacity"), 50.0);
    assert_eq!(first_key(&s, b, &after), b_start, "the update keeps where the Stagger starts");
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(first(&mut s, b)["settings"]["delayFrames"], 3.0);
}

#[test]
fn a_missing_preset_is_reported_and_an_unlinked_stagger_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let dir_s = dir.path().to_string_lossy().to_string();
    let (mut s, a) = session();
    s.execute("layer.addTextStagger", json!({"layer": a})).unwrap();
    let saved = s.execute("text.saveStaggerPreset", json!({"layer": a, "dir": dir_s, "name": "Fade"})).unwrap();
    let listed = s.execute("text.staggerPresets", json!({"dir": dir_s})).unwrap();
    assert_eq!(listed["presets"][0]["name"], "Fade");
    std::fs::remove_file(saved["path"].as_str().unwrap()).unwrap();
    let r = s.execute("text.updateStaggers", json!({"dir": dir_s})).unwrap();
    assert_eq!(r["missing"], json!(["Fade"]));
    s.execute("layer.setTextStagger", json!({"layer": a, "unlink": true})).unwrap();
    assert!(first(&mut s, a)["preset"].is_null());
    let r = s.execute("text.updateStaggers", json!({"dir": dir_s})).unwrap();
    assert_eq!(r["missing"], json!([]));
    // A name that cannot be a file name, and another kind of preset of the same name, are refused.
    assert!(s.execute("text.saveStaggerPreset", json!({"layer": a, "dir": dir_s, "name": "a/b"})).is_err());
    std::fs::write(dir.path().join("Other.ecpreset"), r#"{"effectcraftAnimationPreset": 4, "effects": []}"#).unwrap();
    assert!(s.execute("text.saveStaggerPreset", json!({"layer": a, "dir": dir_s, "name": "Other"})).is_err());
}

#[test]
fn new_staggers_start_from_the_default_until_it_is_reset() {
    let (mut s, a) = session();
    s.execute("layer.addTextStagger", json!({"layer": a, "start": {"scale": [0, 0]}, "delayFrames": 5, "duration": 0.5})).unwrap();
    s.execute("text.setStaggerDefault", json!({"layer": a})).unwrap();
    assert_eq!(s.execute("text.staggerDefault", json!({})).unwrap()["duration"], 0.5);
    let b = text_layer(&mut s, "Next");
    s.execute("layer.addTextStagger", json!({"layer": b, "order": "fromCenter", "duration": 2})).unwrap();
    let st = first(&mut s, b);
    assert_eq!(st["settings"]["delayFrames"], 5.0);
    assert_eq!(st["settings"]["order"], "fromCenter", "what the command gives wins over the default");
    assert!(!start_value(&st, "scale").is_null() && start_value(&st, "opacity").is_null(), "{st}");
    let l = s.active_comp().unwrap().layers.iter().find(|l| l.id.0 == b).unwrap();
    let keys = &l.props.prop(st["progress"]["path"].as_str().unwrap()).unwrap().keys;
    assert!((keys[1].time - keys[0].time).seconds() > 1.9, "the default's Progress is stretched to the duration given");
    s.execute("text.resetStaggerDefault", json!({})).unwrap();
    let c = text_layer(&mut s, "Last");
    s.execute("layer.addTextStagger", json!({"layer": c})).unwrap();
    let st = first(&mut s, c);
    assert_eq!(st["settings"]["delayFrames"], 2.0);
    assert!(!start_value(&st, "opacity").is_null());
}
