//! Projects of version 2 look the same. Needs the folder in QEDIT_OLD_FRAMES with project files and the pictures
//! that version 2 made of them, "name.qedit" and "name_7.5.png" for the picture at 7.5 seconds; nothing is done
//! without it. With QEDIT_PICTURES set, each pair is saved side by side.
use image::{GenericImage, RgbaImage};
use qedit_core::{Time, file};
use qedit_engine::export::{Settings, still};
use std::path::PathBuf;

#[test]
fn old_projects_look_the_same() {
    let Some(dir) = std::env::var_os("QEDIT_OLD_FRAMES").map(PathBuf::from) else { return };
    let mut worst = vec![];
    for f in std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()) {
        if f.extension().is_none_or(|e| e != "qedit") {
            continue;
        }
        let stem = f.file_stem().unwrap().to_string_lossy().into_owned();
        let (p, notes) = file::open(&f, &|f| qedit_media::probe(f).ok()).unwrap();
        println!("{stem}: {notes:?}");
        for shot in std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()) {
            let name = shot.file_stem().unwrap().to_string_lossy().into_owned();
            let Some(t) = name.strip_prefix(&format!("{stem}_")).and_then(|t| t.parse::<f64>().ok()) else {
                continue;
            };
            let old = image::open(&shot).unwrap().to_rgba8();
            let (seq, t) = (p.seq(), Time::from_secs(t));
            let frame = Settings::default().frame(seq, Time::SECOND);
            let new = still(&p, seq.id, seq.fps.round(t), &frame, false).unwrap();
            let new = RgbaImage::from_raw(new.width, new.height, new.rgba.to_vec()).unwrap();
            assert_eq!(new.dimensions(), old.dimensions(), "{name}");
            let sum: u64 = old
                .pixels()
                .zip(new.pixels())
                .map(|(a, b)| (0..3).map(|i| a[i].abs_diff(b[i]) as u64).sum::<u64>())
                .sum();
            let diff = sum as f64 / (old.width() * old.height() * 3) as f64;
            println!("{name}: {diff:.2}");
            worst.push((diff, name.clone()));
            if let Some(out) = std::env::var_os("QEDIT_PICTURES") {
                let (w, h) = (old.width(), old.height());
                let mut both = RgbaImage::new(w * 2, h);
                both.copy_from(&old, 0, 0).unwrap();
                both.copy_from(&new, w, 0).unwrap();
                let small = image::imageops::thumbnail(&both, w * 2 / 3, h / 3);
                small.save(PathBuf::from(out).join(format!("old_{name}.png"))).unwrap();
            }
        }
    }
    worst.sort_by(|a, b| b.0.total_cmp(&a.0));
    // Strong colour settings alone make 6.0: the formulas differ on purpose, and once a colour curve is fitted, 0.6 is
    // left. Everything else stays below 5, from rounding places to whole pixels.
    assert!(worst[0].0 < 6.5, "{worst:.1?}");
}
