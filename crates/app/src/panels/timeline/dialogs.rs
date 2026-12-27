//! Windows of the timeline: speed, pasting settings, markers, transitions, names.
use super::commands::picked;
use super::menus::LABELS;
use super::view;
use crate::App;
use crate::overlay::{Dialog, buttons};
use crate::settings::TimeStyle;
use crate::theme::theme;
use crate::widgets::{self as w, NumberField};
use egui::{Sense, Stroke, StrokeKind, Ui, vec2};
use qedit_core::edit;
use qedit_core::*;
use std::borrow::Cow;

/// Clip > Speed: how fast the selected clips play.
pub(super) struct SpeedDialog {
    ids: Vec<ClipId>,
    /// Length of the clip that leads, at normal speed.
    source: Time,
    percent: f64,
    length: String,
    reversed: bool,
    pitch: bool,
    ripple: bool,
}

const PERCENT: Meta = Meta {
    unit: Unit::Percent,
    decimals: 1,
    soft_min: 10.0,
    soft_max: 400.0,
    ..w::number(100.0, 1.0, 10000.0)
};

impl SpeedDialog {
    pub fn new(app: &App) -> Option<SpeedDialog> {
        let p = app.ed.project();
        let ids = picked(app);
        let fits = |c: &&Clip| c.media().is_some() || matches!(c.source, Source::Sequence { .. });
        let c = app.sel.lead(p).filter(fits).or_else(|| p.seq().clips().map(|x| x.1).filter(fits).find(|c| ids.contains(&c.id)))?;
        let mut d = SpeedDialog {
            source: c.dur.scale(c.speed),
            percent: c.speed * 100.0,
            length: String::new(),
            reversed: c.reversed,
            pitch: c.keep_pitch,
            ripple: true,
            ids,
        };
        d.read(p.seq().fps);
        Some(d)
    }
    /// The length that belongs to the speed.
    fn read(&mut self, fps: Fps) {
        self.length = view::amount(TimeStyle::Frames, fps, self.source.scale(100.0 / self.percent), false);
    }
}

impl Dialog for SpeedDialog {
    fn title(&self) -> Cow<'static, str> {
        "Speed".into()
    }
    fn width(&self) -> f32 {
        360.0
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        let fps = app.fps();
        w::row(ui, "Speed", |ui| {
            if NumberField::new(&mut self.percent, &PERCENT).width(92.0).name("Speed").show(ui).changed {
                self.read(fps);
            }
        });
        w::row(ui, "", |ui| {
            let mut now = self.percent as i32;
            let steps = [(25, "25"), (50, "50"), (100, "100"), (150, "150"), (200, "200"), (400, "400")];
            if w::segmented(ui, &mut now, &steps).changed() {
                self.percent = now as f64;
                self.read(fps);
            }
        });
        w::row(ui, "Length", |ui| {
            let r = w::text_field_sized(ui, &mut self.length, "00:00", 92.0);
            if r.changed()
                && let Some(t) = parse_time(&self.length, fps, self.source).filter(|t| *t > Time::ZERO)
            {
                self.percent = (self.source.0 as f64 / t.0 as f64 * 100.0).clamp(PERCENT.min, PERCENT.max);
            }
            if r.lost_focus() {
                self.read(fps);
            }
            if self.ids.len() > 2 {
                w::note(ui, "of the first clip");
            }
        });
        ui.add_space(4.0);
        w::check(ui, &mut self.reversed, "Play backwards");
        w::check(ui, &mut self.pitch, "Keep the pitch of voices and music");
        w::check(ui, &mut self.ripple, "Move what follows");
        ui.add_space(6.0);
        match buttons(ui, "Apply", true, &["Cancel"]) {
            Some(0) => {
                let (ids, speed) = (&self.ids, self.percent / 100.0);
                let smooth = app.settings.editing.smooth_slow;
                app.ed.edit("Change speed", |p| {
                    let seq = p.seq();
                    let turn = |c: &&ClipId| seq.clip(**c).is_some_and(|c| c.reversed != self.reversed);
                    let turn: Vec<ClipId> = ids.iter().filter(turn).copied().collect();
                    if !turn.is_empty() {
                        edit::reverse(p, &turn);
                    }
                    edit::smooth_when_slowed(p, ids, smooth, |p| {
                        edit::set_speed(p, ids, speed, self.pitch, self.ripple);
                    });
                });
                false
            }
            r => r.is_none(),
        }
    }
}

/// Name, colour, length and note of a marker.
pub(super) struct MarkerDialog(Marker);

impl MarkerDialog {
    pub fn new(p: &Project, id: MarkerId) -> Option<MarkerDialog> {
        p.seq().markers.iter().find(|m| m.id == id).cloned().map(MarkerDialog)
    }
}

/// A row of colours to choose from.
fn labels(ui: &mut Ui, now: &mut Label) {
    let t = theme(ui);
    ui.spacing_mut().item_spacing.x = 5.0;
    for (l, name) in LABELS {
        let (r, response) = ui.allocate_exact_size(vec2(17.0, 17.0), Sense::click());
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, *l == *now, *name));
        let p = ui.painter();
        match t.label(*l) {
            Some(c) => p.rect_filled(r.shrink(1.0), 3.0, c),
            None => p.rect_stroke(r.shrink(1.5), 3.0, Stroke::new(1.0, t.faint), StrokeKind::Inside),
        };
        if *l == *now {
            p.rect_stroke(r.expand(1.0), 4.0, Stroke::new(1.5, t.text), StrokeKind::Inside);
        }
        if w::tip(response, name, "", "").clicked() {
            *now = *l;
        }
    }
}

impl Dialog for MarkerDialog {
    fn title(&self) -> Cow<'static, str> {
        "Marker".into()
    }
    fn width(&self) -> f32 {
        360.0
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        const SECS: Meta = Meta { unit: Unit::Seconds, decimals: 2, step: 0.1, ..w::number(0.0, 0.0, 36000.0) };
        let m = &mut self.0;
        w::row(ui, "Name", |ui| w::text_field(ui, &mut m.name, "No name").request_focus_once(ui));
        w::row(ui, "Colour", |ui| labels(ui, &mut m.label));
        w::row(ui, "Length", |ui| {
            let mut secs = m.dur.secs();
            if NumberField::new(&mut secs, &SECS).width(92.0).name("Length").show(ui).changed {
                m.dur = app.fps().round(Time::from_secs(secs));
            }
        });
        w::text_area(ui, &mut m.note, "Note", 3);
        ui.add_space(6.0);
        let id = m.id;
        match buttons(ui, "OK", true, &["Cancel", "Delete"]) {
            Some(0) => {
                app.ed.edit("Change marker", |p| edit::change_marker(p, id, |x| *x = m.clone()));
                false
            }
            Some(2) => {
                app.ed.edit("Delete marker", |p| edit::remove_marker(p, id));
                false
            }
            r => r.is_none(),
        }
    }
}

/// Gives a new text field the keyboard, once.
trait FocusOnce {
    fn request_focus_once(self, ui: &Ui);
}

impl FocusOnce for egui::Response {
    fn request_focus_once(self, ui: &Ui) {
        let id = self.id.with("had focus");
        if !ui.data(|d| d.get_temp::<bool>(id).unwrap_or(false)) {
            ui.data_mut(|d| d.insert_temp(id, true));
            self.request_focus();
        }
        if !self.has_focus() && self.lost_focus() {
            ui.data_mut(|d| d.insert_temp(id, true));
        }
    }
}

/// Another name for a clip; without one it is called like its file.
pub(super) struct RenameClip {
    id: ClipId,
    name: String,
}

impl RenameClip {
    pub fn new(p: &Project, id: ClipId) -> RenameClip {
        RenameClip { id, name: p.seq().clip(id).map(|c| p.clip_name(c)).unwrap_or_default() }
    }
}

impl Dialog for RenameClip {
    fn title(&self) -> Cow<'static, str> {
        "Rename clip".into()
    }
    fn width(&self) -> f32 {
        320.0
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        w::text_field(ui, &mut self.name, "The name of its file").request_focus_once(ui);
        ui.add_space(6.0);
        match buttons(ui, "Rename", true, &["Cancel"]) {
            Some(0) => {
                let name = self.name.trim().to_owned();
                let ids = edit::linked(app.ed.project().seq(), &[self.id]);
                app.ed.edit("Rename clip", |p| {
                    for id in ids {
                        if let Some(c) = p.seq_mut().clip_mut(id) {
                            c.name = (!name.is_empty()).then(|| name.clone());
                        }
                    }
                });
                false
            }
            r => r.is_none(),
        }
    }
}
