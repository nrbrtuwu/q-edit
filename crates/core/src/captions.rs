//! Captions: timed words to captions, editing them all at once, and ready-made looks.
use crate::{Clip, ClipId, Color, Project, Prop, Source, Text, TextAnim, Time, TrackKind, Word, edit, paths};
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

/// Longest caption for a few words at a time, and for up to two lines.
pub const SHORT: usize = 18;
pub const LONG: usize = 42;
/// Where captions go, in frame heights above the middle.
pub const CAPTION_POS: f64 = -0.27;

/// A caption before it is a clip. Its times and those of the words share one time base.
#[derive(Clone, Debug, PartialEq)]
pub struct Caption {
    pub start: Time,
    pub end: Time,
    pub text: String,
    pub words: Vec<Word>,
}

impl From<crate::subtitles::Cue> for Caption {
    fn from(c: crate::subtitles::Cue) -> Caption {
        Caption { start: c.start, end: c.end, text: c.text, words: vec![] }
    }
}

/// Words timed in a clip's source (from speech recognition) as they are heard on the timeline;
/// those the clip doesn't play are left out.
pub fn on_timeline(clip: &Clip, words: &[Word]) -> Vec<Word> {
    let mut out: Vec<Word> = words
        .iter()
        .filter_map(|w| {
            let (a, b) = (clip.timeline_time(w.start), clip.timeline_time(w.end));
            let (a, b) = (a.min(b), a.max(b));
            let middle = Time((a.0 + b.0) / 2);
            clip.covers(middle).then(|| Word {
                start: a.max(clip.start),
                end: b.min(clip.end()),
                text: w.text.clone(),
            })
        })
        .collect();
    out.sort_by_key(|w| w.start);
    out
}

fn letters(words: &[Word]) -> usize {
    words.iter().map(|w| w.text.chars().count() + 1).sum::<usize>().saturating_sub(1)
}

/// A phrase too long for one caption is cut into even parts, so that no caption is left with one or
/// two stray words.
fn cut(phrase: &[Word], max_chars: usize, out: &mut Vec<Caption>) {
    let total = letters(phrase);
    let mut n = total.div_ceil(max_chars.max(1));
    let target = total as f64 / n.max(1) as f64;
    let mut push = |part: &[Word]| {
        if let (Some(a), Some(b)) = (part.first(), part.last()) {
            let text = part.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
            out.push(Caption { start: a.start, end: b.end, text, words: part.to_vec() });
        }
    };
    let (mut from, mut size) = (0, 0);
    for (i, w) in phrase.iter().enumerate() {
        let mut add = w.text.chars().count() + usize::from(i > from);
        if i > from && n > 1 && size as f64 + add as f64 / 2.0 > target {
            push(&phrase[from..i]);
            (from, size, n, add) = (i, 0, n - 1, w.text.chars().count());
        }
        size += add;
    }
    push(&phrase[from..]);
}

/// Timed words to captions: one ends at a sentence end, at a pause, or when it would get longer
/// than `max_chars`. Each stays up a moment after its last word.
pub fn group_words(words: &[Word], max_chars: usize) -> Vec<Caption> {
    let s = Time::from_secs;
    let words: Vec<Word> = words
        .iter()
        .filter(|w| !w.text.trim().is_empty())
        .map(|w| Word { text: w.text.trim().into(), ..w.clone() })
        .collect();
    let longest = s(if max_chars < 30 { 6.0 } else { 12.0 });
    let mut out = vec![];
    let mut from = 0;
    for (i, w) in words.iter().enumerate().skip(1) {
        let last = &words[i - 1];
        if w.start - last.end > s(0.7)
            || last.text.ends_with(['.', '?', '!'])
            || w.end - words[from].start > longest
        {
            cut(&words[from..i], max_chars, &mut out);
            from = i;
        }
    }
    cut(words.get(from..).unwrap_or_default(), max_chars, &mut out);
    for i in 0..out.len() {
        let next = out.get(i + 1).map_or(out[i].end + s(0.4), |c| c.start);
        let c = &mut out[i];
        c.end = (c.end + s(0.3)).min(next).max((c.start + s(0.4)).min(next));
    }
    out.retain(|c| c.end - c.start >= s(0.05));
    out
}

/// Puts captions on a new video track at the top (another one where two overlap), with the look of
/// `style`. Returns the new clips in time order.
pub fn add_captions(p: &mut Project, captions: &[Caption], style: &Style) -> Vec<ClipId> {
    let fps = p.seq().fps;
    let pos_y = (f64::from(p.seq().height) * style.pos_y).round();
    let mut sorted: Vec<&Caption> = captions.iter().filter(|c| !c.text.trim().is_empty()).collect();
    sorted.sort_by_key(|c| c.start);
    let mut ends: Vec<Time> = vec![];
    let mut new = vec![];
    let base = p.seq().video.len();
    for c in sorted {
        let start = fps.round(c.start.max(Time::ZERO));
        let k = ends.iter().position(|&e| start >= e - Time::from_secs(0.05)).unwrap_or(ends.len());
        if k == ends.len() {
            ends.push(Time::ZERO);
        }
        let start = start.max(ends[k]);
        let end = fps.round(c.end).max(start + fps.frame_dur());
        ends[k] = end;
        let words = c.words.iter().map(|w| Word {
            start: (w.start - start).max(Time::ZERO),
            end: (w.end - start).max(Time::ZERO),
            text: w.text.clone(),
        });
        let text =
            Text { text: c.text.trim().into(), words: words.collect(), caption: true, ..style.text.clone() };
        let mut clip = Clip::new(ClipId(0), Source::Text(Box::new(text)), start, end - start);
        clip.props.set(Prop::PosY, Time::ZERO, pos_y);
        new.push((k, clip));
    }
    for _ in 0..ends.len() {
        edit::add_track(p, TrackKind::Video);
    }
    let new = new.into_iter().map(|(k, c)| (crate::TrackRef::video(base + k), c)).collect();
    edit::place(p, new, edit::Place::Overwrite)
}

/// All captions of the sequence being edited, in time order.
pub fn caption_ids(p: &Project) -> Vec<ClipId> {
    let mut all: Vec<(Time, ClipId)> =
        p.seq().clips().filter(|(_, c)| c.is_caption()).map(|(_, c)| (c.start, c.id)).collect();
    all.sort();
    all.into_iter().map(|x| x.1).collect()
}

/// Clips of unlocked video tracks among `ids`.
fn each(p: &mut Project, ids: &[ClipId], mut f: impl FnMut(&mut Clip)) {
    for t in p.seq_mut().video.iter_mut().filter(|t| !t.lock) {
        t.clips.iter_mut().filter(|c| ids.contains(&c.id)).for_each(&mut f);
    }
}

/// New words for a caption: with as many words as before the times stay, else they are spread
/// evenly over the time the old ones took.
fn retext(t: &mut Text, text: &str) {
    t.text = text.into();
    let words: Vec<&str> = text.split_whitespace().collect();
    let Some((first, last)) = t.words.first().zip(t.words.last()) else { return };
    let (a, d) = (first.start, last.end - first.start);
    if words.len() == t.words.len() {
        for (w, new) in t.words.iter_mut().zip(words) {
            w.text = new.into();
        }
        return;
    }
    let n = words.len() as i64;
    let at = |i: usize| a + Time(d.0 * i as i64 / n);
    t.words = words
        .iter()
        .enumerate()
        .map(|(i, w)| Word { start: at(i), end: at(i + 1), text: w.to_string() })
        .collect();
}

/// Changes what a text clip says, keeping the word times as far as possible.
pub fn set_text(p: &mut Project, id: ClipId, text: &str) {
    each(p, &[id], |c| {
        if let Some(t) = c.text_mut() {
            retext(t, text);
        }
    });
}

/// `text` with every `find` replaced, and how many there were.
fn replaced(text: &str, find: &str, with: &str, match_case: bool) -> (String, usize) {
    if match_case {
        return (text.replace(find, with), text.matches(find).count());
    }
    let lower = |c: char| c.to_lowercase().next().unwrap_or(c);
    let needle: Vec<char> = find.chars().map(lower).collect();
    let chars: Vec<char> = text.chars().collect();
    let (mut out, mut n, mut i) = (String::new(), 0, 0);
    while i < chars.len() {
        let hit = chars
            .get(i..i + needle.len())
            .is_some_and(|s| s.iter().map(|&c| lower(c)).eq(needle.iter().copied()));
        if hit {
            out.push_str(with);
            (n, i) = (n + 1, i + needle.len());
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    (out, n)
}

/// Replaces in all captions. Returns how many places were changed.
pub fn find_replace(p: &mut Project, find: &str, with: &str, match_case: bool) -> usize {
    let mut total = 0;
    if find.is_empty() {
        return 0;
    }
    let ids = caption_ids(p);
    each(p, &ids, |c| {
        if let Some(t) = c.text_mut() {
            let (text, n) = replaced(&t.text, find, with, match_case);
            if n > 0 {
                retext(t, &text);
                total += n;
            }
        }
    });
    total
}

/// Joins two text clips of a track that follow each other (with or without a gap) into the first.
pub fn merge(p: &mut Project, a: ClipId, b: ClipId) -> Option<ClipId> {
    let seq = p.seq_mut();
    let ((ta, ia), (tb, ib)) = (seq.find(a)?, seq.find(b)?);
    let (first, second) = (ia.min(ib), ia.max(ib));
    if ta != tb || second != first + 1 {
        return None;
    }
    let track = seq.track_mut(ta)?;
    if track.lock || track.clips[first].text().is_none() || track.clips[second].text().is_none() {
        return None;
    }
    let next = track.clips.remove(second);
    let c = &mut track.clips[first];
    let shift = c.source_time(next.start) - next.offset;
    c.dur = next.end() - c.start;
    let id = c.id;
    let Source::Text(n) = next.source else { return None };
    let t = c.text_mut()?;
    // word times are only good if both have them
    let timed = !t.words.is_empty() && !n.words.is_empty();
    t.text = format!("{} {}", t.text.trim(), n.text.trim()).trim().into();
    if timed {
        t.words.extend(n.words.into_iter().map(|w| Word { start: w.start + shift, end: w.end + shift, ..w }));
    } else {
        t.words.clear();
    }
    Some(id)
}

/// Cuts a caption before its word number `word` (from 0): at the moment that word is spoken, or in
/// proportion for typed text. Returns the new second half.
pub fn split_at_word(p: &mut Project, id: ClipId, word: usize) -> Option<ClipId> {
    let new_id = ClipId(p.new_id());
    let fps = p.seq().fps;
    let seq = p.seq_mut();
    let (track, i) = seq.find(id)?;
    let track = seq.track_mut(track).filter(|t| !t.lock)?;
    let c = &mut track.clips[i];
    let t = c.text()?;
    let words: Vec<String> = t.text.split_whitespace().map(String::from).collect();
    if word == 0 || word >= words.len() || c.dur < fps.frame_dur().scale(2.0) {
        return None;
    }
    let timed = t.words.len() == words.len();
    let at = if timed {
        c.timeline_time(t.words[word].start)
    } else {
        c.start + c.dur.scale(word as f64 / words.len() as f64)
    };
    let at = fps.round(at).clamp(c.start + fps.frame_dur(), c.end() - fps.frame_dur());
    let mut right = c.clone();
    (right.id, right.start, right.dur) = (new_id, at, c.end() - at);
    right.offset = c.source_time(at);
    right.fade_in = Time::ZERO;
    right.trans_in = None;
    c.dur = at - c.start;
    c.fade_out = Time::ZERO;
    c.trans_out = None;
    for (half, range) in [(c, 0..word), (&mut right, word..words.len())] {
        let t = half.text_mut()?;
        t.text = words[range.clone()].join(" ");
        t.words = if timed { t.words[range].to_vec() } else { vec![] };
    }
    track.clips.insert(i + 1, right);
    Some(new_id)
}

/// Moves all captions earlier or later.
pub fn shift_all(p: &mut Project, dt: Time) {
    let ids = caption_ids(p);
    edit::move_clips(p, &ids, dt, (0, 0), edit::Place::Overwrite);
}

/// A named look for text: everything of [`Text`] except what it says, and where captions go.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Style {
    pub name: String,
    pub text: Text,
    /// Frame heights above the middle.
    pub pos_y: f64,
    /// Saved by the user.
    #[serde(skip)]
    pub own: bool,
}

fn built_in() -> Vec<Style> {
    let hex = |s| Color::hex(s).unwrap_or(Color::WHITE);
    let base = || Text {
        wrap: 88.0,
        highlight: true,
        highlight_color: hex("#ffe000"),
        outline: 9.0,
        ..Text::default()
    };
    let style = |name: &str, pos_y: f64, text: Text| Style { name: name.into(), text, pos_y, own: false };
    let p = CAPTION_POS;
    vec![
        style("Classic", p, base()),
        style("Boxed", p, Text { outline: 0.0, box_opacity: 75.0, ..base() }),
        style(
            "Black on white",
            p,
            Text {
                color: Color::BLACK,
                outline: 0.0,
                box_opacity: 100.0,
                box_color: Color::WHITE,
                highlight_color: hex("#ff3c3c"),
                ..base()
            },
        ),
        style("Loud", p, Text { upper: true, outline: 15.0, highlight_color: hex("#3cff6a"), ..base() }),
        style(
            "Yellow",
            p,
            Text { color: hex("#ffe000"), outline: 12.0, highlight_color: Color::WHITE, ..base() },
        ),
        style("Plain", p, Text { outline: 0.0, highlight: false, ..base() }),
        style(
            "Big bold",
            -0.1,
            Text {
                font: "Impact".into(),
                size: 12.0,
                upper: true,
                outline: 12.0,
                shadow: 8.0,
                anim_in: TextAnim::Pop,
                ..base()
            },
        ),
        style(
            "Word pop",
            -0.15,
            Text {
                size: 10.5,
                upper: true,
                outline: 14.0,
                anim_in: TextAnim::WordByWord,
                highlight_color: hex("#3cdcff"),
                ..base()
            },
        ),
        style(
            "Highlighter",
            p,
            Text {
                highlight_box: true,
                highlight_color: hex("#9a4dff"),
                outline: 7.0,
                upper: true,
                ..base()
            },
        ),
        style(
            "Neon",
            p,
            Text {
                outline: 3.0,
                outline_color: hex("#ff50d2"),
                shadow: 18.0,
                shadow_color: hex("#ff50d2"),
                highlight_color: hex("#3cdcff"),
                ..base()
            },
        ),
        style(
            "Comic",
            p,
            Text {
                font: "Comic Sans MS Bold".into(),
                color: Color::WHITE,
                outline: 14.0,
                anim_in: TextAnim::Pop,
                highlight_color: hex("#ff9a1e"),
                ..base()
            },
        ),
        style(
            "Subtitle",
            -0.4,
            Text {
                font: "Segoe UI Bold".into(),
                size: 5.0,
                outline: 6.0,
                shadow: 6.0,
                highlight: false,
                ..base()
            },
        ),
        style(
            "Cinema",
            -0.4,
            Text {
                font: "Georgia".into(),
                size: 5.0,
                color: hex("#f2e9d0"),
                outline: 0.0,
                shadow: 10.0,
                highlight: false,
                anim_in: TextAnim::Fade,
                anim_out: TextAnim::Fade,
                ..base()
            },
        ),
        style(
            "Typewriter",
            p,
            Text {
                font: "Consolas Bold".into(),
                size: 6.5,
                outline: 0.0,
                box_opacity: 85.0,
                box_round: 0.0,
                highlight: false,
                anim_in: TextAnim::Typewriter,
                ..base()
            },
        ),
        style(
            "Title",
            0.0,
            Text {
                size: 12.0,
                spacing: 4.0,
                upper: true,
                outline: 0.0,
                shadow: 10.0,
                highlight: false,
                anim_in: TextAnim::SlideUp,
                anim_out: TextAnim::Fade,
                ..base()
            },
        ),
        style(
            "Lower third",
            -0.32,
            Text {
                font: "Segoe UI Bold".into(),
                size: 5.5,
                outline: 0.0,
                box_opacity: 90.0,
                box_color: hex("#2e7bff"),
                box_round: 10.0,
                highlight: false,
                anim_in: TextAnim::SlideUp,
                ..base()
            },
        ),
    ]
}

fn styles_file() -> std::path::PathBuf {
    paths::user_dir().join("text_styles.json")
}

fn own_styles() -> Vec<Style> {
    let data = std::fs::read(styles_file()).ok();
    let mut list: Vec<Style> = data.and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default();
    list.iter_mut().for_each(|s| s.own = true);
    list
}

/// The ready-made looks, then the user's own.
pub fn styles() -> Vec<Style> {
    let mut all = built_in();
    all.extend(own_styles());
    all
}

fn write_styles(list: &[Style]) -> Result<()> {
    Ok(paths::write_file(&styles_file(), &serde_json::to_vec_pretty(list)?)?)
}

/// Keeps a clip's look under a name (replacing an own style of that name).
pub fn save_style(name: &str, text: &Text, pos_y: f64) -> Result<()> {
    let name = name.trim();
    if name.is_empty() || built_in().iter().any(|s| s.name.eq_ignore_ascii_case(name)) {
        bail!("Give the style a name of its own.");
    }
    let mut list = own_styles();
    list.retain(|s| !s.name.eq_ignore_ascii_case(name));
    let text = Text { text: String::new(), words: vec![], caption: false, ..text.clone() };
    list.push(Style { name: name.into(), text, pos_y, own: true });
    write_styles(&list)
}

/// Removes one of the user's own styles.
pub fn delete_style(name: &str) -> Result<()> {
    let mut list = own_styles();
    list.retain(|s| s.name != name);
    write_styles(&list)
}

/// Gives text clips a look; with `place` also the style's height in the frame.
pub fn apply_style(p: &mut Project, ids: &[ClipId], style: &Style, place: bool) {
    let y = (f64::from(p.seq().height) * style.pos_y).round();
    each(p, ids, |c| {
        let Some(t) = c.text_mut() else { return };
        let (text, words, caption) = (std::mem::take(&mut t.text), std::mem::take(&mut t.words), t.caption);
        *t = Text { text, words, caption, ..style.text.clone() };
        if place {
            c.props.reset(Prop::PosY);
            c.props.set(Prop::PosY, Time::ZERO, y);
        }
    });
}
