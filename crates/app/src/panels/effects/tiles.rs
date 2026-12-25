//! The pictures on the tiles of the library.
use egui::TextureHandle;
use qedit_core::{EffectKind, TransitionKind};

/// What a tile previews.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Preview {
    Effect(EffectKind),
    Transition(TransitionKind),
}

/// A picture of what an effect or transition does, `phase` (0..1) of the way through its movement. There is none
/// while the renderer can't draw one; the tile then shows an icon.
pub fn effect_picture(_ctx: &egui::Context, _kind: Preview, _phase: f32) -> Option<TextureHandle> {
    None
}
