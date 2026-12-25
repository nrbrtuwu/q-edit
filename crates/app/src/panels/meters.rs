//! Meters: how loud it is, now (peak, short-term) and over the whole listening (integrated).
use crate::App;
use crate::commands::Cmd;
use crate::panels::Action;
use crate::theme::{self, theme};
use crate::widgets::{self as w, Level};
use egui::{Align, Rect, Sense, Ui, pos2, vec2};
use qedit_audio::{Meter, Meters};
use serde::{Deserialize, Serialize};
use std::time::Instant;

/// What the panel remembers.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// What the playback engine reported last; None while nothing plays. The engine's side writes it.
    #[serde(skip)]
    pub feed: Option<Meters>,
    /// Short-term loudness, ten times a second of playing, since the last reset.
    #[serde(skip)]
    heard: Vec<f32>,
    #[serde(skip)]
    last: Option<Instant>,
    #[serde(skip)]
    peak: f32,
    #[serde(skip)]
    clipped: bool,
}

/// The levels of what is heard right now.
pub(crate) fn levels(app: &App) -> Option<Meters> {
    app.ui.meters.feed.clone()
}

/// Linear amplitude as dB of full scale.
pub(crate) fn db(x: f32) -> f32 {
    20.0 * x.max(1e-10).log10()
}

/// One channel of a meter as the widget wants it.
pub(crate) fn level(m: &Meter, ch: usize) -> Level {
    Level { peak: db(m.peak[ch]), rms: db(m.rms[ch]), hold: db(m.hold[ch]) }
}

/// The empty end of the meters, from the setting.
pub(crate) fn range(app: &App) -> f32 {
    use crate::settings::MeterScale::*;
    match app.settings.sound.meter_scale {
        Db30 => -30.0,
        Db60 => -60.0,
        Db90 => -90.0,
    }
}

/// Integrated loudness from short-term readings, with the gates of BS.1770 (-70 LUFS, then -10 LU).
fn integrated(readings: &[f32]) -> Option<f32> {
    let above = |gate: f32| {
        let (sum, n) = readings
            .iter()
            .filter(|&&l| l > gate)
            .fold((0.0f64, 0), |(s, n), &l| (s + 10f64.powf(f64::from(l) / 10.0), n + 1));
        (n > 0).then(|| (10.0 * (sum / f64::from(n)).log10()) as f32)
    };
    above((above(-70.0)? - 10.0).max(-70.0))
}

/// Forgets peaks, the clip light and the integrated loudness.
pub(crate) fn reset(app: &mut App) {
    let s = &mut app.ui.meters;
    s.heard.clear();
    (s.peak, s.clipped) = (0.0, false);
    if let Some(m) = &mut s.feed {
        m.reset_clip();
    }
}

fn lufs_text(l: Option<f32>) -> String {
    l.map_or_else(|| "–".into(), |l| format!("{l:.1}"))
}

/// Draws the panel into `ui`, which fills it.
pub fn show(app: &mut App, ui: &mut Ui) {
    let t = theme(ui);
    let m = levels(app);
    let master = m.as_ref().map(|m| m.master).unwrap_or_default();
    let short = m.as_ref().and_then(Meters::lufs);
    let playing = app.transport.playing();
    let s = &mut app.ui.meters;
    s.peak = s.peak.max(master.peak[0]).max(master.peak[1]);
    s.clipped |= master.clipped;
    if playing
        && let Some(l) = short
        && s.last.is_none_or(|at| at.elapsed().as_millis() >= 100)
    {
        s.heard.push(l);
        s.last = Some(Instant::now());
    }
    let (peak, clipped, whole) = (s.peak, s.clipped, integrated(&s.heard));
    let target = app.settings.sound.loudness as f32;
    let range = range(app);

    let room = ui.available_rect_before_wrap().shrink2(vec2(8.0, 6.0));
    let click = ui.interact(room, ui.scope_id().with("meters"), Sense::click());
    let click = w::tip(click, "Meters", "", "Peak in dB, loudness in LUFS: of the last seconds, since the reset, and what to aim for. Click to reset.");
    // the numbers go below the meter, or nowhere if the panel is very low
    let lines = if room.height() > 190.0 { 4.0 } else { 0.0 };
    let (numbers, top) = w::cut_bottom(room, lines * 17.0);
    let (light, top) = w::cut_top(top, 14.0);
    let bars = top.shrink2(vec2(0.0, 7.0));
    const SCALE: f32 = 20.0;
    let bar = ((bars.width() - 2.0 * SCALE) / 2.0 - 2.0).clamp(4.0, 22.0).round();
    let left = (bars.center().x - bar - 1.0).round();
    let p = ui.painter().clone();
    for i in 0..2 {
        let x = left + i as f32 * (bar + 2.0);
        let r = bars.with_min_x(x).with_max_x(x + bar);
        w::meter(&p, r, level(&master, i), range, &t);
        let lamp = Rect::from_min_max(pos2(x, light.top()), pos2(x + bar, light.top() + 6.0));
        p.rect_filled(lamp, 1.0, if clipped { t.error } else { t.input });
    }
    let right = left + 2.0 * bar + 7.0;
    w::meter_scale(&p, bars.with_min_x(right).with_max_x(right + SCALE), range, &t);
    // the short-term loudness as a mark beside the meter, and the target it should meet
    let y = |v: f32| egui::lerp(bars.top()..=bars.bottom(), (v / range).clamp(0.0, 1.0));
    let mark = |v: f32, color| {
        p.hline(left - 9.0..=left - 3.0, y(v), egui::Stroke::new(2.0, color));
    };
    mark(target, t.accent);
    if let Some(l) = short {
        mark(l, if (l - target).abs() <= 1.0 { t.good } else { t.warn });
    }
    if lines > 0.0 {
        let rows = [
            ("Peak", if peak > 0.0 { format!("{:.1} dB", db(peak)) } else { "–".into() }),
            ("Short-term", format!("{} LUFS", lufs_text(short))),
            ("Integrated", format!("{} LUFS", lufs_text(whole))),
            ("Target", format!("{target:.0} LUFS")),
        ];
        // in a narrow column the numbers go without their units, which the tooltip explains
        let narrow = [
            ("Peak", if peak > 0.0 { format!("{:.1}", db(peak)) } else { "–".into() }),
            ("Short", lufs_text(short)),
            ("Long", lufs_text(whole)),
            ("Aim", format!("{target:.0}")),
        ];
        let rows = if numbers.width() > 130.0 { rows } else { narrow };
        for (i, (name, value)) in rows.iter().enumerate() {
            let r = Rect::from_min_size(numbers.min + vec2(0.0, i as f32 * 17.0), vec2(numbers.width(), 17.0));
            let color = if i == 0 && peak > 1.0 { t.error } else { t.text };
            w::text_in(&p, r, *name, theme::small(), t.dim, Align::Min);
            w::text_in(&p, r, value, theme::small(), color, Align::Max);
        }
    }
    if click.clicked() {
        reset(app);
    }
}

/// Buttons at the right end of the panel's header, from right to left.
pub fn header(app: &mut App, ui: &mut Ui) {
    let items = [(-14, "-14 LUFS"), (-16, "-16 LUFS"), (-23, "-23 LUFS")];
    if let Some(v) = pick(ui, "Loudness target", &(app.settings.sound.loudness as i32), &items, 110.0) {
        app.settings.sound.loudness = f64::from(v);
    }
}

/// A drop-down with a name for screen readers; the value that was chosen.
pub(crate) fn pick<T: PartialEq + Clone>(ui: &mut Ui, name: &str, value: &T, items: &[(T, &str)], width: f32) -> Option<T> {
    let selected = items.iter().position(|i| i.0 == *value);
    let current = selected.map_or("", |i| items[i].1);
    let combo = w::Combo::new(current).name(name).width(width.min(ui.available_width()));
    combo.show(ui, selected, items.len(), |i| items[i].1.into()).map(|i| items[i].0.clone())
}

/// Commands of this panel.
pub const CMDS: &[Cmd] = &[Cmd {
    id: "meters-reset",
    name: "Reset meters",
    help: "Forgets the highest peak and starts the integrated loudness anew.",
    menu: "Playback",
    at: 420,
    run: reset,
    ..Cmd::NEW
}];

/// Whether one of the common commands makes sense while this panel is the active one.
pub fn can(_app: &App, _what: Action) -> bool {
    false
}

/// Carries it out; only called if [`can`] says so.
pub fn act(_app: &mut App, _what: Action) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integrated_loudness_ignores_silence() {
        let mut r = vec![-16.0; 50];
        r.extend([-90.0; 500]);
        r.extend([-40.0; 20]);
        assert!((integrated(&r).unwrap() + 16.0).abs() < 0.1);
        assert_eq!(integrated(&[]), None);
    }
}
