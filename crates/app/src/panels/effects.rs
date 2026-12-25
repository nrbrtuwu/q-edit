//! Effects: effects, colour looks, own presets and transitions, to drag onto clips.
mod tiles;

use crate::App;
use crate::commands::{self, Cmd};
use crate::drag::{self, Drag, LookDrag};
use crate::icons::Icon;
use crate::panels::Action;
use crate::theme::{self, theme};
use crate::widgets as w;
use egui::{Align, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use qedit_core::{
    ClipId, Effect, Prop, Props, TrackKind, TransitionKind, Time, edit,
};
use serde::{Deserialize, Serialize};
pub use tiles::{Preview, effect_picture};

/// Effects and numbers that were saved under a name.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    pub effects: Vec<Effect>,
}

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
    #[serde(skip)]
    search: String,
    #[serde(skip)]
    picked: Option<String>,
}

/// Colour looks: the numbers they set.
const LOOKS: &[(&str, &[(Prop, f64)])] = &[
    ("Warm", &[(Prop::Temperature, 28.0), (Prop::Tint, 6.0), (Prop::Saturation, 8.0)]),
    ("Cool", &[(Prop::Temperature, -30.0), (Prop::Contrast, 6.0)]),
    ("Punchy", &[(Prop::Contrast, 25.0), (Prop::Vibrance, 35.0), (Prop::Blacks, -10.0)]),
    ("Faded film", &[(Prop::Contrast, -18.0), (Prop::Blacks, 22.0), (Prop::Saturation, -20.0), (Prop::Grain, 18.0)]),
    ("Noir", &[(Prop::Saturation, -100.0), (Prop::Contrast, 35.0), (Prop::Vignette, 35.0)]),
    ("Teal and orange", &[(Prop::LiftB, 0.12), (Prop::LiftR, -0.08), (Prop::GainR, 0.1), (Prop::GainB, -0.08)]),
    ("Bright and airy", &[(Prop::Exposure, 0.35), (Prop::Shadows, 25.0), (Prop::Contrast, -8.0)]),
    ("Moody", &[(Prop::Exposure, -0.35), (Prop::Saturation, -18.0), (Prop::Vignette, 30.0)]),
];

/// One thing in the library.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Item {
    Effect(usize),
    Look(usize),
    Preset(usize),
    Transition(usize),
}

impl Item {
    fn name(self, s: &State) -> String {
        match self {
            Item::Effect(i) => qedit_core::EFFECTS[i].name.into(),
            Item::Look(i) => LOOKS[i].0.into(),
            Item::Preset(i) => s.presets[i].name.clone(),
            Item::Transition(i) => TransitionKind::ALL[i].2.into(),
        }
    }
    fn hint(self) -> &'static str {
        match self {
            Item::Effect(i) => qedit_core::EFFECTS[i].hint,
            Item::Look(_) => "A colour look: sets the numbers under Colour.",
            Item::Preset(_) => "Your own effects.",
            Item::Transition(_) => "Goes to the start of the clip.",
        }
    }
    /// Kept under this name among the favourites.
    fn key(self, s: &State) -> String {
        let kind = match self {
            Item::Effect(_) => "effect",
            Item::Look(_) => "look",
            Item::Preset(_) => "preset",
            Item::Transition(_) => "transition",
        };
        format!("{kind}:{}", self.name(s))
    }
    fn drag(self, s: &State) -> Drag {
        let look = |effects, props| Drag::Look(Box::new(LookDrag { name: self.name(s), props, effects }));
        match self {
            Item::Effect(i) => look(vec![Effect::new(qedit_core::EFFECTS[i].kind)], Props::default()),
            Item::Look(i) => {
                let mut props = Props::default();
                for &(p, v) in LOOKS[i].1 {
                    props.set(p, Time::ZERO, v);
                }
                look(vec![], props)
            }
            Item::Preset(i) => look(s.presets[i].effects.clone(), Props::default()),
            Item::Transition(i) => Drag::Transition(TransitionKind::ALL[i].0),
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
            Item::Look(_) => Icon::ColorWheels,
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
    all.extend((0..LOOKS.len()).map(|i| ("Colour looks".to_owned(), Item::Look(i))));
    all.extend(
        TransitionKind::ALL.iter().enumerate().map(|(i, t)| (format!("Transitions: {}", t.1), Item::Transition(i))),
    );
    let needle = s.search.trim().to_lowercase();
    let mut out: Vec<(String, Vec<Item>)> = vec![];
    for (group, item) in all {
        let shown = match s.show {
            Show::All => true,
            Show::Effects => matches!(item, Item::Effect(_) | Item::Preset(_)),
            Show::Looks => matches!(item, Item::Look(_)),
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

/// Puts effects and numbers on the selected video clips.
pub fn apply(app: &mut App, look: &LookDrag) {
    let s = app.ed.project().seq();
    let ids: Vec<ClipId> = app
        .sel
        .clips
        .iter()
        .filter(|&id| s.find(id).is_some_and(|(r, _)| r.kind == TrackKind::Video && s.track(r).is_some_and(|t| !t.lock)))
        .collect();
    if ids.is_empty() {
        app.toasts.warn("Select a clip on a video track first.");
        return;
    }
    app.ed.edit(&format!("Add {}", look.name.to_lowercase()), |p| {
        for &id in &ids {
            let Some(c) = p.seq_mut().clip_mut(id) else { continue };
            // a look replaces the one before
            if !look.props.0.is_empty() {
                c.props.0.retain(|k, _| !matches!(k.group(), qedit_core::Group::Color | qedit_core::Group::Wheels));
                c.props.0.extend(look.props.0.clone());
            }
            c.effects.extend(look.effects.iter().cloned());
        }
    });
}

/// Keeps effects under a name, listed in the library.
pub fn save_preset(app: &mut App, effects: Vec<Effect>) {
    let Some(first) = effects.first() else { return };
    let base = first.kind.meta().name;
    let taken = |n: &str| app.ui.effects.presets.iter().any(|p| p.name == n);
    let name = (1..).map(|i| format!("{base} {i}")).find(|n| !taken(n)).unwrap_or_default();
    app.toasts.good(format!("Saved as \"{name}\" in the effects library."));
    app.ui.effects.presets.push(Preset { name, effects });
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
    let preview = match item {
        Item::Effect(i) => Some(Preview::Effect(qedit_core::EFFECTS[i].kind)),
        Item::Transition(i) => Some(Preview::Transition(TransitionKind::ALL[i].0)),
        _ => None,
    };
    // moves while the mouse is on it
    let phase = if r.hovered() { (ui.input(|i| i.time) * 0.6).fract() as f32 } else { 0.5 };
    match preview.and_then(|p| effect_picture(ui.ctx(), p, phase)) {
        Some(tex) => {
            let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter().image(tex.id(), pic.shrink(2.0), all, egui::Color32::WHITE);
            if r.hovered() {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
            }
        }
        None => {
            let color = if r.hovered() { t.text } else { t.dim };
            w::icon_at(ui.painter(), item.icon(), Rect::from_center_size(pic.center(), vec2(24.0, 24.0)), color);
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
            if favourite { f.retain(|x| *x != key) } else { f.push(key.clone()) }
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
pub fn header(_app: &mut App, _ui: &mut Ui) {}

/// Commands of this panel.
pub const CMDS: &[Cmd] = &[];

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
        assert_eq!(count(&s), qedit_core::EFFECTS.len() + LOOKS.len() + TransitionKind::ALL.len());
        s.search = "wipe".into();
        assert_eq!(count(&s), 6);
        (s.search, s.show) = (String::new(), Show::Favourites);
        s.favourites.push("look:Noir".into());
        assert_eq!(groups(&s), [("Colour looks".to_owned(), vec![Item::Look(4)])]);
    }
}
