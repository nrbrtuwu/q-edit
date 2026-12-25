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
