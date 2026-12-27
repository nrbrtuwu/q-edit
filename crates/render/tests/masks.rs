//! Masks on clips, drawn small and without a window.
use qedit_core::*;
use qedit_media::{Frame, Layout};
use qedit_render::{Gpu, Renderer, read_rgba, scene};
use std::sync::{Arc, Mutex, OnceLock};

type Px = [u8; 4];
const W: usize = 200;
const H: usize = 100;

fn draw_part(p: &Project, frames: &[(MediaId, Arc<Frame>)], view: Option<Rect>, w: u32, h: u32) -> Vec<Px> {
    static ONE: OnceLock<Mutex<Renderer>> = OnceLock::new();
    let backend = std::env::var("DX12").is_ok().then_some(wgpu::Backends::DX12);
    let make = || Mutex::new(Renderer::new(&Gpu::headless(backend).expect("a graphics card")));
    let mut r = ONE.get_or_init(make).lock().unwrap_or_else(|e| e.into_inner());
    let mut s = scene(p, p.active, Time::ZERO);
    s.view = view.unwrap_or(s.view);
    let find = |n: &qedit_render::Need| frames.iter().find(|f| f.0 == n.media).map(|f| f.1.clone());
    let t = r.render(&s, &find, w, h).clone();
    let data = read_rgba(r.gpu(), &t).unwrap();
    data.chunks(4).map(|c| c.try_into().unwrap()).collect()
}

/// V1 white, above it a black clip `id` with masks: how much is black at a pixel is how much of the clip is seen.
struct Test {
    p: Project,
    id: ClipId,
    frames: Vec<(MediaId, Arc<Frame>)>,
}

impl Test {
    fn new(source: Source) -> Test {
        let mut p = Project::new(W as u32, H as u32, Fps::new(25, 1), 3, 0);
        let mut ids = vec![];
        for (track, source) in [Source::Solid { color: Color::WHITE }, source].into_iter().enumerate() {
            let id = ClipId(p.new_id());
            p.seq_mut().video[track].clips.push(Clip::new(id, source, Time::ZERO, Time::from_secs(4.0)));
            ids.push(id);
        }
        Test { p, id: ids[1], frames: vec![] }
    }
    fn black() -> Test {
        Test::new(Source::Solid { color: Color::BLACK })
    }
    /// A clip that shows a picture of the frame's size.
    fn picture(f: impl Fn(usize, usize) -> Px) -> Test {
        let mut t = Test::black();
        let data = (0..W * H).flat_map(|i| f(i % W, i / W)).collect();
        let id = MediaId(t.p.new_id());
        let info = MediaInfo { width: W as u32, height: H as u32, ..Default::default() };
        t.p.media.push(Media {
            id,
            path: "x.png".into(),
            rel: None,
            name: String::new(),
            kind: MediaKind::Image,
            info,
            bin: None,
            label: Label::None,
            mark_in: None,
            mark_out: None,
            proxy: None,
            beats: None,
            offline: false,
        });
        t.frames.push((id, Arc::new(Frame::new(W as u32, H as u32, Layout::Rgba, data))));
        t.clip().source = Source::Media { id, stream: 0 };
        t
    }
    fn clip(&mut self) -> &mut Clip {
        self.p.seq_mut().clip_mut(self.id).unwrap()
    }
    /// Adds a mask from l, t to r, b in pixels of the frame.
    fn mask(&mut self, shape: MaskShape, [l, t, r, b]: [f64; 4]) -> &mut Mask {
        let id = self.id;
        let id = edit::add_mask(&mut self.p, id, Mask::new(MaskId(0), shape)).unwrap();
        let m = self.clip().mask_mut(id).unwrap();
        let (w, h) = (W as f64, H as f64);
        m.set_center(Time::ZERO, ((l + r) / 2.0 / w - 0.5, (t + b) / 2.0 / h - 0.5));
        m.props.set(Prop::MaskW, Time::ZERO, (r - l) / w * 100.0);
        m.props.set(Prop::MaskH, Time::ZERO, (b - t) / h * 100.0);
        m
    }
    fn draw(&self) -> Vec<Px> {
        draw_part(&self.p, &self.frames, None, W as u32, H as u32)
    }
    /// How much of the black clip is seen, 0..1.
    fn seen(&self) -> impl Fn(usize, usize) -> f64 + use<> {
        let all = self.draw();
        move |x, y| 1.0 - all[y * W + x][0] as f64 / 255.0
    }
}

fn set(m: &mut Mask, values: &[(Prop, f64)]) {
    values.iter().for_each(|(p, v)| m.props.set(*p, Time::ZERO, *v));
}
#[track_caller]
fn near(a: f64, b: f64, by: f64) {
    assert!((a - b).abs() <= by, "{a} should be {b}");
}

#[test]
fn shapes_cut_out_with_smooth_edges() {
    let mut t = Test::black();
    t.mask(MaskShape::Rectangle, [40.0, 20.5, 120.0, 80.0]);
    let at = t.seen();
    assert_eq!((at(39, 50), at(40, 50), at(119, 50), at(120, 50)), (0.0, 1.0, 1.0, 0.0));
    assert_eq!((at(80, 19), at(80, 21), at(80, 79), at(80, 80)), (0.0, 1.0, 1.0, 0.0));
    near(at(80, 20), 0.5, 0.03);
    // round corners and an ellipse have the area they should have
    let sum = |t: &Test| t.draw().iter().map(|p| 1.0 - p[0] as f64 / 255.0).sum::<f64>();
    let m = t.clip().masks.last_mut().unwrap();
    m.shape = MaskShape::Ellipse;
    near(sum(&t) / (std::f64::consts::PI * 40.0 * 29.75), 1.0, 0.005);
    let m = t.clip().masks.last_mut().unwrap();
    m.shape = MaskShape::Rectangle;
    set(m, &[(Prop::MaskRound, 100.0)]);
    let r = 29.75;
    near(sum(&t) / (80.0 * 59.5 - (4.0 - std::f64::consts::PI) * r * r), 1.0, 0.005);
}

#[test]
fn masks_work_together() {
    let mut t = Test::black();
    t.mask(MaskShape::Rectangle, [20.0, 20.0, 100.0, 80.0]);
    t.mask(MaskShape::Rectangle, [80.0, 20.0, 180.0, 80.0]);
    let at = t.seen();
    assert_eq!([at(50, 50), at(90, 50), at(150, 50), at(190, 50)], [1.0, 1.0, 1.0, 0.0]);
    t.clip().masks[1].mode = MaskMode::Subtract;
    let at = t.seen();
    assert_eq!([at(50, 50), at(90, 50), at(150, 50)], [1.0, 0.0, 0.0]);
    t.clip().masks[1].mode = MaskMode::Intersect;
    let at = t.seen();
    assert_eq!([at(50, 50), at(90, 50), at(150, 50)], [0.0, 1.0, 0.0]);
    t.clip().masks[1].invert = true;
    let at = t.seen();
    assert_eq!([at(50, 50), at(90, 50), at(150, 50)], [1.0, 0.0, 0.0]);
    // a first one that takes away takes it from the whole picture
    t.clip().masks.remove(0);
    t.clip().masks[0].invert = false;
    t.clip().masks[0].mode = MaskMode::Subtract;
    set(&mut t.clip().masks[0], &[(Prop::MaskOpacity, 50.0)]);
    let at = t.seen();
    near(at(50, 50), 1.0, 0.0);
    near(at(150, 50), 0.5, 0.01);
    t.clip().masks[0].on = false;
    assert_eq!(t.seen()(150, 50), 1.0);
}

#[test]
fn feather_fades_evenly_on_either_side() {
    let mut t = Test::black();
    for feather in [8.0, 40.0] {
        t.clip().masks.clear();
        let m = t.mask(MaskShape::Rectangle, [60.0, -200.0, 500.0, 300.0]);
        set(m, &[(Prop::MaskFeather, feather)]);
        let half = feather as usize / 2;
        for (side, middle) in
            [(FeatherSide::Both, 60), (FeatherSide::Inside, 60 + half), (FeatherSide::Outside, 60 - half)]
        {
            t.clip().masks[0].side = side;
            let at = t.seen();
            near((at(middle - 1, 50) + at(middle, 50)) / 2.0, 0.5, 0.02);
            assert!(
                at(middle - half - 2, 50) < 0.05 && at(middle + half + 1, 50) > 0.95,
                "{side:?} {feather}"
            );
            assert!((10..190).all(|x| at(x, 50) <= at(x + 1, 50) + 0.005), "no steps back");
        }
    }
}

#[test]
fn a_path_grows_and_shrinks() {
    let triangle = |t: &mut Test| {
        let at = |x: f64, y: f64| MaskPoint::corner((x / W as f64 - 0.5, y / H as f64 - 0.5));
        let id = t.id;
        let m = Mask::path(MaskId(0), vec![at(20.0, 10.0), at(180.0, 10.0), at(20.0, 90.0)]);
        edit::add_mask(&mut t.p, id, m);
    };
    let mut t = Test::black();
    triangle(&mut t);
    let at = t.seen();
    assert_eq!([at(18, 50), at(21, 50), at(98, 47), at(103, 53)], [0.0, 1.0, 1.0, 0.0]);
    set(&mut t.clip().masks[0], &[(Prop::MaskExpand, 8.0)]);
    let at = t.seen();
    assert_eq!([at(11, 50), at(13, 50), at(103, 53)], [0.0, 1.0, 1.0]);
    set(&mut t.clip().masks[0], &[(Prop::MaskExpand, -8.0)]);
    let at = t.seen();
    assert_eq!([at(26, 50), at(29, 50), at(98, 47), at(60, 40)], [0.0, 1.0, 0.0, 1.0]);
}

#[test]
fn masks_stay_on_the_picture() {
    // a mask in the upper left quarter of the clip
    let mut t = Test::black();
    t.mask(MaskShape::Rectangle, [20.0, 10.0, 60.0, 30.0]);
    let check = |t: &Test, yes: (usize, usize), no: (usize, usize)| {
        let at = t.seen();
        assert_eq!((at(yes.0, yes.1), at(no.0, no.1)), (1.0, 0.0));
    };
    check(&t, (40, 20), (160, 20));
    t.clip().flip_h = true;
    check(&t, (160, 20), (40, 20));
    t.clip().flip_h = false;
    // half the size around the middle, and moved
    t.clip().props.set(Prop::Zoom, Time::ZERO, 50.0);
    t.clip().props.set(Prop::PosX, Time::ZERO, 30.0);
    check(&t, (100, 35), (40, 20));
    // a quarter turn: what was left is on top, half of it outside of the frame
    t.clip().props.0.clear();
    t.clip().props.set(Prop::Rotation, Time::ZERO, 90.0);
    check(&t, (130, 5), (40, 20));
}

#[test]
fn the_same_at_any_size_and_in_every_part() {
    let mut t = Test::black();
    let m = t.mask(MaskShape::Ellipse, [30.0, 10.0, 130.0, 90.0]);
    set(m, &[(Prop::MaskFeather, 12.0), (Prop::MaskTurn, 20.0)]);
    let one = t.draw();
    let big = draw_part(&t.p, &t.frames, None, 3 * W as u32, 3 * H as u32);
    // seen from close by, as in a viewer that is zoomed in
    let view = Rect { x: 20.0, y: 5.0, w: 50.0, h: 40.0 };
    let part = draw_part(&t.p, &t.frames, Some(view), 150, 120);
    for y in 0..H {
        for x in 0..W {
            near(one[y * W + x][0] as f64, big[(3 * y + 1) * 3 * W + 3 * x + 1][0] as f64, 5.0);
        }
    }
    for y in 0..120 {
        for x in 0..150 {
            near(part[y * 150 + x][0] as f64, big[(y + 15) * 3 * W + x + 60][0] as f64, 3.0);
        }
    }
}

#[test]
fn adjustments_and_blur_boxes_work_only_inside() {
    let mut t = Test::new(Source::Adjustment);
    t.clip().props.set(Prop::GainY, Time::ZERO, -1.0);
    let whole = t.seen()(150, 50);
    assert!(whole > 0.3);
    t.mask(MaskShape::Rectangle, [20.0, 20.0, 100.0, 80.0]);
    let at = t.seen();
    near(at(50, 50), whole, 0.005);
    assert_eq!((at(150, 50), at(50, 10)), (0.0, 0.0));
    t.clip().blend = Blend::Multiply;
    let at = t.seen();
    assert!(at(50, 50) > 0.3 && at(150, 50) == 0.0);
    let mut t = Test::new(Source::Hide { style: HideStyle::Solid, ellipse: false, color: Color::BLACK });
    set_box(&mut t);
    t.mask(MaskShape::Rectangle, [0.0, 0.0, 100.0, 100.0]);
    let at = t.seen();
    // the mask is the left half of the box, which is 100 x 50 in the middle
    assert_eq!((at(60, 50), at(140, 50), at(60, 10)), (1.0, 0.0, 0.0));
}

fn set_box(t: &mut Test) {
    t.clip().props.set(Prop::BoxW, Time::ZERO, 50.0);
    t.clip().props.set(Prop::BoxH, Time::ZERO, 50.0);
}

#[test]
fn colours_and_effects_of_a_clip_only_inside_its_mask() {
    let mut t = Test::picture(|_, _| [200, 40, 40, 255]);
    let mut e = Effect::new(EffectKind::BlackWhite);
    e.params[0] = Param::new(100.0);
    t.clip().effects.push(e);
    t.mask(MaskShape::Rectangle, [20.0, 20.0, 100.0, 80.0]);
    t.clip().mask_effects = true;
    let all = t.draw();
    let (a, b) = (all[50 * W + 50], all[50 * W + 150]);
    assert!(a[0].abs_diff(a[1]) < 3 && b == [200, 40, 40, 255], "{a:?} {b:?}");
    t.clip().mask_effects = false;
    let all = t.draw();
    assert_eq!((all[50 * W + 50], all[50 * W + 150]), (a, [255; 4]));
}

#[test]
fn green_screen_and_masks() {
    // a red person in front of green, and a lamp stand at the right that the key can't remove
    let mut t = Test::picture(|x, y| match (x, y) {
        (60..100, 20..) => [200, 40, 40, 255],
        (160..180, _) => [90, 90, 90, 255],
        _ => [20, 220, 30, 255],
    });
    t.clip().effects.push(Effect::new(EffectKind::ChromaKey));
    let px = |t: &Test, x: usize| t.draw()[50 * W + x];
    let keyed = px(&t, 30);
    assert!(keyed[0] > 230 && px(&t, 170)[0] == 90);
    // a rough mask around the person takes the stand away
    t.mask(MaskShape::Rectangle, [20.0, 0.0, 140.0, 100.0]);
    assert!(px(&t, 80)[0].abs_diff(200) < 6);
    assert_eq!((px(&t, 30), px(&t, 170), px(&t, 190)), (keyed, [255; 4], [255; 4]));
    // or the key works only within it
    t.clip().mask_effects = true;
    assert_eq!((px(&t, 30), px(&t, 170)[0], px(&t, 190)), (keyed, 90, [20, 220, 30, 255]));
}

#[test]
fn shadows_follow_the_cut_out() {
    let mut t = Test::picture(|_, _| [200, 40, 40, 255]);
    let mut e = Effect::new(EffectKind::DropShadow);
    for (p, v) in e.params.iter_mut().zip([20.0, 90.0, 0.0, 100.0]) {
        *p = Param::new(v);
    }
    t.clip().effects.push(e);
    t.mask(MaskShape::Rectangle, [60.0, 20.0, 100.0, 60.0]);
    let all = t.draw();
    let dark = (0..W * H).filter(|i| all[*i][0] < 60).collect::<Vec<_>>();
    // 20 pixels of a 40 pixel square look out from behind it
    assert!((600..1300).contains(&dark.len()), "{}", dark.len());
    assert!(dark.iter().all(|i| (38..122).contains(&(i % W)) && (0..82).contains(&(i / W))));
}
