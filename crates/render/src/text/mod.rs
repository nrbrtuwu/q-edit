//! Titles and captions as pictures: fontdb finds the fonts, rustybuzz shapes, tiny-skia draws.

mod color;
mod draw;
mod fonts;
mod layout;
#[cfg(test)]
mod tests;

use parking_lot::Mutex;
use qedit_core::{Text, TextAnim, Time};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

pub use fonts::FontInfo;

/// A drawn text, ready to be placed on the picture.
#[derive(Debug)]
pub struct TextPicture {
    /// Different for every picture ever made: the key for uploading it to the graphics card once.
    pub id: u64,
    pub width: u32,
    pub height: u32,
    /// RGBA, premultiplied, `width * height * 4` bytes.
    pub rgba: Vec<u8>,
    /// Left edge measured from the text's centre, in output pixels.
    pub x: f64,
    /// Top edge measured from the text's centre, in output pixels (downwards is positive).
    pub y: f64,
    /// Size of the block of lines, without outline, box and shadow, in output pixels.
    pub size: (f64, f64),
}

/// What of the text shows at one moment. Everything that changes over a clip's life is in here,
/// so a caption has one picture per state, not per frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct State {
    /// The highlighted word.
    pub active: Option<usize>,
    /// Words from this index on are hidden (word by word).
    pub words: usize,
    /// Letters from this index on are hidden (typewriter).
    pub chars: usize,
}

impl State {
    pub const ALL: State = State { active: None, words: usize::MAX, chars: usize::MAX };
}

/// Seconds per word of typed text that comes word by word.
const WORD_SECS: f64 = 0.25;
/// Seconds per letter of the typewriter.
const CHAR_SECS: f64 = 0.05;
/// How much memory the kept pictures may use.
const CACHE_BYTES: usize = 192 << 20;

fn state(text: &Text, source: Time, clip: (Time, Time)) -> State {
    let has = |a: TextAnim| (text.anim_in == a, text.anim_out == a);
    let (word_in, word_out) = has(TextAnim::WordByWord);
    let (type_in, type_out) = has(TextAnim::Typewriter);
    let mut s = State::ALL;
    if !(text.highlight || word_in || word_out || type_in || type_out) {
        return s;
    }
    let n = text.text.split_whitespace().count();
    let (start, end) = (clip.0.secs().min(clip.1.secs()), clip.0.secs().max(clip.1.secs()));
    let t = source.secs() + 1e-6;
    let dur = end - start;
    let timed = n > 0 && text.words.len() == n;

    let speed = [text.in_speed, text.out_speed].map(|v| (v / 100.0).clamp(0.01, 100.0));

    // the last word that has started
    let spread = if word_in { dur.min(WORD_SECS / speed[0] * n as f64) } else { dur };
    let active = (0..n).rev().find(|&i| {
        let at = if timed { text.words[i].start.secs() } else { start + spread * i as f64 / n as f64 };
        at <= t
    });
    if text.highlight {
        s.active = active;
    }
    if word_in {
        s.words = active.map_or(0, |i| i + 1);
    }
    if word_out {
        let window = (WORD_SECS / speed[1] * n as f64).min(dur / 2.0).max(1e-6);
        let left = ((end - t) / window * n as f64).ceil().max(0.0) as usize;
        s.words = s.words.min(left);
    }
    if type_in || type_out {
        let letters: Vec<usize> = text.text.split_whitespace().map(|w| w.chars().count()).collect();
        let total: usize = letters.iter().sum();
        let per = speed.map(|v| (CHAR_SECS / v).min(dur * 0.7 / total.max(1) as f64).max(1e-6));
        if type_in {
            s.chars = if timed {
                // each word is typed while it is being said
                let mut shown = 0;
                for (w, &len) in text.words.iter().zip(&letters) {
                    let take = (w.end.secs() - w.start.secs())
                        .clamp(1e-3, (CHAR_SECS / speed[0] * len as f64).max(1e-3));
                    let part = ((t - w.start.secs()) / take).clamp(0.0, 1.0);
                    shown += (part * len as f64).ceil() as usize;
                }
                shown
            } else {
                ((t - start).max(0.0) / per[0]) as usize
            }
            .min(total);
        }
        if type_out {
            s.chars = s.chars.min(((end - t).max(0.0) / per[1]).ceil() as usize).min(total);
        }
    }
    s
}

/// Everything about the look that changes the picture.
fn look_key(t: &Text, state: State, fs: f32, wrap: f32) -> u64 {
    let mut h = DefaultHasher::new();
    (&t.text, &t.font, t.align, t.upper, t.underline, t.highlight_box, state).hash(&mut h);
    (t.color, t.outline_color, t.shadow_color, t.box_color).hash(&mut h);
    if state.active.is_some() {
        t.highlight_color.hash(&mut h);
    }
    for v in [t.line_height, t.spacing, t.outline, t.shadow, t.box_opacity, t.box_round] {
        v.to_bits().hash(&mut h);
    }
    (fs.to_bits(), wrap.to_bits()).hash(&mut h);
    h.finish()
}

#[derive(Default)]
struct Cache {
    pictures: HashMap<u64, (Arc<TextPicture>, u64)>,
    bytes: usize,
    clock: u64,
}

impl Cache {
    fn get(&mut self, key: u64) -> Option<Arc<TextPicture>> {
        self.clock += 1;
        let entry = self.pictures.get_mut(&key)?;
        entry.1 = self.clock;
        Some(entry.0.clone())
    }

    fn put(&mut self, key: u64, picture: Arc<TextPicture>) {
        self.bytes += picture.rgba.len();
        if let Some((old, _)) = self.pictures.insert(key, (picture, self.clock)) {
            self.bytes -= old.rgba.len();
        }
        while self.bytes > CACHE_BYTES && self.pictures.len() > 1 {
            let oldest = *self.pictures.iter().min_by_key(|(_, v)| v.1).unwrap().0;
            self.bytes -= self.pictures.remove(&oldest).unwrap().0.rgba.len();
        }
    }
}

#[derive(Default)]
struct Inner {
    fonts: fonts::Fonts,
    cache: Mutex<Cache>,
}

/// Draws texts and remembers the pictures. Cheap to clone; clones share fonts and pictures.
#[derive(Clone, Default)]
pub struct TextEngine {
    inner: Arc<Inner>,
}

impl TextEngine {
    /// Fonts are only read when first needed.
    pub fn new() -> TextEngine {
        TextEngine::default()
    }

    /// The picture of `text` at the clip's source time `source`; `clip` is the source time at the
    /// clip's start and end, `frame` the sequence size and `scale` output pixels per sequence
    /// pixel (times zoom). Movement and fades (pop, slide, fade, blur) are left to the compositor.
    /// The same input gives the same `Arc`.
    pub fn picture(
        &self,
        text: &Text,
        source: Time,
        clip: (Time, Time),
        frame: (u32, u32),
        scale: f64,
    ) -> Arc<TextPicture> {
        // steps of 2 %, so a slow zoom doesn't draw a new picture for every frame
        let scale = if scale.is_finite() { scale.clamp(0.01, 40.0) } else { 1.0 };
        let scale = 1.02f64.powi((scale.ln() / 1.02f64.ln()).round() as i32);
        let fs = line_px(text, frame) * scale;
        let wrap = frame.0 as f64 * scale * text.wrap.max(0.0) / 100.0;
        self.cached(text, state(text, source, clip), fs as f32, wrap as f32)
    }

    fn cached(&self, text: &Text, state: State, fs: f32, wrap: f32) -> Arc<TextPicture> {
        static IDS: AtomicU64 = AtomicU64::new(1);
        let key = look_key(text, state, fs, wrap);
        if let Some(p) = self.inner.cache.lock().get(key) {
            return p;
        }
        let layout = layout::layout(&self.inner.fonts, text, fs, wrap);
        let mut picture = draw::draw(text, state, &layout);
        picture.id = IDS.fetch_add(1, Ordering::Relaxed);
        let picture = Arc::new(picture);
        self.inner.cache.lock().put(key, picture.clone());
        picture
    }

    /// Width and height of the block of lines in sequence pixels, without outline or box.
    pub fn measure(&self, text: &Text, frame: (u32, u32)) -> (f64, f64) {
        let wrap = frame.0 as f64 * text.wrap.max(0.0) / 100.0;
        let l = layout::layout(&self.inner.fonts, text, line_px(text, frame) as f32, wrap as f32);
        (l.width as f64, l.height as f64)
    }

    /// Where the cursor stands in front of every letter (and after the last one), for typing on the picture: x and the
    /// top of its line from the text's centre, in sequence pixels. Also the height of a line.
    pub fn carets(&self, text: &Text, frame: (u32, u32)) -> (Vec<(f64, f64)>, f64) {
        let wrap = frame.0 as f64 * text.wrap.max(0.0) / 100.0;
        let l = layout::layout(&self.inner.fonts, text, line_px(text, frame) as f32, wrap as f32);
        let mut letters: Vec<(f32, f32, usize)> = vec![];
        for (i, line) in l.lines.iter().enumerate() {
            for g in line.glyphs.iter().filter(|g| !g.space) {
                letters.resize(letters.len().max(g.letter + 1), (f32::MAX, f32::MIN, i));
                let (a, b) = (line.x + g.x, line.x + g.x + g.advance);
                let x = &mut letters[g.letter];
                *x = (x.0.min(a), x.1.max(b), i);
            }
        }
        // a letter without a glyph of its own (part of a ligature) stands where the one before it ends
        let mut last = (0.0, 0);
        for x in &mut letters {
            if x.0 == f32::MAX {
                *x = (last.0, last.0, last.1);
            }
            last = (x.1, x.2);
        }
        let edge = match text.align {
            qedit_core::Align::Left => 0.0,
            qedit_core::Align::Center => l.width / 2.0,
            qedit_core::Align::Right => l.width,
        };
        let start = |line: usize| l.lines.get(line).filter(|x| !x.glyphs.is_empty()).map_or(edge, |x| x.x);
        let chars: Vec<char> = text.text.chars().collect();
        let (mut n, mut at, mut out) = (0, (start(0), 0), vec![]);
        let mut i = 0;
        while i < chars.len() {
            if chars[i] == '\n' {
                out.push(at);
                at = (start(at.1 + 1), at.1 + 1);
                i += 1;
            } else if chars[i].is_whitespace() {
                let spaces = chars[i..].iter().take_while(|c| c.is_whitespace() && **c != '\n').count();
                let next = letters.get(n).filter(|x| x.2 == at.1 && x.0 > at.0 && i + spaces < chars.len());
                let step = next.map_or(l.fs * 0.25, |x| (x.0 - at.0) / spaces as f32);
                for _ in 0..spaces {
                    out.push(at);
                    at.0 += step;
                }
                i += spaces;
            } else {
                let x = letters.get(n).copied().unwrap_or((at.0, at.0, at.1));
                out.push((x.0, x.2));
                at = (x.1, x.2);
                n += 1;
                i += 1;
            }
        }
        out.push(at);
        let place = |(x, line): (f32, usize)| {
            ((x - l.width / 2.0) as f64, (line as f32 * l.step - l.height / 2.0) as f64)
        };
        (out.into_iter().map(place).collect(), l.fs as f64)
    }

    /// `text` in white in the font `font`, with lines `height` pixels high: for the font menu.
    /// An empty `text` gives an empty picture.
    pub fn sample(&self, font: &str, text: &str, height: f64) -> Arc<TextPicture> {
        let look = Text { text: text.into(), font: font.into(), outline: 0.0, ..Text::default() };
        self.cached(&look, State::ALL, height.clamp(1.0, 1000.0) as f32, 0.0)
    }

    /// Every font that can be picked, sorted by family, weight and slant. The first call reads
    /// the list (a moment), later ones are instant.
    pub fn fonts(&self) -> Vec<FontInfo> {
        self.inner.fonts.list().to_vec()
    }
}

/// Height of a line in sequence pixels, the measure of the old versions' `caption_font()`.
fn line_px(text: &Text, frame: (u32, u32)) -> f64 {
    (frame.0.min(frame.1) as f64 * text.size / 100.0).round().max(1.0)
}
