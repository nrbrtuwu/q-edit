//! Find anything: commands, settings, effects, transitions, timelines, markers and media. What was used last comes
//! first.
use crate::App;
use crate::commands::{self, Cmd};
use crate::dialogs::preferences::{self, Preferences};
use crate::icons::Icon;
use crate::overlay::Dialog;
use crate::panels::{self, Panel};
use crate::theme::{self, theme};
use crate::widgets as w;
use egui::{Align, Key, Modifiers, Rect, ScrollArea, Sense, Ui, vec2};
use qedit_core::{EFFECTS, Effect, MarkerId, MediaId, Preset, SeqId, Time, TransitionKind, edit_looks};
use std::borrow::Cow;

/// How many things used lately are remembered.
const KEPT: usize = 12;

#[derive(Default)]
pub struct Search {
    text: String,
    at: usize,
}

/// What can be found.
#[derive(Clone, Copy)]
enum What {
    Cmd(&'static Cmd),
    Setting(&'static str, &'static str),
    Effect(usize),
    /// Place among the looks for edits.
    Look(usize),
    Transition(TransitionKind),
    Sequence(SeqId),
    Marker(MarkerId, Time),
    Media(MediaId),
}

struct Entry {
    /// Under this it is remembered as used.
    key: String,
    name: String,
    /// Where it is.
    place: String,
    /// Words that find it without being shown.
    more: String,
    icon: Icon,
    on: bool,
    what: What,
}

/// How well something fits the words typed; None = not at all.
fn rank(name: &str, more: &str, words: &[String]) -> Option<usize> {
    let name = name.to_lowercase();
    let more = more.to_lowercase();
    let initials: String = name.split([' ', '-']).filter_map(|w| w.chars().next()).collect();
    let mut sum = 0;
    for word in words {
        sum += if name.starts_with(word) {
            0
        } else if name.split([' ', '-']).any(|n| n.starts_with(word)) {
            1
        } else if name.contains(word) {
            2
        } else if word.len() > 1 && initials.starts_with(word) {
            3
        } else if more.contains(word) {
            5
        } else if word.len() > 2 && in_order(word, &name) {
            8
        } else {
            return None;
        };
    }
    Some(sum)
}

/// Whether the letters of `word` come in `name` in this order, as in "rpldel" for "ripple delete".
fn in_order(word: &str, name: &str) -> bool {
    let mut rest = name.chars();
    name.starts_with(word.chars().next().unwrap_or(' ')) && word.chars().all(|c| rest.any(|n| n == c))
}

fn entries(app: &App) -> Vec<Entry> {
    let entry = |key: String, name: String, place: String, more: String, icon: Icon, on: bool, what: What| {
        Entry { key, name, place, more, icon, on, what }
    };
    let mut all: Vec<Entry> = (commands::all().iter())
        .filter(|c| c.id != "search")
        .map(|c| {
            let name = c.name.trim_end_matches('…').to_owned();
            let more = format!("{} {} {}", c.menu, c.help, c.id);
            let icon = c.icon.unwrap_or(Icon::Command);
            entry(c.id.into(), name, c.menu.replace('/', ", "), more, icon, (c.on)(app), What::Cmd(c))
        })
        .collect();
    for i in preferences::items() {
        let help = preferences::help_of(i.group, i.field);
        let key = format!("set:{}.{}", i.group, i.field);
        let what = What::Setting(i.group, i.field);
        all.push(entry(key, i.name.into(), "Preferences".into(), help.into(), Icon::Settings, true, what));
    }
    if app.start.is_some() {
        return all;
    }
    for (n, e) in EFFECTS.iter().enumerate() {
        let more = format!("effect {} {}", e.group, e.hint);
        let on = app.sel.clips.lead().is_some();
        all.push(entry(
            format!("fx:{}", e.name),
            e.name.into(),
            "Effect".into(),
            more,
            Icon::Effects,
            on,
            What::Effect(n),
        ));
    }
    let on = app.sel.clips.lead().is_some();
    for (n, (look, hint)) in edit_looks().iter().enumerate() {
        let key = format!("look:{}", look.name);
        let more = format!("look preset {hint}");
        all.push(entry(key, look.name.clone(), "Look".into(), more, Icon::ColorWheels, on, What::Look(n)));
    }
    for t in TransitionKind::ALL {
        let more = format!("transition {}", t.1);
        let what = What::Transition(t.0);
        all.push(entry(
            format!("tr:{}", t.2),
            t.2.into(),
            "Transition".into(),
            more,
            Icon::Effects,
            true,
            what,
        ));
    }
    let p = app.ed.project();
    for s in &p.sequences {
        let what = What::Sequence(s.id);
        all.push(entry(
            format!("seq:{}", s.name),
            s.name.clone(),
            "Timeline".into(),
            "sequence".into(),
            Icon::Timeline,
            true,
            what,
        ));
    }
    for m in &p.seq().markers {
        let name = if m.name.is_empty() { "Marker".to_owned() } else { m.name.clone() };
        let place = format!("Marker at {}", panels::markers::clock(m.t));
        let what = What::Marker(m.id, m.t);
        all.push(entry(
            format!("mark:{name}"),
            name,
            place,
            format!("marker {}", m.note),
            Icon::Marker,
            true,
            what,
        ));
    }
    for m in &p.media {
        let what = What::Media(m.id);
        all.push(entry(
            format!("media:{}", m.name),
            m.name.clone(),
            "Media".into(),
            "file".into(),
            Icon::Film,
            true,
            what,
        ));
    }
    all
}

/// Does what was chosen.
fn choose(app: &mut App, what: What) {
    match what {
        What::Cmd(c) => drop(app.run(c.id)),
        What::Setting(group, field) => app.open(Preferences::at(group, field)),
        What::Effect(n) => {
            let e = &EFFECTS[n];
            let effects = vec![Effect::new(e.kind)];
            let look = Preset { name: e.name.into(), effects, ..Preset::default() };
            panels::effects::apply(app, &look);
        }
        What::Look(n) => panels::effects::apply(app, &edit_looks()[n].0),
        What::Transition(kind) => {
            let usual = std::mem::replace(&mut app.settings.editing.default_transition, kind);
            app.run("transition-add");
            app.settings.editing.default_transition = usual;
        }
        What::Sequence(id) => {
            app.sel.clear();
            app.ed.edit("Open timeline", |p| p.active = id);
            app.dock.show_panel(Panel::Timeline);
        }
        What::Marker(id, t) => {
            app.sel.marker = Some(id);
            app.seek(t);
        }
        What::Media(id) => {
            app.sel.media.only(id);
            app.dock.show_panel(Panel::Media);
        }
    }
}

impl Dialog for Search {
    fn title(&self) -> Cow<'static, str> {
        "".into()
    }
    fn width(&self) -> f32 {
        540.0
    }
    fn at_top(&self) -> bool {
        true
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        let t = theme(ui);
        let (up, down, enter) = ui.input_mut(|i| {
            let up = i.count_and_consume_key(Modifiers::NONE, Key::ArrowUp);
            let down = i.count_and_consume_key(Modifiers::NONE, Key::ArrowDown);
            (up, down, i.consume_key(Modifiers::NONE, Key::Enter))
        });
        let r = w::search_field(ui, &mut self.text, "What do you want to do?");
        if r.changed() {
            self.at = 0;
        }
        if ui.memory(|m| m.focused().is_none()) {
            r.request_focus();
        }
        let words: Vec<String> = self.text.to_lowercase().split_whitespace().map(str::to_owned).collect();
        let used = |key: &str| app.memory.used.iter().position(|u| u == key).unwrap_or(usize::MAX);
        let mut found: Vec<(usize, usize, Entry)> = (entries(app).into_iter())
            .filter_map(|e| Some((rank(&e.name, &e.more, &words)?, used(&e.key), e)))
            // without words: what was used lately and the commands, not every setting and effect
            .filter(|(_, used, e)| !words.is_empty() || *used != usize::MAX || matches!(e.what, What::Cmd(_)))
            .collect();
        // what can be done right now comes first
        found.sort_by_key(|(rank, used, e)| (!e.on, *rank, *used));
        self.at = (self.at + down).saturating_sub(up).min(found.len().saturating_sub(1));
        ui.add_space(4.0);
        let mut run = None;
        // as high as what was found, up to a point
        ScrollArea::vertical().max_height((t.row + 2.0) * 12.0).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if found.is_empty() {
                let text = "Nothing is called that. Try another word.";
                w::empty(ui, Icon::Search, "Nothing found", text, None);
            }
            for (i, (_, _, e)) in found.iter().enumerate() {
                let (rect, r) =
                    ui.allocate_exact_size(vec2(ui.available_width(), t.row + 2.0), Sense::click());
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ListBoxOption, e.on, &e.name));
                if r.hovered() && ui.input(|i| i.pointer.is_moving()) {
                    self.at = i;
                }
                if i == self.at {
                    ui.painter().rect_filled(rect, theme::RADIUS, t.hover);
                    if up + down > 0 {
                        ui.scroll_to_rect(rect, None);
                    }
                }
                if r.clicked() || (enter && i == self.at) {
                    run = Some((e.key.clone(), e.name.clone(), e.on, e.what));
                }
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                let row = rect.shrink2(vec2(8.0, 0.0));
                let (icon, rest) = w::cut_left(row, 24.0);
                let color = if e.on { t.text } else { t.faint };
                let at = Rect::from_center_size(icon.left_center() + vec2(8.0, 0.0), vec2(16.0, 16.0));
                w::icon_at(ui.painter(), e.icon, at, if e.on { t.dim } else { t.faint });
                let keys = if let What::Cmd(c) = e.what { app.keys.label(c.id) } else { "" };
                w::text_in(ui.painter(), rest, keys, theme::small(), t.dim, Align::Max);
                let rest =
                    rest.with_max_x(rest.right() - w::text_width(ui.painter(), keys, theme::small()) - 12.0);
                let end = w::text_width(ui.painter(), &e.name, theme::body()) + 10.0;
                w::text_in(ui.painter(), rest, e.name.as_str(), theme::body(), color, Align::Min);
                let place = w::cut_left(rest, end).1;
                w::text_in(ui.painter(), place, e.place.as_str(), theme::small(), t.faint, Align::Min);
            }
        });
        let Some((key, name, on, what)) = run else { return true };
        if !on {
            app.toasts.info(format!("\"{name}\" makes no sense right now."));
            return false;
        }
        app.memory.used.retain(|u| *u != key);
        app.memory.used.insert(0, key);
        app.memory.used.truncate(KEPT);
        choose(app, what);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    #[test]
    fn the_best_match_comes_first() {
        let app = testing::app(testing::sample());
        let find = |text: &str| {
            let words: Vec<String> = text.split_whitespace().map(str::to_owned).collect();
            let found =
                entries(&app).into_iter().filter_map(|e| Some((rank(&e.name, &e.more, &words)?, e.key)));
            found.min_by_key(|f| f.0).map(|f| f.1)
        };
        assert_eq!(find("und").as_deref(), Some("undo"));
        assert_eq!(find("save as").as_deref(), Some("save-as"));
        assert_eq!(find("splyhd").as_deref(), Some("split"));
        assert_eq!(find("accent").as_deref(), Some("set:look.accent"));
        assert_eq!(find("xyzzy"), None);
    }
}
