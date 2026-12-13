//! Window ▸ Text Stagger (our own panel): makes and edits a Stagger on the selected text layer, a
//! text animator whose properties are the text's start state and whose Expression Selector plays a
//! keyed Progress (a Slider Control, 0 = start state, 100 = at rest, over 100 = past rest) once per
//! character, word or line, a set number of frames apart (`effectcraft_project::text_stagger`).
//!
//! Every change goes through `layer.addTextStagger`, `layer.setTextStagger`, `prop.set` and
//! `prop.toggleKey`; what is shown comes from the `text.stagger` query. A drag is one undo step
//! (its edits share a merge key, closed when the drag or the field ends).
//!
//! Presets live in the Presets folder (`effects_presets::presets_dir`): Apply makes a Stagger that
//! follows a preset (`layer.applyStaggerPreset`), Save Preset saves one (`text.saveStaggerPreset`),
//! and a Stagger whose preset changed is updated with `text.updateStaggers`. What the folder holds
//! and how many Staggers are out of date is read every [`REFRESH_S`] seconds and after each change,
//! not every frame. Set as Default and Reset Default set the look New Stagger starts from.
//!
//! Automation ids: `textStagger.stagger`, `textStagger.duration`, `textStagger.new`,
//! `textStagger.rebuild`, `textStagger.progress`, `textStagger.progressKey`, `textStagger.delay`,
//! `textStagger.basedOn`, `textStagger.order`, `textStagger.seed`, `textStagger.bounce`,
//! `textStagger.amplitude`, `textStagger.frequency`, `textStagger.decay`, `textStagger.animateOut`,
//! `textStagger.preset`,
//! `textStagger.applyPreset`, `textStagger.updateAll`, `textStagger.update`, `textStagger.unlink`,
//! `textStagger.presetName`, `textStagger.savePreset`, `textStagger.setDefault`,
//! `textStagger.resetDefault`,
//! `textStagger.start.<property>[.<n>]`, `textStagger.start.<property>.remove`, `textStagger.add`;
//! in the open drop-downs `textStagger.basedOn.<id>`, `textStagger.order.<id>`,
//! `textStagger.preset.<name>`, `textStagger.add.<property>` and `textStagger.add.axis.<tag>`.

use egui::accesskit::Role;
use egui::{Rect, RichText};
use serde_json::{Value, json};

use crate::EffectcraftApp;
use crate::a11y;
use crate::i18n::{tr, tr_args};
use crate::state::TextStaggerCache;
use crate::widgets;
use effectcraft_project::text_stagger::StaggerOrder;

/// Based On, as `layer.setTextStagger` takes it and as it is shown.
const BASED_ON: [(&str, &str); 4] =
    [("characters", "Characters"), ("charactersExcludingSpaces", "Characters Excluding Spaces"), ("words", "Words"), ("lines", "Lines")];

/// Animator properties that are not offered as start settings: the group of all transforms (its
/// parts are offered one by one).
const NOT_OFFERED: [&str; 2] = ["-", "transformAll"];

/// The most variable font axes one Stagger can start (the renderer's limit per glyph).
const MAX_AXES: usize = 4;

/// Seconds between reads of the Presets folder and the project's out-of-date Staggers.
const REFRESH_S: f64 = 2.0;

type Acts = Vec<(&'static str, Value)>;

/// The Stagger the panel shows: its layer, animator and `text.stagger` description.
struct Cx<'a> {
    layer: u64,
    anim: u64,
    st: &'a Value,
}

impl Cx<'_> {
    /// `layer.setTextStagger` on this Stagger with `extra`.
    fn set(&self, extra: Value) -> (&'static str, Value) {
        let mut p = json!({"layer": self.layer, "animator": self.anim});
        if let (Some(p), Some(e)) = (p.as_object_mut(), extra.as_object()) {
            p.extend(e.clone());
        }
        ("layer.setTextStagger", p)
    }
}

fn area(ui: &mut egui::Ui, rect: Rect) -> egui::Ui {
    ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(10.0)).layout(egui::Layout::top_down(egui::Align::Min)))
}

/// The first selected text layer of the open composition.
fn text_layer(app: &EffectcraftApp) -> Option<u64> {
    let comp = app.session.active_comp()?;
    app.session.state.selected_layers.iter().find(|id| comp.layer(**id).is_some_and(|l| l.props.group("text/animators").is_some())).map(|id| id.0)
}

/// The Presets folder, as commands take it; `None` where there is none (the web app).
fn presets_dir(app: &EffectcraftApp) -> Option<String> {
    if let Some(f) = &app.hooks.presets_dir {
        return f();
    }
    crate::panels::effects_presets::presets_dir().filter(|d| !d.as_os_str().is_empty()).map(|d| d.to_string_lossy().into_owned())
}

/// Read the Presets folder and the project's out-of-date Staggers again when the last read is
/// older than [`REFRESH_S`] (or there is none).
fn refresh(app: &mut EffectcraftApp, now: f64, dir: Option<&str>) {
    if app.ui.text_stagger.cache.as_ref().is_some_and(|c| now >= c.at && now - c.at < REFRESH_S) {
        return;
    }
    let mut c = TextStaggerCache { at: now, default_duration: 1.0, builtin_default: true, ..Default::default() };
    if let Some(dir) = dir {
        if let Ok(r) = app.session.execute("text.staggerPresets", json!({"dir": dir})) {
            c.presets = r["presets"].as_array().cloned().unwrap_or_default();
        }
        if let Ok(r) = app.session.execute("text.staggerPresetStatus", json!({"dir": dir})) {
            c.out_of_date = r["outOfDate"].as_array().map_or(0, Vec::len);
            c.missing = r["missing"].as_array().map(|a| a.iter().filter_map(|n| n.as_str().map(str::to_string)).collect()).unwrap_or_default();
        }
    }
    if let Ok(d) = app.session.execute("text.staggerDefault", json!({})) {
        c.default_duration = d["duration"].as_f64().unwrap_or(1.0);
        c.builtin_default = d["default"].is_null();
    }
    app.ui.text_stagger.cache = Some(c);
}

/// Run the panel's commands; a new Stagger becomes the one shown, and what the panel read from the
/// Presets folder is read again.
fn run(app: &mut EffectcraftApp, ctx: &egui::Context, acts: Acts) {
    if acts.is_empty() {
        return;
    }
    app.ui.text_stagger.cache = None;
    for (id, p) in acts {
        // The Presets folder appears when the first preset is saved.
        if id == "text.saveStaggerPreset"
            && let Some(dir) = p["dir"].as_str()
            && let Err(e) = std::fs::create_dir_all(dir)
        {
            app.ui.status = tr_args("Cannot make the Presets folder {}: {}", &[&dir, &e]);
            continue;
        }
        match crate::menus::invoke(app, ctx, id, p) {
            Ok(v) => match id {
                "layer.addTextStagger" => app.ui.text_stagger.animator = v["animator"].as_u64().or(app.ui.text_stagger.animator),
                "layer.applyStaggerPreset" => app.ui.text_stagger.animator = v["staggers"][0]["animator"].as_u64().or(app.ui.text_stagger.animator),
                "text.saveStaggerPreset" => app.ui.status = tr_args("Saved the preset {}.", &[&v["name"].as_str().unwrap_or("")]),
                "text.updateStaggers" => app.ui.status = tr_args("Staggers updated from their presets: {}", &[&v["updated"].as_array().map_or(0, Vec::len)]),
                "text.setStaggerDefault" => app.ui.status = tr("New Staggers now start from this one.").to_string(),
                "text.resetStaggerDefault" => app.ui.status = tr("New Staggers start from the built-in Stagger again.").to_string(),
                _ => {}
            },
            Err(e) => app.ui.status = e,
        }
    }
}

/// After a drag or an edit in a number field ends, the next change is an undo step of its own.
fn end_merge(app: &mut EffectcraftApp, r: &egui::Response) {
    if r.drag_stopped() || r.lost_focus() {
        app.session.history.merge_key = None;
    }
}

/// A number field of a grid row.
struct Num<'a> {
    auto: &'a str,
    label: &'a str,
    value: f64,
    range: std::ops::RangeInclusive<f64>,
    speed: f64,
    suffix: String,
}

/// A labelled number field; returns the new value when it changed.
fn number(app: &mut EffectcraftApp, ui: &mut egui::Ui, n: Num<'_>) -> Option<f64> {
    let Num { auto, label, value, range, speed, suffix } = n;
    let mut v = value;
    ui.label(label);
    let r = ui.add(widgets::drag_value(egui::DragValue::new(&mut v).range(range).speed(speed).suffix(suffix)));
    a11y::name(&r, label);
    app.auto.add(auto, r.rect, label);
    end_merge(app, &r);
    ui.end_row();
    (r.changed() && v != value).then_some(v)
}

/// A labelled drop-down over `(id, English label)`; returns the id picked.
fn choice(
    app: &mut EffectcraftApp,
    ui: &mut egui::Ui,
    auto: &str,
    label: &str,
    current: &str,
    options: &[(&'static str, &'static str)],
) -> Option<&'static str> {
    let shown = options.iter().find(|(id, _)| *id == current).map_or(current, |(_, l)| tr(l));
    ui.label(label);
    let mut picked = None;
    let r = egui::ComboBox::from_id_salt(auto).selected_text(shown).show_ui(ui, |ui| {
        for (id, l) in options {
            let r = ui.selectable_label(*id == current, tr(l));
            app.auto.add(&format!("{auto}.{id}"), r.rect, tr(l));
            if r.clicked() && *id != current {
                picked = Some(*id);
            }
        }
    });
    a11y::combo_box(&r.response, label, shown, true);
    app.auto.add(auto, r.response.rect, label);
    ui.end_row();
    picked
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(8.0);
    ui.label(RichText::new(title).strong());
}

/// Window ▸ Text Stagger.
pub fn show(app: &mut EffectcraftApp, ui: &mut egui::Ui, rect: Rect) {
    let t = app.tokens;
    let ctx = ui.ctx().clone();
    let mut ui = area(ui, rect);
    let Some(layer) = text_layer(app) else {
        ui.label(RichText::new(tr("Select a text layer to add a Stagger animation or change one.")).color(t.text_dim));
        return;
    };
    let dir = presets_dir(app);
    let now = ctx.input(|i| i.time);
    refresh(app, now, dir.as_deref());
    let staggers = app.session.execute("text.stagger", json!({"layer": layer})).ok().and_then(|v| v["staggers"].as_array().cloned()).unwrap_or_default();
    let mut acts: Acts = vec![];
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut ui, |ui| {
        header(app, ui, layer, &staggers, &mut acts);
        presets(app, ui, dir.as_deref(), &mut acts);
        let want = app.ui.text_stagger.animator;
        let Some(st) = staggers.iter().find(|s| want.is_some_and(|w| s["animator"] == w)).or(staggers.first()) else { return };
        let anim = st["animator"].as_u64().unwrap_or(0);
        app.ui.text_stagger.animator = Some(anim);
        let cx = Cx { layer, anim, st };
        link(app, ui, &cx, dir.as_deref(), &mut acts);
        if st["editedByHand"] == true {
            ui.add_space(6.0);
            ui.label(
                RichText::new(tr("This Stagger's expression was edited by hand, so its timing and bounce cannot be read here. Rebuild writes new settings over the expression."))
                    .color(t.warning),
            );
            let r = ui.button(tr("Rebuild"));
            app.auto.add("textStagger.rebuild", r.rect, "Rebuild");
            if r.clicked() {
                acts.push(cx.set(json!({"rebuild": true})));
            }
        }
        timing(app, ui, &cx, &mut acts);
        if st["settings"].is_object() {
            bounce(app, ui, &cx, &mut acts);
        }
        start(app, ui, &cx, &mut acts);
        if st["settings"].is_object() {
            save(app, ui, &cx, dir.as_deref(), &mut acts);
        }
    });
    run(app, &ctx, acts);
}

/// The Stagger picker and New Stagger.
fn header(app: &mut EffectcraftApp, ui: &mut egui::Ui, layer: u64, staggers: &[Value], acts: &mut Acts) {
    let t = app.tokens;
    egui::Grid::new("textStagger.header").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
        if !staggers.is_empty() {
            let current = app.ui.text_stagger.animator;
            let name_of = |s: &Value| s["name"].as_str().unwrap_or("").to_string();
            let shown = staggers.iter().find(|s| current.is_some_and(|c| s["animator"] == c)).or(staggers.first()).map(name_of).unwrap_or_default();
            let label = tr("Stagger");
            ui.label(label);
            let r = egui::ComboBox::from_id_salt("textStagger.stagger").selected_text(&shown).show_ui(ui, |ui| {
                for s in staggers {
                    let a = s["animator"].as_u64();
                    if ui.selectable_label(a == current, name_of(s)).clicked() {
                        app.ui.text_stagger.animator = a;
                    }
                }
            });
            a11y::combo_box(&r.response, label, &shown, true);
            app.auto.add("textStagger.stagger", r.response.rect, label);
            ui.end_row();
        }
        // Until it is changed, the length of the default Stagger's Progress.
        let fallback = app.ui.text_stagger.cache.as_ref().map_or(1.0, |c| c.default_duration);
        let duration = app.ui.text_stagger.duration.unwrap_or(fallback);
        let n = Num { auto: "textStagger.duration", label: tr("Duration"), value: duration, range: 0.04..=600.0, speed: 0.01, suffix: " s".into() };
        if let Some(d) = number(app, ui, n) {
            app.ui.text_stagger.duration = Some(d);
        }
    });
    let r =
        ui.button(tr("New Stagger")).on_hover_text(tr("Add a Stagger animation that starts now, made like the default Stagger, its Progress lasting Duration"));
    app.auto.add("textStagger.new", r.rect, "New Stagger");
    if r.clicked() {
        let mut p = json!({"layer": layer});
        if let Some(d) = app.ui.text_stagger.duration {
            p["duration"] = json!(d);
        }
        acts.push(("layer.addTextStagger", p));
    }
    if staggers.is_empty() {
        ui.label(RichText::new(tr("This text layer has no Stagger animation yet.")).color(t.text_dim));
    }
}

/// Animate Out, Progress, Delay, Based On, Order and Seed.
fn timing(app: &mut EffectcraftApp, ui: &mut egui::Ui, cx: &Cx<'_>, acts: &mut Acts) {
    let (t, layer, anim, st) = (app.tokens, cx.layer, cx.anim, cx.st);
    section(ui, tr("Timing"));
    let settings = &st["settings"];
    let progress = &st["progress"];
    if let Some(missing) = progress["missing"].as_str() {
        ui.label(RichText::new(tr_args("Progress cannot be found: {}.", &[&missing])).color(t.warning));
    }
    if let Some(out) = settings["animateOut"].as_bool() {
        let mut v = out;
        let label = tr("Animate Out");
        let r = widgets::labelled_checkbox(ui, &mut v, label)
            .on_hover_text(tr("On: the text starts at rest and ends at the End State. Off: it starts at the Start State and ends at rest."));
        a11y::check_box(&r, label, v, true);
        app.auto.add("textStagger.animateOut", r.rect, label);
        if v != out {
            acts.push(cx.set(json!({"animateOut": v})));
        }
    }
    egui::Grid::new(("textStagger.timing", anim)).num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
        if let (Some(uid), Some(value)) = (progress["uid"].as_u64(), progress["value"].as_f64()) {
            let label = tr("Progress");
            ui.label(label);
            ui.horizontal(|ui| {
                let mut v = value;
                let r = ui.add(widgets::drag_value(egui::DragValue::new(&mut v).range(-100.0..=200.0).speed(0.5).max_decimals(2)));
                a11y::name(&r, label);
                app.auto.add("textStagger.progress", r.rect, label);
                if r.changed() && v != value {
                    acts.push(("prop.set", json!({"layer": layer, "prop": uid, "value": v, "merge": format!("textStagger.progress.{uid}")})));
                }
                end_merge(app, &r);
                let here = progress["keyHere"] == true;
                let key_label = tr("Progress keyframe at the current time");
                let r = ui.add(egui::Button::new(if here { "◆" } else { "◇" }).selected(here)).on_hover_text(key_label);
                a11y::toggle_button(&r, key_label, here);
                app.auto.add("textStagger.progressKey", r.rect, key_label);
                if r.clicked() {
                    acts.push(("prop.toggleKey", json!({"layer": layer, "prop": uid})));
                }
            });
            ui.end_row();
        }
        if let Some(delay) = settings["delayFrames"].as_f64()
            && let Some(d) = number(
                app,
                ui,
                Num { auto: "textStagger.delay", label: tr("Delay"), value: delay, range: 0.0..=1000.0, speed: 0.05, suffix: format!(" {}", tr("frames")) },
            )
        {
            acts.push(cx.set(json!({"delayFrames": d, "merge": format!("textStagger.delay.{anim}")})));
        }
        let based = st["basedOn"].as_str().unwrap_or("characters").to_string();
        if let Some(b) = choice(app, ui, "textStagger.basedOn", tr("Based On"), &based, &BASED_ON) {
            acts.push(cx.set(json!({"basedOn": b})));
        }
        if let Some(order) = settings["order"].as_str() {
            let orders: Vec<(&'static str, &'static str)> = StaggerOrder::ALL.iter().map(|o| (o.id(), o.label())).collect();
            if let Some(o) = choice(app, ui, "textStagger.order", tr("Order"), order, &orders) {
                acts.push(cx.set(json!({"order": o})));
            }
            if order == StaggerOrder::Random.id()
                && let Some(seed) = settings["seed"].as_f64()
                && let Some(s) = number(
                    app,
                    ui,
                    Num { auto: "textStagger.seed", label: tr("Random Seed"), value: seed, range: 0.0..=99_999.0, speed: 0.2, suffix: String::new() },
                )
            {
                acts.push(cx.set(json!({"seed": s.round(), "merge": format!("textStagger.seed.{anim}")})));
            }
        }
    });
}

/// The bounce after each Progress key.
fn bounce(app: &mut EffectcraftApp, ui: &mut egui::Ui, cx: &Cx<'_>, acts: &mut Acts) {
    let (t, anim, st) = (app.tokens, cx.anim, cx.st);
    let b = &st["settings"]["bounce"];
    let on = b["enabled"] == true;
    section(ui, tr("Bounce"));
    let mut v = on;
    let label = tr("Bounce after each Progress keyframe");
    let r = widgets::labelled_checkbox(ui, &mut v, label);
    a11y::check_box(&r, label, v, true);
    app.auto.add("textStagger.bounce", r.rect, label);
    if v != on {
        acts.push(cx.set(json!({"bounce": v})));
    }
    if !on {
        return;
    }
    egui::Grid::new(("textStagger.bounce", anim)).num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
        for (key, auto, label, range, speed) in [
            ("amplitude", "textStagger.amplitude", "Amplitude", 0.0..=2.0, 0.002),
            ("frequency", "textStagger.frequency", "Frequency", 0.0..=30.0, 0.02),
            ("decay", "textStagger.decay", "Decay", 0.0..=30.0, 0.02),
        ] {
            let Some(x) = b[key].as_f64() else { continue };
            let suffix = if key == "frequency" { format!(" {}", tr("per second")) } else { String::new() };
            if let Some(n) = number(app, ui, Num { auto, label: tr(label), value: x, range, speed, suffix }) {
                acts.push(cx.set(json!({"bounce": {key: n}, "merge": format!("{auto}.{anim}")})));
            }
        }
    });
    if st["progress"]["hasBounceSpeed"] == false {
        ui.label(
            RichText::new(tr("Progress comes to rest at its last keyframe, so there is no speed to bounce with. Make that keyframe linear to see the bounce."))
                .color(t.text_dim),
        );
    }
}

/// The start state: one row per animator property, and Add Start Setting.
fn start(app: &mut EffectcraftApp, ui: &mut egui::Ui, cx: &Cx<'_>, acts: &mut Acts) {
    let (t, anim, st) = (app.tokens, cx.anim, cx.st);
    // Animating out, the animator's values are where the text ends.
    let out = st["settings"]["animateOut"] == true;
    if out {
        section(ui, tr("End State"));
        ui.label(RichText::new(tr("Where each character, word or line ends; Progress 0 is the text at rest.")).color(t.text_dim));
    } else {
        section(ui, tr("Start State"));
        ui.label(RichText::new(tr("Where each character, word or line starts; Progress 100 is the text at rest.")).color(t.text_dim));
    }
    let rows: Vec<&Value> = st["start"].as_array().map(|a| a.iter().filter(|p| p["setting"] != true).collect()).unwrap_or_default();
    let mut axes = 0;
    egui::Grid::new(("textStagger.start", anim)).num_columns(3).spacing([8.0, 6.0]).show(ui, |ui| {
        for p in &rows {
            let (Some(m), Some(name)) = (p["property"].as_str(), p["name"].as_str()) else { continue };
            let auto = format!("textStagger.start.{m}");
            let merge = format!("{auto}.{anim}");
            ui.label(name);
            ui.horizontal(|ui| {
                if let Some(axis) = p["axis"].as_object() {
                    axes += 1;
                    // Shown as the axis value the text starts at; stored as an offset from the text's own.
                    let (base, delta) = (axis.get("base").and_then(Value::as_f64).unwrap_or(0.0), p["value"].as_f64().unwrap_or(0.0));
                    let (lo, hi) = (axis.get("min").and_then(Value::as_f64).unwrap_or(base), axis.get("max").and_then(Value::as_f64).unwrap_or(base));
                    let tag = axis.get("tag").and_then(Value::as_str).unwrap_or("");
                    let mut v = base + delta;
                    let r = ui.add(widgets::drag_value(egui::DragValue::new(&mut v).range(lo.min(hi)..=hi.max(lo)).speed(0.5)));
                    a11y::name(&r, name);
                    app.auto.add(&auto, r.rect, name);
                    if r.changed() && v != base + delta {
                        acts.push(cx.set(json!({"axes": {tag: v}, "merge": merge})));
                    }
                    end_merge(app, &r);
                    ui.label(RichText::new(tr("Not saved to .aep files")).color(t.text_dim).small());
                } else if p["property"].as_str().is_some_and(|m| m.ends_with("Color")) && p["value"].is_array() {
                    color(app, ui, Swatch { prop: m, auto: &auto, name, value: &p["value"], merge: &merge }, cx, acts);
                } else if let Some(x) = p["value"].as_f64() {
                    let mut v = x;
                    let r = ui.add(widgets::drag_value(egui::DragValue::new(&mut v).speed(0.5).max_decimals(2)));
                    a11y::name(&r, name);
                    app.auto.add(&auto, r.rect, name);
                    if r.changed() && v != x {
                        acts.push(cx.set(json!({"start": {m: v}, "merge": merge})));
                    }
                    end_merge(app, &r);
                } else if let Some(arr) = p["value"].as_array() {
                    let dims = p["dims"].as_u64().map_or(arr.len(), |d| d as usize).min(arr.len());
                    let parts: Vec<f64> = arr.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect();
                    for i in 0..dims {
                        let mut v = parts[i];
                        let r = ui.add(widgets::drag_value(egui::DragValue::new(&mut v).speed(0.5).max_decimals(2)));
                        let label = format!("{name} {}", ["X", "Y", "Z", "W"].get(i).copied().unwrap_or(""));
                        a11y::name(&r, &label);
                        app.auto.add(&format!("{auto}.{i}"), r.rect, &label);
                        if r.changed() && v != parts[i] {
                            let mut next = parts.clone();
                            next[i] = v;
                            acts.push(cx.set(json!({"start": {m: next}, "merge": merge})));
                        }
                        end_merge(app, &r);
                    }
                } else {
                    ui.label(RichText::new(p["value"].to_string()).color(t.text_dim));
                }
            });
            let label = tr_args("Remove {}", &[&name]);
            let r = ui.small_button("✕").on_hover_text(&label);
            a11y::button(&r, &label, true);
            app.auto.add(&format!("{auto}.remove"), r.rect, &label);
            if r.clicked() {
                acts.push(cx.set(json!({"removeStart": m})));
            }
            ui.end_row();
        }
    });
    if rows.is_empty() {
        let none =
            if out { tr("No end settings: the text does not move. Add one below.") } else { tr("No start settings: the text does not move. Add one below.") };
        ui.label(RichText::new(none).color(t.warning));
    }
    add_start(app, ui, cx, axes, acts);
}

/// A colour start setting.
struct Swatch<'a> {
    prop: &'a str,
    auto: &'a str,
    name: &'a str,
    value: &'a Value,
    merge: &'a str,
}

fn color(app: &mut EffectcraftApp, ui: &mut egui::Ui, sw: Swatch<'_>, cx: &Cx<'_>, acts: &mut Acts) {
    let Swatch { prop, auto, name, value, merge } = sw;
    let t = app.tokens;
    let c: Vec<f32> = value.as_array().map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0) as f32).collect()).unwrap_or_default();
    let mut rgb = [c.first().copied().unwrap_or(0.0), c.get(1).copied().unwrap_or(0.0), c.get(2).copied().unwrap_or(0.0)];
    let (rect, _) = ui.allocate_exact_size(egui::vec2(36.0, 18.0), egui::Sense::hover());
    let pop = egui::Id::unique(("textStagger.color", auto));
    let r = widgets::swatch(ui, rect, [rgb[0], rgb[1], rgb[2], 1.0], egui::Id::unique(("textStagger.swatch", auto)), &t);
    let hex =
        format!("#{:02X}{:02X}{:02X}", (rgb[0].clamp(0.0, 1.0) * 255.0) as u8, (rgb[1].clamp(0.0, 1.0) * 255.0) as u8, (rgb[2].clamp(0.0, 1.0) * 255.0) as u8);
    a11y::role_name(&r, Role::ColorWell, name);
    a11y::value(&r, &hex);
    app.auto.add(auto, rect, name);
    if r.clicked() {
        widgets::open_popup(ui, pop);
    }
    if widgets::color_popup(ui, pop, rect.left_bottom(), &mut rgb) {
        acts.push(cx.set(json!({"start": {prop: [rgb[0], rgb[1], rgb[2], 1.0]}, "merge": merge})));
    }
}

/// Add Start Setting: the animator properties not in the Stagger yet, and the font's variable axes.
fn add_start(app: &mut EffectcraftApp, ui: &mut egui::Ui, cx: &Cx<'_>, axes: usize, acts: &mut Acts) {
    let (layer, anim, st) = (cx.layer, cx.anim, cx.st);
    let have: Vec<&str> = st["start"].as_array().map(|a| a.iter().filter_map(|p| p["property"].as_str()).collect()).unwrap_or_default();
    let label = if cx.st["settings"]["animateOut"] == true { tr("Add End Setting") } else { tr("Add Start Setting") };
    let shown = tr("Choose a property");
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(label);
        let r = egui::ComboBox::from_id_salt(("textStagger.add", anim)).selected_text(shown).show_ui(ui, |ui| {
            for (k, l) in effectcraft_project::build::TEXT_ANIMATOR_KINDS.iter().filter(|(k, _)| !NOT_OFFERED.contains(k) && !have.contains(k)) {
                let r = ui.selectable_label(false, tr(l));
                app.auto.add(&format!("textStagger.add.{k}"), r.rect, tr(l));
                if r.clicked() {
                    acts.push(cx.set(json!({"start": {*k: null}})));
                }
            }
            // Read only while the list is open: it looks the font up.
            let fa = app.session.execute("text.animatorFontAxes", json!({"layer": layer})).ok();
            let list = fa.as_ref().and_then(|v| v["axes"].as_array()).cloned().unwrap_or_default();
            if !list.is_empty() {
                ui.separator();
            }
            for a in list {
                let (Some(tag), Some(name)) = (a["tag"].as_str().map(str::trim_end), a["name"].as_str()) else { continue };
                if have.iter().any(|h| h.strip_prefix(effectcraft_render::text::AXIS_PREFIX) == Some(tag)) {
                    continue;
                }
                let item = tr_args("{} (variable font axis)", &[&name]);
                let r = ui
                    .add_enabled(axes < MAX_AXES, egui::Button::selectable(false, item.as_str()))
                    .on_disabled_hover_text(tr_args("A Stagger starts at most {} variable font axes.", &[&MAX_AXES]));
                app.auto.add(&format!("textStagger.add.axis.{tag}"), r.rect, &item);
                if r.clicked() {
                    acts.push(cx.set(json!({"axes": {tag: null}})));
                }
            }
        });
        a11y::combo_box(&r.response, label, shown, true);
        app.auto.add("textStagger.add", r.response.rect, label);
    });
}

/// Presets: apply one to the selected text layers, and update the Staggers whose preset changed.
fn presets(app: &mut EffectcraftApp, ui: &mut egui::Ui, dir: Option<&str>, acts: &mut Acts) {
    let t = app.tokens;
    section(ui, tr("Presets"));
    let Some(dir) = dir else {
        ui.label(RichText::new(tr("Presets are kept in the Presets folder, which this version of EffectCraft does not have.")).color(t.text_dim));
        return;
    };
    let cache = app.ui.text_stagger.cache.clone().unwrap_or_default();
    let names: Vec<String> = cache.presets.iter().filter_map(|p| p["name"].as_str().map(str::to_string)).collect();
    let picked = app.ui.text_stagger.preset.clone().filter(|n| names.contains(n));
    ui.horizontal(|ui| {
        let label = tr("Preset");
        ui.label(label);
        let shown = match &picked {
            Some(n) => n.clone(),
            None if names.is_empty() => tr("No Stagger presets yet").to_string(),
            None => tr("Choose a preset").to_string(),
        };
        let r = egui::ComboBox::from_id_salt("textStagger.preset").selected_text(&shown).show_ui(ui, |ui| {
            for n in &names {
                let r = ui.selectable_label(picked.as_ref() == Some(n), n);
                app.auto.add(&format!("textStagger.preset.{n}"), r.rect, n);
                if r.clicked() {
                    app.ui.text_stagger.preset = Some(n.clone());
                }
            }
        });
        a11y::combo_box(&r.response, label, &shown, !names.is_empty());
        app.auto.add("textStagger.preset", r.response.rect, label);
        let label = tr("Apply to Selected Layers");
        let r = ui
            .add_enabled(picked.is_some(), egui::Button::new(label))
            .on_hover_text(tr("Add a Stagger that follows this preset to each selected text layer, starting now"));
        a11y::button(&r, label, picked.is_some());
        app.auto.add("textStagger.applyPreset", r.rect, label);
        if r.clicked()
            && let Some(path) = picked.as_ref().and_then(|n| cache.presets.iter().find(|p| p["name"] == n.as_str())).and_then(|p| p["path"].as_str())
        {
            acts.push(("layer.applyStaggerPreset", json!({"path": path})));
        }
    });
    if cache.out_of_date > 0 {
        ui.label(RichText::new(tr_args("Staggers in this project whose preset has changed: {}", &[&cache.out_of_date])).color(t.warning));
        let label = tr("Update All in Project");
        let r = ui.button(label).on_hover_text(tr("Make each of them again from its preset, keeping where it starts"));
        app.auto.add("textStagger.updateAll", r.rect, label);
        if r.clicked() {
            acts.push(("text.updateStaggers", json!({"dir": dir})));
        }
    }
    if !cache.missing.is_empty() {
        ui.label(RichText::new(tr_args("Not in the Presets folder: {}", &[&cache.missing.join(", ")])).color(t.text_dim));
    }
}

/// Which preset the Stagger follows, and whether that preset has changed since.
fn link(app: &mut EffectcraftApp, ui: &mut egui::Ui, cx: &Cx<'_>, dir: Option<&str>, acts: &mut Acts) {
    let t = app.tokens;
    let Some(name) = cx.st["preset"]["name"].as_str() else { return };
    let cache = app.ui.text_stagger.cache.clone().unwrap_or_default();
    let file = cache.presets.iter().find(|p| p["name"] == name);
    let changed = file.is_some_and(|p| p["revision"] != cx.st["preset"]["revision"]);
    ui.add_space(6.0);
    let (text, color) = match file {
        None => (tr_args("Follows the preset {}, which is not in the Presets folder.", &[&name]), t.text_dim),
        Some(_) if changed => (tr_args("Follows the preset {}, which has changed since.", &[&name]), t.warning),
        Some(_) => (tr_args("Follows the preset {}.", &[&name]), t.text_dim),
    };
    ui.label(RichText::new(text).color(color));
    ui.horizontal(|ui| {
        if changed && let Some(dir) = dir {
            let label = tr("Update from Preset");
            let r = ui.button(label);
            app.auto.add("textStagger.update", r.rect, label);
            if r.clicked() {
                acts.push(("text.updateStaggers", json!({"dir": dir, "scope": "layer", "layer": cx.layer, "animator": cx.anim})));
            }
        }
        let label = tr("Unlink");
        let r = ui.button(label).on_hover_text(tr("Stop following the preset; this Stagger stays as it is"));
        app.auto.add("textStagger.unlink", r.rect, label);
        if r.clicked() {
            acts.push(cx.set(json!({"unlink": true})));
        }
    });
}

/// Save Preset, Set as Default and Reset Default.
fn save(app: &mut EffectcraftApp, ui: &mut egui::Ui, cx: &Cx<'_>, dir: Option<&str>, acts: &mut Acts) {
    section(ui, tr("Save"));
    let cache = app.ui.text_stagger.cache.clone().unwrap_or_default();
    if let Some(dir) = dir {
        // Empty: the preset the Stagger follows, else the Stagger's name.
        let fallback = cx.st["preset"]["name"].as_str().or(cx.st["name"].as_str()).unwrap_or("").to_string();
        ui.horizontal(|ui| {
            let label = tr("Preset Name");
            ui.label(label);
            let r = ui.add(egui::TextEdit::singleline(&mut app.ui.text_stagger.preset_name).hint_text(&fallback).desired_width(160.0));
            a11y::text_input(&r, label, &app.ui.text_stagger.preset_name);
            app.auto.add("textStagger.presetName", r.rect, label);
            let typed = app.ui.text_stagger.preset_name.trim().to_string();
            let name = if typed.is_empty() { fallback.clone() } else { typed };
            let exists = cache.presets.iter().any(|p| p["name"] == name.as_str());
            let (label, tip) = if exists {
                (tr("Replace Preset"), tr("Save over the preset of this name; Staggers that follow it can then be updated"))
            } else {
                (tr("Save Preset"), tr("Save this Stagger as a preset in the Presets folder; it then follows the preset"))
            };
            let r = ui.add_enabled(!name.is_empty(), egui::Button::new(label)).on_hover_text(tip);
            a11y::button(&r, label, !name.is_empty());
            app.auto.add("textStagger.savePreset", r.rect, label);
            if r.clicked() {
                acts.push(("text.saveStaggerPreset", json!({"dir": dir, "name": name, "layer": cx.layer, "animator": cx.anim})));
                app.ui.text_stagger.preset_name.clear();
            }
        });
    }
    ui.horizontal(|ui| {
        let label = tr("Set as Default");
        let r = ui.button(label).on_hover_text(tr("New Staggers start like this one"));
        app.auto.add("textStagger.setDefault", r.rect, label);
        if r.clicked() {
            acts.push(("text.setStaggerDefault", json!({"layer": cx.layer, "animator": cx.anim})));
        }
        let label = tr("Reset Default");
        let enabled = !cache.builtin_default;
        let r = ui.add_enabled(enabled, egui::Button::new(label)).on_hover_text(tr("New Staggers start from the built-in Stagger"));
        a11y::button(&r, label, enabled);
        app.auto.add("textStagger.resetDefault", r.rect, label);
        if r.clicked() {
            acts.push(("text.resetStaggerDefault", json!({})));
        }
    });
}
