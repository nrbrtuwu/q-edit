//! Captions: all captions as a list to read, correct and time. The selection is the timeline's, so the inspector
//! styles whatever is picked here.
mod auto;

use crate::commands::{self, Cmd};
use crate::icons::Icon;
use crate::overlay::{self, Dialog};
use crate::panels::{Action, Panel};
use crate::theme::{self, theme};
use crate::widgets::{self as w, Btn, IconBtn};
use crate::App;
use egui::{Align, Id, Key, Modifiers, Rect, Sense, Ui, pos2, vec2};
use qedit_core::captions::{self, Caption};
use qedit_core::edit::{self, Place};
use qedit_core::{Clip, ClipId, Time, Word, parse_time, subtitles, timecode};
use serde::{Deserialize, Serialize};

const ROW: f32 = 46.0;
/// Longest line that is still comfortable to read.
const LINE: usize = captions::LONG;
/// Fastest comfortable reading speed, letters per second.
const SPEED: f64 = 20.0;

/// What the panel remembers. Kept from one run to the next, except for fields with `#[serde(skip)]`.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// What the auto captions dialog was last set to.
    pub auto: auto::Choices,
    #[serde(skip)]
    pub(crate) download: auto::Download,
    /// Only this video track (0 = V1), to work on one language at a time.
    #[serde(skip)]
    track: Option<usize>,
    /// The caption being typed in, and its words.
    #[serde(skip)]
    editing: Option<(ClipId, String)>,
    /// Where the cursor goes when the typing field appears (in letters).
    #[serde(skip)]
    cursor: Option<usize>,
    /// The word chip being corrected.
    #[serde(skip)]
    word: Option<(ClipId, usize, String)>,
    #[serde(skip)]
    finding: bool,
    #[serde(skip)]
    find: String,
    #[serde(skip)]
    replace: String,
    match_case: bool,
    /// Start and end as typed, for this caption.
    #[serde(skip)]
    times: Option<(ClipId, String, String)>,
    /// The row last scrolled into view.
    #[serde(skip)]
    shown: Option<ClipId>,
    #[serde(skip)]
    scroll: f32,
}

/// The captions listed, in time order.
fn listed(app: &App) -> Vec<(usize, &Clip)> {
    let only = app.ui.captions.track;
    let video = &app.ed.project().seq().video;
    let mut all: Vec<(usize, &Clip)> = video
        .iter()
        .enumerate()
        .filter(|(i, _)| only.is_none_or(|o| o == *i))
        .flat_map(|(i, t)| t.clips.iter().filter(|c| c.is_caption()).map(move |c| (i, c)))
        .collect();
    all.sort_by_key(|(i, c)| (c.start, *i));
    all
}

fn ids(app: &App) -> Vec<ClipId> {
    listed(app).iter().map(|(_, c)| c.id).collect()
}

fn text_of(app: &App, id: ClipId) -> String {
    app.ed.project().seq().clip(id).and_then(Clip::text).map_or_else(String::new, |t| t.text.clone())
}

/// Why a caption is hard to read, if it is.
fn warning(c: &Clip) -> Option<String> {
    let text = &c.text()?.text;
    let line = text.lines().map(|l| l.chars().count()).max().unwrap_or(0);
    let speed = text.chars().count() as f64 / c.dur.secs().max(0.001);
    if text.trim().is_empty() {
        Some("Empty".into())
    } else if line > LINE {
        Some(format!("A line of {line} letters; {LINE} are comfortable"))
    } else if speed > SPEED {
        Some(format!("{speed:.0} letters a second; more than {SPEED:.0} is hard to read"))
    } else {
        None
    }
}

fn typing_id() -> Id {
    Id::unique("caption typing")
}

fn stop_typing(app: &mut App) {
    if app.ui.captions.editing.take().is_some() {
        app.ed.end();
    }
}

/// Selects a caption and goes to it.
fn go(app: &mut App, id: ClipId) {
    app.sel.clear();
    app.sel.set_clips([id]);
    // what is picked here is there for its words and looks
    app.ui.inspector.tab = crate::panels::inspector::Tab::Text;
    if let Some(start) = app.ed.project().seq().clip(id).map(|c| c.start) {
        app.seek(start);
    }
}

fn start_typing(app: &mut App, id: ClipId, cursor: Option<usize>) {
    stop_typing(app);
    go(app, id);
    let text = text_of(app, id);
    app.ui.captions.cursor = Some(cursor.unwrap_or_else(|| text.chars().count()));
    app.ui.captions.editing = Some((id, text));
    app.ui.captions.shown = None;
}

/// Enter, Ctrl+Enter, Backspace at the start and Esc in the typing field.
fn typing_keys(app: &mut App, ui: &Ui) {
    let Some((id, text)) = app.ui.captions.editing.clone() else { return };
    let field = typing_id();
    if !ui.memory(|m| m.has_focus(field)) {
        return;
    }
    let range = egui::TextEdit::load_state(ui.ctx(), field).and_then(|s| s.cursor.char_range());
    let cursor = range.map(|r| r.primary.index.0);
    let at_start = range.is_some_and(|r| r.is_empty() && r.primary.index.0 == 0);
    let list = ids(app);
    let Some(here) = list.iter().position(|&x| x == id) else { return };
    let mods = ui.input(|i| i.modifiers);
    let take = |m: Modifiers, k: Key| ui.input_mut(|i| i.consume_key(m, k));
    if mods.command && take(Modifiers::COMMAND, Key::Enter) {
        let before: String = text.chars().take(cursor.unwrap_or(0)).collect();
        let word = before.split_whitespace().count();
        stop_typing(app);
        let new = app.ed.edit("Split caption", |p| captions::split_at_word(p, id, word));
        match new {
            Some(new) => start_typing(app, new, Some(0)),
            None => app.toasts.info("Put the cursor between two words to split the caption there."),
        }
    } else if !mods.shift && !mods.command && take(Modifiers::NONE, Key::Enter) {
        match list.get(here + 1) {
            Some(&next) => start_typing(app, next, None),
            None => stop_typing(app),
        }
    } else if at_start && here > 0 && take(Modifiers::NONE, Key::Backspace) {
        let previous = list[here - 1];
        let join = text_of(app, previous).trim().chars().count() + 1;
        stop_typing(app);
        if app.ed.edit("Merge captions", |p| captions::merge(p, previous, id)).is_some() {
            start_typing(app, previous, Some(join));
        }
    } else if take(Modifiers::NONE, Key::Escape) {
        stop_typing(app);
    }
}

/// Draws the panel into `ui`, which fills it.
pub fn show(app: &mut App, ui: &mut Ui) {
    let any = app.ed.project().seq().clips().any(|(_, c)| c.is_caption());
    if !any {
        stop_typing(app);
        app.ui.captions.track = None;
        let text = "Make them from speech, import a subtitle file or add them one by one.";
        let (_, top) = w::cut_bottom(ui.available_rect_before_wrap(), 76.0);
        // right below the first button
        let bottom = Rect::from_min_size(egui::pos2(top.left(), top.center().y + 74.0), vec2(top.width(), 60.0));
        w::at(ui, top, |ui| commands::empty(ui, app, Icon::Caption, "No captions yet", text, "captions-create"));
        w::at(ui, bottom, |ui| {
            ui.vertical_centered(|ui| {
                commands::cmd_text_button(ui, app, "captions-import", "Import subtitles");
                commands::cmd_text_button(ui, app, "captions-add", "Add a caption");
            });
        });
        return;
    }
    if app.ui.captions.editing.as_ref().is_some_and(|(id, _)| app.ed.project().seq().clip(*id).is_none()) {
        stop_typing(app);
    }
    typing_keys(app, ui);
    bars(app, ui);
    let lead = app.sel.lead(app.ed.project()).filter(|c| c.is_caption()).map(|c| c.id);
    let room = ui.available_rect_before_wrap();
    let below = if lead.is_some() && room.height() > 240.0 { 128.0 } else { 0.0 };
    let (bottom, top) = w::cut_bottom(room, below);
    w::at(ui, top, |ui| list(app, ui));
    if let Some(id) = lead.filter(|_| below > 0.0) {
        ui.painter().hline(bottom.x_range(), bottom.top(), (1.0, theme(ui).line));
        w::at(ui, bottom.shrink2(vec2(10.0, 8.0)), |ui| details(app, ui, id));
    }
}

fn bars(app: &mut App, ui: &mut Ui) {
    w::toolbar(ui, |ui| {
        commands::cmd_text_button(ui, app, "captions-create", "Auto captions");
        commands::cmd_button(ui, app, "captions-add");
        commands::cmd_button(ui, app, "captions-import");
        commands::cmd_button(ui, app, "captions-export");
        commands::cmd_button(ui, app, "captions-find");
        let more = IconBtn::new(Icon::Dots, "More").show(ui);
        w::menu_below(&more, |ui| {
            commands::menu(ui, app, &["captions-select-all", "captions-merge", "-", "captions-shift", "captions-clean", "-", "style-save"]);
        });
    });
    let tracks: Vec<usize> = {
        let video = &app.ed.project().seq().video;
        (0..video.len()).filter(|&i| video[i].clips.iter().any(Clip::is_caption)).collect()
    };
    if tracks.len() > 1 {
        w::toolbar(ui, |ui| {
            let video = &app.ed.project().seq().video;
            let names: Vec<String> =
                tracks.iter().map(|&i| video[i].name.clone().unwrap_or_else(|| format!("V{}", i + 1))).collect();
            let mut items = vec![(None, "All tracks")];
            items.extend(tracks.iter().zip(&names).map(|(&i, n)| (Some(i), n.as_str())));
            w::segmented(ui, &mut app.ui.captions.track, &items);
        });
    } else {
        app.ui.captions.track = None;
    }
    if app.ui.captions.finding {
        find_bar(app, ui);
    }
}

fn find_bar(app: &mut App, ui: &mut Ui) {
    let s = &mut app.ui.captions;
    let mut all = false;
    w::toolbar(ui, |ui| {
        let width = ((ui.available_width() - 130.0) / 2.0).clamp(60.0, 200.0);
        let r = w::text_field_sized(ui, &mut s.find, "Find", width);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Find"));
        let r = w::text_field_sized(ui, &mut s.replace, "Replace with", width);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Replace with"));
        w::check(ui, &mut s.match_case, "Aa").on_hover_text("Match capitals");
        all = Btn::new("Replace all").enabled(!s.find.is_empty()).show(ui).clicked();
    });
    if all {
        stop_typing(app);
        let (find, with, case) =
            (app.ui.captions.find.clone(), app.ui.captions.replace.clone(), app.ui.captions.match_case);
        let n = app.ed.edit("Replace in captions", |p| captions::find_replace(p, &find, &with, case));
        app.toasts.info(match n {
            0 => "Nothing found.".to_owned(),
            1 => "Replaced in 1 place.".to_owned(),
            n => format!("Replaced in {n} places."),
        });
    }
}

fn list(app: &mut App, ui: &mut Ui) {
    let t = theme(ui);
    let rows = ids(app);
    let fps = app.fps();
    // the one under the playhead, and what has to be in view
    let current = {
        let at = app.playhead;
        listed(app).iter().find(|(_, c)| c.covers(at)).map(|(_, c)| c.id)
    };
    let lead = app.sel.clips.lead().filter(|id| rows.contains(id));
    let want = if app.transport.playing() { current } else { lead.or(current) };
    let mut area = egui::ScrollArea::vertical().id_salt("captions").auto_shrink([false, false]);
    if want != app.ui.captions.shown {
        app.ui.captions.shown = want;
        if let Some(i) = want.and_then(|w| rows.iter().position(|&x| x == w)) {
            let (top, view) = (i as f32 * ROW, ui.available_height());
            let now = app.ui.captions.scroll;
            if top < now || top + ROW > now + view {
                area = area.vertical_scroll_offset((top - (view - ROW) / 2.0).max(0.0));
            }
        }
    }
    let keys = Id::unique("caption list");
    if ui.memory(|m| m.has_focus(keys)) {
        list_keys(app, ui, &rows);
    }
    ui.spacing_mut().item_spacing.y = 0.0;
    let out = area.show_rows(ui, ROW, rows.len(), |ui, visible| {
        for i in visible {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
            let id = rows[i];
            let Some(c) = app.ed.project().seq().clip(id).cloned() else { continue };
            let r = ui.interact(rect, Id::unique(("caption row", id)), Sense::click());
            let text = c.text().map_or("", |t| t.text.as_str()).to_owned();
            r.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Caption {}: {text}", i + 1))
            });
            let selected = app.sel.clips.contains(id);
            let p = ui.painter();
            if selected {
                p.rect_filled(rect, 0.0, theme::mix(t.panel, t.accent, 0.22));
            } else if r.hovered() {
                p.rect_filled(rect, 0.0, t.control);
            }
            if current == Some(id) {
                p.rect_filled(w::cut_left(rect, 3.0).0, 0.0, t.playhead);
            }
            p.hline(rect.x_range(), rect.bottom() - 0.5, (1.0, t.line));
            let (number, rest) = w::cut_left(rect.shrink2(vec2(8.0, 5.0)), 30.0);
            let (times, rest) = w::cut_left(rest, 84.0);
            let (mark, words) = w::cut_right(rest, 18.0);
            w::text_in(p, w::cut_top(number, 18.0).0, format!("{}", i + 1).as_str(), theme::small(), t.faint, Align::Min);
            let (a, b) = w::cut_top(times, 18.0);
            w::text_in(p, a, timecode(c.start, fps).as_str(), theme::mono(10.5), t.text, Align::Min);
            w::text_in(p, w::cut_top(b, 18.0).0, timecode(c.end(), fps).as_str(), theme::mono(10.5), t.dim, Align::Min);
            if let Some(why) = warning(&c) {
                let at = Rect::from_center_size(pos2(mark.center().x + 2.0, mark.top() + 9.0), vec2(14.0, 14.0));
                w::icon_at(p, Icon::Warning, at, t.warn);
                ui.interact(at, r.id.with("warning"), Sense::hover()).on_hover_text(why);
            }
            if app.ui.captions.editing.as_ref().is_some_and(|e| e.0 == id) {
                typing(app, ui, id, words.expand2(vec2(2.0, 3.0)));
                continue;
            }
            let mut job = egui::text::LayoutJob::simple(text.clone(), theme::body(), t.text, words.width());
            job.wrap.max_rows = 2;
            let galley = ui.painter().layout_job(job);
            ui.painter().galley(words.min, galley, t.text);
            let mods = ui.input(|i| i.modifiers);
            let in_words = r.interact_pointer_pos().is_some_and(|p| p.x >= words.left());
            if r.clicked() {
                ui.memory_mut(|m| m.request_focus(keys));
                if mods.command {
                    stop_typing(app);
                    app.sel.clips.toggle(id);
                } else if mods.shift {
                    stop_typing(app);
                    let from = app.sel.clips.as_slice().first().and_then(|x| rows.iter().position(|y| y == x));
                    let from = from.unwrap_or(i);
                    let mut range: Vec<ClipId> = rows[from.min(i)..=from.max(i)].to_vec();
                    if from > i {
                        range.reverse();
                    }
                    app.sel.set_clips(range);
                } else if selected && in_words {
                    start_typing(app, id, None);
                } else {
                    stop_typing(app);
                    go(app, id);
                }
            }
            if r.double_clicked() {
                start_typing(app, id, None);
            }
            if r.secondary_clicked() && !selected {
                go(app, id);
            }
            commands::context(&r, app, &["captions-merge", "captions-add", "-", "cut", "copy", "paste", "delete", "-", "captions-select-all"]);
        }
    });
    app.ui.captions.scroll = out.state.clamped_offset().y;
}

/// Arrows, Home, End and Enter in the list.
fn list_keys(app: &mut App, ui: &Ui, rows: &[ClipId]) {
    let keys = Id::unique("caption list");
    let filter = egui::EventFilter { vertical_arrows: true, ..Default::default() };
    ui.memory_mut(|m| m.set_focus_lock_filter(keys, filter));
    commands::pass_keys(ui.ctx(), keys);
    let here = app.sel.clips.lead().and_then(|x| rows.iter().position(|&y| y == x));
    let mut to = None;
    let mut enter = false;
    ui.input_mut(|i| {
        if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
            to = Some(here.map_or(0, |h| h + 1));
        }
        if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
            to = Some(here.map_or(0, |h| h.saturating_sub(1)));
        }
        if i.consume_key(Modifiers::NONE, Key::Home) {
            to = Some(0);
        }
        if i.consume_key(Modifiers::NONE, Key::End) {
            to = Some(rows.len());
        }
        enter = i.consume_key(Modifiers::NONE, Key::Enter);
    });
    if let Some(&id) = to.and_then(|n| rows.get(n.min(rows.len().saturating_sub(1)))) {
        go(app, id);
    }
    if let Some(h) = here.filter(|_| enter) {
        start_typing(app, rows[h], None);
    }
}

/// The typing field in a row.
fn typing(app: &mut App, ui: &mut Ui, id: ClipId, rect: Rect) {
    let t = theme(ui);
    let Some((_, mut text)) = app.ui.captions.editing.clone() else { return };
    let field = typing_id();
    if !ui.memory(|m| m.has_focus(field)) {
        // an undo or the inspector may have changed it meanwhile
        text = text_of(app, id);
    }
    if let Some(at) = app.ui.captions.cursor.take() {
        let mut state = egui::TextEdit::load_state(ui.ctx(), field).unwrap_or_default();
        let at = egui::text::CCursor::new(egui::text::CharIndex(at));
        state.cursor.set_char_range(Some(egui::text::CCursorRange::one(at)));
        egui::TextEdit::store_state(ui.ctx(), field, state);
        ui.memory_mut(|m| m.request_focus(field));
    }
    let frame = egui::Frame::new()
        .fill(t.input)
        .stroke((1.0, t.accent))
        .corner_radius(theme::RADIUS)
        .inner_margin(egui::Margin::symmetric(4, 2));
    let edit = egui::TextEdit::multiline(&mut text)
        .id(field)
        .frame(frame)
        .font(theme::body())
        .desired_rows(2)
        .desired_width(rect.width() - 8.0);
    let r = w::at(ui, rect, |ui| ui.add(edit));
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Caption text"));
    if r.changed() {
        app.ed.begin("Edit caption");
        app.ed.restart();
        app.ed.live(|p| captions::set_text(p, id, &text));
    }
    app.ui.captions.editing = Some((id, text));
    if r.lost_focus() {
        stop_typing(app);
    }
}

/// Moves the start or the end of a caption; the words stay where they are spoken.
fn retime(app: &mut App, id: ClipId, start: Option<Time>, end: Option<Time>) {
    let fps = app.fps();
    app.ed.edit("Time caption", |p| {
        let seq = p.seq_mut();
        let Some((track, i)) = seq.find(id) else { return };
        let Some(track) = seq.track_mut(track).filter(|t| !t.lock) else { return };
        let low = if i > 0 { track.clips[i - 1].end() } else { Time::ZERO };
        let high = track.clips.get(i + 1).map_or(Time(i64::MAX), |c| c.start);
        let c = &mut track.clips[i];
        let frame = fps.frame_dur();
        if let Some(s) = start {
            let end = c.end();
            let s = fps.round(s).max(low).min(end - frame);
            c.offset = c.source_time(s);
            (c.start, c.dur) = (s, end - s);
        }
        if let Some(e) = end {
            c.dur = fps.round(e).min(high).max(c.start + frame) - c.start;
        }
    });
    app.ui.captions.times = None;
}

/// Replaces word `i` of a caption; an empty one takes it out.
fn set_word(app: &mut App, id: ClipId, i: usize, new: &str) {
    let new = new.trim().to_owned();
    app.ed.edit("Correct word", |p| {
        let mut words: Vec<String> = match p.seq().clip(id).and_then(Clip::text) {
            Some(t) => t.words.iter().map(|w| w.text.clone()).collect(),
            None => return,
        };
        if i >= words.len() || words[i] == new {
            return;
        }
        words[i] = new.clone();
        let text = words.iter().filter(|w| !w.is_empty()).cloned().collect::<Vec<_>>().join(" ");
        if !new.is_empty() && !new.contains(char::is_whitespace) {
            captions::set_text(p, id, &text);
        } else if let Some(t) = p.seq_mut().clip_mut(id).and_then(|c| c.text_mut()) {
            // the other words keep their times
            let old: Word = t.words.remove(i);
            let n = new.split_whitespace().count() as i64;
            let at = |k: i64| old.start + Time((old.end - old.start).0 * k / n.max(1));
            let parts = new.split_whitespace().enumerate();
            let parts: Vec<Word> =
                parts.map(|(k, w)| Word { start: at(k as i64), end: at(k as i64 + 1), text: w.into() }).collect();
            t.words.splice(i..i, parts);
            t.text = text;
        }
    });
}

/// Start, end and the words of the current caption.
fn details(app: &mut App, ui: &mut Ui, id: ClipId) {
    let t = theme(ui);
    let fps = app.fps();
    let Some(c) = app.ed.project().seq().clip(id).cloned() else { return };
    let kept = app.ui.captions.times.take().filter(|x| x.0 == id);
    let (_, mut start, mut end) =
        kept.unwrap_or_else(|| (id, timecode(c.start, fps), timecode(c.end(), fps)));
    let mut set = (None, None);
    let mut typing = false;
    for (name, field, now, is_start) in [("Start", &mut start, c.start, true), ("End", &mut end, c.end(), false)] {
        ui.horizontal(|ui| {
            ui.add_sized(vec2(34.0, t.row), egui::Label::new(egui::RichText::new(name).color(t.dim)));
            let r = w::text_field_sized(ui, field, name, 96.0);
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, name));
            typing |= r.has_focus();
            let mut to = None;
            if r.lost_focus() {
                to = parse_time(field, fps, now).filter(|x| timecode(*x, fps) != timecode(now, fps));
            }
            let help = format!("{name} at the playhead");
            if IconBtn::new(if is_start { Icon::MarkIn } else { Icon::MarkOut }, &help).small().show(ui).clicked() {
                to = Some(app.playhead);
            }
            if is_start {
                set.0 = to;
                let n = c.text().map_or(0, |t| t.text.chars().count());
                let info = format!("{:.1} s, {:.0} letters/s", c.dur.secs(), n as f64 / c.dur.secs().max(0.001));
                ui.label(egui::RichText::new(info).font(theme::small()).color(t.faint));
            } else {
                set.1 = to;
            }
        });
    }
    if set.0.is_some() || set.1.is_some() {
        retime(app, id, set.0, set.1);
    } else if typing {
        app.ui.captions.times = Some((id, start, end));
    }
    let words = c.text().map_or(&[][..], |t| &t.words[..]);
    if words.is_empty() {
        w::note(ui, "Typed captions have no word times.");
        return;
    }
    egui::ScrollArea::vertical().id_salt("words").auto_shrink([false, false]).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            for (i, word) in words.iter().enumerate() {
                let fixing = app.ui.captions.word.as_ref().filter(|x| x.0 == id && x.1 == i).map(|x| x.2.clone());
                if let Some(mut text) = fixing {
                    let r = w::text_field_sized(ui, &mut text, "Word", 100.0);
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Word"));
                    if r.lost_focus() {
                        app.ui.captions.word = None;
                        set_word(app, id, i, &text);
                    } else {
                        r.request_focus();
                        app.ui.captions.word = Some((id, i, text));
                    }
                    continue;
                }
                let spoken = app.playhead >= c.timeline_time(word.start) && app.playhead < c.timeline_time(word.end);
                let help = "Click to go there, double-click to correct it.";
                let r = Btn::new(&word.text).small().on(spoken).help(help).show(ui);
                if r.clicked() {
                    app.seek(c.timeline_time(word.start));
                }
                if r.double_clicked() {
                    app.ui.captions.word = Some((id, i, word.text.clone()));
                }
            }
        });
    });
}

/// Buttons at the right end of the panel's header, from right to left.
pub fn header(_app: &mut App, _ui: &mut Ui) {}

/// Adds an empty caption at the playhead and starts typing in it.
fn add(app: &mut App) {
    stop_typing(app);
    let style = auto::style(app);
    let at = app.fps().round(app.playhead);
    let track = app.ui.captions.track;
    let new = app.ed.edit("Add caption", |p| {
        let video = &p.seq().video;
        let on = |i: &usize| video[*i].clips.iter().any(Clip::is_caption);
        let track = track.or_else(|| (0..video.len()).rev().find(on));
        let caption = |dur| Caption { start: at, end: at + dur, text: "Caption".into(), words: vec![] };
        let mut dur = Time::from_secs(2.0);
        if let Some(i) = track {
            if video[i].clips.iter().any(|c| c.covers(at)) {
                return None;
            }
            let next = video[i].clips.iter().filter(|c| c.start > at).map(|c| c.start).min();
            dur = next.map_or(dur, |n| dur.min(n - at));
        }
        let new = captions::add_captions(p, &[caption(dur)], &style);
        if let (Some(i), Some(&id)) = (track, new.first()) {
            // onto the captions' own track instead of a new one
            let from = p.seq().find(id)?.0.index;
            edit::move_clips(p, &new, Time::ZERO, (i as i32 - from as i32, 0), Place::Overwrite);
            edit::remove_track(p, qedit_core::TrackRef::video(from));
        }
        new.first().copied()
    });
    match new {
        Some(id) => {
            app.dock.show_panel(Panel::Captions);
            start_typing(app, id, None);
            let text = text_of(app, id);
            app.ui.captions.cursor = None;
            let mut state = egui::text_edit::TextEditState::default();
            let at = |i| egui::text::CCursor::new(egui::text::CharIndex(i));
            state.cursor.set_char_range(Some(egui::text::CCursorRange::two(at(0), at(text.chars().count()))));
            egui::TextEdit::store_state(&app.ctx, typing_id(), state);
            app.ctx.memory_mut(|m| m.request_focus(typing_id()));
        }
        None => app.toasts.info("There is a caption at the playhead already."),
    }
}

fn import(app: &mut App) {
    let kinds: &[(&str, &[&str])] = &[("Subtitles", &["srt", "vtt"])];
    app.ask_open("subtitles", "Import subtitles", kinds, |app, files| {
        for path in files {
            import_file(app, &path);
        }
    });
}

/// Whether this is a file with subtitles, by its name.
pub(crate) fn is_subtitles(f: &std::path::Path) -> bool {
    f.extension().is_some_and(|e| e.eq_ignore_ascii_case("srt") || e.eq_ignore_ascii_case("vtt"))
}

/// Turns the subtitles among these files into captions; returns the other files.
pub(crate) fn take_subtitles(app: &mut App, files: Vec<std::path::PathBuf>) -> Vec<std::path::PathBuf> {
    let (subtitles, rest): (Vec<_>, Vec<_>) = files.into_iter().partition(|f| is_subtitles(f));
    subtitles.iter().for_each(|f| import_file(app, f));
    rest
}

/// Puts the captions of an .srt or .vtt file on a new track.
pub(crate) fn import_file(app: &mut App, path: &std::path::Path) {
    match subtitles::read(path) {
        Ok(cues) => {
            let style = auto::style(app);
            let list: Vec<Caption> = cues.into_iter().map(Caption::from).collect();
            let new = app.ed.edit("Import subtitles", |p| captions::add_captions(p, &list, &style));
            app.toasts.good(format!("Imported {} captions.", new.len()));
            app.sel.clear();
            app.sel.set_clips(new);
            app.ui.captions.track = None;
            app.dock.show_panel(Panel::Captions);
        }
        Err(e) => {
            log::error!("subtitles: {e:#}");
            app.toasts.error("That file has no subtitles that can be read. Use an .srt or .vtt file.");
        }
    }
}

/// The captions that would be written: the listed track's, else all.
fn cues(app: &App) -> Vec<subtitles::Cue> {
    match app.ui.captions.track {
        Some(_) => listed(app)
            .iter()
            .filter_map(|(_, c)| {
                let text = c.text()?.text.trim().to_owned();
                (!text.is_empty()).then(|| subtitles::Cue { start: c.start, end: c.end(), text })
            })
            .collect(),
        None => subtitles::cues_of(app.ed.project().seq()),
    }
}

fn export(app: &mut App) {
    let cues = cues(app);
    let kinds: &[(&str, &[&str])] = &[("SubRip", &["srt"]), ("WebVTT", &["vtt"]), ("Plain text", &["txt"])];
    let name = format!("{}.srt", app.name());
    app.ask_save("subtitles", "Export subtitles", kinds, &name, move |app, path| {
        match subtitles::write(&path, &cues) {
            Ok(()) => app.toasts.good(format!("Saved {} captions.", cues.len())),
            Err(e) => {
                log::error!("subtitles: {e:#}");
                app.toasts.error("The subtitles could not be saved. Is the folder writable?");
            }
        }
    });
}

/// Moves all captions earlier or later.
#[derive(Default)]
struct Shift {
    secs: f64,
}

impl Dialog for Shift {
    fn title(&self) -> std::borrow::Cow<'static, str> {
        "Move all captions".into()
    }
    fn width(&self) -> f32 {
        340.0
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        let meta = qedit_core::Meta { decimals: 2, step: 0.05, ..w::number(0.0, -3600.0, 3600.0) };
        w::row(ui, "Seconds", |ui| w::NumberField::new(&mut self.secs, &meta).name("Seconds").show(ui));
        w::note(ui, "A negative number makes them appear earlier.");
        match overlay::buttons(ui, "Move", self.secs != 0.0, &["Cancel"]) {
            Some(0) => {
                let by = app.fps().round(Time::from_secs(self.secs));
                app.ed.edit("Move captions", |p| captions::shift_all(p, by));
                false
            }
            None => true,
            _ => false,
        }
    }
}

/// The selected caption and the one after it on its track.
fn mergeable(app: &App) -> Option<(ClipId, ClipId)> {
    let id = app.sel.lead(app.ed.project()).filter(|c| c.is_caption())?.id;
    let seq = app.ed.project().seq();
    let (track, i) = seq.find(id)?;
    Some((id, seq.track(track)?.clips.get(i + 1).filter(|c| c.is_caption())?.id))
}

fn has_captions(app: &App) -> bool {
    app.ed.project().seq().clips().any(|(_, c)| c.is_caption())
}

fn step(app: &mut App, forward: bool) {
    let at = app.playhead;
    let list = listed(app);
    let found = if forward {
        list.iter().find(|(_, c)| c.start > at)
    } else {
        list.iter().rev().find(|(_, c)| c.start < at)
    };
    if let Some(id) = found.map(|(_, c)| c.id) {
        stop_typing(app);
        go(app, id);
    }
}

/// Commands of this panel.
pub const CMDS: &[Cmd] = &[
    Cmd {
        id: "captions-create",
        name: "Auto captions…",
        help: "Writes down what is said, on this computer.",
        menu: "Captions",
        at: 100,
        icon: Some(Icon::Caption),
        keys: &["Ctrl+Shift+C"],
        on: |app| app.start.is_none() && app.ed.project().seq().end() != Time::ZERO,
        run: |app| auto::open(app),
        ..Cmd::NEW
    },
    Cmd {
        id: "captions-add",
        name: "Add caption at playhead",
        menu: "Captions",
        at: 200,
        icon: Some(Icon::Plus),
        keys: &["Shift+T"],
        on: |app| app.start.is_none(),
        run: add,
        ..Cmd::NEW
    },
    Cmd {
        id: "captions-merge",
        name: "Merge with next caption",
        menu: "Captions",
        at: 201,
        on: |app| mergeable(app).is_some(),
        run: |app| {
            if let Some((a, b)) = mergeable(app) {
                stop_typing(app);
                app.ed.edit("Merge captions", |p| captions::merge(p, a, b));
                go(app, a);
            }
        },
        ..Cmd::NEW
    },
    Cmd {
        id: "captions-import",
        name: "Import subtitles…",
        help: "Reads an .srt or .vtt file.",
        menu: "Captions",
        at: 300,
        icon: Some(Icon::Import),
        on: |app| app.start.is_none(),
        run: import,
        ..Cmd::NEW
    },
    Cmd {
        id: "captions-export",
        name: "Export subtitles…",
        help: "Saves the captions as .srt, .vtt or plain text.",
        menu: "Captions",
        at: 301,
        icon: Some(Icon::Export),
        on: has_captions,
        run: export,
        ..Cmd::NEW
    },
    Cmd {
        id: "captions-find",
        name: "Find and replace in captions",
        menu: "Captions",
        at: 400,
        icon: Some(Icon::Search),
        keys: &["Ctrl+H"],
        on: has_captions,
        checked: Some(|app| app.ui.captions.finding),
        run: |app| {
            app.ui.captions.finding = !app.ui.captions.finding || !app.dock.is_visible(Panel::Captions);
            app.dock.show_panel(Panel::Captions);
        },
        ..Cmd::NEW
    },
    Cmd {
        id: "captions-select-all",
        name: "Select all captions",
        menu: "Captions",
        at: 401,
        on: has_captions,
        run: |app| {
            let all = ids(app);
            app.sel.clear();
            app.sel.set_clips(all);
        },
        ..Cmd::NEW
    },
    Cmd {
        id: "captions-shift",
        name: "Move all captions…",
        help: "Makes all captions appear earlier or later.",
        menu: "Captions",
        at: 402,
        on: has_captions,
        run: |app| app.open(Shift::default()),
        ..Cmd::NEW
    },
    Cmd {
        id: "captions-clean",
        name: "Delete empty captions",
        menu: "Captions",
        at: 403,
        on: has_captions,
        run: |app| {
            let empty: Vec<ClipId> = listed(app)
                .iter()
                .filter(|(_, c)| c.text().is_some_and(|t| t.text.trim().is_empty()))
                .map(|(_, c)| c.id)
                .collect();
            if empty.is_empty() {
                app.toasts.info("No caption is empty.");
            } else {
                app.ed.edit("Delete empty captions", |p| edit::delete(p, &empty, false));
            }
        },
        ..Cmd::NEW
    },
    Cmd {
        id: "captions-previous",
        name: "Previous caption",
        menu: "Captions",
        at: 500,
        keys: &["Alt+PgUp"],
        repeat: true,
        on: has_captions,
        run: |app| step(app, false),
        ..Cmd::NEW
    },
    Cmd {
        id: "captions-next",
        name: "Next caption",
        menu: "Captions",
        at: 501,
        keys: &["Alt+PgDn"],
        repeat: true,
        on: has_captions,
        run: |app| step(app, true),
        ..Cmd::NEW
    },
];

/// Whether one of the common commands makes sense while this panel is the active one.
pub fn can(app: &App, what: Action) -> bool {
    match what {
        Action::SelectAll => has_captions(app),
        Action::Rename => app.sel.lead(app.ed.project()).is_some_and(Clip::is_caption),
        // the selection is the timeline's
        _ => crate::panels::timeline::can(app, what),
    }
}

/// Carries it out; only called if [`can`] says so.
pub fn act(app: &mut App, what: Action) {
    match what {
        Action::SelectAll => {
            app.run("captions-select-all");
        }
        Action::Rename => {
            if let Some(id) = app.sel.clips.lead() {
                start_typing(app, id, None);
            }
        }
        _ => {
            stop_typing(app);
            crate::panels::timeline::act(app, what);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    #[test]
    fn words_and_times_stay_together() {
        let mut app = testing::app(testing::sample());
        let id = ids(&app)[0];
        let s = Time::from_secs;
        app.ed.edit("x", |p| {
            let t = p.seq_mut().clip_mut(id).unwrap().text_mut().unwrap();
            t.text = "one two".into();
            t.words = vec![
                Word { start: s(0.0), end: s(1.0), text: "one".into() },
                Word { start: s(1.0), end: s(2.0), text: "two".into() },
            ];
        });
        set_word(&mut app, id, 0, "a b");
        let t = app.ed.project().seq().clip(id).unwrap().text().unwrap().clone();
        assert_eq!((t.text.as_str(), t.words.len(), t.words[2].start), ("a b two", 3, s(1.0)));
        let old = app.ed.project().seq().clip(id).unwrap().clone();
        retime(&mut app, id, Some(old.start + s(0.5)), None);
        let c = app.ed.project().seq().clip(id).unwrap();
        assert_eq!(c.end(), old.end());
        assert_eq!(c.timeline_time(s(1.0)), old.timeline_time(s(1.0)));
    }

    #[test]
    fn a_new_caption_joins_the_caption_track() {
        let mut app = testing::app(testing::sample());
        let tracks = app.ed.project().seq().video.len();
        app.playhead = Time::from_secs(15.0);
        add(&mut app);
        let seq = app.ed.project().seq();
        assert_eq!(seq.video.len(), tracks);
        assert!(seq.video[2].clips.iter().any(|c| c.start == Time::from_secs(15.0)));
    }

    #[test]
    fn subtitles_come_and_go() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.srt");
        std::fs::write(&path, "1\n00:00:01,000 --> 00:00:02,500\nHello\n").unwrap();
        let mut app = testing::app(qedit_core::Project::new(1920, 1080, Default::default(), 1, 1));
        import_file(&mut app, &path);
        assert_eq!((ids(&app).len(), cues(&app)[0].text.as_str()), (1, "Hello"));
    }
}
