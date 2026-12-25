//! The engine as the program uses it: it always has the open project, the playhead and the settings, and its pictures can be
//! drawn. Playing itself is started and stopped in transport.rs.
use crate::settings;
use crate::widgets::Level;
use crate::{App, panels};
use eframe::egui_wgpu::RenderState;
use eframe::wgpu;
use egui::TextureId;
use qedit_audio::{Meter, Meters, Output};
use qedit_core::{Project, Rect, TrackId};
use qedit_engine::{Engine, Options, Picture, Quality};
use qedit_render::Gpu;
use std::sync::Arc;

/// Textures of the engine that egui knows; there are never more in turn.
const TEXTURES: usize = 12;

/// The engine and what was last told to it. Without a graphics card (in tests) there is none, and only the playhead moves.
#[derive(Default)]
pub struct Playback {
    pub(crate) engine: Option<Engine>,
    /// It couldn't be started; once is enough.
    failed: bool,
    project: Option<Arc<Project>>,
    /// Another project was opened.
    pub(crate) other: bool,
    options: Options,
    volume: f32,
    device: String,
    screen: Screen,
    /// Levels of what is heard in this frame.
    pub(crate) meters: Meters,
}

/// Shows the pictures of an engine through egui.
#[derive(Default)]
pub struct Screen {
    /// The number of a surface, whether its pixels stay sharp when enlarged, and what egui calls it; the last used at the
    /// end.
    textures: Vec<((u64, bool), TextureId)>,
    /// What is on screen: held, so that the engine doesn't draw over it.
    picture: Option<(TextureId, Picture)>,
}

impl Screen {
    /// The newest picture of the engine; `size`, `part` and `sharp` as for [`App::picture`].
    pub fn show(
        &mut self,
        gpu: &RenderState,
        e: &Engine,
        size: (u32, u32),
        part: Option<Rect>,
        sharp: bool,
    ) -> Option<(TextureId, Picture)> {
        e.set_view(size, part);
        let p = e.frame()?;
        let key = (p.surface.id, sharp);
        let at = self.textures.iter().position(|t| t.0 == key);
        let known = at.map(|i| self.textures.remove(i)).unwrap_or_else(|| {
            let mut r = gpu.renderer.write();
            while self.textures.len() >= TEXTURES {
                r.free_texture(&self.textures.remove(0).1);
            }
            let filter = if sharp { wgpu::FilterMode::Nearest } else { wgpu::FilterMode::Linear };
            (key, r.register_native_texture(&gpu.device, &p.surface.view, filter))
        });
        self.textures.push(known);
        self.picture = Some((known.1, p));
        self.picture.clone()
    }
    /// What it showed last.
    pub fn shown(&self) -> Option<&(TextureId, Picture)> {
        self.picture.as_ref()
    }
    /// Lets go of all textures.
    pub fn clear(&mut self, gpu: &RenderState) {
        let mut r = gpu.renderer.write();
        for (_, id) in self.textures.drain(..) {
            r.free_texture(&id);
        }
        self.picture = None;
    }
}

/// Both channels of a meter as dB.
pub fn levels(m: &Meter) -> [Level; 2] {
    let db = |v: f32| 20.0 * v.max(1e-10).log10();
    [0, 1].map(|i| Level { peak: db(m.peak[i]), rms: db(m.rms[i]), hold: db(m.hold[i]) })
}

/// The louder one of both.
pub fn loudest(m: &Meter) -> Level {
    let [a, b] = levels(m);
    Level { peak: a.peak.max(b.peak), rms: a.rms.max(b.rms), hold: a.hold.max(b.hold) }
}

impl App {
    /// The engine, for snapshots, statistics and the like. To play and to move use `app.play()` and `app.seek()`.
    pub fn engine(&self) -> Option<&Engine> {
        self.playback.engine.as_ref()
    }
    /// How loud the sum and every audio track are right now.
    pub fn meters(&self) -> &Meters {
        &self.playback.meters
    }
    /// The level of an audio track, the louder channel.
    pub fn track_level(&self, id: TrackId) -> Level {
        loudest(&self.playback.meters.track(id))
    }

    /// Tells the engine what has changed since the last time. Cheap; at the start and at the end of every frame.
    pub(crate) fn sync_engine(&mut self) {
        if self.start.is_some() {
            return;
        }
        let project = panels::viewer::shown(self);
        let s = &self.settings;
        let options = self.engine_options();
        let new_sound = self.gpu.is_some()
            && (self.playback.engine.is_none() && !self.playback.failed
                || self.playback.device != s.sound.output);
        let mut sound = new_sound.then(|| self.sound_output());
        let b = &mut self.playback;
        if b.engine.is_none() && !b.failed {
            let Some(RenderState { device, queue, .. }) = &self.gpu else { return };
            let gpu = Gpu::new(device.clone(), queue.clone());
            let ctx = self.ctx.clone();
            let made = sound
                .take()
                .unwrap_or_else(Output::silent)
                .and_then(|o| Engine::new(&gpu, project.clone(), o, options, move || ctx.request_repaint()));
            match made {
                Ok(e) => b.engine = Some(e),
                Err(e) => {
                    log::error!("engine: {e:#}");
                    b.failed = true;
                    self.toasts.error("The preview couldn't be started. The log has the details.");
                }
            }
            (b.project, b.options, b.other) = (Some(project.clone()), options, false);
            (b.device, b.volume) = (s.sound.output.clone(), 100.0);
        }
        let Some(e) = &b.engine else { return };
        if b.other {
            e.open_project(project.clone());
            (b.other, b.project) = (false, Some(project.clone()));
        } else if b.project.as_ref().is_none_or(|p| !Arc::ptr_eq(p, &project)) {
            e.set_project(project.clone());
            b.project = Some(project.clone());
        }
        if e.sequence() != project.active {
            e.set_sequence(project.active, self.playhead);
        }
        if b.options != options {
            e.set_options(options);
            b.options = options;
        }
        if b.volume != s.sound.volume {
            b.volume = s.sound.volume;
            e.set_volume(b.volume / 100.0, false);
        }
        if b.device != s.sound.output {
            b.device = s.sound.output.clone();
            match sound {
                Some(Ok(o)) => e.set_sound(o),
                Some(Err(e)) => log::error!("sound: {e:#}"),
                None => {}
            }
        }
        e.loop_range(s.playback.repeat.then(|| project.seq().range()));
        if !self.transport.playing() {
            e.seek(self.playhead);
        }
        b.meters = e.meters();
        self.ui.meters.feed = self.transport.playing().then(|| b.meters.clone());
        let stats = e.stats();
        self.status.dropped = stats.dropped;
        self.status.cache = Some((stats.cache.0 as u64, stats.cache.1 as u64));
    }

    /// The picture to be shown, to be drawn `size` pixels of the screen large. `part` is the part of the frame that is wanted
    /// (in pixels of the sequence), None = all of it; until it is there the result shows another part, see
    /// [`Picture::part`].
    /// `sharp`: enlarged pixels keep their edges.
    pub fn picture(
        &mut self,
        size: (u32, u32),
        part: Option<Rect>,
        sharp: bool,
    ) -> Option<(TextureId, Picture)> {
        let b = &mut self.playback;
        b.screen.show(self.gpu.as_ref()?, b.engine.as_ref()?, size, part, sharp)
    }
    /// The picture that was shown last.
    pub fn shown_picture(&self) -> Option<&(TextureId, Picture)> {
        self.playback.screen.shown()
    }
    /// How the engines are to work, from the settings.
    pub(crate) fn engine_options(&self) -> Options {
        let s = &self.settings.playback;
        Options {
            quality: match s.quality {
                settings::Quality::Auto => Quality::Auto,
                settings::Quality::Full => Quality::Full,
                settings::Quality::Half => Quality::Half,
                settings::Quality::Quarter => Quality::Quarter,
            },
            cache: (s.cache_mb.max(256) as usize) << 20,
            hardware: s.hardware_decoding,
            proxies: true,
        }
    }
    /// The sound device from the settings; a silent one in tests.
    pub(crate) fn sound_output(&self) -> anyhow::Result<Output> {
        let name = &self.settings.sound.output;
        if self.quiet {
            Output::silent()
        } else {
            Output::open(Some(name.as_str()).filter(|n| !n.is_empty()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_are_in_decibels() {
        let mut m = Meter::default();
        (m.peak, m.rms) = ([1.0, 0.1], [0.5, 0.01]);
        let [l, r] = levels(&m);
        assert!(l.peak.abs() < 0.01 && (l.rms + 6.02).abs() < 0.01 && (r.peak + 20.0).abs() < 0.01);
        assert!(r.hold < -150.0 && loudest(&m).rms == l.rms);
    }
}
