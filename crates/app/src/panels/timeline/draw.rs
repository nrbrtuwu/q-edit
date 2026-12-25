//! Draws the tracks with their clips, and what lies over them: playhead, snapping, selections being made.
use super::art::Supply;
use super::clip::{self, Cx, Facts};
use super::mouse::{Hit, Note, What};
use super::view::{self, Map};
use super::{Shown, Tool};
use crate::App;
use crate::icons::Icon;
use crate::theme::{self, theme};
use crate::widgets as w;
use egui::{Align, Color32, Id, LayerId, Order, Painter, Rect, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use qedit_core::*;
use std::collections::HashSet;

/// Lanes and clips of both halves; only what can be seen.
pub(super) fn tracks(app: &mut App, ui: &Ui, m: &Map, p: &Shown) {
    let t = theme(ui);
    let mut textures = std::mem::take(&mut app.ui.timeline.textures);
    textures.next_frame();
    let st = &mut app.ui.timeline;
    if st.preview.is_some() || st.facts.revision != app.ed.revision() {
        let revision = if st.preview.is_some() { 0 } else { app.ed.revision() };
        st.facts = Facts::of(p, revision);
    }
    let picked: HashSet<ClipId> = app.sel.clips.iter().collect();
    let st = &app.ui.timeline;
    let art: &dyn Supply = st.supply.as_deref().unwrap_or(&app.art);
    let cx = Cx {
        art,
        t: &t,
        s: &app.settings.timeline,
        p,
        m,
        facts: &st.facts,
        hover: st.hover,
        ghosts: st.preview.as_ref().map_or(&[], |x| &x.new),
        picked: &picked,
        transition: app.sel.transition,
    };
    let seq = p.seq();
    let (from, to) = (m.time(m.lanes.left() - 4.0), m.time(m.lanes.right() + 4.0));
    let last_a = seq.audio.len().saturating_sub(1);
    for half in [m.video, m.audio] {
        let paint = ui.painter().with_clip_rect(half.intersect(ui.clip_rect()));
        paint.rect_filled(half, 0.0, t.window);
        for row in &m.rows {
            let video = row.track.kind == TrackKind::Video;
            if video != (half == m.video) || row.bottom() < half.top() || row.top > half.bottom() {
                continue;
            }
            let Some(track) = seq.track(row.track) else { continue };
            let heard = seq.audible(row.track);
            let lane = Rect::from_x_y_ranges(half.x_range(), row.y());
            let mut ground = clip::ground(&t);
            if app.sel.track == Some(row.track) {
                ground = theme::mix(ground, t.text, 0.025);
            }
            // a line of window colour between two tracks
            let lane = if video {
                lane.with_min_y(lane.top() + 1.0)
            } else if row.track.index == last_a {
                lane
            } else {
                lane.with_max_y(lane.bottom() - 1.0)
            };
            paint.rect_filled(lane, 0.0, ground);
            let first = track.clips.partition_point(|c| c.end() < from);
            let seen = || track.clips[first..].iter().take_while(|c| c.start <= to);
            // of clips narrower than a pixel only as many as there are pixels
            let mut covered = f32::MIN;
            for c in seen() {
                let right = m.x(c.end());
                if right > covered {
                    clip::draw(&cx, &paint, &mut textures, row, track, c, heard);
                    covered = right;
                }
            }
            for c in seen() {
                for (start, x) in [(true, c.trans_in), (false, c.trans_out)] {
                    if let Some(x) = x
                        && let Some(r) = clip::transition_rect(m, row, c, start, cx.s.clip_names)
                    {
                        clip::transition(&cx, &paint, r, c.id, start, x.kind);
                    }
                }
            }
            if track.lock {
                paint.rect_filled(lane, 0.0, t.window.gamma_multiply(0.35));
                clip::hatch(&paint, lane, t.text.gamma_multiply(0.07), 10.0);
            }
        }
    }
    app.ui.timeline.textures = textures;
}

fn dashed(paint: &Painter, r: Rect, line: Stroke) {
    let c = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
    paint.extend(Shape::dashed_line(&c, line, 4.0, 3.0));
}

fn gap(app: &App, paint: &Painter, m: &Map, t: &theme::Theme, g: crate::selection::Gap, selected: bool) {
    let Some(row) = m.row(g.track) else { return };
    let r = m.stretch(row, g.from, g.to);
    let r = r.with_min_x(r.left().max(m.lanes.left() - 20.0)).with_max_x(r.right().min(m.lanes.right() + 20.0));
    let paint = paint.with_clip_rect(paint.clip_rect().intersect(m.half(g.track.kind)));
    let (fill, line) = if selected { (t.accent, t.accent) } else { (t.text, t.faint) };
    paint.rect_filled(r, 3.0, fill.gamma_multiply(if selected { 0.2 } else { 0.045 }));
    dashed(&paint, r.shrink(0.5), Stroke::new(1.0, line));
    let text = view::amount(app.settings.look.timecode, m.fps, g.to - g.from, false);
    if r.width() > w::text_width(&paint, &text, theme::small()) + 14.0 && r.height() > 15.0 {
        let color = if selected { t.text } else { t.dim };
        w::text_in(&paint, r, text, theme::small(), color, Align::Center);
    }
}

/// Marks, gaps, the selection being drawn, snapping, the blade and the playhead.
pub(super) fn over(app: &mut App, ui: &Ui, m: &Map, p: &Shown) {
    let t = theme(ui);
    let seq = p.seq();
    let paint = ui.painter().with_clip_rect(m.lanes.intersect(ui.clip_rect()));
    let st = &app.ui.timeline;
    let upright = |t: Time| (m.x(t) * m.ppp).floor() / m.ppp + m.px() / 2.0;
    for mark in &seq.markers {
        if m.shows(mark.t) {
            let color = t.label(mark.label).unwrap_or(t.dim).gamma_multiply(0.3);
            paint.vline(upright(mark.t), m.lanes.y_range(), Stroke::new(m.px(), color));
        }
    }
    // what lies outside of the marks isn't exported
    if seq.mark_in.is_some() || seq.mark_out.is_some() {
        let (a, b) = seq.range();
        let shade = t.window.gamma_multiply(0.34);
        for r in [m.lanes.with_max_x(m.x(a)), m.lanes.with_min_x(m.x(b))] {
            if r.is_positive() {
                paint.rect_filled(r, 0.0, shade);
            }
        }
    }
    if let Some(Hit::Gap { track, from, to }) = st.hover
        && st.tool == Tool::Select
    {
        gap(app, &paint, m, &t, crate::selection::Gap { track, from, to }, false);
    }
    if let Some(g) = app.sel.gap {
        gap(app, &paint, m, &t, g, true);
    }
    if let Some(x) = &st.preview
        && let Some(place) = x.place(m, p)
    {
        paint.rect_filled(place, 3.0, t.accent.gamma_multiply(0.22));
        paint.rect_stroke(place, 3.0, Stroke::new(2.0, t.accent), StrokeKind::Inside);
    }
    if let Some(g) = &st.grab {
        let faint = Stroke::new(1.0, t.text.gamma_multiply(0.45));
        for (track, a, b) in &g.was {
            if let Some(row) = m.row(*track) {
                dashed(&paint, m.stretch(row, *a, *b).shrink(0.5), faint);
            }
        }
        let area = Rect::from_two_pos(pos2(m.x(g.time), g.from.y), g.at);
        if matches!(g.what, What::Band { .. }) {
            paint.rect_filled(area, 0.0, t.accent.gamma_multiply(0.14));
            paint.rect_stroke(area, 0.0, Stroke::new(1.0, t.accent), StrokeKind::Inside);
        } else if matches!(g.what, What::Zoom) {
            let area = Rect::from_x_y_ranges(area.x_range(), m.lanes.y_range());
            paint.rect_filled(area, 0.0, t.text.gamma_multiply(0.08));
            paint.rect_stroke(area, 0.0, Stroke::new(1.0, t.text), StrokeKind::Inside);
        }
    }
    if let Some((at, track, all)) = st.blade {
        let rows = m.rows.iter().filter(|r| all || r.track == track);
        for r in rows.filter(|r| seq.track(r.track).is_some_and(|x| !x.lock)) {
            let paint = paint.with_clip_rect(paint.clip_rect().intersect(m.half(r.track.kind)));
            paint.vline(upright(at), r.y(), Stroke::new(1.0, t.text));
        }
    }
    let x = upright(app.playhead);
    if m.shows(app.playhead) {
        // a dark edge keeps it visible on bright pictures
        let line = Rect::from_center_size(pos2(x, m.lanes.center().y), vec2(3.0, m.lanes.height()));
        paint.rect_filled(line, 0.0, t.window.gamma_multiply(0.35));
        paint.vline(x, m.lanes.y_range(), Stroke::new(m.px().max(1.0), t.playhead));
    }
    if let Some(s) = st.snapped {
        paint.vline(upright(s), m.lanes.y_range(), Stroke::new(1.0, t.warn));
    }
}

/// A small tag beside the mouse: what a drag does right now.
pub(super) fn note(ui: &Ui, n: &Note) {
    let t = theme(ui);
    let p = ui.ctx().layer_painter(LayerId::new(Order::Tooltip, Id::unique("timeline note")));
    let mut lines = vec![];
    for (i, text) in n.lines.iter().enumerate() {
        let (font, color) = match (i, n.warn) {
            (0, _) => (theme::bold(12.5), t.text),
            (_, true) => (theme::small(), t.warn),
            _ => (theme::small(), t.dim),
        };
        lines.push(p.layout_no_wrap(text.clone(), font, Color32::PLACEHOLDER));
        let last = lines.len() - 1;
        lines[last] = p.layout_no_wrap(text.clone(), lines[last].job.sections[0].format.font_id.clone(), color);
    }
    let icon = if n.icon.is_some() { 20.0 } else { 0.0 };
    let width = lines.iter().map(|g| g.size().x).fold(0.0, f32::max);
    let height: f32 = lines.iter().map(|g| g.size().y).sum();
    let size = if lines.is_empty() {
        vec2(22.0, 22.0)
    } else {
        vec2(width + icon + 16.0, height.max(14.0) + 9.0)
    };
    let screen = ui.ctx().content_rect();
    let mut at = n.at + vec2(14.0, 16.0);
    at.x = at.x.min(screen.right() - size.x - 4.0);
    at.y = at.y.min(screen.bottom() - size.y - 4.0);
    let r = Rect::from_min_size(at, size);
    p.rect(r, theme::RADIUS, t.popup, Stroke::new(1.0, t.line), StrokeKind::Inside);
    if let Some(i) = n.icon {
        let place = if lines.is_empty() { r.center() } else { pos2(r.left() + 14.0, r.center().y) };
        w::icon_at(&p, i, Rect::from_center_size(place, vec2(14.0, 14.0)), t.text);
    }
    let mut y = r.top() + 4.0;
    for g in lines {
        let h = g.size().y;
        p.galley(pos2(r.left() + 8.0 + icon, y), g, t.text);
        y += h;
    }
}

/// The mouse of the blade: the razor itself, with a dark edge so that it can be seen everywhere.
pub(super) fn razor(ui: &Ui, at: egui::Pos2) {
    let t = theme(ui);
    let p = ui.ctx().layer_painter(LayerId::new(Order::Tooltip, Id::unique("timeline blade")));
    let r = Rect::from_center_size(at + vec2(9.0, -2.0), vec2(20.0, 20.0));
    for d in [vec2(1.0, 0.0), vec2(-1.0, 0.0), vec2(0.0, 1.0), vec2(0.0, -1.0)] {
        w::icon_at(&p, Icon::Blade, r.translate(d), t.window);
    }
    w::icon_at(&p, Icon::Blade, r, t.text);
}
