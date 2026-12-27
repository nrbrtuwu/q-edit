//! Dragging things from one panel to another. A panel starts it with [`source`]; the one under the mouse asks [`over`]
//! what is coming and [`dropped`] when it is let go. Files from Explorer arrive the same way, as [`Drag::Files`].
use crate::App;
use crate::icons::Icon;
use crate::theme::{self, theme};
use egui::{Context, DragAndDrop, Id, LayerId, Order, Rect, Response, Ui, pos2, vec2};
use qedit_core::{Effect, Media, MediaId, MediaKind, Project, Props, Source, Text, Time, TransitionKind};
use std::path::PathBuf;
use std::sync::Arc;

/// What is being dragged.
#[derive(Clone, Debug, PartialEq)]
pub enum Drag {
    /// From Explorer: import them, then go on as with Media.
    Files(Vec<PathBuf>),
    /// From the media panel, or from the source viewer, where it can be only the picture or only the sound. The in and
    /// out marks of the media count.
    Media { ids: Vec<MediaId>, part: Part },
    /// Parts of files that may not be in the project yet: sound effects, shots of a film. A new file goes into `bin`.
    Parts { name: String, bin: Option<String>, parts: Vec<FilePart> },
    /// A clip without a file: title, colour, adjustment layer, blur box, another sequence.
    New(Box<NewClip>),
    /// Effects and numbers to add to the clip they are dropped on: an effect, a colour look, a LUT.
    Look(Box<LookDrag>),
    /// For the cut or the clip's end it is dropped on.
    Transition(TransitionKind),
    /// The appearance of a text (not its words), for the text clip it is dropped on.
    TextStyle { name: String, text: Box<Text> },
}

/// A file, or what is between two places in it. The file is known to the project by its path.
#[derive(Clone, Debug, PartialEq)]
pub struct FilePart {
    pub media: Media,
    pub part: Option<(Time, Time)>,
}

/// Which side of a media file is dragged.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Part {
    #[default]
    Both,
    Picture,
    Sound,
}

/// A clip that is still to be made; it gets its id where it is dropped.
#[derive(Clone, Debug, PartialEq)]
pub struct NewClip {
    pub name: String,
    pub source: Source,
    pub dur: Time,
    pub props: Props,
    pub effects: Vec<Effect>,
}

/// Something to put on an existing clip.
#[derive(Clone, Debug, PartialEq)]
pub struct LookDrag {
    pub name: String,
    pub props: Props,
    pub effects: Vec<Effect>,
}

impl Drag {
    /// Icon and text of the tag at the mouse.
    pub fn label(&self, p: &Project) -> (Icon, String) {
        let count = |n: usize, one: String| if n == 1 { one } else { format!("{n} items") };
        match self {
            Drag::Files(f) => {
                let first = f.first().and_then(|p| p.file_name()).unwrap_or_default();
                (Icon::File, count(f.len(), first.to_string_lossy().into()))
            }
            Drag::Media { ids, part } => {
                let m = ids.first().and_then(|id| p.media(*id));
                let icon = match (part, m.map(|m| m.kind)) {
                    (Part::Sound, _) | (_, Some(MediaKind::Audio)) => Icon::Audio,
                    (_, Some(MediaKind::Image)) => Icon::Image,
                    _ => Icon::Video,
                };
                (icon, count(ids.len(), m.map_or_else(String::new, |m| m.name.clone())))
            }
            Drag::Parts { name, parts, .. } => {
                let sound = parts.first().is_some_and(|p| p.media.kind == MediaKind::Audio);
                (if sound { Icon::Audio } else { Icon::Video }, count(parts.len(), name.clone()))
            }
            Drag::New(c) => (clip_icon(&c.source), c.name.clone()),
            Drag::Look(l) => (Icon::Effects, l.name.clone()),
            Drag::Transition(k) => (Icon::Transition, k.name().into()),
            Drag::TextStyle { name, .. } => (Icon::Text, name.clone()),
        }
    }
}

/// The icon for a kind of clip.
pub fn clip_icon(source: &Source) -> Icon {
    match source {
        Source::Media { .. } => Icon::Video,
        Source::Text(t) if t.caption => Icon::Caption,
        Source::Text(_) => Icon::Text,
        Source::Solid { .. } => Icon::Solid,
        Source::Hide { .. } => Icon::BlurBox,
        Source::Adjustment => Icon::Adjustment,
        Source::Sequence { .. } => Icon::Sequence,
    }
}

/// Call for a widget that can be dragged somewhere (it needs `Sense::click_and_drag()` or `Sense::drag()`).
pub fn source(ui: &Ui, r: &Response, what: impl FnOnce() -> Drag) {
    if r.drag_started_by(egui::PointerButton::Primary) {
        DragAndDrop::set_payload(ui.ctx(), what());
    }
}

/// What is being dragged anywhere right now.
pub fn active(ctx: &Context) -> Option<Arc<Drag>> {
    DragAndDrop::payload::<Drag>(ctx)
}

fn reaches(ui: &Ui, rect: Rect) -> bool {
    ui.rect_contains_pointer(rect)
}

/// What is being dragged over this area.
pub fn over(ui: &Ui, rect: Rect) -> Option<Arc<Drag>> {
    active(ui.ctx()).filter(|_| reaches(ui, rect))
}

/// What was let go over this area in this frame. The first one who asks gets it.
pub fn dropped(ui: &Ui, rect: Rect) -> Option<Drag> {
    let here = ui.input(|i| i.pointer.any_released()) && over(ui, rect).is_some();
    let d = here.then(|| DragAndDrop::take_payload::<Drag>(ui.ctx())).flatten()?;
    Some(Arc::try_unwrap(d).unwrap_or_else(|d| (*d).clone()))
}

/// Says next to the mouse what letting go would do here ("Insert on V2"). Call it in every frame.
pub fn say(ui: &Ui, text: impl Into<String>) {
    let frame = ui.ctx().cumulative_pass_nr();
    ui.ctx().data_mut(|d| d.insert_temp(Id::unique("drag says"), (frame, text.into())));
}

/// Draws the tag at the mouse; the window calls it after the panels.
pub(crate) fn show_tag(app: &App, ui: &Ui) {
    let Some(d) = active(ui.ctx()) else { return };
    let Some(mouse) = ui.input(|i| i.pointer.latest_pos()) else { return };
    let t = theme(ui);
    let said: Option<(u64, String)> = ui.ctx().data(|d| d.get_temp(Id::unique("drag says")));
    let said = said.filter(|(f, _)| *f == ui.ctx().cumulative_pass_nr()).map(|s| s.1);
    let (icon, name) = d.label(app.ed.project());
    let p = ui.ctx().layer_painter(LayerId::new(Order::Tooltip, Id::unique("drag tag")));
    let name: String =
        if name.chars().count() > 34 { name.chars().take(33).chain(['…']).collect() } else { name };
    let title = p.layout_no_wrap(name, theme::body(), t.text);
    let help = said.map(|s| p.layout_no_wrap(s, theme::small(), t.accent));
    let w = 34.0 + title.size().x.max(help.as_ref().map_or(0.0, |g| g.size().x)) + 10.0;
    let h = if help.is_some() { 42.0 } else { 28.0 };
    let screen = ui.ctx().content_rect();
    let mut at = mouse + vec2(14.0, 14.0);
    at.x = at.x.min(screen.right() - w - 4.0);
    at.y = at.y.min(screen.bottom() - h - 4.0);
    let rect = Rect::from_min_size(at, vec2(w, h));
    p.add(theme::popup_frame(&t).shadow.as_shape(rect, theme::RADIUS_BIG));
    let line = egui::Stroke::new(1.0, t.line);
    p.rect(rect, theme::RADIUS_BIG, t.popup, line, egui::StrokeKind::Inside);
    let icon_at = Rect::from_min_size(pos2(at.x + 9.0, at.y + 6.0), vec2(16.0, 16.0));
    crate::widgets::icon_at(&p, icon, icon_at, t.dim);
    p.galley(pos2(at.x + 32.0, at.y + 14.0 - title.size().y / 2.0), title, t.text);
    if let Some(g) = help {
        p.galley(pos2(at.x + 32.0, at.y + 23.0), g, t.accent);
    }
}
