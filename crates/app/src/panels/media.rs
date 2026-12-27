//! Media: the files of the project, in bins.
pub mod import;

use crate::commands::{self, Cmd};
use crate::drag::{self, Drag, NewClip, Part};
use crate::icons::Icon;
use crate::overlay::Ask;
use crate::panels::{Action, Panel, timeline};
use crate::theme::{self, theme};
use crate::widgets::{self as w, Btn, Item, MenuItem, Picked};
use crate::{App, dialogs};
use egui::{Align, DragAndDrop, Rect, Sense, Ui, pos2, vec2};
use qedit_core::edit::{self, Place};
use qedit_core::{BinId, Clip, Label, Media, MediaId, MediaKind, Project, SeqId, Source, Time};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// One thing in the list: a file or another timeline of the project.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Entry {
    Media(MediaId),
    Sequence(SeqId),
}

/// Which entries are listed.
#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub enum Filter {
    #[default]
    All,
    Video,
    Sound,
    Pictures,
    Unused,
    Missing,
}
const FILTERS: &[(Filter, &str)] = &[
    (Filter::All, "All"),
    (Filter::Video, "Video"),
    (Filter::Sound, "Sound"),
    (Filter::Pictures, "Pictures"),
    (Filter::Unused, "Not used"),
    (Filter::Missing, "Missing"),
];

const COLUMNS: [(&str, f32); 8] = [
    ("Name", 130.0),
    ("Kind", 60.0),
    ("Length", 70.0),
    ("Size", 90.0),
    ("Frame rate", 80.0),
    ("Codec", 70.0),
    ("Date", 90.0),
    ("Used", 44.0),
];

/// What the panel remembers. Kept from one run to the next, except for fields with `#[serde(skip)]`.
#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub list: bool,
    /// Width of a tile.
    pub size: f64,
    pub filter: Filter,
    /// Column the list is sorted by, and whether downwards.
    pub sort: (usize, bool),
    #[serde(skip)]
    search: String,
    /// The open bin; None = the top.
    #[serde(skip)]
    pub bin: Option<BinId>,
    /// The next files to come in start a project: they go onto the timeline, too.
    #[serde(skip)]
    pub begin: bool,
    /// Files being read.
    #[serde(skip)]
    pub pending: Vec<PathBuf>,
    #[serde(skip)]
    sequence: Option<SeqId>,
    /// The entry or bin whose name is to be edited.
    #[serde(skip)]
    rename: Option<Entry>,
    #[serde(skip)]
    rename_bin: Option<BinId>,
}

impl Default for State {
    fn default() -> State {
        State {
            begin: false,
            list: false,
            size: 128.0,
            filter: Filter::All,
            sort: (0, false),
            search: String::new(),
            bin: None,
            pending: vec![],
            sequence: None,
            rename: None,
            rename_bin: None,
        }
    }
}

/// How many clips of the whole project show this file.
pub fn uses(p: &Project, id: MediaId) -> usize {
    p.sequences.iter().flat_map(|s| s.clips()).filter(|(_, c)| c.media() == Some(id)).count()
}

/// Takes files out of the project, with the clips that show them.
pub fn remove(p: &mut Project, ids: &[MediaId]) {
    for s in &mut p.sequences {
        for (_, t) in s.all_tracks_mut() {
            t.clips.retain(|c| c.media().is_none_or(|m| !ids.contains(&m)));
        }
    }
    p.media.retain(|m| !ids.contains(&m.id));
    edit::check(p);
}

fn kind_name(k: MediaKind) -> &'static str {
    match k {
        MediaKind::Video => "Video",
        MediaKind::Audio => "Sound",
        MediaKind::Image => "Picture",
    }
}

fn kind_icon(k: MediaKind) -> Icon {
    match k {
        MediaKind::Video => Icon::Video,
        MediaKind::Audio => Icon::Audio,
        MediaKind::Image => Icon::Image,
    }
}

/// "0:07", "12:30", "1:02:03".
fn length(t: Time) -> String {
    let s = t.secs().round().max(0.0) as u64;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// Year-month-day of seconds since 1970.
fn date(then: i64) -> String {
    if then <= 0 {
        return String::new();
    }
    // Howard Hinnant's civil_from_days
    let z = then.div_euclid(86400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{}-{m:02}-{d:02}", yoe + era * 400 + i64::from(m <= 2))
}

/// The text of a list column.
fn cell(p: &Project, e: Entry, column: usize) -> String {
    match e {
        Entry::Sequence(id) => match (p.sequence(id), column) {
            (Some(s), 0) => s.name.clone(),
            (Some(_), 1) => "Timeline".into(),
            (Some(s), 3) => format!("{}×{}", s.width, s.height),
            (Some(s), 4) => s.fps.label(),
            _ => String::new(),
        },
        Entry::Media(id) => {
            let Some(m) = p.media(id) else { return String::new() };
            match column {
                0 => m.name.clone(),
                1 => kind_name(m.kind).into(),
                2 if m.kind != MediaKind::Image => length(m.info.dur),
                3 if m.info.width > 0 => format!("{}×{}", m.info.width, m.info.height),
                4 => m.info.fps.map_or_else(String::new, |f| f.label()),
                5 => m.info.codec.clone(),
                6 => date(m.info.modified),
                7 => uses(p, id).to_string(),
                _ => String::new(),
            }
        }
    }
}

/// What is listed now, in order.
fn entries(p: &Project, st: &State) -> Vec<Entry> {
    let find = st.search.trim().to_lowercase();
    // searching and filtering look into every bin
    let everywhere = !find.is_empty() || st.filter != Filter::All;
    let mut out: Vec<Entry> = p
        .media
        .iter()
        .filter(|m| everywhere || m.bin == st.bin)
        .filter(|m| find.is_empty() || m.name.to_lowercase().contains(&find))
        .filter(|m| match st.filter {
            Filter::All => true,
            Filter::Video => m.kind == MediaKind::Video,
            Filter::Sound => m.kind == MediaKind::Audio,
            Filter::Pictures => m.kind == MediaKind::Image,
            Filter::Unused => uses(p, m.id) == 0,
            Filter::Missing => m.offline,
        })
        .map(|m| Entry::Media(m.id))
        .collect();
    if p.sequences.len() > 1 && st.filter == Filter::All && (st.bin.is_none() || everywhere) {
        let seqs = p.sequences.iter().filter(|s| s.name.to_lowercase().contains(&find));
        out.extend(seqs.map(|s| Entry::Sequence(s.id)));
    }
    let (column, down) = st.sort;
    let number = |e: &Entry| match e {
        Entry::Media(id) => p.media(*id).map_or(0, |m| match column {
            2 => m.info.dur.0,
            3 => i64::from(m.info.width) * i64::from(m.info.height),
            4 => m.info.fps.map_or(0, |f| (f.as_f64() * 1000.0) as i64),
            6 => m.info.modified,
            7 => uses(p, *id) as i64,
            _ => 0,
        }),
        Entry::Sequence(_) => 0,
    };
    out.sort_by_cached_key(|e| {
        let text = if matches!(column, 0 | 1 | 5) { cell(p, *e, column).to_lowercase() } else { String::new() };
        (text, number(e), cell(p, *e, 0).to_lowercase())
    });
    if down {
        out.reverse();
    }
    out
}

fn picked(app: &App) -> Picked<Entry> {
    let mut p = Picked::new();
    match app.ui.media.sequence {
        Some(s) => p.only(Entry::Sequence(s)),
        None => p.set(app.sel.media.iter().map(Entry::Media).collect::<Vec<_>>()),
    }
    p
}

fn keep(app: &mut App, p: &Picked<Entry>) {
    let media: Vec<MediaId> =
        p.iter().filter_map(|e| if let Entry::Media(m) = e { Some(m) } else { None }).collect();
    app.ui.media.sequence = p.iter().find_map(|e| match e {
        Entry::Sequence(s) if media.is_empty() => Some(s),
        _ => None,
    });
    app.sel.media.set(media);
}

fn what_is_dragged(app: &App, e: Entry) -> Drag {
    match e {
        Entry::Media(id) => {
            let mut ids: Vec<MediaId> = app.sel.media.iter().collect();
            if !ids.contains(&id) {
                ids = vec![id];
            }
            Drag::Media { ids, part: Part::Both }
        }
        Entry::Sequence(id) => {
            let s = app.ed.project().sequence(id);
            let dur = s.and_then(|s| s.clips().map(|(_, c)| c.end()).max()).unwrap_or(Time::from_secs(5.0));
            Drag::New(Box::new(NewClip {
                name: s.map_or_else(String::new, |s| s.name.clone()),
                source: Source::Sequence { id },
                dur,
                props: Default::default(),
                effects: vec![],
            }))
        }
    }
}

/// Double click and Enter: a file is shown in the source viewer, a timeline is opened.
fn open_entry(app: &mut App, e: Entry) {
    match e {
        Entry::Media(id) => super::source::open(app, id, None),
        Entry::Sequence(s) => timeline::open_sequence(app, s),
    }
}

const MENU: &[&str] = &[
    "media-add",
    "media-append",
    "cut-to-beat",
    "media-reveal",
    "-",
    "rename",
    "media-folder",
    "media-properties",
    "-",
    "media-proxy",
    "media-proxy-delete",
    "find-missing",
    "-",
    "delete",
];
const EMPTY_MENU: &[&str] =
    &["import", "-", "media-bin", "title-add", "blur-box", "media-solid", "media-adjustment", "media-sequence"];
const LABELS: [(Label, &str); 10] = [
    (Label::None, "None"),
    (Label::Red, "Red"),
    (Label::Orange, "Orange"),
    (Label::Yellow, "Yellow"),
    (Label::Green, "Green"),
    (Label::Teal, "Teal"),
    (Label::Blue, "Blue"),
    (Label::Purple, "Purple"),
    (Label::Pink, "Pink"),
    (Label::Gray, "Grey"),
];

fn entry_menu(app: &mut App, item: &Item) {
    item.response.context_menu(|ui| {
        commands::menu(ui, app, MENU);
        if !app.sel.media.is_empty() {
            w::submenu(ui, None, "Colour label", |ui| {
                for (label, name) in LABELS {
                    let mut line = MenuItem::new(name);
                    if let Some(color) = theme(ui).label(label) {
                        line = line.dot(color);
                    }
                    if line.show(ui).clicked() {
                        let ids: Vec<MediaId> = app.sel.media.iter().collect();
                        app.ed.edit("Change colour label", |p| {
                            p.media.iter_mut().filter(|m| ids.contains(&m.id)).for_each(|m| m.label = label);
                        });
                    }
                }
            });
        }
    });
}

fn rename_entry(app: &mut App, e: Entry, name: String) {
    let name = name.trim().to_owned();
    if name.is_empty() {
        return;
    }
    app.ed.edit("Rename", |p| match e {
        Entry::Media(id) => {
            if let Some(m) = p.media_mut(id) {
                m.name = name;
            }
        }
        Entry::Sequence(id) => {
            if let Some(s) = p.sequences.iter_mut().find(|s| s.id == id) {
                s.name = name;
            }
        }
    });
}

/// The name, edited in place when asked to.
fn name_at(app: &mut App, ui: &mut Ui, e: Entry, rect: Rect, name: &str) {
    let t = theme(ui);
    let start = app.ui.media.rename == Some(e);
    if start {
        app.ui.media.rename = None;
    }
    let id = egui::Id::unique(("media-name", format!("{e:?}")));
    if let Some(new) = w::rename(ui, id, rect, name, theme::small(), t.text, start) {
        rename_entry(app, e, new);
    }
}

/// The picture of a tile: frames that follow the mouse, a waveform for sound.
fn picture(app: &App, ui: &Ui, m: &Media, item: &Item, rect: Rect) {
    let t = theme(ui);
    let painter = ui.painter();
    if m.offline {
        w::icon_at(painter, Icon::Warning, Rect::from_center_size(rect.center(), vec2(24.0, 24.0)), t.error);
        return;
    }
    let over = item.response.hover_pos().filter(|p| rect.contains(*p) && m.info.dur > Time::ZERO);
    let at = over.map(|p| f64::from((p.x - rect.left()) / rect.width()));
    let shown = match m.kind {
        MediaKind::Audio => {
            if let Some(peaks) = app.art.peaks(m, 0) {
                let mut columns = vec![Default::default(); rect.width() as usize];
                let step = m.info.dur.secs() / columns.len().max(1) as f64;
                peaks.columns(0, 0.0, step, &mut columns);
                for (i, c) in columns.iter().enumerate() {
                    let x = rect.left() + i as f32 + 0.5;
                    let y = |v: f32| rect.center().y - v * rect.height() * 0.45;
                    painter.vline(x, egui::Rangef::new(y(c.max), y(c.min) + 1.0), (1.0, t.accent));
                }
                true
            } else {
                false
            }
        }
        _ => {
            let px = (rect.height() * ui.ctx().pixels_per_point()).ceil() as u32;
            let picture = match at {
                Some(a) if m.kind == MediaKind::Video => {
                    let step = Time(m.info.dur.0 / 100).max(Time::from_secs(0.1));
                    app.art.thumb(m, Time((m.info.dur.0 as f64 * a) as i64), step, px)
                }
                _ => app.art.poster(m),
            };
            match picture {
                Some(p) => {
                    let image = egui::ColorImage::from_rgba_unmultiplied(
                        [p.width as usize, p.height as usize],
                        &p.rgba,
                    );
                    // textures are kept per picture; egui forgets those of tiles that scrolled away
                    let key = egui::Id::unique(("media-picture", p.id));
                    let texture = ui.data_mut(|d| d.get_temp::<egui::TextureHandle>(key)).unwrap_or_else(|| {
                        let h = ui.ctx().load_texture(format!("media-{}", p.id), image, Default::default());
                        ui.data_mut(|d| d.insert_temp(key, h.clone()));
                        h
                    });
                    let k = (rect.width() / p.width as f32).min(rect.height() / p.height as f32);
                    let size = vec2(p.width as f32, p.height as f32) * k;
                    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                    let place = Rect::from_center_size(rect.center(), size);
                    painter.image(texture.id(), place, uv, egui::Color32::WHITE);
                    true
                }
                None => false,
            }
        }
    };
    if !shown {
        let place = Rect::from_center_size(rect.center(), vec2(24.0, 24.0));
        w::icon_at(painter, kind_icon(m.kind), place, t.faint);
    }
    if let Some(a) = at {
        let x = rect.left() + rect.width() * a as f32;
        painter.vline(x, rect.y_range(), (1.0, t.accent));
    }
}

/// A small dark tag on a picture.
fn tag(ui: &Ui, corner: egui::Pos2, anchor: egui::Align2, text: &str, color: egui::Color32) -> Rect {
    let galley = ui.painter().layout_no_wrap(text.to_owned(), theme::small(), color);
    let rect = anchor.anchor_size(corner, galley.size() + vec2(8.0, 2.0));
    ui.painter().rect_filled(rect, theme::RADIUS, egui::Color32::from_black_alpha(190));
    ui.painter().galley(rect.min + vec2(4.0, 1.0), galley, color);
    rect
}

fn tile(app: &mut App, ui: &mut Ui, p: &Project, e: Entry, item: &Item) {
    let t = theme(ui);
    let (area, text) = w::tile_ground(ui, item, 20.0);
    ui.painter().rect_filled(area, theme::RADIUS, t.window);
    let name = cell(p, e, 0);
    match e {
        Entry::Sequence(_) => {
            let place = Rect::from_center_size(area.center(), vec2(28.0, 28.0));
            w::icon_at(ui.painter(), Icon::Timeline, place, t.dim);
        }
        Entry::Media(id) => {
            let Some(m) = p.media(id) else { return };
            picture(app, ui, m, item, area);
            let inner = area.shrink(3.0);
            if m.kind != MediaKind::Image && !m.offline {
                tag(ui, inner.right_bottom(), egui::Align2::RIGHT_BOTTOM, &length(m.info.dur), egui::Color32::WHITE);
            }
            let used = uses(p, id);
            if used > 0 {
                let text = used.to_string();
                tag(ui, inner.right_top(), egui::Align2::RIGHT_TOP, &text, t.accent);
            }
            let mut at = inner.left_top();
            for (on, text, color) in [
                (m.offline, "Missing", t.error),
                (m.proxy.is_some(), "Proxy", t.good),
                (m.info.vfr, "VFR", t.warn),
            ] {
                if on {
                    at.y = tag(ui, at, egui::Align2::LEFT_TOP, text, color).bottom() + 2.0;
                }
            }
            if m.label != Label::None {
                let strip = Rect::from_min_max(pos2(area.left(), area.bottom() - 3.0), area.right_bottom());
                if let Some(color) = t.label(m.label) {
                    ui.painter().rect_filled(strip, 0.0, color);
                }
            }
        }
    }
    name_at(app, ui, e, text.shrink2(vec2(4.0, 0.0)), &name);
}

fn tiles(app: &mut App, ui: &mut Ui, p: &Project, ids: &[Entry], sel: &mut Picked<Entry>) -> w::ListOut {
    let width = app.ui.media.size as f32;
    let size = vec2(width, width * 9.0 / 16.0 + 26.0);
    w::tiles(ui, "media-tiles", ids, size, sel, |ui, i, item| {
        let e = ids[i];
        drag::source(ui, &item.response, || what_is_dragged(app, e));
        tile(app, ui, p, e, item);
        entry_menu(app, item);
    })
}

/// The list's columns that fit, as places from the left.
fn columns(row: Rect) -> impl Iterator<Item = (usize, Rect)> {
    let spare = (row.width() - COLUMNS.iter().map(|c| c.1).sum::<f32>()).max(0.0);
    let mut x = row.left();
    COLUMNS.iter().enumerate().map_while(move |(i, &(_, w))| {
        let w = if i == 0 { (w + spare).min(row.width()) } else { w };
        let r = Rect::from_min_size(pos2(x, row.top()), vec2(w, row.height()));
        x += w;
        (i == 0 || r.right() <= row.right() + 1.0).then_some((i, r))
    })
}

fn list(app: &mut App, ui: &mut Ui, p: &Project, ids: &[Entry], sel: &mut Picked<Entry>) -> w::ListOut {
    let t = theme(ui);
    let (head, rest) = w::cut_top(ui.available_rect_before_wrap(), t.row);
    let (sort, down) = app.ui.media.sort;
    for (i, r) in columns(head) {
        let r2 = ui.interact(r, egui::Id::unique(("media-column", i)), Sense::click());
        r2.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, COLUMNS[i].0));
        if r2.clicked() {
            app.ui.media.sort = (i, sort == i && !down);
        }
        let color = if sort == i || r2.hovered() { t.text } else { t.dim };
        let mark = match (sort == i, down) {
            (false, _) => "",
            (true, false) => "  ↑",
            (true, true) => "  ↓",
        };
        let text = format!("{}{mark}", COLUMNS[i].0);
        w::text_in(ui.painter(), r.shrink2(vec2(6.0, 0.0)), text, theme::small(), color, Align::Min);
    }
    ui.painter().hline(head.x_range(), head.bottom(), (1.0, t.control));
    w::at(ui, rest, |ui| {
        w::list(ui, "media-list", ids, t.row, sel, |ui, i, item| {
            let e = ids[i];
            drag::source(ui, &item.response, || what_is_dragged(app, e));
            for (column, r) in columns(item.rect) {
                let mut r = r.shrink2(vec2(6.0, 0.0));
                if column == 0 {
                    let (mark, rest) = w::cut_left(r, 20.0);
                    let (icon, color) = match e {
                        Entry::Sequence(_) => (Icon::Timeline, t.dim),
                        Entry::Media(id) => p.media(id).map_or((Icon::Film, t.dim), |m| match m.label {
                            _ if m.offline => (Icon::Warning, t.error),
                            Label::None => (kind_icon(m.kind), t.dim),
                            l => (kind_icon(m.kind), t.label(l).unwrap_or(t.dim)),
                        }),
                    };
                    w::icon_at(ui.painter(), icon, Rect::from_center_size(mark.center(), vec2(14.0, 14.0)), color);
                    r = rest;
                    name_at(app, ui, e, r, &cell(p, e, 0));
                } else {
                    w::text_in(ui.painter(), r, cell(p, e, column), theme::small(), t.dim, Align::Min);
                }
            }
            entry_menu(app, item);
        })
    })
}

/// A bin moves: into another, unless that is inside it.
fn move_bin(p: &mut Project, bin: BinId, into: Option<BinId>) {
    let mut at = into;
    for _ in 0..=p.bins.len() {
        if at == Some(bin) {
            return;
        }
        at = at.and_then(|a| p.bins.iter().find(|b| b.id == a)).and_then(|b| b.parent);
    }
    if let Some(b) = p.bins.iter_mut().find(|b| b.id == bin) {
        b.parent = into;
    }
}

/// Deletes a bin; what is in it moves up.
fn remove_bin(p: &mut Project, bin: BinId) {
    let parent = p.bins.iter().find(|b| b.id == bin).and_then(|b| b.parent);
    p.media.iter_mut().filter(|m| m.bin == Some(bin)).for_each(|m| m.bin = parent);
    p.bins.iter_mut().filter(|b| b.parent == Some(bin)).for_each(|b| b.parent = parent);
    p.bins.retain(|b| b.id != bin);
}

/// The bins under `parent` with their depth, by name.
fn tree(p: &Project, parent: Option<BinId>, depth: usize, out: &mut Vec<(Option<BinId>, usize, String)>) {
    let mut here: Vec<_> = p.bins.iter().filter(|b| b.parent == parent).collect();
    here.sort_by_key(|b| b.name.to_lowercase());
    for b in here {
        out.push((Some(b.id), depth, b.name.clone()));
        if depth < 16 {
            tree(p, Some(b.id), depth + 1, out);
        }
    }
}

fn bins(app: &mut App, ui: &mut Ui, p: &Project) {
    let t = theme(ui);
    let mut rows = vec![(None, 0, "All media".to_string())];
    tree(p, None, 1, &mut rows);
    egui::ScrollArea::vertical().id_salt("bins").auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (id, depth, name) in rows {
            let size = vec2(ui.available_width(), t.row);
            let (r, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Bin {name}"))
            });
            if app.ui.media.bin == id {
                ui.painter().rect_filled(r, theme::RADIUS, t.selected());
            } else if response.hovered() {
                ui.painter().rect_filled(r, theme::RADIUS, t.control);
            }
            if response.clicked() {
                app.ui.media.bin = id;
            }
            let (mark, text) = w::cut_left(r.with_min_x(r.left() + 4.0 + 12.0 * depth as f32), 18.0);
            let icon = if app.ui.media.bin == id { Icon::FolderOpen } else { Icon::Folder };
            w::icon_at(ui.painter(), icon, Rect::from_center_size(mark.center(), vec2(14.0, 14.0)), t.dim);
            let text = text.with_min_x(text.left() + 4.0);
            w::text_in(ui.painter(), text, name.as_str(), theme::small(), t.text, Align::Min);
            if let Some(bin) = id {
                let start = app.ui.media.rename_bin == id;
                if start {
                    app.ui.media.rename_bin = None;
                }
                let key = egui::Id::unique(("bin-name", bin.0));
                if let Some(new) = w::rename(ui, key, text, &name, theme::small(), t.text, start)
                    && !new.trim().is_empty()
                {
                    app.ed.edit("Rename bin", |p| {
                        if let Some(b) = p.bins.iter_mut().find(|b| b.id == bin) {
                            b.name = new.trim().into();
                        }
                    });
                }
                if response.drag_started() {
                    DragAndDrop::set_payload(ui.ctx(), bin);
                }
                response.context_menu(|ui| {
                    if MenuItem::new("New bin inside").show(ui).clicked() {
                        app.ui.media.bin = id;
                        new_bin(app);
                    }
                    if MenuItem::new("Rename").show(ui).clicked() {
                        app.ui.media.rename_bin = id;
                    }
                    if MenuItem::new("Delete bin").danger().show(ui).clicked() {
                        app.ed.edit("Delete bin", |p| remove_bin(p, bin));
                        app.ui.media.bin = None;
                    }
                });
            }
            if let Some(moved) = response.dnd_release_payload::<BinId>() {
                app.ed.edit("Move bin", |p| move_bin(p, *moved, id));
            }
            if let Some(Drag::Media { .. }) = drag::over(ui, r).as_deref() {
                drag::say(ui, format!("Move to {name}"));
                ui.painter().rect_stroke(r, theme::RADIUS, (1.0, t.accent), egui::StrokeKind::Inside);
            }
            if let Some(d) = drag::dropped(ui, r)
                && let Drag::Media { ids, .. } = d
            {
                app.ed.edit("Move to bin", |p| {
                    p.media.iter_mut().filter(|m| ids.contains(&m.id)).for_each(|m| m.bin = id);
                });
            }
        }
    });
}

fn new_bin(app: &mut App) {
    let parent = app.ui.media.bin;
    let id = app.ed.edit("New bin", |p| {
        let id = BinId(p.new_id());
        p.bins.push(qedit_core::Bin { id, name: "New bin".into(), parent });
        id
    });
    app.ui.media.rename_bin = Some(id);
}

/// Puts a clip that has no file above everything at the playhead.
fn new_clip(app: &mut App, label: &str, source: Source, seconds: f64) {
    let at = app.playhead;
    let new = app.ed.edit(label, |p| {
        let clip = Clip::new(qedit_core::ClipId(p.new_id()), source, at, Time::from_secs(seconds));
        edit::put_over(p, clip, at)
    });
    if let Some(id) = new {
        app.sel.clips.only(id);
    }
}

/// Draws the panel into `ui`, which fills it.
pub fn show(app: &mut App, ui: &mut Ui) {
    let p = app.ed.project().clone();
    // bins that are gone (undo, another project) show nothing
    if app.ui.media.bin.is_some_and(|b| !p.bins.iter().any(|x| x.id == b)) {
        app.ui.media.bin = None;
    }
    let empty = p.media.is_empty() && p.bins.is_empty() && p.sequences.len() < 2;
    if empty && app.ui.media.pending.is_empty() {
        let text = "Drop videos, pictures and sound here to use them.";
        commands::empty(ui, app, Icon::Folder, "Nothing imported yet", text, "import");
        let rest = ui.max_rect();
        ui.interact(rest, egui::Id::unique("media-empty"), Sense::click())
            .context_menu(|ui| commands::menu(ui, app, EMPTY_MENU));
        return;
    }
    w::toolbar(ui, |ui| {
        commands::cmd_button(ui, app, "import");
        let narrow = ui.available_width() < 430.0;
        let add = if ui.available_width() < 300.0 {
            w::IconBtn::new(Icon::Plus, "New").help("A title, a colour, a sequence and more.").show(ui)
        } else {
            Btn::new("New").icon(Icon::Plus).quiet().arrow().show(ui)
        };
        w::menu_below(&add, |ui| commands::menu(ui, app, &EMPTY_MENU[2..]));
        w::right(ui, |ui| {
            let mut list = app.ui.media.list;
            let views = [(false, Icon::GridView, "Tiles"), (true, Icon::ListView, "List")];
            w::segmented_icons(ui, &mut list, &views);
            app.ui.media.list = list;
            if !narrow && !list {
                let meta = w::number(128.0, 80.0, 240.0);
                w::slider_bar(ui, &mut app.ui.media.size, &meta, 70.0);
            }
            let mut filter = app.ui.media.filter;
            if narrow {
                // too little room for the box: the same choices in a menu
                let more = w::IconBtn::new(Icon::Filter, "Filter").on(filter != Filter::All).show(ui);
                w::menu_below(&more, |ui| {
                    for &(f, name) in FILTERS {
                        if MenuItem::new(name).checked(f == filter).show(ui).clicked() {
                            filter = f;
                        }
                    }
                });
            } else {
                let at = FILTERS.iter().position(|f| f.0 == filter);
                let combo = w::Combo::new(at.map_or("", |i| FILTERS[i].1)).name("Filter").width(96.0);
                if let Some(i) = combo.show(ui, at, FILTERS.len(), |i| FILTERS[i].1.into()) {
                    filter = FILTERS[i].0;
                }
            }
            app.ui.media.filter = filter;
            w::search_field(ui, &mut app.ui.media.search, "Search");
        });
    });
    let mut area = ui.available_rect_before_wrap();
    if !p.bins.is_empty() && area.width() > 320.0 {
        let (left, rest) = w::cut_left(area, if area.width() < 420.0 { 100.0 } else { 140.0 });
        w::at(ui, left.shrink(4.0), |ui| bins(app, ui, &p));
        ui.painter().vline(left.right(), left.y_range(), (1.0, theme(ui).control));
        area = rest.with_min_x(rest.left() + 1.0);
    }
    let pending = app.ui.media.pending.len();
    if pending > 0 {
        let (foot, rest) = w::cut_bottom(area, theme(ui).row);
        w::at(ui, foot.shrink2(vec2(8.0, 2.0)), |ui| {
            ui.horizontal(|ui| {
                w::spinner(ui, 14.0);
                let one = "Reading 1 item…".to_string();
                w::note(ui, &if pending == 1 { one } else { format!("Reading {pending} items…") });
            });
        });
        area = rest;
    }
    let ids = entries(&p, &app.ui.media);
    let mut sel = picked(app);
    let out = w::at(ui, area, |ui| {
        let ground = ui.interact(area, egui::Id::unique("media-ground"), Sense::click());
        if ground.clicked() {
            app.sel.media.set(Vec::new());
            app.ui.media.sequence = None;
        }
        ground.context_menu(|ui| commands::menu(ui, app, EMPTY_MENU));
        if ids.is_empty() {
            let text = "Nothing here matches. Drop files here, or clear the search and the filter.";
            w::note(ui, text);
            return Default::default();
        }
        if app.ui.media.list { list(app, ui, &p, &ids, &mut sel) } else { tiles(app, ui, &p, &ids, &mut sel) }
    });
    if out.changed {
        keep(app, &sel);
    }
    if let Some(i) = out.rename {
        app.ui.media.rename = Some(ids[i]);
    }
    if let Some(i) = out.open {
        open_entry(app, ids[i]);
    }
    // files from Explorer go into the open bin
    if let Some(d) = drag::over(ui, area)
        && let Drag::Files(_) = d.as_ref()
    {
        drag::say(ui, "Import");
    }
    if let Some(d) = drag::dropped(ui, area)
        && let Drag::Files(files) = d
    {
        import::import(app, files, app.ui.media.bin);
    }
}

/// Buttons at the right end of the panel's header, from right to left.
pub fn header(_app: &mut App, _ui: &mut Ui) {}

fn proxy(app: &mut App, id: MediaId) {
    let Some(m) = app.ed.project().media(id).cloned() else { return };
    if m.kind != MediaKind::Video || m.offline || m.proxy.is_some() {
        return;
    }
    app.jobs.start(
        format!("Making a proxy of {}", m.name),
        move |job| {
            let (progress, cancel) = (qedit_media::Progress::new(), qedit_media::Cancel::new());
            std::thread::scope(|s| {
                let work = s.spawn(|| qedit_media::make_proxy(&m, &progress, &cancel));
                while !work.is_finished() {
                    job.progress(progress.get() as f32);
                    if job.cancelled() {
                        cancel.cancel();
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                work.join().map_err(|_| anyhow::anyhow!("the proxy maker stopped"))?
            })
        },
        move |app, r: anyhow::Result<PathBuf>| match r {
            // not a step in the history: undo shouldn't throw the proxy away
            Ok(file) => app.ed.live(|p| {
                if let Some(m) = p.media_mut(id) {
                    m.proxy = Some(file);
                }
            }),
            Err(e) => {
                log::warn!("proxy: {e:#}");
                app.toasts.warn("A proxy couldn't be made.");
            }
        },
    );
}

/// The automatic proxies of the setting, for files that were just imported.
pub(crate) fn proxies_for_large(app: &mut App, ids: &[MediaId]) {
    use crate::settings::Proxies;
    let at_least = match app.settings.files.proxies {
        Proxies::Never => return,
        Proxies::Over4k => 3840 * 2160 + 1,
        Proxies::Uhd => 3840 * 2160,
        Proxies::Qhd => 2560 * 1440,
    };
    for &id in ids {
        let big = app.ed.project().media(id).is_some_and(|m| m.info.width * m.info.height >= at_least);
        if big {
            proxy(app, id);
        }
    }
}

fn delete(app: &mut App) {
    if let Some(s) = app.ui.media.sequence.take() {
        app.ed.edit("Delete timeline", |p| {
            if p.sequences.len() > 1 {
                p.sequences.retain(|x| x.id != s);
                if p.active == s {
                    p.active = p.sequences[0].id;
                }
                for x in &mut p.sequences {
                    for (_, t) in x.all_tracks_mut() {
                        t.clips.retain(|c| !matches!(c.source, Source::Sequence { id } if id == s));
                    }
                }
            }
        });
        return;
    }
    let ids: Vec<MediaId> = app.sel.media.iter().collect();
    let used: usize = ids.iter().map(|&i| uses(app.ed.project(), i)).sum();
    let go = move |app: &mut App| app.ed.edit("Remove media", |p| remove(p, &ids));
    if used == 0 {
        return go(app);
    }
    let text = format!(
        "{used} {} on the timeline will be removed as well. The files on your disk stay.",
        if used == 1 { "clip" } else { "clips" }
    );
    app.open(Ask::new("Remove media that is in use?", text).button("Remove", go));
}

fn selected(app: &App) -> Option<&Media> {
    app.ed.project().media(app.sel.media.lead()?)
}
fn any(app: &App) -> bool {
    app.start.is_none() && !app.sel.media.is_empty()
}
fn open(app: &App) -> bool {
    app.start.is_none()
}

fn put(app: &mut App, mode: Place) {
    let ids: Vec<MediaId> = app.sel.media.iter().collect();
    let at = app.playhead;
    // without a chosen track, nothing that is there gets lost
    let track = app.sel.track.or_else(|| Some(timeline::drops::room(app, &ids, at)));
    timeline::drops::add_media(app, &ids, Part::Both, at, track, mode);
}

/// Commands of this panel.
pub const CMDS: &[Cmd] = &[
    Cmd {
        id: "import",
        name: "Import media…",
        help: "Brings videos, pictures and sound into the project.",
        menu: "File",
        at: 300,
        icon: Some(Icon::Import),
        keys: &["Ctrl+I"],
        on: open,
        run: import::ask,
        ..Cmd::NEW
    },
    Cmd {
        id: "media-add",
        name: "Add at the playhead",
        help: "Puts the selected media on the chosen track, or on the first one with room for it.",
        menu: "Add",
        at: 800,
        on: any,
        run: |app| put(app, Place::Overwrite),
        ..Cmd::NEW
    },
    Cmd {
        id: "media-append",
        name: "Add at the end",
        help: "Puts the selected media after the last clip.",
        menu: "Add",
        at: 801,
        on: any,
        run: |app| put(app, Place::Append),
        ..Cmd::NEW
    },
    Cmd {
        id: "media-reveal",
        name: "Show on the timeline",
        help: "Goes to the next clip that uses the selected file.",
        menu: "File/Media files",
        at: 316,
        icon: Some(Icon::Timeline),
        on: |app| app.sel.media.lead().is_some_and(|m| uses(app.ed.project(), m) > 0),
        run: |app| {
            let (Some(media), head) = (app.sel.media.lead(), app.playhead) else { return };
            let mut all: Vec<(Time, qedit_core::ClipId)> = app
                .ed
                .project()
                .seq()
                .clips()
                .filter(|(_, c)| c.media() == Some(media))
                .map(|(_, c)| (c.start, c.id))
                .collect();
            all.sort_by_key(|c| c.0);
            match all.iter().find(|c| c.0 > head).or(all.first()) {
                Some(&(t, clip)) => {
                    app.sel.clips.only(clip);
                    app.seek(t);
                    app.dock.show_panel(Panel::Timeline);
                }
                None => app.toasts.info("It is used on another timeline of this project."),
            }
        },
        ..Cmd::NEW
    },
    Cmd {
        id: "media-folder",
        name: "Show in Explorer",
        menu: "File/Media files",
        at: 310,
        icon: Some(Icon::Folder),
        on: |app| selected(app).is_some_and(|m| !m.offline),
        run: |app| {
            if let Some(m) = selected(app) {
                crate::window::show_in_folder(&m.path);
            }
        },
        ..Cmd::NEW
    },
    Cmd {
        id: "media-properties",
        name: "Properties…",
        help: "What is known about the selected file.",
        menu: "File/Media files",
        at: 311,
        icon: Some(Icon::Info),
        on: |app| selected(app).is_some(),
        run: |app| {
            if let Some(id) = app.sel.media.lead() {
                app.open(dialogs::Properties(id));
            }
        },
        ..Cmd::NEW
    },
    Cmd {
        id: "media-proxy",
        name: "Make proxies",
        help: "Small copies of videos that play smoothly. Export always uses the originals.",
        menu: "File/Media files",
        at: 312,
        icon: Some(Icon::Proxy),
        on: any,
        run: |app| {
            for id in app.sel.media.iter().collect::<Vec<_>>() {
                proxy(app, id);
            }
        },
        ..Cmd::NEW
    },
    Cmd {
        id: "media-proxy-delete",
        name: "Delete proxies",
        menu: "File/Media files",
        at: 313,
        on: |app| app.sel.media.iter().any(|i| app.ed.project().media(i).is_some_and(|m| m.proxy.is_some())),
        run: |app| {
            let ids: Vec<MediaId> = app.sel.media.iter().collect();
            app.ed.live(|p| {
                for m in p.media.iter_mut().filter(|m| ids.contains(&m.id)) {
                    if let Some(f) = m.proxy.take()
                        && let Err(e) = std::fs::remove_file(&f)
                    {
                        log::warn!("removing a proxy: {e}");
                    }
                }
            });
        },
        ..Cmd::NEW
    },
    Cmd {
        id: "media-bin",
        name: "New bin",
        menu: "File/Media files",
        at: 314,
        icon: Some(Icon::Folder),
        on: open,
        run: |app| {
            app.dock.show_panel(Panel::Media);
            new_bin(app);
        },
        ..Cmd::NEW
    },
    Cmd {
        id: "media-sequence",
        name: "New sequence",
        help: "Another timeline in this project, with the same size and frame rate.",
        menu: "File/Media files",
        at: 315,
        icon: Some(Icon::Timeline),
        on: open,
        run: |app| {
            app.ed.edit("New timeline", |p| {
                let (w, h, fps) = (p.seq().width, p.seq().height, p.seq().fps);
                let name = format!("Sequence {}", p.sequences.len() + 1);
                p.active = p.add_sequence(&name, w, h, fps, 2, 2);
            });
            app.seek(Time::ZERO);
        },
        ..Cmd::NEW
    },
    Cmd {
        id: "blur-box",
        name: "Blur box",
        help: "Hides a face or a name: drag it over what nobody should see.",
        menu: "Add",
        at: 110,
        icon: Some(Icon::BlurBox),
        keys: &["Shift+B"],
        on: open,
        run: |app| {
            // for as long as the picture under it
            let (at, p) = (app.playhead, app.ed.project());
            let under = p.seq().video.iter().filter_map(|t| t.at(at));
            let end = under.filter(|c| !matches!(c.source, Source::Text(_))).map(|c| c.end()).max();
            let seconds = end.map_or(app.settings.editing.still, |e| (e - at).secs().max(0.5));
            let style = qedit_core::HideStyle::Blur;
            let hide = Source::Hide { style, ellipse: false, color: qedit_core::Color::BLACK };
            new_clip(app, "Add blur box", hide, seconds);
            app.dock.show_panel(Panel::Inspector);
        },
        ..Cmd::NEW
    },
    Cmd {
        id: "media-solid",
        name: "Colour",
        help: "A plain colour as a clip.",
        menu: "Add",
        at: 101,
        icon: Some(Icon::Solid),
        on: open,
        run: |app| {
            let seconds = app.settings.editing.still;
            new_clip(app, "Add colour", Source::Solid { color: qedit_core::Color::BLACK }, seconds);
        },
        ..Cmd::NEW
    },
    Cmd {
        id: "media-adjustment",
        name: "Adjustment layer",
        help: "Its effects change everything below it.",
        menu: "Add",
        at: 102,
        on: open,
        run: |app| {
            let seconds = app.settings.editing.still;
            new_clip(app, "Add adjustment layer", Source::Adjustment, seconds);
        },
        ..Cmd::NEW
    },
];

/// Whether one of the common commands makes sense while this panel is the active one.
pub fn can(app: &App, what: Action) -> bool {
    match what {
        Action::Delete | Action::Rename => !app.sel.media.is_empty() || app.ui.media.sequence.is_some(),
        Action::SelectAll => !app.ed.project().media.is_empty(),
        Action::Deselect => !app.sel.media.is_empty(),
        Action::Cut | Action::Copy | Action::Paste | Action::Duplicate => false,
    }
}

/// Carries it out; only called if [`can`] says so.
pub fn act(app: &mut App, what: Action) {
    match what {
        Action::Delete => delete(app),
        Action::Rename => {
            let lead = app.sel.media.lead().map(Entry::Media);
            app.ui.media.rename = lead.or(app.ui.media.sequence.map(Entry::Sequence));
        }
        Action::SelectAll => {
            let p = app.ed.project().clone();
            let all = entries(&p, &app.ui.media);
            let media = all.iter().filter_map(|e| if let Entry::Media(m) = e { Some(*m) } else { None });
            app.sel.media.set(media.collect::<Vec<_>>());
        }
        Action::Deselect => app.sel.media.set(Vec::new()),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{self, Stage};
    use std::process::Command;
    use std::time::Duration;

    fn ffmpeg(args: &[&str], to: &std::path::Path) {
        let ok = Command::new("ffmpeg").args(["-v", "error", "-y"]).args(args).arg(to).status();
        assert!(ok.unwrap().success());
    }

    fn wait(s: &mut Stage, until: impl Fn(&App) -> bool) {
        for _ in 0..600 {
            s.run();
            if until(s.app()) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("it never happened");
    }

    #[test]
    fn folders_become_bins_and_removing_takes_the_clips_along() {
        let dir = tempfile::tempdir().unwrap();
        let shoot = dir.path().join("Shoot");
        std::fs::create_dir(&shoot).unwrap();
        ffmpeg(&["-f", "lavfi", "-i", "color=c=red:s=64x36:d=1:r=10"], &shoot.join("red.mp4"));
        ffmpeg(&["-f", "lavfi", "-i", "sine=d=1"], &shoot.join("tone.wav"));
        std::fs::write(shoot.join("notes.txt"), "not media").unwrap();

        let mut s = Stage::new(|app| *app = testing::app(Project::new(640, 360, Default::default(), 2, 2)));
        s.app().incoming.push(shoot.clone());
        wait(&mut s, |app| app.ed.project().media.len() == 2);
        let p = s.app().ed.project().clone();
        assert_eq!(p.bins.len(), 1);
        assert!(p.media.iter().all(|m| m.bin == Some(p.bins[0].id)));

        // the same files again add nothing
        import::import(s.app(), vec![shoot], None);
        wait(&mut s, |app| app.ui.media.pending.is_empty());
        assert_eq!(s.app().ed.project().media.len(), 2);

        let red = p.media.iter().find(|m| m.name == "red.mp4").unwrap().id;
        s.app().sel.media.only(red);
        put(s.app(), Place::Append);
        assert_eq!(uses(s.app().ed.project(), red), 1);
        s.app().ed.edit("Remove", |p| remove(p, &[red]));
        assert_eq!(s.app().ed.project().media.len(), 1);
        assert_eq!(s.app().ed.project().seq().clips().count(), 0);
    }

    #[test]
    fn a_bin_cannot_go_into_itself() {
        let mut p = Project::new(640, 360, Default::default(), 1, 1);
        for (id, parent) in [(1, None), (2, Some(BinId(1)))] {
            p.bins.push(qedit_core::Bin { id: BinId(id), name: "b".into(), parent });
        }
        move_bin(&mut p, BinId(1), Some(BinId(2)));
        assert_eq!(p.bins[0].parent, None);
        remove_bin(&mut p, BinId(1));
        assert_eq!((p.bins.len(), p.bins[0].parent), (1, None));
    }

    #[test]
    fn lengths_and_dates() {
        assert_eq!((length(Time::from_secs(7.4)), length(Time::from_secs(3723.0))), ("0:07".into(), "1:02:03".into()));
        assert_eq!((date(0), date(1_700_000_000)), (String::new(), "2023-11-14".into()));
    }

    /// Pictures of the panel and its dialogs, to look at.
    #[test]
    #[ignore]
    fn pictures() {
        for (scale, list, name) in [(1.0, false, "media-tiles"), (1.5, true, "media-list")] {
            let mut s = Stage::sized(vec2(1500.0, 860.0), scale, |app| *app = testing::app(testing::sample()));
            s.app().ui.media.list = list;
            s.app().ed.edit("Bins", |p| {
                let id = BinId(p.new_id());
                p.bins.push(qedit_core::Bin { id, name: "Music".into(), parent: None });
            });
            let first = s.app().ed.project().media[0].id;
            s.app().sel.media.only(first);
            for _ in 0..80 {
                s.run();
                std::thread::sleep(Duration::from_millis(50));
            }
            s.picture(name);
            if list {
                let d = dialogs::SaveTemplate::new(s.app());
                s.app().open(d);
                s.run();
                s.run();
                s.picture("media-template");
            }
        }
    }
}
