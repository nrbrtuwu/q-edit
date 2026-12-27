use super::*;

/// Something with detail everywhere, 0..1: soft spots of several sizes.
fn cloth(x: f64, y: f64, seed: u64) -> f64 {
    let cell = |i: i64, j: i64, s: u64| {
        let mut h = (i as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
            ^ (j as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f)
            ^ s;
        h = (h ^ (h >> 29)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        (h >> 40) as f64 / (1u64 << 24) as f64
    };
    let layer = |size: f64, s: u64| {
        let (x, y) = (x / size, y / size);
        let (i, j) = (x.floor(), y.floor());
        let ease = |v: f64| v * v * (3.0 - 2.0 * v);
        let (u, v) = (ease(x - i), ease(y - j));
        let (i, j) = (i as i64, j as i64);
        let row = |j| cell(i, j, s) * (1.0 - u) + cell(i + 1, j, s) * u;
        row(j) * (1.0 - v) + row(j + 1) * v
    };
    layer(23.0, seed) * 0.5 + layer(9.0, seed + 1) * 0.3 + layer(5.0, seed + 2) * 0.2
}

const W: usize = 480;
const H: usize = 270;
/// Half the side of the square that moves.
const HALF: f64 = 55.0;

/// A square of one cloth on another. `at`: from the square's own coordinates to the picture.
fn picture(at: &Way, light: f64) -> Gray {
    let k = at.a * at.a + at.b * at.b;
    let px = (0..W * H).map(|i| {
        let (x, y) = ((i % W) as f64, (i / W) as f64);
        let (u, v) = (x - at.x, y - at.y);
        let (u, v) = ((at.a * u + at.b * v) / k, (at.a * v - at.b * u) / k);
        let own = u.abs() < HALF && v.abs() < HALF;
        let c = if own { cloth(u + 500.0, v + 500.0, 7) } else { cloth(x, y, 99) };
        (c * 200.0 * light + 20.0) as f32
    });
    Gray { w: W, h: H, px: px.collect() }
}
fn way(x: f64, y: f64, zoom: f64, turn: f64) -> Way {
    let (s, c) = turn.to_radians().sin_cos();
    Way { a: zoom * c, b: zoom * s, x, y }
}
fn square(at: &Way, half: f64) -> Vec<Pt> {
    [(-half, -half), (half, -half), (half, half), (-half, half)].map(|p| at.go(p)).to_vec()
}

/// Follows the square along `path`; the largest distance of a corner from where it really is.
fn error(steps: usize, path: impl Fn(f64) -> (Way, f64)) -> f64 {
    let (start, light) = path(0.0);
    let mut t = Tracker::new(picture(&start, light), square(&start, HALF - 5.0), vec![]).unwrap();
    let mut worst: f64 = 0.0;
    for i in 1..=steps {
        let (real, light) = path(i as f64 / steps as f64);
        let (found, _) = t.next(picture(&real, light)).unwrap_or_else(|e| panic!("{e:?} at {i}"));
        for (a, b) in square(&start, HALF).iter().zip(square(&real, HALF)) {
            let a = found.go(*a);
            worst = worst.max((a.0 - b.0).hypot(a.1 - b.1));
        }
    }
    worst
}

#[test]
fn what_moves_is_followed_exactly() {
    // across the picture, up to 11 pixels per frame, while the light changes
    let e = error(60, |x| {
        let light = 1.0 - 0.4 * (x * 9.0).sin().abs();
        (way(100.0 + 270.0 * x, 130.0 + 60.0 * (x * 7.0).sin(), 1.0, 0.0), light)
    });
    assert!(e < 0.5, "{e}");
    // growing to twice the size and turning by 80 degrees
    let e = error(80, |x| (way(200.0 + 40.0 * x, 135.0, 0.9 + 0.9 * x, 80.0 * x), 1.0));
    assert!(e < 1.0, "{e}");
}

#[test]
fn it_says_when_the_thing_is_gone() {
    let at = |x: f64| way(300.0 + x, 135.0, 1.0, 0.0);
    let start = |w: &Way| Tracker::new(picture(w, 1.0), square(w, 50.0), vec![]).unwrap();
    // another scene
    let mut t = start(&at(0.0));
    assert!(t.next(picture(&at(4.0), 1.0)).is_ok());
    let other = Gray {
        w: W,
        h: H,
        px: (0..W * H).map(|i| cloth((i % W) as f64, (i / W) as f64, 5) as f32 * 220.0).collect(),
    };
    assert_eq!(t.next(other).err(), Some(End::Lost));
    // over the edge
    let mut t = start(&at(0.0));
    let end = (1..60).find_map(|i| t.next(picture(&at(8.0 * i as f64), 1.0)).err());
    assert_eq!(end, Some(End::Left));
    // nothing to see in there
    let plain = Gray { w: W, h: H, px: vec![90.0; W * H] };
    assert!(Tracker::new(plain, square(&at(0.0), 50.0), vec![]).is_none());
}

#[test]
fn points_move_with_what_is_near_them() {
    // the right side of the cloth is pulled out, up to 12 pixels
    let pulled = |x: f64, by: f64| x + by * ((x - 240.0) / 60.0).clamp(0.0, 1.0);
    let make = |by: f64| {
        let px = (0..W * H).map(|i| {
            let (x, y) = ((i % W) as f64, (i / W) as f64);
            let mut from = x;
            for _ in 0..30 {
                from -= pulled(from, by) - x;
            }
            cloth(from, y, 3) as f32 * 220.0
        });
        Gray { w: W, h: H, px: px.collect() }
    };
    let area = vec![(170.0, 70.0), (310.0, 70.0), (310.0, 200.0), (170.0, 200.0)];
    let mut t = Tracker::new(make(0.0), area.clone(), area.clone()).unwrap();
    let mut last = vec![];
    for i in 1..=12 {
        last = t.next(make(i as f64)).unwrap().1;
    }
    for (p, q) in area.iter().zip(&last) {
        let off = (q.0 - pulled(p.0, 12.0)).hypot(q.1 - p.1);
        assert!(off < 2.0, "{p:?} went to {q:?}");
    }
}

#[test]
fn a_file_is_followed_both_ways() {
    use std::io::Write;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("moving.mp4");
    let real = |i: i64| way(150.0 + 5.0 * i as f64, 120.0 + i as f64, 1.0 + 0.01 * i as f64, 0.0);
    let mut c = qedit_media::ffmpeg(false).unwrap();
    c.args(["-y", "-f", "rawvideo", "-pix_fmt", "gray", "-s", "480x270", "-r", "25", "-i", "-"]);
    c.args(["-pix_fmt", "yuv420p", "-crf", "16"]).arg(&path);
    let mut run = c.stdin(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().unwrap();
    let mut pipe = run.stdin.take().unwrap();
    for i in 0..30 {
        let px: Vec<u8> = picture(&real(i), 1.0).px.iter().map(|v| v.round() as u8).collect();
        pipe.write_all(&px).unwrap();
    }
    drop(pipe);
    assert!(run.wait().unwrap().success());
    let (kind, info) = qedit_media::probe(&path).unwrap();
    let media = crate::testing::media(1, &path.to_string_lossy(), kind, info);
    let share = |p: Pt| ((p.0 + 0.5) / W as f64 - 0.5, (p.1 + 0.5) / H as f64 - 0.5);
    let time = |i: i64| Fps::new(25, 1).time(i);
    for (from, to) in [(3, 29), (27, 0)] {
        let area = square(&real(from), 50.0).into_iter().map(share).collect();
        let center = share(real(from).go((0.0, 0.0)));
        let task =
            Follow { media: media.clone(), from: time(from), to: time(to), area, center, points: vec![] };
        let (way, end) = follow(&task, |_, _| true).unwrap();
        assert_eq!((end, way.len() as i64), (End::Done, (to - from).abs() + 1));
        for f in &way {
            let i = Fps::new(25, 1).round(f.t).0 / Fps::new(25, 1).frame_dur().0;
            let c = share(real(i).go((0.0, 0.0)));
            let off = ((f.center.0 - c.0) * W as f64).hypot((f.center.1 - c.1) * H as f64);
            assert!(off < 0.6, "{off} at {i}");
            assert!((f.zoom - real(i).a / real(from).a).abs() < 0.01, "{f:?}");
        }
        let mut n = 0;
        let stopped = follow(&task, |_, _| {
            n += 1;
            n < 5
        });
        assert!(matches!(stopped, Ok((w, End::Stopped)) if w.len() == 6));
    }
}
