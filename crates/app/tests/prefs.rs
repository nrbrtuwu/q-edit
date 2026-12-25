//! Preferences, shortcuts, the search and the markers, driven with real input.
use egui::{Key, Modifiers, vec2};
use q_edit::settings::StartWith;
use q_edit::testing::{Stage, sample};
use qedit_core::{Time, edit};

fn stage(scale: f32) -> Stage {
    Stage::sized(vec2(1440.0, 860.0), scale, |app| {
        app.set_project(sample(), None);
    })
}

#[test]
fn a_setting_is_found_changed_and_reset() {
    let mut s = stage(1.0);
    s.key(Modifiers::CTRL, Key::Comma);
    assert!(s.has("Autosave the project file"));
    s.picture("preferences");
    s.click("Autosave the project file");
    s.run();
    assert!(s.app().settings.general.save_automatically);
    s.click("Reset Autosave the project file");
    s.run();
    assert!(!s.app().settings.general.save_automatically);
    assert_eq!(s.app().settings.general.start, StartWith::Screen);
    s.click("Look");
    s.run();
    s.picture("preferences-look");
}

#[test]
fn the_search_opens_a_setting() {
    let mut s = stage(1.5);
    s.key(Modifiers::CTRL, Key::K);
    s.type_text("wheel speed");
    s.run();
    s.picture("search");
    s.key(Modifiers::NONE, Key::Enter);
    s.run();
    assert!(s.has("Wheel speed"));
    s.picture("preferences-jump");
}

#[test]
fn a_shortcut_is_changed_by_pressing() {
    let mut s = stage(1.0);
    s.key(Modifiers::NONE, Key::F1);
    s.picture("shortcuts");
    s.click("Add a key for New project");
    s.run();
    s.key(Modifiers::ALT, Key::N);
    s.run();
    assert!(s.app().keys.all_of("new").contains(&"Alt+N".to_string()));
    s.click("Keyboard");
    s.run();
    s.picture("shortcuts-keyboard");
}

#[test]
fn markers_and_history_and_help() {
    let mut s = stage(1.0);
    s.app().ed.edit("Add marker", |p| {
        edit::add_marker(p, Time::from_secs(1.0), "Intro");
        let id = edit::add_marker(p, Time::from_secs(4.0), "The cut");
        edit::change_marker(p, id, |m| m.dur = Time::from_secs(2.0));
        p.seq().markers[0].id
    });
    let first = s.app().ed.project().seq().markers[0].id;
    s.app().sel.marker = Some(first);
    s.app().run("snapshot-take");
    s.app().run("panel-markers");
    s.run();
    s.picture("markers");
    s.app().run("panel-history");
    s.run();
    s.picture("history");
    s.app().run("about");
    s.run();
    s.picture("about");
    s.key(Modifiers::NONE, Key::Escape);
    s.app().run("tour");
    s.run();
    s.picture("tour");
    s.click("Next");
    s.run();
    assert!(s.app().memory.toured);
}
