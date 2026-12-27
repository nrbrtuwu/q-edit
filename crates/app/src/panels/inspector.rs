//! Inspector: the settings of what is selected.
mod keys;
pub mod ramp;
mod masks;
mod sections;
mod stack;
pub mod text;

use crate::App;
use crate::commands::{self, Cmd};
use crate::icons::Icon;
use crate::overlay::{self, Dialog};
use crate::panels::Action;
use crate::theme::{self, theme};
use crate::widgets as w;
use egui::{Align, Ui, vec2};
use qedit_core::edit::{self, Attributes};
use qedit_core::{Clip, ClipId, Source, Time, TrackKind, timecode};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

pub use keys::Num;

/// The pages of the inspector; only those that mean something for the selection are offered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Tab {
    #[default]
    Video,
    Audio,
    Text,
    Effects,
}

/// What the panel remembers.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub tab: Tab,
    /// Titles and captions open with their text, unless somebody went to the picture's page of one.
    #[serde(skip)]
    picture_of_text: bool,
    /// Width and height can be set on their own.
    pub unlinked: bool,
    /// Fonts marked with a star, listed first.
    pub favourite_fonts: Vec<String>,
    /// Fonts used last, newest first.
    pub recent_fonts: Vec<String>,
    /// The clip whose attributes were copied.
    #[serde(skip)]
    pub copied: Option<Box<Clip>>,
}

/// The selected clips, sorted by what can be done with them. Clips on locked tracks are left out.
#[derive(Default)]
pub struct Targets {
    /// On video tracks, the leading one first.
    pub video: Vec<ClipId>,
    /// On audio tracks, the leading one first.
    pub audio: Vec<ClipId>,
    pub text: Vec<ClipId>,
}

impl Targets {
    pub fn of(app: &App) -> Targets {
        let s = app.ed.project().seq();
        let mut out = Targets::default();
        for id in app.sel.clips.iter().rev() {
            let Some((r, i)) = s.find(id) else { continue };
            let Some(track) = s.track(r).filter(|t| !t.lock) else { continue };
            if r.kind == TrackKind::Audio {
                out.audio.push(id);
            } else {
                out.video.push(id);
                if matches!(track.clips[i].source, Source::Text(_)) {
                    out.text.push(id);
                }
            }
        }
        out
    }
    fn tabs(&self) -> Vec<(Tab, &'static str)> {
        let mut t = vec![];
        if !self.text.is_empty() {
            t.push((Tab::Text, "Text"));
        }
        if !self.video.is_empty() {
            t.push((Tab::Video, "Video"));
        }
        if !self.audio.is_empty() {
            t.push((Tab::Audio, "Audio"));
        }
        if !self.video.is_empty() {
            t.push((Tab::Effects, "Effects"));
        }
        t
    }
}

/// What a clip is called in the header.
fn clip_name(app: &App, c: &Clip) -> (String, &'static str) {
    let p = app.ed.project();
    let (name, kind) = match &c.source {
        Source::Media { id, .. } => {
            let m = p.media(*id);
            let kind = match m.map(|m| m.kind) {
                Some(qedit_core::MediaKind::Image) => "Picture",
                Some(qedit_core::MediaKind::Audio) => "Sound",
                _ => "Video",
            };
            (m.map_or_else(|| "Missing file".into(), |m| m.name.clone()), kind)
        }
        Source::Text(t) => (t.text.replace('\n', " "), if t.caption { "Caption" } else { "Title" }),
        Source::Solid { .. } => ("Colour".into(), "Colour"),
        Source::Hide { .. } => ("Blur box".into(), "Blur box"),
        Source::Adjustment => ("Adjustment layer".into(), "Adjustment"),
        Source::Sequence { id } => {
            let s = p.sequences.iter().find(|s| s.id == *id);
            (s.map_or_else(|| "Sequence".into(), |s| s.name.clone()), "Sequence")
        }
    };
    let sound = p.seq().find(c.id).is_some_and(|(r, _)| r.kind == TrackKind::Audio);
    (c.name.clone().unwrap_or(name), if sound { "Sound" } else { kind })
}

fn head(app: &mut App, ui: &mut Ui) {
    let t = theme(ui);
    let Some(c) = app.sel.lead(app.ed.project()).cloned() else { return };
    let (name, kind) = clip_name(app, &c);
    let n = app.sel.clips.len();
    let title = if n == 1 { name } else { format!("{n} clips") };
    let fps = app.fps();
    let info = format!("{kind}  ·  {}", timecode(c.dur, fps));
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), egui::Sense::hover());
    let inner = rect.shrink2(vec2(10.0, 4.0));
    let (right, left) = w::cut_right(inner, 40.0);
    let (top, bottom) = w::cut_top(left, 18.0);
    w::text_in(ui.painter(), top, title, theme::bold(12.5), t.text, Align::Min);
    w::text_in(ui.painter(), bottom, info, theme::small(), t.dim, Align::Min);
    let mut on = c.on;
    if w::at(ui, right.shrink2(vec2(0.0, 6.0)), |ui| w::switch(ui, &mut on, "Clip on")).changed() {
        let ids: Vec<ClipId> = app.sel.clips.iter().collect();
        app.ed.edit("Switch clip", |p| edit::set_on(p, &ids, on));
    }
}

/// Draws the panel into `ui`, which fills it.
pub fn show(app: &mut App, ui: &mut Ui) {
    if app.sel.transition.is_some() {
        w::body(ui, "inspector-transition", |ui| sections::transition_page(app, ui));
        return;
    }
    let targets = Targets::of(app);
    let tabs = targets.tabs();
    if tabs.is_empty() {
        if app.sel.clips.is_empty() {
            w::body(ui, "inspector-sequence", |ui| sequence_page(app, ui));
        } else {
            let text = "Unlock the track to change the clip.";
            commands::empty(ui, app, Icon::Lock, "The track is locked", text, "");
        }
        return;
    }
    head(app, ui);
    let mut tab = app.ui.inspector.tab;
    let text = !targets.text.is_empty() && tab == Tab::Video && !app.ui.inspector.picture_of_text;
    if text || !tabs.iter().any(|x| x.0 == tab) {
        tab = tabs[0].0;
    }
    let mut picked = tab;
    ui.horizontal(|ui| {
        ui.add_space(10.0);
        if w::tabs(ui, &mut picked, &tabs).changed() {
            app.ui.inspector.tab = picked;
            if !targets.text.is_empty() {
                app.ui.inspector.picture_of_text = picked == Tab::Video;
            }
        }
    });
    w::separator(ui);
    w::body(ui, "inspector-body", |ui| match picked {
        Tab::Video => sections::video(app, ui, &targets.video),
        Tab::Audio => sections::audio(app, ui, &targets.audio),
        Tab::Text => text::text_controls(app, ui, &targets.text),
        Tab::Effects => stack::show(app, ui, &targets.video),
    });
}

/// Nothing selected: what the sequence is like.
fn sequence_page(app: &mut App, ui: &mut Ui) {
    let t = theme(ui);
    let s = app.ed.project().seq();
    let clips = s.clips().count();
    let facts = [
        ("Name", s.name.clone()),
        ("Picture", format!("{} × {}", s.width, s.height)),
        ("Frame rate", format!("{} fps", s.fps.label())),
        ("Length", timecode(s.end(), s.fps)),
        ("Clips", clips.to_string()),
        ("Tracks", format!("{} video, {} audio", s.video.len(), s.audio.len())),
    ];
    let mut background = s.background;
    w::Section::new("Sequence").show(ui, |ui| {
        for (label, value) in facts {
            w::row(ui, label, |ui| ui.label(egui::RichText::new(value).color(t.text)));
        }
        let e = w::row(ui, "Background", |ui| w::swatch(ui, &mut background, "Background", false));
        app.change(&e, "Change background", |p| p.seq_mut().background = background);
        if commands::get("project-settings").is_some() {
            commands::cmd_text_button(ui, app, "project-settings", "Sequence settings");
        }
    });
    ui.add_space(6.0);
    w::note(ui, "Click a clip on the timeline to change its size, colour or sound.");
}

/// Buttons at the right end of the panel's header, from right to left.
pub fn header(app: &mut App, ui: &mut Ui) {
    commands::cmd_button_small(ui, app, "paste-attributes");
    commands::cmd_button_small(ui, app, "copy-attributes");
}

/// "Paste attributes": which of the copied settings to take over.
struct Paste {
    which: Attributes,
}

impl Dialog for Paste {
    fn title(&self) -> Cow<'static, str> {
        "Paste attributes".into()
    }
    fn width(&self) -> f32 {
        320.0
    }
    fn show(&mut self, app: &mut App, ui: &mut Ui) -> bool {
        let a = &mut self.which;
        for (on, name) in [
            (&mut a.transform, "Position, zoom and rotation"),
            (&mut a.crop, "Crop"),
            (&mut a.composite, "Opacity, blend and backdrop"),
            (&mut a.color, "Colour"),
            (&mut a.effects, "Effects"),
            (&mut a.masks, "Masks"),
            (&mut a.speed, "Speed"),
            (&mut a.motion, "Smooth slow motion and motion blur"),
            (&mut a.sound, "Sound"),
            (&mut a.fades, "Fades and transitions"),
            (&mut a.text_style, "Text style"),
        ] {
            w::check(ui, on, name);
        }
        let valid = *a != Attributes::default() && !app.sel.clips.is_empty();
        match overlay::buttons(ui, "Paste", valid, &["Cancel"]) {
            Some(0) => {
                if let Some(from) = app.ui.inspector.copied.clone() {
                    let ids: Vec<ClipId> = app.sel.clips.iter().collect();
                    let which = *a;
                    app.ed.edit("Paste attributes", |p| edit::paste_attributes(p, &from, &ids, &which));
                }
                false
            }
            None => true,
            _ => false,
        }
    }
}

fn has_clip(app: &App) -> bool {
    app.start.is_none() && !app.sel.clips.is_empty()
}

/// Commands of this panel.
pub const CMDS: &[Cmd] = &[
    Cmd {
        id: "copy-attributes",
        name: "Copy attributes",
        help: "Remembers the settings of the clip, to paste them onto others.",
        menu: "Clip",
        at: 710,
        icon: Some(Icon::Copy),
        keys: &["Ctrl+Alt+C"],
        on: has_clip,
        run: |app| app.ui.inspector.copied = app.sel.lead(app.ed.project()).cloned().map(Box::new),
        ..Cmd::NEW
    },
    Cmd {
        id: "paste-attributes",
        name: "Paste attributes…",
        help: "Gives the selected clips the settings of the copied one.",
        menu: "Clip",
        at: 711,
        icon: Some(Icon::PasteAttributes),
        keys: &["Ctrl+Alt+V"],
        on: |app| has_clip(app) && app.ui.inspector.copied.is_some(),
        run: |app| app.open(Paste { which: Attributes::ALL }),
        ..Cmd::NEW
    },
    Cmd {
        id: "keyframe-add",
        name: "Add keyframe",
        help: "Keys every animated number of the clip at the playhead, or position and zoom if none is.",
        menu: "Clip/Keyframes",
        at: 720,
        icon: Some(Icon::Keyframe),
        keys: &["Ctrl+Alt+K"],
        on: has_clip,
        run: keys::add_here,
        ..Cmd::NEW
    },
    Cmd {
        id: "keyframe-prev",
        name: "Previous keyframe",
        menu: "Clip/Keyframes",
        at: 721,
        icon: Some(Icon::KeyframePrev),
        keys: &["Ctrl+Alt+Left"],
        on: has_clip,
        run: |app| keys::jump(app, None, false),
        ..Cmd::NEW
    },
    Cmd {
        id: "keyframe-next",
        name: "Next keyframe",
        menu: "Clip/Keyframes",
        at: 722,
        icon: Some(Icon::KeyframeNext),
        keys: &["Ctrl+Alt+Right"],
        on: has_clip,
        run: |app| keys::jump(app, None, true),
        ..Cmd::NEW
    },
];

/// Whether one of the common commands makes sense while this panel is the active one.
pub fn can(_app: &App, _what: Action) -> bool {
    false
}

/// Carries it out; only called if [`can`] says so.
pub fn act(_app: &mut App, _what: Action) {}

/// The time in the clip's source that the playhead stands for; outside the clip its nearest frame.
pub(crate) fn source_at(app: &App, c: &Clip) -> Time {
    let last = (c.end() - app.fps().frame_dur()).max(c.start);
    c.source_time(app.playhead.clamp(c.start, last))
}

/// The font used for headings of small groups inside a section.
pub(crate) fn caption(ui: &mut Ui, text: &str) {
    let t = theme(ui);
    ui.label(egui::RichText::new(text).font(theme::small()).color(t.faint));
}
