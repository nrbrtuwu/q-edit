//! The auto captions dialog: what to listen to, which model, how the captions look; then a job that writes them.
use crate::overlay::{self, Dialog};
use crate::panels::{Panel, titles};
use crate::theme::{self, theme};
use crate::widgets::{self as w, Btn};
use crate::{App, jobs::Job};
use anyhow::{Context as _, Result, bail};
use egui::Ui;
use qedit_audio::Mixer;
use qedit_core::captions::{self, Style};
use qedit_core::edit::linked;
use qedit_core::{Clip, ClipId, Project, Source, Time, TrackKind, Word, paths};
use qedit_media::whisper::{self, LANGUAGES, Model, Options, Progress};
use qedit_media::{PcmStore, RATE, Tools};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

/// What is listened to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum From {
    /// The selected clips.
    Clips,
    /// The part between the in and out marks.
    Marked,
    /// Everything that is heard on the timeline.
    #[default]
    Timeline,
}

/// How the dialog was last set.
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Choices {
    pub language: String,
    pub model: String,
    pub short: bool,
    pub style: String,
    pub highlight: bool,
    pub skip_music: bool,
}

impl Default for Choices {
    fn default() -> Choices {
        Choices {
            language: "auto".into(),
            model: "Accurate".into(),
            short: true,
            style: "Classic".into(),
            highlight: true,
            skip_music: true,
        }
    }
}

/// The model download, which goes on when the dialog is closed.
#[derive(Clone, Default)]
pub struct Download(Arc<Fetch>);

#[derive(Default)]
struct Fetch {
    running: AtomicBool,
    cancel: AtomicBool,
    done: AtomicU64,
}

/// The look new captions get.
pub(super) fn style(app: &App) -> Style {
    let c = &app.ui.captions.auto;
    let all = captions::styles();
    let mut s = all.iter().find(|s| s.name == c.style).unwrap_or(&all[0]).clone();
    s.text.highlight = c.highlight;
    s
}

pub(super) fn open(app: &mut App) {
    if Tools::get().is_none_or(|t| t.whisper.is_none()) {
        app.toasts.error("The speech recognizer is missing. Installing q-edit again brings it back.");
        return;
    }
    let from = if !clip_parts(app).is_empty() { From::Clips } else { From::Timeline };
    app.open(Create { from });
}

/// One thing to listen to: a clip's file range.
struct Part {
    clip: ClipId,
    source: whisper::Source,
}

/// The sound of the selected clips; of a linked pair the audio one.
fn clip_parts(app: &App) -> Vec<Part> {
    let p = app.ed.project();
    let seq = p.seq();
    let picked: Vec<ClipId> = app.sel.clips.iter().collect();
    let all = linked(seq, &picked);
    let heard = |c: &Clip| {
        p.media_of(c).is_some_and(|m| !m.offline && !m.info.audio.is_empty())
    };
    let kind = |id| seq.find(id).map(|x| x.0.kind);
    let mut parts = vec![];
    for id in &all {
        let Some(c) = seq.clip(*id).filter(|c| heard(c)) else { continue };
        let has_sound_clip = c.link.is_some()
            && all.iter().any(|&o| {
                kind(o) == Some(TrackKind::Audio) && seq.clip(o).is_some_and(|x| x.link == c.link)
            });
        if kind(*id) == Some(TrackKind::Video) && has_sound_clip {
            continue;
        }
        let (Source::Media { stream, .. }, Some(m)) = (&c.source, p.media_of(c)) else { continue };
        let (a, b) = (c.source_time(c.start), c.source_time(c.end()));
        let source = whisper::Source {
            path: m.path.clone(),
            stream: *stream,
            from: a.min(b).max(Time::ZERO),
            to: a.max(b),
        };
        parts.push(Part { clip: c.id, source });
    }
    parts
}

fn range(p: &Project, from: From) -> (Time, Time) {
    if from == From::Marked { p.seq().range() } else { (Time::ZERO, p.seq().end()) }
}

/// A file that is removed when done with.
struct TempWav(std::path::PathBuf);
impl Drop for TempWav {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Writes what the timeline sounds like between two times into a mono .wav file.
fn mix_down(mut project: Project, (from, to): (Time, Time), skip_music: bool, job: &Job) -> Result<TempWav> {
    if skip_music {
        for t in project.seq_mut().audio.iter_mut().filter(|t| t.duck) {
            t.on = false;
        }
    }
    let store = PcmStore::new();
    let mut mixer = Mixer::new(Arc::new(move |k| store.get(k)));
    let sequence = project.seq().id;
    mixer.set(Arc::new(project), sequence);
    let (first, last) = (from.samples(RATE), to.samples(RATE));
    let total = (last - first).max(0) as usize;
    let mut data = Vec::with_capacity(44 + total * 2);
    let bytes = (total * 2) as u32;
    data.extend_from_slice(b"RIFF");
    data.extend_from_slice(&(36 + bytes).to_le_bytes());
    data.extend_from_slice(b"WAVEfmt ");
    for v in [16u32, 0x0001_0001, RATE, RATE * 2, 0x0010_0002] {
        data.extend_from_slice(&v.to_le_bytes());
    }
    data.extend_from_slice(b"data");
    data.extend_from_slice(&bytes.to_le_bytes());
    let mut block = vec![[0.0f32; 2]; RATE as usize];
    let mut at = first;
    while at < last {
        if job.cancelled() {
            bail!("Cancelled");
        }
        let n = (last - at).min(RATE as i64) as usize;
        mixer.wait(at, at + n as i64);
        mixer.mix(at, &mut block[..n], None);
        for [l, r] in &block[..n] {
            data.extend_from_slice(&((((l + r) * 0.5).clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
        }
        at += n as i64;
        job.progress(((at - first) as f32 / total.max(1) as f32) * 0.1);
    }
    let dir = paths::cache_dir();
    std::fs::create_dir_all(&dir)?;
    let file = TempWav(dir.join(format!("mix-{}.wav", std::process::id())));
    std::fs::write(&file.0, data).context("The sound could not be written")?;
    Ok(file)
}

/// Listens to one source, telling the job how far it is (between `base` and `base + share`).
fn listen(source: &whisper::Source, options: &Options, job: &Job, base: f32, share: f32) -> Result<Vec<Word>> {
    let cancel = AtomicBool::new(false);
    let finished = AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| {
            while !finished.load(Relaxed) {
                cancel.store(job.cancelled(), Relaxed);
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        });
        let out = whisper::transcribe(
            source,
            options,
            |p| match p {
                Progress::Reading => job.note("Reading the sound"),
                Progress::Listening { device, done } => {
                    job.note(format!("Listening on the {}", device.replace("GPU", "graphics card")));
                    job.progress(base + share * done);
                }
                Progress::GpuFailed => job.note("The graphics card failed, the processor takes over"),
                Progress::Checking { .. } => job.note("Checking the language"),
            },
            &cancel,
        );
        finished.store(true, Relaxed);
        Ok(out?.into_iter().flat_map(|s| s.words).collect())
    })
}

/// Starts the job that writes the captions.
fn create(app: &mut App, from: From, model: &'static Model) {
    let c = app.ui.captions.auto.clone();
    let language = LANGUAGES.iter().find(|l| l.1 == c.language).map_or("auto", |l| l.1);
    let options = Options { model, language };
    let style = style(app);
    let max = if c.short { captions::SHORT } else { captions::LONG };
    let project = Project::clone(app.ed.project());
    let sequence = project.seq().id;
    let parts = if from == From::Clips { clip_parts(app) } else { vec![] };
    let span = range(&project, from);
    app.jobs.start(
        "Auto captions",
        move |job| {
            let mut words: Vec<Word> = vec![];
            if from == From::Clips {
                let share = 1.0 / parts.len().max(1) as f32;
                for (i, part) in parts.iter().enumerate() {
                    let heard = listen(&part.source, &options, job, i as f32 * share, share)?;
                    if let Some(clip) = project.seq().clip(part.clip) {
                        words.extend(captions::on_timeline(clip, &heard));
                    }
                }
            } else {
                let wav = mix_down(project, span, c.skip_music, job)?;
                let source =
                    whisper::Source { path: wav.0.clone(), stream: 0, from: Time::ZERO, to: span.1 - span.0 };
                let heard = listen(&source, &options, job, 0.1, 0.9)?;
                words.extend(heard.into_iter().map(|w| Word { start: w.start + span.0, end: w.end + span.0, ..w }));
            }
            words.sort_by_key(|w| w.start);
            Ok(captions::group_words(&words, max))
        },
        move |app, result: Result<Vec<captions::Caption>>| match result {
            Ok(list) if list.is_empty() => app.toasts.warn("No speech was found."),
            Ok(_) if app.ed.project().seq().id != sequence => {
                app.toasts.warn("Captions were not added: another timeline is open.")
            }
            Ok(list) => {
                let new = app.ed.edit("Create captions", |p| captions::add_captions(p, &list, &style));
                app.toasts.good(format!("Made {} captions.", new.len()));
                app.sel.clear();
                app.sel.set_clips(new);
                app.dock.show_panel(Panel::Captions);
            }
            Err(e) => {
                log::error!("auto captions: {e:#}");
                if !format!("{e:#}").to_lowercase().contains("cancel") {
                    app.toasts.error(format!("Auto captions did not work. {e}"));
                }
            }
        },
    );
}

fn download(app: &mut App, model: &'static Model) {
    let state = app.ui.captions.download.clone();
    state.0.cancel.store(false, Relaxed);
    state.0.running.store(true, Relaxed);
    app.jobs.start(
        "Downloading speech model",
        move |job| {
            let f = &state.0;
            let result = whisper::download(
                model,
                |done, total| {
                    f.done.store(done, Relaxed);
                    job.progress(done as f32 / total.max(1) as f32);
                    if job.cancelled() {
                        f.cancel.store(true, Relaxed);
                    }
                },
                &f.cancel,
            );
            f.running.store(false, Relaxed);
            result.map(|()| f.cancel.load(Relaxed))
        },
        |app, result: Result<bool>| {
            if let Err(e) = result {
                log::error!("model download: {e:#}");
                if !app.ui.captions.download.0.cancel.load(Relaxed) {
                    app.toasts.error("The model could not be downloaded. Check the internet connection and try again.");
                }
            }
        },
    );
}

struct Create {
    from: From,
}

impl Dialog for Create {
    fn title(&self) -> std::borrow::Cow<'static, str> {
        "Auto captions".into()
    }
    fn width(&self) -> f32 {
        500.0
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        let t = theme(ui);
        let marked = {
            let s = app.ed.project().seq();
            s.mark_in.is_some() || s.mark_out.is_some()
        };
        let parts = clip_parts(app).len();
        w::row(ui, "Listen to", |ui| {
            let mut items = vec![(From::Timeline, "Whole timeline")];
            if marked {
                items.push((From::Marked, "Marked part"));
            }
            if parts > 0 {
                items.push((From::Clips, "Selected clips"));
            }
            w::segmented(ui, &mut self.from, &items);
        });
        if self.from != From::Clips && app.ed.project().seq().audio.iter().any(|t| t.duck) {
            w::row(ui, "", |ui| w::check(ui, &mut app.ui.captions.auto.skip_music, "Leave out the music tracks"));
        }
        w::row(ui, "Language", |ui| {
            let c = &mut app.ui.captions.auto;
            let at = LANGUAGES.iter().position(|l| l.1 == c.language);
            let now = at.map_or("Automatic", |i| LANGUAGES[i].0);
            let picked = w::Combo::new(now).name("Language").search("Search languages").show_with(
                ui,
                at,
                LANGUAGES.len(),
                |i| LANGUAGES[i].0.to_owned(),
                |ui, i, rect| {
                    let color = theme(ui).text;
                    w::text_in(ui.painter(), rect, LANGUAGES[i].0, theme::body(), color, egui::Align::Min);
                },
            );
            if let Some(i) = picked {
                c.language = LANGUAGES[i].1.to_owned();
            }
        });
        let models = whisper::models();
        let model = models.iter().find(|m| m.name == app.ui.captions.auto.model).unwrap_or(&models[0]);
        w::row(ui, "Model", |ui| {
            let items: Vec<(String, &str)> = models.iter().map(|m| (m.name.to_owned(), m.name)).collect();
            w::segmented(ui, &mut app.ui.captions.auto.model, &items);
            let size = model.bytes / 1_000_000;
            let state = if model.installed() { "downloaded" } else { "not downloaded" };
            ui.label(egui::RichText::new(format!("{size} MB, {state}")).color(t.dim));
        });
        w::row(ui, "Captions", |ui| {
            let items = [(true, "Short"), (false, "Long")];
            w::segmented(ui, &mut app.ui.captions.auto.short, &items);
            let most = if app.ui.captions.auto.short { captions::SHORT } else { captions::LONG };
            ui.label(egui::RichText::new(format!("up to {most} letters each")).color(t.dim));
        });
        w::row(ui, "Style", |ui| {
            let names: Vec<String> = captions::styles().into_iter().map(|s| s.name).collect();
            let c = &mut app.ui.captions.auto;
            let at = names.iter().position(|n| *n == c.style);
            let picked = w::Combo::new(&c.style).name("Style").show_with(
                ui,
                at,
                names.len(),
                |i| names[i].clone(),
                |ui, i, rect| {
                    let color = theme(ui).text;
                    w::text_in(ui.painter(), rect, names[i].as_str(), theme::body(), color, egui::Align::Min);
                },
            );
            if let Some(i) = picked {
                c.style = names[i].clone();
            }
        });
        w::row(ui, "", |ui| w::check(ui, &mut app.ui.captions.auto.highlight, "Highlight the word being said"));
        ui.add_space(6.0);
        let look = style(app);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 84.0), egui::Sense::hover());
        titles::preview(ui, rect, &look.text);
        ui.add_space(6.0);
        w::note(ui, "Runs on this computer. Nothing is uploaded.");

        let fetch = app.ui.captions.download.clone();
        let fetching = fetch.0.running.load(Relaxed);
        if fetching {
            ui.horizontal(|ui| {
                let part = fetch.0.done.load(Relaxed) as f32 / model.bytes as f32;
                w::progress(ui, Some(part.min(1.0)), 260.0);
                ui.label(format!("{} of {} MB", fetch.0.done.load(Relaxed) / 1_000_000, model.bytes / 1_000_000));
                if Btn::new("Stop").small().help("It goes on from here next time.").show(ui).clicked() {
                    fetch.0.cancel.store(true, Relaxed);
                }
            });
            ui.ctx().request_repaint_after_secs(0.2);
        } else if !model.installed() {
            w::note(ui, "The model is downloaded once and then works without the internet.");
        }
        let ready = model.installed();
        let primary = if ready { "Create" } else { "Download" };
        let valid = !fetching && (self.from != From::Clips || parts > 0);
        match overlay::buttons(ui, primary, valid, &["Cancel"]) {
            Some(0) if ready => {
                create(app, self.from, model);
                false
            }
            Some(0) => {
                download(app, model);
                true
            }
            None => true,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    #[test]
    fn a_linked_pair_is_listened_to_once() {
        let mut p = testing::sample();
        for m in &mut p.media {
            m.offline = false;
            m.info.audio = vec![Default::default()];
        }
        let first = p.seq().video[0].clips[0].id;
        let mut app = testing::app(p);
        app.sel.set_clips([first]);
        let parts = clip_parts(&app);
        assert_eq!(parts.len(), 1);
        assert_ne!(parts[0].clip, first);
    }

    /// The whole job, from the mix to the clips. Needs whisper-cli, the models and QEDIT_DEMO.
    #[test]
    #[ignore]
    fn the_timeline_is_listened_to() {
        let mut s = testing::Stage::new(|app| {
            let mut p = testing::sample();
            // only the voice
            p.seq_mut().video.iter_mut().for_each(|t| t.clips.clear());
            p.seq_mut().audio[0].clips.clear();
            p.seq_mut().audio[2].clips.clear();
            app.set_project(p, None);
            app.ui.captions.auto.language = "en".into();
            create(app, From::Timeline, &whisper::MODELS[1]);
        });
        for _ in 0..600 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            s.run();
            let seq = s.app().ed.project().seq();
            if seq.clips().any(|(_, c)| c.is_caption()) {
                break;
            }
        }
        let app = s.app();
        let seq = app.ed.project().seq();
        let mut made: Vec<_> = seq.clips().filter(|(_, c)| c.is_caption()).map(|(_, c)| c).collect();
        made.sort_by_key(|c| c.start);
        for c in &made {
            println!("{:.2} {}", c.start.secs(), c.text().unwrap().text);
        }
        assert!(made.len() > 4 && made[0].start >= Time::from_secs(1.0));
        assert_eq!(app.sel.clips.len(), made.len());
    }

    /// Needs whisper-cli, the models and QEDIT_DEMO.
    #[test]
    #[ignore]
    fn the_demo_voice_becomes_captions() {
        let wav = testing::demo().join("voice_travel.wav");
        let source = whisper::Source { path: wav, stream: 0, from: Time::ZERO, to: Time::from_secs(20.0) };
        let options = Options { model: &whisper::MODELS[1], language: "en" };
        let cancel = AtomicBool::new(false);
        let said = whisper::transcribe(&source, &options, |p| println!("{p:?}"), &cancel).unwrap();
        let words: Vec<Word> = said.into_iter().flat_map(|s| s.words).collect();
        let list = captions::group_words(&words, captions::SHORT);
        for c in &list {
            println!("{:.2}-{:.2} {}", c.start.secs(), c.end.secs(), c.text);
        }
        assert!(list.len() > 4);
    }
}
