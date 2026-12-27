//! Voice recording: choose the microphone, count down, speak while the timeline plays, keep what was good. The
//! microphone is only open while this dialog is.
use crate::App;
use crate::Cmd;
use crate::icons::Icon;
use crate::overlay::{Dialog, buttons};
use crate::panels::{meters, mixer};
use crate::theme::theme;
use crate::widgets::{self as w, Btn, IconBtn, Level};
use egui::{Sense, Ui, vec2};
use qedit_audio::{Recorder, Recording};
use qedit_core::{
    Clip, ClipId, Media, MediaId, MediaKind, Project, Source, Time, TrackId, TrackKind, TrackRef, edit,
};
use qedit_media::probe;
use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Opens a recorder on the chosen device (None: the default) writing into a file.
pub type OpenMic = Box<dyn FnMut(Option<&str>, &Path) -> anyhow::Result<Recorder>>;

pub const CMD: Cmd = Cmd {
    id: "record-voice",
    name: "Record voice…",
    help: "Records your microphone at the playhead while the timeline plays.",
    menu: "Add",
    at: 420,
    icon: Some(Icon::Mic),
    keys: &["R"],
    on: |app| app.start.is_none(),
    run: |app| {
        // without a window (tests) no real microphone is ever touched
        if app.hwnd.is_some() {
            let open: OpenMic = Box::new(Recorder::start);
            app.open(RecordDialog::new(open, vec![]));
            find_inputs(app);
        }
    },
    ..Cmd::NEW
};

/// Asks Windows for the microphones without holding up the interface.
fn find_inputs(app: &mut App) {
    app.jobs.quietly(
        |_| Ok(qedit_audio::inputs()),
        |app, found| {
            app.ctx.data_mut(|d| d.insert_temp(egui::Id::unique("microphones"), found.unwrap_or_default()));
            app.ctx.request_repaint();
        },
    );
}

enum Phase {
    Idle,
    Counting(Instant),
    Recording,
}

struct Take {
    name: String,
    recording: Recording,
    /// Where on the timeline it was spoken.
    at: Time,
    /// What was recorded before the picture moved.
    trim: Time,
    placed: bool,
}

pub struct RecordDialog {
    open: OpenMic,
    names: Vec<String>,
    /// Records all the while for the level meter; during a take it is the take.
    mic: Option<Recorder>,
    /// Why there is no microphone.
    error: Option<String>,
    tried: bool,
    phase: Phase,
    at: Time,
    takes: Vec<Take>,
    count: u32,
    silent: bool,
    hush: Option<Arc<()>>,
}

fn folder() -> PathBuf {
    qedit_core::paths::user_dir().join("recordings")
}

fn file_name(n: u32) -> PathBuf {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    folder().join(format!("voice-{secs}-{n}.wav"))
}

/// When the sound card began to play; the playback engine knows.
fn started_at(app: &App) -> Option<Instant> {
    app.engine()?.started_at()
}

/// The first audio track that is free from `from` to `to`: the armed one if it is, else a new one.
fn free_track(p: &mut Project, armed: Option<TrackId>, from: Time, to: Time) -> TrackRef {
    let free = |t: &qedit_core::Track| !t.lock && t.clips.iter().all(|c| c.end() <= from || c.start >= to);
    let audio = &p.seq().audio;
    let found = audio
        .iter()
        .position(|t| Some(t.id) == armed && free(t))
        .or_else(|| audio.iter().position(|t| !t.duck && free(t)));
    found.map_or_else(|| edit::add_track(p, TrackKind::Audio), TrackRef::audio)
}

/// Puts a recording on the timeline, without what was spoken before the picture moved.
pub fn place(
    p: &mut Project,
    path: &Path,
    armed: Option<TrackId>,
    at: Time,
    trim: Time,
) -> anyhow::Result<ClipId> {
    let (kind, info) = probe(path)?;
    let dur = info.dur - trim;
    anyhow::ensure!(kind == MediaKind::Audio && dur > Time::ZERO, "The recording is empty");
    let media = MediaId(p.new_id());
    let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    p.media.push(Media {
        id: media,
        path: path.to_owned(),
        rel: None,
        name,
        kind,
        info,
        bin: None,
        label: Default::default(),
        mark_in: None,
        mark_out: None,
        proxy: None,
        beats: None,
        offline: false,
    });
    let track = free_track(p, armed, at, at + dur);
    let id = ClipId(p.new_id());
    let mut clip = Clip::new(id, Source::Media { id: media, stream: 0 }, at, dur);
    clip.offset = trim;
    p.seq_mut().track_mut(track).expect("just found").clips.push(clip);
    p.seq_mut().track_mut(track).expect("just found").clips.sort_by_key(|c| c.start);
    Ok(id)
}

impl RecordDialog {
    /// `names`: the microphones to choose from, filled in later if empty.
    pub fn new(open: OpenMic, names: Vec<String>) -> RecordDialog {
        RecordDialog {
            open,
            names,
            mic: None,
            error: None,
            tried: false,
            phase: Phase::Idle,
            at: Time::ZERO,
            takes: vec![],
            count: 0,
            silent: false,
            hush: None,
        }
    }

    /// Starts listening into a new file; the one before is thrown away unless it was a take.
    fn listen(&mut self, app: &App, path: &Path) {
        self.tried = true;
        self.mic = None;
        let device = Some(app.settings.sound.input.as_str()).filter(|d| !d.is_empty());
        match (self.open)(device, path) {
            Ok(r) => (self.mic, self.error) = (Some(r), None),
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    fn monitor(&mut self, app: &App) {
        self.listen(app, &folder().join("monitor.wav"));
    }

    fn begin(&mut self, app: &mut App) {
        self.count += 1;
        let path = file_name(self.count);
        self.listen(app, &path);
        if self.mic.is_none() {
            self.phase = Phase::Idle;
            return;
        }
        self.phase = Phase::Recording;
        if self.silent {
            self.hush = Some(mixer::hush(app));
        }
        app.seek(self.at);
        app.play_at(1.0, Some(Time::MAX));
    }

    fn stop(&mut self, app: &mut App) {
        let started = started_at(app);
        app.pause();
        self.hush = None;
        self.phase = Phase::Idle;
        if let Some(mic) = self.mic.take() {
            match mic.stop() {
                Ok(recording) => {
                    let early =
                        started.zip(recording.first_sample).map(|(s, f)| s.saturating_duration_since(f));
                    let trim = Time::from_secs(early.unwrap_or_default().as_secs_f64());
                    let name = format!("Take {}", self.takes.len() + 1);
                    self.takes.push(Take { name, recording, at: self.at, trim, placed: false });
                }
                Err(e) => self.error = Some(e.to_string()),
            }
        }
        app.seek(self.at);
        self.monitor(app);
    }

    fn take_rows(&mut self, app: &mut App, ui: &mut Ui) {
        let t = theme(ui);
        let mut delete = None;
        for (i, take) in self.takes.iter_mut().enumerate() {
            let name = take.name.clone();
            w::row(ui, &name, |ui| {
                ui.colored_label(t.dim, format!("{:.1} s", take.recording.dur.secs()));
                w::right(ui, |ui| {
                    if IconBtn::new(Icon::Trash, &format!("Delete {name}")).small().show(ui).clicked() {
                        delete = Some(i);
                    }
                    if IconBtn::new(Icon::Play, &format!("Listen to {name}")).small().show(ui).clicked() {
                        crate::window::open_file(&take.recording.path);
                    }
                    let text = if take.placed { "On the timeline" } else { "Keep" };
                    if Btn::new(text).small().enabled(!take.placed).show(ui).clicked() {
                        let armed = app.ui.mixer.armed;
                        let mut result = Ok(());
                        app.ed.edit("Add recording", |p| {
                            result = place(p, &take.recording.path, armed, take.at, take.trim).map(|_| ());
                        });
                        match result {
                            Ok(()) => take.placed = true,
                            Err(e) => app.toasts.error(format!("The recording couldn't be added. {e}")),
                        }
                    }
                });
            });
        }
        if let Some(i) = delete {
            let take = self.takes.remove(i);
            // a file the timeline uses stays
            if !take.placed {
                let _ = std::fs::remove_file(&take.recording.path);
            }
        }
    }
}

impl Drop for RecordDialog {
    fn drop(&mut self) {
        self.mic = None;
        let _ = std::fs::remove_file(folder().join("monitor.wav"));
    }
}

impl Dialog for RecordDialog {
    fn title(&self) -> Cow<'static, str> {
        "Record voice".into()
    }
    fn width(&self) -> f32 {
        480.0
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        let t = theme(ui);
        if self.names.is_empty()
            && let Some(found) = ui.data(|d| d.get_temp::<Vec<String>>(egui::Id::unique("microphones")))
        {
            self.names = found;
        }
        if !self.tried {
            self.at = app.playhead;
            self.monitor(app);
        }
        if let Some(e) = self.mic.as_ref().and_then(Recorder::error) {
            self.error = Some(e);
            self.mic = None;
        }
        let idle = matches!(self.phase, Phase::Idle);
        let device = app.settings.sound.input.clone();
        let mut items: Vec<(String, &str)> = vec![(String::new(), "The one Windows uses")];
        items.extend(self.names.iter().map(|n| (n.clone(), n.as_str())));
        let chosen = w::row(ui, "Microphone", |ui| meters::pick(ui, "Microphone", &device, &items, 300.0));
        if let Some(device) = chosen
            && idle
        {
            app.settings.sound.input = device;
            self.monitor(app);
        }
        w::row(ui, "Level", |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 10.0), Sense::hover());
            let db = meters::db(self.mic.as_ref().map_or(0.0, Recorder::level));
            w::meter(ui.painter(), rect, Level { peak: db, rms: db, hold: -200.0 }, -60.0, &t);
        });
        let counts = [(0, "Off"), (3, "3 seconds"), (5, "5 seconds")];
        let count = app.settings.sound.count_down;
        if let Some(n) = w::row(ui, "Count-down", |ui| meters::pick(ui, "Count-down", &count, &counts, 140.0))
        {
            app.settings.sound.count_down = n;
        }
        w::row(ui, "", |ui| w::check(ui, &mut self.silent, "Silence the timeline while recording"));
        if let Some(e) = &self.error {
            ui.colored_label(t.error, e);
        }
        ui.add_space(6.0);
        match self.phase {
            Phase::Idle => {
                if Btn::new("Record")
                    .icon(Icon::Record)
                    .danger()
                    .enabled(self.mic.is_some())
                    .show(ui)
                    .clicked()
                {
                    self.at = app.playhead;
                    app.pause();
                    let wait = Duration::from_secs(app.settings.sound.count_down.into());
                    self.phase = Phase::Counting(Instant::now() + wait);
                }
            }
            Phase::Counting(until) => {
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    self.begin(app);
                } else if Btn::new(&format!("Starting in {}. Cancel", left.as_secs() + 1)).show(ui).clicked()
                {
                    self.phase = Phase::Idle;
                }
            }
            Phase::Recording => {
                let secs = self.mic.as_ref().map_or(0.0, |m| m.duration().secs());
                let stop = Btn::new(&format!("Stop ({secs:.0} s)")).icon(Icon::Stop).primary().show(ui);
                if stop.clicked() || self.mic.is_none() {
                    self.stop(app);
                }
            }
        }
        if !self.takes.is_empty() {
            ui.add_space(6.0);
            w::separator(ui);
            self.take_rows(app, ui);
        }
        // the level moves and the count-down counts
        if self.mic.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
        let open = buttons(ui, "", false, &["Close"]).is_none();
        if !open && matches!(self.phase, Phase::Recording) {
            self.stop(app);
        }
        open
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;
    use qedit_audio::{Input, Sink};

    /// Half a second of a made-up tone.
    struct Fake;
    impl Input for Fake {
        fn start(&mut self, sink: Sink) -> anyhow::Result<(u32, Box<dyn std::any::Any>)> {
            let tone = (0..24_000).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
            sink.sound(tone, Instant::now());
            Ok((48_000, Box::new(())))
        }
    }

    #[test]
    fn a_take_is_recorded_kept_and_placed_on_a_free_track() {
        let mut s = testing::Stage::new(|app| {
            app.set_project(testing::sample(), None);
            app.settings.sound.count_down = 0;
            let open: OpenMic = Box::new(|_, path| Recorder::with(&mut Fake, path));
            app.open(RecordDialog::new(open, vec!["Test microphone".into()]));
        });
        let clips = |app: &App| app.ed.project().seq().audio.iter().map(|t| t.clips.len()).sum::<usize>();
        let before = clips(s.app());
        s.click("Record");
        s.click("Stop (0 s)");
        s.click("Keep");
        assert_eq!(clips(s.app()), before + 1);
        for track in &s.app().ed.project().seq().audio {
            assert!(track.clips.windows(2).all(|w| w[0].end() <= w[1].start), "no overlap");
        }
    }
}
