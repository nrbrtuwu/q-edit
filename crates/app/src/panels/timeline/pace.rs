//! How fast transitions and animations go: the dialogs that change many at once, and what the inspector and the menus
//! say about it.
use super::commands::picked;
use crate::App;
use crate::overlay::{Dialog, buttons};
use crate::widgets::{self as w, NumberField};
use egui::Ui;
use qedit_core::edit;
use qedit_core::*;
use std::borrow::Cow;

/// Speeds of transitions, by the seconds they take.
pub const PACES: [(f64, &str); 6] =
    [(0.1, "Very fast"), (0.2, "Fast"), (0.35, "Brisk"), (0.5, "Normal"), (1.0, "Slow"), (2.0, "Very slow")];

/// Ways through a transition.
pub const EASES: [(Ease, &str); 5] = [
    (Ease::Linear, "Linear"),
    (Ease::In, "Ease in"),
    (Ease::Out, "Ease out"),
    (Ease::InOut, "Ease in and out"),
    (Ease::Bezier([0.85, 0.0, 0.15, 1.0]), "Snappy"),
];

/// Which of PACES a length is; None if it is another one.
pub fn pace(d: Time) -> Option<usize> {
    PACES.iter().position(|p| (d.secs() - p.0).abs() < 0.021)
}

/// Clip > Speed of transitions: those of the selected clips, or all.
pub(super) struct Transitions {
    ids: Vec<ClipId>,
    all: bool,
    secs: f64,
    ease: Option<Ease>,
    usual: bool,
}

impl Transitions {
    pub fn new(app: &App) -> Transitions {
        let mut ids = picked(app);
        ids.extend(app.sel.transition.map(|t| t.clip));
        let p = app.ed.project();
        let of = |c: &Clip| c.trans_in.or(c.trans_out);
        let mine = ids.iter().filter_map(|i| p.seq().clip(*i)).find_map(of);
        let any = mine.or_else(|| p.seq().clips().find_map(|(_, c)| of(c)));
        Transitions {
            all: mine.is_none(),
            secs: any.map_or(app.settings.editing.transition, |t| t.dur.secs()),
            ease: None,
            usual: false,
            ids,
        }
    }
}

impl Dialog for Transitions {
    fn title(&self) -> Cow<'static, str> {
        "Speed of transitions".into()
    }
    fn width(&self) -> f32 {
        400.0
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        w::row(ui, "Change", |ui| {
            w::segmented(ui, &mut self.all, &[(true, "All transitions"), (false, "Those selected")]);
        });
        w::row(ui, "Speed", |ui| {
            let now = pace(Time::from_secs(self.secs));
            let name = now.map_or("Own", |i| PACES[i].1);
            let text = |i: usize| format!("{} ({} s)", PACES[i].1, PACES[i].0);
            if let Some(i) = w::Combo::new(name).name("Speed").show(ui, now, PACES.len(), text) {
                self.secs = PACES[i].0;
            }
        });
        w::row(ui, "Length", |ui| {
            let meta = Meta { unit: Unit::Seconds, decimals: 2, step: 0.05, ..w::number(0.5, 0.02, 10.0) };
            NumberField::new(&mut self.secs, &meta).width(92.0).name("Length").show(ui);
        });
        w::row(ui, "Movement", |ui| {
            let now = self.ease.map_or(Some(0), |e| EASES.iter().position(|x| x.0 == e).map(|i| i + 1));
            let text = |i: usize| i.checked_sub(1).map_or("As it is".to_owned(), |i| EASES[i].1.to_owned());
            let name = text(now.unwrap_or(0));
            if let Some(i) = w::Combo::new(&name).name("Movement").show(ui, now, EASES.len() + 1, text) {
                self.ease = i.checked_sub(1).map(|i| EASES[i].0);
            }
        });
        ui.add_space(4.0);
        w::check(ui, &mut self.usual, "Also for new transitions");
        ui.add_space(6.0);
        match buttons(ui, "Apply", self.all || !self.ids.is_empty(), &["Cancel"]) {
            Some(0) => {
                let (dur, ease) = (Time::from_secs(self.secs), self.ease);
                let ids = Some(&self.ids[..]).filter(|_| !self.all);
                let n = app.ed.edit("Change speed of transitions", |p| {
                    edit::change_transitions(p, ids, |t| {
                        t.dur = dur;
                        t.ease = ease.unwrap_or(t.ease);
                    })
                });
                if self.usual {
                    app.settings.editing.transition = self.secs;
                }
                if n == 0 {
                    app.toasts.info("There are no transitions there.");
                }
                false
            }
            r => r.is_none(),
        }
    }
}

/// Clip > Speed of animations: how texts come and go, and keyframes.
pub(super) struct Animations {
    ids: Vec<ClipId>,
    percent: f64,
    all_texts: bool,
    texts: bool,
    keys: bool,
}

impl Animations {
    pub fn new(app: &App) -> Animations {
        let ids = picked(app);
        let s = app.ed.project().seq();
        let text = ids.iter().filter_map(|i| s.clip(*i)).find_map(Clip::text).cloned();
        let moves = |c: &Clip| c.props.0.values().chain(c.effects.iter().flat_map(|e| &e.params)).any(Param::animated);
        Animations {
            percent: 100.0,
            all_texts: ids.is_empty(),
            texts: text.is_some() || ids.is_empty(),
            keys: ids.iter().filter_map(|i| s.clip(*i)).any(moves),
            ids,
        }
    }
}

impl Dialog for Animations {
    fn title(&self) -> Cow<'static, str> {
        "Speed of animations".into()
    }
    fn width(&self) -> f32 {
        400.0
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        w::row(ui, "Speed", |ui| {
            let meta = Meta { unit: Unit::Percent, decimals: 0, ..w::number(100.0, 10.0, 1000.0) };
            NumberField::new(&mut self.percent, &meta).width(92.0).name("Speed").show(ui);
        });
        w::row(ui, "", |ui| {
            let mut now = self.percent.round() as i32;
            let steps = [(50, "50"), (75, "75"), (100, "100"), (150, "150"), (200, "200"), (300, "300")];
            if w::segmented(ui, &mut now, &steps).changed() {
                self.percent = now as f64;
            }
        });
        ui.add_space(4.0);
        let some = !self.ids.is_empty();
        w::check(ui, &mut self.texts, "How titles and captions come and go");
        if self.texts && some {
            ui.horizontal(|ui| {
                ui.add_space(22.0);
                w::check(ui, &mut self.all_texts, "Also of all others in the sequence");
            });
        }
        ui.add_enabled_ui(some, |ui| w::check(ui, &mut self.keys, "Keyframes of the selected clips"));
        w::note(ui, "200 % takes half as long. Texts get this speed, keyframes get that much faster than now.");
        ui.add_space(6.0);
        match buttons(ui, "Apply", self.texts || (self.keys && some), &["Cancel"]) {
            Some(0) => {
                let speed = self.percent;
                app.ed.edit("Change speed of animations", |p| {
                    if self.keys {
                        edit::stretch_keys(p, &self.ids, speed / 100.0);
                    }
                    let open = p.seq_mut().all_tracks_mut().filter(|(_, t)| self.texts && !t.lock);
                    for c in open.flat_map(|(_, t)| &mut t.clips) {
                        if (self.all_texts || self.ids.contains(&c.id))
                            && let Some(t) = c.text_mut()
                        {
                            (t.in_speed, t.out_speed) = (speed, speed);
                        }
                    }
                });
                false
            }
            r => r.is_none(),
        }
    }
}
