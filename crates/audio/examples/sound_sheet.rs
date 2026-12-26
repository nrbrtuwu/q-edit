//! Writes all sound effects as WAV files, for looking at and listening to: `-- <folder>`.
fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("a folder"));
    for e in qedit_audio::sounds::EFFECTS {
        let x = e.samples();
        let top = x.iter().flatten().fold(0.0f32, |a, v| a.max(v.abs()));
        let rms = (x.iter().flatten().map(|v| v * v).sum::<f32>() / x.len() as f32 / 2.0).sqrt();
        e.file(&dir).expect("written");
        let db = |v: f32| 20.0 * v.log10();
        println!(
            "{:14} {:5.2} s  peak {:5.1} dB  rms {:5.1} dB",
            e.id,
            x.len() as f32 / 48e3,
            db(top),
            db(rms)
        );
    }
}
