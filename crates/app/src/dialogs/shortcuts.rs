//! The shortcuts: a searchable list where keys are changed by pressing them, sets like in other editors, and a picture
//! of the keyboard.
use crate::App;
use crate::commands::{self, Chord, Cmd};
use crate::icons::Icon;
use crate::overlay::{Dialog, buttons};
use crate::theme::{self, theme};
use crate::widgets::{self as w, Btn, IconBtn};
use egui::{Align, Color32, Event, Key, Rect, ScrollArea, Sense, Ui, pos2, vec2};
use std::borrow::Cow;
use std::collections::BTreeMap;

/// Sets of keys: what differs from q-edit's own, as (command, keys separated by spaces).
const PRESETS: &[(&str, &[(&str, &str)])] = &[
    ("q-edit", &[]),
    (
        "Premiere Pro",
        &[
            ("split", "Ctrl+K"),
            ("split-all", "Ctrl+Shift+K"),
            ("search", "Ctrl+Shift+P"),
            ("trim-start", "Q"),
            ("trim-end", "W"),
            ("ripple-delete", "Shift+Del"),
            ("link", "Ctrl+L"),
            ("loop", "Ctrl+Shift+L"),
            ("speed", "Ctrl+R"),
            ("transition-add", "Ctrl+D"),
            ("duplicate", "Ctrl+Shift+Slash"),
            ("zoom-in", "Plus"),
            ("zoom-out", "Minus"),
            ("zoom-fit", "\\"),
            ("snap", "S"),
            ("mark-clip", "X"),
            ("frame-back", "Left"),
            ("frame-forward", "Right"),
            ("seconds-back", "Shift+Left"),
            ("seconds-forward", "Shift+Right"),
            ("second-back", ""),
            ("second-forward", ""),
            ("previous-cut", "Up"),
            ("next-cut", "Down"),
            ("export", "Ctrl+M"),
            ("lift", ";"),
            ("extract", "Quote"),
        ],
    ),
    (
        "DaVinci Resolve",
        &[
            ("split", "Ctrl+B Ctrl+\\"),
            ("split-all", "Ctrl+Shift+B"),
            ("ripple-delete", "Shift+Del Shift+Backspace"),
            ("trim-start", "Shift+OpenBracket"),
            ("trim-end", "Shift+CloseBracket"),
            ("snap", "N"),
            ("linked-selection", "Ctrl+Shift+L"),
            ("clip-on", "D"),
            ("speed", "R"),
            ("transition-add", "Ctrl+T"),
            ("zoom-fit", "Shift+Z"),
            ("frame-back", "Left"),
            ("frame-forward", "Right"),
            ("seconds-back", ""),
            ("seconds-forward", ""),
            ("second-back", "Shift+Left"),
            ("second-forward", "Shift+Right"),
            ("previous-cut", "Up"),
            ("next-cut", "Down"),
            ("loop", "Ctrl+Slash"),
        ],
    ),
    (
        "Final Cut style",
        &[
            ("split", "Ctrl+B"),
            ("split-all", "Ctrl+Shift+B"),
            ("trim-start", "Alt+OpenBracket"),
            ("trim-end", "Alt+CloseBracket"),
            ("snap", "N"),
            ("clip-on", "V"),
            ("speed", "Ctrl+R"),
            ("transition-add", "Ctrl+T"),
            ("zoom-fit", "Shift+Z"),
            ("marker-add", "M"),
            ("frame-back", "Left"),
            ("frame-forward", "Right"),
            ("seconds-back", ""),
            ("seconds-forward", ""),
            ("second-back", "Shift+Left"),
            ("second-forward", "Shift+Right"),
            ("previous-cut", "Up"),
            ("next-cut", "Down"),
            ("export", "Ctrl+E"),
            ("mark-clip", "X"),
        ],
    ),
];

/// The changes of a preset, ready for `settings.shortcuts`. A key that the preset gives away is taken from the command
/// that had it.
pub fn preset(n: usize) -> BTreeMap<String, Vec<String>> {
    let chords = |keys: &str| {
        keys.split_whitespace().filter_map(Chord::parse).map(|c| c.to_string()).collect::<Vec<_>>()
    };
    PRESETS[n]
        .1
        .iter()
        .filter(|(id, _)| commands::get(id).is_some())
        .map(|(id, k)| (id.to_string(), chords(k)))
        .collect()
}

/// Gives `chord` to the command and takes it from whoever had it; returns that one.
pub fn assign(app: &mut App, id: &str, chord: Chord) -> Option<&'static Cmd> {
    let text = chord.to_string();
    let old = app.keys.find(chord).filter(|c| c.id != id);
    if let Some(o) = old {
        let rest = app.keys.all_of(o.id).iter().filter(|k| **k != text).cloned().collect();
        app.settings.shortcuts.insert(o.id.into(), rest);
    }
    let mut keys = app.keys.all_of(id).to_vec();
    if !keys.contains(&text) {
        keys.push(text);
    }
    app.settings.shortcuts.insert(id.into(), keys);
    app.keys = commands::Keymap::new(&app.settings.shortcuts);
    old
}

/// Every command with keys as plain text, by menu.
pub fn as_text(app: &App) -> String {
    let mut out = String::from("q-edit shortcuts\r\n");
    for menu in commands::MENUS.iter().copied().chain([""]) {
        let lines: Vec<String> = sorted(menu)
            .filter(|c| !app.keys.label(c.id).is_empty())
            .map(|c| format!("  {:<22}{}", app.keys.all_of(c.id).join("  "), c.name.trim_end_matches('…')))
            .collect();
        if !lines.is_empty() {
            let title = if menu.is_empty() { "Other" } else { menu };
            out += &format!("\r\n{title}\r\n{}\r\n", lines.join("\r\n"));
        }
    }
    out
}

fn sorted(menu: &str) -> impl Iterator<Item = &'static Cmd> {
    let mut all: Vec<&Cmd> =
        commands::all().iter().copied().filter(|c| c.menu.split('/').next() == Some(menu)).collect();
    all.sort_by_key(|c| c.at);
    all.into_iter()
}

#[derive(Default)]
pub struct Shortcuts {
    filter: String,
    keyboard: bool,
    /// Only the command that has this key.
    by_key: Option<Chord>,
    /// Waiting for a key: for this command, or to search for it.
    listening: Option<Listen>,
    /// What the last change took away.
    note: String,
    mods: (bool, bool, bool),
}

#[derive(Clone, Copy, PartialEq)]
enum Listen {
    For(&'static str),
    Search,
}

/// The key that was pressed this frame, taken out of the input so that nothing else reacts to it.
fn pressed(ui: &Ui) -> Option<Chord> {
    ui.input_mut(|i| {
        let mods = i.modifiers;
        let mut found = None;
        i.events.retain(|e| {
            let chord = match e {
                Event::Key { key, pressed: true, modifiers, .. } => Chord::new(*key, *modifiers),
                Event::Copy => Chord::new(Key::C, mods | egui::Modifiers::CTRL),
                Event::Cut => Chord::new(Key::X, mods | egui::Modifiers::CTRL),
                Event::Paste(_) => Chord::new(Key::V, mods | egui::Modifiers::CTRL),
                Event::Text(_) => return false,
                _ => return true,
            };
            found = Some(chord);
            false
        });
        found
    })
}

/// The words of a text in lines of this width; the last of `most` lines has all that is left.
fn lines(ui: &Ui, text: &str, width: f32, most: usize) -> Vec<String> {
    let mut lines: Vec<String> = vec![];
    for word in text.split(' ') {
        let last = lines.len() >= most;
        if let Some(line) = lines.last_mut() {
            let longer = format!("{line} {word}");
            if last || w::text_width(ui.painter(), &longer, theme::small()) <= width {
                *line = longer;
                continue;
            }
        }
        lines.push(word.to_owned());
    }
    lines
}

impl Dialog for Shortcuts {
    fn title(&self) -> Cow<'static, str> {
        "Shortcuts".into()
    }
    fn width(&self) -> f32 {
        if self.keyboard { 1080.0 } else { 860.0 }
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        let t = theme(ui);
        if let Some(listen) = self.listening
            && let Some(chord) = pressed(ui)
        {
            self.listening = None;
            if chord.key != Key::Escape || chord.ctrl || chord.shift || chord.alt {
                match listen {
                    Listen::Search => self.by_key = Some(chord),
                    Listen::For(id) => {
                        self.note = match assign(app, id, chord) {
                            Some(old) => {
                                format!("{chord} was taken from \"{}\".", old.name.trim_end_matches('…'))
                            }
                            None => String::new(),
                        }
                    }
                }
            }
        }
        ui.horizontal(|ui| {
            w::segmented(ui, &mut self.keyboard, &[(false, "List"), (true, "Keyboard")]);
            ui.add_space(8.0);
            let now = (0..PRESETS.len()).find(|n| preset(*n) == app.settings.shortcuts);
            let current = now.map_or("Your own", |n| PRESETS[n].0);
            let combo = w::Combo::new(current).name("Preset").width(160.0);
            if let Some(n) = combo.show(ui, now, PRESETS.len(), |n| PRESETS[n].0.into()) {
                app.settings.shortcuts = preset(n);
                self.note.clear();
            }
            if !self.keyboard {
                ui.add_space(8.0);
                let r = w::text_field_sized(ui, &mut self.filter, "Search by name", 200.0);
                if r.changed() {
                    self.by_key = None;
                }
                let label = match (self.listening, self.by_key) {
                    (Some(Listen::Search), _) => "Press keys…".to_owned(),
                    (_, Some(c)) => format!("{c}  (clear)"),
                    _ => "Search by key".to_owned(),
                };
                if Btn::new(&label).show(ui).clicked() {
                    match self.by_key.take() {
                        Some(_) => {}
                        None => self.listening = Some(Listen::Search),
                    }
                }
            }
        });
        ui.add_space(4.0);
        let height = (ui.ctx().content_rect().height() - 230.0).clamp(150.0, 520.0);
        if self.keyboard {
            self.picture(app, ui, height);
        } else {
            self.list(app, ui, height);
        }
        ui.add_space(4.0);
        let hint = match self.listening {
            Some(Listen::For(_)) => "Press the new keys, or Esc to leave it as it is.",
            _ => self.note.as_str(),
        };
        ui.add_sized(
            vec2(ui.available_width(), 16.0),
            egui::Label::new(egui::RichText::new(hint).color(t.warn)),
        );
        match buttons(ui, "Close", self.listening.is_none(), &["Copy as text", "Save as text…", "Reset all"])
        {
            Some(0) => return false,
            Some(1) => {
                ui.ctx().copy_text(as_text(app));
                app.toasts.good("Shortcuts copied");
            }
            Some(2) => {
                let kinds: &[(&str, &[&str])] = &[("Text", &["txt"])];
                app.ask_save("settings", "Save the shortcuts", kinds, "q-edit shortcuts.txt", |app, f| {
                    match qedit_core::paths::write_file(&f, as_text(app).as_bytes()) {
                        Ok(()) => app.toasts.good("Saved"),
                        Err(e) => {
                            log::error!("saving shortcuts: {e}");
                            app.toasts.error("The file couldn't be written. Try another folder.");
                        }
                    }
                });
            }
            Some(3) => {
                app.settings.shortcuts.clear();
                self.note.clear();
            }
            _ => {}
        }
        true
    }
}

impl Shortcuts {
    fn list(&mut self, app: &mut App, ui: &mut Ui, height: f32) {
        let t = theme(ui);
        let needle = self.filter.to_lowercase();
        // a menu's title, then its commands
        let mut rows: Vec<Result<&'static Cmd, &str>> = vec![];
        for menu in commands::MENUS.iter().copied().chain([""]) {
            let found: Vec<_> = sorted(menu)
                .filter(|c| match self.by_key {
                    Some(k) => app.keys.find(k).is_some_and(|f| f.id == c.id),
                    None => {
                        let keys = app.keys.all_of(c.id).join(" ");
                        format!("{} {} {keys}", c.menu, c.name).to_lowercase().contains(&needle)
                    }
                })
                .collect();
            if !found.is_empty() {
                rows.push(Err(if menu.is_empty() { "Other" } else { menu }));
                rows.extend(found.into_iter().map(Ok));
            }
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let row = t.row + 2.0;
        ScrollArea::vertical()
            .max_height(height)
            .min_scrolled_height(height)
            .auto_shrink([false, false])
            .show_rows(ui, row, rows.len(), |ui, shown| {
                if rows.is_empty() {
                    w::empty(ui, Icon::Keyboard, "Nothing found", "No command matches that.", None);
                }
                for line in &rows[shown] {
                    let (rect, r) =
                        ui.allocate_exact_size(vec2(ui.available_width() - 8.0, row), Sense::hover());
                    let c = match line {
                        Err(title) => {
                            w::text_in(ui.painter(), rect, *title, theme::bold(12.5), t.text, Align::Min);
                            continue;
                        }
                        Ok(c) => *c,
                    };
                    if r.contains_pointer() {
                        ui.painter().rect_filled(rect, theme::RADIUS, t.hover.gamma_multiply(0.6));
                    }
                    let (keys, name) = w::cut_right(rect.shrink2(vec2(8.0, 0.0)), 420.0);
                    let title = c.name.trim_end_matches('…');
                    w::text_in(ui.painter(), name, title, theme::body(), t.dim, Align::Min);
                    let mut change = None;
                    w::at(ui, keys, |ui| {
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let changed = app.settings.shortcuts.contains_key(c.id);
                            let name = format!("Reset {title}");
                            let reset = IconBtn::new(Icon::Reset, &name).small().enabled(changed);
                            if reset.show(ui).clicked() {
                                change = Some(None);
                            }
                            let name = format!("Add a key for {title}");
                            let add = IconBtn::new(Icon::Plus, &name).small();
                            if add.on(self.listening == Some(Listen::For(c.id))).show(ui).clicked() {
                                self.listening = Some(Listen::For(c.id));
                            }
                            for k in app.keys.all_of(c.id).iter().rev() {
                                let b = Btn::new(k).small().help("Click to take this key away.");
                                if b.show(ui).clicked() {
                                    let rest =
                                        app.keys.all_of(c.id).iter().filter(|x| *x != k).cloned().collect();
                                    change = Some(Some(rest));
                                }
                            }
                        });
                    });
                    match change {
                        Some(Some(keys)) => drop(app.settings.shortcuts.insert(c.id.into(), keys)),
                        Some(None) => drop(app.settings.shortcuts.remove(c.id)),
                        None => {}
                    }
                }
            });
    }

    /// The keyboard with the keys that do something in the colour of their menu.
    fn picture(&mut self, app: &mut App, ui: &mut Ui, height: f32) {
        let t = theme(ui);
        ui.horizontal(|ui| {
            w::check(ui, &mut self.mods.0, "Ctrl");
            w::check(ui, &mut self.mods.1, "Shift");
            w::check(ui, &mut self.mods.2, "Alt");
        });
        ui.add_space(6.0);
        // the keys of a row with their widths in units; "" leaves a gap
        const ROWS: &[&str] = &[
            "Esc . F1 F2 F3 F4 F5 F6 F7 F8 F9 F10 F11 F12",
            "Backtick 1 2 3 4 5 6 7 8 9 0 Minus Plus Backspace:2 . Ins Home PgUp",
            "Tab:1.5 Q W E R T Y U I O P OpenBracket CloseBracket \\:1.5 . Del End PgDn",
            ".:1.75 A S D F G H J K L ; Quote Enter:2.25",
            ".:2.25 Z X C V B N M Comma Period Slash .:2.75 . . Up",
            ".:3.75 Space:6.25 .:5 . Left Down Right",
        ];
        let width = ui.available_width();
        let unit = width / 18.5;
        let (area, _) = ui.allocate_exact_size(vec2(width, (height - 40.0).min(unit * 8.4)), Sense::hover());
        let tall = area.height() / ROWS.len() as f32;
        let colors = [
            t.clip.video,
            t.clip.image,
            t.clip.sound,
            t.clip.text,
            t.clip.hide,
            t.clip.sequence,
            t.clip.adjustment,
        ];
        for (row, keys) in ROWS.iter().enumerate() {
            let mut x = area.left();
            for (n, key) in keys.split(' ').enumerate() {
                let (name, units) =
                    key.split_once(':').map_or((key, 1.0), |(k, u)| (k, u.parse().unwrap_or(1.0)));
                let wide = unit * units * if name == "." && units == 1.0 { 0.25 } else { 1.0 };
                let rect = Rect::from_min_size(pos2(x, area.top() + tall * row as f32), vec2(wide, tall))
                    .shrink(2.0);
                x += wide;
                if name == "." {
                    continue;
                }
                let chord = Chord::parse(name).map(|c| Chord {
                    ctrl: self.mods.0,
                    shift: self.mods.1,
                    alt: self.mods.2,
                    ..c
                });
                let cmd = chord.and_then(|c| app.keys.find(c));
                let fill: Color32 = cmd.map_or(t.control, |c| {
                    let menu = c.menu.split('/').next().unwrap_or("");
                    let at = commands::MENUS.iter().position(|m| *m == menu).unwrap_or(6);
                    colors[at % colors.len()]
                });
                let r = ui.interact(rect, ui.scope_id().with((row, n)), Sense::hover());
                ui.painter().rect_filled(rect, theme::RADIUS, fill);
                let short = match name {
                    "Backtick" => "`",
                    "Minus" => "-",
                    "Plus" => "+",
                    "OpenBracket" => "[",
                    "CloseBracket" => "]",
                    "Quote" => "'",
                    "Comma" => ",",
                    "Period" => ".",
                    "Slash" => "/",
                    "Backspace" => "Bksp",
                    other => other,
                };
                let inner = rect.shrink2(vec2(4.0, 3.0));
                let (top, rest) = w::cut_top(inner, 14.0);
                w::text_in(
                    ui.painter(),
                    top,
                    short,
                    theme::small(),
                    if cmd.is_some() { t.on_accent } else { t.dim },
                    Align::Min,
                );
                if let Some(c) = cmd {
                    let title = c.name.trim_end_matches('…');
                    // as many lines as the key has room for, broken between words only
                    let most = ((rest.height() / 13.0) as usize).max(1);
                    for (i, line) in lines(ui, title, rest.width(), most).into_iter().enumerate() {
                        let place = Rect::from_min_size(
                            rest.min + vec2(0.0, i as f32 * 13.0),
                            vec2(rest.width() + 2.0, 13.0),
                        );
                        w::text_in(ui.painter(), place, line, theme::small(), t.on_accent, Align::Min);
                    }
                    r.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{short}: {title}"))
                    });
                    w::tip(r, title, app.keys.label(c.id), c.help);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    #[test]
    fn presets_name_real_commands_and_no_key_twice() {
        for (n, (name, list)) in PRESETS.iter().enumerate() {
            let mut used = std::collections::HashMap::new();
            for (id, keys) in *list {
                assert!(commands::get(id).is_some(), "{name}: there is no command {id}");
                for k in keys.split_whitespace() {
                    assert!(Chord::parse(k).is_some(), "{name}: no key {k}");
                    assert_eq!(used.insert(k, *id), None, "{name}: {k} twice");
                }
            }
            let map = commands::Keymap::new(&preset(n));
            for (id, keys) in preset(n) {
                assert_eq!(map.all_of(&id), keys, "{name}: {id}");
            }
        }
    }

    #[test]
    fn a_taken_key_moves_and_the_text_shows_it() {
        let mut app = testing::app(testing::sample());
        let old = assign(&mut app, "play", Chord::parse("Ctrl+S").unwrap()).unwrap();
        assert_eq!((old.id, app.keys.label("save")), ("save", ""));
        assert!(app.keys.all_of("play").contains(&"Ctrl+S".to_string()));
        assert!(as_text(&app).contains("Ctrl+S"));
    }
}
