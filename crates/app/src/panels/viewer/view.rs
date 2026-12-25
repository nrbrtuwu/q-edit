//! Where the frame is on the screen, how large, and the way from one to the other.
use crate::settings::Quality;
use egui::{Pos2, Rect, pos2, vec2};
use qedit_core::Rect as Part;

/// Points left free around the frame, so that handles at its edges can be grabbed.
const MARGIN: f64 = 9.0;
/// Pixels of the screen per pixel of the frame.
pub const ZOOMS: [f64; 6] = [0.25, 0.5, 1.0, 2.0, 4.0, 8.0];

/// How the frame lies in the viewer. Points of the frame are in its pixels, from its top left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// The room for the picture on the screen.
    pub area: Rect,
    pub frame: (f64, f64),
    /// Points on the screen per pixel of the frame.
    pub k: f64,
    pub ppp: f64,
    /// Where the frame's top left corner is on the screen.
    at: (f64, f64),
}

impl View {
    /// `zoom` as in [`ZOOMS`], None = the whole frame; `mid` = the point of the frame in the middle of the area.
    pub fn new(area: Rect, frame: (f64, f64), ppp: f32, zoom: Option<f64>, mid: (f64, f64)) -> View {
        View::make(area, frame, ppp, zoom, mid, MARGIN)
    }
    /// The whole frame as large as possible, up to the edges of the area: for full screen.
    pub fn filling(area: Rect, frame: (f64, f64), ppp: f32) -> View {
        View::make(area, frame, ppp, None, (0.0, 0.0), 0.0)
    }
    fn make(area: Rect, frame: (f64, f64), ppp: f32, zoom: Option<f64>, mid: (f64, f64), margin: f64) -> View {
        let ppp = ppp as f64;
        let fit = |room: f32, size: f64| (room as f64 - 2.0 * margin).max(8.0) / size.max(1.0);
        let k = zoom.map_or_else(
            || fit(area.width(), frame.0).min(fit(area.height(), frame.1)),
            |z| z / ppp,
        );
        let mid = if zoom.is_some() { mid } else { (frame.0 / 2.0, frame.1 / 2.0) };
        // on whole pixels, or the picture gets blurred
        let at = |c: f32, m: f64| ((c as f64 - m * k) * ppp).round() / ppp;
        let at = (at(area.center().x, mid.0), at(area.center().y, mid.1));
        View { area, frame, k, ppp, at }
    }
    /// Pixels of the screen per pixel of the frame.
    pub fn zoom(&self) -> f64 {
        self.k * self.ppp
    }
    pub fn to_screen(&self, p: (f64, f64)) -> Pos2 {
        pos2((self.at.0 + p.0 * self.k) as f32, (self.at.1 + p.1 * self.k) as f32)
    }
    pub fn to_frame(&self, p: Pos2) -> (f64, f64) {
        ((p.x as f64 - self.at.0) / self.k, (p.y as f64 - self.at.1) / self.k)
    }
    pub fn part_on_screen(&self, p: Part) -> Rect {
        Rect::from_min_max(self.to_screen((p.x, p.y)), self.to_screen((p.x + p.w, p.y + p.h)))
    }
    /// The frame on the screen, also what is outside of the area.
    pub fn rect(&self) -> Rect {
        self.part_on_screen(Part { x: 0.0, y: 0.0, w: self.frame.0, h: self.frame.1 })
    }
    /// The point of the frame in the middle of the area.
    pub fn mid(&self) -> (f64, f64) {
        self.to_frame(self.area.center())
    }
    /// Zoom and middle after zooming to `zoom` with the point under the mouse staying where it is.
    pub fn zoomed(&self, zoom: f64, mouse: Pos2) -> (f64, (f64, f64)) {
        let zoom = zoom.clamp(0.05, 16.0);
        let (p, off) = (self.to_frame(mouse), mouse - self.area.center());
        let k = zoom / self.ppp;
        (zoom, self.kept((p.0 - off.x as f64 / k, p.1 - off.y as f64 / k)))
    }
    /// A middle that keeps the frame in sight.
    pub fn kept(&self, mid: (f64, f64)) -> (f64, f64) {
        (mid.0.clamp(0.0, self.frame.0), mid.1.clamp(0.0, self.frame.1))
    }
    /// The part of the frame that is in view, in whole pixels, and the size to render it at: as large as it is shown,
    /// but never with more pixels than it has.
    pub fn wanted(&self, quality: Quality) -> (Part, (u32, u32)) {
        let (a, b) = (self.to_frame(self.area.min), self.to_frame(self.area.max));
        let cut = |a: f64, b: f64, full: f64| {
            let from = a.floor().clamp(0.0, full - 1.0);
            (from, b.ceil().clamp(from + 1.0, full) - from)
        };
        let ((x, w), (y, h)) = (cut(a.0, b.0, self.frame.0), cut(a.1, b.1, self.frame.1));
        let shown = self.zoom().min(1.0);
        let k = match quality {
            Quality::Auto => shown,
            Quality::Full => (shown * 2.0).min(1.0),
            Quality::Half => shown.min(0.5),
            Quality::Quarter => shown.min(0.25),
        };
        let px = |v: f64| (v * k).round().clamp(1.0, 8192.0) as u32;
        (Part { x, y, w, h }, (px(w), px(h)))
    }
}

/// A rectangle of this shape in the middle of another one, as large as possible.
pub fn inside(room: Rect, shape: f32) -> Rect {
    let w = room.width().min(room.height() * shape);
    Rect::from_center_size(room.center(), vec2(w, w / shape))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_go_to_the_screen_and_back() {
        let area = Rect::from_min_size(pos2(100.0, 50.0), vec2(818.0, 500.0));
        let v = View::new(area, (1920.0, 1080.0), 1.5, None, (0.0, 0.0));
        assert!((v.rect().center() - area.center()).length() < 1.0 && area.contains_rect(v.rect()));
        assert!((v.rect().width() - 800.0).abs() < 0.01);
        let p = v.to_frame(v.to_screen((300.0, 200.0)));
        assert!((p.0 - 300.0).abs() < 0.01 && (p.1 - 200.0).abs() < 0.01);
        let (part, size) = v.wanted(Quality::Auto);
        assert_eq!((part.w, part.h, size), (1920.0, 1080.0, (1200, 675)));
        assert_eq!(v.wanted(Quality::Quarter).1, (480, 270));
    }

    #[test]
    fn zooming_keeps_the_point_under_the_mouse() {
        let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 500.0));
        let v = View::new(area, (1920.0, 1080.0), 1.0, Some(1.0), (900.0, 600.0));
        let mouse = pos2(200.0, 100.0);
        let p = v.to_frame(mouse);
        let (zoom, mid) = v.zoomed(4.0, mouse);
        let v = View::new(area, v.frame, 1.0, Some(zoom), mid);
        assert!((v.to_screen(p) - mouse).length() <= 1.0);
        // only what is in view is rendered, with one pixel for each of the frame's
        let (part, size) = v.wanted(Quality::Auto);
        assert!(part.w <= 202.0 && size.0 as f64 == part.w && part.x > 0.0);
        // never out of sight
        assert_eq!(v.kept((-500.0, 5000.0)), (0.0, 1080.0));
    }
}
