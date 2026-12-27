//! The masks of a clip: adding them, their list, and the numbers of the one that is worked on.
use super::caption;
use super::keys::{self, Num};
use crate::App;
use crate::commands;
use crate::icons::Icon;
use crate::masks::{self, How};
use crate::theme::{self, theme};
use crate::widgets as w;
use egui::{Id, Rect, Sense, Ui, pos2, vec2};
use qedit_core::{Clip, FeatherSide, Mask, MaskMode, MaskShape, Prop, Source};

/// One line of the list: colour, name, on or off, remove.
fn line(app: &mut App, ui: &mut Ui, c: &Clip, m: &Mask, on: bool) {
    let t = theme(ui);
    let which = (c.id, m.id);
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), t.row), Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &m.name));
    if on || r.contains_pointer() {
        let fill = if on { t.accent.gamma_multiply(0.22) } else { t.control };
        ui.painter().rect_filled(rect, theme::RADIUS, fill);
    }
    let (dot, rest) = w::cut_left(rect, 22.0);
    ui.painter().circle_filled(dot.center(), 4.5, theme::color(m.color));
    let (buttons, name) = w::cut_right(rest, 48.0);
    let color = if m.on { t.text } else { t.faint };
    if let Some(new) = w::rename(ui, Id::unique(("mask", m.id)), name, &m.name, theme::body(), color, false) {
        masks::change(app, which, "Rename mask", |m| m.name = new);
    }
    let mid = buttons.center().y - 10.0;
    let place = |i: f32| Rect::from_min_size(pos2(buttons.left() + i * 22.0, mid), vec2(20.0, 20.0));
    let (eye, label) = if m.on { (Icon::Eye, "Switch mask off") } else { (Icon::EyeOff, "Switch mask on") };
    if w::at(ui, place(0.0), |ui| w::IconBtn::new(eye, label).small().show(ui)).clicked() {
        masks::change(app, which, "Switch mask", |m| m.on ^= true);
    }
    if w::at(ui, place(1.0), |ui| w::IconBtn::new(Icon::Trash, "Remove mask").small().show(ui)).clicked() {
        masks::remove(app, which);
    } else if r.clicked() {
        masks::select(app, c.id, m.id);
    }
}

/// The section on the video page, for the leading clip.
pub(super) fn show(app: &mut App, ui: &mut Ui, lead: &Clip) {
    let ids = [lead.id];
    let help = "Shapes that cut the picture out, or say where its colours and effects work.";
    let out = w::Section::new("Masks").changed(!lead.masks.is_empty()).help(help).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            for (id, text) in [("mask-rectangle", "Rectangle"), ("mask-ellipse", "Ellipse"), ("mask-pen", "Draw")] {
                commands::cmd_text_button(ui, app, id, text);
            }
        });
        commands::cmd_text_button(ui, app, "mask-text-behind", "Text behind a person");
        if lead.masks.is_empty() {
            return;
        }
        let which = masks::current(app);
        for m in &lead.masks {
            line(app, ui, lead, m, which == Some((lead.id, m.id)));
        }
        if !matches!(lead.source, Source::Adjustment | Source::Hide { .. }) {
            let mut effects = lead.mask_effects;
            w::Row::new("They").changed(effects).show(ui, |ui| {
                if w::segmented(ui, &mut effects, &[(false, "Cut out"), (true, "Limit effects")]).changed() {
                    app.ed.edit("Change what masks do", |p| {
                        if let Some(c) = p.seq_mut().clip_mut(lead.id) {
                            c.mask_effects = effects;
                        }
                    });
                }
            });
        }
        let Some((which, m)) = which.and_then(|w| Some((w, lead.mask(w.1)?))) else { return };
        ui.add_space(4.0);
        let mut mode = m.mode;
        if lead.masks.len() > 1 || mode != MaskMode::Add {
            w::Row::new("Mode").changed(mode != MaskMode::Add).show(ui, |ui| {
                if w::segmented(ui, &mut mode, &MaskMode::ALL).changed() {
                    masks::change(app, which, "Change mask mode", |m| m.mode = mode);
                }
            });
        }
        w::row(ui, "", |ui| {
            let mut invert = m.invert;
            if w::check(ui, &mut invert, "Invert").changed() {
                masks::change(app, which, "Invert mask", |m| m.invert = invert);
            }
        });
        let num = |app: &mut App, ui: &mut Ui, p: Prop| keys::number(app, ui, &ids, Num::Mask(m.id, p), p.meta().name);
        num(app, ui, Prop::MaskFeather);
        let mut side = m.side;
        if !m.props.is_default(Prop::MaskFeather) {
            w::Row::new("Soft side").changed(side != FeatherSide::Both).show(ui, |ui| {
                if w::segmented(ui, &mut side, &FeatherSide::ALL).changed() {
                    masks::change(app, which, "Change feather", |m| m.side = side);
                }
            });
        }
        for p in [Prop::MaskExpand, Prop::MaskOpacity, Prop::MaskX, Prop::MaskY, Prop::MaskW, Prop::MaskH, Prop::MaskTurn] {
            num(app, ui, p);
        }
        if m.shape == MaskShape::Rectangle {
            num(app, ui, Prop::MaskRound);
        }
        if let Some(o) = m.outline() {
            let at = super::source_at(app, lead);
            let here = o.key_at(at);
            w::Row::new("Path").changed(o.animated()).show(ui, |ui| {
                let (icon, name) = match here {
                    Some(_) => (Icon::KeyframeFilled, "Remove path keyframe"),
                    None => (Icon::Keyframe, "Add path keyframe"),
                };
                if w::IconBtn::new(icon, name).small().on(o.animated()).show(ui).clicked() {
                    masks::change(app, which, name, |m| {
                        if let Some(o) = m.outline_mut() {
                            match here {
                                Some(i) => o.remove_key(i),
                                None => o.set_key(at, o.at(at)),
                            }
                        }
                    });
                }
                caption(ui, "Ctrl and click adds or removes points.");
            });
        }
        follow(app, ui, m.outline().is_some());
    });
    if out.reset {
        app.ed.edit("Remove masks", |p| {
            if let Some(c) = p.seq_mut().clip_mut(lead.id) {
                (c.masks, c.mask_effects) = (vec![], false);
            }
        });
    }
}

/// Following what is under the mask.
fn follow(app: &mut App, ui: &mut Ui, path: bool) {
    ui.add_space(4.0);
    if let Some((_, _, job)) = app.ui.viewer.masks.job.clone() {
        w::row(ui, "Following", |ui| {
            w::progress(ui, job.part(), (ui.available_width() - 70.0).max(40.0));
            commands::cmd_button_small(ui, app, "mask-follow-stop");
        });
        return;
    }
    let mut how = app.ui.viewer.masks.how;
    let all = &How::ALL[..if path { 3 } else { 2 }];
    if !path && how == How::Points {
        how = How::Size;
    }
    w::Row::new("Follow").help("What of the mask follows the movement under it.").show(ui, |ui| {
        if w::segmented(ui, &mut how, all).changed() {
            app.ui.viewer.masks.how = how;
        }
    });
    w::row(ui, "", |ui| {
        commands::cmd_text_button(ui, app, "mask-follow-back", "Back");
        commands::cmd_text_button(ui, app, "mask-follow", "To the end");
    });
    let others = masks::current(app).map(|m| masks::attachable(app, m.0)).unwrap_or_default();
    if !others.is_empty() {
        w::row(ui, "Attach", |ui| {
            let r = w::Btn::new("Choose").icon(Icon::Link).quiet().arrow().help("Lets a text or picture move with the mask.").show(ui);
            w::menu_below(&r, |ui| {
                for (id, name) in &others {
                    if w::menu_item(ui, None, name) {
                        masks::attach(app, *id);
                        ui.close();
                    }
                }
            });
            w::check(ui, &mut app.ui.viewer.masks.grow, "Size and turn too");
        });
    }
}
