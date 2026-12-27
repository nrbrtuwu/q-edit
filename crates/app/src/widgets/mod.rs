//! q-edit's own controls. Panels use these instead of egui's plain ones, so that everything looks and behaves alike.
//! `docs/UI.md` lists them all with an example each.
//!
//! What changes a value returns an [`Edit`], which also says when a drag starts and ends: `app.change()` turns that
//! into one step in the history.
mod button;
mod choice;
mod color;
mod fields;
mod lists;
mod menu;
mod parts;
mod text;

pub use button::*;
pub use choice::*;
pub use color::*;
pub use fields::*;
pub use lists::*;
pub use menu::*;
pub use parts::*;
pub use text::*;

use crate::icons::Icon;
use crate::theme::{self, Theme, theme};
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{
    Align, Color32, Context, CornerRadius, FontId, Id, Painter, Pos2, Rect, Response, Sense, Stroke,
    StrokeKind, TextureHandle, TextureOptions, Ui, UiBuilder, pos2, vec2,
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// What a control did in this frame.
#[derive(Clone, Debug)]
pub struct Edit {
    pub response: Response,
    /// A drag begins with this change.
    pub started: bool,
    /// The value is another one now.
    pub changed: bool,
    /// The change is complete (the mouse button was let go, Enter was pressed).
    pub ended: bool,
}

impl Edit {
    /// For controls that change in one go, like a check box.
    pub fn at_once(response: Response) -> Edit {
        let changed = response.changed();
        Edit { response, started: changed, changed, ended: changed }
    }
    /// Two controls for the same value.
    pub fn or(self, o: Edit) -> Edit {
        Edit {
            started: self.started || o.started,
            changed: self.changed || o.changed,
            ended: self.ended || o.ended,
            response: self.response.union(o.response),
        }
    }
}

/// What the widgets remember from one run to the next. The program keeps it in its state file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    /// Sections that were opened or folded by hand.
    pub open: BTreeMap<String, bool>,
    /// Places of splitters.
    pub sizes: BTreeMap<String, f32>,
    /// Colours used last, newest first.
    pub colors: Vec<qedit_core::Color>,
}

/// Reads or changes what the widgets remember.
pub fn kept<R>(ctx: &Context, f: impl FnOnce(&mut Kept) -> R) -> R {
    let all = ctx.data_mut(|d| d.get_temp_mut_or_default::<Arc<Mutex<Kept>>>(Id::unique("kept")).clone());
    let mut all = all.lock();
    f(&mut all)
}

/// How far something has faded in, 0..1.
pub fn fade(ui: &Ui, id: Id, on: bool) -> f32 {
    let time = theme(ui).anim;
    if time <= 0.0 { f32::from(on) } else { ui.ctx().animate_bool_with_time(id, on, time) }
}

/// The fill of something that can be pressed: `rest` fades to `hover`, `down` shows at once.
pub fn react(ui: &Ui, r: &Response, rest: Color32, hover: Color32, down: Color32) -> Color32 {
    let h = fade(ui, r.id.with("hover"), r.hovered() || r.dragged());
    if r.is_pointer_button_down_on() && ui.is_enabled() { down } else { theme::mix(rest, hover, h) }
}

/// Shows where the keyboard is.
pub fn focus_ring(ui: &Ui, r: &Response, rect: Rect, radius: CornerRadius) {
    if r.has_focus() {
        let line = Stroke::new(1.5, theme(ui).accent);
        ui.painter().rect_stroke(rect.expand(1.0), radius, line, StrokeKind::Outside);
    }
}

/// One line of text within a rectangle, vertically in its middle, cut with an ellipsis if it is too long. True if it
/// was cut.
pub fn text_in(
    p: &Painter,
    rect: Rect,
    text: impl Into<String>,
    font: FontId,
    color: Color32,
    align: Align,
) -> bool {
    let mut job = LayoutJob::single_section(text.into(), TextFormat::simple(font, color));
    job.wrap = TextWrapping {
        max_width: rect.width().max(0.0),
        max_rows: 1,
        break_anywhere: true,
        ..Default::default()
    };
    let g = p.layout_job(job);
    let x = match align {
        Align::Min => rect.left(),
        Align::Center => rect.center().x - g.size().x / 2.0,
        Align::Max => rect.right() - g.size().x,
    };
    let (cut, y) = (g.elided, middle(p, rect, g.size().y));
    p.galley(pos2(x, y), g, color);
    cut
}

/// Where a line of text of this height starts so that its capitals are in the middle of the rectangle, on a whole pixel.
pub fn middle(p: &Painter, rect: Rect, height: f32) -> f32 {
    let ppp = p.pixels_per_point();
    ((rect.center().y - height * 0.548) * ppp).round() / ppp
}

/// Width of a line of text.
pub fn text_width(p: &Painter, text: &str, font: FontId) -> f32 {
    p.layout_no_wrap(text.to_owned(), font, Color32::PLACEHOLDER).size().x
}

/// Draws into a part of the panel: `f` gets a `Ui` that fills the rectangle and can't draw outside it.
pub fn at<R>(ui: &mut Ui, rect: Rect, f: impl FnOnce(&mut Ui) -> R) -> R {
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
    child.shrink_clip_rect(rect);
    f(&mut child)
}

/// An id that stays the same whatever else is drawn: from the name, and how many of that name came before it in `ui`.
/// egui numbers what is drawn one by one. When a reset button appears above a slider that is being dragged, everything
/// below gets another number, and the slider doesn't know any more that it is the one being dragged.
pub(crate) fn steady_id(ui: &Ui, name: &str) -> Id {
    let id = ui.scope_id().with(("steady", name));
    let pass = ui.ctx().cumulative_pass_nr();
    let n = ui.data_mut(|d| {
        let last = d.get_temp_mut_or_insert_with(id, || (pass, 0_u32));
        *last = if last.0 == pass { (pass, last.1 + 1) } else { (pass, 1) };
        last.1
    });
    id.with(n)
}

/// Cuts a strip off the top, left ... of a rectangle: (strip, rest).
pub fn cut_top(r: Rect, h: f32) -> (Rect, Rect) {
    r.split_top_bottom_at_y((r.top() + h).min(r.bottom()))
}
pub fn cut_bottom(r: Rect, h: f32) -> (Rect, Rect) {
    let (rest, strip) = r.split_top_bottom_at_y((r.bottom() - h).max(r.top()));
    (strip, rest)
}
pub fn cut_left(r: Rect, w: f32) -> (Rect, Rect) {
    r.split_left_right_at_x((r.left() + w).min(r.right()))
}
pub fn cut_right(r: Rect, w: f32) -> (Rect, Rect) {
    let (rest, strip) = r.split_left_right_at_x((r.right() - w).max(r.left()));
    (strip, rest)
}

type IconCache = Arc<Mutex<HashMap<(Icon, u32), TextureHandle>>>;

/// Draws an icon in the middle of a rectangle, as large as its width, exactly on the pixels of the screen.
pub fn icon_at(p: &Painter, icon: Icon, rect: Rect, color: Color32) {
    let ppp = p.pixels_per_point();
    let px = (rect.width() * ppp).round().max(1.0);
    let ctx = p.ctx();
    let cache = ctx.data_mut(|d| d.get_temp_mut_or_default::<IconCache>(Id::unique("icons")).clone());
    let texture =
        cache.lock().entry((icon, px as u32)).or_insert_with(|| draw_icon(ctx, icon, px as u32)).id();
    let min: Pos2 = ((rect.center().to_vec2() * ppp - vec2(px, px) / 2.0).round() / ppp).to_pos2();
    let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    p.image(texture, Rect::from_min_size(min, vec2(px, px) / ppp), all, color);
}

fn draw_icon(ctx: &Context, icon: Icon, px: u32) -> TextureHandle {
    // QEDIT_ICONS=folder shows changed files without building anew
    let changed = std::env::var_os("QEDIT_ICONS").filter(|_| cfg!(debug_assertions));
    let changed = changed
        .and_then(|d| std::fs::read(std::path::Path::new(&d).join(format!("{}.svg", icon.name()))).ok());
    let mask = changed.map_or_else(|| icon.mask(px), |svg| crate::icons::fitted(&svg, px));
    let white = mask.into_iter().map(Color32::from_white_alpha).collect();
    let image = egui::ColorImage::new([px as usize; 2], white);
    ctx.load_texture(icon.name(), image, TextureOptions::LINEAR)
}

/// An icon as part of a layout; usual sizes are 16 and 20.
pub fn icon(ui: &mut Ui, icon: Icon, size: f32, color: Color32) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    icon_at(ui.painter(), icon, rect, color);
    r
}

/// Tells the status bar what can be done with what is under the mouse. Call it while that is hovered.
pub fn hint(ctx: &Context, text: impl Into<String>) {
    let now = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(Id::unique("hint"), (now, text.into())));
}

/// The hint of this frame or the one before.
pub(crate) fn current_hint(ctx: &Context) -> Option<String> {
    let (at, text): (u64, String) = ctx.data(|d| d.get_temp(Id::unique("hint")))?;
    (at + 1 >= ctx.cumulative_pass_nr()).then_some(text)
}

/// A thin line across the panel.
pub fn separator(ui: &mut Ui) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, theme(ui).line_soft);
}

/// Fill and outline of a field to type or drag in.
pub(crate) fn well(ui: &Ui, rect: Rect, r: &Response, t: &Theme, active: bool) {
    let line = if active {
        t.accent
    } else {
        theme::mix(t.line, t.faint, fade(ui, r.id.with("line"), r.hovered()) * 0.7)
    };
    ui.painter().rect(rect, theme::RADIUS, t.input, Stroke::new(1.0, line), StrokeKind::Inside);
}

const ROW_LABEL: &str = "row label";

/// The name of a control: its own, or the label of the row it is in.
pub(crate) fn name_of(ui: &Ui, own: &str) -> String {
    if !own.is_empty() {
        return own.to_owned();
    }
    ui.data(|d| d.get_temp::<String>(Id::unique(ROW_LABEL))).unwrap_or_default()
}

pub(crate) fn set_row_label(ui: &Ui, label: &str) {
    ui.data_mut(|d| d.insert_temp(Id::unique(ROW_LABEL), label.to_owned()));
}
