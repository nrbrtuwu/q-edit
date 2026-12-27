//! How fast files are decoded here: `cargo run --release -p qedit-media --example read_speed -- video.mp4 ...`
use qedit_core::Time;
use qedit_core::{Media, MediaId};
use qedit_media::{
    Art, Cancel, FrameSpec, FrameStream, PcmKey, PcmStore, Picture, Progress, make_proxy, probe, still,
};
use std::sync::Arc;
use std::time::Instant;

fn main() {
    // --art: only thumbnails and waveforms
    let (art, files): (Vec<_>, Vec<_>) = std::env::args_os().skip(1).partition(|a| a == "--art");
    for file in files {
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
        for (width, height) in [(w, h), (960, 960 * h / w / 2 * 2)].into_iter().filter(|_| art.is_empty()) {
            for hw in [false, true] {
                let mut s = FrameSpec {
                    path: file.clone().into(),
                    kind,
                    info: info.clone(),
                    start: Time::ZERO,
                    speed: 1.0,
                    warp: None,
                    reversed: false,
                    fps,
                    width,
                    height,
                    hw,
                    background: false,
                    keys: false,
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
        if art.is_empty() && !info.audio.is_empty() {
            let speed = 1f64.to_bits();
            let path = file.clone().into();
            let key = PcmKey {
                path,
                stream: 0,
                speed,
                keep_pitch: true,
                reversed: false,
                clean_voice: false,
                pitch: 0,
            };
            let dir = std::env::temp_dir().join(format!("qedit-speed-{}", std::process::id()));
            let (store, t) = (PcmStore::at(dir.clone()), Instant::now());
            let sound = store.get(&key);
            sound.wait(i64::MAX);
            println!("  sound {:.0} times as fast as it plays", info.dur.secs() / t.elapsed().as_secs_f64());
            drop((sound, store));
            let _ = std::fs::remove_dir_all(dir);
        }
        let dir = std::env::temp_dir().join(format!("qedit-art-{}", std::process::id()));
        let pictures = Art::at(dir.clone(), || {});
        let sound = !info.audio.is_empty();
        let media = Media {
            id: MediaId(1),
            path: file.clone().into(),
            rel: None,
            name: String::new(),
            kind,
            info,
            bin: None,
            label: Default::default(),
            mark_in: None,
            mark_out: None,
            proxy: None,
            beats: None,
            offline: false,
        };
        let wait = |what: &str, ready: &dyn Fn() -> bool| {
            let t = Instant::now();
            while !ready() {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            println!("  {what} {:.0} ms", t.elapsed().as_secs_f64() * 1000.0);
        };
        for (what, step) in
            [("24 thumbnails of all of it", media.info.dur.secs() / 24.0), ("24, 0.25 s apart", 0.25)]
        {
            let count = (media.info.dur.secs() / step).clamp(1.0, 24.0) as i32;
            let there = |i: i32, rough: bool| {
                let (t, step) = (Time::from_secs(i as f64 * step), Time::from_secs(step));
                let near = |p: Arc<Picture>| (p.time - t).0.abs() <= step.0 / 2 + 1 && (rough || !p.rough);
                pictures.thumb(&media, t, step, 60).is_some_and(near)
            };
            wait(what, &|| (0..count).filter(|i| there(*i, true)).count() as i32 == count);
            wait("  the exact ones", &|| (0..count).filter(|i| there(*i, false)).count() as i32 == count);
        }
        let mut spec =
            FrameSpec::of(&media, false, Time::from_secs(media.info.dur.secs() / 2.0), fps, (640, 360));
        let (a, _) = (still(&spec).unwrap(), spec.hw = true);
        let b = still(&spec).unwrap();
        let off = a.data.iter().zip(&b.data).map(|(a, b)| a.abs_diff(*b) as u64).sum::<u64>();
        println!("  hardware decoding differs by {:.3} on average", off as f64 / a.data.len() as f64);
        if sound {
            wait("waveform", &|| pictures.peaks(&media, 0).is_some_and(|p| p.complete()));
        }
        let (t, frames) = (Instant::now(), fps.frame(media.info.dur));
        let proxy = make_proxy(&media, &Progress::new(), &Cancel::new()).unwrap();
        let bytes = std::fs::metadata(&proxy).unwrap().len();
        println!("  proxy {:.0} fps, {} KB a second", frames as f64 / t.elapsed().as_secs_f64(), {
            (bytes as f64 / 1024.0 / media.info.dur.secs()).round()
        });
        let _ = std::fs::remove_file(proxy);
        drop(pictures);
        let _ = std::fs::remove_dir_all(dir);
    }
}
