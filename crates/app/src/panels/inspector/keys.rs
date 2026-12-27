//! Numbers of clips that can be animated: the row that shows one, its keyframes and the curve editor.
use super::source_at;
use crate::App;
use crate::icons::Icon;
use crate::overlay::{self, Dialog};
use crate::theme::{self, theme};
use crate::widgets as w;
use egui::{Align, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use qedit_core::{Clip, ClipId, Ease, EffectKind, MaskId, Meta, Param, Prop, Time, Unit, timecode};
use std::borrow::Cow;

/// One number of a clip: from the table of properties, or a parameter of one of its effects.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Num {
    Prop(Prop),
    /// Place of the effect in the clip, its kind (clips without the same one there are left alone), parameter.
    Fx(usize, EffectKind, usize),
    /// Of a mask.
    Mask(MaskId, Prop),
}

impl Num {
    pub fn meta(self) -> Meta {
        match self {
            Num::Prop(p) | Num::Mask(_, p) => *p.meta(),
            Num::Fx(_, k, i) => k.meta().params[i],
        }
    }
    /// None if the clip has no such number.
    pub fn param(self, c: &Clip) -> Option<Param> {
        match self {
            Num::Prop(p) => Some(c.props.param(p)),
            Num::Fx(e, k, i) => c.effects.get(e).filter(|x| x.kind == k)?.params.get(i).cloned(),
            Num::Mask(id, p) => Some(c.mask(id)?.props.param(p)),
        }
    }
    /// Changes it; a property that ends up at its default is dropped from the clip.
    pub fn with(self, c: &mut Clip, f: impl FnOnce(&mut Param)) {
        match self {
            Num::Prop(p) => {
                f(c.props.param_mut(p));
                c.props.tidy(p);
            }
            Num::Mask(id, p) => {
                if let Some(m) = c.mask_mut(id) {
                    f(m.props.param_mut(p));
                    m.props.tidy(p);
                }
            }
            Num::Fx(e, k, i) => {
                if let Some(x) = c.effects.get_mut(e).filter(|x| x.kind == k)
                    && let Some(v) = x.params.get_mut(i)
                {
                    f(v);
                }
            }
        }
    }
    fn set(self, c: &mut Clip, at: Time, v: f64) {
        let m = self.meta();
        let v = if v.is_finite() { v.clamp(m.min, m.max) } else { m.default };
        self.with(c, |p| p.set(at, v));
    }
}

/// Every animated number of a clip.
fn animated(c: &Clip) -> Vec<Num> {
    let props = c.props.0.iter().filter(|(_, v)| v.animated()).map(|(p, _)| Num::Prop(*p));
    let fx = c.effects.iter().enumerate().flat_map(|(e, x)| {
        x.params.iter().enumerate().filter(|(_, v)| v.animated()).map(move |(i, _)| Num::Fx(e, x.kind, i))
    });
    let masks = c.masks.iter().flat_map(|m| {
        m.props.0.iter().filter(|(_, v)| v.animated()).map(move |(p, _)| Num::Mask(m.id, *p))
    });
    props.chain(fx).chain(masks).collect()
}

/// The "Add keyframe" command.
pub(super) fn add_here(app: &mut App) {
    let Some(c) = app.sel.lead(app.ed.project()).cloned() else { return };
    let mut nums = animated(&c);
    if nums.is_empty() {
        nums = [Prop::PosX, Prop::PosY, Prop::Zoom].map(Num::Prop).to_vec();
    }
    let at = source_at(app, &c);
    app.ed.edit("Add keyframe", |p| {
        if let Some(c) = p.seq_mut().clip_mut(c.id) {
            for n in nums {
                let v = n.param(c).map_or(0.0, |x| x.at(at));
                n.with(c, |x| x.set_key(at, v));
            }
        }
    });
}

/// Moves the playhead to the next keyframe of one number of the leading clip, or of any.
pub(super) fn jump(app: &mut App, num: Option<Num>, forward: bool) {
    let Some(c) = app.sel.lead(app.ed.project()) else { return };
    let nums = num.map_or_else(|| animated(c), |n| vec![n]);
    let frame = app.fps().frame_dur();
    let half = Time(frame.0 / 2);
    let times = nums.iter().filter_map(|n| n.param(c)).flat_map(|p| p.keys).map(|k| k.t);
    let paths = c.masks.iter().filter(|_| num.is_none()).filter_map(|m| m.outline()).flat_map(|o| &o.keys);
    let times = times.chain(paths.map(|k| k.t)).map(|t| c.timeline_time(t)).filter(|&t| t >= c.start - half && t <= c.end());
    let to = if forward {
        times.filter(|&t| t > app.playhead + half).min()
    } else {
        times.filter(|&t| t < app.playhead - half).max()
    };
    if let Some(t) = to {
        app.seek(t);
    }
}

/// The values of one number in several clips: that of the first, and whether they differ.
fn values(app: &App, ids: &[ClipId], num: Num) -> Option<(f64, bool)> {
    let s = app.ed.project().seq();
    let mut all = ids.iter().filter_map(|&id| s.clip(id)).filter_map(|c| {
        Some(num.param(c)?.at(source_at(app, c)))
    });
    let first = all.next()?;
    Some((first, all.any(|v| (v - first).abs() > 1e-9)))
}

/// Gives a number the same value in all clips, at the playhead.
fn set_all(app: &App, ids: &[ClipId], num: Num, v: f64) -> impl FnOnce(&mut qedit_core::Project) + use<> {
    let s = app.ed.project().seq();
    let at: Vec<(ClipId, Time)> =
        ids.iter().filter_map(|&id| s.clip(id)).map(|c| (c.id, source_at(app, c))).collect();
    move |p| {
        for (id, t) in at {
            if let Some(c) = p.seq_mut().clip_mut(id) {
                num.set(c, t, v);
            }
        }
    }
}

/// Puts a number back to its default, with its keyframes.
pub(super) fn reset(app: &mut App, ids: &[ClipId], nums: &[Num]) {
    app.ed.edit("Reset", |p| {
        for &id in ids {
            let Some(c) = p.seq_mut().clip_mut(id) else { continue };
            for &n in nums {
                let default = n.meta().default;
                n.with(c, |x| *x = Param::new(default));
            }
        }
    });
}

/// The row of one number: name, slider and value, reset if it was changed, keyframe diamond; below it the keyframe
/// strip once it is animated. `ids` must not be empty; the first one is shown.
pub(super) fn number(app: &mut App, ui: &mut Ui, ids: &[ClipId], num: Num, label: &str) {
    let meta = num.meta();
    let Some((mut v, mixed)) = values(app, ids, num) else { return };
    let Some(lead) = ids.first().and_then(|&id| app.ed.project().seq().clip(id)).cloned() else { return };
    let param = num.param(&lead).unwrap_or_default();
    let at = source_at(app, &lead);
    let changed = param.animated() || mixed || (v - meta.default).abs() > 1e-9;
    let here = param.key_at(at).is_some();
    let (label_r, _) = w::Row::new(label).changed(changed).show(ui, |ui| {
        let room = ui.available_width() - 2.0 * 20.0 - 2.0 * ui.spacing().item_spacing.x;
        let size = vec2(room.max(40.0), ui.available_height());
        let layout = egui::Layout::left_to_right(Align::Center);
        let control = |ui: &mut Ui| {
            if meta.unit != Unit::Switch {
                return w::slider_mixed(ui, &mut v, &meta, mixed);
            }
            let mut on = v >= 0.5;
            let r = w::switch(ui, &mut on, label);
            v = f64::from(on);
            // as wide as a slider, so that what follows stands below the others
            ui.add_space(ui.available_width());
            w::Edit::at_once(r)
        };
        let e = ui.allocate_ui_with_layout(size, layout, control).inner;
        let f = set_all(app, ids, num, v);
        app.change(&e, &format!("Change {}", label.to_lowercase()), f);
        if changed {
            let name = format!("Reset {}", label.to_lowercase());
            if w::IconBtn::new(Icon::Reset, &name).small().show(ui).clicked() {
                reset(app, ids, &[num]);
            }
        } else {
            ui.add_space(20.0 + ui.spacing().item_spacing.x);
        }
        let (icon, name) = if here {
            (Icon::KeyframeFilled, format!("Remove {} keyframe", label.to_lowercase()))
        } else {
            (Icon::Keyframe, format!("Add {} keyframe", label.to_lowercase()))
        };
        if w::IconBtn::new(icon, &name).small().on(param.animated()).show(ui).clicked() {
            toggle(app, ids, num, here);
        }
    });
    if label_r.double_clicked() {
        reset(app, ids, &[num]);
    }
    if param.animated() {
        strip(app, ui, &lead, num, &param);
    }
}

/// The diamond: adds a key at the playhead, or removes the one there.
fn toggle(app: &mut App, ids: &[ClipId], num: Num, remove: bool) {
    let s = app.ed.project().seq();
    let at: Vec<(ClipId, Time)> =
        ids.iter().filter_map(|&id| s.clip(id)).map(|c| (c.id, source_at(app, c))).collect();
    app.ed.edit(if remove { "Remove keyframe" } else { "Add keyframe" }, |p| {
        for (id, t) in at {
            let Some(c) = p.seq_mut().clip_mut(id) else { continue };
            num.with(c, |x| {
                if !remove {
                    let v = x.at(t);
                    x.set_key(t, v);
                } else if let Some(i) = x.key_at(t) {
                    x.remove_key(i);
                }
            });
        }
    });
}

const EASES: [(&str, Ease); 6] = [
    ("Linear", Ease::Linear),
    ("Ease in", Ease::In),
    ("Ease out", Ease::Out),
    ("Ease in and out", Ease::InOut),
    ("Hold", Ease::Hold),
    ("Custom curve", Ease::Bezier([0.33, 0.0, 0.67, 1.0])),
];

fn ease_index(e: Ease) -> usize {
    EASES.iter().position(|x| std::mem::discriminant(&x.1) == std::mem::discriminant(&e)).unwrap_or(0)
}

fn diamond(p: &egui::Painter, at: Pos2, r: f32, fill: egui::Color32, line: egui::Color32) {
    let points = vec![at + vec2(0.0, -r), at + vec2(r, 0.0), at + vec2(0.0, r), at + vec2(-r, 0.0)];
    p.add(Shape::convex_polygon(points, fill, Stroke::new(1.0, line)));
}

/// Where keyframe `i` may be dragged to: between its neighbours.
fn move_key(c: &mut Clip, num: Num, i: usize, to: Time) {
    num.with(c, |p| {
        let lo = i.checked_sub(1).map_or(Time(i64::MIN), |j| p.keys[j].t + Time(1));
        let hi = p.keys.get(i + 1).map_or(Time(i64::MAX), |k| k.t - Time(1));
        if let Some(k) = p.keys.get_mut(i) {
            k.t = to.clamp(lo, hi);
        }
    });
}

/// The keyframes of one number under its row, over the length of the clip.
fn strip(app: &mut App, ui: &mut Ui, c: &Clip, num: Num, param: &Param) {
    let t = theme(ui);
    let fps = app.fps();
    let (all, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
    let (label, rail) = w::cut_left(all, w::label_width(ui));
    let buttons = Rect::from_min_size(pos2(label.right() - 46.0, label.top() - 1.0), vec2(44.0, 20.0));
    w::at(ui, buttons, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if w::IconBtn::new(Icon::KeyframePrev, "Previous keyframe").small().show(ui).clicked() {
                jump(app, Some(num), false);
            }
            if w::IconBtn::new(Icon::KeyframeNext, "Next keyframe").small().show(ui).clicked() {
                jump(app, Some(num), true);
            }
        });
    });
    let rail = rail.shrink2(vec2(6.0, 1.0));
    let x_of = |time: Time| rail.left() + rail.width() * ((time - c.start).secs() / c.dur.secs()) as f32;
    let time_of = |x: f32| {
        fps.round(c.start + c.dur.scale(((x - rail.left()) / rail.width()).clamp(0.0, 1.0) as f64))
    };
    let back = ui.interact(rail, ui.scope_id().with(("strip", label.top() as i32)), Sense::click_and_drag());
    if (back.clicked() || back.dragged())
        && let Some(m) = back.interact_pointer_pos()
    {
        app.seek(time_of(m.x));
    }
    let p = ui.painter().with_clip_rect(rail.expand(7.0).intersect(ui.clip_rect()));
    p.rect_filled(rail, theme::RADIUS, t.input);
    let head = x_of(app.playhead);
    if rail.x_range().contains(head) {
        p.vline(head, rail.y_range(), Stroke::new(1.0, t.playhead));
    }
    for (i, key) in param.keys.iter().enumerate() {
        let x = x_of(c.timeline_time(key.t));
        if x < rail.left() - 1.0 || x > rail.right() + 1.0 {
            continue;
        }
        let at = pos2(x, rail.center().y);
        let id = back.id.with(i);
        let r = ui.interact(Rect::from_center_size(at, vec2(11.0, 16.0)), id, Sense::click_and_drag());
        r.widget_info(|| {
            let text = format!("Keyframe at {}", timecode(c.timeline_time(key.t), fps));
            egui::WidgetInfo::labeled(egui::Role::Button, true, text)
        });
        if r.drag_started() {
            app.ed.begin("Move keyframe");
        }
        if r.dragged()
            && !app.drag_cancelled()
            && let Some(m) = r.interact_pointer_pos()
        {
            let to = c.source_time(time_of(m.x));
            app.ed.restart();
            app.ed.live(|p| {
                if let Some(c) = p.seq_mut().clip_mut(c.id) {
                    move_key(c, num, i, to);
                }
            });
        }
        if r.drag_stopped() {
            app.ed.end();
        }
        if r.clicked() {
            app.seek(c.timeline_time(key.t));
        }
        if r.double_clicked() {
            app.open(Curve { clip: c.id, num, sel: i });
        }
        r.context_menu(|ui| {
            for (n, (name, ease)) in EASES.iter().enumerate() {
                if w::MenuItem::new(name).checked(n == ease_index(key.ease)).show(ui).clicked() {
                    app.ed.edit("Change easing", |p| {
                        if let Some(c) = p.seq_mut().clip_mut(c.id) {
                            num.with(c, |p| p.keys.get_mut(i).into_iter().for_each(|k| k.ease = *ease));
                        }
                    });
                    ui.close();
                }
            }
            w::menu_line(ui);
            if w::MenuItem::new("Curve editor…").icon(Icon::Curve).show(ui).clicked() {
                app.open(Curve { clip: c.id, num, sel: i });
                ui.close();
            }
            if w::MenuItem::new("Delete keyframe").icon(Icon::Delete).show(ui).clicked() {
                app.ed.edit("Delete keyframe", |p| {
                    if let Some(c) = p.seq_mut().clip_mut(c.id) {
                        num.with(c, |p| {
                            if i < p.keys.len() {
                                p.remove_key(i);
                            }
                        });
                    }
                });
                ui.close();
            }
        });
        let now = (c.timeline_time(key.t) - app.playhead).abs() < Time(fps.frame_dur().0 / 2);
        let fill = if now || r.hovered() || r.dragged() { t.accent } else { t.dim };
        diamond(&p, at, if r.hovered() { 6.0 } else { 5.0 }, fill, t.panel);
        r.on_hover_text(format!("{}  ·  {}", timecode(c.timeline_time(key.t), fps), EASES[ease_index(key.ease)].0));
    }
}

/// The curve of one animated number: keys are dragged in time and value, custom curves by their handles.
struct Curve {
    clip: ClipId,
    num: Num,
    sel: usize,
}

impl Dialog for Curve {
    fn title(&self) -> Cow<'static, str> {
        format!("{} over time", self.num.meta().name).into()
    }
    fn width(&self) -> f32 {
        620.0
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        let t = theme(ui);
        let Some(c) = app.ed.project().seq().clip(self.clip).cloned() else { return false };
        let Some(param) = self.num.param(&c).filter(Param::animated) else { return false };
        let (meta, fps) = (self.num.meta(), app.fps());
        self.sel = self.sel.min(param.keys.len() - 1);
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), 260.0), Sense::hover());
        let plot = area.shrink2(vec2(10.0, 10.0));
        // room above and below the keys, so that they can be dragged further; kept still during a drag
        let range_id = ui.scope_id().with("range");
        let (lo, hi) = ui.data(|d| d.get_temp::<(f64, f64)>(range_id)).filter(|_| ui.input(|i| i.pointer.any_down())).unwrap_or_else(|| {
            let lo = param.keys.iter().map(|k| k.v).fold(f64::MAX, f64::min);
            let hi = param.keys.iter().map(|k| k.v).fold(f64::MIN, f64::max);
            let pad = ((hi - lo) * 0.25).max((meta.soft_max - meta.soft_min) * 0.05);
            (lo - pad, hi + pad)
        });
        ui.data_mut(|d| d.insert_temp(range_id, (lo, hi)));
        let x_of = |time: Time| plot.left() + plot.width() * ((time - c.start).secs() / c.dur.secs()) as f32;
        let y_of = |v: f64| plot.bottom() - plot.height() * ((v - lo) / (hi - lo)) as f32;
        let time_of = |x: f32| {
            fps.round(c.start + c.dur.scale(((x - plot.left()) / plot.width()).clamp(0.0, 1.0) as f64))
        };
        let value_of = |y: f32| lo + (hi - lo) * ((plot.bottom() - y) / plot.height()) as f64;
        let p = ui.painter().with_clip_rect(area);
        p.rect(area, theme::RADIUS, t.input, Stroke::new(1.0, t.line), StrokeKind::Inside);
        for i in 1..4 {
            let y = plot.top() + plot.height() * i as f32 / 4.0;
            p.hline(plot.x_range(), y, Stroke::new(1.0, t.line_soft));
            let text = w::number_text(value_of(y), &meta);
            p.text(pos2(area.left() + 6.0, y - 2.0), egui::Align2::LEFT_BOTTOM, text, theme::small(), t.faint);
        }
        let head = x_of(app.playhead);
        if plot.x_range().contains(head) {
            p.vline(head, area.y_range(), Stroke::new(1.0, t.playhead));
        }
        let line: Vec<Pos2> = (0..=240)
            .map(|i| {
                let time = c.start + c.dur.scale(i as f64 / 240.0);
                pos2(x_of(time), y_of(param.at(c.source_time(time))))
            })
            .collect();
        p.add(Shape::line(line, Stroke::new(1.5, t.accent)));

        let edit = |app: &mut App, f: &dyn Fn(&mut Param)| {
            app.ed.live(|p| {
                if let Some(c) = p.seq_mut().clip_mut(c.id) {
                    self.num.with(c, f);
                }
            });
        };
        let drag = |app: &mut App, r: &egui::Response| {
            if r.drag_started() {
                app.ed.begin("Change curve");
            }
            if r.drag_stopped() {
                app.ed.end();
            }
        };
        // the handles of the selected key's custom curve
        let sel = self.sel;
        if let (Some(a), Some(b)) = (param.keys.get(sel), param.keys.get(sel + 1))
            && let Ease::Bezier(h) = a.ease
        {
            let from = pos2(x_of(c.timeline_time(a.t)), y_of(a.v));
            let to = pos2(x_of(c.timeline_time(b.t)), y_of(b.v));
            let span = to - from;
            for (n, anchor) in [from, to].into_iter().enumerate() {
                let at = from + vec2(span.x * h[2 * n], span.y * h[2 * n + 1]);
                p.line_segment([anchor, at], Stroke::new(1.0, t.dim));
                let id = ui.scope_id().with(("handle", n));
                let r = ui.interact(Rect::from_center_size(at, vec2(14.0, 14.0)), id, Sense::drag());
                p.circle(at, 4.5, t.panel, Stroke::new(1.5, t.text));
                drag(app, &r);
                if r.dragged()
                    && let Some(m) = r.interact_pointer_pos()
                {
                    let mut h = h;
                    let part = |d: f32, s: f32| if s.abs() < 1.0 { n as f32 } else { d / s };
                    h[2 * n] = part(m.x - from.x, span.x).clamp(0.0, 1.0);
                    h[2 * n + 1] = part(m.y - from.y, span.y).clamp(-1.0, 2.0);
                    edit(app, &|p| p.keys[sel].ease = Ease::Bezier(h));
                }
            }
        }
        for (i, key) in param.keys.iter().enumerate() {
            let at = pos2(x_of(c.timeline_time(key.t)), y_of(key.v));
            let id = ui.scope_id().with(("key", i));
            let r = ui.interact(Rect::from_center_size(at, vec2(14.0, 14.0)), id, Sense::click_and_drag());
            if r.clicked() || r.drag_started() {
                self.sel = i;
            }
            if r.drag_started() {
                app.ed.begin("Change curve");
            }
            if r.drag_stopped() {
                app.ed.end();
            }
            if r.dragged()
                && let Some(m) = r.interact_pointer_pos()
            {
                let v = value_of(m.y).clamp(meta.min, meta.max);
                let to = c.source_time(time_of(m.x));
                app.ed.live(|p| {
                    if let Some(c) = p.seq_mut().clip_mut(self.clip) {
                        self.num.with(c, |p| p.keys[i].v = v);
                        move_key(c, self.num, i, to);
                    }
                });
            }
            diamond(&p, at, 6.0, if i == self.sel { t.accent } else { t.dim }, t.text);
        }
        ui.add_space(6.0);
        let key = param.keys[self.sel];
        let mut ease = ease_index(key.ease);
        let before = ease;
        let mut value = key.v;
        w::row(ui, "Easing to the next", |ui| {
            let names: Vec<(usize, &str)> = EASES.iter().enumerate().map(|(i, e)| (i, e.0)).collect();
            w::combo(ui, &mut ease, &names);
        });
        let e = w::row(ui, "Value here", |ui| w::NumberField::new(&mut value, &meta).width(90.0).show(ui));
        let sel = self.sel;
        let num = self.num;
        app.change(&e, "Change keyframe", |p| {
            if let Some(c) = p.seq_mut().clip_mut(c.id) {
                num.with(c, |p| p.keys[sel].v = value);
            }
        });
        if ease != before {
            app.ed.edit("Change easing", |p| {
                if let Some(c) = p.seq_mut().clip_mut(c.id) {
                    num.with(c, |p| p.keys[sel].ease = EASES[ease].1);
                }
            });
        }
        overlay::buttons(ui, "Done", true, &[]).is_none()
    }
}
