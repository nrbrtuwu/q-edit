//! The window as people use it: menus, dialogs, keys, panels, drops. Without a screen or graphics card.
use egui::{DragAndDrop, Event, Key, Modifiers, PointerButton, pos2, vec2};
use egui_kittest::kittest::Queryable;
use q_edit::drag::Drag;
use q_edit::settings::Variant;
use q_edit::{Panel, commands, dock, testing, testing::Stage};
use qedit_core::Time;

fn stage() -> Stage {
    Stage::new(|app| app.set_project(testing::sample(), None))
}

#[test]
fn all_workspaces_menus_and_dialogs_open() {
    let mut s = stage();
    for name in dock::workspaces(s.app()) {
        // "Captions" is also a menu and a panel: the workspace's button is the rightmost one at the top
        let at = {
            let nodes = s.harness().query_all_by_label(&name);
            let top = nodes.map(|n| n.rect()).filter(|r| r.top() < 36.0);
            top.max_by(|a, b| a.left().total_cmp(&b.left())).expect("a button for the workspace").center()
        };
        s.hover(at.x, at.y);
        s.button((at.x, at.y), true);
        s.button((at.x, at.y), false);
        s.run();
        assert_eq!(s.app().dock.workspace(), name);
        assert!(s.app().dock.is_visible(Panel::Timeline) || name == "Export");
    }
    s.app().dock.show_workspace("Edit");
    s.run();
    for (menu, item) in
        [("File", "Save"), ("Playback", "Play backwards"), ("View", "Maximize panel"), ("Help", "Shortcuts")]
    {
        s.click(menu);
        assert!(s.has(item), "{menu} shows {item}");
        s.key(Modifiers::NONE, Key::Escape);
        assert!(!s.has(item), "Esc closes {menu}");
    }
    for (id, title) in [
        ("shortcuts", "Shortcuts"),
        ("about", "About q-edit"),
        ("new", "New project"),
        ("project-settings", "Project settings"),
        ("go-time", "Go to time"),
        ("workspace-save", "Save workspace"),
        ("search", ""),
    ] {
        assert!(s.app().run(id), "{id}");
        s.run();
        assert!(s.app().dialogs.any(), "{title}");
        s.key(Modifiers::NONE, Key::Escape);
        assert!(!s.app().dialogs.any(), "Esc closes {title}");
    }
}

#[test]
fn every_panel_can_be_opened_closed_and_maximised() {
    let mut s = stage();
    for p in Panel::ALL {
        s.app().dock.show_panel(*p);
        s.run();
        assert!(s.app().dock.is_visible(*p), "{p:?}");
        s.key(Modifiers::NONE, Key::Backtick);
        assert_eq!(s.app().dock.maximized(), Some(*p));
        s.key(Modifiers::NONE, Key::Backtick);
        assert_eq!(s.app().dock.maximized(), None);
        s.app().dock.close_panel(*p);
        s.run();
        assert!(!s.app().dock.is_open(*p), "{p:?}");
    }
    s.click("Reset workspace");
    assert!(s.app().dock.is_visible(Panel::Viewer));
}

#[test]
fn a_tab_can_be_dragged_to_another_place() {
    let mut s = stage();
    let (tab, there) = (s.find("Titles"), s.find("Inspector"));
    s.drag(tab, (there.0 + 40.0, there.1));
    assert!(s.app().dock.is_open(Panel::Titles));
    assert!(s.find("Titles").0 > 1200.0, "{:?}", s.find("Titles"));
    assert!(!s.app().memory.layouts.is_empty(), "the change is kept");
    s.app().run("workspace-reset");
    s.run();
    assert_eq!(s.find("Titles"), tab);
}

#[test]
fn keys_do_what_they_should() {
    let mut s = stage();
    let none = Modifiers::NONE;
    s.app().ed.edit("Rename", |p| p.seq_mut().name = "One".into());
    s.key(Modifiers::COMMAND, Key::Z);
    assert_eq!(s.app().ed.steps().1, 0);
    s.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
    assert_eq!(s.app().ed.steps().1, 1);
    s.key(none, Key::ArrowRight);
    assert_eq!(s.app().playhead, Time::SECOND);
    s.key(none, Key::Space);
    assert!(s.app().transport.playing());
    s.key(none, Key::K);
    assert!(!s.app().transport.playing());
    // while a dialog is open they belong to it
    let at = s.app().playhead;
    s.key(Modifiers::COMMAND, Key::K);
    s.type_text("go to end");
    s.key(none, Key::ArrowRight);
    assert_eq!(s.app().playhead, at);
    s.key(none, Key::Enter);
    assert!(!s.app().dialogs.any());
    assert_eq!(s.app().playhead, Time::from_secs(30.0));
    // own keys count at once
    s.app().settings.shortcuts.insert("play".into(), vec!["P".into()]);
    s.run();
    s.key(none, Key::Space);
    assert!(!s.app().transport.playing());
    assert_eq!(s.app().keys.label("play"), "P");
}

#[test]
fn files_from_explorer_reach_the_program() {
    let mut s = stage();
    let ctx = s.app().ctx.clone();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("new.png");
    image::RgbImage::new(16, 16).save(&file).unwrap();
    DragAndDrop::set_payload(&ctx, Drag::Files(vec![file.clone()]));
    s.hover(800.0, 300.0);
    let (pos, button, modifiers) = (pos2(800.0, 300.0), PointerButton::Primary, Modifiers::NONE);
    s.harness().event(Event::PointerButton { pos, button, pressed: false, modifiers });
    s.run();
    assert!(!DragAndDrop::has_any_payload(&ctx));
    // the media panel takes it and imports it in the background
    for _ in 0..300 {
        s.run();
        if s.app().ed.project().media.iter().any(|m| m.path == file) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("the file was not imported");
}

#[test]
fn a_new_project_starts_from_the_start_screen() {
    let mut s = Stage::new(|_| {});
    s.click("Tall");
    s.click("Create project");
    let p = s.app().ed.project().clone();
    assert_eq!((p.seq().width, p.seq().height), (1080, 1920));
    assert!(s.app().dock.is_visible(Panel::Timeline));
    // nothing to lose: closing asks nothing, but after a change it does
    assert!(!s.app().asks_before_leaving());
    s.app().ed.edit("Rename", |p| p.seq_mut().name = "One".into());
    s.app().run("close");
    s.run();
    assert!(s.app().dialogs.any());
    s.click("Don't save");
    assert!(s.has("Create project"));
}

#[test]
fn themes_and_scale_change_at_once() {
    let mut s = stage();
    for (theme, _) in Variant::ALL {
        s.app().settings.look.theme = *theme;
        s.app().settings.look.scale = 1.25;
        s.run();
        let ctx = s.app().ctx.clone();
        let t = q_edit::theme::of(&ctx);
        assert_eq!(*t, q_edit::theme::Theme::new(&s.app().settings.look));
        assert_eq!(ctx.zoom_factor(), 1.25);
    }
    assert!(commands::get("play").is_some());
}

#[test]
fn a_click_beside_the_search_closes_it_but_no_settings() {
    let mut s = stage();
    s.app().run("search");
    s.run();
    let click = |s: &mut Stage| {
        s.hover(40.0, 700.0);
        s.button((40.0, 700.0), true);
        s.button((40.0, 700.0), false);
        s.run();
    };
    click(&mut s);
    assert!(!s.app().dialogs.any(), "closed");
    s.app().run("project-settings");
    s.run();
    click(&mut s);
    assert!(s.app().dialogs.any(), "still there");
}

#[test]
fn tabs_without_room_become_icons_and_the_old_name_of_a_workspace_works() {
    let mut s = Stage::sized(vec2(1280.0, 720.0), 1.0, |app| app.set_project(testing::sample(), None));
    s.app().dock.show_workspace("Color");
    s.run();
    assert_eq!(s.app().dock.workspace(), "Colour");
    let (history, inspector) = (s.find("History"), s.find("Inspector"));
    assert!(history.0 - inspector.0 < 200.0, "all four are there: {history:?}");
    s.click("History");
    assert!(s.app().dock.is_visible(Panel::History));
}
