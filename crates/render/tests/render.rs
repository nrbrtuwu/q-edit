//! Draws small scenes without a window and checks pixels against values worked out by hand or made
//! by FFmpeg.
use qedit_core::*;
use qedit_media::{Frame, Layout, tools};
use qedit_render::{Pixels, Readback, Renderer, Scope, Scopes, read_rgba, scene};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

type Px = [u8; 4];
const WHITE: Px = [255; 4];
const BLACK: Px = [0, 0, 0, 255];

fn renderer() -> MutexGuard<'static, Renderer> {
    static ONE: OnceLock<Mutex<Renderer>> = OnceLock::new();
    // DX12=1 tests the other way to the graphics card
    let backend = std::env::var("DX12").is_ok().then_some(wgpu::Backends::DX12);
    let gpu = || qedit_render::Gpu::headless(backend).expect("a graphics card");
    ONE.get_or_init(|| Mutex::new(Renderer::new(&gpu()))).lock().unwrap_or_else(|e| e.into_inner())
}

struct Image {
    w: usize,
    h: usize,
    data: Vec<u8>,
}

impl Image {
    fn at(&self, x: usize, y: usize) -> Px {
        self.data[(y * self.w + x) * 4..][..4].try_into().unwrap()
    }
    fn pixels(&self) -> impl Iterator<Item = (usize, usize, Px)> {
        (0..self.w * self.h).map(|i| (i % self.w, i / self.w, self.at(i % self.w, i / self.w)))
    }
    /// The largest difference of any value.
    fn differs(&self, o: &Image) -> u8 {
        assert_eq!((self.w, self.h), (o.w, o.h));
        self.data.iter().zip(&o.data).map(|(a, b)| a.abs_diff(*b)).max().unwrap()
    }
}

#[track_caller]
fn near(a: Px, b: Px, by: u8) {
    assert!(a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= by), "{a:?} should be {b:?}");
}

/// A sequence whose clips lie one above the other, all from 0 to 4 s.
struct Stage {
    p: Project,
    frames: HashMap<MediaId, Arc<Frame>>,
}

impl Stage {
    fn new(w: u32, h: u32) -> Stage {
        Stage { p: Project::new(w, h, Fps::new(25, 1), 9, 0), frames: HashMap::new() }
    }
    fn add(&mut self, source: Source) -> ClipId {
        let id = ClipId(self.p.new_id());
        let track = self.p.seq_mut().video.iter_mut().find(|t| t.clips.is_empty()).unwrap();
        track.clips.push(Clip::new(id, source, Time::ZERO, Time::from_secs(4.0)));
        id
    }
    fn media(&mut self, frame: Frame, alpha: bool) -> Source {
        let id = MediaId(self.p.new_id());
        let info = MediaInfo { width: frame.width, height: frame.height, alpha, ..MediaInfo::default() };
        self.p.media.push(Media {
            id,
            path: "x.png".into(),
            rel: None,
            name: "x".into(),
            kind: MediaKind::Image,
            info,
            bin: None,
            label: Default::default(),
            mark_in: None,
            mark_out: None,
            proxy: None,
            beats: None,
            offline: false,
        });
        self.frames.insert(id, Arc::new(frame));
        Source::Media { id, stream: 0 }
    }
    fn picture(&mut self, w: u32, h: u32, f: impl Fn(u32, u32) -> Px) -> ClipId {
        let data: Vec<u8> = (0..w * h).flat_map(|i| f(i % w, i / w)).collect();
        let alpha = data.chunks(4).any(|p| p[3] < 255);
        let source = self.media(Frame::new(w, h, Layout::Rgba, data), alpha);
        self.add(source)
    }
    fn solid(&mut self, c: Px) -> ClipId {
        self.add(Source::Solid { color: Color { r: c[0], g: c[1], b: c[2], a: c[3] } })
    }
    fn clip(&mut self, id: ClipId) -> &mut Clip {
        self.p.seq_mut().clip_mut(id).unwrap()
    }
    fn set(&mut self, id: ClipId, values: &[(Prop, f64)]) {
        values.iter().for_each(|(p, v)| self.clip(id).props.set(*p, Time::ZERO, *v));
    }
    fn effect(&mut self, id: ClipId, kind: EffectKind, values: &[f64]) -> &mut Effect {
        let mut e = Effect::new(kind);
        e.params.iter_mut().zip(values).for_each(|(p, v)| *p = Param::new(*v));
        let c = self.clip(id);
        c.effects.push(e);
        c.effects.last_mut().unwrap()
    }
    fn scene(&self, t: f64) -> qedit_render::Scene {
        scene(&self.p, self.p.active, Time::from_secs(t))
    }
    fn draw_scene(&self, s: &qedit_render::Scene, w: u32, h: u32) -> Image {
        let mut r = renderer();
        let picture = r.render(s, &|n| self.frames.get(&n.media).cloned(), w, h).clone();
        let data = read_rgba(r.gpu(), &picture).unwrap();
        Image { w: w as usize, h: h as usize, data }
    }
    fn draw(&self, t: f64) -> Image {
        self.draw_scene(&self.scene(t), self.p.seq().width, self.p.seq().height)
    }
}

/// A picture without two equal pixels next to each other.
fn colourful(x: u32, y: u32) -> Px {
    [(x * 37 + y * 11) as u8, (x * 5 + y * 59) as u8, (x * y * 3 + 40) as u8, 255]
}
/// The same, but as smooth as a photo.
fn photo(x: u32, y: u32) -> Px {
    let wave = |a: f32, b: f32, c: f32| (127.5 + 100.0 * (x as f32 * a + y as f32 * b + c).sin()) as u8;
    [wave(0.05, 0.02, 0.0), wave(-0.03, 0.045, 1.0), wave(0.02, -0.06, 2.0), 255]
}

/// Area, centre and spread (xx, yy, xy) of everything bright.
fn moments(i: &Image) -> [f64; 6] {
    let mut m = [0.0; 6];
    for (x, y, p) in i.pixels() {
        let (x, y, v) = (x as f64 + 0.5, y as f64 + 0.5, p[1] as f64 / 255.0);
        [v, v * x, v * y, v * x * x, v * y * y, v * x * y].iter().zip(&mut m).for_each(|(a, m)| *m += a);
    }
    let (x, y) = (m[1] / m[0], m[2] / m[0]);
    [m[0], x, y, m[3] / m[0] - x * x, m[4] / m[0] - y * y, m[5] / m[0] - x * y]
}

#[test]
fn untouched_pictures_stay_exactly_as_they_are() {
    let mut s = Stage::new(97, 64);
    let id = s.picture(97, 64, colourful);
    let wrong =
        |i: Image, f: &dyn Fn(u32, u32) -> Px| i.pixels().find(|(x, y, p)| *p != f(*x as u32, *y as u32));
    assert_eq!(wrong(s.draw(0.0), &colourful), None);
    s.clip(id).flip_h = true;
    assert_eq!(wrong(s.draw(0.0), &|x, y| colourful(96 - x, y)), None);
    s.clip(id).flip_v = true;
    s.set(id, &[(Prop::PosX, 10.0), (Prop::PosY, 7.0)]);
    let moved = |x: u32, y: u32| if x < 10 || y > 56 { BLACK } else { colourful(106 - x, 56 - y) };
    assert_eq!(wrong(s.draw(0.0), &moved), None);
}

fn ffmpeg(args: &[&str]) {
    let ffmpeg = &tools::Tools::get().expect("FFmpeg").ffmpeg;
    let out = tools::command(ffmpeg, true).args(["-v", "error", "-y"]).args(args).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn colours_are_those_of_ffmpeg() {
    // two rows of eight bars; FFmpeg makes video of them, the renderer must bring them back
    let (w, h) = (640u32, 360u32);
    let bar = |x: u32, y: u32| -> Px {
        let (i, v) = (x / 80, if y < 180 { 255 } else { 150 });
        let on = |bit: u32| if i & bit != 0 { v } else { 20 };
        [on(4), on(2), on(1), 255]
    };
    let dir = tempfile::tempdir().unwrap();
    let path = |n: &str| dir.path().join(n).to_str().unwrap().to_string();
    let (rgb, yuv) = (path("in.rgb"), path("out.yuv"));
    std::fs::write(&rgb, (0..w * h).flat_map(|i| bar(i % w, i / w)).collect::<Vec<_>>()).unwrap();
    let to = "scale=out_color_matrix=bt709:out_range=tv:flags=accurate_rnd+full_chroma_int,format=yuv420p";
    let raw = ["-f", "rawvideo", "-pix_fmt", "rgba", "-s", "640x360", "-i"];
    ffmpeg(&[&raw[..], &[&rgb, "-vf", to, "-f", "rawvideo", &yuv]].concat());
    let theirs = std::fs::read(&yuv).unwrap();

    let mut s = Stage::new(w, h);
    let source = s.media(Frame::new(w, h, Layout::Yuv420, theirs.clone()), false);
    s.add(source);
    let shown = s.draw(0.0);
    let middle = |x: usize, y: usize| x % 80 > 3 && x % 80 < 76 && y % 180 > 3 && y % 180 < 176;
    for (x, y, p) in shown.pixels().filter(|(x, y, _)| middle(*x, *y)) {
        near(p, bar(x as u32, y as u32), 2);
    }
    // and back to what the encoder gets
    let r = renderer();
    let t = qedit_render::output(r.gpu(), w, h);
    drop(r);
    let mut r = renderer();
    let frames = |n: &qedit_render::Need| s.frames.get(&n.media).cloned();
    r.render_into(&s.scene(0.0), &frames, w, h, &t.create_view(&Default::default()));
    let mut back = Readback::new(r.gpu(), w, h, Pixels::Nv12, 2);
    back.push(&t);
    let ours = back.pop(<[u8]>::to_vec).unwrap().unwrap();
    assert_eq!(ours.len(), theirs.len());
    let n = (w * h) as usize;
    for i in 0..n {
        assert!(
            ours[i].abs_diff(theirs[i]) <= 1 || !middle(i % 640, i / 640),
            "Y {i}: {} {}",
            ours[i],
            theirs[i]
        );
    }
    for i in 0..n / 4 {
        let there = middle(i % 320 * 2, i / 320 * 2);
        for c in 0..2 {
            let (a, b) = (ours[n + 2 * i + c], theirs[n + c * n / 4 + i]);
            assert!(a.abs_diff(b) <= 1 || !there, "chroma {c} {i}: {a} {b}");
        }
    }
}

#[test]
fn pictures_are_where_the_geometry_says() {
    let cases: [&[(Prop, f64)]; 7] = [
        &[],
        &[(Prop::Zoom, 41.7), (Prop::PosX, 13.3), (Prop::PosY, -21.8)],
        &[(Prop::Zoom, 50.0), (Prop::Rotation, 30.0)],
        &[(Prop::Zoom, 45.0), (Prop::Rotation, -72.5), (Prop::PosX, -40.2), (Prop::PosY, 9.1)],
        &[(Prop::Zoom, 40.0), (Prop::ScaleX, 130.0), (Prop::ScaleY, 60.0), (Prop::Rotation, 15.0)],
        &[
            (Prop::PosX, 60.0),
            (Prop::Zoom, 50.0),
            (Prop::AnchorX, -50.0),
            (Prop::AnchorY, 50.0),
            (Prop::Rotation, 20.0),
        ],
        &[(Prop::Zoom, 60.0), (Prop::CropL, 25.0), (Prop::CropB, 10.0), (Prop::Rotation, 10.0)],
    ];
    for values in cases {
        let mut s = Stage::new(480, 360);
        let id = s.picture(150, 100, |_, _| WHITE);
        s.set(id, values);
        let quad = qedit_render::clip_quad(&s.p, s.p.active, id, Time::ZERO).unwrap();
        for k in [1.0, 0.5] {
            let [area, x, y, xx, yy, xy] =
                moments(&s.draw_scene(&s.scene(0.0), (480.0 * k) as u32, (360.0 * k) as u32));
            let q = quad.map(|(x, y)| (x * k, y * k));
            let middle = |i: usize| q.iter().map(|p| [p.0, p.1][i]).sum::<f64>() / 4.0;
            let (a, b) = ((q[1].0 - q[0].0, q[1].1 - q[0].1), (q[3].0 - q[0].0, q[3].1 - q[0].1));
            let near =
                |is: f64, want: f64, by: f64| assert!((is - want).abs() < by, "{values:?}: {is}, not {want}");
            near(x, middle(0), 0.05);
            near(y, middle(1), 0.05);
            near(area, a.0 * b.1 - a.1 * b.0, 0.004 * area);
            near(xx, (a.0 * a.0 + b.0 * b.0) / 12.0, 0.006 * (xx + yy));
            near(yy, (a.1 * a.1 + b.1 * b.1) / 12.0, 0.006 * (xx + yy));
            near(xy, (a.0 * a.1 + b.0 * b.1) / 12.0, 0.006 * (xx + yy));
        }
        // clicks: just inside and just outside of a corner
        let at = |k: f64| {
            let c = ((quad[0].0 + quad[2].0) / 2.0, (quad[0].1 + quad[2].1) / 2.0);
            let p = (c.0 + (quad[1].0 - c.0) * k, c.1 + (quad[1].1 - c.1) * k);
            qedit_render::clip_at(&s.p, s.p.active, Time::ZERO, p)
        };
        assert_eq!((at(0.99), at(1.01)), (Some(id), None));
    }
}

#[test]
fn a_part_of_the_frame_can_fill_the_output() {
    let mut s = Stage::new(96, 64);
    s.picture(96, 64, colourful);
    let mut now = s.scene(0.0);
    now.view = Rect { x: 20.0, y: 10.0, w: 48.0, h: 32.0 };
    let i = s.draw_scene(&now, 48, 32);
    assert_eq!(i.pixels().find(|(x, y, p)| *p != colourful(*x as u32 + 20, *y as u32 + 10)), None);
}

#[test]
fn blend_modes_follow_their_formulas() {
    let (below, above) = ([200u8, 100, 50, 255], [60u8, 180, 220, 255]);
    let screen = |b: f64, s: f64| b + s - b * s;
    let hard = |b: f64, s: f64| if s <= 0.5 { 2.0 * b * s } else { screen(b, 2.0 * s - 1.0) };
    for (mode, name) in Blend::ALL {
        for opacity in [100.0, 40.0] {
            let mut s = Stage::new(32, 32);
            s.solid(below);
            let top = s.solid(above);
            s.clip(top).blend = mode;
            s.set(top, &[(Prop::Opacity, opacity)]);
            let got = s.draw(0.0).at(9, 9);
            for c in 0..3 {
                let (b, s) = (below[c] as f64 / 255.0, above[c] as f64 / 255.0);
                let want = match mode {
                    Blend::Normal => s,
                    Blend::Add => (b + s).min(1.0),
                    Blend::Screen => screen(b, s),
                    Blend::Lighten => b.max(s),
                    Blend::Multiply => b * s,
                    Blend::Darken => b.min(s),
                    Blend::Overlay => hard(s, b),
                    Blend::HardLight => hard(b, s),
                    Blend::Difference => (b - s).abs(),
                    Blend::SoftLight if s <= 0.5 => b - (1.0 - 2.0 * s) * b * (1.0 - b),
                    Blend::SoftLight => {
                        let d = if b <= 0.25 { ((16.0 * b - 12.0) * b + 4.0) * b } else { b.sqrt() };
                        b + (2.0 * s - 1.0) * (d - b)
                    }
                };
                let want = (b + (want - b) * opacity / 100.0) * 255.0;
                assert!((got[c] as f64 - want).abs() <= 1.01, "{name} {opacity}: {} not {want}", got[c]);
            }
        }
    }
}

#[test]
fn transitions_begin_and_end_exactly() {
    use TransitionKind as K;
    let (w, h) = (128u32, 96u32);
    let a = |x: u32, y: u32| [x as u8, y as u8, 200, 255];
    let b = |x: u32, y: u32| [250 - x as u8, 60, 40 + y as u8, 255];
    let mut s = Stage::new(w, h);
    s.picture(w, h, a);
    s.picture(w, h, b);
    // the second one after the first
    let mut next = s.p.seq_mut().video[1].clips.remove(0);
    next.start = Time::from_secs(4.0);
    let id = next.id;
    s.p.seq_mut().video[0].clips.push(next);
    let same = |i: &Image, f: &dyn Fn(u32, u32) -> Px, by: u8, what: &str| {
        for (x, y, p) in i.pixels() {
            let want = f(x as u32, y as u32);
            assert!(
                p.iter().zip(want).all(|(p, w)| p.abs_diff(w) <= by),
                "{what} at {x} {y}: {p:?}, not {want:?}"
            );
        }
    };
    for (kind, _, name) in K::ALL {
        s.clip(id).trans_in = Some(Transition { kind: *kind, dur: Time::from_secs(1.0), ease: Ease::Linear });
        let mut now = s.scene(4.5);
        let mut at = |to: f64| {
            let qedit_render::Item::Transition { at, .. } = &mut now.items[0] else { panic!("{name}") };
            *at = to;
            s.draw_scene(&now, w, h)
        };
        same(&at(0.0), &a, 1, name);
        same(&at(1.0), &b, 1, name);
        let half = at(0.5);
        let mean = |x: u32, y: u32| {
            std::array::from_fn(|c| (a(x, y)[c] as u16 + b(x, y)[c] as u16).div_ceil(2) as u8)
        };
        let (l, r, t, u) = ((32, 48), (96, 48), (64, 24), (64, 72)); // middle of each half
        let is = |at: (u32, u32), want: Px| near(half.at(at.0 as usize, at.1 as usize), want, 1);
        let (pa, pb) = (|p: (u32, u32)| a(p.0, p.1), |p: (u32, u32)| b(p.0, p.1));
        match kind {
            K::Dissolve => same(&half, &mean, 1, name),
            K::DipBlack => same(&half, &|_, _| BLACK, 0, name),
            K::DipWhite => same(&half, &|_, _| WHITE, 0, name),
            K::WipeLeft => [(l, pa(l)), (r, pb(r))].map(|(p, c)| is(p, c)).iter().for_each(drop),
            K::WipeRight => [(l, pb(l)), (r, pa(r))].map(|(p, c)| is(p, c)).iter().for_each(drop),
            K::WipeUp => [(t, pa(t)), (u, pb(u))].map(|(p, c)| is(p, c)).iter().for_each(drop),
            K::WipeDown => [(t, pb(t)), (u, pa(u))].map(|(p, c)| is(p, c)).iter().for_each(drop),
            K::SlideLeft => [(l, pa(l)), (r, pb(l))].map(|(p, c)| is(p, c)).iter().for_each(drop),
            K::SlideRight => [(l, pb(r)), (r, pa(r))].map(|(p, c)| is(p, c)).iter().for_each(drop),
            K::SlideUp => [(t, pa(t)), (u, pb(t))].map(|(p, c)| is(p, c)).iter().for_each(drop),
            K::SlideDown => [(t, pb(u)), (u, pa(u))].map(|(p, c)| is(p, c)).iter().for_each(drop),
            K::PushLeft => [(l, pa(r)), (r, pb(l))].map(|(p, c)| is(p, c)).iter().for_each(drop),
            K::PushRight => [(l, pb(r)), (r, pa(l))].map(|(p, c)| is(p, c)).iter().for_each(drop),
            K::PushUp => [(t, pa(u)), (u, pb(t))].map(|(p, c)| is(p, c)).iter().for_each(drop),
            K::PushDown => [(t, pb(u)), (u, pa(t))].map(|(p, c)| is(p, c)).iter().for_each(drop),
            K::Iris => {
                [((64, 48), b(64, 48)), ((3, 3), a(3, 3))].map(|(p, c)| is(p, c)).iter().for_each(drop)
            }
            K::Clock => [(l, pa(l)), (r, pb(r))].map(|(p, c)| is(p, c)).iter().for_each(drop),
            _ => {
                assert!(half.data.chunks(4).all(|p| p[3] == 255), "{name} has holes");
            }
        }
    }
}

#[test]
fn colour_settings() {
    let mut s = Stage::new(64, 32);
    let id = s.picture(64, 32, |x, _| if x < 32 { [128, 128, 128, 255] } else { [180, 110, 80, 255] });
    let mut with = |values: &[(Prop, f64)]| {
        s.clip(id).props = Props::default();
        s.set(id, values);
        let i = s.draw(0.0);
        (i.at(10, 10), i.at(50, 10))
    };
    let hue = |c: Px| {
        let [r, g, b] = [c[0], c[1], c[2]].map(f64::from);
        ((3f64.sqrt() * (g - b)).atan2(2.0 * r - g - b)).to_degrees()
    };
    let bright = |c: Px| 0.2126 * c[0] as f64 + 0.7152 * c[1] as f64 + 0.0722 * c[2] as f64;
    let (_, skin) = with(&[]);
    // a stop of light: 128 * 2^(1/2.2) = 175.4
    near(with(&[(Prop::Exposure, -1.0)]).0, [93, 93, 93, 255], 1);
    for (p, v) in
        [(Prop::Contrast, 60.0), (Prop::Contrast, -60.0), (Prop::Shadows, 80.0), (Prop::Brightness, 40.0)]
    {
        let (_, c) = with(&[(p, v)]);
        assert!((hue(c) - hue(skin)).abs() < 1.5, "{p:?} {v} changed the hue: {c:?}");
    }
    let (grey, c) = with(&[(Prop::Saturation, -100.0)]);
    near(grey, [128, 128, 128, 255], 0);
    assert!(c[0].abs_diff(c[1]) <= 1 && c[1].abs_diff(c[2]) <= 1);
    assert!((bright(c) - bright(skin)).abs() < 1.5);
    let (grey, _) = with(&[(Prop::Temperature, 50.0)]);
    assert!(grey[0] > 134 && grey[2] < 118 && (bright(grey) - 128.0).abs() < 1.5, "{grey:?}");
    let (grey, _) = with(&[(Prop::GainR, 0.3)]);
    assert!(grey[0] > 140 && grey[1] == 128 && grey[2] == 128, "{grey:?}");
    // a third of the way round
    let (_, c) = with(&[(Prop::Hue, 120.0)]);
    assert!(c[1] > c[0] && c[1] > c[2] || c[2] > c[0], "{c:?}");
}

#[test]
fn tone_settings_never_turn_a_ramp_around_or_cut_it() {
    let mut s = Stage::new(256, 8);
    let id = s.picture(256, 8, |x, _| [x as u8, x as u8, x as u8, 255]);
    let all = [
        Prop::Exposure,
        Prop::Brightness,
        Prop::Contrast,
        Prop::Highlights,
        Prop::Shadows,
        Prop::Whites,
        Prop::Blacks,
    ];
    for p in all {
        let m = p.meta();
        for v in [m.min, m.min / 2.0, m.max / 2.0, m.max] {
            s.clip(id).props = Props::default();
            let v = if p == Prop::Exposure { v.clamp(-2.0, 2.0) } else { v };
            s.set(id, &[(p, v)]);
            let i = s.draw(0.0);
            let row: Vec<u8> = (0..256).map(|x| i.at(x, 4)[1]).collect();
            assert!(row.windows(2).all(|w| w[1] as i32 >= w[0] as i32 - 1), "{p:?} {v} falls: {row:?}");
            let white = row.iter().filter(|v| **v == 255).count();
            assert!(white < 40, "{p:?} {v} cuts off {white} tones");
        }
    }
}

#[test]
fn effects_change_the_picture_and_leave_no_holes() {
    for meta in EFFECTS {
        let mut s = Stage::new(320, 180);
        let id = s.picture(320, 180, photo);
        // some are strongest when the clip begins
        let plain = s.draw(0.08);
        let dir = tempfile::tempdir().unwrap();
        let e = s.effect(id, meta.kind, &[]);
        if meta.file {
            let file = dir.path().join("swap.cube");
            let cube =
                (0..8).map(|i| format!("{} {} {}\n", i >> 2 & 1, i >> 1 & 1, i & 1)).collect::<String>();
            std::fs::write(&file, format!("LUT_3D_SIZE 2\n{cube}")).unwrap();
            e.file = Some(file);
        }
        let i = s.draw(0.08);
        assert!(i.data.chunks(4).all(|p| p[3] == 255), "{}", meta.name);
        // nothing is around a picture that fills the frame, so no shadow either
        // and one that has no edge needs no outline and no copies; fewer pictures are chosen by the scene
        use EffectKind as E;
        let same = [E::DropShadow, E::StickerOutline, E::MotionTile, E::FewerPictures];
        assert_eq!(i.differs(&plain) > 8, !same.contains(&meta.kind), "{}", meta.name);
        if meta.kind == EffectKind::Lut {
            for (x, y, p) in i.pixels() {
                let [r, g, b, _] = photo(x as u32, y as u32);
                near(p, [b, g, r, 255], 1);
            }
        }
    }
}

#[test]
fn colour_effects_by_the_numbers() {
    let c = [200u8, 120, 40, 255];
    let l = (0.2126 * 200.0 + 0.7152 * 120.0 + 0.0722 * 40.0f64).round() as u8;
    for (kind, v, want) in [
        (EffectKind::BlackWhite, &[100.0][..], [l, l, l, 255]),
        (EffectKind::BlackWhite, &[0.0], c),
        (EffectKind::Invert, &[100.0], [55, 135, 215, 255]),
        (EffectKind::Posterize, &[2.0], [255, 0, 0, 255]),
    ] {
        let mut s = Stage::new(32, 32);
        let id = s.solid(c);
        s.effect(id, kind, v);
        near(s.draw(0.0).at(5, 5), want, 1);
    }
}

#[test]
fn green_screen() {
    let mut s = Stage::new(192, 96);
    s.solid([30, 60, 200, 255]);
    let skin = [224, 172, 140, 255];
    let id = s.picture(192, 96, |x, _| match x / 64 {
        0 => [10, 190, 62, 255],
        1 => [4, 120, 40, 255], // in the shade
        _ => skin,
    });
    s.effect(id, EffectKind::ChromaKey, &[]);
    let i = s.draw(0.0);
    near(i.at(20, 40), [30, 60, 200, 255], 2);
    near(i.at(96, 40), [30, 60, 200, 255], 6);
    near(i.at(170, 40), skin, 8);
}

#[test]
fn blur_is_a_gauss_curve_of_the_right_width() {
    for radius in [3.0, 20.0, 60.0] {
        let mut s = Stage::new(400, 400);
        let id = s.picture(400, 400, |x, y| {
            if (190..210).contains(&x) && (190..210).contains(&y) { WHITE } else { BLACK }
        });
        s.effect(id, EffectKind::Blur, &[radius]);
        let [area, x, y, xx, yy, _] = moments(&s.draw(0.0));
        let want = (radius / 2.0).powi(2) + 400.0 / 12.0;
        assert!(
            (area - 400.0).abs() < 14.0 && (x - 200.0).abs() < 0.2 && (y - 200.0).abs() < 0.2,
            "{radius}: {area} {x} {y}"
        );
        assert!(
            (xx / want - 1.0).abs() < 0.08 && (yy / want - 1.0).abs() < 0.08,
            "{radius}: {xx} {yy}, not {want}"
        );
    }
}

#[test]
fn hide_boxes_change_only_what_is_under_them() {
    for (style, ellipse) in [(HideStyle::Blur, false), (HideStyle::Pixels, true), (HideStyle::Solid, false)] {
        let mut s = Stage::new(320, 180);
        s.picture(320, 180, colourful);
        let plain = s.draw(0.0);
        let id = s.add(Source::Hide { style, ellipse, color: Color::rgb(200, 0, 0) });
        s.set(id, &[(Prop::BoxW, 25.0), (Prop::BoxH, 50.0), (Prop::PosX, 40.0), (Prop::Strength, 50.0)]);
        let i = s.draw(0.0);
        let mut changed = 0;
        for (x, y, p) in i.pixels() {
            let inside = (160..240).contains(&x) && (45..135).contains(&y);
            assert!(inside || p == plain.at(x, y), "{style:?} at {x} {y}");
            changed += (inside && p != plain.at(x, y)) as usize;
        }
        let share = if ellipse { std::f64::consts::FRAC_PI_4 } else { 1.0 };
        assert!((changed as f64 / 7200.0 / share - 1.0).abs() < 0.04, "{style:?}: {changed}");
        if style == HideStyle::Solid {
            assert_eq!(i.at(200, 90), [200, 0, 0, 255]);
        }
    }
}

#[test]
fn adjustment_layers_and_nested_sequences() {
    let mut s = Stage::new(160, 90);
    s.picture(160, 90, photo);
    let plain = s.draw(0.0);
    let id = s.add(Source::Adjustment);
    s.set(id, &[(Prop::Saturation, -100.0), (Prop::CropL, 50.0)]);
    let i = s.draw(0.0);
    assert_eq!(i.at(40, 40), plain.at(40, 40));
    let grey = i.at(120, 40);
    assert!(grey[0].abs_diff(grey[1]) <= 1 && grey[1].abs_diff(grey[2]) <= 1);
    // the whole sequence as a clip in another one looks the same
    let inner = s.p.active;
    s.p.active = s.p.add_sequence("Outer", 160, 90, Fps::new(25, 1), 9, 0);
    s.add(Source::Sequence { id: inner });
    assert!(s.draw(0.0).differs(&i) <= 1);
}

#[test]
fn fades_shadows_and_borders() {
    let mut s = Stage::new(200, 200);
    s.solid(WHITE);
    let id = s.picture(100, 100, |_, _| [200, 0, 0, 255]);
    s.set(id, &[(Prop::Zoom, 50.0)]);
    s.clip(id).fade_in = Time::from_secs(1.0);
    near(s.draw(0.5).at(100, 100), [228, 128, 128, 255], 1);
    s.effect(id, EffectKind::DropShadow, &[20.0, 135.0, 4.0, 60.0]);
    s.effect(id, EffectKind::Border, &[6.0]).color = Some(Color::rgb(0, 0, 200));
    let i = s.draw(2.0);
    near(i.at(100, 100), [200, 0, 0, 255], 0);
    near(i.at(52, 100), [0, 0, 200, 255], 0);
    near(i.at(44, 100), WHITE, 0);
    // below and to the right, 60 % black
    near(i.at(156, 120), [102, 102, 102, 255], 3);
    near(i.at(195, 195), WHITE, 0);
}

#[test]
fn texts_are_drawn_where_they_are_clicked() {
    let mut s = Stage::new(640, 360);
    let id = s.add(Source::Text(Box::new(Text { text: "HOH".into(), ..Text::default() })));
    s.set(id, &[(Prop::PosX, 60.0), (Prop::PosY, 40.0)]);
    let i = s.draw(2.0);
    let [area, x, y, ..] = moments(&i);
    assert!(area > 100.0, "nothing is seen");
    let q = qedit_render::clip_quad(&s.p, s.p.active, id, Time::from_secs(2.0)).unwrap();
    let (cx, cy) = ((q[0].0 + q[2].0) / 2.0, (q[0].1 + q[2].1) / 2.0);
    assert!((cx - 380.0).abs() < 0.01 && (cy - 140.0).abs() < 0.01);
    assert!((x - cx).abs() < 3.0 && (y - cy).abs() < 12.0, "{x} {y} instead of {cx} {cy}");
}

#[test]
fn a_missing_frame_shows_the_last_one_of_its_clip() {
    let mut s = Stage::new(40, 30);
    s.picture(40, 30, |_, _| [9, 99, 199, 255]);
    let gpu = renderer().gpu().clone();
    let mut r = Renderer::new(&gpu);
    let draw = |r: &mut Renderer, there: bool| {
        let frames = |n: &qedit_render::Need| s.frames.get(&n.media).filter(|_| there).cloned();
        read_rgba(&gpu, r.render(&s.scene(0.0), &frames, 40, 30)).unwrap()[..4].to_vec()
    };
    assert_eq!(draw(&mut r, false), BLACK);
    assert_eq!(draw(&mut r, true), [9, 99, 199, 255]);
    assert_eq!(draw(&mut r, false), [9, 99, 199, 255]);
    r.forget();
    assert_eq!(draw(&mut r, false), BLACK);
}

#[test]
fn readback_keeps_the_order() {
    let r = renderer();
    let gpu = r.gpu().clone();
    drop(r);
    for pixels in [Pixels::Rgba, Pixels::Nv12] {
        let mut back = Readback::new(&gpu, 38, 22, pixels, 3);
        let mut seen = vec![];
        for i in 0..7u8 {
            if back.full() {
                seen.push(back.pop(|d| d[0]).unwrap().unwrap());
            }
            let mut s = Stage::new(38, 22);
            s.solid([i * 30, i * 30, i * 30, 255]);
            let mut r = renderer();
            back.push(r.render(&s.scene(0.0), &|_| None, 38, 22));
        }
        while let Some(v) = back.pop(|d| (d.len() == pixels.bytes(38, 22)).then_some(d[0]).unwrap()).unwrap()
        {
            seen.push(v);
        }
        let want = |i: u8| {
            if pixels == Pixels::Rgba { i * 30 } else { (16.5 + 219.0 * i as f64 * 30.0 / 255.0) as u8 }
        };
        assert_eq!(seen, (0..7).map(want).collect::<Vec<_>>());
    }
}

#[test]
fn scopes_measure() {
    let mut s = Stage::new(320, 180);
    s.solid([128, 128, 128, 255]);
    let mut r = renderer();
    let gpu = r.gpu().clone();
    // a texture of its own: the renderer's would be drawn over by the next test
    let picture = qedit_render::output(&gpu, 320, 180);
    r.render_into(&s.scene(0.0), &|_| None, 320, 180, &picture.create_view(&Default::default()));
    drop(r);
    let mut scopes = Scopes::new(&gpu);
    let mut draw = |what| {
        let t = scopes.draw(&picture, what, 256, 256, 1.0).clone();
        Image { w: 256, h: 256, data: read_rgba(&gpu, &t).unwrap() }
    };
    let lit = |i: &Image, x: usize, y: usize| i.at(x, y)[3] > 150;
    let wave = draw(Scope::Waveform);
    let rows: Vec<usize> = (0..256).filter(|y| lit(&wave, 100, *y)).collect();
    assert!(!rows.is_empty() && rows.iter().all(|y| (124..132).contains(y)), "{rows:?}");
    let parade = draw(Scope::Parade);
    assert!(parade.at(40, 128)[0] > parade.at(40, 128)[2] && parade.at(210, 128)[2] > parade.at(210, 128)[0]);
    assert!(lit(&draw(Scope::Vectorscope), 128, 128));
    assert!(lit(&draw(Scope::Histogram), 128, 200));
}

#[test]
fn text_is_as_sharp_at_any_size() {
    // the same title at sizes the text engine has a step for (1080p) and hasn't (900p)
    let mut s = Stage::new(1920, 1080);
    s.add(Source::Text(Box::new(Text { text: "Illinois hill".into(), size: 5.0, ..Text::default() })));
    let steep = |h: u32| {
        let i = s.draw_scene(&s.scene(2.0), h * 16 / 9, h);
        let step = |x: usize, y: usize| i.at(x, y)[1].abs_diff(i.at(x + 1, y)[1]) as f64;
        let steps = (0..i.h).flat_map(|y| (0..i.w - 1).map(move |x| (x, y))).map(|(x, y)| step(x, y));
        // how much of all change happens in steps of more than half the range
        let (mut large, mut all) = (0.0, 0.0);
        steps.for_each(|v| {
            all += v;
            large += if v > 127.0 { v } else { 0.0 };
        });
        large / all
    };
    let (fits, between) = (steep(1080), steep(900));
    assert!(between > fits * 0.8, "{between} instead of {fits}");
}

/// Mean colours of 16 x 9 fields.
fn fields(i: &Image) -> Vec<[f64; 3]> {
    let (fw, fh) = (i.w / 16, i.h / 9);
    let mut sums = vec![[0.0; 3]; 16 * 9];
    for (x, y, p) in i.pixels() {
        (0..3).for_each(|c| sums[y / fh * 16 + x / fw][c] += p[c] as f64 / (fw * fh) as f64);
    }
    sums
}

#[test]
fn a_small_viewer_shows_what_the_export_will_look_like() {
    let mut s = Stage::new(1280, 720);
    let wide = |x: u32, y: u32| photo(x / 4, y / 4);
    let id = s.picture(1280, 720, wide);
    let compare = |s: &Stage, now: &qedit_render::Scene, name: &str| {
        let (large, small) = (fields(&s.draw_scene(now, 1280, 720)), fields(&s.draw_scene(now, 640, 360)));
        let far = large.iter().zip(&small).flat_map(|(a, b)| (0..3).map(move |c| (a[c] - b[c]).abs()));
        let (mut most, mut all) = (0f64, 0.0);
        far.for_each(|d| (most, all) = (most.max(d), all + d));
        let mean = all / (16.0 * 9.0 * 3.0);
        assert!(mean < 1.5 && most < 14.0, "{name}: {mean:.2} off, at most {most:.1}");
    };
    for meta in EFFECTS.iter().filter(|m| !m.file) {
        s.clip(id).effects.clear();
        s.effect(id, meta.kind, &[]);
        compare(&s, &s.scene(0.0), meta.name);
    }
    s.clip(id).effects.clear();
    for p in [Prop::Sharpen, Prop::Vignette, Prop::Grain] {
        s.clip(id).props = Props::default();
        s.set(id, &[(p, 50.0)]);
        compare(&s, &s.scene(1.0), p.meta().name);
    }
    s.clip(id).props = Props::default();
    s.picture(1280, 720, |x, y| wide(y, x));
    let mut next = s.p.seq_mut().video[1].clips.remove(0);
    next.start = Time::from_secs(4.0);
    let next = s.p.seq_mut().video[0].clips.push_mut(next);
    next.trans_in =
        Some(Transition { kind: TransitionKind::Spin, dur: Time::from_secs(1.0), ease: Ease::Linear });
    let mut now = s.scene(4.4);
    for (new, _, name) in TransitionKind::ALL {
        let qedit_render::Item::Transition { kind, .. } = &mut now.items[0] else { panic!() };
        *kind = *new;
        compare(&s, &now, name);
    }
}

#[test]
fn can_work_on_another_thread() {
    fn sent<T: Send>() {}
    sent::<Renderer>();
    sent::<Readback>();
    sent::<Scopes>();
}

/// A file of 5 pictures per second on a timeline of 25, whose picture `n` is made by `f`.
fn film(s: &mut Stage, count: u32, f: impl Fn(u32, u32, f64) -> Px) -> (ClipId, Vec<Arc<Frame>>) {
    let (w, h) = (s.p.seq().width, s.p.seq().height);
    let make = |n: u32| {
        let data = (0..w * h).flat_map(|i| f(i % w, i / w, n as f64)).collect();
        Arc::new(Frame::new(w, h, Layout::Rgba, data))
    };
    let frames: Vec<_> = (0..count).map(make).collect();
    let clip = s.picture(w, h, |_, _| BLACK);
    let m = s.p.media.last_mut().unwrap();
    m.kind = MediaKind::Video;
    m.info.fps = Some(Fps::new(5, 1));
    m.info.dur = Time::from_secs(count as f64 / 5.0);
    (clip, frames)
}
/// Draws one frame of the timeline.
fn film_at(s: &Stage, frames: &[Arc<Frame>], n: i64) -> Image {
    let (w, h) = (s.p.seq().width, s.p.seq().height);
    let of = |t: Time| frames.get(Fps::new(5, 1).frame(t + Time(9)) as usize).cloned();
    let mut r = renderer();
    let scene = scene(&s.p, s.p.active, s.p.seq().fps.time(n));
    let picture = r.render(&scene, &|n| of(n.source), w, h).clone();
    let data = read_rgba(r.gpu(), &picture).unwrap();
    Image { w: w as usize, h: h as usize, data }
}
fn psnr(a: &Image, b: &Image) -> f64 {
    let sum: f64 = a.data.iter().zip(&b.data).map(|(a, b)| (a.abs_diff(*b) as f64).powi(2)).sum();
    10.0 * (255.0f64.powi(2) * a.data.len() as f64 / sum.max(1.0)).log10()
}

/// Something with a pattern moves in front of a background that moves the other way. What optical flow makes between two
/// pictures is much closer to the truth than a blend, at a cut nothing is mixed, and held drawings stay as they are.
#[test]
fn pictures_in_between_are_like_real_ones() {
    let mut s = Stage::new(480, 270);
    let look = |x: u32, y: u32, n: f64| {
        let (px, py) = (x as f64 - 100.0 - 20.0 * n, y as f64 - 90.0 - 5.0 * n);
        // spots of several sizes, never the same twice, like in a photo
        let spots = |x: f64, y: f64, seed: i64| {
            let dot = |x: f64, y: f64| {
                let n = (x as i64 * 73_856_093) ^ (y as i64 * 19_349_663) ^ (seed * 83_492_791);
                (n.wrapping_mul(n.wrapping_mul(n) & 0xffff_ffff) >> 11 & 255) as f64
            };
            let (i, j, u, v) = (x.floor(), y.floor(), x - x.floor(), y - y.floor());
            let row = |j: f64| dot(i, j) * (1.0 - u) + dot(i + 1.0, j) * u;
            row(j) * (1.0 - v) + row(j + 1.0) * v
        };
        let at = |x: f64, y: f64, a: f64| {
            let c = |s: i64| {
                let (x, y) = (x + 900.0, y + 900.0);
                (0.6 * spots(x / 23.0, y / 23.0, s + a as i64) + 0.4 * spots(x / 6.0, y / 6.0, s + 50)) as u8
            };
            [c(1), c(2), c(3), 255]
        };
        if (0.0..120.0).contains(&px) && (0.0..100.0).contains(&py) {
            at(px, py, 9.0)
        } else {
            at(x as f64 + 10.0 * n, y as f64, 0.0)
        }
    };
    let (clip, mut frames) = film(&mut s, 4, look);
    let mut draw = |frames: &[Arc<Frame>], way: Between, n: i64| {
        s.clip(clip).between = way;
        film_at(&s, frames, n)
    };
    for (n, share) in [(6, 1.2), (8, 1.6)] {
        let data = (0..480 * 270).flat_map(|i| look(i % 480, i / 480, share)).collect();
        let truth = Image { w: 480, h: 270, data };
        let [off, blend, flow] = Between::ALL.map(|(way, _)| psnr(&draw(&frames, way, n), &truth));
        if renderer().gpu().software {
            assert_eq!(flow, blend, "without a graphics card it is a blend");
        } else {
            assert!(flow > blend + 8.0 && flow > off + 8.0, "{off:.1} {blend:.1} {flow:.1} dB");
        }
    }
    let first = draw(&frames, Between::Nearest, 5);
    assert!(psnr(&first, &draw(&frames, Between::Motion, 5)) > 60.0, "a real picture stays as it is");
    if renderer().gpu().software {
        return;
    }
    frames[2] = Arc::new(Frame::new(480, 270, Layout::Rgba, frames[1].data.to_vec()));
    assert!(psnr(&first, &draw(&frames, Between::Motion, 7)) > 45.0, "a held drawing");
    let other = (0..480 * 270).flat_map(|i| colourful(i % 480 / 9 + 7, i / 480 / 9)).collect();
    frames[2] = Arc::new(Frame::new(480, 270, Layout::Rgba, other));
    assert!(psnr(&first, &draw(&frames, Between::Motion, 6)) > 45.0, "before a cut");
}

/// Keyframed movement is smeared along its way, by as much as the shutter is open, and only while something moves.
#[test]
fn movement_is_blurred() {
    let mut s = Stage::new(320, 180);
    let id = s.solid(WHITE);
    s.set(id, &[(Prop::Zoom, 25.0)]);
    let x = s.clip(id).props.0.entry(Prop::PosX).or_insert(Param::new(0.0));
    // 10 pixels a frame for a second, then it stands still
    x.set_key(Time::ZERO, -125.0);
    x.set_key(Time::SECOND, 125.0);
    let sharp = s.draw(0.52);
    let still = s.draw(2.0);
    s.set(id, &[(Prop::MotionBlur, 100.0)]);
    let soft = s.draw(0.52);
    assert_eq!(still.differs(&s.draw(2.0)), 0, "nothing moves there");
    let greys = |i: &Image| (0..320).filter(|x| (13..242).contains(&i.at(*x, 90)[0])).count();
    let light = |i: &Image| i.pixels().map(|p| p.2[0] as f64).sum::<f64>();
    assert!(greys(&sharp) <= 2, "{}", greys(&sharp));
    // both edges are as wide as the way it goes in one frame
    assert!((14..=22).contains(&greys(&soft)), "{}", greys(&soft));
    assert!((light(&soft) / light(&sharp) - 1.0).abs() < 0.02);
    assert_eq!(soft.at(160, 90), WHITE);
}

/// Blur of what moves in a video, of a transition that moves, and of shaking.
#[test]
fn other_movement_is_blurred_too() {
    let mut s = Stage::new(320, 180);
    let bar = |x: u32, y: u32, n: f64| {
        let inside = (60.0..120.0).contains(&(x as f64 - 24.0 * n)) && (40..140).contains(&y);
        if inside { [200 + (y % 40) as u8, 180, 90, 255] } else { [20, 30, 60 + (y % 30) as u8, 255] }
    };
    let (id, frames) = film(&mut s, 5, bar);
    // the width of the bar's left edge in the middle row
    let edge = |i: &Image| (0..320).filter(|x| (45..175).contains(&i.at(*x, 90)[1])).count();
    let sharp = film_at(&s, &frames, 10);
    s.set(id, &[(Prop::MotionBlur, 100.0)]);
    assert_eq!(sharp.differs(&film_at(&s, &frames, 10)), 0, "nothing moves but the video");
    s.clip(id).blur_of = BlurOf::Picture;
    let soft = film_at(&s, &frames, 10);
    if renderer().gpu().software {
        return assert_eq!(sharp.differs(&soft), 0);
    }
    assert!(edge(&sharp) <= 2 && edge(&soft) >= 4, "{} {}", edge(&sharp), edge(&soft));
    assert_eq!(soft.at(10, 90), sharp.at(10, 90), "what stands still stays sharp");

    let mut s = Stage::new(320, 180);
    let id = s.solid(WHITE);
    let kind = TransitionKind::ALL.iter().find(|k| k.1.contains("Push")).unwrap().0;
    s.clip(id).trans_in = Some(Transition { kind, dur: Time::SECOND, ease: Ease::Linear });
    let sharp = s.draw(0.52);
    s.set(id, &[(Prop::MotionBlur, 100.0)]);
    assert!(s.draw(0.52).differs(&sharp) > 40, "a transition");

    let mut s = Stage::new(320, 180);
    let id = s.picture(320, 180, colourful);
    s.effect(id, EffectKind::Shake, &[]);
    let sharp = s.draw(0.52);
    s.set(id, &[(Prop::MotionBlur, 100.0)]);
    assert!(s.draw(0.52).differs(&sharp) > 10, "shaking");
}

#[test]
fn a_motion_tile_fills_the_frame_with_mirrored_copies() {
    let (w, h) = (160u32, 90u32);
    let mut s = Stage::new(w, h);
    s.solid([0, 255, 0, 255]);
    let id = s.picture(w, h, photo);
    s.effect(id, EffectKind::MotionTile, &[]);
    // where it fills the frame it changes nothing
    let plain = s.draw(0.0);
    for (x, y, p) in plain.pixels() {
        assert_eq!(p, photo(x as u32, y as u32), "{x} {y}");
    }
    // moved by 40 to the right and 20 up: the picture itself stays exact, beside it is its mirror image
    s.set(id, &[(Prop::PosX, 40.0), (Prop::PosY, 20.0)]);
    for (x, y, p) in s.draw(0.0).pixels() {
        let from = |v: i32, n: i32| if v < 0 { -v - 1 } else if v >= n { 2 * n - 1 - v } else { v } as u32;
        near(p, photo(from(x as i32 - 40, 160), from(y as i32 + 20, 90)), 1);
    }
    // small, turned and shaken: no green anywhere, although only this clip is asked for
    s.set(id, &[(Prop::Zoom, 30.0), (Prop::Rotation, 25.0)]);
    s.effect(id, EffectKind::Shake, &[100.0, 100.0, 300.0, 300.0]);
    let now = s.scene(0.7);
    assert_eq!(now.items.len(), 1, "it covers what is below");
    let i = s.draw_scene(&now, w, h);
    let mean = |n: usize| i.pixels().map(|p| p.2[n] as f64).sum::<f64>() / (w * h) as f64;
    assert!((90.0..165.0).contains(&mean(0)) && (90.0..165.0).contains(&mean(1)), "{} {}", mean(0), mean(1));
    // next to each other instead: 25 % large, four in a row
    let mut s = Stage::new(w, h);
    let id = s.picture(w, h, photo);
    s.effect(id, EffectKind::MotionTile, &[25.0, 0.0, 0.0, 0.0]);
    let i = s.draw(0.0);
    for (x, y) in [(3, 7), (17, 20), (30, 60)] {
        near(i.at(x, y), i.at(x + 80, y), 3);
        near(i.at(x, y), i.at(x + 40, y), 3);
    }
}

/// What edits are full of: a fast zoom and a shake with motion blur, with mirrored copies around the picture.
#[test]
fn blurred_movement_over_a_motion_tile_has_no_gaps() {
    let (w, h) = (160u32, 90u32);
    let mut s = Stage::new(w, h);
    s.solid([0, 255, 0, 255]);
    let id = s.picture(
        w,
        h,
        |x, y| if (x / 10 + y / 10) % 2 == 0 { [200, 0, 60, 255] } else { [90, 0, 200, 255] },
    );
    s.effect(id, EffectKind::Shake, &[]);
    s.effect(id, EffectKind::MotionTile, &[]);
    let x = s.clip(id).props.0.entry(Prop::PosX).or_insert(Param::new(0.0));
    x.set_key(Time::ZERO, -80.0);
    x.set_key(Time::SECOND, 80.0);
    let zoom = s.clip(id).props.0.entry(Prop::Zoom).or_insert(Param::new(100.0));
    zoom.set_key(Time::ZERO, 60.0);
    zoom.set_key(Time::SECOND, 90.0);
    let sharp = s.draw(0.4);
    s.set(id, &[(Prop::MotionBlur, 150.0)]);
    let soft = s.draw(0.4);
    for i in [&sharp, &soft] {
        let green = i.pixels().filter(|p| p.2[1] > 6).count();
        assert_eq!(green, 0, "what is below shows through");
    }
    assert!(sharp.differs(&soft) > 40, "{}", sharp.differs(&soft));
    // cut out with a mask, it doesn't cover what is below any more
    s.clip(id).masks.push(qedit_core::Mask::new(qedit_core::MaskId(77), qedit_core::MaskShape::Ellipse));
    assert_eq!(s.scene(0.4).items.len(), 2);
}

#[test]
fn a_sticker_outline_follows_the_shape() {
    let mut s = Stage::new(200, 200);
    s.solid(BLACK);
    let disc = |x: u32, y: u32| {
        let far = (x as f32 - 99.5).hypot(y as f32 - 99.5);
        [200, 40, 40, ((40.5 - far).clamp(0.0, 1.0) * 255.0) as u8]
    };
    let id = s.picture(200, 200, disc);
    s.effect(id, EffectKind::StickerOutline, &[12.0, 0.0, 0.0, 0.0]);
    let i = s.draw(0.0);
    for (x, y, p) in i.pixels() {
        let far = (x as f64 - 99.5).hypot(y as f64 - 99.5);
        match far {
            f if f < 38.0 => near(p, [200, 40, 40, 255], 1),
            f if (42.5..50.5).contains(&f) => near(p, WHITE, 1),
            f if f > 54.0 => near(p, BLACK, 1),
            _ => {}
        }
    }
    s.clip(id).effects[0].params[2].value = 100.0;
    s.clip(id).effects[0].params[3].value = 30.0;
    let i = s.draw(0.0);
    let glow: Vec<u8> = (0..5).map(|n| i.at(155 + n * 6, 100)[1]).collect();
    assert!(glow.is_sorted_by(|a, b| a > b) && glow[0] > 120, "{glow:?}");
    assert_eq!(i.at(190, 100), BLACK);
}

#[test]
fn flashes_and_impact_frames_count_from_the_clips_start() {
    let mut s = Stage::new(64, 64);
    let id = s.picture(64, 64, |x, _| if x < 32 { [30, 30, 30, 255] } else { [220, 220, 220, 255] });
    s.effect(id, EffectKind::ImpactFrame, &[100.0, 2.0, 50.0, 0.0, 1.0, 1.0]);
    let sides = |t: f64| {
        let i = s.draw(t);
        (i.at(8, 8)[0], i.at(56, 8)[0])
    };
    assert_eq!((sides(0.0), sides(0.04), sides(0.08)), ((255, 0), (0, 255), (30, 220)));
    s.clip(id).effects.clear();
    s.effect(id, EffectKind::Flash, &[100.0, 5.0, 50.0]);
    let at = |t: f64| s.draw(t).at(8, 8)[0];
    assert_eq!((at(0.0), at(0.2), at(0.16)), (255, 255, 30));
    assert!((60..250).contains(&at(0.08)), "{}", at(0.08));
}

#[test]
fn fast_transitions_leave_no_gaps_at_the_edges() {
    use TransitionKind as K;
    let mut s = Stage::new(160, 90);
    s.picture(160, 90, |_, _| WHITE);
    let id = s.picture(160, 90, |_, _| WHITE);
    let mut next = s.p.seq_mut().video[1].clips.remove(0);
    assert_eq!(next.id, id);
    next.start = Time::from_secs(4.0);
    next.trans_in =
        Some(Transition { kind: K::Cube, dur: Time::from_secs(1.0), ease: qedit_core::Ease::Linear });
    s.p.seq_mut().video[0].clips.push(next);
    let mut now = s.scene(4.5);
    // the cube has a dark side, but there is one everywhere
    for (kind, least) in [
        (K::WhipLeft, 254),
        (K::WhipDown, 254),
        (K::ThroughIn, 254),
        (K::ThroughOut, 254),
        (K::Whirl, 254),
        (K::ShakeCut, 254),
        (K::Stretch, 254),
        (K::Elastic, 254),
        (K::Shutter, 254),
        (K::RgbSplit, 254),
        (K::Cube, 80),
    ] {
        for step in 0..=40 {
            let qedit_render::Item::Transition { kind: k, at, .. } = &mut now.items[0] else { panic!() };
            (*k, *at) = (kind, step as f64 / 40.0);
            let darkest = s.draw_scene(&now, 160, 90).pixels().map(|p| p.2[0]).min().unwrap();
            assert!(darkest >= least, "{kind:?} at {step}/40: {darkest}");
        }
    }
}
