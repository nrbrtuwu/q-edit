//! Made-up projects for tests.
use qedit_core::*;

pub fn media(id: u64, path: &str, kind: MediaKind, info: MediaInfo) -> Media {
    Media {
        id: MediaId(id),
        path: path.into(),
        rel: None,
        name: path.into(),
        kind,
        info,
        bin: None,
        label: Label::None,
        mark_in: None,
        mark_out: None,
        proxy: None,
        beats: None,
        offline: false,
    }
}
