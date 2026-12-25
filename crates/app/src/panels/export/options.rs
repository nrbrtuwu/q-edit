//! The settings at the right of the export page: the usual ones, and all of them after "More options".
use super::Plan;
use crate::App;
use crate::theme::{self, theme};
use crate::widgets::{self as w, Btn, NumberField, Section};
use egui::Ui;
use qedit_core::{Fps, Meta, Unit, clock};
use qedit_engine::export::{self as ex, Captions, Format, FrameRate, Goal, Range, Size};
use qedit_media::{AUDIO_KBPS, Effort, VideoCodec, encoders};

/// A box to choose from, with names made on the spot. What is set is always in it.
fn pick<T: PartialEq + Clone>(ui: &mut Ui, value: &mut T, mut items: Vec<(T, String)>, other: &str) {
    if !items.iter().any(|i| i.0 == *value) {
        items.push((value.clone(), other.into()));
    }
    let items: Vec<(T, &str)> = items.iter().map(|(v, n)| (v.clone(), n.as_str())).collect();
    w::combo(ui, value, &items);
}

pub(super) fn show(app: &mut App, ui: &mut Ui, now: &Plan, alone: bool) {
    let t = theme(ui);
    let e = &app.ui.export;
    let (mut s, mut more, mut range) = (e.settings.clone(), e.more, e.range);
    let (name, changed, ready) = (e.preset_name(), e.changed(), e.ready);
    let about = e.find(&e.preset).map(|p| p.about.clone()).unwrap_or_default();
    let project = app.ed.project().clone();
    let seq = project.seq();
    let (mut reset, mut save, mut choose) = (false, false, None);
    let captions = !qedit_core::subtitles::cues_of(seq).is_empty();
    w::body(ui, "export-options", |ui| {
        if alone {
            // no room for the list
            let own = &app.ui.export.own;
            let mut id = app.ui.export.preset.clone();
            let all = ex::presets().iter().chain(own).map(|p| (p.id.clone(), p.name.clone())).collect();
            w::row(ui, "Preset", |ui| pick(ui, &mut id, all, "Own settings"));
            choose = (id != app.ui.export.preset).then_some(id);
        }
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(&name).font(theme::bold(13.5)).color(t.text));
            if changed {
                w::badge(ui, "changed");
                w::right(ui, |ui| {
                    reset = Btn::new("Reset").quiet().small().help("Back to what the preset says.").show(ui).clicked();
                    save = Btn::new("Save").quiet().small().help("Makes a preset of your own.").show(ui).clicked();
                });
            }
        });
        w::note(ui, &about);
        ui.add_space(4.0);

        // without marks the marked part is everything
        let seq = app.ed.project().seq();
        if range == Range::Marked && seq.mark_in.is_none() && seq.mark_out.is_none() {
            range = Range::All;
        }
        w::row(ui, "Part", |ui| {
            w::segmented(ui, &mut range, &[(Range::All, "All"), (Range::Marked, "Marked"), (Range::Clips, "Selected")])
        });
        let part = format!("{} to {}, {} long", clock(now.from), clock(now.to), clock(now.to - now.from));
        w::row(ui, "", |ui| w::note(ui, &part));

        Section::new("File").show(ui, |ui| {
            w::row(ui, "Format", |ui| w::combo(ui, &mut s.format, Format::ALL));
            if s.format.video().len() > 1 && more {
                let here = |c: &&VideoCodec| !ready || encoders().iter().any(|e| e.codec == **c);
                let codecs = s.format.video().iter().filter(here).map(|c| (*c, c.name().to_owned())).collect();
                w::row(ui, "Codec", |ui| pick(ui, &mut s.codec, codecs, "Another"));
            }
        });
        if !s.format.sound_only() {
            Section::new("Picture").show(ui, |ui| picture(ui, &mut s, seq, now, more, ready));
        }
        if captions && s.format != Format::Mp3 {
            Section::new("Captions").show(ui, |ui| {
                w::Row::new("Show them")
                    .help("An .srt file has the same name as the video. YouTube and players can load it.")
                    .show(ui, |ui| w::combo(ui, &mut s.captions, Captions::ALL));
            });
        }
        if !s.format.audio().is_empty() {
            let mut on = s.sound || s.format.sound_only();
            let before = on;
            let title = Section::new("Sound");
            let title = if s.format.sound_only() { title } else { title.switch(&mut on) };
            title.show(ui, |ui| sound(ui, &mut s, more));
            if on != before {
                s.sound = on;
            }
        }
        if more {
            Section::new("In the file").show(ui, |ui| {
                w::Row::new("Title").help("Players show it instead of the file's name.").show(ui, |ui| {
                    w::text_field(ui, &mut s.title, "None");
                });
                if !seq.markers.is_empty() {
                    w::row(ui, "", |ui| w::check(ui, &mut s.chapters, "Markers become chapters"));
                }
                if matches!(s.format, Format::Mp4 | Format::Mov | Format::Mkv) {
                    w::Row::new("Timecode")
                        .help("Of the first picture, for other editing programs, like 01:00:00:00.")
                        .show(ui, |ui| w::text_field(ui, &mut s.timecode, "None"));
                }
            });
        }
        ui.add_space(6.0);
        let text = if more { "Fewer options" } else { "More options" };
        if Btn::new(text).quiet().small().show(ui).clicked() {
            more = !more;
        }
    });
    s.fix();
    if ready {
        s.use_what_is_here(encoders());
    }
    let e = &mut app.ui.export;
    if e.settings.format != s.format && matches!(s.format, Format::Gif | Format::Webp) {
        let usual = ex::Settings::for_format(s.format);
        (s.size, s.fps) = (usual.size, usual.fps);
    }
    (e.settings, e.more, e.range) = (s, more, range);
    if let Some(id) = choose {
        e.choose(&id);
    }
    if reset {
        let id = e.preset.clone();
        e.choose(&id);
    }
    if save {
        app.run("export-preset");
    }
}

const SHAPES: &[(Option<(u32, u32)>, &str)] = &[
    (None, "As the frame"),
    (Some((16, 9)), "16:9 wide"),
    (Some((9, 16)), "9:16 upright"),
    (Some((1, 1)), "1:1 square"),
    (Some((4, 5)), "4:5 portrait"),
    (Some((4, 3)), "4:3"),
    (Some((21, 9)), "21:9 cinema"),
];

fn picture(ui: &mut Ui, s: &mut ex::Settings, seq: &qedit_core::Sequence, now: &Plan, more: bool, ready: bool) {
    w::Row::new("Shape").help("What is wider or higher is cut off. Move the frame in the picture.").show(ui, |ui| {
        w::combo(ui, &mut s.shape, SHAPES);
    });
    let same = ex::Settings { size: Size::Same, ..s.clone() }.frame(seq, now.to - now.from);
    let mut sizes = vec![(Size::Same, format!("{} x {}", same.width, same.height))];
    let short = same.width.min(same.height);
    for (n, name) in [(2160, "4K"), (1440, "1440p"), (1080, "1080p"), (720, "720p"), (540, "540p"), (480, "480p"), (360, "360p")] {
        if n != short {
            let f = ex::Settings { size: Size::Short(n), ..s.clone() }.frame(seq, now.to - now.from);
            sizes.push((Size::Short(n), format!("{name}, {} x {}", f.width, f.height)));
        }
    }
    if s.size == Size::Short(short) {
        sizes[0].0 = s.size; // the same thing
    }
    w::row(ui, "Size", |ui| pick(ui, &mut s.size, sizes, &format!("{} x {}", now.frame.width, now.frame.height)));
    let mut rates = vec![(FrameRate::Same, format!("{} as the timeline", seq.fps.label()))];
    rates.extend([30, 60].map(|n| (FrameRate::AtMost(n), format!("Up to {n}"))));
    rates.extend(Fps::COMMON.iter().filter(|f| **f != seq.fps).map(|f| (FrameRate::Exactly(*f), f.label())));
    w::row(ui, "Frame rate", |ui| pick(ui, &mut s.fps, rates, &format!("{} fps", now.fps.label())));
    if s.format == Format::Webp {
        return quality(ui, s, "");
    }
    if s.format.video().is_empty() {
        if s.can_be_transparent() {
            w::row(ui, "", |ui| w::check(ui, &mut s.transparent, "Transparent background"));
        }
        return;
    }
    if s.codec.for_editing() {
        let names = s.codec.profiles();
        if !names.is_empty() {
            let names = names.iter().enumerate().map(|(i, n)| (i, n.to_string())).collect();
            w::Row::new("Variant").help("Later in the list: better and bigger.").show(ui, |ui| {
                pick(ui, &mut s.profile, names, "Best");
            });
        }
        if s.can_be_transparent() {
            w::row(ui, "", |ui| w::check(ui, &mut s.transparent, "Transparent background"));
        }
        return;
    }
    let mut kind = match s.goal {
        Goal::Quality(_) => 0,
        Goal::Megabytes(_) => 1,
        Goal::Kbps(_) => 2,
    };
    let before = kind;
    let kinds = [(0, "Quality"), (1, "File size"), (2, "Data rate")];
    let shown = if more || kind == 2 { &kinds[..] } else { &kinds[..2] };
    w::row(ui, "Aim for", |ui| w::segmented(ui, &mut kind, shown));
    if kind != before {
        s.goal = [Goal::Quality(70), Goal::Megabytes(25.0), Goal::Kbps(12_000)][kind];
    }
    let said = now.encoder.map(|e| match s.goal {
        Goal::Quality(q) => format!("{} {}", e.quality_value(q).0, e.quality_value(q).1),
        _ => String::new(),
    });
    quality(ui, s, said.as_deref().unwrap_or(""));
    if !more {
        return;
    }
    w::Row::new("Effort").help("More effort: slower, but smaller or better.").show(ui, |ui| {
        w::segmented(ui, &mut s.effort, &[(Effort::Fast, "Fast"), (Effort::Balanced, "Normal"), (Effort::Best, "Best")]);
    });
    w::Row::new("Encoder").help("Graphics cards are quicker, the processor makes smaller files.").show(ui, |ui| {
        if !ready {
            w::note(ui, "Looking for encoders");
            return;
        }
        let auto = now.encoder.filter(|_| s.encoder.is_empty()).map(|e| format!("Automatic ({})", e.runs_on()));
        let mut all = vec![(String::new(), auto.unwrap_or_else(|| "Automatic".into()))];
        let fit = encoders().iter().filter(|e| e.codec == s.codec);
        all.extend(fit.map(|e| (e.id.to_owned(), format!("{} ({})", e.runs_on(), e.id))));
        pick(ui, &mut s.encoder, all, "Another");
    });
    let m = Meta { decimals: 1, unit: Unit::Seconds, ..w::number(4.0, 0.1, 20.0) };
    w::Row::new("Key pictures").help("One every so often: less makes jumping quicker and the file bigger.").show(ui, |ui| {
        NumberField::new(&mut s.key_secs, &m).show(ui);
    });
}

fn quality(ui: &mut Ui, s: &mut ex::Settings, said: &str) {
    match &mut s.goal {
        Goal::Quality(q) => {
            let mut v = *q as f64;
            let own = if said.is_empty() { String::new() } else { format!(" For this encoder: {said}.") };
            let help = format!("70 looks good, 85 and more is hard to tell from the original.{own}");
            let m = Meta { decimals: 0, unit: Unit::Percent, ..w::number(70.0, 0.0, 100.0) };
            w::Row::new("Quality").help(&help).show(ui, |ui| {
                w::slider(ui, &mut v, &m);
            });
            *q = v.round() as u32;
        }
        Goal::Megabytes(mb) => {
            let m = Meta { decimals: 1, ..w::number(25.0, 0.1, 100_000.0) };
            w::Row::new("At most").help("In MB. The picture gets smaller if it would look bad otherwise.").show(ui, |ui| {
                NumberField::new(mb, &m).name("Megabytes").show(ui);
                w::note(ui, "MB");
            });
        }
        Goal::Kbps(k) => {
            let mut v = *k as f64 / 1000.0;
            let m = Meta { decimals: 1, ..w::number(12.0, 0.1, 400.0) };
            w::row(ui, "Data rate", |ui| {
                NumberField::new(&mut v, &m).name("Megabits a second").show(ui);
                w::note(ui, "Mbit/s");
            });
            *k = (v * 1000.0).round() as u32;
        }
    }
}

fn sound(ui: &mut Ui, s: &mut ex::Settings, more: bool) {
    let loud = [(None, "As it is mixed"), (Some(-14.0), "-14 LUFS, online"), (Some(-16.0), "-16 LUFS, speech"), (Some(-23.0), "-23 LUFS, television")];
    let loud = loud.map(|(v, n)| (v, n.to_owned())).to_vec();
    w::Row::new("Loudness").help("Makes the whole video as loud as others there.").show(ui, |ui| {
        pick(ui, &mut s.loudness, loud, "Another");
    });
    let lossless = s.audio().is_some_and(|c| c.lossless());
    if more && s.format.audio().len() > 1 {
        let mut codec = s.audio().unwrap_or(s.format.audio()[0]);
        let all = s.format.audio().iter().map(|c| (*c, c.name().to_owned())).collect();
        w::row(ui, "Codec", |ui| pick(ui, &mut codec, all, "Another"));
        if Some(codec) != s.audio() {
            s.sound_codec = Some(codec);
        }
    }
    if !lossless && (more || s.format.sound_only()) {
        let all = AUDIO_KBPS.map(|k| (k, format!("{k} kbit/s"))).to_vec();
        w::row(ui, "Data rate", |ui| pick(ui, &mut s.sound_kbps, all, "Another"));
    }
}
