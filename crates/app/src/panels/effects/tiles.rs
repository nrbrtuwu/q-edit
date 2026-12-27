//! The pictures on the tiles of the library: a sample picture run through the real renderer.
use crate::App;
use crate::panels::color::lab::{self, Lab};
use egui::TextureId;
use qedit_core::{
    Clip, ClipId, Ease, Effect, EffectKind, Fps, Media, MediaId, MediaInfo, MediaKind, Project, Source, Time,
    TrackKind, Transition, TransitionKind,
};
use qedit_media::{Frame, Layout};
use std::sync::{Arc, OnceLock};

/// What a tile previews.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Preview {
    Effect(EffectKind),
    Transition(TransitionKind),
}

const W: u32 = 192;
const H: u32 = 108;

/// Two small landscapes: one at sunset with a green patch for keying, one blue.
fn samples() -> &'static [Arc<Frame>; 2] {
    static SAMPLES: OnceLock<[Arc<Frame>; 2]> = OnceLock::new();
    SAMPLES.get_or_init(|| {
        [false, true].map(|blue| {
            let mut data = Vec::with_capacity((W * H * 4) as usize);
            for y in 0..H {
                for x in 0..W {
                    let (u, v) = (x as f32 / W as f32, y as f32 / H as f32);
                    let sun = (u - 0.68).hypot((v - 0.38) * 0.56) < 0.085;
                    let hill = v > 0.68 + 0.12 * (u * 7.0).sin() * (u * 2.3).cos();
                    let near = v > 0.84 + 0.07 * (u * 11.0 + 2.0).sin();
                    let patch = (0.08..0.22).contains(&u) && (0.55..0.9).contains(&v);
                    let mix = |a: [f32; 3], b: [f32; 3]| [0, 1, 2].map(|c| a[c] + (b[c] - a[c]) * v);
                    let mut c = mix([58.0, 72.0, 140.0], [255.0, 170.0, 96.0]);
                    if sun {
                        c = [255.0, 236.0, 180.0];
                    }
                    if hill {
                        c = [96.0, 64.0, 96.0];
                    }
                    if near {
                        c = [38.0, 30.0, 46.0];
                    }
                    if patch {
                        c = [20.0, 196.0, 70.0];
                    }
                    if blue {
                        c = [c[2] * 0.6, c[1], c[0].max(c[2])];
                    }
                    data.extend([c[0] as u8, c[1] as u8, c[2] as u8, 255]);
                }
            }
            Arc::new(Frame::new(W, H, Layout::Rgba, data))
        })
    })
}

/// A sequence of the samples with the effect or transition on it, and the moment to show.
fn demo(kind: Preview, phase: f32) -> (Project, Time) {
    let mut p = Project::new(W, H, Fps::new(30, 1), 1, 0);
    for id in [1u64, 2] {
        let info = MediaInfo { width: W, height: H, ..Default::default() };
        p.media.push(Media {
            id: MediaId(id),
            path: format!("sample {id}").into(),
            rel: None,
            name: "Sample".into(),
            kind: MediaKind::Image,
            info,
            bin: None,
            label: Default::default(),
            mark_in: None,
            mark_out: None,
            proxy: None,
            beats: None,
            offline: false,
        });
    }
    p.last_id = 10;
    let two = Time::from_secs(2.0);
    let clip = |id: u64, media: u64, start: Time| {
        Clip::new(ClipId(id), Source::Media { id: MediaId(media), stream: 0 }, start, two)
    };
    let mut first = clip(3, 1, Time::ZERO);
    let at = match kind {
        Preview::Effect(kind) => {
            let mut e = Effect::new(kind);
            // still ones grow and shrink while the mouse is on them; in the middle they are as they come
            if let Some(a) = e.params.first_mut() {
                a.value *= 0.2 + 1.6 * f64::from(phase);
            }
            first.effects.push(e);
            p.seq_mut().tracks_mut(TrackKind::Video)[0].clips.push(first);
            Time::from_secs(0.2 + 1.6 * f64::from(phase))
        }
        Preview::Transition(kind) => {
            let mut second = clip(4, 2, two);
            second.trans_in = Some(Transition { kind, dur: Time::from_secs(1.0), ease: Ease::Linear });
            p.seq_mut().tracks_mut(TrackKind::Video)[0].clips.extend([first, second]);
            Time::from_secs(2.0 + f64::from(phase.clamp(0.02, 0.98)))
        }
    };
    (p, at)
}

/// A picture of what an effect or transition does, `phase` (0..1) of the way through its movement. There is none
/// without a graphics card, or yet: they are made one after another.
pub fn effect_picture(app: &App, kind: Preview, phase: f32) -> Option<TextureId> {
    // a LUT without a file changes nothing
    if kind == Preview::Effect(EffectKind::Lut) {
        return None;
    }
    let lab = lab::lab(app)?;
    let mut lab = lab.lock();
    let name = format!("tile {kind:?}");
    let old = lab.get(&name).map(|p| p.0);
    let frame = app.ctx.cumulative_frame_nr();
    if old.is_none() {
        if lab.tile_frame == frame {
            app.ctx.request_repaint();
            return None;
        }
        lab.tile_frame = frame;
    }
    let (p, at) = demo(kind, phase);
    let scene = qedit_render::scene(&p, p.active, at);
    let frames = |_: &Lab, n: &qedit_render::Need| Some(samples()[usize::from(n.media.0 == 2)].clone());
    Some(lab.draw(&name, (W, H), lab::sig(phase.to_bits()), &scene, &frames))
}
