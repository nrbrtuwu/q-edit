//! Where the picture of a clip is. The renderer, the outline in the viewer and clicks on the picture
//! all use these numbers. Everything is in pixels of the sequence, from its top left corner, y down.
use crate::scene::{Content, Layer, layer_of};
use qedit_core::{ClipId, Project, SeqId, Source, Time, TrackRef};

/// A turned rectangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// Its centre.
    pub x: f64,
    pub y: f64,
    /// Its size before turning.
    pub w: f64,
    pub h: f64,
    /// Degrees, clockwise.
    pub turn: f64,
}

impl Place {
    /// From the picture's own pixels (0, 0 = its centre, not turned) to the sequence.
    pub fn to_frame(&self, x: f64, y: f64) -> (f64, f64) {
        let (s, c) = self.turn.to_radians().sin_cos();
        (self.x + c * x - s * y, self.y + s * x + c * y)
    }
    /// The other way round.
    pub fn from_frame(&self, x: f64, y: f64) -> (f64, f64) {
        let (s, c) = self.turn.to_radians().sin_cos();
        let (x, y) = (x - self.x, y - self.y);
        (c * x + s * y, c * y - s * x)
    }
    /// Corners: top left, top right, bottom right, bottom left (before turning).
    pub fn quad(&self) -> [(f64, f64); 4] {
        let (w, h) = (self.w / 2.0, self.h / 2.0);
        [(-w, -h), (w, -h), (w, h), (-w, h)].map(|(x, y)| self.to_frame(x, y))
    }
    pub fn contains(&self, x: f64, y: f64) -> bool {
        let (x, y) = self.from_frame(x, y);
        x.abs() <= self.w / 2.0 && y.abs() <= self.h / 2.0
    }
}

/// How a picture is moved, grown and turned, independent of its size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    /// From the centre of the frame, y down.
    pub pos: (f64, f64),
    /// 1.0 = as large as fitted into the frame.
    pub scale: (f64, f64),
    pub turn: f64,
    /// The point it turns and grows around, as a share of its size from its centre, y down.
    pub anchor: (f64, f64),
}

impl Motion {
    /// The place of a picture that is `size` large at 100 %. The anchor alone moves nothing: at 100 %
    /// and 0 degrees a picture is in the middle of the frame wherever its anchor is.
    pub fn place(&self, frame: (f64, f64), size: (f64, f64)) -> Place {
        let (ax, ay) = (self.anchor.0 * size.0, self.anchor.1 * size.1);
        let (s, c) = self.turn.to_radians().sin_cos();
        let (gx, gy) = (ax * self.scale.0, ay * self.scale.1);
        Place {
            x: frame.0 / 2.0 + self.pos.0 + ax - (c * gx - s * gy),
            y: frame.1 / 2.0 + self.pos.1 + ay - (s * gx + c * gy),
            w: size.0 * self.scale.0,
            h: size.1 * self.scale.1,
            turn: self.turn,
        }
    }
}

/// The size a picture has at zoom 100 %: as large as possible, but completely in the frame. When it
/// is less than a pixel short of filling the frame it fills it, so no thin line shows.
pub fn fit(size: (f64, f64), frame: (f64, f64)) -> (f64, f64) {
    if size.0 <= 0.0 || size.1 <= 0.0 {
        return frame;
    }
    let k = (frame.0 / size.0).min(frame.1 / size.1);
    let fill = |v: f64, full: f64| if (full - v).abs() < 1.0 { full } else { v };
    (fill(size.0 * k, frame.0), fill(size.1 * k, frame.1))
}

/// Size of a layer's content at zoom 100 %. That of a text comes from the text engine.
pub(crate) fn natural_size(l: &Layer, frame: (f64, f64)) -> (f64, f64) {
    match &l.content {
        Content::Text { text, .. } => crate::text_engine().measure(text, (frame.0 as u32, frame.1 as u32)),
        _ => l.size,
    }
}

fn place_of(p: &Project, seq: SeqId, clip: ClipId, t: Time) -> Option<(Layer, Place)> {
    let s = p.sequence(seq)?;
    let frame = (s.width as f64, s.height as f64);
    let l = layer_of(p, seq, clip, t)?;
    let place = l.motion.place(frame, natural_size(&l, frame));
    Some((l, place))
}

/// Corners of the visible part of a clip's picture at t: top left, top right, bottom right, bottom
/// left of the unturned picture. None when it isn't on screen then, or has no picture.
pub fn clip_quad(p: &Project, seq: SeqId, clip: ClipId, t: Time) -> Option<[(f64, f64); 4]> {
    let (l, place) = place_of(p, seq, clip, t)?;
    let m = &l.mask;
    let (x0, x1) = ((m.left - 0.5) * place.w, (0.5 - m.right) * place.w);
    let (y0, y1) = ((m.top - 0.5) * place.h, (0.5 - m.bottom) * place.h);
    Some([(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|(x, y)| place.to_frame(x, y)))
}

/// The whole picture, also what is cropped away.
pub fn clip_place(p: &Project, seq: SeqId, clip: ClipId, t: Time) -> Option<Place> {
    place_of(p, seq, clip, t).map(|(_, place)| place)
}

/// The way between the frame and a clip's own picture, for masks: "picture pixels" are those of the sequence at a zoom of
/// 100 %, from the picture's middle, before it is flipped.
#[derive(Clone, Copy, Debug)]
pub struct PictureSpace {
    pub place: Place,
    /// The picture at a zoom of 100 %.
    pub size: (f64, f64),
    flip: (f64, f64),
}

impl PictureSpace {
    fn scale(&self) -> (f64, f64) {
        let part = |v: f64, of: f64| (v / of.max(1e-6)).max(1e-6);
        (part(self.place.w, self.size.0), part(self.place.h, self.size.1))
    }
    pub fn to_frame(&self, p: (f64, f64)) -> (f64, f64) {
        let k = self.scale();
        self.place.to_frame(p.0 * k.0 * self.flip.0, p.1 * k.1 * self.flip.1)
    }
    pub fn from_frame(&self, p: (f64, f64)) -> (f64, f64) {
        let (k, p) = (self.scale(), self.place.from_frame(p.0, p.1));
        (p.0 / k.0 * self.flip.0, p.1 / k.1 * self.flip.1)
    }
    /// Pixels of the frame per picture pixel.
    pub fn zoom(&self) -> f64 {
        let k = self.scale();
        (k.0 * k.1).sqrt()
    }
}

/// None when the clip isn't on screen at t, or has no picture.
pub fn clip_space(p: &Project, seq: SeqId, clip: ClipId, t: Time) -> Option<PictureSpace> {
    let (l, place) = place_of(p, seq, clip, t)?;
    let s = p.sequence(seq)?;
    let way = |f: bool| if f { -1.0 } else { 1.0 };
    let size = natural_size(&l, (s.width as f64, s.height as f64));
    Some(PictureSpace { place, size, flip: (way(l.flip.0), way(l.flip.1)) })
}

/// The point a clip turns and grows around.
pub fn clip_anchor(p: &Project, seq: SeqId, clip: ClipId, t: Time) -> Option<(f64, f64)> {
    let (l, place) = place_of(p, seq, clip, t)?;
    let a = l.motion.anchor;
    Some(place.to_frame(a.0 * place.w, a.1 * place.h))
}

/// The topmost clip whose picture is at a point, for clicks. Adjustment layers and locked tracks let
/// clicks through.
pub fn clip_at(p: &Project, seq: SeqId, t: Time, point: (f64, f64)) -> Option<ClipId> {
    let s = p.sequence(seq)?;
    let tracks = s.video.iter().enumerate().rev();
    tracks.filter(|(i, track)| !track.lock && s.audible(TrackRef::video(*i))).find_map(|(_, track)| {
        let c = track.at(t)?;
        if c.source == Source::Adjustment {
            return None;
        }
        let q = clip_quad(p, seq, c.id, t)?;
        // inside when it is on the same side of all four edges
        let side = |i: usize| {
            let (a, b) = (q[i], q[(i + 1) % 4]);
            (b.0 - a.0) * (point.1 - a.1) - (b.1 - a.1) * (point.0 - a.0)
        };
        if !(0..4).all(|i| side(i) >= 0.0) {
            return None;
        }
        let masks: Vec<_> =
            c.masks.iter().filter(|m| m.on && !c.mask_effects).map(|m| m.now(c.source_time(t))).collect();
        let shown = masks.is_empty()
            || clip_space(p, seq, c.id, t)
                .is_none_or(|s| qedit_core::masks_show(&masks, s.from_frame(point), s.size));
        shown.then_some(c.id)
    })
}
