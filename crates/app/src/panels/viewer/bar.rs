//! What is under the picture: a line to move the playhead on, the time, the buttons. Also used by the source viewer and
//! in full screen.
use crate::App;
use crate::commands::{self, cmd_button};
use crate::icons::Icon;
use crate::panels::timeline::time_text;
use crate::theme::{self, theme};
use crate::widgets::{self as w, IconBtn};
use egui::{Align, Align2, CursorIcon, Id, Key, Rect, Sense, Stroke, Ui, pos2, vec2};
use qedit_core::{Fps, Meta, Time, Unit, parse_time};

/// Height of the line for the playhead.
pub const SCRUB: f32 = 14.0;

/// Reads a position somebody typed: "1:20" and "1:02:03:04" are times, "90" is a frame, "2s" and "2.5" are seconds;
/// with + or - in front it is an amount from here ("+15" = fifteen frames on).
pub fn position(text: &str, fps: Fps, from: Time) -> Option<Time> {
    let text = text.trim().to_lowercase();
    let (sign, body) = match text.chars().next()? {
        '+' => (1, text[1..].trim()),
        '-' => (-1, text[1..].trim()),
        _ => (0, text.as_str()),
    };
    let amount = if !body.is_empty() && body.chars().all(|c| c.is_ascii_digit()) {
        fps.time(body.parse().ok()?)
    } else {
        parse_time(body.strip_suffix('s').unwrap_or(body), fps, Time::ZERO)?
    };
    let t = match sign {
        0 => amount,
        s => fps.time(fps.frame(from) + s * fps.frame(amount + Time(1))),
    };
    Some(t.max(Time::ZERO))
}

/// A time that turns into a text field when it is clicked. Returns what was typed.
pub fn time_field(ui: &mut Ui, name: &str, shown: &str, width: f32) -> Option<String> {
    let t = theme(ui);
    let id = ui.scope_id().with(name);
    let typed: Option<String> = ui.data(|d| d.get_temp(id));
    let Some(mut text) = typed else {
        let (rect, r) = ui.allocate_exact_size(vec2(width, t.row), Sense::click());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
        let back = w::react(ui, &r, t.panel, t.control, t.pressed);
        ui.painter().rect_filled(rect, theme::RADIUS, back);
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, shown, theme::bold(13.0), t.text);
        w::focus_ring(ui, &r, rect, theme::RADIUS);
        let r = w::tip(r, name, "", "Click and type where to go: 1:20, 90 (a frame), +15, -2s.");
        if r.on_hover_cursor(CursorIcon::Text).clicked() {
            ui.data_mut(|d| d.insert_temp(id, String::new()));
            ui.ctx().request_repaint();
        }
        return None;
    };
    let r = w::text_field_sized(ui, &mut text, shown, width);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, name));
    let first = id.with("asked");
    if !ui.data(|d| d.get_temp::<bool>(first)).unwrap_or(false) {
        r.request_focus();
        ui.data_mut(|d| d.insert_temp(first, true));
    } else if r.lost_focus() || !r.has_focus() {
        ui.data_mut(|d| {
            d.remove::<String>(id);
            d.remove::<bool>(first);
        });
        return ui.input(|i| i.key_pressed(Key::Enter)).then_some(text);
    }
    ui.data_mut(|d| d.insert_temp(id, text));
    None
}

/// A thin line for the whole length with the marked part and a playhead to drag. Returns where it was dragged to.
pub fn scrubber(ui: &Ui, rect: Rect, name: &str, len: Time, now: Time, marks: (Option<Time>, Option<Time>)) -> Option<Time> {
    let t = theme(ui);
    let r = ui.interact(rect, ui.scope_id().with(name), Sense::click_and_drag());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ScrollBar, true, name));
    let line = rect.shrink2(vec2(10.0, 0.0));
    let len = len.secs().max(1e-6);
    let x = |time: Time| line.left() + (time.secs() / len).clamp(0.0, 1.0) as f32 * line.width();
    let hot = w::fade(ui, r.id.with("hover"), r.hovered() || r.dragged());
    let (p, y, h) = (ui.painter(), rect.center().y, 1.5 + hot);
    let bar = |a: f32, b: f32| Rect::from_min_max(pos2(a, y - h), pos2(b.max(a), y + h));
    p.rect_filled(bar(line.left(), line.right()), h, theme::mix(t.control, t.pressed, hot));
    if marks.0.is_some() || marks.1.is_some() {
        let (a, b) = (marks.0.map_or(line.left(), x), marks.1.map_or(line.right(), x));
        p.rect_filled(bar(a, b), h, t.accent.gamma_multiply(0.75));
        for m in [marks.0.map(|_| a), marks.1.map(|_| b)].into_iter().flatten() {
            p.vline(m, y - 4.0..=y + 4.0, Stroke::new(1.5, t.accent));
        }
    }
    let head = x(now);
    p.vline(head, rect.top() + 1.0..=rect.bottom() - 1.0, Stroke::new(1.5, t.playhead));
    p.circle_filled(pos2(head, y), 3.0 + 1.5 * hot, t.playhead);
    if r.is_pointer_button_down_on() || r.dragged() {
        let mouse = r.interact_pointer_pos()?;
        let part = ((mouse.x - line.left()) / line.width().max(1.0)).clamp(0.0, 1.0) as f64;
        return Some(Time::from_secs(part * len));
    }
    None
}

/// The big button that plays and pauses.
pub fn play_button(ui: &mut Ui, playing: bool, keys: &str) -> bool {
    let (icon, name) = if playing { (Icon::Pause, "Pause") } else { (Icon::Play, "Play") };
    IconBtn::new(icon, name).keys(keys).big().show(ui).clicked()
}

/// The preview's volume: a button that mutes, and a slider where there is room.
pub fn volume(app: &mut App, ui: &mut Ui, slider: bool) {
    const META: Meta = Meta {
        name: "Preview volume",
        unit: Unit::Percent,
        default: 100.0,
        min: 0.0,
        max: 100.0,
        soft_min: 0.0,
        soft_max: 100.0,
        step: 1.0,
        decimals: 0,
    };
    if slider {
        let mut v = app.settings.sound.volume as f64;
        if w::slider_bar(ui, &mut v, &META, 76.0).changed {
            app.settings.sound.volume = v as f32;
        }
    }
    let muted = app.ui.mixer.mute || app.settings.sound.volume <= 0.0;
    let icon = match app.settings.sound.volume {
        _ if muted => Icon::VolumeMute,
        v if v < 50.0 => Icon::VolumeLow,
        _ => Icon::Volume,
    };
    let keys = app.keys.label("mute").to_owned();
    let name = if muted { "Sound on" } else { "Mute" };
    let help = "Only for listening here, the export keeps its sound.";
    if IconBtn::new(icon, name).keys(&keys).help(help).on(muted).show(ui).clicked() {
        app.run("mute");
    }
}

/// The time of the playhead as people chose to read it.
pub fn now_text(app: &App, t: Time) -> String {
    time_text(app.settings.look.timecode, app.fps(), t)
}

const ALL: &[&str] =
    &["go-start", "previous-cut", "frame-back", "play", "frame-forward", "next-cut", "go-end", "loop"];
const SOME: &[&str] = &["previous-cut", "frame-back", "play", "frame-forward", "next-cut"];

/// The line and the buttons under the picture.
pub fn show(app: &mut App, ui: &mut Ui, scrub: Rect, rect: Rect) {
    let t = theme(ui);
    let (len, marks) = {
        let s = app.ed.project().seq();
        (s.end(), (s.mark_in, s.mark_out))
    };
    if let Some(to) = scrubber(ui, scrub, "Position", len, app.playhead, marks) {
        let to = app.fps().round(to).min(len);
        if to != app.playhead {
            app.pause();
            app.seek(to);
        }
    }
    let width = rect.width();
    let ids = match width {
        w if w > 560.0 => ALL,
        w if w > 330.0 => SOME,
        _ => &["play"],
    };
    let step = 29.0;
    let mid = ids.len() as f32 * step + 6.0;
    let time_width = 92.0;
    let from = (rect.center().x - mid / 2.0).max(rect.left() + time_width + 12.0).round();
    let left = Rect::from_min_max(rect.min, pos2(from - 4.0, rect.bottom()));
    let middle = Rect::from_min_max(pos2(from, rect.top()), pos2(from + mid, rect.bottom()));
    let right = Rect::from_min_max(pos2(middle.right() + 4.0, rect.top()), rect.max - vec2(6.0, 0.0));
    w::at(ui, left.shrink2(vec2(6.0, 0.0)), |ui| {
        ui.horizontal_centered(|ui| {
            let now = now_text(app, app.playhead);
            if let Some(typed) = time_field(ui, "Playhead", &now, time_width) {
                match position(&typed, app.fps(), app.playhead) {
                    Some(to) => app.seek(to),
                    None if typed.trim().is_empty() => {}
                    None => app.toasts.warn(format!("\"{}\" is no time. Try 1:20, 90, +15 or -2s.", typed.trim())),
                }
            }
            if left.width() > 200.0 {
                let r = ui.available_rect_before_wrap();
                let text = now_text(app, len);
                w::text_in(ui.painter(), r.shrink2(vec2(4.0, 0.0)), text, theme::body(), t.faint, Align::Min);
            }
        });
    });
    w::at(ui, middle, |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            for id in ids {
                if *id == "play" {
                    let keys = app.keys.label("play").to_owned();
                    if play_button(ui, app.transport.playing(), &keys) {
                        app.run("play");
                    }
                } else {
                    cmd_button(ui, app, id);
                }
            }
        });
    });
    w::at(ui, right, |ui| {
        w::right(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            let more = IconBtn::new(Icon::Dots, "More").show(ui);
            w::menu_below(&more, |ui| commands::menu(ui, app, MORE));
            let mut room = right.width() - step;
            let mut fits = |w: f32| {
                room -= w;
                room >= 0.0
            };
            if fits(step) {
                cmd_button(ui, app, "full-screen");
            }
            if fits(step) {
                let slider = fits(79.0 + 6.0 * step);
                room += if slider { 6.0 * step } else { 79.0 + 6.0 * step };
                volume(app, ui, slider);
            }
            for id in ["frame-save", "crop", "mark-out", "mark-in", "compare"] {
                room -= step;
                if room >= 0.0 {
                    cmd_button(ui, app, id);
                }
            }
        });
    });
}

/// Everything the viewer can do, also where there is no room for buttons.
pub const MORE: &[&str] = &[
    "mark-in",
    "mark-out",
    "mark-clear",
    "-",
    "loop",
    "play-around",
    "go-time",
    "-",
    "crop",
    "crop-frame",
    "handles",
    "anchor-move",
    "-",
    "compare",
    ">View/Guides",
    ">View/Zoom picture",
    "-",
    "frame-save",
    "frame-copy",
    "-",
    "mute",
    "full-screen",
    "second-screen",
];

/// A place for values that belong to one viewer, however often it is drawn.
pub fn id(name: &str) -> Id {
    Id::unique(("viewer", name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_positions() {
        let fps = Fps::new(25, 1);
        let s = Time::from_secs;
        let at = |text| position(text, fps, s(10.0));
        assert_eq!((at("1:20"), at("90"), at("2s"), at("2.5")), (Some(s(80.0)), Some(s(3.6)), Some(s(2.0)), Some(s(2.5))));
        assert_eq!((at("+15"), at("-2s"), at("-1:00")), (Some(s(10.6)), Some(s(8.0)), Some(Time::ZERO)));
        assert_eq!((at("00:00:02:05"), at("+5f")), (Some(s(2.2)), Some(s(10.2))));
        assert_eq!((at(""), at("abc"), at("+")), (None, None, None));
    }
}
