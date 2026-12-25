//! The captions panel and the titles panel, with real clicks and keys, and pictures of them.
use egui::{Key, Modifiers, vec2};
use q_edit::panels::Panel;
use q_edit::testing::{self, Stage};

fn texts(s: &mut Stage) -> Vec<String> {
    let seq = s.app().ed.project().seq();
    let mut all: Vec<_> = seq.clips().filter(|(_, c)| c.is_caption()).map(|(_, c)| c).collect();
    all.sort_by_key(|c| c.start);
    all.iter().map(|c| c.text().unwrap().text.clone()).collect()
}

fn stage(size: (f32, f32), scale: f32) -> Stage {
    let mut s = Stage::sized(vec2(size.0, size.1), scale, |app| {
        app.set_project(testing::sample(), None);
        app.dock.show_workspace("Captions");
        app.dock.show_panel(Panel::Captions);
    });
    s.run();
    s
}

#[test]
fn typing_in_the_list() {
    let mut s = stage((1500.0, 900.0), 1.0);
    let second = "Caption 2: We woke before sunrise";
    s.click(second);
    assert_eq!(s.app().playhead.secs().round(), 4.0);
    s.key(Modifiers::NONE, Key::F2);
    s.run();
    s.type_text(" today");
    s.run();
    assert_eq!(texts(&mut s)[1], "We woke before sunrise today");
    // Enter goes on to the next one, Backspace at its start joins it to this one
    s.key(Modifiers::NONE, Key::Enter);
    s.run();
    s.key(Modifiers::NONE, Key::Home);
    s.run();
    s.key(Modifiers::NONE, Key::Backspace);
    s.run();
    assert_eq!(texts(&mut s)[1], "We woke before sunrise today and watched the mountains turn gold.");
    s.key(Modifiers::COMMAND, Key::Enter);
    s.run();
    assert_eq!(texts(&mut s)[2], "and watched the mountains turn gold.");
    s.app().run("undo");
    s.app().run("undo");
    s.app().run("undo");
    assert_eq!(texts(&mut s)[1], "We woke before sunrise");
}

#[test]
fn a_new_title_takes_the_typing() {
    let mut s = stage((1500.0, 900.0), 1.0);
    s.app().seek(qedit_core::Time::from_secs(20.0));
    s.key(Modifiers::NONE, Key::T);
    s.run();
    s.run();
    s.type_text("Hello");
    s.run();
    let app = s.app();
    let clip = app.sel.lead(app.ed.project()).unwrap();
    assert_eq!(clip.text().unwrap().text, "Hello");
}

#[test]
#[ignore]
fn pictures() {
    for (name, scale) in [("captions_1x", 1.0), ("captions_15x", 1.5)] {
        let mut s = stage((1500.0, 900.0), scale);
        s.click("Caption 2: We woke before sunrise");
        s.run();
        s.picture(name);
    }
    let mut s = stage((1500.0, 900.0), 1.0);
    s.app().dock.show_panel(Panel::Titles);
    s.app().seek(qedit_core::Time::from_secs(20.0));
    s.run();
    s.picture("titles_panel");
    s.app().run("title-add");
    s.run();
    s.run();
    s.picture("inspector_text");
    s.app().run("captions-create");
    s.run();
    s.run();
    s.picture("auto_dialog");
}
