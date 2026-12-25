//! Where things are: times to points and back, the rows of the tracks, zooming, scrolling. No drawing, no input.
use crate::settings::{self, Ruler, TimeStyle};
use egui::{Rangef, Rect, pos2};
use qedit_core::{Clip, Fps, Project, Source, Time, Track, TrackKind, TrackRef, clock, timecode};

/// Height of the ruler with the lane for marks below the times.
pub(super) const RULER: f32 = 37.0;
/// Height of the overview at the bottom.
pub(super) const BAR: f32 = 17.0;
/// Height of the bar between video and audio tracks.
pub(super) const DIVIDER: f32 = 5.0;
/// Empty room beyond the outermost tracks: what is dropped there gets a track of its own.
pub(super) const SPARE: f32 = 24.0;
pub(super) const MIN_TRACK: f32 = 24.0;
/// How low tracks get in a panel that is only a strip, as in the colour workspace.
const LEAST_TRACK: f32 = 16.0;
/// Height of tracks that only have text.
const TEXT_TRACK: f32 = 34.0;
pub(super) const MAX_TRACK: f32 = 240.0;

/// The part of a sequence that is seen. Every sequence keeps its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct View {
    /// Points per second.
    pub zoom: f64,
    /// Seconds at the left edge.
    pub left: f64,
    /// How far the video tracks are scrolled up and the audio tracks down, in points.
    pub up: f32,
    pub down: f32,
}

impl View {
    /// The seconds from..to on this width.
    pub fn of(from: f64, to: f64, width: f32) -> View {
        View { zoom: width.max(1.0) as f64 / (to - from).max(1e-3), left: from.max(0.0), up: 0.0, down: 0.0 }
    }
    /// All of a sequence with some room behind it.
    pub fn fit(end: Time, width: f32) -> View {
        let end = if end > Time::ZERO { end.secs() * 1.04 } else { 60.0 };
        View::of(0.0, end, width)
    }
    /// Closer by the factor k; what is `at` points from the left edge stays there.
    pub fn zoomed(self, k: f64, at: f32, (min, max): (f64, f64)) -> View {
        let zoom = (self.zoom * k).clamp(min, max);
        let t = self.left + at as f64 / self.zoom;
        View { zoom, left: (t - at as f64 / zoom).max(0.0), ..self }
    }
}

/// The widest and the closest view of a sequence, in points per second.
pub(super) fn zoom_limits(end: Time, fps: Fps, width: f32) -> (f64, f64) {
    (width.max(50.0) as f64 / (end.secs().max(20.0) * 4.0), fps.as_f64() * 60.0)
}

/// The rectangles a panel is divided into; the tracks share theirs, see [`Map`].
#[derive(Clone, Copy, Debug)]
pub(super) struct Area {
    /// Beside the ruler, over the headers.
    pub corner: Rect,
    pub ruler: Rect,
    pub heads: Rect,
    pub lanes: Rect,
    /// Below the headers, beside the overview.
    pub foot: Rect,
    pub bar: Rect,
}

impl Area {
    pub fn new(all: Rect, head: f32, bar: f32, ppp: f32) -> Area {
        let x = ((all.left() + head.min(all.width() * 0.45)) * ppp).round() / ppp;
        let top = (all.top() + RULER).min(all.bottom());
        let bottom = (all.bottom() - bar).max(top);
        let r = |x0, y0, x1, y1| Rect::from_min_max(pos2(x0, y0), pos2(x1, y1));
        let (l, t, e, b) = (all.left(), all.top(), all.right(), all.bottom());
        Area {
            corner: r(l, t, x, top),
            ruler: r(x, t, e, top),
            heads: r(l, top, x, bottom),
            lanes: r(x, top, e, bottom),
            foot: r(l, bottom, x, b),
            bar: r(x, bottom, e, b),
        }
    }
}

/// A track on the screen.
#[derive(Clone, Copy, Debug)]
pub(super) struct Row {
    pub track: TrackRef,
    pub top: f32,
    pub height: f32,
}

impl Row {
    pub fn bottom(&self) -> f32 {
        self.top + self.height
    }
    pub fn y(&self) -> Rangef {
        Rangef::new(self.top, self.bottom())
    }
}

/// What a height on the screen belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Zone {
    Row(TrackRef),
    /// Over the highest video track.
    Above,
    /// Under the last audio track.
    Below,
    /// The bar between the two halves.
    Bar,
}

/// Where everything of a sequence is in this frame.
#[derive(Clone, Debug)]
pub(super) struct Map {
    pub view: View,
    pub area: Area,
    pub ruler: Rect,
    /// Both halves together.
    pub lanes: Rect,
    pub video: Rect,
    pub audio: Rect,
    /// From the top of the screen down: V3 V2 V1 A1 A2 ...
    pub rows: Vec<Row>,
    pub fps: Fps,
    pub end: Time,
    pub ppp: f32,
    squeeze: Squeeze,
    /// The left edge in whole pixels, so that nothing trembles while it scrolls.
    origin: f64,
}

/// Height of a track: its own if somebody changed it, else the one from the settings, `squeeze`d so that all tracks can
/// be seen at once. Tracks that only have text need less than those with pictures.
fn height(t: &Track, kind: TrackKind, s: &settings::Timeline, squeeze: Squeeze) -> f32 {
    if t.height != Track::default().height {
        return t.height.clamp(MIN_TRACK, MAX_TRACK).round();
    }
    let text = !t.clips.is_empty() && t.clips.iter().all(|c| matches!(c.source, Source::Text(_)));
    let usual = if kind == TrackKind::Audio { s.audio_height } else { s.video_height };
    let usual = if text { usual.min(TEXT_TRACK) } else { usual }.clamp(MIN_TRACK, MAX_TRACK);
    // first down to what is comfortable, sound more than pictures, then all alike
    let good = if text { 22.0 } else if kind == TrackKind::Audio { 28.0 } else { 42.0f32 }.min(usual);
    let h = if squeeze.0 >= 1.0 { egui::lerp(good..=usual, squeeze.0 - 1.0) } else { good * squeeze.0 };
    h.max(usual.min(squeeze.1)).round()
}

/// How low tracks are: 2 = as usual, 1 = what is comfortable, 0 = nothing. Then how low they may get.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Squeeze(f32, f32);

/// What stays as it is while something is being dragged: the height of the video half and that of the tracks.
#[derive(Clone, Copy, Debug)]
pub(super) struct Hold {
    video: f32,
    squeeze: Squeeze,
}

/// Empty room beyond the outermost tracks; a low panel has none to give away.
fn spare(room: f32) -> f32 {
    match room {
        r if r < 150.0 => 3.0,
        r if r < 300.0 => SPARE / 2.0,
        _ => SPARE,
    }
}

/// The squeeze that lets all tracks fit into the room, as far as they stay readable.
fn squeeze(p: &Project, s: &settings::Timeline, room: f32) -> Squeeze {
    let least = if room < 150.0 { LEAST_TRACK } else { MIN_TRACK };
    let total = |k: f32| -> f32 {
        let all = p.seq().all_tracks();
        all.map(|(r, t)| height(t, r.kind, s, Squeeze(k, least))).sum::<f32>()
    };
    let room = room - 2.0 * spare(room);
    if !s.fit_tracks || total(2.0) <= room {
        return Squeeze(2.0, least);
    }
    let (mut low, mut high) = (0.0, 2.0);
    for _ in 0..12 {
        let k = (low + high) / 2.0;
        if total(k) <= room { low = k } else { high = k }
    }
    Squeeze(low, least)
}

/// The height of the video half: `split` of the room if people chose it, else what the tracks need, with what is left
/// over (or missing) shared between the halves.
fn divide(room: f32, video: f32, audio: f32, split: Option<f32>) -> f32 {
    let (v, a) = (video + spare(room), audio + spare(room));
    let h = match split {
        Some(s) => room * s,
        None if v + a <= room => v + (room - v - a) / 2.0,
        None => room * v / (v + a),
    };
    let least = 30.0f32.min(room / 2.0);
    h.clamp(least, (room - least).max(least)).round()
}

impl Map {
    pub fn new(
        p: &Project,
        s: &settings::Timeline,
        view: View,
        area: Area,
        split: Option<f32>,
        hold: Option<Hold>,
        ppp: f32,
    ) -> Map {
        let seq = p.seq();
        let room = (area.lanes.height() - DIVIDER).max(0.0);
        let squeeze = hold.map_or_else(|| squeeze(p, s, room), |h| h.squeeze);
        let total = |k| seq.tracks(k).iter().map(|t| height(t, k, s, squeeze)).sum::<f32>();
        let (tv, ta) = (total(TrackKind::Video), total(TrackKind::Audio));
        let v = hold.map_or_else(|| divide(room, tv, ta, split), |h| h.video.min(room));
        let video = area.lanes.with_max_y(area.lanes.top() + v);
        let audio = area.lanes.with_min_y(video.bottom() + DIVIDER);
        let end = seq.end();
        let mut view = view;
        (view.zoom, view.left) = (view.zoom.max(1e-4), view.left.clamp(0.0, end.secs().max(1.0)));
        view.up = view.up.clamp(0.0, (tv + spare(room) - video.height()).max(0.0)).round();
        view.down = view.down.clamp(0.0, (ta + spare(room) - audio.height()).max(0.0)).round();
        let mut rows = Vec::with_capacity(seq.video.len() + seq.audio.len());
        let mut y = video.bottom() + view.up;
        for (i, t) in seq.video.iter().enumerate() {
            let h = height(t, TrackKind::Video, s, squeeze);
            y -= h;
            rows.push(Row { track: TrackRef::video(i), top: y, height: h });
        }
        rows.reverse();
        let mut y = audio.top() - view.down;
        for (i, t) in seq.audio.iter().enumerate() {
            let h = height(t, TrackKind::Audio, s, squeeze);
            rows.push(Row { track: TrackRef::audio(i), top: y, height: h });
            y += h;
        }
        let origin = (view.left * view.zoom * ppp as f64).round();
        Map {
            view,
            area,
            ruler: area.ruler,
            lanes: area.lanes,
            video,
            audio,
            rows,
            fps: seq.fps,
            end,
            ppp,
            squeeze,
            origin,
        }
    }
    /// Where a time is, on a whole pixel.
    pub fn x(&self, t: Time) -> f32 {
        let px = (t.secs() * self.view.zoom * self.ppp as f64).round() - self.origin;
        self.lanes.left() + (px / self.ppp as f64) as f32
    }
    /// The time at a place, also before the start and between frames.
    pub fn time(&self, x: f32) -> Time {
        let px = (x - self.lanes.left()) as f64 * self.ppp as f64 + self.origin;
        Time::from_secs(px / self.ppp as f64 / self.view.zoom)
    }
    /// How much time so many points are.
    pub fn span(&self, points: f32) -> Time {
        Time::from_secs(points as f64 / self.view.zoom)
    }
    /// For [`Map::new`]: nothing changes its height until it is over.
    pub fn hold(&self) -> Hold {
        Hold { video: self.video.height(), squeeze: self.squeeze }
    }
    pub fn row(&self, r: TrackRef) -> Option<&Row> {
        self.rows.iter().find(|x| x.track == r)
    }
    pub fn half(&self, kind: TrackKind) -> Rect {
        if kind == TrackKind::Video { self.video } else { self.audio }
    }
    /// A pixel, in points.
    pub fn px(&self) -> f32 {
        1.0 / self.ppp
    }
    pub fn clip(&self, row: &Row, c: &Clip) -> Rect {
        self.stretch(row, c.start, c.end())
    }
    /// The place of from..to on a track; a pixel stays free on the right and between tracks.
    pub fn stretch(&self, row: &Row, from: Time, to: Time) -> Rect {
        let (a, b) = (self.x(from), self.x(to));
        let right = (b - self.px()).max(a + self.px());
        Rect::from_min_max(pos2(a, row.top + 1.0), pos2(right, row.bottom() - 1.0))
    }
    /// What is at this height; outside of the panel what is nearest.
    pub fn zone(&self, y: f32) -> Zone {
        let kind = if y < self.video.bottom() {
            TrackKind::Video
        } else if y < self.audio.top() {
            return Zone::Bar;
        } else {
            TrackKind::Audio
        };
        let half = self.half(kind);
        let y = y.clamp(half.top(), half.bottom() - 0.5);
        let hit = self.rows.iter().find(|r| r.track.kind == kind && r.top <= y && y < r.bottom());
        match hit {
            Some(r) => Zone::Row(r.track),
            None if kind == TrackKind::Video => Zone::Above,
            None => Zone::Below,
        }
    }
    /// Whether the playhead (or anything else at t) can be seen.
    pub fn shows(&self, t: Time) -> bool {
        let x = self.x(t);
        x >= self.lanes.left() && x < self.lanes.right() - 1.0
    }
}

/// Steps of the ruler in frames, from small to large; n = frames in a second.
fn ladder(n: i64) -> impl Iterator<Item = i64> {
    let within = [1, 2, 5, 10, 15, 25, 30, 50, 60].into_iter().filter(move |s| *s < n && n % s == 0);
    let secs = [1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200, 21600, 43200, 86400];
    within.chain(secs.into_iter().map(move |s| s * n))
}

/// Frames between two labels that are at least `room` points apart, and frames between the small lines.
pub(super) fn ruler_steps(fps: Fps, zoom: f64, room: f32) -> (i64, i64) {
    let n = (fps.as_f64().round() as i64).max(1);
    let frame = zoom / fps.as_f64();
    let big = ladder(n).find(|s| *s as f64 * frame >= room as f64).unwrap_or(86400 * n);
    let small = ladder(n).find(|s| big % s == 0 && *s as f64 * frame >= 7.0).unwrap_or(big);
    (big, small)
}

/// A time as people chose to read it.
pub(in crate::panels) fn time_text(style: TimeStyle, fps: Fps, t: Time) -> String {
    match style {
        TimeStyle::Frames => timecode(t, fps),
        TimeStyle::Millis => clock(t),
        TimeStyle::Number => fps.frame(t).to_string(),
    }
}

/// The style of the ruler's numbers.
pub(super) fn ruler_style(ruler: Ruler, style: TimeStyle) -> TimeStyle {
    match ruler {
        Ruler::Auto => style,
        Ruler::Seconds => TimeStyle::Millis,
        Ruler::Frames => TimeStyle::Number,
    }
}

/// A length, or with `sign` a distance: "02:15" (seconds and frames), "1:02:15", "2.50 s", "75 frames".
pub(super) fn amount(style: TimeStyle, fps: Fps, d: Time, sign: bool) -> String {
    let f = fps.frame(fps.round(d.abs()));
    let mark = match (sign, d.0 < 0) {
        (true, true) => "−",
        (true, false) => "+",
        _ => "",
    };
    let n = (fps.as_f64().round() as i64).max(1);
    let (s, rest) = (f / n, f % n);
    match style {
        TimeStyle::Frames if s >= 3600 => {
            format!("{mark}{}:{:02}:{:02}:{rest:02}", s / 3600, s / 60 % 60, s % 60)
        }
        TimeStyle::Frames if s >= 60 => format!("{mark}{}:{:02}:{rest:02}", s / 60, s % 60),
        TimeStyle::Frames => format!("{mark}{s:02}:{rest:02}"),
        TimeStyle::Millis => format!("{mark}{:.2} s", d.abs().secs()),
        TimeStyle::Number => format!("{mark}{f} {}", if f == 1 { "frame" } else { "frames" }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::vec2;

    fn map(p: &Project, view: View, ppp: f32) -> Map {
        let all = Rect::from_min_size(pos2(10.0, 20.0), vec2(1000.0, 400.0));
        Map::new(p, &settings::Timeline::default(), view, Area::new(all, 160.0, BAR, ppp), None, None, ppp)
    }

    #[test]
    fn places_and_times_belong_together() {
        let mut p = Project::new(1920, 1080, Fps::new(30, 1), 2, 2);
        p.seq_mut().mark_out = None;
        let v = View { zoom: 80.0, left: 0.4, up: 0.0, down: 0.0 };
        for ppp in [1.0, 1.5, 2.0] {
            let m = map(&p, v, ppp);
            for f in [0, 7, 30, 95] {
                let t = m.fps.time(f);
                assert!((m.time(m.x(t)) - t).abs() <= m.span(0.6 / ppp), "{ppp} {f}");
                assert!(((m.x(t) * ppp) - (m.x(t) * ppp).round()).abs() < 1e-3, "on a pixel");
            }
        }
        // V2 V1 | A1 A2, touching the bar between them
        let m = map(&p, v, 1.0);
        assert_eq!(m.rows.iter().map(|r| r.track.code()).collect::<String>(), "V2V1A1A2");
        assert_eq!(m.rows[1].bottom(), m.video.bottom());
        assert_eq!(m.rows[2].top, m.audio.top());
        assert_eq!(m.zone(m.video.bottom() - 1.0), Zone::Row(TrackRef::video(0)));
        assert_eq!(m.zone(m.video.top() + 1.0), Zone::Above);
        assert_eq!(m.zone(m.audio.bottom() + 90.0), Zone::Below);
        assert_eq!(m.zone(m.video.bottom() + 1.0), Zone::Bar);
    }

    #[test]
    fn zooming_keeps_the_place_under_the_mouse() {
        let v = View { zoom: 50.0, left: 12.0, up: 0.0, down: 0.0 };
        let limits = (1.0, 1000.0);
        let z = v.zoomed(3.0, 200.0, limits);
        assert!((z.left + 200.0 / z.zoom - 16.0).abs() < 1e-9);
        assert_eq!(v.zoomed(1e9, 0.0, limits).zoom, 1000.0);
        assert_eq!(v.zoomed(1e-9, 500.0, limits).left, 0.0);
    }

    #[test]
    fn the_ruler_has_round_steps() {
        let f = Fps::new(30, 1);
        assert_eq!(ruler_steps(f, 1800.0, 90.0), (2, 1)); // frames
        assert_eq!(ruler_steps(f, 50.0, 90.0), (60, 5));
        assert_eq!(ruler_steps(f, 10.0, 90.0), (300, 30));
        assert_eq!(ruler_steps(f, 0.05, 90.0).0, 1800 * 30);
        // 29.97 counts in 30s too, and 24 has no 5
        assert_eq!(ruler_steps(Fps::new(30000, 1001), 50.0, 90.0).0, 60);
        assert_eq!(ruler_steps(Fps::new(24, 1), 300.0, 90.0).0 % 24, 0);
    }

    #[test]
    fn all_tracks_fit_until_they_get_too_low() {
        let area = |high| Area::new(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, high)), 160.0, BAR, 1.0);
        let view = View { zoom: 50.0, left: 0.0, up: 0.0, down: 0.0 };
        let s = settings::Timeline::default();
        let map = |p: &Project, high| Map::new(p, &s, view, area(high), None, None, 1.0);
        let all = |m: &Map| m.rows.iter().all(|r| r.top >= m.lanes.top() && r.bottom() <= m.lanes.bottom());
        let p = crate::testing::sample();
        let (big, small, strip) = (map(&p, 700.0), map(&p, 300.0), map(&p, 170.0));
        assert_eq!(big.rows[2].height, s.video_height);
        assert_eq!(big.rows[0].height, TEXT_TRACK, "captions don't need more");
        assert!(all(&big) && all(&small) && all(&strip), "{:?}", strip.rows);
        assert!(small.rows[2].height < s.video_height);
        let many = Project::new(1920, 1080, Fps::new(30, 1), 9, 9);
        assert!(map(&many, 300.0).rows.iter().all(|r| r.height == MIN_TRACK), "then they scroll");
        // while something is dragged they stay as they are, whatever comes in
        let held = Map::new(&many, &s, view, area(700.0), None, Some(small.hold()), 1.0);
        assert_eq!(held.video.height(), small.video.height());
        assert_eq!(held.squeeze, small.squeeze);
    }

    #[test]
    fn the_halves_share_the_room() {
        assert_eq!(divide(400.0, 100.0, 100.0, None), 200.0);
        assert_eq!(divide(100.0, 300.0, 300.0, None), 50.0);
        assert_eq!(divide(400.0, 100.0, 100.0, Some(0.75)), 300.0);
        assert_eq!(divide(400.0, 100.0, 100.0, Some(2.0)), 370.0);
    }

    #[test]
    fn amounts_read_well() {
        let f = Fps::new(30, 1);
        assert_eq!(amount(TimeStyle::Frames, f, f.time(12), true), "+00:12");
        assert_eq!(amount(TimeStyle::Frames, f, -f.time(75), true), "−02:15");
        assert_eq!(amount(TimeStyle::Frames, f, f.time(30 * 62 + 3), false), "1:02:03");
        assert_eq!(amount(TimeStyle::Millis, f, f.time(45), true), "+1.50 s");
        assert_eq!(amount(TimeStyle::Number, f, f.time(1), false), "1 frame");
    }
}
