//! The Text Stagger panel makes a Stagger and changes it through its commands: New Stagger adds
//! one, a drop-down choice and Animate Out rewrite the expression's settings, Bounce shows its
//! settings, a start setting is added and removed, and each change is one undo step.

use crate::support::click;
use effectcraft_engine::Session;
use effectcraft_ui_egui::EffectcraftApp;
use effectcraft_ui_egui::dock::PanelKind;
use egui_kittest::Harness;
use serde_json::{Value, json};

fn stagger(h: &mut Harness<'_, EffectcraftApp>, layer: u64) -> Value {
    let list = h.state_mut().session.execute("text.stagger", json!({"layer": layer})).unwrap();
    list["staggers"].as_array().and_then(|a| a.first()).cloned().unwrap_or(Value::Null)
}

fn start_props(st: &Value) -> Vec<String> {
    st["start"].as_array().map(|a| a.iter().filter_map(|p| p["property"].as_str().map(str::to_string)).collect()).unwrap_or_default()
}

#[test]
fn the_panel_makes_a_stagger_and_changes_it_one_undo_step_at_a_time() {
    let mut s = Session::default();
    s.prefs.disk.disk_cache_enabled = false;
    s.execute("comp.new", json!({"name": "C", "width": 320, "height": 180, "duration": 4})).unwrap();
    let layer = s.execute("layer.newText", json!({"text": "Hello", "size": 40})).unwrap()["layer"].as_u64().unwrap();
    let mut app = EffectcraftApp::new(s);
    app.show_panel(PanelKind::TextStagger);
    app.ui.maximized = Some(PanelKind::TextStagger);
    let mut h =
        Harness::builder().with_size(egui::vec2(1200.0, 900.0)).with_context_setup(effectcraft_ui_egui::framework::install_headless).build_eframe(|_| app);
    h.run_steps(4);
    assert!(stagger(&mut h, layer).is_null());

    click(&mut h, "textStagger.new");
    let st = stagger(&mut h, layer);
    assert_eq!(st["settings"]["order"], "forward");
    assert_eq!(start_props(&st), ["opacity"]);
    let before = h.state().session.history.undo.len();

    click(&mut h, "textStagger.order");
    click(&mut h, "textStagger.order.reverse");
    assert_eq!(stagger(&mut h, layer)["settings"]["order"], "reverse");

    assert!(h.state().auto.find("textStagger.amplitude").is_none(), "bounce settings show only with Bounce on");
    click(&mut h, "textStagger.bounce");
    assert_eq!(stagger(&mut h, layer)["settings"]["bounce"]["enabled"], true);
    h.run_steps(2);
    assert!(h.state().auto.find("textStagger.amplitude").is_some());

    // Animate Out turns the start state into an end state.
    click(&mut h, "textStagger.animateOut");
    assert_eq!(stagger(&mut h, layer)["settings"]["animateOut"], true);

    click(&mut h, "textStagger.add");
    click(&mut h, "textStagger.add.position");
    let start = start_props(&stagger(&mut h, layer));
    assert!(start.iter().any(|p| p == "position") && start.iter().any(|p| p == "opacity"), "{start:?}");
    click(&mut h, "textStagger.start.opacity.remove");
    assert_eq!(start_props(&stagger(&mut h, layer)), ["position"]);

    assert_eq!(h.state().session.history.undo.len(), before + 5, "one undo step per change");
    h.state_mut().session.execute("edit.undo", json!({})).unwrap();
    let start = start_props(&stagger(&mut h, layer));
    assert!(start.iter().any(|p| p == "opacity"), "{start:?}");
}

/// Save a Stagger as a preset, apply it to another layer, change the preset and update the
/// project from the panel; then make the Stagger the default.
#[test]
fn the_panel_saves_applies_and_updates_presets_and_sets_the_default() {
    let dir = tempfile::tempdir().unwrap();
    let dir_s = dir.path().join("Presets").to_string_lossy().to_string();
    let mut s = Session::default();
    s.prefs.disk.disk_cache_enabled = false;
    s.execute("comp.new", json!({"name": "C", "width": 320, "height": 180, "duration": 4})).unwrap();
    let a = s.execute("layer.newText", json!({"text": "One", "size": 40})).unwrap()["layer"].as_u64().unwrap();
    let b = s.execute("layer.newText", json!({"text": "Two", "size": 40})).unwrap()["layer"].as_u64().unwrap();
    s.execute("layer.addTextStagger", json!({"layer": a, "delayFrames": 3})).unwrap();
    s.execute("layer.select", json!({"layers": [a]})).unwrap();
    let mut app = EffectcraftApp::new(s);
    let hook_dir = dir_s.clone();
    app.hooks.presets_dir = Some(Box::new(move || Some(hook_dir.clone())));
    app.show_panel(PanelKind::TextStagger);
    app.ui.maximized = Some(PanelKind::TextStagger);
    let mut h =
        Harness::builder().with_size(egui::vec2(1200.0, 900.0)).with_context_setup(effectcraft_ui_egui::framework::install_headless).build_eframe(|_| app);
    h.run_steps(4);

    // Saved under the Stagger's name into a Presets folder that did not exist yet.
    click(&mut h, "textStagger.savePreset");
    assert!(std::path::Path::new(&dir_s).join("Stagger 1.ecpreset").exists());
    assert_eq!(stagger(&mut h, a)["preset"]["name"], "Stagger 1");

    h.state_mut().session.execute("layer.select", json!({"layers": [b]})).unwrap();
    h.run_steps(3);
    click(&mut h, "textStagger.preset");
    click(&mut h, "textStagger.preset.Stagger 1");
    click(&mut h, "textStagger.applyPreset");
    assert_eq!(stagger(&mut h, b)["settings"]["delayFrames"], 3.0);

    // The preset changes; the panel then offers to update the other layer's Stagger.
    h.state_mut().session.execute("layer.setTextStagger", json!({"layer": a, "delayFrames": 7})).unwrap();
    h.state_mut().session.execute("layer.select", json!({"layers": [a]})).unwrap();
    h.run_steps(3);
    click(&mut h, "textStagger.savePreset");
    h.run_steps(3);
    assert!(h.state().auto.find("textStagger.updateAll").is_some(), "the changed preset leaves a Stagger out of date");
    click(&mut h, "textStagger.updateAll");
    assert_eq!(stagger(&mut h, b)["settings"]["delayFrames"], 7.0);
    h.run_steps(3);
    assert!(h.state().auto.find("textStagger.updateAll").is_none());

    click(&mut h, "textStagger.setDefault");
    assert!(h.state().session.prefs.text_stagger_default.is_some());
}
