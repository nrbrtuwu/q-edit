//! Tools for sound: match loudness, normalise, cut pauses, clean voice, beat markers, split at markers, fades.
use crate::App;
use crate::Cmd;
use crate::icons::Icon;
use crate::overlay::{Dialog, buttons};
use crate::theme::theme;
use crate::widgets as w;
use egui::{Rect, Sense, Ui, pos2, vec2};
use parking_lot::Mutex;
use qedit_core::{Clip, ClipId, Param, Project, Prop, Time, edit};
use qedit_media::loudness::{auto_gain, measure};
use qedit_media::silence::{
    LEVELS_PER_SEC, PauseOptions, beats, levels, on_frames, quiet_parts, suggested_threshold,
};
use qedit_media::{PcmKey, PcmStore, Sound};
use std::borrow::Cow;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, LazyLock};

/// The sound of a clip as it is heard, and where the clip starts in it.
#[derive(Clone)]
struct Heard {
    id: ClipId,
    start: Time,
    dur: Time,
    from: Time,
    sound: Arc<dyn Sound>,
}

/// Where a clip's first sample lies in its decoded (re-timed, perhaps reversed) sound.
fn sound_start(clip: &Clip, file: Time) -> Time {
    let s = clip.source_time(clip.start);
    let s = if clip.reversed { file - s } else { s };
    s.scale(1.0 / clip.speed)
}

/// The selected clips that have sound (a selected picture counts through its linked sound).
fn selected(p: &Project, ids: &[ClipId]) -> Vec<(Clip, PcmKey, Time)> {
    let links: Vec<_> = ids.iter().filter_map(|&id| p.seq().clip(id)?.link).collect();
    let picked = |c: &Clip| ids.contains(&c.id) || c.link.is_some_and(|l| links.contains(&l));
    let audio = p.seq().audio.iter().filter(|t| !t.lock).flat_map(|t| &t.clips);
    audio
        .filter(|c| picked(c))
        .filter_map(|c| {
            let media = p.media_of(c).filter(|m| !m.offline)?;
            Some((c.clone(), PcmKey::of(media, c)?, media.info.dur))
        })
        .collect()
}

fn heard(app: &App) -> Vec<Heard> {
    let list = selected(app.ed.project(), app.sel.clips.as_slice());
    if list.is_empty() {
        return vec![];
    }
    // kept for the whole run: dropping a store stops its decoding
    static STORE: LazyLock<PcmStore> = LazyLock::new(PcmStore::new);
    list.into_iter()
        .map(|(c, key, file)| Heard {
            id: c.id,
            start: c.start,
            dur: c.dur,
            from: sound_start(&c, file),
            sound: STORE.get(&key),
        })
        .collect()
}

fn has_sound(app: &App) -> bool {
    app.start.is_none() && !selected(app.ed.project(), app.sel.clips.as_slice()).is_empty()
}

/// Sets the volume of the selected clips so that they reach a loudness, or their peaks -1 dB.
fn volume(app: &mut App, peaks: bool) {
    let list = heard(app);
    let target = app.settings.sound.loudness;
    let name = if peaks { "Normalise peaks" } else { "Match loudness" };
    app.jobs.start(
        name,
        move |job| {
            let stop = AtomicBool::new(false);
            let mut out = vec![];
            for (i, h) in list.iter().enumerate() {
                if job.cancelled() {
                    break;
                }
                let l = measure(h.sound.as_ref(), h.from, h.from + h.dur, &stop)?;
                let gain = if peaks {
                    l.true_peak
                        .is_finite()
                        .then(|| ((-1.0 - l.true_peak).clamp(-60.0, 24.0) * 10.0).round() / 10.0)
                } else {
                    auto_gain(&l, target)
                };
                out.push((h.id, gain));
                job.progress((i + 1) as f32 / list.len() as f32);
            }
            Ok(out)
        },
        move |app, result| match result {
            Ok(out) => {
                let quiet = out.iter().filter(|o| o.1.is_none()).count();
                app.ed.edit(name, |p| {
                    for (id, gain) in out {
                        if let (Some(c), Some(g)) = (p.seq_mut().clip_mut(id), gain) {
                            *c.props.param_mut(Prop::Gain) = Param::new(g);
                            c.props.tidy(Prop::Gain);
                        }
                    }
                });
                if quiet > 0 {
                    app.toasts.warn(format!(
                        "{quiet} of the clips are too quiet to measure and were left as they are."
                    ));
                }
            }
            Err(e) => app.toasts.error(format!("The sound couldn't be measured. {e}")),
        },
    );
}

/// Cuts the given stretches (timeline time, in order) out of the clips `ids` and everything linked to them,
/// closing the gaps.
pub fn cut_pauses(p: &mut Project, id: ClipId, ranges: &[(Time, Time)]) {
    let Some(link) = p.seq().clip(id).map(|c| c.link) else { return };
    let ids: Vec<ClipId> = p
        .seq()
        .clips()
        .filter(|(_, c)| c.id == id || (link.is_some() && c.link == link))
        .map(|(_, c)| c.id)
        .collect();
    for &(a, b) in ranges.iter().rev() {
        edit::split(p, b, Some(&ids));
        let mut gone = edit::split(p, a, Some(&ids));
        let whole = ids.iter().filter(|&&i| p.seq().clip(i).is_some_and(|c| c.start >= a && c.end() <= b));
        gone.extend(whole);
        edit::delete(p, &gone, true);
    }
}

/// Filled by the thread that reads the sound.
type Read = Arc<Mutex<Option<Result<Vec<u8>, String>>>>;

/// The dialog of "Cut pauses": the waveform with what would go, and the settings.
pub struct Pauses {
    clip: ClipId,
    start: Time,
    /// Loudness of the clip, 100 a second; None while it is read.
    levels: Read,
    options: PauseOptions,
    suggested: bool,
}

impl Pauses {
    fn open(app: &mut App) {
        let Some(h) = heard(app).into_iter().next() else { return };
        let out = Arc::new(Mutex::new(None));
        let into = out.clone();
        let (from, to, sound) = (h.from, h.from + h.dur, h.sound);
        app.jobs.quietly(
            move |_| {
                let read = levels(sound.as_ref(), from, to, &AtomicBool::new(false));
                *into.lock() = Some(read.map_err(|e| e.to_string()));
                Ok(())
            },
            |app, _| app.ctx.request_repaint(),
        );
        app.open(Pauses {
            clip: h.id,
            start: h.start,
            levels: out,
            options: Default::default(),
            suggested: false,
        });
    }

    /// The stretches to cut, on whole frames of the timeline.
    fn ranges(&self, app: &App, levels: &[u8]) -> Vec<(Time, Time)> {
        let parts: Vec<_> = quiet_parts(levels, &self.options)
            .into_iter()
            .map(|(a, b)| (self.start + a, self.start + b))
            .collect();
        on_frames(&parts, app.fps())
    }
}

impl Dialog for Pauses {
    fn title(&self) -> Cow<'static, str> {
        "Cut pauses".into()
    }
    fn width(&self) -> f32 {
        620.0
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        let t = theme(ui);
        let read = self.levels.lock().clone();
        let levels = match read {
            Some(Ok(l)) => l,
            other => {
                match other {
                    Some(Err(e)) => w::note(ui, &format!("The sound couldn't be read. {e}")),
                    _ => w::note(ui, "Reading the sound…"),
                };
                return buttons(ui, "", false, &["Cancel"]).is_none();
            }
        };
        if !std::mem::replace(&mut self.suggested, true)
            && let Some(db) = suggested_threshold(&levels)
        {
            self.options.quieter_than = db;
        }
        let ranges = self.ranges(app, &levels);

        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 96.0), Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, 4.0, t.input);
        let secs = levels.len().max(1) as f64 / f64::from(LEVELS_PER_SEC);
        let x = |time: Time| rect.left() + ((time - self.start).secs() / secs) as f32 * rect.width();
        for &(a, b) in &ranges {
            let r = Rect::from_min_max(pos2(x(a), rect.top()), pos2(x(b), rect.bottom())).intersect(rect);
            p.rect_filled(r, 0.0, t.error.gamma_multiply(0.3));
        }
        let columns = rect.width() as usize;
        for i in 0..columns {
            let at = |i: usize| i * levels.len() / columns.max(1);
            let top = levels[at(i).min(levels.len())..at(i + 1).min(levels.len())]
                .iter()
                .max()
                .copied()
                .unwrap_or(0);
            let h = (f32::from(top) / 255.0).sqrt() * (rect.height() / 2.0 - 2.0);
            let px = rect.left() + i as f32 + 0.5;
            p.vline(
                px,
                rect.center().y - h.max(0.5)..=rect.center().y + h.max(0.5),
                egui::Stroke::new(1.0, t.dim),
            );
        }
        ui.add_space(6.0);
        let o = &mut self.options;
        for (name, value, min, max, step, decimals) in [
            ("Quieter than (dB)", &mut o.quieter_than, -48.0, -6.0, 1.0, 0),
            ("Longer than (seconds)", &mut o.longer_than, 0.1, 5.0, 0.05, 2),
            ("Margin (seconds)", &mut o.keep, 0.0, 1.0, 0.01, 2),
        ] {
            let meta = qedit_core::Meta { step, decimals, ..w::number(*value, min, max) };
            w::row(ui, name, |ui| w::slider(ui, value, &meta));
        }
        let saved: f64 = ranges.iter().map(|r| (r.1 - r.0).secs()).sum();
        let found = match ranges.len() {
            0 => "No pauses found. Raise the level or shorten the shortest pause.".to_owned(),
            1 => format!("1 pause, {saved:.1} seconds saved"),
            n => format!("{n} pauses, {saved:.1} seconds saved"),
        };
        w::note(ui, &found);
        match buttons(ui, "Cut", !ranges.is_empty(), &["Cancel"]) {
            Some(0) => {
                let id = self.clip;
                app.ed.edit("Cut pauses", |p| cut_pauses(p, id, &ranges));
                false
            }
            r => r.is_none(),
        }
    }
}

fn beat_markers(app: &mut App, every: usize) {
    let Some(h) = heard(app).into_iter().next() else { return };
    app.jobs.start(
        "Finding beats",
        move |_| {
            let found = beats(h.sound.as_ref(), &AtomicBool::new(false))?;
            let inside = found.into_iter().filter(|&t| t >= h.from && t < h.from + h.dur);
            Ok(inside.step_by(every).map(|t| h.start + (t - h.from)).collect::<Vec<_>>())
        },
        |app, result| match result {
            Ok(times) if times.is_empty() => {
                app.toasts.warn("No beat found. It works best on music of a few seconds or more.")
            }
            Ok(times) => {
                let fps = app.fps();
                app.ed.edit("Add beat markers", |p| {
                    for &t in &times {
                        edit::add_marker(p, fps.floor(t), "Beat");
                    }
                });
                app.toasts.good(format!("{} beat markers added", times.len()));
            }
            Err(e) => app.toasts.error(format!("The beats couldn't be found. {e}")),
        },
    );
}

/// Cuts the selected clips (all of unlocked tracks if none is selected) at every marker.
pub fn split_at_markers(p: &mut Project, ids: &[ClipId]) {
    let mut ids = ids.to_vec();
    let times: Vec<Time> = p.seq().markers.iter().map(|m| m.t).collect();
    for t in times {
        let only = (!ids.is_empty()).then_some(ids.as_slice());
        let made = edit::split(p, t, only);
        if !ids.is_empty() {
            ids.extend(made);
        }
    }
}

fn fade(app: &mut App, secs: f64) {
    let ids: Vec<ClipId> =
        selected(app.ed.project(), app.sel.clips.as_slice()).iter().map(|c| c.0.id).collect();
    let fps = app.fps();
    app.ed.edit(if secs > 0.0 { "Fade in and out" } else { "Remove fades" }, |p| {
        for id in ids {
            if let Some(c) = p.seq_mut().clip_mut(id) {
                let d = fps.floor(Time::from_secs(secs).min(c.dur.scale(0.5)));
                (c.fade_in, c.fade_out) = (d, d);
            }
        }
    });
}

fn cleaned(app: &App) -> bool {
    let list = selected(app.ed.project(), app.sel.clips.as_slice());
    !list.is_empty() && list.iter().all(|c| c.0.clean_voice)
}

macro_rules! tool {
    ($id:literal, $name:literal, $help:literal, $menu:literal, $at:literal, $icon:ident, $run:expr) => {
        Cmd {
            id: $id,
            name: $name,
            help: $help,
            menu: $menu,
            at: $at,
            icon: Some(Icon::$icon),
            on: has_sound,
            run: $run,
            ..Cmd::NEW
        }
    };
}

pub const AUTO_VOLUME: Cmd = tool!(
    "match-loudness",
    "Match loudness",
    "Sets the volume of the selected clips to the loudness target.",
    "Clip/Sound",
    700,
    Loudness,
    |app| volume(app, false)
);
pub const NORMALISE: Cmd = tool!(
    "normalise-peaks",
    "Normalise peaks",
    "Raises or lowers the selected clips until their highest peak is at -1 dB.",
    "Clip/Sound",
    701,
    Waveform,
    |app| volume(app, true)
);
pub const PAUSES: Cmd = tool!(
    "cut-pauses",
    "Cut pauses…",
    "Finds the silent stretches of a clip and takes them out.",
    "Clip/Sound",
    702,
    Silence,
    Pauses::open
);
pub const CLEAN: Cmd = Cmd {
    checked: Some(cleaned),
    ..tool!(
        "clean-voice",
        "Clean voice",
        "Removes hiss and rumble from speech.",
        "Clip/Sound",
        703,
        CleanVoice,
        |app| {
            let (on, list) = (!cleaned(app), selected(app.ed.project(), app.sel.clips.as_slice()));
            app.ed.edit("Clean voice", |p| {
                for (c, ..) in list {
                    if let Some(c) = p.seq_mut().clip_mut(c.id) {
                        c.clean_voice = on;
                    }
                }
            });
        }
    )
};
pub const BEATS_1: Cmd = tool!(
    "beat-markers",
    "Every beat",
    "Puts a marker on every beat of the music.",
    "Mark/Beat markers",
    710,
    Music,
    |app| beat_markers(app, 1)
);
pub const BEATS_2: Cmd = tool!(
    "beat-markers-2",
    "Every 2nd beat",
    "Puts a marker on every second beat.",
    "Mark/Beat markers",
    711,
    Music,
    |app| beat_markers(app, 2)
);
pub const BEATS_4: Cmd = tool!(
    "beat-markers-4",
    "Every 4th beat",
    "Puts a marker on every fourth beat.",
    "Mark/Beat markers",
    712,
    Music,
    |app| beat_markers(app, 4)
);
pub const SPLIT_AT_MARKERS: Cmd = Cmd {
    id: "split-at-markers",
    name: "Split at markers",
    help: "Cuts the selected clips, or all of them, at every marker.",
    menu: "Clip",
    at: 130,
    icon: Some(Icon::Split),
    on: |app| app.start.is_none() && !app.ed.project().seq().markers.is_empty(),
    run: |app| {
        let ids = app.sel.clips.as_slice().to_vec();
        app.ed.edit("Split at markers", |p| split_at_markers(p, &ids));
    },
    ..Cmd::NEW
};
pub const FADE_NONE: Cmd = tool!(
    "sound-fade-none",
    "No fades",
    "Removes the fades of the selected sound.",
    "Clip/Sound fades",
    720,
    Reset,
    |app| fade(app, 0.0)
);
pub const FADE_SHORT: Cmd = tool!(
    "sound-fade-short",
    "Short (0.25 s)",
    "Fades the sound in and out, briefly.",
    "Clip/Sound fades",
    721,
    Curve,
    |app| fade(app, 0.25)
);
pub const FADE_MEDIUM: Cmd = tool!(
    "sound-fade-medium",
    "Medium (1 s)",
    "Fades the sound in and out over a second.",
    "Clip/Sound fades",
    722,
    Curve,
    |app| fade(app, 1.0)
);
pub const FADE_LONG: Cmd = tool!(
    "sound-fade-long",
    "Long (3 s)",
    "Fades the sound in and out over three seconds.",
    "Clip/Sound fades",
    723,
    Curve,
    |app| fade(app, 3.0)
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    fn s(t: f64) -> Time {
        Time::from_secs(t)
    }

    #[test]
    fn pauses_go_and_the_rest_closes_up() {
        let mut p = testing::sample();
        let c = p.seq().audio[0].clips[0].clone();
        let end = c.end();
        cut_pauses(&mut p, c.id, &[(c.start, c.start + s(1.0)), (c.start + s(2.0), c.start + s(3.0))]);
        let first = &p.seq().audio[0].clips[0];
        assert_eq!((first.start, first.dur, first.offset), (c.start, s(1.0), c.offset + s(1.0)));
        let second = &p.seq().audio[0].clips[1];
        assert_eq!((second.start, second.end()), (first.end(), end - s(2.0)));
    }

    #[test]
    fn splits_at_every_marker() {
        let mut p = testing::sample();
        let c = p.seq().audio[0].clips[0].clone();
        p.seq_mut().markers.clear();
        edit::add_marker(&mut p, c.start + s(1.0), "");
        edit::add_marker(&mut p, c.start + s(2.0), "");
        let before = p.seq().audio[0].clips.len();
        split_at_markers(&mut p, &[c.id]);
        assert_eq!(p.seq().audio[0].clips.len(), before + 2);
    }

    /// Speech, a second of silence, speech: recorded from a made-up microphone.
    struct Fake;
    impl qedit_audio::Input for Fake {
        fn start(&mut self, sink: qedit_audio::Sink) -> anyhow::Result<(u32, Box<dyn std::any::Any>)> {
            let sound = (0..144_000).map(|i| {
                let loud = if (48_000..96_000).contains(&i) { 0.0 } else { 0.1 };
                (i as f32 * 0.05).sin() * loud
            });
            sink.sound(sound.collect(), std::time::Instant::now());
            Ok((48_000, Box::new(())))
        }
    }

    #[test]
    fn loudness_and_pauses_work_on_real_sound() {
        let path = qedit_core::paths::user_dir().join(format!("test-{}.wav", std::process::id()));
        qedit_audio::Recorder::with(&mut Fake, &path).unwrap().stop().unwrap();
        let file = path.clone();
        let mut stage = testing::Stage::new(move |app| {
            let mut p = Project::new(1920, 1080, qedit_core::Fps::new(30, 1), 1, 1);
            let id = crate::dialogs::record::place(&mut p, &file, None, Time::ZERO, Time::ZERO).unwrap();
            app.set_project(p, None);
            app.sel.clips.only(id);
        });
        let wait = |stage: &mut testing::Stage, done: &dyn Fn(&mut App) -> bool| {
            for _ in 0..500 {
                stage.run();
                if done(stage.app()) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            panic!("never finished");
        };
        stage.app().run("match-loudness");
        wait(&mut stage, &|app| app.ed.project().seq().audio[0].clips[0].props.any(qedit_core::Group::Sound));
        stage.app().run("cut-pauses");
        for _ in 0..500 {
            stage.run();
            if stage.has("Cut") && !stage.has("Reading the sound…") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        stage.picture("pauses");
        stage.click("Cut");
        let clips = &stage.app().ed.project().seq().audio[0].clips;
        assert_eq!(clips.len(), 2);
        assert!((clips[1].end().secs() - 2.24).abs() < 0.1, "{}", clips[1].end().secs());
        let _ = std::fs::remove_file(path);
    }
}
