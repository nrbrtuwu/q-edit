//! How fast files are decoded here: `cargo run --release -p qedit-media --example speed -- video.mp4 ...`
use qedit_core::Time;
use qedit_media::{FrameSpec, FrameStream, PcmKey, PcmStore, probe, still};
use std::time::Instant;

fn main() {
    for file in std::env::args_os().skip(1) {
        let (kind, info) = probe(file.as_ref()).unwrap();
        println!(
            "{}: {}x{} {} {}",
            file.to_string_lossy(),
            info.width,
            info.height,
            info.codec,
            info.pix_fmt
        );
        let fps = info.fps.unwrap_or_default();
        let (w, h) = (info.width, info.height);
        for (width, height) in [(w, h), (960, 960 * h / w / 2 * 2)] {
            for hw in [false, true] {
                let mut s = FrameSpec {
                    path: file.clone().into(),
                    kind,
                    info: info.clone(),
                    start: Time::ZERO,
                    speed: 1.0,
                    reversed: false,
                    fps,
                    width,
                    height,
                    hw,
                    background: false,
                };
                let count = fps.frame(info.dur).clamp(1, 600);
                let mut speed = [0.0; 2];
                for reversed in [false, true] {
                    s.reversed = reversed;
                    s.start = if reversed { info.dur } else { Time::ZERO };
                    let mut f = FrameStream::open(&s).unwrap();
                    let t = Instant::now();
                    (0..count).for_each(|_| drop(f.next().expect("a picture")));
                    speed[reversed as usize] = count as f64 / t.elapsed().as_secs_f64();
                }
                (s.reversed, s.start) = (false, info.dur.scale(0.45));
                let mut ms: Vec<u128> = (0..5)
                    .map(|_| {
                        let t = Instant::now();
                        still(&s).unwrap();
                        t.elapsed().as_millis()
                    })
                    .collect();
                ms.sort();
                println!(
                    "  {width}x{height} hw {hw:5}  {:5.0} fps  backwards {:5.0} fps  still {} ms",
                    speed[0], speed[1], ms[2]
                );
            }
        }
        if !info.audio.is_empty() {
            let speed = 1f64.to_bits();
            let path = file.clone().into();
            let key =
                PcmKey { path, stream: 0, speed, keep_pitch: true, reversed: false, clean_voice: false };
            let dir = std::env::temp_dir().join(format!("qedit-speed-{}", std::process::id()));
            let (store, t) = (PcmStore::at(dir.clone()), Instant::now());
            let sound = store.get(&key);
            sound.wait(i64::MAX);
            println!("  sound {:.0} times as fast as it plays", info.dur.secs() / t.elapsed().as_secs_f64());
            drop((sound, store));
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}
