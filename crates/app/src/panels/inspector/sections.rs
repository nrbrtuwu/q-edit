//! The sections of the video and audio pages, and the page of a selected transition.
use super::keys::{self, Num};
use super::{caption, ramp, source_at};
use crate::App;
use crate::dialogs::treat;
use crate::icons::Icon;
use crate::panels::timeline::change_transition;
use crate::panels::timeline::pace::{EASES, PACES, pace};
use crate::selection::Edge;
use crate::theme::{self, theme};
use crate::widgets as w;
use egui::{Pos2, Sense, Shape, Stroke, Ui, pos2, vec2};
use qedit_core::{
    Backdrop, Between, Blend, BlurOf, Clip, ClipId, Color, Group, HideStyle, MediaKind, Meta, Project, Prop, Source, TREATMENTS,
    Time, TrackKind, Transition, TransitionKind, Unit, edit, treatment_of,
};

fn clips(app: &App, ids: &[ClipId]) -> Vec<Clip> {
    let s = app.ed.project().seq();
    ids.iter().filter_map(|&id| s.clip(id)).cloned().collect()
}

fn each(app: &mut App, ids: &[ClipId], label: &str, f: impl Fn(&mut Clip)) {
    app.ed.edit(label, |p| {
        for &id in ids {
            if let Some(c) = p.seq_mut().clip_mut(id) {
                f(c);
            }
        }
    });
}

/// each() for a control that is dragged.
fn drag_each(app: &mut App, e: &w::Edit, ids: &[ClipId], label: &str, f: impl Fn(&mut Clip)) {
    app.change(e, label, |p| {
        for &id in ids {
            if let Some(c) = p.seq_mut().clip_mut(id) {
                f(c);
            }
        }
    });
}

/// A section of rows for properties; its reset button puts all of them back.
fn section(
    app: &mut App,
    ui: &mut Ui,
    title: &str,
    ids: &[ClipId],
    props: &[Prop],
    closed: bool,
    f: impl FnOnce(&mut App, &mut Ui),
) {
    let changed = clips(app, ids).iter().any(|c| props.iter().any(|&p| !c.props.is_default(p)));
    let mut s = w::Section::new(title).changed(changed);
    if closed {
        s = s.closed();
    }
    if s.show(ui, |ui| f(app, ui)).reset {
        let nums: Vec<Num> = props.iter().map(|&p| Num::Prop(p)).collect();
        keys::reset(app, ids, &nums);
    }
}

fn rows(app: &mut App, ui: &mut Ui, ids: &[ClipId], props: &[Prop]) {
    for &p in props {
        keys::number(app, ui, ids, Num::Prop(p), p.meta().name);
    }
}

/// Size of the clip's picture in pixels of the sequence at 100 % zoom (fitted into the frame), and of the file.
fn picture_size(app: &App, c: &Clip) -> Option<((f64, f64), (f64, f64))> {
    let p = app.ed.project();
    let frame = (p.seq().width as f64, p.seq().height as f64);
    let info = &p.media(c.media()?)?.info;
    let (w, h) = (info.width as f64, info.height as f64);
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let fit = (frame.0 / w).min(frame.1 / h);
    Some(((w * fit, h * fit), (w, h)))
}

/// Zoom that makes the picture fill the frame, or shows it in its own size.
fn zoom_for(frame: (f64, f64), fitted: (f64, f64), own: (f64, f64), original: bool) -> f64 {
    if original {
        own.0 / fitted.0 * 100.0
    } else {
        (frame.0 / fitted.0).max(frame.1 / fitted.1) * 100.0
    }
}

/// Position that puts the picture against an edge of the frame: -1, 0 or 1 per direction.
fn aligned(frame: f64, size: f64, side: i8) -> f64 {
    (side as f64 * (frame - size) / 2.0).round()
}

fn transform(app: &mut App, ui: &mut Ui, ids: &[ClipId], lead: &Clip) {
    use Prop::*;
    let t = theme(ui);
    let all = [PosX, PosY, Zoom, ScaleX, ScaleY, Rotation, AnchorX, AnchorY];
    section(app, ui, "Transform", ids, &all, false, |app, ui| {
        rows(app, ui, ids, &[PosX, PosY, Zoom]);
        let stretched = |c: &Clip| !c.props.is_default(ScaleX) || !c.props.is_default(ScaleY);
        // a slider must not go away while it is dragged, also not when it gets to 100 %
        let was = app.ed.before().and_then(|p| p.seq().clip(lead.id)).is_some_and(stretched);
        let mut separate = app.ui.inspector.unlinked || stretched(lead) || was;
        w::row(ui, "", |ui| {
            if w::check(ui, &mut separate, "Separate width and height").changed() {
                app.ui.inspector.unlinked = separate;
                if !separate {
                    keys::reset(app, ids, &[Num::Prop(ScaleX), Num::Prop(ScaleY)]);
                }
            }
        });
        if separate {
            rows(app, ui, ids, &[ScaleX, ScaleY]);
        }
        keys::number(app, ui, ids, Num::Prop(Rotation), "Rotation");
        let at = source_at(app, lead);
        let mut angle = lead.props.at(Rotation, at);
        w::row(ui, "", |ui| {
            let e = w::dial(ui, &mut angle, 36.0);
            drag_each(app, &e, ids, "Change rotation", |c| {
                let t = c.source_time(app_time(c, lead, at));
                c.props.set(Rotation, t, angle);
            });
            for (icon, name, horizontal, on) in [
                (Icon::FlipH, "Flip left to right", true, lead.flip_h),
                (Icon::FlipV, "Flip upside down", false, lead.flip_v),
            ] {
                if w::IconBtn::new(icon, name).on(on).show(ui).clicked() {
                    each(app, ids, "Flip", |c| {
                        if horizontal { c.flip_h = !on } else { c.flip_v = !on }
                    });
                }
            }
        });
        rows(app, ui, ids, &[AnchorX, AnchorY]);
        anchor_grid(app, ui, ids, lead);
        let Some((fitted, own)) = picture_size(app, lead) else { return };
        let s = app.ed.project().seq();
        let frame = (s.width as f64, s.height as f64);
        w::row(ui, "Size", |ui| {
            for (text, zoom) in [
                ("Fit", 100.0),
                ("Fill", zoom_for(frame, fitted, own, false)),
                ("Original", zoom_for(frame, fitted, own, true)),
            ] {
                if w::Btn::new(text).small().show(ui).clicked() {
                    keys::reset(app, ids, &[PosX, PosY, ScaleX, ScaleY, Zoom].map(Num::Prop));
                    each(app, ids, "Change size", |c| c.props.set(Zoom, c.offset, zoom));
                }
            }
        });
        let at = source_at(app, lead);
        let zoom = lead.props.at(Zoom, at) / 100.0;
        let size = (
            fitted.0 * zoom * lead.props.at(ScaleX, at) / 100.0,
            fitted.1 * zoom * lead.props.at(ScaleY, at) / 100.0,
        );
        for (label, x_axis, names) in [
            ("Align", true, ["Left", "Centre", "Right"]),
            ("", false, ["Top", "Middle", "Bottom"]),
        ] {
            w::row(ui, label, |ui| {
                for (i, name) in names.into_iter().enumerate() {
                    if w::Btn::new(name).small().show(ui).clicked() {
                        // y points up
                        let (prop, v) = if x_axis {
                            (PosX, aligned(frame.0, size.0, i as i8 - 1))
                        } else {
                            (PosY, aligned(frame.1, size.1, 1 - i as i8))
                        };
                        each(app, ids, "Align", |c| {
                            let t = c.source_time(app_time(c, lead, at));
                            c.props.set(prop, t, v);
                        });
                    }
                }
            });
        }
        let _ = t;
    });
}

/// The timeline time that stands for the playhead in clip `c`, given the source time in the leading clip.
fn app_time(c: &Clip, lead: &Clip, at: Time) -> Time {
    lead.timeline_time(at).clamp(c.start, c.end())
}

/// Nine places the clip can turn and grow around.
fn anchor_grid(app: &mut App, ui: &mut Ui, ids: &[ClipId], lead: &Clip) {
    let t = theme(ui);
    let at = source_at(app, lead);
    let now = (lead.props.at(Prop::AnchorX, at), lead.props.at(Prop::AnchorY, at));
    w::row(ui, "", |ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(48.0, 48.0), Sense::hover());
        ui.painter().rect_stroke(rect.shrink(8.0), 0.0, Stroke::new(1.0, t.line), egui::StrokeKind::Middle);
        let names = ["top left", "top", "top right", "left", "centre", "right", "bottom left", "bottom", "bottom right"];
        for (i, name) in names.into_iter().enumerate() {
            let (col, row) = ((i % 3) as f32, (i / 3) as f32);
            let at_point = rect.min + vec2(8.0 + 16.0 * col, 8.0 + 16.0 * row);
            let value = (-50.0 + 50.0 * col as f64, 50.0 - 50.0 * row as f64);
            let hit = egui::Rect::from_center_size(at_point, vec2(16.0, 16.0));
            let r = ui.interact(hit, ui.scope_id().with(("anchor", i)), Sense::click());
            let label = format!("Anchor {name}");
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
            let chosen = now == value;
            let color = if chosen { t.accent } else if r.hovered() { t.text } else { t.faint };
            ui.painter().circle_filled(at_point, if chosen { 4.0 } else { 2.5 }, color);
            if r.on_hover_text(label.clone()).clicked() {
                each(app, ids, "Move anchor", |c| {
                    let t = c.source_time(app_time(c, lead, at));
                    c.props.set(Prop::AnchorX, t, value.0);
                    c.props.set(Prop::AnchorY, t, value.1);
                });
            }
        }
    });
}

fn seconds(max: f64) -> Meta {
    Meta { unit: Unit::Seconds, decimals: 2, step: 0.05, ..w::number(0.0, 0.0, max.max(0.05)) }
}

/// Fade in and out of picture or sound.
fn fades(app: &mut App, ui: &mut Ui, ids: &[ClipId], lead: &Clip) {
    for (label, start) in [("Fade in", true), ("Fade out", false)] {
        let dur = if start { lead.fade_in } else { lead.fade_out };
        let mut v = dur.secs();
        w::Row::new(label).changed(dur != Time::ZERO).show(ui, |ui| {
            let e = w::slider(ui, &mut v, &seconds(lead.dur.secs()));
            drag_each(app, &e, ids, "Change fade", |c| {
                let d = Time::from_secs(v).min(c.dur);
                if start { c.fade_in = d } else { c.fade_out = d }
            });
        });
    }
}

/// Kind, length and ease of the transition at one end of the clips.
fn transition_rows(app: &mut App, ui: &mut Ui, ids: &[ClipId], lead: &Clip, start: bool) {
    let now = if start { lead.trans_in } else { lead.trans_out };
    let label = if start { "Comes in" } else { "Leaves" };
    let set = move |c: &mut Clip, t: Option<Transition>| {
        let t = t.map(|t| Transition { dur: t.dur.min(c.dur), ..t });
        if start { c.trans_in = t } else { c.trans_out = t }
    };
    let selected = now.map_or(0, |t| t.kind as usize + 1);
    let n = TransitionKind::ALL.len() + 1;
    let name = |i: usize| if i == 0 { "No transition".into() } else { TransitionKind::ALL[i - 1].2.into() };
    let dur = Time::from_secs(app.settings.editing.transition);
    w::Row::new(label).changed(now.is_some()).show(ui, |ui| {
        let current: String = name(selected);
        if let Some(i) = w::Combo::new(&current).search("Search transitions").show(ui, Some(selected), n, name) {
            let new = i.checked_sub(1).map(|i| {
                let kind = TransitionKind::ALL[i].0;
                match now {
                    // a movement chosen by hand stays
                    Some(was) if was.ease != was.kind.ease() => Transition { kind, ..was },
                    Some(was) => Transition { kind, ease: kind.ease(), ..was },
                    None => Transition { kind, dur, ease: kind.ease() },
                }
            });
            each(app, ids, "Change transition", |c| set(c, new));
        }
    });
    let Some(mut tr) = now else { return };
    // length and movement go to the linked sound too, as on the timeline
    let change = |p: &mut Project, f: &dyn Fn(&mut Transition)| {
        for &clip in ids {
            change_transition(p, Edge { clip, start }, f);
        }
    };
    w::row(ui, "Speed", |ui| {
        let now = pace(tr.dur);
        let name = now.map_or_else(|| "Own".to_owned(), |i| PACES[i].1.to_owned());
        let text = |i: usize| format!("{} ({} s)", PACES[i].1, PACES[i].0);
        if let Some(i) = w::Combo::new(&name).show(ui, now, PACES.len(), text) {
            let d = app.fps().round(Time::from_secs(PACES[i].0));
            app.ed.edit("Change transition speed", |p| change(p, &|t| t.dur = d));
        }
    });
    let mut v = tr.dur.secs();
    w::row(ui, "Length", |ui| {
        let e = w::slider(ui, &mut v, &seconds(lead.dur.secs().min(5.0)));
        tr.dur = Time::from_secs(v).max(app.fps().frame_dur());
        app.change(&e, "Change transition speed", |p| change(p, &|t| t.dur = tr.dur));
    });
    let mut ease = tr.ease;
    w::row(ui, "Movement", |ui| {
        if w::combo(ui, &mut ease, &EASES).changed() {
            app.ed.edit("Change transition", |p| change(p, &|t| t.ease = ease));
        }
    });
}

/// The page of a transition picked on the timeline.
pub(super) fn transition_page(app: &mut App, ui: &mut Ui) {
    let Some(edge) = app.sel.transition else { return };
    let ids = [edge.clip];
    let Some(lead) = clips(app, &ids).pop() else { return };
    w::Section::new("Transition").show(ui, |ui| {
        transition_rows(app, ui, &ids, &lead, edge.start);
        let now = if edge.start { lead.trans_in } else { lead.trans_out };
        if let Some(now) = now {
            ui.add_space(4.0);
            w::row(ui, "All others", |ui| {
                if w::Btn::new("Same speed").small().help("All transitions get this length and movement.").show(ui).clicked() {
                    app.ed.edit("Change speed of transitions", |p| {
                        edit::change_transitions(p, None, |t| (t.dur, t.ease) = (now.dur, now.ease))
                    });
                }
                if w::Btn::new("Same transition").small().help("All transitions become this one.").show(ui).clicked() {
                    app.ed.edit("Same transition everywhere", |p| edit::change_transitions(p, None, |t| *t = now));
                }
            });
            w::row(ui, "New ones", |ui| {
                let s = &mut app.settings.editing;
                let same = s.default_transition == now.kind && (s.transition - now.dur.secs()).abs() < 0.021;
                let help = "Ctrl+T adds this transition with this length from now on.";
                if w::Btn::new("Use for new ones").small().enabled(!same).help(help).show(ui).clicked() {
                    (s.default_transition, s.transition) = (now.kind, now.dur.secs());
                }
            });
        }
        w::row(ui, "", |ui| {
            if w::Btn::new("Remove transition").icon(Icon::Delete).show(ui).clicked() {
                each(app, &ids, "Remove transition", |c| {
                    if edge.start { c.trans_in = None } else { c.trans_out = None }
                });
            }
        });
    });
}

fn speed(app: &mut App, ui: &mut Ui, ids: &[ClipId], lead: &Clip) {
    if !matches!(lead.source, Source::Media { .. } | Source::Sequence { .. }) {
        return;
    }
    // a picture and its sound have to stay in step
    let ids = &ramp::with_linked(app, ids)[..];
    let changed = lead.speed != 1.0 || lead.reversed || !lead.ramp.is_empty();
    let out = w::Section::new("Speed").changed(changed).show(ui, |ui| {
        let meta = Meta { unit: Unit::Percent, decimals: 1, ..w::number(100.0, 10.0, 1000.0) };
        let mut percent = lead.speed * 100.0;
        let keep = lead.keep_pitch;
        w::Row::new("Speed").changed(lead.speed != 1.0).show(ui, |ui| {
            let e = w::slider(ui, &mut percent, &meta);
            // from how it was when the drag began, or each movement would add to the last
            if e.started {
                app.ed.begin("Change speed");
            }
            if e.changed && !app.drag_cancelled() {
                app.ed.begin("Change speed");
                app.ed.restart();
                let smooth = app.settings.editing.smooth_slow;
                app.ed.live(|p| {
                    edit::smooth_when_slowed(p, ids, smooth, |p| edit::set_speed(p, ids, percent / 100.0, keep, true));
                });
            }
            if e.ended {
                app.ed.end();
            }
        });
        ramp::rows(app, ui, ids, lead);
        let fps = app.fps();
        w::row(ui, "Length", |ui| ui.label(qedit_core::timecode(lead.dur, fps)));
        let (mut reversed, mut keep) = (lead.reversed, lead.keep_pitch);
        w::row(ui, "", |ui| {
            if w::check(ui, &mut reversed, "Play backwards").changed() {
                app.ed.edit("Reverse", |p| edit::reverse(p, ids));
            }
        });
        w::row(ui, "", |ui| {
            if w::check(ui, &mut keep, "Keep the pitch of the sound").changed() {
                each(app, ids, "Keep pitch", |c| c.keep_pitch = keep);
            }
        });
        smooth(app, ui, ids, lead);
    });
    if out.reset {
        app.ed.edit("Reset speed", |p| {
            edit::set_ramp(p, ids, true, |_| vec![]);
            edit::set_speed(p, ids, 1.0, true, true);
            if lead.reversed {
                edit::reverse(p, ids);
            }
        });
    }
}

/// Whether a clip shows a video, so that there is something between its pictures.
fn is_video(app: &App, c: &Clip) -> bool {
    let p = app.ed.project();
    let seen = p.seq().find(c.id).is_some_and(|(t, _)| t.kind == TrackKind::Video);
    seen && c.media().and_then(|m| p.media(m)).is_some_and(|m| m.kind == MediaKind::Video)
}

fn smooth(app: &mut App, ui: &mut Ui, ids: &[ClipId], lead: &Clip) {
    if !is_video(app, lead) {
        return;
    }
    let mut way = lead.between;
    let help = "Makes the pictures that slow motion lacks. Blend fades from one to the next. Optical flow follows what moves \
                and is the smoothest, but needs a good graphics card. Clips that have a picture for every frame of the project stay \
                as they are.";
    w::Row::new("Smooth motion").changed(way != Between::Nearest).help(help).show(ui, |ui| {
        if w::segmented(ui, &mut way, &Between::ALL).changed() {
            each(app, ids, "Smooth slow motion", |c| c.between = way);
        }
    });
}

fn motion_blur(app: &mut App, ui: &mut Ui, ids: &[ClipId], lead: &Clip) {
    let video = is_video(app, lead);
    section(app, ui, "Motion blur", ids, &[Prop::MotionBlur], false, |app, ui| {
        rows(app, ui, ids, &[Prop::MotionBlur]);
        if !video {
            return;
        }
        let mut of = lead.blur_of;
        let help = "Animation blurs movement made here: keyframes, transitions and shaking. Video blurs what moves in the \
                    picture itself.";
        w::Row::new("Blur").changed(of != BlurOf::Made).help(help).show(ui, |ui| {
            if w::segmented(ui, &mut of, &BlurOf::ALL).changed() {
                each(app, ids, "Motion blur", |c| c.blur_of = of);
            }
        });
    });
}

fn hide_box(
app: &mut App, ui: &mut Ui, ids: &[ClipId], lead: &Clip) {
    let Source::Hide { style, ellipse, color } = lead.source else { return };
    section(app, ui, "Blur box", ids, &[Prop::BoxW, Prop::BoxH, Prop::Strength], false, |app, ui| {
        let set = |c: &mut Clip, s: HideStyle, e: bool, col: Color| {
            if let Source::Hide { style, ellipse, color } = &mut c.source {
                (*style, *ellipse, *color) = (s, e, col);
            }
        };
        let (mut s, mut e, mut col) = (style, ellipse, color);
        w::row(ui, "Hides with", |ui| {
            let kinds = [(HideStyle::Blur, "Blur"), (HideStyle::Pixels, "Pixels"), (HideStyle::Solid, "Colour")];
            if w::segmented(ui, &mut s, &kinds).changed() {
                each(app, ids, "Change blur box", |c| set(c, s, e, col));
            }
        });
        w::row(ui, "Shape", |ui| {
            if w::segmented(ui, &mut e, &[(false, "Rectangle"), (true, "Ellipse")]).changed() {
                each(app, ids, "Change blur box", |c| set(c, s, e, col));
            }
        });
        if s == HideStyle::Solid {
            let edit = w::row(ui, "Colour", |ui| w::swatch(ui, &mut col, "Box colour", true));
            drag_each(app, &edit, ids, "Change blur box", |c| set(c, s, e, col));
        }
        rows(app, ui, ids, &[Prop::BoxW, Prop::BoxH, Prop::Strength]);
    });
}

fn backdrop(app: &mut App, ui: &mut Ui, ids: &[ClipId], lead: &Clip) {
    if !matches!(lead.source, Source::Media { .. } | Source::Sequence { .. }) {
        return;
    }
    let mut s = w::Section::new("Backdrop").changed(lead.backdrop != Backdrop::None);
    if lead.backdrop == Backdrop::None {
        s = s.closed();
    }
    let out = s.show(ui, |ui| {
        let mut kind = match lead.backdrop {
            Backdrop::None => 0,
            Backdrop::Blur => 1,
            Backdrop::Color(_) => 2,
        };
        let mut color = if let Backdrop::Color(c) = lead.backdrop { c } else { Color::BLACK };
        w::row(ui, "Around it", |ui| {
            if w::segmented(ui, &mut kind, &[(0, "Nothing"), (1, "Blurred"), (2, "Colour")]).changed() {
                let b = [Backdrop::None, Backdrop::Blur, Backdrop::Color(color)][kind];
                each(app, ids, "Change backdrop", |c| c.backdrop = b);
            }
        });
        if kind == 2 {
            let e = w::row(ui, "Colour", |ui| w::swatch(ui, &mut color, "Backdrop colour", false));
            drag_each(app, &e, ids, "Change backdrop", |c| c.backdrop = Backdrop::Color(color));
        }
    });
    if out.reset {
        each(app, ids, "Reset backdrop", |c| c.backdrop = Backdrop::None);
    }
}

/// The video page.
pub(super) fn video(app: &mut App, ui: &mut Ui, ids: &[ClipId]) {
    use Prop::*;
    let Some(lead) = clips(app, ids).into_iter().next() else { return };
    let adjustment = lead.source == Source::Adjustment;
    // whoever has masks works on them
    if ids.len() == 1 && !lead.masks.is_empty() {
        super::masks::show(app, ui, &lead);
    }
    if !adjustment {
        hide_box(app, ui, ids, &lead);
        transform(app, ui, ids, &lead);
        if !matches!(lead.source, Source::Hide { .. }) {
            let crop = [CropL, CropR, CropT, CropB, CropSoft, Round];
            section(app, ui, "Crop", ids, &crop, true, |app, ui| rows(app, ui, ids, &crop));
        }
    }
    if ids.len() == 1 && lead.masks.is_empty() {
        super::masks::show(app, ui, &lead);
    }
    let changed = !lead.props.is_default(Opacity) || lead.blend != Blend::Normal;
    let out = w::Section::new("Composite").changed(changed).show(ui, |ui| {
        keys::number(app, ui, ids, Num::Prop(Opacity), "Opacity");
        let mut blend = lead.blend;
        w::Row::new("Blend").changed(blend != Blend::Normal).show(ui, |ui| {
            if w::combo(ui, &mut blend, &Blend::ALL).changed() {
                each(app, ids, "Change blend mode", |c| c.blend = blend);
            }
        });
    });
    if out.reset {
        keys::reset(app, ids, &[Num::Prop(Opacity)]);
        each(app, ids, "Reset blend mode", |c| c.blend = Blend::Normal);
    }
    let faded = lead.fade_in + lead.fade_out != Time::ZERO || lead.trans_in.is_some() || lead.trans_out.is_some();
    let out = w::Section::new("Fades and transitions").changed(faded).show(ui, |ui| {
        fades(app, ui, ids, &lead);
        transition_rows(app, ui, ids, &lead, true);
        transition_rows(app, ui, ids, &lead, false);
    });
    if out.reset {
        each(app, ids, "Remove fades", |c| {
            (c.fade_in, c.fade_out, c.trans_in, c.trans_out) = (Time::ZERO, Time::ZERO, None, None);
        });
    }
    speed(app, ui, ids, &lead);
    motion_blur(app, ui, ids, &lead);
    backdrop(app, ui, ids, &lead);
    if !adjustment {
        let closed = lead.props.is_default(SlowZoom);
        section(app, ui, "Slow zoom", ids, &[SlowZoom], closed, |app, ui| {
            keys::number(app, ui, ids, Num::Prop(SlowZoom), "Grows by");
        });
    }
    let colour = [Exposure, Contrast, Saturation, Temperature, Tint];
    let closed = !lead.props.any(Group::Color) && !adjustment;
    section(app, ui, "Colour", ids, &colour, closed, |app, ui| {
        rows(app, ui, ids, &colour);
        if app.dock.is_open(crate::panels::Panel::Scopes) {
            return;
        }
        w::row(ui, "", |ui| {
            if w::Btn::new("Show scopes").quiet().small().icon(Icon::Scopes).show(ui).clicked() {
                app.dock.show_panel(crate::panels::Panel::Scopes);
            }
        });
    });
}

/// Gain in decibels of the equaliser at a frequency: a low shelf, a wide middle band and a high shelf.
fn response(f: f32, low: f32, mid: f32, high: f32) -> f32 {
    let octaves = |of: f32| (f / of).log2();
    let shelf = |x: f32| 1.0 / (1.0 + (2.5 * x).exp());
    low * shelf(octaves(200.0)) + high * shelf(-octaves(4000.0)) + mid * (-(octaves(1000.0) / 1.5).powi(2)).exp()
}

fn curve(ui: &mut Ui, low: f64, mid: f64, high: f64) {
    let t = theme(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, theme::RADIUS, t.input);
    let inner = rect.shrink2(vec2(4.0, 4.0));
    let x_of = |f: f32| inner.left() + inner.width() * (f / 20.0).log10() / 3.0;
    for (f, name) in [(100.0, "100 Hz"), (1000.0, "1 kHz"), (10000.0, "10 kHz")] {
        p.vline(x_of(f), rect.y_range(), Stroke::new(1.0, t.line_soft));
        let at = pos2(x_of(f) + 3.0, rect.bottom() - 1.0);
        p.text(at, egui::Align2::LEFT_BOTTOM, name, theme::small(), t.faint);
    }
    p.hline(inner.x_range(), inner.center().y, Stroke::new(1.0, t.line));
    let points: Vec<Pos2> = (0..=120)
        .map(|i| {
            let f = 20.0 * 1000f32.powf(i as f32 / 120.0);
            let db = response(f, low as f32, mid as f32, high as f32);
            pos2(x_of(f), inner.center().y - db / 24.0 * inner.height() / 2.0)
        })
        .collect();
    p.add(Shape::line(points, Stroke::new(1.5, t.accent)));
}

/// Slowed + reverb, muffled, phone and so on: everything set at once.
fn style(app: &mut App, ui: &mut Ui, ids: &[ClipId], lead: &Clip) {
    let is = treatment_of(lead);
    w::Row::new("Style").changed(is != Some(0)).show(ui, |ui| {
        let text = is.map_or("My own", |i| TREATMENTS[i].name);
        let name = |i: usize| TREATMENTS[i].name.to_owned();
        if let Some(i) = w::Combo::new(text).name("Sound style").show(ui, is, TREATMENTS.len(), name) {
            treat::apply(app, ids, i);
        }
    });
}

/// The numbers behind the styles.
fn tone(app: &mut App, ui: &mut Ui, ids: &[ClipId], lead: &Clip) {
    use Prop::*;
    let all = [Muffle, Thin, Bass, Reverb, Room, Echo, EchoTime, EchoBack];
    let changed = lead.pitch != 0.0 || lead.props.any(Group::Treat);
    let mut s = w::Section::new("Tone, reverb and echo").changed(changed);
    if !changed {
        s = s.closed();
    }
    let out = s.show(ui, |ui| {
        let mut pitch = lead.pitch;
        let meta = Meta { unit: Unit::Semitones, step: 1.0, decimals: 1, ..w::number(0.0, -12.0, 12.0) };
        w::Row::new("Pitch").changed(pitch != 0.0).show(ui, |ui| {
            let e = w::slider(ui, &mut pitch, &meta);
            drag_each(app, &e, ids, "Change pitch", |c| c.pitch = pitch);
        });
        rows(app, ui, ids, &[Muffle, Thin, Bass, Reverb]);
        if !lead.props.is_default(Reverb) {
            rows(app, ui, ids, &[Room]);
        }
        rows(app, ui, ids, &[Echo]);
        if !lead.props.is_default(Echo) {
            rows(app, ui, ids, &[EchoTime, EchoBack]);
        }
        w::row(ui, "", |ui| {
            let b = w::Btn::new("Muffled until the playhead").quiet().small().icon(Icon::Curve).show(ui);
            if w::tip(b, "Muffled until the playhead", "", "Put the playhead on the drop: muffled before, clear after.").clicked() {
                treat::clear_here(app, ids);
            }
        });
    });
    if out.reset {
        each(app, ids, "Reset tone, reverb and echo", |c| {
            c.pitch = 0.0;
            all.iter().for_each(|p| c.props.reset(*p));
        });
    }
}

/// The audio page.
pub(super) fn audio(app: &mut App, ui: &mut Ui, ids: &[ClipId]) {
    use Prop::*;
    let Some(lead) = clips(app, ids).into_iter().next() else { return };
    section(app, ui, "Sound", ids, &[Gain, Pan], false, |app, ui| {
        rows(app, ui, ids, &[Gain, Pan]);
        style(app, ui, ids, &lead);
    });
    tone(app, ui, ids, &lead);
    let eq = [EqLow, EqMid, EqHigh];
    section(app, ui, "Equaliser", ids, &eq, !lead.props.any(Group::Equalizer), |app, ui| {
        let at = source_at(app, &lead);
        curve(ui, lead.props.at(EqLow, at), lead.props.at(EqMid, at), lead.props.at(EqHigh, at));
        rows(app, ui, ids, &eq);
    });
    let out = w::Section::new("Clean voice").changed(lead.clean_voice).show(ui, |ui| {
        let mut on = lead.clean_voice;
        w::row(ui, "", |ui| {
            if w::check(ui, &mut on, "Take out hum and noise").changed() {
                each(app, ids, "Clean voice", |c| c.clean_voice = on);
            }
        });
    });
    if out.reset {
        each(app, ids, "Clean voice", |c| c.clean_voice = false);
    }
    let faded = lead.fade_in + lead.fade_out != Time::ZERO;
    let out = w::Section::new("Fades").id("audio-fades").changed(faded).show(ui, |ui| {
        fades(app, ui, ids, &lead);
        caption(ui, "A transition at the start of a sound is a crossfade.");
        transition_rows(app, ui, ids, &lead, true);
    });
    if out.reset {
        each(app, ids, "Remove fades", |c| (c.fade_in, c.fade_out, c.trans_in) = (Time::ZERO, Time::ZERO, None));
    }
    speed(app, ui, ids, &lead);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_alignment() {
        let (frame, fitted, own) = ((1920.0, 1080.0), (607.5, 1080.0), (1080.0, 1920.0));
        assert!((zoom_for(frame, fitted, own, false) - 316.0).abs() < 0.1);
        assert!((zoom_for(frame, fitted, own, true) - 177.8).abs() < 0.1);
        assert_eq!(aligned(1920.0, 920.0, -1), -500.0);
        assert_eq!(aligned(1920.0, 920.0, 0), 0.0);
    }

    #[test]
    fn equaliser_curve() {
        assert!((response(30.0, 6.0, 0.0, 0.0) - 6.0).abs() < 0.1);
        assert!(response(12000.0, 6.0, 0.0, 0.0).abs() < 0.1);
        assert!((response(1000.0, 0.0, -9.0, 0.0) + 9.0).abs() < 0.01);
    }
}
