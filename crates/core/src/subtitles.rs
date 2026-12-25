//! Subtitle files: .srt and .vtt in whatever encoding they come, and plain text.
use crate::{Sequence, Source, Time, paths};
use anyhow::{Context, Result, bail};
use std::fs;
use std::path::Path;

/// One subtitle.
#[derive(Clone, Debug, PartialEq)]
pub struct Cue {
    pub start: Time,
    pub end: Time,
    pub text: String,
}

/// Windows-1250, bytes 0x80..=0xFF.
const CP1250: &str = "€\u{81}‚\u{83}„…†‡\u{88}‰Š‹ŚŤŽŹ\u{90}‘’“”•–—\u{98}™š›śťžź\u{a0}ˇ˘Ł¤Ą¦§¨©Ş«¬\u{ad}®Ż°±˛ł´µ¶·¸ąş»Ľ˝ľż\
    ŔÁÂĂÄĹĆÇČÉĘËĚÍÎĎĐŃŇÓÔŐÖ×ŘŮÚŰÜÝŢßŕáâăäĺćçčéęëěíîďđńňóôőö÷řůúűüýţ˙";
/// Windows-1252 differs from Latin-1 only in 0x80..=0x9F.
const CP1252: &str = "€\u{81}‚ƒ„…†‡ˆ‰Š‹Œ\u{8d}Ž\u{8f}\u{90}‘’“”•–—˜™š›œ\u{9d}žŸ";

/// Text of a file: UTF-8 or UTF-16 (with or without mark), else the Central European or the Western
/// Windows code page, whichever the letters look like.
pub fn decode(bytes: &[u8]) -> String {
    let utf16 = |b: &[u8], big: bool| {
        let unit = |c: &[u8; 2]| {
            let c = *c;
            if big { u16::from_be_bytes(c) } else { u16::from_le_bytes(c) }
        };
        String::from_utf16_lossy(&b.as_chunks::<2>().0.iter().map(unit).collect::<Vec<_>>())
    };
    match bytes {
        [0xef, 0xbb, 0xbf, rest @ ..] => return String::from_utf8_lossy(rest).into_owned(),
        [0xff, 0xfe, rest @ ..] => return utf16(rest, false),
        [0xfe, 0xff, rest @ ..] => return utf16(rest, true),
        _ => {}
    }
    // subtitle files are mostly digits and punctuation, so UTF-16 has a zero in every other byte
    let zeros = |from: usize| bytes.iter().skip(from).step_by(2).filter(|&&b| b == 0).count();
    let half = bytes.len() / 2;
    if half > 4 && zeros(1) > half / 2 {
        return utf16(bytes, false);
    }
    if half > 4 && zeros(0) > half / 2 {
        return utf16(bytes, true);
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    let count = |set: &[u8]| bytes.iter().filter(|b| set.contains(b)).count();
    // ő ű ř ś ź ł ą ě č against à ã å ê
    let central = count(&[0xf5, 0xfb, 0xf8, 0x9c, 0x9f, 0xb3, 0xb9, 0xec, 0xe8]);
    let western = count(&[0xe0, 0xe3, 0xe5, 0xea]);
    let central = central > western;
    let table: Vec<char> = if central { CP1250 } else { CP1252 }.chars().collect();
    bytes
        .iter()
        .map(|&b| match b.checked_sub(0x80) {
            Some(i) => table.get(usize::from(i)).copied().unwrap_or(char::from(b)),
            None => char::from(b),
        })
        .collect()
}

/// "01:02:03,450" or "02:03.450" (VTT), possibly followed by position settings.
fn stamp(s: &str) -> Option<Time> {
    let s = s.split_whitespace().next()?.replace(',', ".");
    let parts: Vec<&str> = s.split(':').collect();
    if !(2..=3).contains(&parts.len()) {
        return None;
    }
    let mut t = 0.0;
    for p in parts {
        let v: f64 = p.parse().ok().filter(|v: &f64| v.is_finite() && *v >= 0.0)?;
        t = t * 60.0 + v;
    }
    (t < 1e7).then(|| Time::from_secs(t))
}

fn timing(line: &str) -> Option<(Time, Time)> {
    let (a, b) = line.split_once("-->")?;
    Some((stamp(a)?, stamp(b)?))
}

/// Without <i>, {\an8} and the like, and with &amp; and friends spelled out.
fn plain(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(c) = rest.chars().next() {
        let close = match c {
            '<' if rest[1..].starts_with(|n: char| n.is_ascii_alphanumeric() || n == '/') => Some('>'),
            '{' if rest[1..].starts_with('\\') => Some('}'),
            _ => None,
        };
        if let Some(end) = close.and_then(|c| rest.find(c)) {
            rest = &rest[end + 1..];
            continue;
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    let out = out.replace("&lt;", "<").replace("&gt;", ">").replace("&nbsp;", " ");
    out.replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&").trim().to_string()
}

/// The subtitles of an .srt or .vtt file's contents, in time order. Broken entries are skipped.
pub fn parse_subtitles(bytes: &[u8]) -> Vec<Cue> {
    let text = decode(bytes).replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = text.lines().collect();
    let mut out = vec![];
    for (i, line) in lines.iter().enumerate() {
        let Some((start, end)) = timing(line) else { continue };
        let mut body = vec![];
        for (j, l) in lines.iter().enumerate().skip(i + 1) {
            if l.trim().is_empty() || timing(l).is_some() {
                break;
            }
            // the next entry's number, when the blank line is missing
            if l.trim().parse::<u32>().is_ok() && lines.get(j + 1).is_some_and(|n| timing(n).is_some()) {
                break;
            }
            body.push(plain(l));
        }
        body.retain(|l| !l.is_empty());
        if end > start && !body.is_empty() {
            out.push(Cue { start, end, text: body.join("\n") });
        }
    }
    out.sort_by_key(|c| c.start);
    out
}

/// Reads a subtitle file.
pub fn read(path: &Path) -> Result<Vec<Cue>> {
    let bytes = fs::read(path).with_context(|| format!("Could not read {}", path.display()))?;
    let cues = parse_subtitles(&bytes);
    if cues.is_empty() {
        bail!("No subtitles found in {}. q-edit reads .srt and .vtt files.", path.display());
    }
    Ok(cues)
}

fn written(t: Time, comma: char) -> String {
    let ms = (t.secs().max(0.0) * 1000.0).round() as u64;
    format!("{:02}:{:02}:{:02}{comma}{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

/// A blank line would end the entry.
fn block(text: &str) -> String {
    text.lines().filter(|l| !l.trim().is_empty()).collect::<Vec<_>>().join("\n")
}

pub fn to_srt(cues: &[Cue]) -> String {
    let entry = |(i, c): (usize, &Cue)| {
        format!("{}\n{} --> {}\n{}\n", i + 1, written(c.start, ','), written(c.end, ','), block(&c.text))
    };
    cues.iter().enumerate().map(entry).collect::<Vec<_>>().join("\n")
}

pub fn to_vtt(cues: &[Cue]) -> String {
    let entry = |c: &Cue| {
        let text = block(&c.text).replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        format!("\n{} --> {}\n{text}\n", written(c.start, '.'), written(c.end, '.'))
    };
    format!("WEBVTT\n{}", cues.iter().map(entry).collect::<String>())
}

/// Only the words, one subtitle per line.
pub fn to_text(cues: &[Cue]) -> String {
    cues.iter().map(|c| c.text.split_whitespace().collect::<Vec<_>>().join(" ") + "\n").collect()
}

/// Writes .vtt, .txt or (anything else) .srt, going by the file's ending.
pub fn write(path: &Path, cues: &[Cue]) -> Result<()> {
    let ext = path.extension().unwrap_or_default().to_ascii_lowercase();
    let data = match ext.to_str() {
        Some("vtt") => to_vtt(cues),
        Some("txt") => to_text(cues),
        _ => to_srt(cues),
    };
    paths::write_file(path, data.as_bytes()).with_context(|| format!("Could not write {}", path.display()))
}

/// The captions on the shown video tracks of a sequence, in time order.
pub fn cues_of(seq: &Sequence) -> Vec<Cue> {
    let shown = seq.video.iter().filter(|t| t.on).flat_map(|t| &t.clips).filter(|c| c.on);
    let mut out: Vec<Cue> = shown
        .filter_map(|c| match &c.source {
            Source::Text(t) if t.caption && !t.text.trim().is_empty() => {
                Some(Cue { start: c.start, end: c.end(), text: t.text.trim().to_string() })
            }
            _ => None,
        })
        .collect();
    out.sort_by_key(|c| c.start);
    out
}
