//! Effects: effects, colour looks, own presets and transitions, to drag onto clips.
mod tiles;

use crate::App;
use crate::commands::{self, Cmd};
use crate::drag::{self, Drag};
use crate::icons::Icon;
use crate::panels::Action;
use crate::panels::color::grade::LOOKS;
use crate::theme::{self, theme};
use crate::widgets as w;
use egui::{Align, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use qedit_core::{
    Clip, ClipId, Effect, Meta, Parts, Preset, Props, Time, TrackKind, TransitionKind, Unit, edit, edit_looks,
};
use serde::{Deserialize, Serialize};
pub use tiles::{Preview, effect_picture};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Show {
    #[default]
    All,
    Effects,
    Looks,
    Transitions,
    Favourites,
}

/// What the panel remembers.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub show: Show,
    pub favourites: Vec<String>,
    pub presets: Vec<Preset>,
    /// How much of a look is put on, in percent; None = all.
    #[serde(skip)]
    strength: Option<f64>,
    #[serde(skip)]
    search: String,
    #[serde(skip)]
    picked: Option<String>,
}

/// One thing in the library.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Item {
    Effect(usize),
    /// Colours and effects together, made for edits.
    EditLook(usize),
    Look(usize),
    Preset(usize),
    Transition(usize),
}

impl Item {
    fn name(self, s: &State) -> String {
        match self {
            Item::Effect(i) => qedit_core::EFFECTS[i].name.into(),
            Item::EditLook(i) => edit_looks()[i].0.name.clone(),
            Item::Look(i) => LOOKS[i].0.into(),
            Item::Preset(i) => s.presets[i].name.clone(),
            Item::Transition(i) => TransitionKind::ALL[i].2.into(),
        }
    }
    fn hint(self) -> &'static str {
        match self {
            Item::Effect(i) => qedit_core::EFFECTS[i].hint,
            Item::EditLook(i) => edit_looks()[i].1,
            Item::Look(_) => "A colour look: sets the numbers under Colour.",
            Item::Preset(_) => "Your own preset.",
            Item::Transition(_) => "Goes to the start of the clip.",
        }
    }
    /// Kept under this name among the favourites.
    fn key(self, s: &State) -> String {
        let kind = match self {
            Item::Effect(_) => "effect",
            Item::EditLook(_) => "edit look",
            Item::Look(_) => "look",
            Item::Preset(_) => "preset",
            Item::Transition(_) => "transition",
        };
        format!("{kind}:{}", self.name(s))
    }
    /// What it puts on a clip; None for transitions.
    fn preset(self, s: &State) -> Option<Preset> {
        let name = self.name(s);
        Some(match self {
            Item::Effect(i) => {
                let effects = vec![Effect::new(qedit_core::EFFECTS[i].kind)];
                Preset { name, effects, ..Preset::default() }
            }
            Item::EditLook(i) => edit_looks()[i].0.at(s.strength.unwrap_or(100.0)),
            Item::Look(i) => {
                let mut props = Props::default();
                for &(p, v) in LOOKS[i].1 {
                    props.set(p, Time::ZERO, v);
                }
                Preset { name, props, ..Preset::default() }
            }
            Item::Preset(i) => s.presets[i].clone(),
            Item::Transition(_) => return None,
        })
    }
    fn drag(self, s: &State) -> Drag {
        match (self, self.preset(s)) {
            (Item::Transition(i), _) => Drag::Transition(TransitionKind::ALL[i].0),
            (_, preset) => Drag::Look(Box::new(preset.unwrap_or_default())),
        }
    }
    fn icon(self) -> Icon {
        match self {
            Item::Effect(i) => match qedit_core::EFFECTS[i].group {
                "Blur" => Icon::BlurBox,
                "Light" => Icon::Glow,
                "Colour" => Icon::Palette,
                "Keying" => Icon::ChromaKey,
                "Distort" => Icon::Mask,
                "Frame" => Icon::Crop,
                _ => Icon::Effects,
            },
            Item::EditLook(_) | Item::Look(_) => Icon::ColorWheels,
            Item::Preset(_) => Icon::Sliders,
            Item::Transition(_) => Icon::Transition,
        }
    }
}

/// The groups that match the filter and the search, with their headings.
fn groups(s: &State) -> Vec<(String, Vec<Item>)> {
    let mut all: Vec<(String, Item)> = vec![];
    all.extend((0..s.presets.len()).map(|i| ("My presets".to_owned(), Item::Preset(i))));
    all.extend(qedit_core::EFFECTS.iter().enumerate().map(|(i, m)| (m.group.to_owned(), Item::Effect(i))));
    all.extend((0..edit_looks().len()).map(|i| ("Looks for edits".to_owned(), Item::EditLook(i))));
    all.extend((0..LOOKS.len()).map(|i| ("Colour looks".to_owned(), Item::Look(i))));
    all.extend(
        TransitionKind::ALL
            .iter()
            .enumerate()
            .map(|(i, t)| (format!("Transitions: {}", t.1), Item::Transition(i))),
    );
    let needle = s.search.trim().to_lowercase();
    let mut out: Vec<(String, Vec<Item>)> = vec![];
    for (group, item) in all {
        let shown = match s.show {
            Show::All => true,
            Show::Effects => matches!(item, Item::Effect(_) | Item::Preset(_)),
            Show::Looks => matches!(item, Item::EditLook(_) | Item::Look(_)),
            Show::Transitions => matches!(item, Item::Transition(_)),
            Show::Favourites => s.favourites.contains(&item.key(s)),
        };
        let found = needle.is_empty()
            || item.name(s).to_lowercase().contains(&needle)
            || group.to_lowercase().contains(&needle);
        if !shown || !found {
            continue;
        }
        match out.iter_mut().find(|g| g.0 == group) {
            Some(g) => g.1.push(item),
            None => out.push((group, vec![item])),
        }
    }
    out
}

/// The selected video clips that can be changed.
fn targets(app: &App) -> Vec<ClipId> {
    let s = app.ed.project().seq();
    let free = |id: ClipId| {
        s.find(id).is_some_and(|(r, _)| r.kind == TrackKind::Video && s.track(r).is_some_and(|t| !t.lock))
    };
    app.sel.clips.iter().filter(|&id| free(id)).collect()
}

/// Puts effects and numbers on the selected video clips.
pub fn apply(app: &mut App, look: &Preset) {
    let ids = targets(app);
    if ids.is_empty() {
        app.toasts.warn("Select a clip on a video track first.");
        return;
    }
    app.ed.edit(&format!("Add {}", look.name.to_lowercase()), |p| {
        let frame = (p.seq().width, p.seq().height);
        for &id in &ids {
            if let Some(c) = p.seq_mut().clip_mut(id) {
                look.put(c, frame);
            }
        }
    });
}

fn keep(app: &mut App, base: &str, mut preset: Preset) {
    let taken = |n: &str| app.ui.effects.presets.iter().any(|p| p.name == n);
    preset.name = (1..).map(|i| format!("{base} {i}")).find(|n| !taken(n)).unwrap_or_default();
    app.toasts.good(format!("Saved as \"{}\" in the effects library.", preset.name));
    app.ui.effects.presets.push(preset);
}

/// Keeps one effect of a clip with its keyframes, listed in the library.
pub fn save_effect(app: &mut App, c: &Clip, i: usize) {
    if let Some(preset) = Preset::effect("", c, i) {
        keep(app, c.effects[i].kind.meta().name, preset);
    }
}

/// Keeps effects, colours and movement of the selected clip.
fn save_clip(app: &mut App) {
    let Some(c) = app.sel.lead(app.ed.project()).cloned() else { return };
    let s = app.ed.project().seq();
    let preset = Preset::of("", &c, (s.width, s.height), Parts::of(&c));
    keep(app, "My preset", preset);
}

const STRENGTH: Meta = Meta { unit: Unit::Percent, ..w::number(100.0, 0.0, 150.0) };

/// How strong the picked look is. It changes the clips that have it, too.
fn strength(app: &mut App, ui: &mut Ui) {
    let s = &app.ui.effects;
    let picked = |i: &usize| s.picked.as_ref() == Some(&Item::EditLook(*i).key(s));
    let Some(i) = (0..edit_looks().len()).find(picked) else { return };
    let was = s.strength.unwrap_or(100.0);
    let mut v = was;
    let e = w::row(ui, "Look strength", |ui| w::slider(ui, &mut v, &STRENGTH));
    if e.changed {
        app.ui.effects.strength = Some(v);
    }
    let look = &edit_looks()[i].0;
    let old = look.at(was);
    let seq = app.ed.project().seq();
    let mut ids = targets(app);
    ids.retain(|&id| seq.clip(id).is_some_and(|c| old.is_on(c)));
    if !ids.is_empty() || e.ended {
        app.change(&e, "Change the strength of a look", |p| {
            for id in ids {
                if let Some(c) = p.seq_mut().clip_mut(id) {
                    look.at(v).put(c, (1, 1));
                }
            }
        });
    }
}

/// A double-click: onto the selected clips.
fn use_item(app: &mut App, item: Item) {
    match item.drag(&app.ui.effects) {
        Drag::Look(look) => apply(app, &look),
        Drag::Transition(kind) => {
            let ids: Vec<ClipId> = app.sel.clips.iter().collect();
            if ids.is_empty() {
                app.toasts.warn("Select a clip first.");
                return;
            }
            let dur = Time::from_secs(app.settings.editing.transition);
            app.ed.edit("Add transition", |p| edit::add_transition(p, &ids, kind, dur));
        }
        _ => {}
    }
}

const TILE: egui::Vec2 = vec2(100.0, 78.0);

fn tile(app: &mut App, ui: &mut Ui, item: Item, width: f32) {
    let t = theme(ui);
    let (rect, r) = ui.allocate_exact_size(vec2(width, TILE.y), Sense::click_and_drag());
    let name = item.name(&app.ui.effects);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
    if !ui.is_rect_visible(rect) {
        return;
    }
    let key = item.key(&app.ui.effects);
    let picked = app.ui.effects.picked.as_ref() == Some(&key);
    let favourite = app.ui.effects.favourites.contains(&key);
    let (pic, label) = w::cut_top(rect, TILE.y - 22.0);
    let fill = w::react(ui, &r, t.control, t.hover, t.pressed);
    ui.painter().rect_filled(pic, theme::RADIUS_BIG, fill);
    let made = matches!(item, Item::EditLook(_) | Item::Look(_) | Item::Preset(_))
        .then(|| match item {
            Item::EditLook(i) => Some(edit_looks()[i].0.clone()),
            _ => item.preset(&app.ui.effects),
        })
        .flatten();
    let preview = match item {
        Item::Effect(i) => Some(Preview::Effect(qedit_core::EFFECTS[i].kind)),
        Item::Transition(i) => Some(Preview::Transition(TransitionKind::ALL[i].0)),
        _ => made.as_ref().map(|p| Preview::Preset(&key, p)),
    };
    // moves while the mouse is on it
    let phase = if r.hovered() { (ui.input(|i| i.time) * 0.6).fract() as f32 } else { 0.5 };
    match preview.and_then(|p| effect_picture(app, p, phase)) {
        Some(tex) => {
            let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter().image(tex, pic.shrink(2.0), all, egui::Color32::WHITE);
            if r.hovered() {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
            }
        }
        None => {
            let color = if r.hovered() { t.text } else { t.dim };
            w::icon_at(
                ui.painter(),
                item.icon(),
                Rect::from_center_size(pic.center(), vec2(24.0, 24.0)),
                color,
            );
        }
    }
    if picked {
        ui.painter().rect_stroke(pic, theme::RADIUS_BIG, Stroke::new(1.5, t.accent), StrokeKind::Inside);
    }
    if favourite {
        let star = Rect::from_min_size(pos2(pic.right() - 16.0, pic.top() + 4.0), vec2(12.0, 12.0));
        w::icon_at(ui.painter(), Icon::StarFilled, star, t.warn);
    }
    let color = if picked || r.hovered() { t.text } else { t.dim };
    w::text_in(ui.painter(), label, name.as_str(), theme::small(), color, Align::Center);
    if r.clicked() {
        app.ui.effects.picked = Some(key.clone());
        app.focus = crate::panels::Panel::Effects;
    }
    if r.double_clicked() {
        use_item(app, item);
    }
    drag::source(ui, &r, || item.drag(&app.ui.effects));
    r.context_menu(|ui| {
        if w::MenuItem::new("Add to the selected clips").icon(Icon::Plus).show(ui).clicked() {
            use_item(app, item);
            ui.close();
        }
        let (text, icon) = if favourite {
            ("Remove from favourites", Icon::Star)
        } else {
            ("Add to favourites", Icon::StarFilled)
        };
        if w::MenuItem::new(text).icon(icon).show(ui).clicked() {
            let f = &mut app.ui.effects.favourites;
            if favourite {
                f.retain(|x| *x != key)
            } else {
                f.push(key.clone())
            }
            ui.close();
        }
        if let Item::Preset(i) = item
            && w::MenuItem::new("Delete preset").icon(Icon::Trash).danger().show(ui).clicked()
        {
            app.ui.effects.presets.remove(i);
            ui.close();
        }
    });
    w::tip(r, &name, "", item.hint());
}

/// Draws the panel into `ui`, which fills it.
pub fn show(app: &mut App, ui: &mut Ui) {
    w::toolbar(ui, |ui| {
        w::search_field(ui, &mut app.ui.effects.search, "Search effects");
    });
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        let items = [
            (Show::All, "All"),
            (Show::Effects, "Effects"),
            (Show::Looks, "Looks"),
            (Show::Transitions, "Transitions"),
            (Show::Favourites, "Favourites"),
        ];
        w::tabs(ui, &mut app.ui.effects.show, &items);
    });
    strength(app, ui);
    w::separator(ui);
    let groups = groups(&app.ui.effects);
    if groups.is_empty() {
        let text = if app.ui.effects.show == Show::Favourites && app.ui.effects.search.is_empty() {
            "Right click an effect or a transition to add it to your favourites."
        } else {
            "Try another word."
        };
        commands::empty(ui, app, Icon::Effects, "Nothing here", text, "");
        return;
    }
    w::body(ui, "effects-library", |ui| {
        let gap = 6.0;
        let room = ui.available_width();
        let cols = ((room + gap) / (TILE.x + gap)).floor().max(1.0);
        let width = (room + gap) / cols - gap;
        for (heading, items) in groups {
            super::inspector::caption(ui, &heading);
            for row in items.chunks(cols as usize) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for &item in row {
                        tile(app, ui, item, width);
                    }
                });
            }
            ui.add_space(4.0);
        }
    });
}

/// Buttons at the right end of the panel's header, from right to left.
pub fn header(app: &mut App, ui: &mut Ui) {
    commands::cmd_button_small(ui, app, "preset-save");
}

/// Commands of this panel.
pub const CMDS: &[Cmd] = &[Cmd {
    id: "preset-save",
    name: "Save as preset",
    help: "Keeps effects, colours and movement of the clip in the effects library, with their keyframes.",
    menu: "Clip",
    at: 712,
    icon: Some(Icon::Save),
    on: |app| app.start.is_none() && app.sel.lead(app.ed.project()).is_some_and(|c| Parts::of(c).any()),
    run: save_clip,
    ..Cmd::NEW
}];

fn picked_preset(app: &App) -> Option<usize> {
    let s = &app.ui.effects;
    let key = s.picked.as_ref()?;
    (0..s.presets.len()).find(|&i| Item::Preset(i).key(s) == *key)
}

/// Whether one of the common commands makes sense while this panel is the active one.
pub fn can(app: &App, what: Action) -> bool {
    what == Action::Delete && picked_preset(app).is_some()
}

/// Carries it out; only called if [`can`] says so.
pub fn act(app: &mut App, what: Action) {
    if what == Action::Delete
        && let Some(i) = picked_preset(app)
    {
        app.ui.effects.presets.remove(i);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_is_complete_and_searchable() {
        let mut s = State::default();
        let count = |s: &State| groups(s).iter().map(|g| g.1.len()).sum::<usize>();
        assert_eq!(
            count(&s),
            qedit_core::EFFECTS.len() + edit_looks().len() + LOOKS.len() + TransitionKind::ALL.len()
        );
        s.search = "wipe".into();
        assert_eq!(count(&s), 7);
        (s.search, s.show) = (String::new(), Show::Favourites);
        s.favourites.push("look:Noir".into());
        assert_eq!(
            groups(&s),
            [(
                "Colour looks".to_owned(),
                vec![Item::Look(LOOKS.iter().position(|l| l.0 == "Noir").unwrap())]
            )]
        );
    }
    #[test]
    fn looks_and_presets_go_onto_clips() {
        use crate::testing::{Stage, sample};
        let mut s = Stage::new(|app| {
            app.set_project(sample(), None);
            app.dock.show_panel(crate::panels::Panel::Effects);
            let id = app.ed.project().seq().video[0].clips[0].id;
            app.sel.clips.only(id);
            (app.ui.effects.show, app.ui.effects.picked) = (Show::Looks, Some("edit look:Dark teal".into()));
        });
        let clip = |s: &mut Stage| s.app().ed.project().seq().video[0].clips[0].clone();
        let first = clip(&mut s);
        let (teal, dream) = (&edit_looks()[0].0, edit_looks().iter().find(|l| l.0.name == "Dream").unwrap());
        // one look replaces the other, and the slider for its strength is there
        use_item(s.app(), Item::EditLook(edit_looks().iter().position(|l| l.0.name == "Dream").unwrap()));
        assert!(dream.0.is_on(&clip(&mut s)));
        use_item(s.app(), Item::EditLook(0));
        assert!(teal.is_on(&clip(&mut s)) && !dream.0.is_on(&clip(&mut s)));
        s.run();
        assert!(s.has("Dark teal") && s.has("Look strength"));
        // saved with one command, then put on another clip
        assert!(s.app().run("preset-save"));
        assert_eq!(s.app().ui.effects.presets[0].name, "My preset 1");
        let id = s.app().ed.project().seq().video[0].clips[1].id;
        s.app().sel.clips.only(id);
        use_item(s.app(), Item::Preset(0));
        let other = s.app().ed.project().seq().video[0].clips[1].clone();
        assert_eq!(other.effects.last().map(|e| e.kind), Some(qedit_core::EffectKind::DeepGlow));
        // a colour look changes the colours only
        use_item(s.app(), Item::Look(LOOKS.iter().position(|l| l.0 == "Noir").unwrap()));
        let noir = s.app().ed.project().seq().video[0].clips[1].clone();
        assert_eq!(
            (noir.props.at(qedit_core::Prop::Saturation, Time::ZERO), noir.effects),
            (-100.0, other.effects)
        );
        for _ in 0..4 {
            s.app().ed.undo();
        }
        assert_eq!(clip(&mut s), first);
    }
}
