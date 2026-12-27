//! Prints where the shots of a file change, and how long finding them took: `-- <file> [fewer-more, 0..100]`.
use qedit_core::{Fps, Time};
use qedit_media::{frame::FrameSpec, probe, shots::Shots};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (kind, info) = probe(std::path::Path::new(&args[0]))?;
    let fps = info.fps.unwrap_or(Fps::new(30, 1));
    let count = fps.frame(info.dur) as usize;
    let (path, start) = (args[0].clone().into(), Time::ZERO);
    let spec = FrameSpec {
        path,
        kind,
        info,
        fps,
        start,
        speed: 1.0,
        warp: None,
        reversed: false,
        width: 64,
        height: 32,
        hw: false,
        background: true,
        keys: false,
    };
    let t = std::time::Instant::now();
    let shots = Shots::find(&spec, count, |_| true)?;
    let cuts = shots.cuts(args.get(1).and_then(|a| a.parse().ok()).unwrap_or(50.0), 6);
    let times: Vec<f64> = cuts.iter().map(|i| (fps.time(*i as i64).secs() * 100.0).round() / 100.0).collect();
    println!("{count} pictures in {:.1?}, {} cuts: {times:?}", t.elapsed(), cuts.len());
    Ok(())
}
