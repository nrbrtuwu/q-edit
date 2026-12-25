//! Draws q-edit's icons.
//!
//! `cargo run -p q-edit --example icon_sheet` writes docs/images/icons.png, the picture in docs/ICONS.md.
//!
//! `cargo run -p q-edit --example icon_sheet -- proof FOLDER [NAME...]` writes proof sheets for judging new drawings:
//! every icon (or only the named ones) at 16, 20 and 32 pixels, in real size and four times enlarged. It also lists
//! icons that leave the margin, sit off centre, or are much heavier or lighter than the others.

mod draw;
#[allow(dead_code)]
#[path = "../src/icons.rs"]
mod icons;

use std::path::Path;

use draw::{Canvas, raster, read, repo, tinted};
use icons::Icon;
use resvg::tiny_skia::Pixmap;

const PANEL: &str = "#17181B";
const RAISED: &str = "#1F2125";
const TEXT: &str = "#E4E6EB";
const DIM: &str = "#9DA1AB";

/// The parts of the picture, each starting with this icon.
const GROUPS: &[(&str, Icon)] = &[
    ("Playing", Icon::Play),
    ("Tools", Icon::Select),
    ("Editing", Icon::Undo),
    ("Clips", Icon::Freeze),
    ("Keyframes and values", Icon::Keyframe),
    ("Placing and trimming", Icon::Insert),
    ("Media", Icon::Video),
    ("Sound", Icon::Volume),
    ("Picture and colour", Icon::Effects),
    ("Window and view", Icon::Search),
    ("Signs", Icon::ChevronDown),
    ("Messages and time", Icon::Info),
    ("Files", Icon::ExternalLink),
    ("Computer and panels", Icon::Gpu),
];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.split_first() {
        Some((what, rest)) if what == "proof" && !rest.is_empty() => proof(Path::new(&rest[0]), &rest[1..]),
        None => overview(),
        _ => eprintln!("Use it without arguments, or with: proof FOLDER [NAME...]"),
    }
}

/// The file as it is now, not as it was when this was compiled. A name with a slash is any other svg file.
fn svg(icon: &str) -> String {
    read(&if icon.contains('/') { format!("{icon}.svg") } else { format!("assets/icons/{icon}.svg") })
}

/// An icon as the program shows it.
fn picture(icon: &str, px: u32) -> Pixmap {
    tinted(&icons::fitted(svg(icon).as_bytes(), px), px, TEXT)
}

/// All icons at twice their normal size, with names, in groups.
fn overview() {
    const COLUMNS: usize = 12;
    const CELL: (f32, f32) = (146.0, 108.0);
    const MARGIN: f32 = 44.0;
    const HEADING: f32 = 64.0;
    let first = |i: usize| GROUPS.get(i).map_or(Icon::ALL.len(), |g| g.1 as usize);
    let groups = (0..GROUPS.len()).map(|i| (GROUPS[i].0, &Icon::ALL[first(i)..first(i + 1)]));
    let rows: usize = groups.clone().map(|(_, icons)| icons.len().div_ceil(COLUMNS)).sum();
    let height = MARGIN * 2.0 + rows as f32 * CELL.1 + GROUPS.len() as f32 * HEADING - 40.0;
    let width = MARGIN * 2.0 + COLUMNS as f32 * CELL.0;
    let mut sheet = Canvas::new(width as u32, height as u32);
    sheet.block(0.0, 0.0, width, height, 20.0, PANEL);
    let mut y = MARGIN;
    for (name, icons) in groups {
        sheet.text(MARGIN + 6.0, y + 22.0, 25.0, true, TEXT, name);
        y += HEADING;
        for row in icons.chunks(COLUMNS) {
            for (column, icon) in row.iter().enumerate() {
                let x = MARGIN + column as f32 * CELL.0 + 6.0;
                sheet.put(&picture(icon.name(), 40), x, y, 1.0);
                sheet.text(x, y + 66.0, 18.0, false, DIM, icon.name());
            }
            y += CELL.1;
        }
    }
    sheet.save(&repo("docs/images/icons.png"));
}

fn proof(folder: &Path, only: &[String]) {
    const COLUMNS: usize = 4;
    const PAGE: usize = 24;
    const CELL: (f32, f32) = (342.0, 154.0);
    std::fs::create_dir_all(folder).expect("the folder for the proof sheets");
    let names: Vec<&str> = match only {
        [] => Icon::ALL.iter().map(|i| i.name()).collect(),
        some => some.iter().map(String::as_str).collect(),
    };
    for (page, names) in names.chunks(PAGE).enumerate() {
        let rows = names.len().div_ceil(COLUMNS);
        let (width, height) = (COLUMNS as f32 * CELL.0 + 8.0, rows as f32 * CELL.1 + 6.0);
        let mut sheet = Canvas::new(width as u32, height as u32);
        sheet.block(0.0, 0.0, width, height, 0.0, PANEL);
        for (i, name) in names.iter().enumerate() {
            let (x, y) = ((i % COLUMNS) as f32 * CELL.0 + 8.0, (i / COLUMNS) as f32 * CELL.1 + 6.0);
            let mut at = x;
            for size in [16, 20, 32] {
                let side = size as f32 * 4.0;
                sheet.block(at, y, side, side, 0.0, RAISED);
                sheet.put(&picture(name, size), at, y, 4.0);
                at += side + 6.0;
            }
            let mut below = y;
            for size in [16, 20, 32] {
                sheet.put(&picture(name, size), at, below, 1.0);
                below += size as f32 + 10.0;
            }
            sheet.text(x, y + 142.0, 13.0, false, DIM, name.rsplit('/').next().unwrap_or(name));
        }
        sheet.save(&folder.join(format!("proof-{}.png", page + 1)));
    }
    for name in names {
        if let Some(remark) = remark(&svg(name)) {
            println!("{}: {remark}", name.rsplit('/').next().unwrap_or(name));
        }
    }
}

/// What is unusual about the ink of a drawing, measured on its 20 x 20 grid.
fn remark(drawing: &str) -> Option<String> {
    const FINE: u32 = 10;
    let map = raster(drawing, 20 * FINE);
    let (mut x, mut y, mut ink) = ((u32::MAX, 0), (u32::MAX, 0), 0);
    for (i, pixel) in map.pixels().iter().enumerate().filter(|(_, p)| p.alpha() > 100) {
        let (px, py) = (i as u32 % map.width(), i as u32 / map.width());
        x = (x.0.min(px), x.1.max(px + 1));
        y = (y.0.min(py), y.1.max(py + 1));
        ink += pixel.alpha() as u32;
    }
    let grid = |v: u32| v as f32 / FINE as f32;
    let (left, right, top, bottom) = (grid(x.0), grid(x.1), grid(y.0), grid(y.1));
    let share = ink as f32 / 255.0 / (FINE * FINE) as f32 / 256.0 * 100.0;
    let (off_x, off_y) = ((left + right) / 2.0 - 10.0, (top + bottom) / 2.0 - 10.0);
    let mut remarks = Vec::new();
    if left < 2.0 || top < 2.0 || right > 18.0 || bottom > 18.0 {
        remarks.push(format!("leaves the margin ({left} {top} {right} {bottom})"));
    }
    if off_x.abs() > 0.5 || off_y.abs() > 0.5 {
        remarks.push(format!("off centre by {off_x:.2} {off_y:.2}"));
    }
    if !(18.0..=42.0).contains(&share) {
        remarks.push(format!("ink {share:.0} %"));
    }
    (!remarks.is_empty()).then(|| remarks.join(", "))
}
