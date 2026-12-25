//! Draws a sheet of text looks to a PNG: `cargo run -p qedit-render --example text_sheet -- out.png`

use qedit_core::{Align, Color, Text, TextAnim, Time};
use qedit_render::text::TextEngine;
use std::time::Instant;

const W: u32 = 1600;
const H: u32 = 1700;
const FRAME: (u32, u32) = (1920, 1080);

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| "text_sheet.png".into());
    let e = TextEngine::new();
    let t = Instant::now();
    let fonts = e.fonts().len();
    println!("{fonts} fonts in {:?}", t.elapsed());

    let base = |s: &str| Text { text: s.into(), size: 7.0, ..Text::default() };
    let hl = |s: &str| Text { highlight: true, ..base(s) };
    let red = Color::rgb(255, 60, 60);
    let looks: Vec<Text> = vec![
        hl("Classic caption style"),
        Text { outline: 0.0, box_opacity: 75.0, ..hl("Boxed: two lines of text\nwith a soft box") },
        Text {
            color: Color::BLACK,
            outline: 0.0,
            box_opacity: 100.0,
            box_color: Color::WHITE,
            highlight_color: red,
            ..hl("Black on white")
        },
        Text {
            upper: true,
            outline: 15.0,
            highlight_color: Color::rgb(60, 255, 106),
            ..hl("Loud and clear")
        },
        Text {
            color: Color::rgb(255, 224, 0),
            outline: 12.0,
            highlight_color: Color::WHITE,
            ..hl("Yellow captions here")
        },
        Text { outline: 0.0, shadow: 10.0, ..base("Plain with a soft shadow") },
        Text {
            highlight_box: true,
            highlight_color: Color::rgb(124, 77, 255),
            ..hl("A box behind the word")
        },
        Text {
            underline: true,
            spacing: 8.0,
            align: Align::Left,
            ..base("Underlined, spaced out\nleft aligned fj gy")
        },
        base("Árvíztűrő tükörfúrógép ŐŰ"),
        base(
            "Emoji \u{1f600}\u{1f525}\u{2764}\u{fe0f}\u{1f44d}\u{1f3fd} \u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467} \u{1f680}",
        ),
        base("مرحبا بالعالم · שלום · 日本語"),
        Text { anim_in: TextAnim::WordByWord, ..base("Word by word shows only so far") },
        Text {
            wrap: 45.0,
            box_opacity: 55.0,
            box_round: 100.0,
            outline: 0.0,
            ..base("A long line that wraps by itself into several centred lines")
        },
    ];
    let mut sheet = image::RgbaImage::from_fn(W, H, |_, y| {
        let v = 70 + (y * 90 / H) as u8;
        image::Rgba([v / 2, v, v + 20, 255])
    });
    let mut y = 20.0;
    for look in &looks {
        let p = e.picture(look, Time::from_secs(0.6), (Time::ZERO, Time::from_secs(2.0)), FRAME, 1.0);
        let top = y - 20.0 + (p.size.1 + 40.0) / 2.0 + p.y;
        let left = W as f64 / 2.0 + p.x;
        for py in 0..p.height {
            for px in 0..p.width {
                let (sx, sy) = (left as i64 + px as i64, top as i64 + py as i64);
                if sx < 0 || sy < 0 || sx >= W as i64 || sy >= H as i64 {
                    continue;
                }
                let s = &p.rgba[((py * p.width + px) * 4) as usize..][..4];
                let d = sheet.get_pixel_mut(sx as u32, sy as u32);
                for c in 0..3 {
                    d[c] = (s[c] as u32 + d[c] as u32 * (255 - s[3] as u32) / 255).min(255) as u8;
                }
            }
        }
        y += p.size.1 + 34.0;
    }
    println!("height used {y}");
    sheet.save(&out).unwrap();

    for (name, shadow) in [("outline", 0.0), ("outline and shadow", 8.0)] {
        let look = Text {
            highlight: true,
            shadow,
            wrap: 88.0,
            ..Text { text: "This is a typical caption of two lines in 4K video".into(), ..Text::default() }
        };
        let t = Instant::now();
        let p = e.picture(&look, Time::ZERO, (Time::ZERO, Time::SECOND), (3840, 2160), 1.0);
        println!("4K {name}: {:?} ({}x{})", t.elapsed(), p.width, p.height);
    }
}
