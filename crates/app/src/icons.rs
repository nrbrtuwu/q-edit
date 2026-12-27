//! q-edit's own icons, assets/icons/*.svg: white lines on a 20 x 20 grid, tinted when drawn. docs/ICONS.md has the rules.

use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{Options, Tree};

macro_rules! icons {
    ($($id:ident $file:literal)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Icon { $($id),* }
        impl Icon {
            pub const ALL: &[Icon] = &[$(Icon::$id),*];
            /// The file's name without .svg.
            pub fn name(self) -> &'static str {
                match self { $(Icon::$id => $file),* }
            }
            pub fn svg(self) -> &'static [u8] {
                match self {
                    $(Icon::$id => include_bytes!(concat!("../../../assets/icons/", $file, ".svg"))),*
                }
            }
        }
    };
}

icons! {
    Play "play"
    Pause "pause"
    Stop "stop"
    StepBack "step-back"
    StepForward "step-forward"
    JumpStart "jump-start"
    JumpEnd "jump-end"
    PrevCut "prev-cut"
    NextCut "next-cut"
    Loop "loop"
    Record "record"
    Rewind "rewind"
    FastForward "fast-forward"
    PlayAround "play-around"
    Select "select"
    Blade "blade"
    Trim "trim"
    Ripple "ripple"
    Roll "roll"
    Slip "slip"
    Slide "slide"
    Hand "hand"
    ZoomTool "zoom-tool"
    TrackSelect "track-select"
    Pen "pen"
    Undo "undo"
    Redo "redo"
    Cut "cut"
    Copy "copy"
    Paste "paste"
    PasteInsert "paste-insert"
    PasteAttributes "paste-attributes"
    Duplicate "duplicate"
    Delete "delete"
    RippleDelete "ripple-delete"
    Split "split"
    Link "link"
    Unlink "unlink"
    Lock "lock"
    Unlock "unlock"
    Eye "eye"
    EyeOff "eye-off"
    Snap "snap"
    Marker "marker"
    MarkIn "mark-in"
    MarkOut "mark-out"
    MarkClear "mark-clear"
    Freeze "freeze"
    Reverse "reverse"
    Speed "speed"
    Crop "crop"
    Rotate "rotate"
    FlipH "flip-h"
    FlipV "flip-v"
    Fit "fit"
    Fill "fill"
    Keyframe "keyframe"
    KeyframeFilled "keyframe-filled"
    KeyframePrev "keyframe-prev"
    KeyframeNext "keyframe-next"
    Curve "curve"
    Reset "reset"
    Eyedropper "eyedropper"
    Insert "insert"
    Overwrite "overwrite"
    Append "append"
    Replace "replace"
    Nest "nest"
    DetachAudio "detach-audio"
    TrimStart "trim-start"
    TrimEnd "trim-end"
    Video "video"
    Image "image"
    Audio "audio"
    Music "music"
    Text "text"
    Caption "caption"
    Solid "solid"
    Adjustment "adjustment"
    BlurBox "blur-box"
    Sequence "sequence"
    Folder "folder"
    FolderOpen "folder-open"
    FolderAdd "folder-add"
    File "file"
    Import "import"
    Offline "offline"
    Relink "relink"
    Proxy "proxy"
    Camera "camera"
    Mic "mic"
    Template "template"
    Volume "volume"
    VolumeLow "volume-low"
    VolumeMute "volume-mute"
    Headphones "headphones"
    Mixer "mixer"
    Waveform "waveform"
    Fader "fader"
    Equalizer "equalizer"
    CleanVoice "clean-voice"
    Duck "duck"
    Loudness "loudness"
    Silence "silence"
    Effects "effects"
    Transition "transition"
    Filter "filter"
    ColorWheels "color-wheels"
    Curves "curves"
    Scopes "scopes"
    Histogram "histogram"
    Lut "lut"
    Contrast "contrast"
    Temperature "temperature"
    Saturation "saturation"
    Sharpen "sharpen"
    Vignette "vignette"
    ChromaKey "chroma-key"
    Mask "mask"
    Blend "blend"
    Glow "glow"
    Search "search"
    Settings "settings"
    Sliders "sliders"
    Command "command"
    Keyboard "keyboard"
    Fullscreen "fullscreen"
    FullscreenExit "fullscreen-exit"
    Layout "layout"
    PanelLeft "panel-left"
    PanelRight "panel-right"
    PanelBottom "panel-bottom"
    GridView "grid-view"
    ListView "list-view"
    Guides "guides"
    SafeAreas "safe-areas"
    ZoomIn "zoom-in"
    ZoomOut "zoom-out"
    ZoomFit "zoom-fit"
    ChevronDown "chevron-down"
    ChevronRight "chevron-right"
    ChevronLeft "chevron-left"
    ChevronUp "chevron-up"
    ArrowLeft "arrow-left"
    ArrowRight "arrow-right"
    ArrowUp "arrow-up"
    ArrowDown "arrow-down"
    Close "close"
    Plus "plus"
    Minus "minus"
    Check "check"
    Dots "dots"
    DotsVertical "dots-vertical"
    Grip "grip"
    Pin "pin"
    Star "star"
    StarFilled "star-filled"
    Info "info"
    Warning "warning"
    Error "error"
    Success "success"
    Help "help"
    Bell "bell"
    History "history"
    Clock "clock"
    ExternalLink "external-link"
    Sort "sort"
    Refresh "refresh"
    Download "download"
    Upload "upload"
    Trash "trash"
    Edit "edit"
    Save "save"
    SaveAs "save-as"
    Home "home"
    NewFile "new-file"
    Open "open"
    Export "export"
    Queue "queue"
    Gpu "gpu"
    Cpu "cpu"
    Memory "memory"
    Disk "disk"
    Monitor "monitor"
    Speaker "speaker"
    Palette "palette"
    Tag "tag"
    Globe "globe"
    Film "film"
    Timeline "timeline"
    Inspector "inspector"
    Minimize "minimize"
    Maximize "maximize"
    Beat "beat"
    BeatCut "beat-cut"
    Hit "hit"
    MaskBox "mask-box"
    Follow "follow"
    TextBehind "text-behind"
}

impl Icon {
    /// The icon at `px` x `px` pixels as opacity, 0 to 255: make a white picture of it and tint that when drawing.
    /// Takes less than a millisecond, so keep the result.
    pub fn mask(self, px: u32) -> Vec<u8> {
        fitted(self.svg(), px)
    }
}

/// Draws an svg, moved by up to half a pixel to where its lines are sharpest. Nobody sees the shift, but at 16 and 20
/// pixels it decides whether a line is one bright pixel wide or two grey ones.
pub fn fitted(svg: &[u8], px: u32) -> Vec<u8> {
    let tree = Tree::from_data(svg, &Options::default()).expect("a test reads every icon");
    let scale = px as f32 / tree.size().width();
    let draw = |x: f32, y: f32| -> Vec<u8> {
        let mut map = Pixmap::new(px, px).expect("a size above 0");
        resvg::render(&tree, Transform::from_row(scale, 0.0, 0.0, scale, x, y), &mut map.as_mut());
        map.pixels().iter().map(|p| p.alpha()).collect()
    };
    // the same ink gives the highest sum of cubes when it fills whole pixels; squares can't tell 3/4 + 3/4 of a pixel
    // from 1/4 + 1 + 1/4
    let sharpness = |mask: &[u8]| mask.iter().map(|&a| (a as f32 / 255.0).powi(3)).sum::<f32>();
    let sharpest = |draw: &dyn Fn(f32) -> Vec<u8>| {
        let mut best = (0.0, sharpness(&draw(0.0)));
        for shift in [0.125, -0.125, 0.25, -0.25, 0.375, -0.375, 0.5] {
            let found = sharpness(&draw(shift));
            if found > best.1 * 1.01 {
                best = (shift, found);
            }
        }
        best.0
    };
    let x = sharpest(&|x| draw(x, 0.0));
    let y = sharpest(&|y| draw(x, y));
    draw(x, y)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::{Path, PathBuf};

    use super::*;

    const HEAD: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 20\" fill=\"none\" stroke=\"#fff\" \
                        stroke-width=\"1.5\" stroke-linecap=\"round\" stroke-linejoin=\"round\">";

    fn assets() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
    }

    #[test]
    fn every_icon_follows_the_rules() {
        for icon in Icon::ALL {
            let svg = std::str::from_utf8(icon.svg()).expect("text");
            let shapes = svg.strip_prefix(HEAD).and_then(|s| s.trim_end().strip_suffix("</svg>"));
            let shapes = shapes.unwrap_or_else(|| panic!("{icon:?} doesn't start and end like the others"));
            for shape in shapes.split("/>").filter(|s| !s.is_empty()) {
                let (tag, attributes) = shape.split_once(' ').expect("a shape with attributes");
                assert!(["<path", "<rect", "<circle"].contains(&tag), "{icon:?} has {tag}");
                for [name, value] in attributes.split('"').collect::<Vec<_>>().as_chunks::<2>().0 {
                    match name.trim() {
                        "fill=" | "stroke=" => assert!(["#fff", "none"].contains(value), "{icon:?}: {value}"),
                        "d=" | "x=" | "y=" | "width=" | "height=" | "rx=" | "cx=" | "cy=" | "r="
                        | "fill-rule=" => {}
                        other => panic!("{icon:?} has {other}"),
                    }
                }
            }
        }
    }

    #[test]
    fn every_icon_draws_inside_its_margin() {
        const FINE: usize = 10;
        for icon in Icon::ALL {
            let mask = icon.mask(20 * FINE as u32);
            let ink = |x: usize, y: usize| mask[y * 20 * FINE + x] > 128;
            let all = (0..mask.len()).map(|i| (i % (20 * FINE), i / (20 * FINE))).filter(|&(x, y)| ink(x, y));
            let (mut count, inside) = (0, 2 * FINE - 1..18 * FINE + 1);
            for (x, y) in all {
                count += 1;
                assert!(inside.contains(&x) && inside.contains(&y), "{icon:?} draws at {x} {y}, in tenths");
            }
            assert!(count > 0, "{icon:?} is empty");
        }
    }

    #[test]
    fn no_file_is_left_over() {
        let names: BTreeSet<String> = Icon::ALL.iter().map(|i| format!("{}.svg", i.name())).collect();
        assert_eq!(names.len(), Icon::ALL.len(), "two icons share a file");
        let files = fs::read_dir(assets().join("icons")).expect("the folder");
        let files: BTreeSet<String> = files.map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
        assert_eq!(files, names);
    }

    #[test]
    fn lines_are_sharp_at_every_size() {
        for px in [16, 20, 24, 28, 32, 40] {
            let mask = Icon::Minus.mask(px as u32);
            let across: Vec<u8> = mask.chunks(px).map(|row| row[px / 2]).collect();
            let blurred = across.iter().filter(|a| (65..255).contains(*a)).count();
            assert!(across.contains(&255) && blurred <= 1, "{px} pixels: {across:?}");
        }
    }

    #[test]
    fn logos_can_be_read_and_the_windows_icons_hold_all_sizes() {
        for file in ["logo", "logo-mark", "logo-wide", "project", "small/logo-16", "small/project-24"] {
            let svg = fs::read(assets().join(format!("{file}.svg"))).expect(file);
            Tree::from_data(&svg, &Options::default()).expect(file);
        }
        for name in ["q-edit.ico", "project.ico"] {
            let file = fs::read(assets().join(name)).expect(name);
            assert_eq!(file[..6], [0, 0, 1, 0, 9, 0], "{name}");
            let entries: Vec<&[u8]> = file[6..].chunks(16).take(9).collect();
            // 256 is written as 0
            assert_eq!(
                entries.iter().map(|e| e[0]).collect::<Vec<_>>(),
                [16, 20, 24, 32, 40, 48, 64, 128, 0],
                "{name}"
            );
            let number =
                |entry: &[u8], at: usize| u32::from_le_bytes(entry[at..at + 4].try_into().unwrap()) as usize;
            let end = entries.iter().fold(6 + 9 * 16, |at, entry| {
                assert_eq!(number(entry, 12), at, "{name}");
                at + number(entry, 8)
            });
            assert_eq!(end, file.len(), "{name}");
        }
    }
}

#[cfg(test)]
mod counts {
    /// The README says how many there are.
    #[test]
    fn the_readme_counts_right() {
        let readme = include_str!("../../../README.md");
        for (n, what) in [
            (qedit_core::EFFECTS.len(), "effects such as"),
            (qedit_core::TransitionKind::ALL.len(), "kinds, from"),
            (super::Icon::ALL.len(), "icons, drawn"),
        ] {
            assert!(readme.contains(&format!("{n} {what}")), "{n} {what}");
        }
    }
}
