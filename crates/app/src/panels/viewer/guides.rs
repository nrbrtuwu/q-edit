//! Lines over the picture that help to place things; they are never exported.
use super::view::{View, inside};
use crate::theme::{self, Theme};
use crate::widgets as w;
use egui::{Align, Color32, Painter, Rect, Stroke, StrokeKind, pos2, vec2};
use serde::{Deserialize, Serialize};

/// The app whose buttons and texts cover parts of a video.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cover {
    #[default]
    None,
    TikTok,
    Reels,
    Shorts,
}

impl Cover {
    pub const ALL: &[(Cover, &str)] = &[
        (Cover::None, "Off"),
        (Cover::TikTok, "TikTok"),
        (Cover::Reels, "Instagram Reels"),
        (Cover::Shorts, "YouTube Shorts"),
    ];
    pub fn name(self) -> &'static str {
        Self::ALL[self as usize].1
    }
    /// What the app needs for itself at the top, bottom, left and right of a video of 1080 x 1920.
    fn edges(self) -> [f32; 4] {
        match self {
            Cover::None => [0.0; 4],
            Cover::TikTok => [130.0, 484.0, 60.0, 140.0],
            Cover::Reels => [270.0, 670.0, 65.0, 65.0],
            Cover::Shorts => [288.0, 672.0, 48.0, 192.0],
        }
    }
}

/// Which ones are shown.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Guides {
    /// All of them; so that one key takes them away and brings them back.
    pub on: bool,
    pub thirds: bool,
    pub centre: bool,
    pub grid: bool,
    /// The parts every television shows: for pictures and for text.
    pub safe: bool,
    pub cover: Cover,
}

impl Default for Guides {
    fn default() -> Guides {
        Guides { on: true, thirds: false, centre: false, grid: false, safe: false, cover: Cover::None }
    }
}

impl Guides {
    /// Whether any is chosen.
    pub fn any(&self) -> bool {
        self.thirds || self.centre || self.grid || self.safe || self.cover != Cover::None
    }
    /// Places things snap to, as shares of the frame's width or height.
    pub fn snaps(&self) -> Vec<f64> {
        let mut v = vec![];
        if self.on && self.thirds {
            v.extend([1.0 / 3.0, 2.0 / 3.0]);
        }
        if self.on && self.safe {
            v.extend([0.035, 0.05, 0.95, 0.965]);
        }
        v
    }
}

/// Draws them over the picture.
pub fn draw(p: &Painter, view: &View, g: &Guides, t: &Theme) {
    if !g.on || !g.any() {
        return;
    }
    let r = view.rect();
    let p = &p.with_clip_rect(p.clip_rect().intersect(r));
    let line = |a, b, strong: bool| {
        // a dark line under the light one, to be seen on any picture
        p.line_segment([a, b], Stroke::new(2.5, Color32::from_black_alpha(50)));
        p.line_segment([a, b], Stroke::new(1.0, Color32::from_white_alpha(if strong { 170 } else { 105 })));
    };
    let across = |x: f32, strong| {
        let x = r.left() + r.width() * x;
        line(pos2(x, r.top()), pos2(x, r.bottom()), strong);
    };
    let down = |y: f32, strong| {
        let y = r.top() + r.height() * y;
        line(pos2(r.left(), y), pos2(r.right(), y), strong);
    };
    if g.grid {
        // squares, about twelve along the longer side
        let cell = r.width().max(r.height()) / 12.0;
        let half = |full: f32| (full / 2.0 / cell).floor() as i32;
        for i in -half(r.width())..=half(r.width()) {
            across(0.5 + i as f32 * cell / r.width(), false);
        }
        for i in -half(r.height())..=half(r.height()) {
            down(0.5 + i as f32 * cell / r.height(), false);
        }
    }
    if g.thirds {
        for v in [1.0 / 3.0, 2.0 / 3.0] {
            across(v, false);
            down(v, false);
        }
    }
    if g.centre {
        across(0.5, true);
        down(0.5, true);
    }
    if g.safe {
        for (share, name) in [(0.035, "Picture"), (0.05, "Text")] {
            let q = r.shrink2(r.size() * share);
            p.rect_stroke(q, 0.0, Stroke::new(2.5, Color32::from_black_alpha(50)), StrokeKind::Middle);
            p.rect_stroke(q, 0.0, Stroke::new(1.0, Color32::from_white_alpha(140)), StrokeKind::Middle);
            if name == "Text" && r.width() > 260.0 {
                tag(p, pos2(q.left() + 6.0, q.top() + 6.0), "Safe for text", t);
            }
        }
    }
    if g.cover != Cover::None {
        let phone = if r.width() > r.height() { inside(r, 9.0 / 16.0) } else { r };
        let k = phone.width() / 1080.0;
        let [a, b, c, d] = g.cover.edges().map(|v| v * k);
        let free = Rect::from_min_max(
            phone.min + vec2(c, a.min(phone.height() * 0.4)),
            phone.max - vec2(d, b.min(phone.height() * 0.4)),
        );
        let shade = Color32::from_rgba_unmultiplied(229, 83, 75, 46);
        for q in around(phone, free) {
            p.rect_filled(q, 0.0, shade);
        }
        p.rect_stroke(free, 0.0, Stroke::new(1.0, Color32::from_white_alpha(170)), StrokeKind::Middle);
        if phone.width() > 120.0 {
            tag(p, free.min + vec2(6.0, 6.0), g.cover.name(), t);
        }
    }
}

/// The four pieces of `outer` that aren't in `inner`.
pub fn around(outer: Rect, inner: Rect) -> [Rect; 4] {
    let (o, i) = (outer, inner);
    [
        Rect::from_min_max(o.min, pos2(o.right(), i.top())),
        Rect::from_min_max(pos2(o.left(), i.bottom()), o.max),
        Rect::from_min_max(pos2(o.left(), i.top()), pos2(i.left(), i.bottom())),
        Rect::from_min_max(pos2(i.right(), i.top()), pos2(o.right(), i.bottom())),
    ]
}

/// A small text on a dark ground that can be read on any picture.
pub fn tag(p: &Painter, at: egui::Pos2, text: &str, _: &Theme) -> Rect {
    let width = w::text_width(p, text, theme::small()) + 12.0;
    let rect = Rect::from_min_size(at, vec2(width, 18.0));
    p.rect_filled(rect, theme::RADIUS, Color32::from_black_alpha(165));
    w::text_in(p, rect.shrink2(vec2(6.0, 0.0)), text, theme::small(), Color32::from_gray(235), Align::Min);
    rect
}
