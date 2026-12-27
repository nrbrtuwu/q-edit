//! How many pictures a second: `cargo run --release -p qedit-render --example draw_speed [effects]`
//!
//! Two videos (every frame a new one, uploaded each time), a text and colour correction, back to
//! memory as NV12 like in an export. With `effects`: milliseconds of every effect on its own.
use qedit_core::*;
use qedit_media::{Frame, Layout};
use qedit_render::{Gpu, Need, Pixels, Readback, Renderer, scene};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Frames with some noise; as many as it takes to never find one still on the graphics card.
fn frames(w: u32, h: u32) -> Vec<Arc<Frame>> {
    let make = |n: u32| {
        let mut x = n.wrapping_mul(2654435761) | 1;
        let data = (0..Frame::bytes(w, h, Layout::Yuv420)).map(|i| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (60 + (i / 97) % 120 + (x % 16) as usize) as u8
        });
        Arc::new(Frame::new(w, h, Layout::Yuv420, data.collect()))
    };
    (0..12).map(make).collect()
}

fn project(w: u32, h: u32) -> Project {
    let mut p = Project::new(w, h, Fps::new(60, 1), 3, 0);
    let long = Time::from_secs(1000.0);
    for i in 0..2 {
        let id = MediaId(p.new_id());
        let info = MediaInfo { width: w, height: h, dur: long, ..MediaInfo::default() };
        p.media.push(Media {
            id,
            path: "x".into(),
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
        let mut c = Clip::new(ClipId(p.new_id()), Source::Media { id, stream: 0 }, Time::ZERO, long);
        if i == 1 {
            c.props.set(Prop::Zoom, Time::ZERO, 40.0);
            c.props.set(Prop::PosX, Time::ZERO, w as f64 / 4.0);
        }
        p.seq_mut().video[i].clips.push(c);
    }
    p
}

/// Pictures a second, and milliseconds of work for this thread on each.
fn run(gpu: &Gpu, p: &Project, frames: &[Vec<Arc<Frame>>], w: u32, h: u32, back: bool) -> (f64, f64) {
    let mut r = Renderer::new(gpu);
    let mut nv12 = Readback::new(gpu, w, h, Pixels::Nv12, 4);
    let (mut n, mut busy, mut sum) = (0u64, Duration::ZERO, 0u64);
    let mut start = Instant::now();
    loop {
        if n == 20 {
            (start, busy) = (Instant::now(), Duration::ZERO); // everything is compiled and allocated
        }
        if n > 40 && start.elapsed() > Duration::from_secs(2) {
            break;
        }
        if nv12.full() {
            sum += nv12.pop(|d| d[d.len() / 2] as u64).unwrap().unwrap_or(0);
        }
        let begun = Instant::now();
        let s = scene(p, p.active, Time(n as i64 * Time::from_secs(1.0).0 / 60));
        let find = |need: &Need| {
            let of = p.media.iter().position(|m| m.id == need.media).unwrap();
            Some(frames[of][n as usize % frames[of].len()].clone())
        };
        let t = r.render(&s, &find, w, h);
        if back {
            nv12.push(t);
        } else {
            let index = gpu.queue.submit([]);
            let wait = wgpu::PollType::Wait { submission_index: Some(index), timeout: None };
            gpu.device.poll(wait).unwrap();
        }
        busy += begun.elapsed();
        n += 1;
    }
    let secs = start.elapsed().as_secs_f64();
    std::hint::black_box(sum);
    ((n - 20) as f64 / secs, busy.as_secs_f64() * 1000.0 / (n - 20) as f64)
}

fn main() {
    let gpu = Gpu::headless(None).unwrap();
    println!("{} ({})", gpu.name, gpu.backend);
    let effects = std::env::args().any(|a| a == "effects");
    for (name, w, h) in [("1080p", 1920, 1080), ("4K", 3840, 2160)] {
        let all = [frames(w, h), frames(w, h)];
        let mut p = project(w, h);
        if effects {
            p.seq_mut().video[1].clips.clear();
            let (plain, _) = run(&gpu, &p, &all, w, h, false);
            println!("{name}: a video alone {:.2} ms", 1000.0 / plain);
            for m in EFFECTS.iter().filter(|m| !m.file) {
                p.seq_mut().video[0].clips[0].effects = vec![Effect::new(m.kind)];
                let (fps, _) = run(&gpu, &p, &all, w, h, false);
                println!("  {:<18} {:.2} ms", m.name, 1000.0 / fps - 1000.0 / plain);
            }
            continue;
        }
        let text = Text { text: "A title over two videos".into(), ..Text::default() };
        let id = ClipId(p.new_id());
        let clip = Clip::new(id, Source::Text(Box::new(text)), Time::ZERO, Time::from_secs(1000.0));
        p.seq_mut().video[2].clips.push(clip);
        for (k, v) in [
            (Prop::Contrast, 20.0),
            (Prop::Saturation, 15.0),
            (Prop::Temperature, 10.0),
            (Prop::Shadows, 20.0),
        ] {
            p.seq_mut().video[0].clips[0].props.set(k, Time::ZERO, v);
        }
        let (fps, busy) = run(&gpu, &p, &all, w, h, true);
        println!("{name} to memory as NV12: {fps:.0} pictures/s, {busy:.2} ms of processor time each");
        let (fps, busy) = run(&gpu, &p, &all, 960, 540, false);
        println!("{name} in a 960 x 540 viewer, one at a time: {fps:.0}/s, {busy:.2} ms");
    }
}
