//! What people can choose, and what q-edit remembers by itself.
//!
//! [`Settings`] are choices made on purpose: settings3.json, shown in the preferences window. [`Memory`] is what q-edit
//! keeps between two runs without being asked: state3.json, with recent projects, the window's place and layouts.
//! Resetting the settings leaves the memory alone.
use qedit_core::{Between, Color, Label, TransitionKind, paths};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Enums whose values have a text for people, listed in `ALL` for combos and segmented controls.
macro_rules! choices {
    ($($(#[$m:meta])* $name:ident { $($(#[$vm:meta])* $v:ident $label:literal)* })*) => {$(
        $(#[$m])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($(#[$vm])* $v),* }
        impl $name {
            /// Every value with its text.
            pub const ALL: &[($name, &str)] = &[$(($name::$v, $label)),*];
        }
    )*};
}

choices! {
    /// What is shown when q-edit starts.
    StartWith { #[default] Screen "Start screen" Last "Last project" Empty "Empty project" }
    /// The greys of the interface.
    Variant { #[default] Graphite "Graphite" Midnight "Midnight" Slate "Slate" }
    /// How much room controls and rows take.
    Density { Compact "Compact" #[default] Normal "Normal" Roomy "Roomy" }
    /// How times are written.
    TimeStyle { #[default] Frames "00:00:05:12" Millis "0:05.480" Number "Frame number" }
    /// Pictures on video clips.
    Thumbs { #[default] Strip "Whole clip" Ends "Start and end" Off "None" }
    /// How sound is drawn on clips.
    Wave { #[default] Mirrored "Mirrored" Bottom "From the bottom" Off "None" }
    /// What a clip's colour says.
    ClipColor { #[default] Kind "Kind of clip" Track "Track" Label "Label" }
    /// What the timeline does while the playhead runs.
    Follow { #[default] Page "Turn pages" Smooth "Scroll along" Off "Stay" }
    /// What the mouse wheel does on the timeline without a key held.
    Wheel { #[default] Scroll "Scrolls" Zoom "Zooms" }
    /// The point that stays in place when zooming the timeline.
    ZoomAt { #[default] Mouse "Mouse" Playhead "Playhead" }
    /// What the ruler counts in.
    Ruler { #[default] Auto "Automatic" Seconds "Seconds" Frames "Frames" }
    /// What dropping something on the timeline does with what is there.
    DropMode { #[default] Overwrite "Overwrites" Insert "Pushes it aside" }
    /// How a new picture of another shape goes into the frame.
    FitMode { #[default] Fit "Fit inside" Fill "Fill the frame" Original "Original size" }
    /// The size the preview is rendered at.
    Quality { #[default] Auto "Automatic" Full "Full" Half "Half" Quarter "Quarter" }
    /// The interface to the graphics card.
    Backend { #[default] Auto "Automatic" Vulkan "Vulkan" Dx12 "Direct3D 12" Gl "OpenGL" }
    /// The scale of the level meters.
    MeterScale { #[default] Db60 "-60 to 0 dB" Db30 "-30 to 0 dB" Db90 "-90 to 0 dB" }
    /// The speech model for captions.
    SpeechModel { Fast "Fast" #[default] Accurate "Accurate" }
    /// Media that gets a small copy for a smooth preview.
    Proxies { #[default] Never "Never" Over4k "Larger than 4K" Uhd "4K and larger" Qhd "1440p and larger" }
    /// What a double click on a clip does.
    DoubleClick { #[default] Open "Opens it" Inspector "Shows the inspector" Rename "Renames it" Speed "Asks for the speed" Nothing "Nothing" }
    /// What the key for playing does when it stops again.
    SpaceKey { #[default] Pause "Play and pause" Return "Play and go back" Around "Play around the playhead" }
    /// Where the short messages show up.
    Corner { #[default] BottomRight "Bottom right" BottomLeft "Bottom left" TopRight "Top right" }
    /// What happens when an export is done.
    AfterExport { #[default] Nothing "Nothing" Folder "Open the folder" Play "Play the file" }
}

macro_rules! settings {
    ($($(#[doc = $gdoc:literal])* $group:ident $Group:ident {
        $($(#[doc = $doc:literal])* $field:ident: $ty:ty = $def:expr;)*
    })*) => {
        /// All choices, in groups. Unknown or broken values in the file fall back to their default one by one.
        #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
        #[serde(default)]
        pub struct Settings {
            $($(#[doc = $gdoc])* pub $group: $Group,)*
            /// Keys that differ from the default ones: command id to its keys (none = no key at all).
            pub shortcuts: BTreeMap<String, Vec<String>>,
        }
        $(
            $(#[doc = $gdoc])*
            #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
            #[serde(default)]
            pub struct $Group { $($(#[doc = $doc])* pub $field: $ty,)* }
            impl Default for $Group {
                fn default() -> $Group {
                    $Group { $($field: $def,)* }
                }
            }
        )*
        /// (group, field, what it does): the doc comments above, for the help texts of the preferences window.
        pub const HELP: &[(&str, &str, &str)] =
            &[$($((stringify!($group), stringify!($field), concat!($($doc),*)),)*)*];
    };
}

settings! {
    /// Starting, closing and keeping work safe.
    general General {
        /// What to show when q-edit starts.
        start: StartWith = StartWith::Screen;
        /// Ask what to do with unsaved changes before closing.
        ask_before_closing: bool = true;
        /// Seconds between two automatic copies of unsaved work; 0 = never.
        autosave: u32 = 20;
        /// Older saved versions kept of every project.
        backups: u32 = 10;
        /// Projects listed under Open recent and on the start screen.
        recent_count: u32 = 12;
        /// Autosaving also saves the project file itself, once it has one.
        save_automatically: bool = false;
        /// Steps that can be undone.
        undo_steps: u32 = 200;
        /// Ask before quitting while something is still being worked on.
        confirm_quit_jobs: bool = true;
        /// Play a short sound when a long task is done.
        job_sound: bool = false;
        /// Let the taskbar button flash when a task is done while another program is in front.
        job_flash: bool = true;
        /// Take projects that no longer exist off the list of recent ones at the start.
        forget_missing: bool = false;
        /// Show short hints for things worth knowing.
        tips: bool = true;
        /// Show what is new once after an update.
        whats_new: bool = true;
    }
    /// How the interface looks.
    look Look {
        /// The greys of the interface.
        theme: Variant = Variant::Graphite;
        /// The colour of buttons, selections and sliders.
        accent: Color = Color::rgb(0x4c, 0x8d, 0xff);
        /// Size of everything, 1.0 = as Windows wants it.
        scale: f32 = 1.0;
        /// How much room controls and rows take.
        density: Density = Density::Normal;
        /// Short fades and movements when something changes.
        animations: bool = true;
        /// Explanations when the mouse rests on something.
        tooltips: bool = true;
        /// Seconds the mouse has to rest before they show.
        tooltip_delay: f32 = 0.45;
        /// Keyboard shortcuts in the tooltips.
        tooltip_keys: bool = true;
        /// How times are written.
        timecode: TimeStyle = TimeStyle::Frames;
        /// The colour of the line that shows where playing is.
        playhead: Color = Color::rgb(0xff, 0x5a, 0x4f);
        /// The colour of video clips.
        video_color: Color = Color::rgb(0x35, 0x58, 0x8f);
        /// The colour of picture clips.
        picture_color: Color = Color::rgb(0x3d, 0x6a, 0x8a);
        /// The colour of sound clips.
        sound_color: Color = Color::rgb(0x2c, 0x6e, 0x5a);
        /// The colour of titles and captions.
        text_color: Color = Color::rgb(0x8a, 0x63, 0x24);
        /// Icons beside the lines of the menus.
        menu_icons: bool = false;
        /// Shortcuts beside the lines of the menus.
        menu_keys: bool = true;
        /// Where short messages show up.
        messages_at: Corner = Corner::BottomRight;
        /// How long they stay, 1.0 = the usual time.
        messages_time: f32 = 1.0;
        /// How dark the window gets behind a dialog, from 0 to 1.
        dim_behind: f32 = 0.47;
        /// Explain what is under the mouse in the status bar.
        status_hints: bool = true;
        /// Name the graphics card in the status bar.
        status_card: bool = true;
        /// Show the memory used by finished frames in the status bar.
        status_cache: bool = true;
        /// Warn in the status bar when frames are dropped.
        status_dropped: bool = true;
        /// Show the size and frame rate of the timeline in the status bar.
        status_format: bool = true;
    }
    /// The timeline.
    timeline Timeline {
        /// Pictures on video clips.
        thumbnails: Thumbs = Thumbs::Strip;
        /// How sound is drawn on clips.
        waveforms: Wave = Wave::Mirrored;
        /// Show the names of clips.
        clip_names: bool = true;
        /// What a clip's colour says.
        clip_colors: ClipColor = ClipColor::Kind;
        /// Height of new video tracks.
        video_height: f32 = 60.0;
        /// Height of new audio tracks.
        audio_height: f32 = 48.0;
        /// Make tracks lower when they wouldn't all fit into the panel.
        fit_tracks: bool = true;
        /// What the timeline does while the playhead runs.
        follow: Follow = Follow::Page;
        /// What the mouse wheel does without a key held; with Ctrl it does the other.
        wheel: Wheel = Wheel::Scroll;
        /// The point that stays in place when zooming.
        zoom_at: ZoomAt = ZoomAt::Mouse;
        /// Clips and the playhead jump to edges close by.
        snap: bool = true;
        /// How close, in points on the screen.
        snap_reach: f32 = 8.0;
        /// Snap to the playhead.
        snap_playhead: bool = true;
        /// Snap to markers.
        snap_markers: bool = true;
        /// Snap to the edges of clips.
        snap_clips: bool = true;
        /// Snap to the in and out marks.
        snap_marks: bool = true;
        /// Snap to the beats of music.
        snap_beats: bool = true;
        /// Show the beats of music on its clips, once they were looked for.
        beats: bool = true;
        /// Selecting a video also selects its sound, and the other way round.
        linked: bool = true;
        /// A click on an empty place also moves the playhead there.
        click_seeks: bool = true;
        /// What the ruler counts in.
        ruler: Ruler = Ruler::Auto;
        /// The mouse wheel scrolls and zooms the other way round.
        wheel_reverse: bool = false;
        /// How far one notch of the wheel goes, 1.0 = usual.
        wheel_speed: f32 = 1.0;
        /// What a double click on a clip does.
        double_click: DoubleClick = DoubleClick::Open;
        /// The clip under the playhead gets selected when the playhead moves.
        select_follows: bool = false;
    }
    /// What edits do.
    editing Editing {
        /// Seconds a new picture stays.
        still: f64 = 5.0;
        /// Seconds a new title stays.
        title: f64 = 5.0;
        /// Seconds of a new transition.
        transition: f64 = 0.5;
        /// Seconds of a new crossfade between two sounds.
        crossfade: f64 = 0.1;
        /// The transition added by Ctrl+T.
        default_transition: TransitionKind = TransitionKind::Dissolve;
        /// What dropping something on the timeline does with what is there; Ctrl does the other.
        drop: DropMode = DropMode::Overwrite;
        /// After pasting, the playhead goes to the end of what was pasted.
        paste_moves_playhead: bool = true;
        /// Frames a clip moves with Alt and an arrow key.
        nudge: u32 = 1;
        /// Frames it moves with Shift as well.
        nudge_big: u32 = 10;
        /// How a new picture of another shape goes into the frame.
        fit: FitMode = FitMode::Fit;
        /// Deleting clips also closes the gap they leave.
        close_gaps: bool = false;
        /// Clips that were just added are selected.
        select_new: bool = true;
        /// The first video added to a new project sets its frame rate.
        first_sets_fps: bool = true;
        /// What the key for playing does.
        space: SpaceKey = SpaceKey::Pause;
        /// Seconds the arrow keys jump.
        arrow_seconds: f64 = 1.0;
        /// Seconds they jump with Shift.
        arrow_seconds_big: f64 = 5.0;
        /// The colour of new markers.
        marker_color: Label = Label::Blue;
        /// New markers are numbered: Marker 1, Marker 2 and so on.
        marker_number: bool = false;
        /// Ask for name and note as soon as a marker is added.
        marker_ask: bool = false;
        /// What clips get when you make them slower than normal. Blend fades from picture to picture, optical flow follows
        /// what moves. It can be changed for each clip in the inspector.
        smooth_slow: Between = Between::Nearest;
        /// How strong a hit on a beat is, in %.
        hit_strength: f64 = 100.0;
        /// Seconds until a hit is over.
        hit_length: f64 = 0.4;
    }
    /// The preview.
    playback Playback {
        /// The size the preview is rendered at. Automatic: as large as it is shown.
        quality: Quality = Quality::Auto;
        /// Start again at the end.
        repeat: bool = false;
        /// Seconds played before the playhead with "Play around".
        pre_roll: f64 = 2.0;
        /// Seconds played after it.
        post_roll: f64 = 2.0;
        /// Stopping goes back to where playing began.
        stop_returns: bool = false;
        /// Short bits of sound while moving the playhead.
        scrub_sound: bool = true;
        /// Memory for finished frames, in MB.
        cache_mb: u32 = 2048;
        /// Play the small copies of large files, where there are some. Exports always use the originals.
        use_proxies: bool = true;
        /// Let the graphics card decode videos when it is quicker.
        hardware_decoding: bool = true;
        /// The interface to the graphics card; used from the next start on.
        backend: Backend = Backend::Auto;
        /// The graphics card to use, by name; empty = the fastest one.
        card: String = String::new();
    }
    /// Sound devices and levels.
    sound Sound {
        /// The device to play on; empty = the one Windows uses.
        output: String = String::new();
        /// The microphone; empty = the one Windows uses.
        input: String = String::new();
        /// Volume of the preview in %, not of the export.
        volume: f32 = 100.0;
        /// The scale of the level meters.
        meter_scale: MeterScale = MeterScale::Db60;
        /// Loudness that "Match loudness" aims for, in LUFS.
        loudness: f64 = -16.0;
        /// Seconds counted down before recording starts.
        count_down: u32 = 3;
    }
    /// Captions made from speech.
    captions Captions {
        /// Fast is good for clear speech, Accurate also copes with noise and accents.
        model: SpeechModel = SpeechModel::Accurate;
        /// The language spoken, as "en" or "hu"; "auto" = find out.
        language: String = "auto".into();
        /// Most characters in one line.
        max_chars: u32 = 18;
        /// Name of the text style new captions get; empty = the plain one.
        style: String = String::new();
    }
    /// Folders and space on the disk.
    files Files {
        /// Largest size of thumbnails, waveforms and decoded sound on the disk, in GB.
        cache_gb: f32 = 20.0;
        /// Media that gets a small copy for a smooth preview.
        proxies: Proxies = Proxies::Never;
        /// Where new projects are saved first; none = Videos.
        project_folder: Option<PathBuf> = None;
        /// Where exports go first; none = next to the project.
        export_folder: Option<PathBuf> = None;
        /// Where importing starts; none = the folder used last.
        import_folder: Option<PathBuf> = None;
        /// The name suggested for a new project; {date} becomes today's date.
        project_name: String = "Untitled".into();
        /// Cached files that weren't needed for this many days are deleted at the start; 0 = keep them.
        cache_days: u32 = 60;
        /// Empty the cache when q-edit closes.
        cache_clear_on_exit: bool = false;
    }
    /// Exporting.
    export Export {
        /// What happens when an export is done.
        after: AfterExport = AfterExport::Nothing;
        /// Play a short sound when an export is done.
        chime: bool = true;
        /// Leave the computer responsive while exporting, at the cost of some speed.
        low_priority: bool = true;
        /// The video encoder to prefer, by FFmpeg's name; empty = the fastest that works here.
        encoder: String = String::new();
    }
}

/// What q-edit remembers by itself.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Memory {
    /// Newest first.
    pub recent: Vec<Recent>,
    pub window: Option<Place>,
    /// The workspace shown last.
    pub workspace: String,
    /// Arrangements of panels that differ from the built-in ones, by workspace; own workspaces are only here.
    pub layouts: BTreeMap<String, Value>,
    /// What panels keep: the serialised fields of their `State`, by panel.
    pub panels: BTreeMap<String, Value>,
    /// Folded sections, sizes of splitters and colours used last, kept by the widgets.
    pub widgets: crate::widgets::Kept,
    /// The folder used last, by purpose ("open", "import", "export" ...).
    pub folders: BTreeMap<String, PathBuf>,
    /// Size and frame rate of the last new project.
    pub frame: Option<(u32, u32, qedit_core::Fps)>,
    /// Commands run from the search, newest first.
    pub used: Vec<String>,
    /// The version that ran last, to know when to show what is new.
    pub version: String,
    /// The first-start tour was seen or skipped.
    pub toured: bool,
}

/// A project opened before.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Recent {
    pub path: PathBuf,
    /// Seconds since 1970.
    pub opened: i64,
}

/// The window's place when it isn't maximised, in pixels as Windows counts them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub maximized: bool,
}

/// Where the settings are.
pub fn settings_file() -> PathBuf {
    paths::user_dir().join("settings3.json")
}
/// Where the memory is.
pub fn memory_file() -> PathBuf {
    paths::user_dir().join("state3.json")
}

/// Reads both files. The first time, what fits is taken over from version 2, whose file stays as it is.
pub fn load() -> (Settings, Memory) {
    let read = |p: PathBuf| std::fs::read_to_string(p).ok();
    let (s, m) = (read(settings_file()), read(memory_file()));
    if s.is_none() && m.is_none() {
        let old = read(paths::user_dir().join("settings.json"));
        return old.map(|t| from_version_2(&t)).unwrap_or_default();
    }
    (s.map(|t| lenient(&t)).unwrap_or_default(), m.map(|t| lenient(&t)).unwrap_or_default())
}

/// Writes one of them; an error only goes to the log, as there is nothing people could do.
pub fn save<T: Serialize>(path: &Path, value: &T) {
    let text = serde_json::to_vec_pretty(value).expect("settings are plain data");
    if let Err(e) = paths::write_file(path, &text) {
        log::error!("couldn't write {}: {e}", path.display());
    }
}

/// Reads JSON value by value, so that one that is broken or from another version doesn't cost all the others.
pub fn lenient<T: Default + Serialize + DeserializeOwned>(text: &str) -> T {
    let Ok(found) = serde_json::from_str::<Value>(text) else { return T::default() };
    if let Ok(all) = serde_json::from_value(found.clone()) {
        return all;
    }
    let mut good = serde_json::to_value(T::default()).expect("plain data");
    let mut leaves = vec![];
    collect_leaves(&found, &mut vec![], &mut leaves);
    for (path, value) in leaves {
        let mut test = good.clone();
        let mut at = &mut test;
        for key in &path {
            if !at.is_object() {
                *at = Value::Object(Default::default());
            }
            at = at.as_object_mut().expect("just made").entry(key.clone()).or_insert(Value::Null);
        }
        *at = value;
        if serde_json::from_value::<T>(test.clone()).is_ok() {
            good = test;
        }
    }
    serde_json::from_value(good).unwrap_or_default()
}

fn collect_leaves(v: &Value, path: &mut Vec<String>, out: &mut Vec<(Vec<String>, Value)>) {
    match v {
        Value::Object(map) if !map.is_empty() => {
            for (k, v) in map {
                path.push(k.clone());
                collect_leaves(v, path, out);
                path.pop();
            }
        }
        _ => out.push((path.clone(), v.clone())),
    }
}

/// What version 2 kept that still means something here.
fn from_version_2(text: &str) -> (Settings, Memory) {
    let (mut s, mut m) = (Settings::default(), Memory::default());
    let Ok(old) = serde_json::from_str::<Value>(text) else { return (s, m) };
    for p in old["recent"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        m.recent.push(Recent { path: p.into(), opened: 0 });
    }
    if let Some(v) = old["preview_volume"].as_f64() {
        s.sound.volume = v.clamp(0.0, 100.0) as f32;
    }
    if let Some(dir) = old["export_dir"].as_str().filter(|d| Path::new(d).is_dir()) {
        s.files.export_folder = Some(dir.into());
    }
    let captions = &old["captions"];
    let languages = qedit_media::whisper::LANGUAGES;
    if let Some(l) = languages.iter().find(|l| captions["lang"].as_str() == Some(l.0)) {
        s.captions.language = l.1.into();
    }
    if captions["length"].as_str().is_some_and(|l| l.starts_with("Long")) {
        s.captions.max_chars = 42;
    }
    if captions["model"] == "Fast" {
        s.captions.model = SpeechModel::Fast;
    }
    if let (Some(w), Some(h)) = (old["frame"][0].as_u64(), old["frame"][1].as_u64())
        && (16..=16384).contains(&w)
        && (16..=16384).contains(&h)
    {
        m.frame = Some((w as u32, h as u32, qedit_core::Fps::default()));
    }
    (s, m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_saving() {
        let mut s = Settings::default();
        s.look.theme = Variant::Slate;
        s.timeline.snap = false;
        s.files.export_folder = Some("D:/out".into());
        s.shortcuts.insert("split".into(), vec!["S".into(), "Ctrl+K".into()]);
        let text = serde_json::to_string(&s).unwrap();
        assert_eq!(lenient::<Settings>(&text), s);
        assert_eq!(lenient::<Settings>("{}"), Settings::default());
        assert_eq!(lenient::<Settings>("nonsense"), Settings::default());
    }

    #[test]
    fn one_bad_value_costs_only_itself() {
        let text = r#"{"look": {"theme": "pink", "scale": 1.25}, "general": {"autosave": "soon", "backups": 3},
                       "timeline": 5, "new": {"thing": 1}, "shortcuts": {"split": ["S"]}}"#;
        let s = lenient::<Settings>(text);
        assert_eq!((s.look.theme, s.look.scale), (Variant::Graphite, 1.25));
        assert_eq!((s.general.autosave, s.general.backups), (20, 3));
        assert_eq!(s.timeline, Timeline::default());
        assert_eq!(s.shortcuts["split"], ["S"]);
    }

    #[test]
    fn version_2_is_taken_over() {
        let text = r#"{"recent": ["C:/a.qedit", "C:/b.qedit"], "preview_volume": 40, "frame": [1080, 1920],
                       "captions": {"lang": "Hungarian", "length": "Long (up to two lines)", "model": "Fast"}}"#;
        let (s, m) = from_version_2(text);
        assert_eq!((s.sound.volume, s.captions.language.as_str(), s.captions.max_chars), (40.0, "hu", 42));
        assert_eq!((s.captions.model, m.recent.len()), (SpeechModel::Fast, 2));
        assert_eq!(m.frame.map(|f| (f.0, f.1)), Some((1080, 1920)));
    }

    #[test]
    fn every_setting_is_explained() {
        for (group, field, help) in HELP {
            assert!(help.trim().ends_with('.') && help.len() > 12, "{group}.{field}: {help}");
        }
    }
}
