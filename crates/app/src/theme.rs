//! All colours, sizes and fonts of the interface. No colour is written anywhere else: panels take theirs from
//! [`theme`], the fonts from [`body`], [`small`], [`bold`] and [`mono`].
use crate::settings::{Density, Look, Variant};
use egui::epaint::text::{FallbackRequest, FontInsert};
use egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Id, Margin, Shadow,
    Stroke, TextStyle, Ui, Vec2, vec2,
};
use qedit_core::{Label, MediaKind, Source};
use std::path::PathBuf;
use std::sync::{Arc, LazyLock};

/// Corner radius of controls.
pub const RADIUS: CornerRadius = CornerRadius::same(4);
/// Corner radius of popups, tiles and dialogs.
pub const RADIUS_BIG: CornerRadius = CornerRadius::same(6);
/// What surrounds the picture in the viewers: darker than any panel, so that nothing competes with it.
pub const VIEWER: Color32 = Color32::from_rgb(0x0b, 0x0b, 0x0d);
/// Points of window colour between two panels.
pub const GAP: f32 = 2.0;
/// Height of the bar with the menus.
pub const TOP_BAR: f32 = 38.0;
/// Height of the status bar.
pub const STATUS_BAR: f32 = 24.0;

/// The colours and sizes in use. Get it with [`theme`]; it never changes within a frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    /// Behind and between the panels.
    pub window: Color32,
    pub panel: Color32,
    /// Bars at the top of panels.
    pub header: Color32,
    /// Buttons and everything else that can be pressed.
    pub control: Color32,
    pub hover: Color32,
    pub pressed: Color32,
    /// Fields to type in, tracks of sliders, wells.
    pub input: Color32,
    pub popup: Color32,
    pub line: Color32,
    pub line_soft: Color32,
    pub text: Color32,
    /// Labels and what is less important.
    pub dim: Color32,
    /// Units, hints, what is empty.
    pub faint: Color32,
    pub accent: Color32,
    /// The accent as a large area, dark enough for white text on it.
    pub accent_fill: Color32,
    /// Text on accent_fill.
    pub on_accent: Color32,
    pub good: Color32,
    pub warn: Color32,
    pub error: Color32,
    pub playhead: Color32,
    pub clip: ClipColors,
    /// Height of a control.
    pub row: f32,
    /// Height of a bar of tools within a panel.
    pub toolbar: f32,
    /// Height of a panel's header with its tabs.
    pub head: f32,
    /// Seconds a fade takes; 0 = no animations.
    pub anim: f32,
    /// Tooltips are shown, and whether they name the keys.
    pub tips: bool,
    pub tip_keys: bool,
}

/// Fill colours of the clips on the timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipColors {
    pub video: Color32,
    pub image: Color32,
    pub sound: Color32,
    pub text: Color32,
    pub hide: Color32,
    pub solid: Color32,
    pub adjustment: Color32,
    pub sequence: Color32,
}

const fn hex(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

/// Accent colours to pick from, with their names; the first is the default.
pub const ACCENTS: &[(qedit_core::Color, &str)] = &[
    (qedit_core::Color::rgb(0x4c, 0x8d, 0xff), "Blue"),
    (qedit_core::Color::rgb(0x8b, 0x7c, 0xf0), "Violet"),
    (qedit_core::Color::rgb(0xd9, 0x6f, 0xa8), "Pink"),
    (qedit_core::Color::rgb(0xe5, 0x6a, 0x5c), "Red"),
    (qedit_core::Color::rgb(0xe8, 0x8a, 0x3c), "Orange"),
    (qedit_core::Color::rgb(0xd6, 0xa7, 0x38), "Amber"),
    (qedit_core::Color::rgb(0x58, 0xb0, 0x68), "Green"),
    (qedit_core::Color::rgb(0x36, 0xad, 0xa6), "Teal"),
    (qedit_core::Color::rgb(0x9a, 0xa2, 0xb1), "Grey"),
];

impl Default for Theme {
    fn default() -> Theme {
        Theme::new(&Look::default())
    }
}

impl Theme {
    pub fn new(look: &Look) -> Theme {
        // window, panel, header, control, hover, pressed, input, popup, line, line_soft, text, dim, faint
        let c: [u32; 13] = match look.theme {
            Variant::Graphite => [
                0x0f1012, 0x17181b, 0x1c1d21, 0x25272c, 0x2e3036, 0x373a41, 0x101114, 0x1f2125, 0x2a2c31,
                0x212327, 0xe4e6eb, 0xa4a8b2, 0x7e838f,
            ],
            Variant::Midnight => [
                0x040405, 0x0b0c0e, 0x101114, 0x1a1b1f, 0x232429, 0x2d2f35, 0x050506, 0x151619, 0x202125,
                0x17181b, 0xdfe1e6, 0x9ca0a9, 0x767b87,
            ],
            Variant::Slate => [
                0x1b1c1f, 0x28292d, 0x2e2f34, 0x393b41, 0x43454c, 0x4e5058, 0x1f2023, 0x323338, 0x3c3e44,
                0x333439, 0xeceef2, 0xb8bcc5, 0x9297a2,
            ],
        };
        let accent = color(look.accent);
        let black = Color32::BLACK;
        // white text has to stay readable on it, also for a light accent like amber
        let accent_fill = mix(accent, black, ((luma(accent) - 0.36) * 1.1).clamp(0.0, 0.45));
        let (row, toolbar, head) = match look.density {
            Density::Compact => (22.0, 30.0, 27.0),
            Density::Normal => (24.0, 34.0, 30.0),
            Density::Roomy => (28.0, 40.0, 34.0),
        };
        Theme {
            window: hex(c[0]),
            panel: hex(c[1]),
            header: hex(c[2]),
            control: hex(c[3]),
            hover: hex(c[4]),
            pressed: hex(c[5]),
            input: hex(c[6]),
            popup: hex(c[7]),
            line: hex(c[8]),
            line_soft: hex(c[9]),
            text: hex(c[10]),
            dim: hex(c[11]),
            faint: hex(c[12]),
            accent,
            accent_fill,
            on_accent: Color32::WHITE,
            good: hex(0x3fb67a),
            warn: hex(0xe5a53a),
            error: hex(0xe5534b),
            playhead: color(look.playhead),
            clip: ClipColors {
                video: color(look.video_color),
                image: color(look.picture_color),
                sound: color(look.sound_color),
                text: color(look.text_color),
                hide: hex(0x6a4c93),
                solid: hex(0x50555f),
                adjustment: hex(0x7a4b6e),
                sequence: hex(0x3b7a86),
            },
            row,
            toolbar,
            head,
            anim: if look.animations { 0.1 } else { 0.0 },
            tips: look.tooltips,
            tip_keys: look.tooltip_keys,
        }
    }

    /// The colour of a clip of this kind; `media` tells videos, pictures and sound apart.
    pub fn clip(&self, source: &Source, media: Option<MediaKind>, on_audio_track: bool) -> Color32 {
        let c = &self.clip;
        match source {
            _ if on_audio_track => c.sound,
            Source::Media { .. } if media == Some(MediaKind::Image) => c.image,
            Source::Media { .. } if media == Some(MediaKind::Audio) => c.sound,
            Source::Media { .. } => c.video,
            Source::Text(_) => c.text,
            Source::Solid { .. } => c.solid,
            Source::Hide { .. } => c.hide,
            Source::Adjustment => c.adjustment,
            Source::Sequence { .. } => c.sequence,
        }
    }

    /// The colour of a label people give to clips, media and markers; None = no label.
    pub fn label(&self, l: Label) -> Option<Color32> {
        Some(hex(match l {
            Label::None => return None,
            Label::Red => 0xd2524c,
            Label::Orange => 0xd9803a,
            Label::Yellow => 0xcfae3b,
            Label::Green => 0x4fa564,
            Label::Teal => 0x369e98,
            Label::Blue => 0x4a80d6,
            Label::Purple => 0x8568cf,
            Label::Pink => 0xc7649b,
            Label::Gray => 0x878d99,
        }))
    }

    /// A wash of the accent for what is selected.
    pub fn selected(&self) -> Color32 {
        mix(self.panel, self.accent, 0.26)
    }

    /// The colour of a level in dB on meters: calm up to -12, amber up to -3, then red.
    pub fn level(&self, db: f32) -> Color32 {
        if db >= -3.0 {
            self.error
        } else if db >= -12.0 {
            self.warn
        } else {
            self.good
        }
    }
}

/// A colour of the project model as one to draw with.
pub fn color(c: qedit_core::Color) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r, c.g, c.b, c.a)
}

/// From a to b, t = 0..1.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, t)
}

/// How bright a colour looks, 0..1.
pub fn luma(c: Color32) -> f32 {
    (0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32) / 255.0
}

/// The theme in use.
pub fn theme(ui: &Ui) -> Arc<Theme> {
    of(ui.ctx())
}

/// The theme in use, where there is only a context.
pub fn of(ctx: &Context) -> Arc<Theme> {
    static DEFAULT: LazyLock<Arc<Theme>> = LazyLock::new(Default::default);
    ctx.data(|d| d.get_temp(Id::unique("theme"))).unwrap_or_else(|| DEFAULT.clone())
}

static SEMIBOLD: LazyLock<FontFamily> = LazyLock::new(|| FontFamily::Name("semibold".into()));

/// Normal text.
pub fn body() -> FontId {
    FontId::proportional(12.5)
}
/// Labels and secondary text.
pub fn small() -> FontId {
    FontId::proportional(11.0)
}
/// Titles and the active tab.
pub fn bold(size: f32) -> FontId {
    FontId::new(size, SEMIBOLD.clone())
}
/// Code and paths.
pub fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}

/// Puts the choices of `look` into effect: colours, sizes, fonts and the style of egui's own widgets.
pub fn apply(ctx: &Context, look: &Look) {
    let t = Theme::new(look);
    if ctx.data(|d| d.get_temp::<bool>(Id::unique("fonts"))).is_none() {
        set_fonts(ctx);
        ctx.data_mut(|d| d.insert_temp(Id::unique("fonts"), true));
    }
    ctx.options_mut(|o| {
        o.zoom_with_keyboard = false; // Ctrl and +/- belong to the timeline
        o.input_options.surrender_focus_on = egui::SurrenderFocusOn::Presses;
    });
    ctx.set_theme(egui::Theme::Dark);
    ctx.set_zoom_factor(look.scale.clamp(0.7, 2.5));
    let mut style = egui::Style { animation_time: t.anim, explanation_tooltips: false, ..Default::default() };
    style.text_styles = [
        (TextStyle::Small, small()),
        (TextStyle::Body, body()),
        (TextStyle::Button, body()),
        (TextStyle::Heading, bold(15.0)),
        (TextStyle::Monospace, mono(12.0)),
    ]
    .into();
    let s = &mut style.spacing;
    s.item_spacing = vec2(6.0, 4.0);
    s.button_padding = vec2(10.0, 3.0);
    s.interact_size = vec2(24.0, t.row);
    s.window_margin = Margin::same(12);
    s.menu_margin = Margin::same(4);
    s.menu_spacing = 2.0;
    s.menu_width = 420.0;
    s.tooltip_width = 300.0;
    s.combo_height = 320.0;
    s.icon_width = 14.0;
    s.icon_width_inner = 8.0;
    s.text_edit_width = 160.0;
    s.slider_rail_height = 3.0;
    s.scroll = egui::style::ScrollStyle {
        bar_width: 9.0,
        floating_width: 4.0,
        floating_allocated_width: 0.0,
        bar_inner_margin: 2.0,
        bar_outer_margin: 1.0,
        handle_min_length: 28.0,
        ..egui::style::ScrollStyle::floating()
    };
    let i = &mut style.interaction;
    i.tooltip_delay = if look.tooltips { look.tooltip_delay.clamp(0.0, 5.0) } else { 1e6 };
    i.tooltip_grace_time = 0.25;
    i.show_tooltips_only_when_still = true;
    i.selectable_labels = false;
    i.resize_grab_radius_side = 4.0;
    let v = &mut style.visuals;
    *v = egui::Visuals::dark();
    v.panel_fill = t.panel;
    v.window_fill = t.popup;
    v.window_stroke = Stroke::new(1.0, t.line);
    v.window_corner_radius = RADIUS_BIG;
    v.menu_corner_radius = RADIUS_BIG;
    v.window_shadow = shadow(28, 110);
    v.popup_shadow = shadow(16, 90);
    v.extreme_bg_color = t.input;
    v.text_edit_bg_color = Some(t.input);
    v.faint_bg_color = t.line_soft;
    v.hyperlink_color = t.accent;
    v.warn_fg_color = t.warn;
    v.error_fg_color = t.error;
    v.weak_text_color = Some(t.dim);
    v.selection.bg_fill = mix(t.input, t.accent, 0.45);
    v.selection.stroke = Stroke::new(1.0, t.accent);
    v.text_cursor.stroke = Stroke::new(1.5, t.accent);
    v.disabled_alpha = 0.4;
    v.slider_trailing_fill = true;
    v.widgets.noninteractive = widget(t.panel, t.line, t.text);
    v.widgets.inactive = widget(t.control, Color32::TRANSPARENT, t.text);
    v.widgets.hovered = widget(t.hover, Color32::TRANSPARENT, t.text);
    v.widgets.active = widget(t.pressed, Color32::TRANSPARENT, Color32::WHITE);
    v.widgets.open = widget(t.pressed, Color32::TRANSPARENT, t.text);
    ctx.set_style_of(egui::Theme::Dark, style.clone());
    ctx.set_style_of(egui::Theme::Light, style);
    ctx.data_mut(|d| d.insert_temp(Id::unique("theme"), Arc::new(t)));
}

fn shadow(blur: u8, alpha: u8) -> Shadow {
    Shadow { offset: [0, 4], blur, spread: 0, color: Color32::from_black_alpha(alpha) }
}

fn widget(fill: Color32, line: Color32, text: Color32) -> egui::style::WidgetVisuals {
    egui::style::WidgetVisuals {
        bg_fill: fill,
        weak_bg_fill: fill,
        bg_stroke: Stroke::new(1.0, line),
        corner_radius: RADIUS,
        fg_stroke: Stroke::new(1.0, text),
        expansion: 0.0,
    }
}

fn windows_font(file: &str) -> PathBuf {
    let windows = std::env::var_os("WINDIR").map_or_else(|| PathBuf::from("C:/Windows"), PathBuf::from);
    windows.join("Fonts").join(file)
}

/// The fonts of Windows; what they lack (other scripts, symbols) is looked for when it is first shown.
fn set_fonts(ctx: &Context) {
    let mut fonts = FontDefinitions::empty();
    for (family, files) in [
        (FontFamily::Proportional, ["segoeui.ttf", "tahoma.ttf", "arial.ttf"]),
        (SEMIBOLD.clone(), ["seguisb.ttf", "segoeuib.ttf", "arialbd.ttf"]),
        (FontFamily::Monospace, ["CascadiaMono.ttf", "consola.ttf", "cour.ttf"]),
    ] {
        let found = files.iter().find_map(|f| Some((*f, std::fs::read(windows_font(f)).ok()?)));
        if let Some((name, data)) = found {
            fonts.font_data.insert(name.into(), Arc::new(FontData::from_owned(data)));
            fonts.families.insert(family, vec![name.into()]);
        } else {
            log::error!("no font for {family:?}");
        }
    }
    ctx.set_fonts(fonts);
    ctx.set_font_providers(vec![Arc::new(fallback)]);
}

/// The first of Windows' fonts that has the character; egui asks once for each.
fn fallback(request: &FallbackRequest<'_>) -> Option<FontInsert> {
    let c = request.cluster.chars().next()?;
    let files: &[&str] = match c as u32 {
        0x0e00..=0x0eff | 0x1780..=0x17ff => &["LeelawUI.ttf"],
        0x0900..=0x0dff => &["Nirmala.ttc", "Nirmala.ttf"],
        0x1000..=0x109f => &["mmrtext.ttf"],
        0x1200..=0x137f | 0x07c0..=0x07ff | 0x2d30..=0x2d7f => &["ebrima.ttf"],
        0x13a0..=0x167f => &["gadugi.ttf"],
        0x1100..=0x11ff | 0x3130..=0x318f | 0xac00..=0xd7ff => &["malgun.ttf"],
        0x2e80..=0x312f | 0x3190..=0x9fff | 0xf900..=0xfaff | 0xff00..=0xffef => {
            &["YuGothM.ttc", "msyh.ttc", "msjh.ttc", "simsun.ttc", "malgun.ttf"]
        }
        0x20000..=0x3ffff => &["simsunb.ttf", "msyh.ttc"],
        0x1f000..=0x1faff => &["seguiemj.ttf", "seguisym.ttf"],
        _ => &["seguisym.ttf", "seguiemj.ttf", "segoeui.ttf", "arial.ttf", "seguihis.ttf"],
    };
    files.iter().find_map(|name| {
        let data = std::fs::read(windows_font(name)).ok()?;
        rustybuzz::ttf_parser::Face::parse(&data, 0).ok()?.glyph_index(c)?;
        Some(FontInsert { name: name.to_string(), data: FontData::from_owned(data), families: vec![] })
    })
}

/// Room around the content of popups and dialogs.
pub fn popup_frame(t: &Theme) -> egui::Frame {
    egui::Frame::new()
        .fill(t.popup)
        .stroke(Stroke::new(1.0, t.line))
        .corner_radius(RADIUS_BIG)
        .shadow(shadow(16, 90))
        .inner_margin(Margin::same(10))
}

/// The frame of a dialog.
pub fn dialog_frame(t: &Theme) -> egui::Frame {
    popup_frame(t).shadow(shadow(40, 130)).inner_margin(Margin::same(0)).corner_radius(CornerRadius::same(8))
}

/// Points a galley of this size needs to sit in the middle of a row.
pub fn middle(outer: egui::Rect, size: Vec2) -> egui::Pos2 {
    outer.center() - size / 2.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_text_can_be_read() {
        let light = |c: Color32| {
            let part = |v: u8| ((v as f32 / 255.0 + 0.055) / 1.055).powf(2.4);
            0.2126 * part(c.r()) + 0.7152 * part(c.g()) + 0.0722 * part(c.b())
        };
        let contrast =
            |a: Color32, b: Color32| (light(a).max(light(b)) + 0.05) / (light(a).min(light(b)) + 0.05);
        for (theme, name) in Variant::ALL {
            let t = Theme::new(&Look { theme: *theme, ..Default::default() });
            for (text, least) in [(t.text, 10.0), (t.dim, 6.0), (t.faint, 4.3)] {
                for behind in [t.window, t.panel, t.header] {
                    let c = contrast(text, behind);
                    assert!(c >= least, "{name:?}: {text:?} on {behind:?} has {c}");
                }
            }
            assert!(contrast(t.on_accent, t.accent_fill) >= 4.3, "{name:?}");
        }
    }

    use crate::settings::Look;

    #[test]
    fn text_is_readable_in_every_variant() {
        for (theme, name) in Variant::ALL {
            let t = Theme::new(&Look { theme: *theme, ..Look::default() });
            let contrast = |a, b| {
                let l = |c: Color32| {
                    let f = |v: u8| ((v as f32 / 255.0 + 0.055) / 1.055).powf(2.4);
                    0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b()) + 0.05
                };
                let (a, b): (f32, f32) = (l(a), l(b));
                a.max(b) / a.min(b)
            };
            for back in [t.panel, t.header, t.popup, t.control, t.input] {
                assert!(contrast(t.text, back) > 7.0, "{name}: text");
                assert!(contrast(t.dim, back) > 4.0, "{name}: dim {}", contrast(t.dim, back));
            }
        }
        for (accent, name) in ACCENTS {
            let t = Theme::new(&Look { accent: *accent, ..Look::default() });
            assert!(luma(t.on_accent) - luma(t.accent_fill) > 0.42, "{name}");
        }
    }
}
