use super::*;
use qedit_core::{Align, Color, Word};

const FRAME: (u32, u32) = (1920, 1080);

fn text(s: &str) -> Text {
    Text { text: s.into(), ..Text::default() }
}

fn secs(s: f64) -> Time {
    Time::from_secs(s)
}

fn draw(e: &TextEngine, t: &Text, at: f64) -> Arc<TextPicture> {
    e.picture(t, secs(at), (Time::ZERO, secs(4.0)), FRAME, 1.0)
}

/// Pixels of exactly this opaque colour.
fn count(p: &TextPicture, c: Color) -> usize {
    p.rgba.as_chunks::<4>().0.iter().filter(|px| **px == [c.r, c.g, c.b, 255]).count()
}

fn inked(p: &TextPicture) -> usize {
    p.rgba.as_chunks::<4>().0.iter().filter(|px| px[3] > 0).count()
}

#[test]
fn sizes_match_the_old_versions() {
    let e = TextEngine::new();
    // caption_font(): a line is round(8.5 % of 1080) = 92 px; libass and PIL take the em as that
    // times unitsPerEm / (usWinAscent + usWinDescent)
    let data = std::fs::read("../../assets/fonts/Montserrat-SemiBold.ttf").unwrap();
    let face = rustybuzz::Face::from_slice(&data, 0).unwrap();
    let os2 = face.raw_face().table(rustybuzz::ttf_parser::Tag::from_bytes(b"OS/2")).unwrap();
    let height: f64 = [74, 76].iter().map(|&at| u16::from_be_bytes([os2[at], os2[at + 1]]) as f64).sum();
    let mut buffer = rustybuzz::UnicodeBuffer::new();
    buffer.push_str("Hello world");
    let shaped = rustybuzz::shape(&face, &[], buffer);
    let units: i32 = shaped.glyph_positions().iter().map(|p| p.x_advance).sum();
    let (w, h) = e.measure(&text("Hello world"), FRAME);
    assert_eq!(h, 92.0);
    assert!((w - units as f64 * 92.0 / height).abs() < 92.0 * 0.05, "{w}");
    // two lines, portrait frame: the short side counts
    assert_eq!(e.measure(&text("a\nb"), (1080, 1920)).1, 184.0);
    let p = draw(&e, &text("Hello world"), 0.0);
    assert_eq!(p.size, (w, h));
    let half = e.picture(&text("Hello world"), Time::ZERO, (Time::ZERO, secs(4.0)), FRAME, 0.5);
    assert!((half.size.1 - 46.0).abs() < 0.5);
}

#[test]
fn pictures_are_kept() {
    let e = TextEngine::new();
    let t = Text { highlight: true, ..text("one two") };
    let a = draw(&e, &t, 0.1);
    assert!(Arc::ptr_eq(&a, &draw(&e, &t, 1.9)), "same word, same picture");
    assert!(!Arc::ptr_eq(&a, &draw(&e, &t, 2.1)), "next word");
    let again = e.picture(&t, secs(0.1), (Time::ZERO, secs(4.0)), FRAME, 1.004);
    assert!(Arc::ptr_eq(&a, &again), "a tiny change of scale keeps the picture");
}

#[test]
fn the_spoken_word_is_highlighted() {
    let e = TextEngine::new();
    let word = |a: f64, b: f64, s: &str| Word { start: secs(a), end: secs(b), text: s.into() };
    let mut t = Text {
        highlight: true,
        words: vec![word(1.0, 2.0, "big"), word(3.0, 3.5, "cat")],
        ..text("big cat")
    };
    let yellow = t.highlight_color;
    assert_eq!(count(&draw(&e, &t, 0.5), yellow), 0);
    let first = draw(&e, &t, 1.5);
    let second = draw(&e, &t, 3.1);
    let middle = |p: &TextPicture| {
        let xs: Vec<usize> = p
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .filter(|(_, px)| **px == [yellow.r, yellow.g, yellow.b, 255])
            .map(|(i, _)| i % p.width as usize)
            .collect();
        xs.iter().sum::<usize>() / xs.len()
    };
    assert!(middle(&first) < middle(&second));
    t.highlight_box = true;
    assert!(count(&draw(&e, &t, 1.5), yellow) > count(&first, yellow));
}

#[test]
fn words_and_letters_appear_in_time() {
    let e = TextEngine::new();
    for anim in [TextAnim::WordByWord, TextAnim::Typewriter] {
        let t = Text { anim_in: anim, ..text("one two three") };
        let n: Vec<usize> = [0.01, 0.3, 3.0].iter().map(|&at| inked(&draw(&e, &t, at))).collect();
        assert!(n[0] < n[1] && n[1] < n[2], "{anim:?} {n:?}");
        let out = Text { anim_out: anim, ..text("one two three") };
        assert!(inked(&draw(&e, &out, 3.99)) < inked(&draw(&e, &out, 1.0)), "{anim:?} out");
    }
}

#[test]
fn letters_and_words_appear_faster() {
    let e = TextEngine::new();
    for anim in [TextAnim::WordByWord, TextAnim::Typewriter] {
        let with = |v: f64| {
            let t = Text { anim_in: anim, in_speed: v, ..text("one two three") };
            [0.16, 0.4, 3.9].map(|at| inked(&draw(&e, &t, at)))
        };
        let (slow, usual, fast) = (with(25.0), with(100.0), with(400.0));
        assert!(slow[1] < usual[1] && usual[0] < fast[0], "{anim:?} {slow:?} {usual:?} {fast:?}");
        assert!(slow[2] == usual[2] && usual[2] == fast[2], "all of it is there in the end");
    }
}

#[test]
fn awkward_text() {
    let e = TextEngine::new();
    for empty in ["", "\n\n", "   "] {
        let p = draw(&e, &text(empty), 0.0);
        assert_eq!(inked(&p), 0, "{empty:?}");
        assert_eq!(p.rgba.len(), (p.width * p.height * 4) as usize);
    }
    for s in [
        "árvíztűrő tükörfúrógép ŐŰ",
        "مرحبا بالعالم 123",
        "שלום world",
        "日本語のテキスト",
        "e\u{301}\u{323}",
        "\u{10ffff}",
    ] {
        let p = draw(&e, &Text { upper: true, underline: true, align: Align::Right, ..text(s) }, 0.0);
        assert!(inked(&p) > 100, "{s}");
    }
    let long = draw(&e, &text(&"long ".repeat(2000)), 0.0);
    assert!(long.width <= 8192);
    let wrapped = e.measure(&Text { wrap: 80.0, ..text(&"long words ".repeat(20)) }, FRAME);
    assert!(wrapped.0 <= 1920.0 * 0.8 && wrapped.1 > 92.0 * 2.0, "{wrapped:?}");
    // a font that isn't there falls back to the default one
    let gone = Text { font: "No Such Font".into(), ..text("abc") };
    assert_eq!(e.measure(&gone, FRAME), e.measure(&text("abc"), FRAME));
}

#[test]
fn colour_emoji_and_looks() {
    let e = TextEngine::new();
    if e.fonts().iter().any(|f| f.name == "Segoe UI Emoji") {
        let p = draw(&e, &Text { outline: 0.0, ..text("\u{1f600}\u{2764}\u{fe0f}") }, 0.0);
        let coloured =
            p.rgba.as_chunks::<4>().0.iter().filter(|px| px[3] == 255 && px[0] > 150 && px[2] < 100).count();
        assert!(coloured > 200, "{coloured}");
    }
    let plain = draw(&e, &Text { outline: 0.0, ..text("Look") }, 0.0);
    let rich = draw(&e, &Text { shadow: 8.0, box_opacity: 60.0, ..text("Look") }, 0.0);
    assert!(inked(&rich) > inked(&plain) * 2);
}

#[test]
fn font_list() {
    let e = TextEngine::new();
    let fonts = e.fonts();
    let mine = fonts.iter().find(|f| f.name == "Montserrat SemiBold").expect("bundled");
    assert_eq!((mine.weight, mine.italic, mine.sample.as_str()), (600, false, "AaBbCc"));
    assert_eq!(fonts.iter().filter(|f| f.name == "Montserrat SemiBold").count(), 1);
    assert!(fonts.windows(2).all(|w| w[0].family.to_lowercase() <= w[1].family.to_lowercase()));
    assert!(inked(&e.sample(&mine.name, &mine.sample, 24.0)) > 50);
}

#[test]
fn the_cursor_has_a_place_for_every_letter() {
    let e = TextEngine::new();
    let text = Text { text: "Hi you\n\nab ".into(), ..Text::default() };
    let (at, h) = e.carets(&text, (1920, 1080));
    assert_eq!(at.len(), text.text.chars().count() + 1);
    assert!(at[..6].windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 == w[1].1));
    let (w, _) = e.measure(&text, (1920, 1080));
    assert!((at[0].0 + w / 2.0).abs() < h * 0.1 && (at[6].0 - w / 2.0).abs() < h * 0.1, "{at:?}");
    assert!(at[7].0.abs() < 1.0 && at[7].1 > at[6].1 && at[8].1 > at[7].1, "the empty line, then the last");
    assert!(at[11].0 > at[10].0, "a space at the end counts");
}
