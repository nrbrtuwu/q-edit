//! Everything q-edit can do, in one table. Menus, toolbar buttons, shortcuts, the command search and the list of
//! shortcuts are all made from it, so a command is written down once, in the file it belongs to:
//!
//! ```ignore
//! pub const CMDS: &[Cmd] = &[Cmd {
//!     id: "split",
//!     name: "Split at playhead",
//!     help: "Cuts the selected clips, or all of them if none is selected.",
//!     menu: "Clip",
//!     at: 110,
//!     icon: Some(Icon::Split),
//!     keys: &["Ctrl+B"],
//!     on: |app| !app.ed.project().seq().end().is_zero(),
//!     run: |app| split(app),
//!     ..Cmd::NEW
//! }];
//! ```
use crate::App;
use crate::icons::Icon;
use crate::widgets::{self as w, Btn, IconBtn, MenuItem};
use egui::{Context, Event, Id, Key, Modifiers, Popup, Response, Ui};
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::sync::LazyLock;

/// Something that can be done.
pub struct Cmd {
    /// Its name in the program and in the settings, never shown: "ripple-delete".
    pub id: &'static str,
    /// As in a menu, in sentence case; with "…" at the end if it asks for more first.
    pub name: &'static str,
    /// One plain sentence for the tooltip and the status bar, where the name doesn't say it all.
    pub help: &'static str,
    /// Where it is in the menus: "Clip", or "Clip/Speed" for a submenu; empty = in none.
    pub menu: &'static str,
    /// Its place there, ascending. Where the hundreds change there is a line. A submenu stands where its first command
    /// says.
    pub at: u16,
    pub icon: Option<Icon>,
    /// Its keys unless people change them, the first one is shown: "Ctrl+Shift+S", "Del", "Left", ",".
    pub keys: &'static [&'static str],
    /// Goes on while the keys are held.
    pub repeat: bool,
    /// The keys also work while typing in a text field (never for plain letters).
    pub typing: bool,
    /// Whether it makes sense right now; greyed out otherwise.
    pub on: fn(&App) -> bool,
    /// For things that are on or off.
    pub checked: Option<fn(&App) -> bool>,
    pub run: fn(&mut App),
}

impl Cmd {
    /// The rest of a command: `Cmd { id: .., name: .., run: .., ..Cmd::NEW }`.
    pub const NEW: Cmd = Cmd {
        id: "",
        name: "",
        help: "",
        menu: "",
        at: 0,
        icon: None,
        keys: &[],
        repeat: false,
        typing: false,
        on: |_| true,
        checked: None,
        run: |_| {},
    };
}

/// A submenu whose content isn't known in advance, like the recent projects. Commands with the same `menu` follow it.
pub struct Sub {
    /// Its full path: "File/Open recent".
    pub menu: &'static str,
    pub at: u16,
    pub show: fn(&mut App, &mut Ui),
}

/// The menus from left to right; one without commands isn't shown.
pub const MENUS: &[&str] =
    &["File", "Edit", "Add", "Clip", "Timeline", "Mark", "Captions", "Playback", "View", "Help"];

const SUBS: &[Sub] = &[crate::files::RECENT_MENU, crate::files::EARLIER_MENU, crate::dock::WORKSPACE_MENU];

static ALL: LazyLock<Vec<&'static Cmd>> = LazyLock::new(|| {
    let general: &[&[Cmd]] = &[
        crate::files::CMDS,
        crate::app::CMDS,
        crate::transport::CMDS,
        &crate::panels::inspector::ramp::CMDS,
        crate::masks::CMDS,
        crate::dock::CMDS,
        crate::dialogs::CMDS,
        crate::dialogs::beats::CMDS,
        crate::dialogs::preferences::CMDS,
        crate::dialogs::help::CMDS,
        crate::dialogs::notices::CMDS,
    ];
    general.iter().chain(crate::panels::CMDS).flat_map(|c| c.iter()).collect()
});

/// Every command there is.
pub fn all() -> &'static [&'static Cmd] {
    &ALL
}

/// The command with this id, if there is one (yet).
pub fn get(id: &str) -> Option<&'static Cmd> {
    static BY_ID: LazyLock<HashMap<&str, &Cmd>> = LazyLock::new(|| ALL.iter().map(|c| (c.id, *c)).collect());
    BY_ID.get(id).copied()
}

/// Keys pressed together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Chord {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: Key,
}

/// Names that differ from egui's. Small signs like the comma go by their word, or nobody could read them in a menu.
const KEY_NAMES: &[(&str, Key)] = &[
    ("Left", Key::ArrowLeft),
    ("Right", Key::ArrowRight),
    ("Up", Key::ArrowUp),
    ("Down", Key::ArrowDown),
    ("Esc", Key::Escape),
    ("Del", Key::Delete),
    ("Ins", Key::Insert),
    ("PgUp", Key::PageUp),
    ("PgDn", Key::PageDown),
    ("/", Key::Slash),
    ("\\", Key::Backslash),
    (";", Key::Semicolon),
    ("[", Key::OpenBracket),
    ("]", Key::CloseBracket),
    ("Play key", Key::MediaPlayPause),
    ("Stop key", Key::MediaStop),
    ("Next key", Key::MediaTrackNext),
    ("Previous key", Key::MediaTrackPrevious),
];

impl Chord {
    /// Reads "Ctrl+Shift+S"; None if there is no such key.
    pub fn parse(text: &str) -> Option<Chord> {
        let mut c = Chord { ctrl: false, shift: false, alt: false, key: Key::Escape };
        let mut rest = text;
        loop {
            if let Some(r) = rest.strip_prefix("Ctrl+") {
                (c.ctrl, rest) = (true, r);
            } else if let Some(r) = rest.strip_prefix("Shift+") {
                (c.shift, rest) = (true, r);
            } else if let Some(r) = rest.strip_prefix("Alt+") {
                (c.alt, rest) = (true, r);
            } else {
                break;
            }
        }
        c.key = KEY_NAMES.iter().find(|k| k.0 == rest).map(|k| k.1).or_else(|| Key::from_name(rest))?;
        Some(c)
    }
    /// The chord of a key press.
    pub fn new(key: Key, m: Modifiers) -> Chord {
        let key = if key == Key::Equals { Key::Plus } else { key };
        Chord { ctrl: m.ctrl || m.command, shift: m.shift, alt: m.alt, key }
    }
}

impl fmt::Display for Chord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (on, name) in [(self.ctrl, "Ctrl+"), (self.shift, "Shift+"), (self.alt, "Alt+")] {
            f.write_str(if on { name } else { "" })?;
        }
        f.write_str(KEY_NAMES.iter().find(|k| k.1 == self.key).map_or(self.key.name(), |k| k.0))
    }
}

/// Which keys do what, with what people changed in the settings.
#[derive(Default)]
pub struct Keymap {
    chords: HashMap<Chord, &'static Cmd>,
    labels: HashMap<&'static str, Vec<String>>,
}

impl Keymap {
    /// `changes`: command id to its keys, as in `settings.shortcuts`. They win over the usual keys of others.
    pub fn new(changes: &BTreeMap<String, Vec<String>>) -> Keymap {
        let mut map = Keymap::default();
        for own in [true, false] {
            for c in all() {
                let changed = changes.get(c.id);
                if changed.is_some() != own {
                    continue;
                }
                let usual = || c.keys.iter().map(|k| k.to_string()).collect();
                for chord in changed.cloned().unwrap_or_else(usual).iter().filter_map(|k| Chord::parse(k)) {
                    if let std::collections::hash_map::Entry::Vacant(e) = map.chords.entry(chord) {
                        e.insert(c);
                        map.labels.entry(c.id).or_default().push(chord.to_string());
                    }
                }
            }
        }
        map
    }
    /// The first keys of a command as shown to people, "" if it has none.
    pub fn label(&self, id: &str) -> &str {
        self.all_of(id).first().map_or("", String::as_str)
    }
    /// All its keys.
    pub fn all_of(&self, id: &str) -> &[String] {
        self.labels.get(id).map_or(&[], Vec::as_slice)
    }
    /// What these keys do.
    pub fn find(&self, c: Chord) -> Option<&'static Cmd> {
        self.chords.get(&c).copied()
    }
    /// find() for a key press, whatever the keyboard's layout: signs that need Shift on some, and the digits and ` by
    /// their place.
    fn pressed(&self, key: Key, physical: Option<Key>, m: Modifiers) -> Option<&'static Cmd> {
        use Key::*;
        let c = Chord::new(key, m);
        let sign =
            matches!(c.key, Plus | Minus | Comma | Period | Slash | Backslash | Semicolon | Quote | Backtick);
        let by_place = physical.filter(|k| {
            matches!(k, Backtick | Num0 | Num1 | Num2 | Num3 | Num4 | Num5 | Num6 | Num7 | Num8 | Num9)
        });
        self.find(c)
            .or_else(|| if sign && c.shift { self.find(Chord { shift: false, ..c }) } else { None })
            .or_else(|| self.find(Chord { key: by_place?, ..c }))
    }
}

/// Lets shortcuts work while this widget has the keyboard: for lists, which only need arrows and a few others and take
/// those out of the input themselves.
pub fn pass_keys(ctx: &Context, id: Id) {
    ctx.data_mut(|d| d.insert_temp(Id::unique("pass keys"), id));
}

/// Runs the commands whose keys were pressed. It is called twice: before the panels, when nobody or a text field has
/// the keyboard, and after them, when a control does and had the first choice.
pub(crate) fn keys(app: &mut App, ctx: &Context, before_panels: bool) {
    let focused = ctx.memory(|m| m.focused());
    let typing = ctx.text_edit_focused();
    if before_panels != (typing || focused.is_none()) || app.dialogs.any() || Popup::is_any_open(ctx) {
        return;
    }
    let dragging = (app.ed.editing() || app.drag_cancelled()) && ctx.input(|i| i.pointer.any_down());
    let passed = ctx.data(|d| d.get_temp::<Id>(Id::unique("pass keys")));
    let taken = |k: Key| {
        use Key::*;
        let its = matches!(k, Space | Enter | Tab | ArrowLeft | ArrowRight | ArrowUp | ArrowDown);
        its && focused.is_some() && passed != focused
    };
    let mut run = vec![];
    ctx.input_mut(|i| {
        let mods = i.modifiers;
        i.events.retain(|e| {
            let (key, physical, m, repeat) = match e {
                Event::Key { key, physical_key, pressed: true, repeat, modifiers } => {
                    (*key, *physical_key, *modifiers, *repeat)
                }
                Event::Copy => (Key::C, None, mods | Modifiers::CTRL, false),
                // Windows also calls Shift+Del "cut" and Shift+Ins "paste"
                Event::Cut if mods.shift && !mods.ctrl => (Key::Delete, None, mods, false),
                Event::Cut => (Key::X, None, mods, false),
                Event::Paste(_) | Event::PasteImage(_) if mods.shift && !mods.ctrl => {
                    (Key::V, None, Modifiers::CTRL, false)
                }
                Event::Paste(_) | Event::PasteImage(_) => (Key::V, None, mods | Modifiers::CTRL, false),
                _ => return true,
            };
            let Some(c) = app.keys.pressed(key, physical, m) else { return true };
            if (typing && !c.typing) || (!typing && taken(key)) {
                return true;
            }
            if dragging {
                return key == Key::Escape;
            }
            if !repeat || c.repeat {
                run.push(c);
            }
            false
        });
    });
    for c in run {
        app.run(c.id);
    }
}

/// A button for a bar of tools: icon, state, tooltip and keys come from the table.
pub fn cmd_button(ui: &mut Ui, app: &mut App, id: &str) -> Response {
    icon_button(ui, app, id, false)
}

/// cmd_button() in the size for headers of panels and tracks.
pub fn cmd_button_small(ui: &mut Ui, app: &mut App, id: &str) -> Response {
    icon_button(ui, app, id, true)
}

fn icon_button(ui: &mut Ui, app: &mut App, id: &str, small: bool) -> Response {
    let Some(c) = get(id) else {
        log::error!("no command {id}");
        return ui.label(id);
    };
    let keys = app.keys.label(id).to_owned();
    let (on, checked) = ((c.on)(app), c.checked.is_some_and(|f| f(app)));
    let mut b = IconBtn::new(c.icon.unwrap_or(Icon::Command), c.name.trim_end_matches('…'));
    if small {
        b = b.small();
    }
    let r = b.on(checked).enabled(on).keys(&keys).help(c.help).show(ui);
    if r.clicked() {
        app.run(id);
    }
    r
}

/// The same with its icon and `text`, for the few things that should be found at once.
pub fn cmd_text_button(ui: &mut Ui, app: &mut App, id: &str, text: &str) -> Response {
    let Some(c) = get(id) else {
        log::error!("no command {id}");
        return ui.label(id);
    };
    let keys = app.keys.label(id).to_owned();
    let (on, checked) = ((c.on)(app), c.checked.is_some_and(|f| f(app)));
    let mut b = Btn::new(text).quiet().on(checked).enabled(on).keys(&keys).help(c.help);
    if let Some(i) = c.icon {
        b = b.icon(i);
    }
    let r = b.show(ui);
    if r.clicked() {
        app.run(id);
    }
    r
}

/// What a panel shows while it has nothing, with a button for a command (left out while nobody has written that one).
pub fn empty(ui: &mut Ui, app: &mut App, icon: Icon, title: &str, text: &str, id: &str) {
    let c = get(id);
    let action = c.map(|c| (c.icon.unwrap_or(Icon::Command), c.name));
    if w::empty(ui, icon, title, text, action) {
        app.run(id);
    }
}

fn item(ui: &mut Ui, app: &mut App, c: &'static Cmd) {
    let keys = app.keys.label(c.id).to_owned();
    let (on, checked) = ((c.on)(app), c.checked.is_some_and(|f| f(app)));
    let look = &app.settings.look;
    let mut entry =
        MenuItem::new(c.name).keys(if look.menu_keys { &keys } else { "" }).enabled(on).checked(checked);
    if let Some(icon) = c.icon.filter(|_| look.menu_icons && !checked) {
        entry = entry.icon(icon);
    }
    let r = entry.show(ui);
    if r.contains_pointer() && !c.help.is_empty() {
        w::hint(ui.ctx(), c.help);
    }
    if r.clicked() {
        app.run(c.id);
    }
}

/// Lines of a menu for these commands: "-" is a line between groups, ">Clip/Speed" that whole submenu. What doesn't
/// exist is left out.
pub fn menu(ui: &mut Ui, app: &mut App, ids: &[&str]) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut line = false;
    let mut first = true;
    for id in ids {
        if *id == "-" {
            line = !first;
            continue;
        }
        let sub = id.strip_prefix('>').filter(|p| all().iter().any(|c| c.menu.starts_with(p)));
        let c = get(id);
        if sub.is_none() && c.is_none() {
            continue;
        }
        if std::mem::take(&mut line) {
            w::menu_line(ui);
        }
        first = false;
        if let Some(path) = sub {
            let name = path.rsplit('/').next().unwrap_or(path);
            w::submenu(ui, None, name, |ui| menu_of(ui, app, path));
        } else if let Some(c) = c {
            item(ui, app, c);
        }
    }
}

/// menu() for a click with the right mouse button on something.
pub fn context(r: &Response, app: &mut App, ids: &[&str]) {
    r.context_menu(|ui| menu(ui, app, ids));
}

/// A whole menu ("Clip") or submenu ("Clip/Speed"), as in the menu bar.
pub fn menu_of(ui: &mut Ui, app: &mut App, path: &str) {
    ui.spacing_mut().item_spacing.y = 0.0;
    enum Entry {
        Cmd(&'static Cmd),
        Sub(&'static str),
        Own(fn(&mut App, &mut Ui)),
    }
    let below = |m: &'static str| -> Option<&'static str> {
        let rest = m.strip_prefix(path)?.strip_prefix('/')?;
        rest.split('/').next()
    };
    let mut items: Vec<(u16, Entry)> = vec![];
    let entries =
        SUBS.iter().map(|s| (s.menu, s.at, None)).chain(all().iter().map(|c| (c.menu, c.at, Some(*c))));
    for (at_menu, at, cmd) in entries {
        if at_menu == path {
            if let Some(c) = cmd {
                items.push((at, Entry::Cmd(c)));
            }
        } else if let Some(name) = below(at_menu) {
            let known = items.iter_mut().find(|i| matches!(i.1, Entry::Sub(n) if n == name));
            match known {
                Some(i) => i.0 = i.0.min(at),
                None => items.push((at, Entry::Sub(name))),
            }
        }
    }
    items.sort_by_key(|i| i.0);
    if let Some(s) = SUBS.iter().find(|s| s.menu == path) {
        items.insert(0, (0, Entry::Own(s.show)));
    }
    let mut last = None;
    for (at, entry) in items {
        if last.is_some_and(|l| l != at / 100) {
            w::menu_line(ui);
        }
        last = Some(at / 100);
        match entry {
            Entry::Cmd(c) => item(ui, app, c),
            Entry::Sub(name) => w::submenu(ui, None, name, |ui| menu_of(ui, app, &format!("{path}/{name}"))),
            Entry::Own(show) => show(app, ui),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_unique_and_their_keys_work() {
        let (mut ids, mut chords) = (HashMap::new(), HashMap::new());
        for c in all() {
            assert!(!c.id.is_empty() && !c.name.is_empty(), "{:?} needs an id and a name", c.id);
            assert!(
                c.id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
                "{}",
                c.id
            );
            assert!(ids.insert(c.id, ()).is_none(), "two commands are called {}", c.id);
            let menu = c.menu.split('/').next().unwrap();
            assert!(menu.is_empty() || MENUS.contains(&menu), "{}: there is no menu {menu}", c.id);
            assert!(c.help.is_empty() || c.help.ends_with('.'), "{}: help is a sentence", c.id);
            for k in c.keys {
                let chord = Chord::parse(k).unwrap_or_else(|| panic!("{}: no key {k}", c.id));
                assert_eq!(chord.to_string(), *k, "{}: write it this way", c.id);
                if let Some(other) = chords.insert(chord, c.id) {
                    panic!("{k} is used by {other} and {}", c.id);
                }
                let sign_or_letter = !chord.ctrl && !chord.alt && chord.to_string().chars().count() == 1;
                assert!(!(c.typing && sign_or_letter), "{}: can't work while typing", c.id);
            }
        }
    }

    #[test]
    fn own_keys_win_and_can_be_taken_away() {
        let changes = BTreeMap::from([
            ("undo".to_string(), vec!["Ctrl+S".to_string(), "Backspace".into()]),
            ("play".into(), vec![]),
        ]);
        let map = Keymap::new(&changes);
        assert_eq!(map.find(Chord::parse("Ctrl+S").unwrap()).unwrap().id, "undo");
        assert_eq!(map.all_of("undo"), ["Ctrl+S", "Backspace"]);
        assert_eq!(map.label("save"), "");
        assert_eq!(map.label("play"), "");
        assert_eq!(Keymap::new(&BTreeMap::new()).label("save"), "Ctrl+S");
    }

    #[test]
    fn keys_work_on_other_keyboards() {
        let map = Keymap::new(&BTreeMap::new());
        let m = Modifiers::NONE;
        let id = |c: Option<&'static Cmd>| c.map(|c| c.id);
        // Hungarian: 0 is where ` is on others, Shift+1 types '
        assert_eq!(id(map.pressed(Key::Num0, Some(Key::Backtick), m)), Some("maximize-panel"));
        let shifted = map.pressed(Key::Quote, Some(Key::Num1), Modifiers::SHIFT);
        assert_eq!(id(shifted), id(map.find(Chord::parse("Shift+1").unwrap())));
        assert!(shifted.is_some());
    }
}
