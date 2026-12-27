//! Split at every shot: finds the cuts in clips and splits them there.
use crate::icons::Icon;
use crate::overlay::{Dialog, buttons};
use crate::theme::theme;
use crate::widgets as w;
use crate::{App, Cmd};
use egui::{Sense, Stroke, Ui, vec2};
use parking_lot::Mutex;
use qedit_core::{Clip, ClipId, MediaKind, Project, Time, TrackKind, edit};
use qedit_media::frame::FrameSpec;
use qedit_media::shots::Shots;
use std::borrow::Cow;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// How far reading is, 0..1, and what came out.
#[derive(Default)]
struct Reading {
    done: f32,
    shots: Vec<(ClipId, Shots)>,
    end: Option<Result<(), String>>,
}

/// The selected videos (a selected sound counts through its picture), with what their decoder needs.
fn videos(app: &App) -> Vec<(Clip, FrameSpec, usize)> {
    let p = app.ed.project();
    let (seq, fps) = (p.seq(), p.seq().fps);
    edit::linked(seq, app.sel.clips.as_slice())
        .into_iter()
        .filter(|&id| {
            let open = |t| seq.track(t).is_some_and(|t| !t.lock);
            seq.find(id).is_some_and(|(r, _)| r.kind == TrackKind::Video && open(r))
        })
        .filter_map(|id| {
            let c = seq.clip(id)?;
            let m = p.media_of(c).filter(|m| m.kind == MediaKind::Video && !m.offline)?;
            let base = FrameSpec::of(m, true, c.source_time(c.start), fps, (64, 32));
            let warp = (!c.ramp.is_empty()).then(|| Arc::new(c.warp()));
            // one picture for each of the timeline, whatever the clip's speed is
            let spec = FrameSpec { speed: c.speed, reversed: c.reversed, warp, ..base };
            Some((c.clone(), spec, fps.frame(c.dur) as usize))
        })
        .collect()
}

/// Splits the clips, and what is linked to them, before these of their pictures.
fn split(p: &mut Project, cuts: &[(ClipId, Vec<usize>)]) {
    let fps = p.seq().fps;
    for (id, at) in cuts {
        let Some(first) = p.seq().clip(*id).map(|c| fps.frame(c.start)) else { continue };
        let mut ids = edit::linked(p.seq(), &[*id]);
        for i in at {
            let made = edit::split(p, fps.time(first + *i as i64), Some(&ids));
            ids.extend(made);
        }
    }
}

struct SplitShots {
    clips: Vec<Clip>,
    reading: Arc<Mutex<Reading>>,
    closed: Arc<AtomicBool>,
    more: f64,
    shortest: f64,
}

impl Drop for SplitShots {
    fn drop(&mut self) {
        self.closed.store(true, Relaxed);
    }
}

impl SplitShots {
    fn open(app: &mut App) {
        let list = videos(app);
        if list.is_empty() {
            return app.toasts.info("Select a video on the timeline first.");
        }
        let clips: Vec<Clip> = list.iter().map(|x| x.0.clone()).collect();
        let (reading, closed) = <(Arc<Mutex<Reading>>, Arc<AtomicBool>)>::default();
        let (into, stop, remote) = (reading.clone(), closed.clone(), app.remote());
        app.jobs.quietly(
            move |_| {
                let all: usize = list.iter().map(|x| x.2).sum::<usize>().max(1);
                let mut before = 0;
                let mut end = Ok(());
                for (clip, spec, count) in list {
                    let found = Shots::find(&spec, count, |x| {
                        into.lock().done = (before as f32 + x * count as f32) / all as f32;
                        remote.repaint();
                        !stop.load(Relaxed)
                    });
                    match found {
                        Ok(s) => into.lock().shots.push((clip.id, s)),
                        Err(e) => {
                            end = Err(format!("{e:#}"));
                            break;
                        }
                    }
                    before += count;
                }
                into.lock().end = Some(end);
                Ok(())
            },
            |app, _| app.ctx.request_repaint(),
        );
        app.open(SplitShots { clips, reading, closed, more: 50.0, shortest: 0.2 });
    }
    /// Where each clip is split, in its own pictures.
    fn cuts(&self, app: &App) -> Vec<(ClipId, Vec<usize>)> {
        let shortest = app.fps().frame(Time::from_secs(self.shortest)).max(1) as usize;
        self.reading.lock().shots.iter().map(|(id, s)| (*id, s.cuts(self.more, shortest))).collect()
    }
}

impl Dialog for SplitShots {
    fn title(&self) -> Cow<'static, str> {
        "Split at every shot".into()
    }
    fn width(&self) -> f32 {
        560.0
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        let t = theme(ui);
        let (done, end) = {
            let r = self.reading.lock();
            (r.done, r.end.clone())
        };
        match end {
            Some(Ok(())) => {}
            Some(Err(e)) => {
                w::note(ui, &format!("The video couldn't be read. {e}"));
                return buttons(ui, "", false, &["Cancel"]).is_none();
            }
            None => {
                w::note(ui, &format!("Looking at the pictures… {:.0} %", done * 100.0));
                return buttons(ui, "", false, &["Cancel"]).is_none();
            }
        }
        let cuts = self.cuts(app);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
        ui.painter().rect_filled(rect, 4.0, t.input);
        let all: usize = self.reading.lock().shots.iter().map(|s| s.1.len()).sum::<usize>().max(1);
        let mut before = 0;
        for ((_, at), (_, s)) in cuts.iter().zip(&self.reading.lock().shots) {
            for i in at {
                let x = rect.left() + (before + i) as f32 / all as f32 * rect.width();
                ui.painter().vline(x, rect.shrink(4.0).y_range(), Stroke::new(1.0, t.accent));
            }
            before += s.len();
        }
        ui.add_space(6.0);
        w::row(ui, "Fewer or more", |ui| w::slider(ui, &mut self.more, &w::number(50.0, 0.0, 100.0)));
        let meta = qedit_core::Meta {
            step: 0.05,
            decimals: 2,
            unit: qedit_core::Unit::Seconds,
            ..w::number(0.2, 0.05, 5.0)
        };
        w::row(ui, "Shortest shot", |ui| w::slider(ui, &mut self.shortest, &meta));
        let n: usize = cuts.iter().map(|c| c.1.len()).sum();
        w::note(
            ui,
            &match n {
                0 => "No change of shot found. Move the slider towards more.".to_owned(),
                1 => "1 cut found".to_owned(),
                n => format!("{n} cuts found"),
            },
        );
        // the clips may have been changed while this was open
        let same = |c: &Clip| {
            app.ed.project().seq().clip(c.id).is_some_and(|x| (x.start, x.dur) == (c.start, c.dur))
        };
        let valid = n > 0 && self.clips.iter().all(same);
        match buttons(ui, "Split", valid, &["Cancel"]) {
            Some(0) => {
                app.ed.edit("Split at every shot", |p| split(p, &cuts));
                false
            }
            r => r.is_none(),
        }
    }
}

/// The command of this dialog.
pub const CMDS: &[Cmd] = &[Cmd {
    id: "split-at-shots",
    name: "Split at every shot…",
    help: "Finds the cuts in the selected video and splits it there, so that every shot is a clip of its own.",
    menu: "Clip",
    at: 131,
    icon: Some(Icon::Split),
    on: |app| app.start.is_none() && !app.sel.clips.is_empty(),
    run: SplitShots::open,
    ..Cmd::NEW
}];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Stage;
    use qedit_core::edit::Place;
    use std::process::Command;
    use std::time::{Duration, Instant};

    #[test]
    fn a_video_is_split_where_its_shots_change() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.mp4");
        let graph = "smptehdbars=s=320x180:r=30:d=1[a];testsrc2=s=320x180:r=30:d=1[b];\
                     smptebars=s=320x180:r=30:d=1[c];[a][b][c]concat=n=3,format=yuv420p[v];sine=d=3[s]";
        let mut c = Command::new(qedit_media::tools::ffmpeg(false).unwrap().get_program());
        c.args(["-v", "error", "-filter_complex", graph, "-map", "[v]", "-map", "[s]"]).arg(&file);
        assert!(c.status().unwrap().success());
        let (kind, info) = qedit_media::probe(&file).unwrap();
        let mut s = Stage::new(move |app| {
            let mut p = Project::new(320, 180, qedit_core::Fps::new(30, 1), 1, 1);
            let id = qedit_core::MediaId(p.new_id());
            p.media.push(qedit_core::Media {
                id,
                path: file,
                rel: None,
                name: "a".into(),
                kind,
                info,
                bin: None,
                label: Default::default(),
                mark_in: None,
                mark_out: None,
                proxy: None,
                offline: false,
                beats: None,
            });
            edit::add_media(&mut p, &[id], Time::ZERO, None, Place::Append, Time::SECOND);
            let clip = p.seq().video[0].clips[0].id;
            app.set_project(p, None);
            app.sel.clips.only(clip);
        });
        s.run();
        s.app().run("split-at-shots");
        let since = Instant::now();
        s.run();
        while !s.has("2 cuts found") {
            assert!(since.elapsed() < Duration::from_secs(40), "nothing found");
            std::thread::sleep(Duration::from_millis(20));
            s.run();
        }
        s.click("Split");
        let p = s.app().ed.project().clone();
        let starts = |c: &[Clip]| c.iter().map(|c| p.seq().fps.frame(c.start)).collect::<Vec<_>>();
        assert_eq!(starts(&p.seq().video[0].clips), [0, 30, 60]);
        assert_eq!(starts(&p.seq().audio[0].clips), [0, 30, 60]);
        let (v, a) = (&p.seq().video[0].clips[1], &p.seq().audio[0].clips[1]);
        assert!(v.link.is_some() && v.link == a.link);
        s.app().run("undo");
        assert_eq!(s.app().ed.project().seq().clips().count(), 2);
    }
}
