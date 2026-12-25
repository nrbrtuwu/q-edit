//! From a string to placed glyphs: words, wrapping, direction and fallback fonts.

use super::fonts::{FontData, Fonts};
use qedit_core::{Align, Text};
use rustybuzz::{Direction, UnicodeBuffer};
use std::sync::Arc;

/// One glyph, placed. `x` and `y` are its origin on the baseline, measured from the block's left
/// edge and its line's top, in pixels.
pub(crate) struct Glyph {
    pub font: usize,
    pub id: u16,
    pub x: f32,
    pub y: f32,
    pub advance: f32,
    /// Number of the whitespace separated word it belongs to.
    pub word: usize,
    /// Number of its letter, not counting spaces; a space has that of the letter after it.
    pub letter: usize,
    pub space: bool,
}

#[derive(Default)]
pub(crate) struct Line {
    pub glyphs: Vec<Glyph>,
    pub x: f32,
    pub width: f32,
}

pub(crate) struct Layout {
    pub fonts: Vec<Arc<FontData>>,
    pub lines: Vec<Line>,
    /// Line height the text is sized by.
    pub fs: f32,
    /// From one line's top to the next one's.
    pub step: f32,
    /// Baseline below a line's top.
    pub baseline: f32,
    pub width: f32,
    pub height: f32,
}

/// What a letter looks up for itself: where it is in the text.
#[derive(Clone, Copy)]
struct Mark {
    word: usize,
    letter: usize,
    space: bool,
    font: usize,
}

fn rtl(c: char) -> bool {
    matches!(c as u32, 0x590..=0x8ff | 0xfb1d..=0xfdff | 0xfe70..=0xfefc | 0x10800..=0x10fff | 0x1e800..=0x1efff)
}

/// Joins the letter before it (accents, vowel signs, emoji modifiers).
fn joins(c: char) -> bool {
    matches!(c as u32,
        0x300..=0x36f | 0x591..=0x5c7 | 0x610..=0x61a | 0x64b..=0x65f | 0x670 | 0x6d6..=0x6ed | 0x900..=0x903
        | 0x93a..=0x94f | 0xe31 | 0xe34..=0xe3a | 0xe47..=0xe4e | 0x1ab0..=0x1aff | 0x1dc0..=0x1dff | 0x200c..=0x200d
        | 0x20d0..=0x20ff | 0x3099..=0x309a | 0xfe00..=0xfe0f | 0xfe20..=0xfe2f | 0x1f3fb..=0x1f3ff | 0xe0020..=0xe007f)
}

/// Written without spaces, so a line may break after any of them.
fn cjk(c: char) -> bool {
    matches!(c as u32, 0x3000..=0x30ff | 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff | 0xff00..=0xff60)
}

/// Picks a font for every byte of a paragraph.
fn pick_fonts(fonts: &Fonts, para: &str, used: &mut Vec<Arc<FontData>>) -> Vec<usize> {
    let mut picked = vec![0usize; para.len()];
    let primary = used[0].clone();
    let face = primary.face();
    let mut add = |f: Arc<FontData>| {
        used.iter().position(|u| Arc::ptr_eq(u, &f)).unwrap_or_else(|| {
            used.push(f);
            used.len() - 1
        })
    };
    let missing =
        |c: char| !c.is_whitespace() && !c.is_control() && !joins(c) && face.glyph_index(c).is_none();
    let letter = |c: char| c.is_alphabetic() && !cjk(c);
    let base = para.as_ptr() as usize;
    for word in para.split_whitespace() {
        let at = word.as_ptr() as usize - base;
        // one missing accented letter moves the whole word, so it doesn't mix two fonts
        let mut whole = None;
        if word.chars().any(|c| letter(c) && missing(c)) {
            let letters: Vec<char> = word.chars().filter(|&c| letter(c)).collect();
            whole = fonts.covering(&letters, false).map(&mut add);
        }
        // clusters: a letter with what joins it
        let mut clusters: Vec<(usize, usize)> = Vec::new();
        let mut glue = false;
        for (i, c) in word.char_indices() {
            match clusters.last_mut() {
                Some(last) if glue || joins(c) => last.1 = i + c.len_utf8(),
                _ => clusters.push((i, i + c.len_utf8())),
            }
            glue = c == '\u{200d}';
        }
        for (from, to) in clusters {
            let part = &word[from..to];
            let first = part.chars().next().unwrap_or(' ');
            let emoji = first as u32 >= 0x1f000 || part.contains('\u{fe0f}');
            let font = if let (Some(w), true) = (whole, letter(first)) {
                w
            } else if emoji || part.chars().any(missing) {
                let letters: Vec<char> = part.chars().filter(|&c| !joins(c)).collect();
                fonts.covering(&letters, emoji).map_or(0, &mut add)
            } else {
                0
            };
            picked[at + from..at + to].fill(font);
        }
    }
    picked
}

/// Runs of one direction in the order they are seen, left to right. A small stand-in for the
/// Unicode algorithm: right-to-left letters, numbers and Latin inside them, spaces between.
fn directions(line: &str) -> Vec<(std::ops::Range<usize>, bool)> {
    let strong = |c: char| {
        if rtl(c) && !c.is_numeric() {
            Some(true)
        } else {
            (c.is_alphabetic() || c.is_numeric()).then_some(false)
        }
    };
    let base = line.chars().filter(|c| !c.is_numeric()).find_map(strong).unwrap_or(false);
    let chars: Vec<(usize, char)> = line.char_indices().collect();
    let mut dirs: Vec<Option<bool>> = chars.iter().map(|&(_, c)| strong(c)).collect();
    let mut i = 0;
    while i < dirs.len() {
        if dirs[i].is_some() {
            i += 1;
            continue;
        }
        let end = (i..dirs.len()).find(|&j| dirs[j].is_some()).unwrap_or(dirs.len());
        let before = if i == 0 { base } else { dirs[i - 1].unwrap_or(base) };
        let after = dirs.get(end).copied().flatten().unwrap_or(base);
        let dir = if before == after { before } else { base };
        dirs[i..end].fill(Some(dir));
        i = end;
    }
    let mut runs: Vec<(std::ops::Range<usize>, bool)> = Vec::new();
    for (&(at, c), dir) in chars.iter().zip(dirs) {
        let dir = dir.unwrap_or(base);
        match runs.last_mut() {
            Some(run) if run.1 == dir => run.0.end = at + c.len_utf8(),
            _ => runs.push((at..at + c.len_utf8(), dir)),
        }
    }
    if base {
        runs.reverse();
    }
    runs
}

/// Shapes `para[range]` into a line starting at x = 0.
fn shape(
    para: &str,
    range: std::ops::Range<usize>,
    marks: &[Mark],
    used: &[Arc<FontData>],
    fs: f32,
    spacing: f32,
) -> Line {
    let text = &para[range.clone()];
    let mut line = Line::default();
    let mut pen = 0.0f32;
    for (run, backwards) in directions(text) {
        // split the run where the font changes
        let mut parts: Vec<std::ops::Range<usize>> = Vec::new();
        for (i, c) in text[run.clone()].char_indices() {
            let at = run.start + i;
            match parts.last_mut() {
                Some(p) if marks[range.start + p.start].font == marks[range.start + at].font => {
                    p.end = at + c.len_utf8()
                }
                _ => parts.push(at..at + c.len_utf8()),
            }
        }
        if backwards {
            parts.reverse();
        }
        for part in parts {
            let font = marks[range.start + part.start].font;
            let data = &used[font];
            let face = data.face();
            // pixels per font unit
            let k = fs / (data.ascent + data.descent);
            let mut buffer = UnicodeBuffer::new();
            buffer.push_str(&text[part.clone()]);
            buffer.set_direction(if backwards { Direction::RightToLeft } else { Direction::LeftToRight });
            let shaped = rustybuzz::shape(&face, &[], buffer);
            let infos = shaped.glyph_infos();
            for (i, (info, pos)) in infos.iter().zip(shaped.glyph_positions()).enumerate() {
                let mark = marks[range.start + part.start + info.cluster as usize];
                let cluster_ends = infos.get(i + 1).is_none_or(|n| n.cluster != info.cluster);
                // joined scripts are not spread apart
                let extra = if cluster_ends && !backwards { spacing } else { 0.0 };
                let advance = pos.x_advance as f32 * k + extra;
                line.glyphs.push(Glyph {
                    font,
                    id: info.glyph_id as u16,
                    x: pen + pos.x_offset as f32 * k,
                    y: -pos.y_offset as f32 * k,
                    advance: advance - extra,
                    word: mark.word,
                    letter: mark.letter,
                    space: mark.space,
                });
                pen += advance;
            }
        }
    }
    line.width = if line.glyphs.is_empty() { 0.0 } else { (pen - spacing).max(0.0) };
    line
}

/// Lays the text out with lines `fs` pixels high, breaking at `wrap` pixels (0 = as typed).
pub(crate) fn layout(fonts: &Fonts, text: &Text, fs: f32, wrap: f32) -> Layout {
    let primary = fonts.primary(&text.font);
    let ascent = primary.ascent / (primary.ascent + primary.descent);
    let mut used = vec![primary];
    let spacing = fs * text.spacing as f32 / 100.0;
    let mut lines = Vec::new();
    let (mut word, mut letter) = (0usize, 0usize);
    let whole = if text.upper { text.text.to_uppercase() } else { text.text.clone() };
    for para in whole.trim_end_matches(['\n', '\r']).split('\n') {
        let para = para.trim_end_matches('\r').replace('\t', "    ");
        let picked = pick_fonts(fonts, &para, &mut used);
        let mut marks = Vec::with_capacity(para.len());
        let mut inside = false;
        for (i, c) in para.char_indices() {
            if c.is_whitespace() {
                if inside {
                    word += 1;
                }
                inside = false;
            } else {
                inside = true;
            }
            marks.extend((0..c.len_utf8()).map(|b| Mark {
                word,
                letter,
                space: c.is_whitespace(),
                font: picked[i + b],
            }));
            if !c.is_whitespace() {
                letter += 1;
            }
        }
        if inside {
            word += 1;
        }
        // where a line may end: before a space, and around letters written without spaces
        let mut pieces = Vec::new();
        let mut from = 0;
        let mut prev = ' ';
        for (i, c) in para.char_indices() {
            if i > from
                && ((c.is_whitespace() && !prev.is_whitespace()) || ((cjk(c) || cjk(prev)) && !joins(c)))
            {
                pieces.push(from..i);
                from = i;
            }
            prev = c;
        }
        pieces.push(from..para.len());
        let shaped = |r: std::ops::Range<usize>| {
            let r = r.start..r.start + para[r.clone()].trim_end().len();
            shape(&para, r, &marks, &used, fs, spacing)
        };
        let (mut start, mut end, mut width) = (0, 0, 0.0f32);
        if wrap > 0.0 {
            for piece in pieces {
                let w = shape(&para, piece.clone(), &marks, &used, fs, spacing).width;
                let ink = para[piece.clone()].trim_start();
                if end > start && !ink.is_empty() && width + w > wrap {
                    lines.push(shaped(start..end));
                    start = piece.end - ink.len();
                    width = shape(&para, start..piece.end, &marks, &used, fs, spacing).width;
                } else {
                    width += w;
                }
                end = piece.end;
            }
        }
        lines.push(shaped(start..para.len()));
    }
    let width = lines.iter().map(|l| l.width).fold(0.0, f32::max);
    for line in &mut lines {
        line.x = match text.align {
            Align::Left => 0.0,
            Align::Center => (width - line.width) / 2.0,
            Align::Right => width - line.width,
        };
    }
    let step = fs * (text.line_height as f32 / 100.0).clamp(0.1, 10.0);
    let empty = lines.iter().all(|l| l.glyphs.is_empty());
    let height = if empty { 0.0 } else { fs + step * (lines.len() - 1) as f32 };
    Layout { fonts: used, lines, fs, step, baseline: fs * ascent, width, height }
}
