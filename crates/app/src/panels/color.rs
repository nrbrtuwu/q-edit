//! Color: the grade of the selected clips. Wheels and sliders, looks, comparison and matching, under a strip of the
//! sequence's clips.
pub mod grade;
pub mod lab;
mod wheels;

use crate::App;
use crate::commands::{self, Cmd};
use crate::icons::Icon;
use crate::panels::Action;
use crate::theme::{self, theme};
use crate::widgets as w;
use egui::{Rect, Sense, Stroke, StrokeKind, TextureHandle, Ui, pos2, vec2};
use grade::{Grading, LOOKS, OwnLook, Stats};
use qedit_core::{ClipId, Effect, EffectKind, Project, Prop, Props, Source, Time, TrackKind};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// The part of the panel shown under the clip strip.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Tab {
    #[default]
    Grade,
    Looks,
    Compare,
}

/// A picture kept to compare with and to match to.
struct Still {
    name: String,
    texture: TextureHandle,
    stats: Stats,
}

/// Work that waits for a frame to be read.
#[derive(Clone, Copy)]
enum Wanted {
    Auto,
    MatchClip(ClipId),
    Grab,
}

/// What the panel remembers.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub tab: Tab,
    pub lut_folder: Option<PathBuf>,
    /// Show the picture without its grade.
    #[serde(skip)]
    pub before: bool,
    #[serde(skip)]
    copied: Option<Grading>,
    #[serde(skip)]
    strength: Option<f64>,
    #[serde(skip)]
    look: Option<String>,
    #[serde(skip)]
    own: Option<Vec<OwnLook>>,
    #[serde(skip)]
    luts: Option<(PathBuf, Vec<PathBuf>)>,
    #[serde(skip)]
    stills: Vec<Still>,
    /// Still to compare with; None = the clip without its grade.
    #[serde(skip)]
    against: Option<usize>,
    #[serde(skip)]
    split: Option<f32>,
    #[serde(skip)]
    wanted: Option<Wanted>,
    /// Puck of the wheel being dragged.
    #[serde(skip)]
    puck: [f64; 2],
}

fn is_video(p: &Project, id: ClipId) -> bool {
    p.seq().find(id).is_some_and(|(r, _)| r.kind == TrackKind::Video)
}

/// The clip whose grade is shown: the selected one, else the topmost picture at the playhead.
pub fn current(app: &App) -> Option<ClipId> {
    let p = app.ed.project();
    if let Some(c) = app.sel.lead(p)
        && is_video(p, c.id)
    {
        return Some(c.id);
    }
    let under = p.seq().video.iter().rev().flat_map(|t| &t.clips);
    let mut under = under.filter(|c| c.start <= app.playhead && app.playhead < c.end());
    under.find(|c| matches!(c.source, Source::Media { .. })).map(|c| c.id)
}

/// The clips a change goes to: the selected pictures, or the current one.
fn targets(app: &App) -> Vec<ClipId> {
    let p = app.ed.project();
    let mut ids: Vec<ClipId> = app.sel.clips.iter().filter(|&id| is_video(p, id)).collect();
    if ids.is_empty() {
        ids.extend(current(app));
    }
    ids
}

/// The moment of a clip that is looked at: the playhead, or its middle if that is elsewhere or not wanted.
fn moment(app: &App, id: ClipId, playhead: bool) -> Option<(Time, Time)> {
    let c = app.ed.project().seq().clip(id)?;
    let t = if playhead && c.start <= app.playhead && app.playhead < c.end() {
        app.playhead
    } else {
        Time(c.start.0 + c.dur.0 / 2)
    };
    Some((t, c.source_time(t)))
}

/// Sets numbers on clips, at the playhead if they are animated.
fn put(p: &mut Project, ids: &[ClipId], at: Time, values: &[(Prop, f64)]) {
    for &id in ids {
        let Some(c) = p.seq_mut().clip_mut(id) else { continue };
        let t = c.source_time(at.clamp(c.start, c.end()));
        for &(prop, v) in values {
            c.props.set(prop, t, v);
        }
    }
}

fn each(app: &mut App, label: &str, f: impl Fn(&mut qedit_core::Clip)) {
    let ids = targets(app);
    if ids.is_empty() {
        app.toasts.warn("Select a clip on a video track first.");
        return;
    }
    app.ed.edit(label, |p| {
        for &id in &ids {
            if let Some(c) = p.seq_mut().clip_mut(id) {
                f(c);
            }
        }
    });
}

/// A project of one clip alone, filling the frame as it does in the sequence.
fn solo(p: &Project, id: ClipId, graded: bool) -> Option<Project> {
    let mut clip = p.seq().clip(id)?.clone();
    (clip.trans_in, clip.trans_out) = (None, None);
    (clip.fade_in, clip.fade_out) = (Time::ZERO, Time::ZERO);
    if !graded {
        clip.props.0.retain(|k, _| !grade::graded(*k));
        clip.effects.retain(|e| e.kind != EffectKind::Lut);
    }
    let mut out = p.clone();
    let s = out.seq_mut();
    s.video.truncate(1);
    s.video.first_mut()?.clips = vec![clip];
    s.video[0].on = true;
    s.audio.clear();
    Some(out)
}

/// Size of a preview of the sequence that is `high` pixels high.
fn size(p: &Project, high: u32) -> (u32, u32) {
    let s = p.seq();
    ((s.width * high / s.height.max(1)).clamp(16, high * 4), high)
}

/// Draws one clip under `name` and gives the texture.
fn clip_picture(app: &App, name: &str, id: ClipId, graded: bool, high: u32) -> Option<egui::TextureId> {
    let project = app.ed.project().clone();
    // the strip's pictures stay the same while playing
    let (t, src) = moment(app, id, !name.starts_with("strip"))?;
    let lab = lab::lab(app)?;
    let c = project.seq().clip(id)?;
    let sig = lab::sig((std::sync::Arc::as_ptr(&project) as usize, id.0, src.0, graded, format!("{:?}", c.props)));
    let mut lab = lab.lock();
    if let Some(done) = lab.fresh(name, sig) {
        return Some(done);
    }
    Some(lab.show(&app.ctx, name, &solo(&project, id, graded)?, t, size(&project, high), sig))
}

/// The picture at the playhead as the viewer shows it, small: what the scopes measure.
pub fn viewer_picture(app: &App) -> Option<wgpu::Texture> {
    if let Some((picture, _)) = super::viewer::measured(app) {
        return Some(picture);
    }
    let project = app.ed.project().clone();
    let lab = lab::lab(app)?;
    let before = showing_before(app);
    // while playing every other frame is enough
    let step = app.fps().frame(app.playhead);
    let t = if app.transport.playing() { app.fps().time(step / 2 * 2) } else { app.playhead };
    let sig = lab::sig((std::sync::Arc::as_ptr(&project) as usize, t.0, before));
    let mut lab = lab.lock();
    if lab.fresh("viewer", sig).is_none() {
        let shown = if before { ungraded(&project) } else { (*project).clone() };
        lab.show(&app.ctx, "viewer", &shown, t, size(&project, 360), sig);
    }
    lab.get("viewer").map(|p| p.1)
}

/// Whether the picture is to be shown without grades: switched on, or \ held down.
pub fn showing_before(app: &App) -> bool {
    app.ui.color.before
        || (!app.ctx.egui_wants_keyboard_input() && app.ctx.input(|i| i.key_down(egui::Key::Backslash)))
}

/// The project with every grade taken off, for "before".
pub fn ungraded(p: &Project) -> Project {
    let mut out = p.clone();
    for c in out.seq_mut().video.iter_mut().flat_map(|t| &mut t.clips) {
        c.props.0.retain(|k, _| !grade::graded(*k));
        c.effects.retain(|e| e.kind != EffectKind::Lut);
    }
    out
}

/// The untouched frame of a clip, measured; None while it is being read.
fn source_stats(app: &App, id: ClipId) -> Option<Stats> {
    let p = app.ed.project().clone();
    let (t, _) = moment(app, id, true)?;
    let lab = lab::lab(app)?;
    let one = solo(&p, id, false)?;
    let scene = qedit_render::scene(&one, one.active, t);
    let frame = lab.lock().frame(&app.ctx, &one, scene.needs().first()?)?;
    Some(Stats::of(&frame.rgba()))
}

/// Carries out what waited for a frame.
fn carry_out(app: &mut App) {
    let Some(wanted) = app.ui.color.wanted else { return };
    let Some(id) = current(app) else {
        app.ui.color.wanted = None;
        return;
    };
    let done = match wanted {
        Wanted::Auto => source_stats(app, id).map(|s| set_wheels(app, "Auto colour", grade::auto(&s))),
        Wanted::MatchClip(other) => source_stats(app, id).zip(graded_stats(app, other)).map(|(a, b)| {
            set_wheels(app, "Match colour", grade::matching(&a, &b));
        }),
        Wanted::Grab => grab(app, id),
    };
    if done.is_some() {
        app.ui.color.wanted = None;
    }
}

/// A clip as it looks now, measured.
fn graded_stats(app: &App, id: ClipId) -> Option<Stats> {
    source_stats(app, id)?;
    clip_picture(app, "reference", id, true, 180)?;
    let (pixels, _) = lab::lab(app)?.lock().pixels("reference")?;
    Some(Stats::of(&pixels))
}

fn grab(app: &mut App, id: ClipId) -> Option<()> {
    source_stats(app, id)?;
    clip_picture(app, "grab", id, true, 360)?;
    let (pixels, size) = lab::lab(app)?.lock().pixels("grab")?;
    let n = app.ui.color.stills.len() + 1;
    let name = format!("Still {n}");
    let image = egui::ColorImage::from_rgba_unmultiplied(size, &pixels);
    let texture = app.ctx.load_texture(&name, image, egui::TextureOptions::LINEAR);
    app.ui.color.stills.push(Still { name, texture, stats: Stats::of(&pixels) });
    app.ui.color.against = Some(n - 1);
    app.toasts.good("Still kept. Compare with it on the Compare page.");
    Some(())
}

/// Replaces tone and wheels of the targets; detail and LUT stay.
fn set_wheels(app: &mut App, label: &str, wheels: Props) {
    each(app, label, |c| {
        c.props.0.retain(|k, _| !matches!(k.group(), qedit_core::Group::Color | qedit_core::Group::Wheels));
        c.props.0.extend(wheels.0.clone());
    });
}

fn looks_file() -> PathBuf {
    qedit_core::paths::user_dir().join("looks.json")
}

fn own_looks(app: &mut App) -> &mut Vec<OwnLook> {
    app.ui.color.own.get_or_insert_with(|| {
        std::fs::read(looks_file()).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default()
    })
}

fn keep_looks(app: &mut App) {
    let looks = own_looks(app).clone();
    std::thread::spawn(move || {
        let data = serde_json::to_vec_pretty(&looks).unwrap_or_default();
        if let Err(e) = qedit_core::paths::write_file(&looks_file(), &data) {
            log::error!("Could not save the looks: {e}");
        }
    });
}

fn save_look(app: &mut App) {
    let Some(c) = current(app).and_then(|id| app.ed.project().seq().clip(id)) else { return };
    let t = c.source_time(app.playhead.clamp(c.start, c.end()));
    let kept = Grading::of(&c.props, &[]);
    let values: Vec<(Prop, f64)> = kept.props.0.iter().map(|(p, v)| (*p, v.at(t))).collect();
    if values.is_empty() {
        app.toasts.warn("Change some colours first, then save them as a look.");
        return;
    }
    let looks = own_looks(app);
    let taken = |n: &str| looks.iter().any(|l| l.name == n);
    let name = (1..).map(|i| format!("My look {i}")).find(|n| !taken(n)).unwrap_or_default();
    looks.push(OwnLook { name: name.clone(), values });
    keep_looks(app);
    app.toasts.good(format!("Saved as \"{name}\"."));
}

fn next_clip(app: &App, id: ClipId) -> Option<ClipId> {
    let all = strip_clips(app.ed.project());
    all.get(all.iter().position(|&c| c == id)? + 1).copied()
}

/// The pictures of the sequence in the order they are seen.
fn strip_clips(p: &Project) -> Vec<ClipId> {
    let mut all: Vec<(Time, usize, ClipId)> = vec![];
    for (i, track) in p.seq().video.iter().enumerate() {
        let media = track.clips.iter().filter(|c| matches!(c.source, Source::Media { .. }));
        all.extend(media.map(|c| (c.start, i, c.id)));
    }
    all.sort_by_key(|c| (c.0, c.1));
    all.into_iter().map(|c| c.2).collect()
}

fn go_to(app: &mut App, id: ClipId) {
    let Some(start) = app.ed.project().seq().clip(id).map(|c| c.start) else { return };
    app.sel.clips.only(id);
    app.seek(start);
}

/// Height of the clips' pictures.
const STRIP: f32 = 40.0;

fn strip(app: &mut App, ui: &mut Ui) {
    let project = app.ed.project().clone();
    let now = current(app);
    let t = theme(ui);
    let high = STRIP;
    let wide = high * (project.seq().width as f32 / project.seq().height.max(1) as f32).clamp(0.6, 2.0);
    egui::ScrollArea::horizontal().id_salt("color strip").show(ui, |ui| {
        ui.horizontal(|ui| {
            for (n, id) in strip_clips(&project).into_iter().enumerate() {
                let (rect, r) = ui.allocate_exact_size(vec2(wide, high), Sense::click());
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                let name = format!("Clip {}", n + 1);
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
                ui.painter().rect_filled(rect, theme::RADIUS, t.input);
                if let Some(tex) = clip_picture(app, &format!("strip {}", id.0), id, true, 90) {
                    ui.painter().image(tex, rect.shrink(1.0), whole(), egui::Color32::WHITE);
                }
                let corner = rect.left_top() + vec2(3.0, 1.0);
                let plate = Rect::from_min_size(corner, vec2(14.0, 13.0));
                ui.painter().rect_filled(plate, 2.0, egui::Color32::from_black_alpha(160));
                let number = (n + 1).to_string();
                w::text_in(ui.painter(), plate, &number, theme::small(), t.text, egui::Align::Center);
                let ring = if now == Some(id) {
                    Some(Stroke::new(2.0, t.accent))
                } else {
                    r.hovered().then(|| Stroke::new(1.0, t.dim))
                };
                if let Some(ring) = ring {
                    ui.painter().rect_stroke(rect, theme::RADIUS, ring, StrokeKind::Inside);
                }
                if r.clicked() {
                    go_to(app, id);
                }
                r.context_menu(|ui| {
                    if w::MenuItem::new("Match the current clip to this one").show(ui).clicked() {
                        app.ui.color.wanted = Some(Wanted::MatchClip(id));
                    }
                    if w::MenuItem::new("Copy this clip's grade").show(ui).clicked()
                        && let Some(c) = project.seq().clip(id)
                    {
                        app.ui.color.copied = Some(Grading::of(&c.props, &c.effects));
                    }
                });
            }
        });
    });
}

fn whole() -> Rect {
    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))
}

const WHEELS: [(&str, Prop, [Prop; 3]); 3] = [
    ("Lift", Prop::LiftY, [Prop::LiftR, Prop::LiftG, Prop::LiftB]),
    ("Gamma", Prop::GammaY, [Prop::GammaR, Prop::GammaG, Prop::GammaB]),
    ("Gain", Prop::GainY, [Prop::GainR, Prop::GainG, Prop::GainB]),
];

/// Narrowest column of a wheel.
const COLUMN: f32 = 156.0;

fn wheel(app: &mut App, ui: &mut Ui, id: ClipId, k: usize, side: f32) {
    let (name, master, channels) = WHEELS[k];
    let Some(c) = app.ed.project().seq().clip(id) else { return };
    let src = c.source_time(app.playhead.clamp(c.start, c.end()));
    let rgb = channels.map(|p| c.props.at(p, src));
    let mut light = c.props.at(master, src);
    ui.vertical(|ui| {
        // wide enough for the three numbers under a small disc
        let column = side.max(COLUMN);
        ui.set_width(column);
        ui.vertical_centered(|ui| ui.label(egui::RichText::new(name).font(theme::bold(12.5))));
        let r = ui.vertical_centered(|ui| wheels::disc(ui, &format!("{name} wheel"), side, rgb)).inner;
        let ids = targets(app);
        let at = app.playhead;
        let set = |p: &mut Project, rgb: [f64; 3]| {
            put(p, &ids, at, &[(channels[0], rgb[0]), (channels[1], rgb[1]), (channels[2], rgb[2])]);
        };
        if r.double_clicked() {
            app.ed.edit(&format!("Reset {}", name.to_lowercase()), |p| {
                set(p, [0.0; 3]);
                put(p, &ids, at, &[(master, 0.0)]);
            });
        } else {
            if r.drag_started() {
                app.ui.color.puck = wheels::puck(rgb);
                app.ed.begin(&format!("Change {}", name.to_lowercase()));
            }
            if r.dragged() && !app.drag_cancelled() {
                let fine = if ui.input(|i| i.modifiers.shift) { 0.2 } else { 1.0 };
                let d = r.drag_delta() * (fine * 2.0 / side);
                let puck = &mut app.ui.color.puck;
                *puck = [puck[0] + d.x as f64, puck[1] - d.y as f64];
                let far = puck[0].hypot(puck[1]).max(1.0);
                *puck = [puck[0] / far, puck[1] / far];
                let new = wheels::offsets(*puck);
                // what all three channels have in common stays
                let common = rgb.iter().sum::<f64>() / 3.0;
                app.ed.live(|p| set(p, new.map(|v| v + common)));
            }
            if r.drag_stopped() {
                app.ed.end();
            }
        }
        let e = w::slider_bar(ui, &mut light, master.meta(), column);
        app.change(&e, &format!("Change {}", name.to_lowercase()), |p| put(p, &ids, at, &[(master, light)]));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (channel, mut v) in channels.into_iter().zip(rgb) {
                let e = w::NumberField::new(&mut v, channel.meta()).width((column - 4.0) / 3.0).show(ui);
                app.change(&e, &format!("Change {}", name.to_lowercase()), |p| put(p, &ids, at, &[(channel, v)]));
            }
        });
    });
}

fn sliders(app: &mut App, ui: &mut Ui, id: ClipId, title: &str, props: &[Prop]) {
    let Some(c) = app.ed.project().seq().clip(id) else { return };
    let src = c.source_time(app.playhead.clamp(c.start, c.end()));
    let values: Vec<f64> = props.iter().map(|&p| c.props.at(p, src)).collect();
    let changed = props.iter().zip(&values).any(|(p, v)| *v != p.default());
    let shown = w::Section::new(title).changed(changed).show(ui, |ui| {
        for (&prop, mut v) in props.iter().zip(values.iter().copied()) {
            let meta = prop.meta();
            let (ids, at) = (targets(app), app.playhead);
            w::row(ui, meta.name, |ui| {
                let e = w::slider(ui, &mut v, meta);
                app.change(&e, &format!("Change {}", meta.name.to_lowercase()), |p| put(p, &ids, at, &[(prop, v)]));
            });
        }
    });
    if shown.reset {
        let (ids, at) = (targets(app), app.playhead);
        let defaults: Vec<(Prop, f64)> = props.iter().map(|&p| (p, p.default())).collect();
        app.ed.edit(&format!("Reset {}", title.to_lowercase()), |p| put(p, &ids, at, &defaults));
    }
}

fn list_luts(app: &mut App) {
    let Some(folder) = app.ui.color.lut_folder.clone() else { return };
    if app.ui.color.luts.as_ref().is_some_and(|l| l.0 == folder) {
        return;
    }
    app.ui.color.luts = Some((folder.clone(), vec![]));
    let remote = app.remote();
    std::thread::spawn(move || {
        let mut files: Vec<PathBuf> = std::fs::read_dir(&folder)
            .into_iter()
            .flatten()
            .filter_map(|e| Some(e.ok()?.path()))
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("cube")))
            .collect();
        files.sort();
        remote.run(move |app| app.ui.color.luts = Some((folder, files)));
        remote.repaint();
    });
}

fn lut(app: &mut App, ui: &mut Ui, id: ClipId) {
    list_luts(app);
    let Some(c) = app.ed.project().seq().clip(id) else { return };
    let used = c.effects.iter().find(|e| e.kind == EffectKind::Lut).cloned();
    let files = app.ui.color.luts.as_ref().map(|l| l.1.clone()).unwrap_or_default();
    let name = |p: &PathBuf| p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    w::Section::new("LUT").changed(used.is_some()).show(ui, |ui| {
        w::row(ui, "Folder", |ui| {
            let text = app.ui.color.lut_folder.as_ref().map_or("Choose…".to_owned(), name);
            if w::Btn::new(&text).icon(Icon::Folder).small().show(ui).clicked() {
                app.ask_folder("lut", "Folder with .cube files", |app, f| app.ui.color.lut_folder = Some(f));
            }
        });
        w::row(ui, "Look up table", |ui| {
            let chosen = used.as_ref().and_then(|e| e.file.as_ref()).map_or("None".to_owned(), name);
            let now = used.as_ref().and_then(|e| files.iter().position(|f| Some(f) == e.file.as_ref()));
            let pick = now.map_or(0, |i| i + 1);
            let text = |i: usize| if i == 0 { "None".to_owned() } else { name(&files[i - 1]) };
            if let Some(pick) = w::Combo::new(&chosen).name("Look up table").search("Search").show(ui, Some(pick), files.len() + 1, text) {
                let file = pick.checked_sub(1).map(|i| files[i].clone());
                each(app, "Change LUT", |c| {
                    c.effects.retain(|e| e.kind != EffectKind::Lut);
                    if let Some(file) = &file {
                        c.effects.push(Effect { file: Some(file.clone()), ..Effect::new(EffectKind::Lut) });
                    }
                });
            }
        });
        if let Some(e) = used.as_ref() {
            let meta = &EffectKind::Lut.meta().params[0];
            let mut v = e.params.first().map_or(meta.default, |p| p.value);
            let ids = targets(app);
            w::row(ui, meta.name, |ui| {
                let edit = w::slider(ui, &mut v, meta);
                app.change(&edit, "Change LUT amount", |p| {
                    for &id in &ids {
                        let Some(c) = p.seq_mut().clip_mut(id) else { continue };
                        for e in c.effects.iter_mut().filter(|e| e.kind == EffectKind::Lut) {
                            if let Some(p) = e.params.first_mut() {
                                p.value = v;
                            }
                        }
                    }
                });
            });
        }
    });
}

fn grade_page(app: &mut App, ui: &mut Ui, id: ClipId) {
    use Prop::*;
    let width = ui.available_width();
    // wheels beside the sliders when there is room, else above them
    let beside = width > 720.0;
    // a second column of sliders in a wide panel, so that most of them are in view
    let (columns, one) = if width > 1080.0 { (2, 290.0) } else { (1, 310.0) };
    let room = if beside { width - columns as f32 * one } else { width };
    let side = ((room - 48.0) / 3.0).clamp(72.0, 190.0).min((ui.available_height() - 84.0).max(72.0));
    let column = side.max(COLUMN);
    let all_wheels = |app: &mut App, ui: &mut Ui| {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            ui.add_space(((room - 3.0 * column - 32.0) / 2.0 - 8.0).max(0.0));
            for k in 0..3 {
                wheel(app, ui, id, k, side);
            }
        });
    };
    let tone = |app: &mut App, ui: &mut Ui| {
        let tone = [Exposure, Brightness, Contrast, Highlights, Shadows, Whites, Blacks];
        sliders(app, ui, id, "Tone", &tone);
    };
    let more = |app: &mut App, ui: &mut Ui| {
        sliders(app, ui, id, "Colour", &[Temperature, Tint, Saturation, Vibrance, Hue]);
        sliders(app, ui, id, "Detail", &[Sharpen, Vignette, Grain]);
        lut(app, ui, id);
    };
    let both = |app: &mut App, ui: &mut Ui| {
        w::body(ui, "color sliders", |ui| {
            tone(app, ui);
            more(app, ui);
        });
    };
    if beside {
        let (right, left) = w::cut_right(ui.available_rect_before_wrap(), columns as f32 * one);
        w::at(ui, left, |ui| {
            ui.add_space(4.0);
            all_wheels(app, ui);
        });
        ui.painter().vline(right.left(), right.y_range(), Stroke::new(1.0, theme(ui).line_soft));
        if columns == 2 {
            let (a, b) = w::cut_left(right, one);
            w::at(ui, a, |ui| w::body(ui, "color tone", |ui| tone(app, ui)));
            ui.painter().vline(b.left(), right.y_range(), Stroke::new(1.0, theme(ui).line_soft));
            w::at(ui, b, |ui| w::body(ui, "color more", |ui| more(app, ui)));
        } else {
            w::at(ui, right, |ui| both(app, ui));
        }
    } else {
        all_wheels(app, ui);
        both(app, ui);
    }
}

/// A look as listed: name, numbers, whether it is an own one.
type Shown = (String, Vec<(Prop, f64)>, bool);

fn looks_page(app: &mut App, ui: &mut Ui, id: ClipId) {
    let own = own_looks(app).clone();
    let mut strength = app.ui.color.strength.unwrap_or(100.0);
    let meta = qedit_core::Meta { unit: qedit_core::Unit::Percent, ..w::number(100.0, 0.0, 150.0) };
    let builtin = LOOKS.iter().map(|l| (l.0.to_owned(), l.1.to_vec(), false));
    let all: Vec<Shown> =
        builtin.chain(own.into_iter().map(|l| (l.name, l.values, true))).collect();
    let apply = |app: &mut App, values: &[(Prop, f64)], strength: f64| {
        each(app, "Apply look", |c| grade::apply_look(&mut c.props, values, strength));
    };
    w::toolbar(ui, |ui| {
        let strip = egui::vec2(320.0, ui.available_height());
        let layout = egui::Layout::left_to_right(egui::Align::Center);
        let e = ui.allocate_ui_with_layout(strip, layout, |ui| w::row(ui, "Strength", |ui| w::slider(ui, &mut strength, &meta))).inner;
        if e.changed {
            app.ui.color.strength = Some(strength);
            if let Some(l) = all.iter().find(|l| Some(&l.0) == app.ui.color.look.as_ref()) {
                apply(app, &l.1, strength);
            }
        }
        if w::Btn::new("Save look").icon(Icon::Plus).help("Keep this clip's colours as a look").show(ui).clicked() {
            save_look(app);
        }
    });
    let project = app.ed.project().clone();
    let Some((t_at, src)) = moment(app, id, true) else { return };
    let Some(one) = solo(&project, id, false) else { return };
    let t = theme(ui);
    let frame = ui.ctx().cumulative_frame_nr();
    let lab = lab::lab(app);
    let (w_px, h_px) = size(&project, 90);
    w::body(ui, "looks", |ui| {
        let gap = 8.0;
        let columns = ((ui.available_width() + gap) / (128.0 + gap)).floor().max(1.0) as usize;
        let tile = (ui.available_width() - gap * (columns - 1) as f32) / columns as f32;
        let high = tile * h_px as f32 / w_px as f32;
        ui.spacing_mut().item_spacing = vec2(gap, gap);
        let mut drawn = 0;
        for row in all.chunks(columns) {
            ui.horizontal(|ui| {
                for (name, values, mine) in row {
                    let (rect, r) = ui.allocate_exact_size(vec2(tile, high + 18.0), Sense::click());
                    if !ui.is_rect_visible(rect) {
                        continue;
                    }
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
                    let (pic, label) = w::cut_top(rect, high);
                    ui.painter().rect_filled(pic, theme::RADIUS_BIG, t.input);
                    if let Some(lab) = &lab {
                        let slot = format!("look {name}");
                        let mut lab = lab.lock();
                        let sig = lab::sig((std::sync::Arc::as_ptr(&project) as usize, id.0, src.0, format!("{values:?}")));
                        // one or two new pictures in a frame, the rest follow
                        if drawn < 3 && lab.fresh(&slot, sig).is_none() {
                            let mut shown = one.clone();
                            if let Some(c) = shown.seq_mut().clip_mut(id) {
                                grade::apply_look(&mut c.props, values, 100.0);
                            }
                            let before = lab.get(&slot).map(|p| p.0);
                            lab.show(ui.ctx(), &slot, &shown, t_at, (w_px, h_px), sig);
                            if before.is_none() {
                                drawn += 1;
                                lab.tile_frame = frame;
                                ui.ctx().request_repaint();
                            }
                        }
                        if let Some((tex, _)) = lab.get(&slot) {
                            ui.painter().image(tex, pic.shrink(2.0), whole(), egui::Color32::WHITE);
                        }
                    }
                    let chosen = app.ui.color.look.as_ref() == Some(name);
                    if chosen || r.hovered() || r.has_focus() {
                        let ring = Stroke::new(if chosen { 2.0 } else { 1.0 }, if chosen { t.accent } else { t.dim });
                        ui.painter().rect_stroke(pic, theme::RADIUS_BIG, ring, StrokeKind::Inside);
                    }
                    let color = if chosen || r.hovered() { t.text } else { t.dim };
                    w::text_in(ui.painter(), label, name, theme::small(), color, egui::Align::Center);
                    if r.clicked() {
                        app.ui.color.look = Some(name.clone());
                        apply(app, values, strength);
                    }
                    if *mine {
                        r.context_menu(|ui| {
                            if w::MenuItem::new("Delete look").danger().show(ui).clicked() {
                                own_looks(app).retain(|l| &l.name != name);
                                keep_looks(app);
                            }
                        });
                    }
                }
            });
        }
    });
}

fn compare_page(app: &mut App, ui: &mut Ui, id: ClipId) {
    let stills: Vec<(String, egui::TextureId)> =
        app.ui.color.stills.iter().map(|s| (s.name.clone(), s.texture.id())).collect();
    let against = app.ui.color.against.filter(|&i| i < stills.len()).map_or(0, |i| i + 1);
    w::toolbar(ui, |ui| {
        ui.label("Compare with");
        let text = |i: usize| if i == 0 { "Before grading".to_owned() } else { stills[i - 1].0.clone() };
        let chosen = text(against);
        if let Some(against) = w::Combo::new(&chosen).name("Compare with").show(ui, Some(against), stills.len() + 1, text) {
            app.ui.color.against = against.checked_sub(1);
        }
        commands::cmd_text_button(ui, app, "color-still", "Grab still");
        let can = app.ui.color.against.is_some();
        if w::Btn::new("Match to still").enabled(can).help("Grade this clip to look like the still").show(ui).clicked()
            && let Some(to) = app.ui.color.against.and_then(|i| app.ui.color.stills.get(i)).map(|s| s.stats)
        {
            match source_stats(app, id) {
                Some(from) => set_wheels(app, "Match colour", grade::matching(&from, &to)),
                None => app.toasts.info("The picture is still being read; try again in a moment."),
            }
        }
    });
    let (rect, r) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Comparison"));
    let project = app.ed.project();
    let aspect = project.seq().width as f32 / project.seq().height.max(1) as f32;
    let high = (rect.height() - 8.0).min((rect.width() - 8.0) / aspect).max(1.0);
    let pic = Rect::from_center_size(rect.center(), vec2(high * aspect, high));
    let after = clip_picture(app, "after", id, true, 360);
    let before = match app.ui.color.against.and_then(|i| stills.get(i)) {
        Some(s) => Some(s.1),
        None => clip_picture(app, "before", id, false, 360),
    };
    let t = theme(ui);
    let (Some(after), Some(before)) = (after, before) else {
        w::text_in(ui.painter(), rect, "No picture without a graphics card", theme::body(), t.faint, egui::Align::Center);
        return;
    };
    if (r.dragged() || r.clicked())
        && let Some(at) = r.interact_pointer_pos()
    {
        app.ui.color.split = Some(((at.x - pic.left()) / pic.width()).clamp(0.0, 1.0));
    }
    let split = app.ui.color.split.unwrap_or(0.5);
    let x = pic.left() + pic.width() * split;
    let (left, right) = (Rect::from_min_max(pic.min, pos2(x, pic.bottom())), Rect::from_min_max(pos2(x, pic.top()), pic.max));
    let uv = |from: f32, to: f32| Rect::from_min_max(pos2(from, 0.0), pos2(to, 1.0));
    ui.painter().image(before, left, uv(0.0, split), egui::Color32::WHITE);
    ui.painter().image(after, right, uv(split, 1.0), egui::Color32::WHITE);
    ui.painter().vline(x, pic.y_range(), Stroke::new(1.5, t.text));
    ui.painter().circle_filled(pos2(x, pic.center().y), 5.0, t.text);
}

/// Draws the panel into `ui`, which fills it.
pub fn show(app: &mut App, ui: &mut Ui) {
    carry_out(app);
    let Some(id) = current(app) else {
        let text = "Select a clip on a video track, or move the playhead onto one.";
        commands::empty(ui, app, Icon::ColorWheels, "No clip to grade", text, "import");
        return;
    };
    let tabs = [(Tab::Grade, "Grade"), (Tab::Looks, "Looks"), (Tab::Compare, "Compare")];
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), STRIP + 10.0), Sense::hover());
    let layout = egui::Layout::left_to_right(egui::Align::Center);
    let mut bar = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(6.0, 0.0))).layout(layout));
    w::segmented(&mut bar, &mut app.ui.color.tab, &tabs);
    bar.add_space(6.0);
    strip(app, &mut bar);
    w::separator(ui);
    match app.ui.color.tab {
        Tab::Grade => grade_page(app, ui, id),
        Tab::Looks => looks_page(app, ui, id),
        Tab::Compare => compare_page(app, ui, id),
    }
}

/// Buttons at the right end of the panel's header, from right to left.
pub fn header(app: &mut App, ui: &mut Ui) {
    for id in ["color-reset", "color-still", "color-before", "color-auto"] {
        commands::cmd_button_small(ui, app, id);
    }
}

fn has_clip(app: &App) -> bool {
    app.start.is_none() && current(app).is_some()
}

/// Something that needs the current frame: done when the panel has it.
fn want(app: &mut App, wanted: Wanted) {
    app.ui.color.wanted = Some(wanted);
    app.dock.show_panel(crate::panels::Panel::Color);
}

fn paste(app: &mut App) {
    let Some(g) = app.ui.color.copied.clone() else { return };
    each(app, "Paste grade", |c| g.put(&mut c.props, &mut c.effects));
}

/// Commands of this panel.
pub const CMDS: &[Cmd] = &[
    Cmd {
        id: "color-auto",
        name: "Auto colour",
        help: "Balances brightness and colour from the current picture, gently.",
        menu: "Clip/Colour",
        at: 500,
        icon: Some(Icon::ColorWheels),
        keys: &["Ctrl+Alt+A"],
        on: has_clip,
        run: |app| want(app, Wanted::Auto),
        ..Cmd::NEW
    },
    Cmd {
        id: "color-before",
        name: "Show before",
        help: "Shows the picture without its grade; holding \\ does it for a moment.",
        menu: "Clip/Colour",
        at: 501,
        icon: Some(Icon::Eye),
        keys: &["Shift+D"],
        checked: Some(|app| app.ui.color.before),
        run: |app| app.ui.color.before = !app.ui.color.before,
        ..Cmd::NEW
    },
    Cmd {
        id: "color-still",
        name: "Grab still",
        help: "Keeps the current picture to compare and match other clips with.",
        menu: "Clip/Colour",
        at: 502,
        icon: Some(Icon::Image),
        keys: &["Ctrl+Alt+S"],
        on: has_clip,
        run: |app| want(app, Wanted::Grab),
        ..Cmd::NEW
    },
    Cmd {
        id: "color-copy",
        name: "Copy grade",
        help: "Copies the colours and LUT of the current clip.",
        menu: "Clip/Colour",
        at: 600,
        keys: &["Ctrl+Alt+G"],
        on: has_clip,
        run: |app| {
            let c = current(app).and_then(|id| app.ed.project().seq().clip(id));
            app.ui.color.copied = c.map(|c| Grading::of(&c.props, &c.effects));
        },
        ..Cmd::NEW
    },
    Cmd {
        id: "color-paste",
        name: "Paste grade",
        help: "Puts the copied colours on the selected clips.",
        menu: "Clip/Colour",
        at: 601,
        keys: &["Ctrl+Shift+Alt+G"],
        on: |app| has_clip(app) && app.ui.color.copied.is_some(),
        run: paste,
        ..Cmd::NEW
    },
    Cmd {
        id: "color-to-next",
        name: "Copy grade to next clip",
        help: "Puts this clip's colours on the one after it and goes there.",
        menu: "Clip/Colour",
        at: 602,
        keys: &["Ctrl+Shift+Alt+N"],
        on: |app| has_clip(app) && current(app).and_then(|id| next_clip(app, id)).is_some(),
        run: |app| {
            let Some(id) = current(app) else { return };
            let Some(next) = next_clip(app, id) else { return };
            let Some(c) = app.ed.project().seq().clip(id) else { return };
            app.ui.color.copied = Some(Grading::of(&c.props, &c.effects));
            go_to(app, next);
            paste(app);
        },
        ..Cmd::NEW
    },
    Cmd {
        id: "color-reset",
        name: "Reset grade",
        help: "Takes all colour changes and the LUT off the selected clips.",
        menu: "Clip/Colour",
        at: 700,
        icon: Some(Icon::Reset),
        on: has_clip,
        run: |app| each(app, "Reset grade", |c| Grading::default().put(&mut c.props, &mut c.effects)),
        ..Cmd::NEW
    },
];

/// Whether one of the common commands makes sense while this panel is the active one.
pub fn can(_app: &App, _what: Action) -> bool {
    false
}

/// Carries it out; only called if [`can`] says so.
pub fn act(_app: &mut App, _what: Action) {}
