//! Prints what is found in music: `cargo run --release -p qedit-media --example beats -- song.mp3 ...`
use qedit_core::{Media, MediaId};
use qedit_media::{Cancel, find_beats, probe};
use std::time::Instant;

fn main() -> anyhow::Result<()> {
    for path in std::env::args_os().skip(1) {
        let path = std::path::PathBuf::from(path);
        let (kind, info) = probe(&path)?;
        let secs = info.dur.secs();
        let media = Media {
            id: MediaId(1),
            path,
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
        let begin = Instant::now();
        let b = find_beats(&media, 0, &Cancel::new(), |_| ())?;
        println!("{} ({secs:.1} s) in {:.2} s", media.path.display(), begin.elapsed().as_secs_f64());
        println!(
            "  {} beats a minute, {} beats, bar from {}, {} bass hits",
            b.bpm,
            b.beats.len(),
            b.first,
            b.kicks.len()
        );
        println!("  drops at {:.2?}", b.drops.iter().map(|t| t.secs()).collect::<Vec<_>>());
        let first: Vec<String> =
            b.beats.iter().take(16).map(|b| format!("{:.3}/{:.2}", b.t.secs(), b.strength)).collect();
        println!("  {}", first.join(" "));
    }
    Ok(())
}
