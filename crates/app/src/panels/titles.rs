//! Styles and titles: tiles drawn by the real text engine. Double-click applies to the selected texts or adds a
//! title at the playhead; tiles can be dragged to the timeline.
use crate::commands::{self, Cmd};
use crate::drag::{self, Drag, NewClip};
use crate::icons::Icon;
use crate::overlay::{self, Dialog};
use crate::panels::{Action, Panel};
use crate::theme::{self, theme};
use crate::widgets::{self as w, MenuItem};
use crate::App;
use egui::{Align, Color32, Id, Rect, Response, Sense, TextureHandle, TextureOptions, Ui, pos2, vec2};
use qedit_core::captions::{self, Style};
use qedit_core::edit::{self, Place};
use qedit_core::{Clip, ClipId, Color, Prop, Source, Text, TextAnim, Time, TrackKind, TrackRef, Word};
use qedit_render::animate;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// What the panel remembers.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// Own style picked last, what Delete removes.
    #[serde(skip)]
    picked: Option<String>,
    /// The new title whose text box should take the keyboard, with all of it selected.
    #[serde(skip)]
    pub(crate) type_into: Option<ClipId>,
    /// The saved styles, read once and after every change.
    #[serde(skip)]
    styles: Option<Vec<Style>>,
}

/// All caption styles, the user's own last.
pub(crate) fn styles(app: &mut App) -> Vec<Style> {
    app.ui.titles.styles.get_or_insert_with(captions::styles).clone()
}

/// Forgets the styles read, after one was saved or deleted.
fn reload(app: &mut App) {
    app.ui.titles.styles = None;
}

/// A title ready to use: its look and where it goes, as shares of the frame from its middle (y up).
struct Title {
    name: &'static str,
    text: Text,
    at: (f64, f64),
}

fn titles() -> Vec<Title> {
    let plain = |text: &str, size: f64| Text {
        text: text.into(),
        size,
        outline: 0.0,
        shadow: 6.0,
        ..Text::default()
    };
    let title = |name, text, at| Title { name, text, at };
    vec![
        title("Title", plain("Title", 10.0), (0.0, 0.0)),
        title("Large title", Text { upper: true, spacing: 6.0, ..plain("Large title", 13.0) }, (0.0, 0.0)),
        title("Subtitle", plain("Subtitle", 5.0), (0.0, -0.12)),
        title(
            "Lower third",
            Text {
                align: qedit_core::Align::Left,
                box_opacity: 75.0,
                box_color: Color::rgb(20, 22, 28),
                shadow: 0.0,
                anim_in: TextAnim::SlideUp,
                anim_out: TextAnim::Fade,
                ..plain("Name Surname\nWhat they do", 4.5)
            },
            (-0.26, -0.3),
        ),
        title(
            "Big word",
            Text { upper: true, outline: 7.0, shadow: 0.0, anim_in: TextAnim::Pop, ..plain("Wow", 24.0) },
            (0.0, 0.0),
        ),
        title(
            "Quote",
            Text {
                line_height: 120.0,
                anim_in: TextAnim::Fade,
                anim_out: TextAnim::Fade,
                ..plain("\u{201c}Words worth\nremembering\u{201d}", 6.5)
            },
            (0.0, 0.0),
        ),
    ]
}

/// A new text clip; `at` as in [`Title`].
fn element(p: &qedit_core::Project, name: &str, text: Text, at: (f64, f64), dur: Time) -> NewClip {
    let s = p.seq();
    let mut clip = Clip::new(ClipId(0), Source::Text(Box::new(text.clone())), Time::ZERO, dur);
    for (prop, v) in [(Prop::PosX, at.0 * f64::from(s.width)), (Prop::PosY, at.1 * f64::from(s.height))] {
        if v != 0.0 {
            clip.props.set(prop, Time::ZERO, v.round());
        }
    }
    NewClip { name: name.into(), source: clip.source, dur, props: clip.props, effects: vec![] }
}

/// Puts a new text clip at the playhead on the lowest free video track above the pictures there, selects it and
/// sends the keyboard to its text box.
fn add(app: &mut App, new: NewClip) {
    let at = app.fps().round(app.playhead);
    let end = at + new.dur;
    let label = format!("Add {}", new.name.to_lowercase());
    let id = app.ed.edit(&label, |p| {
        let video = &p.seq().video;
        let during = |c: &&Clip| c.start < end && c.end() > at;
        let picture = |c: &Clip| c.text().is_none();
        let above = video.iter().rposition(|t| t.clips.iter().filter(during).any(picture)).map_or(0, |i| i + 1);
        let free = (above..video.len()).find(|&i| !video[i].lock && !video[i].clips.iter().any(|c| during(&c)));
        let track = match free {
            Some(i) => TrackRef::video(i),
            None => edit::add_track(p, TrackKind::Video),
        };
        let clip = Clip {
            props: new.props.clone(),
            ..Clip::new(ClipId(0), new.source.clone(), at, new.dur)
        };
        edit::place(p, vec![(track, clip)], Place::Overwrite).first().copied()
    });
    if let Some(id) = id {
        app.sel.clear();
        app.sel.set_clips([id]);
        app.ui.titles.type_into = Some(id);
        app.dock.show_panel(Panel::Inspector);
        app.ui.inspector.tab = crate::panels::inspector::Tab::Text;
    }
}

fn still(app: &App) -> Time {
    Time::from_secs(app.settings.editing.still)
}

/// The selected text clips.
fn selected_texts(app: &App) -> Vec<ClipId> {
    let s = app.ed.project().seq();
    app.sel.clips.iter().filter(|&id| s.clip(id).is_some_and(|c| c.text().is_some())).collect()
}

/// Gives the selected texts a look, keeping their words.
fn restyle(app: &mut App, ids: &[ClipId], look: &Text) {
    let style = Style { name: String::new(), text: look.clone(), pos_y: 0.0, own: false };
    app.ed.edit("Change text style", |p| captions::apply_style(p, ids, &style, false));
}

type Textures = std::sync::Arc<parking_lot::Mutex<HashMap<u64, TextureHandle>>>;

/// Draws `text` as the engine renders it, shrunk to fit into `rect`. `time` moves animations and the highlighted
/// word; None shows it at rest.
fn draw(ui: &Ui, rect: Rect, text: &Text, time: Option<f64>) {
    const FRAME: (u32, u32) = (1920, 1080);
    const DUR: f64 = 2.4;
    let engine = qedit_render::text_engine();
    let mut text = text.clone();
    text.wrap = 0.0;
    let dur = Time::from_secs(DUR);
    // the tile's size decides the scale, so the outline stays crisp
    let (bw, bh) = engine.measure(&text, FRAME);
    let ppp = f64::from(ui.ctx().pixels_per_point());
    let scale = (f64::from(rect.width()) * 0.88 / bw.max(1.0))
        .min(f64::from(rect.height()) * 0.8 / bh.max(1.0))
        .min(f64::from(rect.height()) * 0.55 / (text.size * 10.8).max(1.0) * 2.2);
    let at = time.unwrap_or(if text.highlight { DUR * 0.4 } else { DUR * 0.5 });
    let p = engine.picture(&text, Time::from_secs(at), (Time::ZERO, dur), FRAME, scale * ppp);
    if p.width == 0 || p.height == 0 {
        return;
    }
    let cache = Id::unique("title textures");
    let kept = ui.ctx().data_mut(|d| d.get_temp_mut_or_default::<Textures>(cache).clone());
    let mut kept = kept.lock();
    if kept.len() > 300 {
        kept.clear();
    }
    let tex = kept.entry(p.id).or_insert_with(|| {
        let image = egui::ColorImage::from_rgba_premultiplied([p.width as usize, p.height as usize], &p.rgba);
        ui.ctx().load_texture("title", image, TextureOptions::LINEAR)
    });
    let m = time.map(|t| animate(&text, t, DUR - t, DUR));
    let (alpha, grow, down) = m.map_or((1.0, 1.0, 0.0), |m| (m.alpha, m.scale, m.down));
    let mut size = tex.resolution_vec2() / ppp as f32;
    size *= (rect.width() / size.x).min(rect.height() / size.y).min(1.0) * grow as f32;
    let center = rect.center() + vec2(0.0, down as f32 * rect.height() * 3.0);
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    let tint = Color32::WHITE.gamma_multiply(alpha as f32);
    ui.painter().with_clip_rect(rect).image(tex.id(), Rect::from_center_size(center, size), uv, tint);
}

/// What a text is shown on in previews: a mid-dark ground, as white and dark letters must both read on it.
fn ground(ui: &Ui, rect: Rect) {
    ui.painter().rect_filled(rect, theme::RADIUS, Color32::from_rgb(58, 62, 72));
}

/// A preview of a caption style with a short sentence.
pub(crate) fn preview(ui: &Ui, rect: Rect, look: &Text) {
    ground(ui, rect);
    let s = Time::from_secs;
    let mut text = Text { text: "This is how they look".into(), ..look.clone() };
    text.words = text
        .text
        .split_whitespace()
        .enumerate()
        .map(|(i, w)| Word { start: s(i as f64 * 0.4), end: s((i + 1) as f64 * 0.4), text: w.into() })
        .collect();
    draw(ui, rect, &text, None);
}

/// A tile with a picture of the look and its name below. While hovered, `moving` looks play.
pub(crate) fn tile(ui: &mut Ui, name: &str, look: &Text, size: egui::Vec2, moving: bool, on: bool) -> Response {
    let t = theme(ui);
    let (rect, r) = ui.allocate_exact_size(size, Sense::click_and_drag());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
    if !ui.is_rect_visible(rect) {
        return r;
    }
    let (label, picture) = w::cut_bottom(rect, 17.0);
    ground(ui, picture);
    let time = (moving && r.hovered()).then(|| {
        ui.ctx().request_repaint();
        ui.input(|i| i.time) % 2.4
    });
    draw(ui, picture, look, time);
    if on || r.hovered() || r.has_focus() {
        let color = if on { t.accent } else { t.dim };
        ui.painter().rect_stroke(picture, theme::RADIUS, (1.5, color), egui::StrokeKind::Inside);
    }
    let color = if r.hovered() || on { t.text } else { t.dim };
    w::text_in(ui.painter(), label, name, theme::small(), color, Align::Center);
    r
}

/// The animations a tile can give, as (name, how it comes in).
fn animations() -> impl Iterator<Item = (TextAnim, &'static str)> {
    TextAnim::ALL.into_iter()
}

/// Draws the panel into `ui`, which fills it.
pub fn show(app: &mut App, ui: &mut Ui) {
    let selected = selected_texts(app);
    let styles = styles(app);
    w::body(ui, "titles", |ui| {
        let width = ui.available_width();
        let columns = (width / 126.0).floor().max(1.0);
        let cell = ((width - (columns - 1.0) * 6.0) / columns).floor();
        let size = vec2(cell, (cell * 0.56).round() + 17.0);
        let grid = |ui: &mut Ui, f: &mut dyn FnMut(&mut Ui)| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 8.0);
                f(ui);
            });
        };
        w::Section::new("Titles").show(ui, |ui| {
            grid(ui, &mut |ui| {
                for title in titles() {
                    let r = tile(ui, title.name, &title.text, size, true, false);
                    let make = |app: &App| {
                        element(app.ed.project(), title.name, title.text.clone(), title.at, still(app))
                    };
                    drag::source(ui, &r, || Drag::New(Box::new(make(app))));
                    let r = r.on_hover_text("Double-click to add at the playhead, or drag to the timeline.");
                    if r.double_clicked() {
                        let new = make(app);
                        add(app, new);
                    }
                    r.context_menu(|ui| {
                        if MenuItem::new("Add at playhead").icon(Icon::Plus).show(ui).clicked() {
                            let new = make(app);
                            add(app, new);
                            ui.close();
                        }
                        let can = !selected.is_empty();
                        if MenuItem::new("Apply look to selected").enabled(can).show(ui).clicked() {
                            restyle(app, &selected, &title.text);
                            ui.close();
                        }
                    });
                }
            });
        });
        for own in [false, true] {
            let list: Vec<&Style> = styles.iter().filter(|s| s.own == own).collect();
            let name = if own { "My styles" } else { "Caption styles" };
            w::Section::new(name).show(ui, |ui| {
                if list.is_empty() {
                    w::note(ui, "Select a text and save its look to use it again.");
                    commands::cmd_text_button(ui, app, "style-save", "Save the selected look");
                }
                grid(ui, &mut |ui| {
                    for style in &list {
                        style_tile(app, ui, style, &selected, size);
                    }
                });
            });
        }
        w::Section::new("Animations").show(ui, |ui| {
            if selected.is_empty() {
                w::note(ui, "Select a text, then double-click how it should come in.");
            }
            let s = app.ed.project().seq();
            let lead = selected.last().and_then(|&id| s.clip(id)?.text()).map(|t| t.anim_in);
            grid(ui, &mut |ui| {
                for (kind, name) in animations() {
                    let look = Text {
                        text: "Hello there".into(),
                        size: 14.0,
                        anim_in: kind,
                        anim_out: kind,
                        ..Text::default()
                    };
                    let r = tile(ui, name, &look, size, true, lead == Some(kind));
                    if r.double_clicked() || r.clicked() && lead.is_some() {
                        let ids = selected.clone();
                        app.ed.edit("Change animation", |p| {
                            for &id in &ids {
                                if let Some(t) = p.seq_mut().clip_mut(id).and_then(|c| c.text_mut()) {
                                    t.anim_in = kind;
                                }
                            }
                        });
                    }
                }
            });
        });
    });
}

fn style_tile(app: &mut App, ui: &mut Ui, style: &Style, selected: &[ClipId], size: egui::Vec2) {
    let look = Text { text: "Caption".into(), size: 14.0, ..style.text.clone() };
    let on = style.own && app.ui.titles.picked.as_ref() == Some(&style.name);
    let r = tile(ui, &style.name, &look, size, true, on);
    if r.clicked() {
        app.ui.titles.picked = style.own.then(|| style.name.clone());
    }
    drag::source(ui, &r, || Drag::TextStyle {
        name: style.name.clone(),
        text: Box::new(Text { text: "Text".into(), ..style.text.clone() }),
    });
    let r = r.on_hover_text("Double-click to apply to the selected texts, or drag onto a clip.");
    let apply = |app: &mut App, place: bool| {
        app.ed.edit("Change text style", |p| captions::apply_style(p, selected, style, place));
    };
    let new = |app: &App| {
        let text = Text { text: "Text".into(), ..style.text.clone() };
        element(app.ed.project(), "text", text, (0.0, style.pos_y), still(app))
    };
    if r.double_clicked() {
        if selected.is_empty() {
            let new = new(app);
            add(app, new);
        } else {
            apply(app, false);
        }
    }
    r.context_menu(|ui| {
        let can = !selected.is_empty();
        if MenuItem::new("Apply to selected").enabled(can).show(ui).clicked() {
            apply(app, false);
            ui.close();
        }
        if MenuItem::new("Apply, and move to its place").enabled(can).show(ui).clicked() {
            apply(app, true);
            ui.close();
        }
        if MenuItem::new("Add at playhead").icon(Icon::Plus).show(ui).clicked() {
            let new = new(app);
            add(app, new);
            ui.close();
        }
        if style.own && MenuItem::new("Delete style").icon(Icon::Delete).danger().show(ui).clicked() {
            delete(app, &style.name);
            ui.close();
        }
    });
}

fn delete(app: &mut App, name: &str) {
    if let Err(e) = captions::delete_style(name) {
        log::error!("styles: {e:#}");
        app.toasts.error("The style could not be deleted.");
    }
    reload(app);
}

/// Asks for a name and keeps the selected text's look.
struct Save {
    name: String,
    text: Text,
    pos_y: f64,
}

impl Dialog for Save {
    fn title(&self) -> std::borrow::Cow<'static, str> {
        "Save text style".into()
    }
    fn width(&self) -> f32 {
        360.0
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        preview(ui, ui.available_rect_before_wrap().with_max_y(ui.cursor().top() + 70.0), &self.text);
        ui.add_space(78.0);
        w::row(ui, "Name", |ui| {
            let r = w::text_field(ui, &mut self.name, "My style");
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Name"));
            if ui.memory(|m| m.focused().is_none()) {
                r.request_focus();
            }
        });
        match overlay::buttons(ui, "Save", !self.name.trim().is_empty(), &["Cancel"]) {
            Some(0) => match captions::save_style(&self.name, &self.text, self.pos_y) {
                Ok(()) => {
                    reload(app);
                    false
                }
                Err(e) => {
                    app.toasts.error(format!("{e}"));
                    true
                }
            },
            None => true,
            _ => false,
        }
    }
}

/// Buttons at the right end of the panel's header, from right to left.
pub fn header(app: &mut App, ui: &mut Ui) {
    commands::cmd_button_small(ui, app, "style-save");
    commands::cmd_button_small(ui, app, "title-add");
}

/// Commands of this panel.
pub const CMDS: &[Cmd] = &[
    Cmd {
        id: "title-add",
        name: "Title",
        help: "Adds a title at the playhead, ready for typing.",
        menu: "Add",
        at: 100,
        icon: Some(Icon::Text),
        keys: &["T"],
        on: |app| app.start.is_none(),
        run: |app| {
            let text = Text { text: "Title".into(), ..titles().swap_remove(0).text };
            let new = element(app.ed.project(), "title", text, (0.0, 0.0), still(app));
            add(app, new);
        },
        ..Cmd::NEW
    },
    Cmd {
        id: "style-save",
        name: "Save text style…",
        help: "Keeps the look of the selected text under a name.",
        menu: "Captions",
        at: 600,
        icon: Some(Icon::Plus),
        on: |app| !selected_texts(app).is_empty(),
        run: |app| {
            let Some(id) = selected_texts(app).pop() else { return };
            let seq = app.ed.project().seq();
            let Some(clip) = seq.clip(id) else { return };
            let pos_y = clip.get(Prop::PosY, Time::ZERO) / f64::from(seq.height);
            let Some(text) = clip.text().cloned() else { return };
            app.open(Save { name: String::new(), text, pos_y });
        },
        ..Cmd::NEW
    },
];

/// Whether one of the common commands makes sense while this panel is the active one.
pub fn can(app: &App, what: Action) -> bool {
    match what {
        Action::Delete if app.ui.titles.picked.is_some() => true,
        _ => crate::panels::timeline::can(app, what),
    }
}

/// Carries it out; only called if [`can`] says so.
pub fn act(app: &mut App, what: Action) {
    match (what, app.ui.titles.picked.take()) {
        (Action::Delete, Some(name)) => delete(app, &name),
        _ => crate::panels::timeline::act(app, what),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    #[test]
    fn a_title_goes_above_the_pictures() {
        let mut app = testing::app(testing::sample());
        app.playhead = Time::from_secs(9.0);
        app.run("title-add");
        let id = app.sel.clips.lead().unwrap();
        let seq = app.ed.project().seq();
        let (track, _) = seq.find(id).unwrap();
        // V1 and V2 have pictures there, V3 captions in the same seconds
        assert_eq!(track.index, 3);
        assert_eq!(app.ui.titles.type_into, Some(id));
        app.playhead = Time::from_secs(20.0);
        app.run("title-add");
        let seq = app.ed.project().seq();
        // the logo on V2 starts within its five seconds
        assert_eq!(seq.find(app.sel.clips.lead().unwrap()).unwrap().0.index, 2);
    }
}
