//! How good and how quick pictures in between are:
//! `cargo run --release -p qedit-render --example between -- <folder for pictures> <video or picture>...`
//!
//! Of a video every second (`KEEP=4`: every fourth) picture is kept, the others are made anew and compared with the real
//! ones. From pictures (two at least) moving scenes are made, for which the truth is known as well. Prints the PSNR in dB
//! of: the nearest picture, blending, motion; and the milliseconds for a new pair and for another moment of the same.
use qedit_core::*;
use qedit_media::{Frame, FrameSpec, FrameStream, Layout, probe};
use qedit_render::{Gpu, Need, Renderer, read_rgba, scene};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

const FPS: Fps = Fps::new(60, 1);

fn media(p: &mut Project, info: MediaInfo) -> MediaId {
    let id = MediaId(p.new_id());
    p.media.push(Media {
        id,
        path: "x.mp4".into(),
        rel: None,
        name: "x".into(),
        kind: MediaKind::Video,
        info,
        bin: None,
        label: Default::default(),
        mark_in: None,
        mark_out: None,
        proxy: None,
        beats: None,
        offline: false,
    });
    id
}

/// A clip that shows a file with `keep` times fewer pictures than the timeline has.
fn project(w: u32, h: u32, keep: u32, between: Between) -> Project {
    let mut p = Project::new(w, h, FPS, 1, 0);
    let long = Time::from_secs(100.0);
    let fps = Some(Fps::new(FPS.num, FPS.den * keep));
    let id = media(&mut p, MediaInfo { width: w, height: h, dur: long, fps, ..MediaInfo::default() });
    let mut c = Clip::new(ClipId(p.new_id()), Source::Media { id, stream: 0 }, Time::ZERO, long);
    c.between = between;
    p.seq_mut().video[0].clips.push(c);
    p
}

fn draw(r: &mut Renderer, p: &Project, frames: &[Arc<Frame>], keep: i64, n: i64) -> Vec<u8> {
    let (w, h) = (p.seq().width, p.seq().height);
    let file = Fps::new(FPS.num, FPS.den * keep as u32);
    let find = |need: &Need| frames.get((file.frame(need.source + Time(9)) * keep) as usize).cloned();
    let t = r.render(&scene(p, p.active, FPS.time(n)), &find, w, h).clone();
    read_rgba(r.gpu(), &t).unwrap()
}

fn psnr(a: &[u8], b: &[u8]) -> f64 {
    let sum: u64 = a.iter().zip(b).map(|(a, b)| (a.abs_diff(*b) as u64).pow(2)).sum();
    10.0 * (255.0 * 255.0 * a.len() as f64 * 0.75 / sum.max(1) as f64).log10()
}

fn video(path: &Path, count: usize) -> Vec<Arc<Frame>> {
    let (_, info) = probe(path).unwrap();
    let mut p = Project::new(16, 16, FPS, 1, 0);
    let (size, fps) = ((info.width, info.height), info.fps.unwrap_or_default());
    let id = media(&mut p, info);
    p.media[0].path = path.into();
    let start = std::env::var("START").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0);
    let m = p.media(id).unwrap();
    let mut s = FrameStream::open(&FrameSpec::of(m, false, Time::from_secs(start), fps, size)).unwrap();
    (0..count).map_while(|_| s.next()).collect()
}

/// A picture moving in front of another one. `moves`: x, y, zoom, turn of both at time 0..1, and the share of the front one.
type Moves = fn(f64) -> [[f64; 4]; 2];
const SCENES: &[(&str, f64, Moves)] = &[
    ("pan", 0.0, |t| [[600.0 * t - 200.0, 90.0 * t, 150.0, 0.0], [0.0; 4]]),
    ("fast", 0.0, |t| [[2000.0 * t - 1000.0, 0.0, 220.0, 0.0], [0.0; 4]]),
    ("zoom", 0.0, |t| [[0.0, 0.0, 110.0 + 60.0 * t, 25.0 * t], [0.0; 4]]),
    ("front", 0.35, |t| {
        [[300.0 * t - 100.0, 0.0, 150.0, 0.0], [300.0 - 700.0 * t, 60.0 * (t * 9.0).sin(), 100.0, 20.0 * t]]
    }),
    ("person", 0.45, |t| {
        [[900.0 * t - 450.0, 40.0 * t, 180.0, 0.0], [12.0 * (t * 6.0).sin(), 0.0, 100.0, 2.0 * t]]
    }),
    ("small", 0.08, |t| [[60.0 * t, 0.0, 130.0, 0.0], [1200.0 * t - 600.0, 200.0 * t - 100.0, 100.0, 0.0]]),
];

fn made(r: &mut Renderer, a: &Arc<Frame>, b: &Arc<Frame>, i: usize, count: usize) -> Vec<Arc<Frame>> {
    let (_, share, moves) = SCENES[i];
    let (w, h) = (1920, 1080);
    let mut p = Project::new(w, h, FPS, 2, 0);
    for f in [a, b] {
        let info = MediaInfo { width: f.width, height: f.height, dur: Time::SECOND, ..Default::default() };
        let id = media(&mut p, info);
        p.media.iter_mut().for_each(|m| m.kind = MediaKind::Image);
        let c = Clip::new(ClipId(p.new_id()), Source::Media { id, stream: 0 }, Time::ZERO, Time::SECOND);
        let track = p.seq().video.iter().position(|t| t.clips.is_empty()).unwrap();
        p.seq_mut().video[track].clips.push(c);
    }
    p.seq_mut().video[1].on = share > 0.0;
    let crop = (1.0 - share) * 50.0;
    let draw = |n: usize| {
        let at = moves(n as f64 / count as f64);
        let mut p = p.clone();
        for (track, v) in p.seq_mut().video.iter_mut().zip(at) {
            let props = &mut track.clips[0].props;
            for (k, v) in [Prop::PosX, Prop::PosY, Prop::Zoom, Prop::Rotation].into_iter().zip(v) {
                props.set(k, Time::ZERO, v);
            }
        }
        let props = &mut p.seq_mut().video[1].clips[0].props;
        for (k, v) in
            [(Prop::CropL, crop + 8.0), (Prop::CropR, crop + 8.0), (Prop::CropT, crop), (Prop::Round, 100.0)]
        {
            props.set(k, Time::ZERO, v);
        }
        let find = |need: &Need| Some(if need.media == p.media[0].id { a.clone() } else { b.clone() });
        let t = r.render(&scene(&p, p.active, Time::ZERO), &find, w, h).clone();
        Arc::new(Frame::new(w, h, Layout::Rgba, read_rgba(r.gpu(), &t).unwrap()))
    };
    (0..count).map(draw).collect()
}

fn main() {
    let mut args = std::env::args().skip(1).map(PathBuf::from);
    let out = args.next().expect("a folder for the pictures");
    std::fs::create_dir_all(&out).unwrap();
    let keep: i64 = std::env::var("KEEP").ok().and_then(|v| v.parse().ok()).unwrap_or(2);
    let only = std::env::var("ONLY").unwrap_or_default();
    let count = 6 * keep as usize + 1;
    let gpu = Gpu::headless(None).unwrap();
    println!("{} ({})", gpu.name, gpu.backend);
    let mut r = Renderer::new(&gpu);
    let mut all: Vec<(String, Vec<Arc<Frame>>)> = vec![];
    let mut stills = vec![];
    for path in args {
        let name = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
        if matches!(path.extension().and_then(|e| e.to_str()), Some("jpg" | "png")) {
            let i = image::open(&path).unwrap().thumbnail(2880, 2880).to_rgba8();
            stills.push(Arc::new(Frame::new(i.width(), i.height(), Layout::Rgba, i.into_raw())));
        } else if name.contains(&only) {
            all.push((name, video(&path, count)));
        }
    }
    for pair in stills.as_chunks::<2>().0 {
        for (i, (name, ..)) in SCENES.iter().enumerate().filter(|(_, s)| s.0.contains(&only)) {
            // the scene goes on for 24 pictures however many are looked at
            let mut f = made(&mut r, &pair[0], &pair[1], i, 24.max(count));
            f.truncate(count);
            all.push((format!("{name}{}", all.len()), f));
        }
    }
    let mut sums = [0.0; 3];
    for (name, frames) in &all {
        let (w, h) = (frames[0].width, frames[0].height);
        let whole = project(w, h, 1, Between::Nearest);
        let mut line = format!("{name:16}");
        // the middle one between two that were kept
        let n = 3 * keep + keep / 2;
        let truth = draw(&mut r, &whole, frames, 1, n);
        for (i, way) in [Between::Nearest, Between::Blend, Between::Motion].into_iter().enumerate() {
            let p = project(w, h, keep as u32, way);
            let mut sum = 0.0;
            for k in 1..5 {
                let m = k * keep + keep / 2;
                sum += psnr(&draw(&mut r, &p, frames, keep, m), &draw(&mut r, &whole, frames, 1, m)) / 4.0;
            }
            sums[i] += sum;
            line += &format!("{sum:7.2}");
            if way == Between::Motion {
                let made = draw(&mut r, &p, frames, keep, n);
                let save = |d: &[u8], what: &str| {
                    let i = image::RgbaImage::from_raw(w, h, d.to_vec()).unwrap();
                    let i = image::DynamicImage::ImageRgba8(i).to_rgb8();
                    i.save(out.join(format!("{name}-{what}.png"))).unwrap();
                };
                save(&made, "made");
                save(&truth, "real");
                let far: Vec<u8> = made
                    .chunks(4)
                    .zip(truth.chunks(4))
                    .flat_map(|(a, b)| {
                        [0, 1, 2, 3].map(|i| if i == 3 { 255 } else { a[i].abs_diff(b[i]).saturating_mul(4) })
                    })
                    .collect();
                save(&far, "off");
            }
        }
        // new pairs all the time, and other moments of the same
        let wait = || gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let p = project(w, h, keep as u32, Between::Motion);
        let file = Fps::new(FPS.num, FPS.den * keep as u32);
        for step in [keep, 0] {
            let mut render = |n: i64| {
                let find = |need: &Need| {
                    let i = file.frame(need.source + Time(9)) * keep;
                    let mut f = frames[i as usize].clone();
                    if step > 0 {
                        // the same pictures, but as if they were new
                        let id = f.id + 1_000_000 * (1 + n as u64 / 2);
                        f = Arc::new(Frame { id, data: f.data.clone(), ..*f });
                    }
                    Some(f)
                };
                r.render(&scene(&p, p.active, FPS.time(keep / 2 + 1 + (n % 4) * step)), &find, w, h);
            };
            render(0);
            wait();
            let t = Instant::now();
            (0..24).for_each(&mut render);
            wait();
            line += &format!("{:7.2} ms", t.elapsed().as_secs_f64() * 1e3 / 24.0);
        }
        println!("{line}");
    }
    let n = all.len().max(1) as f64;
    println!("{:16}{:7.2}{:7.2}{:7.2}", "mean", sums[0] / n, sums[1] / n, sums[2] / n);
}
