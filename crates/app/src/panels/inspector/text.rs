//! Everything about the look of titles and captions. The captions panel uses [`text_controls`] too.
use crate::App;
use crate::commands;
use crate::icons::Icon;
use crate::theme::{self, theme};
use crate::widgets as w;
use egui::{Align, Rect, TextureHandle, TextureOptions, Ui, pos2, vec2};
use qedit_core::{Align as TextAlign, ClipId, Color, Meta, Text, TextAnim, Unit};
use qedit_render::text::FontInfo;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use crate::panels::titles;
use qedit_core::captions;

/// The installed fonts, once they have been read; the first call starts reading them in the background.
fn fonts(app: &mut App) -> Option<&'static [FontInfo]> {
    static LIST: OnceLock<Vec<FontInfo>> = OnceLock::new();
    static ASKED: OnceLock<()> = OnceLock::new();
    if LIST.get().is_none() && ASKED.set(()).is_ok() {
        app.jobs.quietly(
            |_| Ok(qedit_render::text_engine().fonts()),
            |_, result| {
                if let Ok(list) = result {
                    let _ = LIST.set(list);
                }
            },
        );
    }
    LIST.get().map(Vec::as_slice)
}

/// A few letters in a font, as a texture.
fn sample(ui: &Ui, font: &str, text: &str, height: f32) -> Option<TextureHandle> {
    type Kept = Arc<parking_lot::Mutex<HashMap<(String, u32), Option<TextureHandle>>>>;
    let id = egui::Id::unique("font samples");
    let kept = ui.ctx().data_mut(|d| d.get_temp_mut_or_default::<Kept>(id).clone());
    let px = (height * ui.ctx().pixels_per_point()).round() as u32;
    let mut kept = kept.lock();
    kept.entry((font.to_owned(), px))
        .or_insert_with(|| {
            let p = qedit_render::text_engine().sample(font, text, px as f64);
            (p.width > 0 && p.height > 0).then(|| {
                let size = [p.width as usize, p.height as usize];
                let image = egui::ColorImage::from_rgba_premultiplied(size, &p.rgba);
                ui.ctx().load_texture("font sample", image, TextureOptions::LINEAR)
            })
        })
        .clone()
}

fn font_menu(app: &mut App, ui: &mut Ui, now: &str, width: f32) -> Option<String> {
    let Some(list) = fonts(app) else {
        w::spinner(ui, 16.0);
        return None;
    };
    let kept = &app.ui.inspector;
    let mut order: Vec<usize> = vec![];
    for name in kept.favourite_fonts.iter().chain(&kept.recent_fonts) {
        order.extend(list.iter().position(|f| &f.name == name).filter(|i| !order.contains(i)));
    }
    let top = order.len();
    let rest: Vec<usize> = (0..list.len()).filter(|i| !order.contains(i)).collect();
    order.extend(rest);
    let favourites = kept.favourite_fonts.clone();
    let selected = order.iter().position(|&i| list[i].name == now);
    let picked = w::Combo::new(now).name("Font").width(width).search("Search fonts").show_with(
        ui,
        selected,
        order.len(),
        |i| list[order[i]].name.clone(),
        |ui, i, rect| {
            let t = theme(ui);
            let f = &list[order[i]];
            let (name, shown) = w::cut_left(rect, rect.width() * 0.64);
            let name = if favourites.contains(&f.name) {
                let (star, name) = w::cut_left(name, 18.0);
                let at = Rect::from_center_size(star.center() - vec2(2.0, 0.0), vec2(12.0, 12.0));
                w::icon_at(ui.painter(), Icon::Star, at, t.warn);
                name
            } else {
                name
            };
            if i == top && top > 0 {
                ui.painter().hline(rect.x_range(), rect.top(), (1.0, t.line));
            }
            w::text_in(ui.painter(), name, f.name.as_str(), theme::body(), t.text, Align::Min);
            if let Some(tex) = sample(ui, &f.name, &f.sample, rect.height() * 0.8) {
                let size = tex.resolution_vec2() / ui.ctx().pixels_per_point();
                let size = size * (shown.width() / size.x).min(1.0);
                let at = Rect::from_min_size(pos2(shown.right() - size.x, shown.center().y - size.y / 2.0), size);
                let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                ui.painter().image(tex.id(), at, all, t.text);
            }
        },
    );
    let name = picked.map(|i| list[order[i]].name.clone())?;
    let recent = &mut app.ui.inspector.recent_fonts;
    recent.retain(|f| *f != name);
    recent.insert(0, name.clone());
    recent.truncate(5);
    Some(name)
}

struct Controls<'a> {
    app: &'a mut App,
    ids: &'a [ClipId],
    lead: Text,
}

impl Controls<'_> {
    fn apply(&mut self, label: &str, f: impl Fn(&mut Text)) {
        let ids = self.ids;
        self.app.ed.edit(label, |p| {
            for &id in ids {
                if let Some(t) = p.seq_mut().clip_mut(id).and_then(|c| c.text_mut()) {
                    f(t);
                }
            }
        });
    }
    fn drag(&mut self, e: &w::Edit, label: &str, f: impl Fn(&mut Text)) {
        let ids = self.ids;
        self.app.change(e, label, |p| {
            for &id in ids {
                if let Some(t) = p.seq_mut().clip_mut(id).and_then(|c| c.text_mut()) {
                    f(t);
                }
            }
        });
    }
    fn mixed<V: PartialEq>(&self, get: impl Fn(&Text) -> V) -> bool {
        let s = self.app.ed.project().seq();
        let first = get(&self.lead);
        self.ids.iter().filter_map(|&id| s.clip(id)?.text()).any(|t| get(t) != first)
    }
    fn number(&mut self, ui: &mut Ui, label: &str, meta: Meta, get: fn(&Text) -> f64, set: fn(&mut Text, f64)) {
        let default = get(&Text::default());
        let mut v = get(&self.lead);
        let mixed = self.mixed(get);
        let meta = Meta { default, ..meta };
        let (r, _) = w::Row::new(label).changed(mixed || v != default).show(ui, |ui| {
            let e = w::slider_mixed(ui, &mut v, &meta, mixed);
            self.drag(&e, &format!("Change {}", label.to_lowercase()), |t| set(t, v));
        });
        if r.double_clicked() {
            self.apply("Reset", |t| set(t, default));
        }
    }
    fn color(&mut self, ui: &mut Ui, label: &str, get: fn(&Text) -> Color, set: fn(&mut Text, Color)) {
        let mut c = get(&self.lead);
        let e = w::row(ui, label, |ui| w::swatch(ui, &mut c, label, true));
        self.drag(&e, &format!("Change {}", label.to_lowercase()), |t| set(t, c));
    }
    fn check(&mut self, ui: &mut Ui, text: &str, get: fn(&Text) -> bool, set: fn(&mut Text, bool)) {
        let mut on = get(&self.lead);
        if w::check(ui, &mut on, text).changed() {
            self.apply(text, |t| set(t, on));
        }
    }
    fn anim(&mut self, ui: &mut Ui, label: &str, get: fn(&Text) -> TextAnim, set: fn(&mut Text, TextAnim)) {
        let mut a = get(&self.lead);
        w::row(ui, label, |ui| {
            if w::combo(ui, &mut a, &TextAnim::ALL).changed() {
                self.apply("Change animation", |t| set(t, a));
            }
        });
    }
}

fn percent(min: f64, max: f64) -> Meta {
    Meta { unit: Unit::Percent, ..w::number(min, min, max) }
}

/// The controls for the text clips `clips`: the first one is shown, a change goes to all (the words themselves can
/// only be typed for one clip at a time).
pub fn text_controls(app: &mut App, ui: &mut Ui, clips: &[ClipId]) {
    let s = app.ed.project().seq();
    let Some(lead) = clips.iter().find_map(|&id| s.clip(id)?.text()).cloned() else { return };
    let mut c = Controls { app, ids: clips, lead };

    if let [id] = *clips {
        let mut words = c.lead.text.clone();
        let r = w::text_area(ui, &mut words, "Type the text", 3);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Text"));
        // a title just added: typing replaces its placeholder
        if c.app.ui.titles.type_into.take_if(|x| *x == id).is_some() {
            r.request_focus();
            let mut state = egui::TextEdit::load_state(ui.ctx(), r.id).unwrap_or_default();
            let at = |i| egui::text::CCursor::new(egui::text::CharIndex(i));
            let all = egui::text::CCursorRange::two(at(0), at(words.chars().count()));
            state.cursor.set_char_range(Some(all));
            egui::TextEdit::store_state(ui.ctx(), r.id, state);
        }
        if r.changed() {
            c.app.ed.begin("Type text");
            c.app.ed.restart();
            c.app.ed.live(|p| captions::set_text(p, id, &words));
        }
        if r.lost_focus() {
            c.app.ed.end();
        }
    } else {
        w::note(ui, "Select one clip to change its words. Everything below applies to all.");
    }

    w::Section::new("Style").show(ui, |ui| {
        let styles = titles::styles(c.app);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 6.0);
            let wide = ((ui.available_width() - 8.0) / 3.0).clamp(60.0, 104.0).floor();
            for style in styles {
                let look = Text { text: "Ag".into(), size: 14.0, ..style.text.clone() };
                if titles::tile(ui, &style.name, &look, vec2(wide, 52.0), false, false).clicked() {
                    let ids = c.ids;
                    c.app.ed.edit("Change text style", |p| captions::apply_style(p, ids, &style, false));
                }
            }
        });
        commands::cmd_text_button(ui, c.app, "style-save", "Save this style");
    });

    w::Section::new("Font").id("text-font").show(ui, |ui| {
        let now = c.lead.font.clone();
        w::row(ui, "Font", |ui| {
            let starred = c.app.ui.inspector.favourite_fonts.contains(&now);
            let width = (ui.available_width() - 28.0).max(60.0);
            if let Some(name) = font_menu(c.app, ui, &now, width) {
                c.apply("Change font", |t| t.font = name.clone());
            }
            let tip = if starred { "Remove from favourite fonts" } else { "Add to favourite fonts" };
            if w::IconBtn::new(Icon::Star, tip).small().on(starred).show(ui).clicked() {
                let all = &mut c.app.ui.inspector.favourite_fonts;
                if starred {
                    all.retain(|f| *f != now);
                } else {
                    all.push(now.clone());
                }
            }
        });
        c.number(ui, "Size", Meta { decimals: 1, step: 0.5, ..percent(1.0, 50.0) }, |t| t.size, |t, v| t.size = v);
        c.color(ui, "Colour", |t| t.color, |t, v| t.color = v);
        let mut align = c.lead.align;
        w::row(ui, "Align", |ui| {
            let items = [(TextAlign::Left, "Left"), (TextAlign::Center, "Centre"), (TextAlign::Right, "Right")];
            if w::segmented(ui, &mut align, &items).changed() {
                c.apply("Align text", |t| t.align = align);
            }
        });
        w::row(ui, "", |ui| {
            c.check(ui, "All capitals", |t| t.upper, |t, v| t.upper = v);
            c.check(ui, "Underline", |t| t.underline, |t, v| t.underline = v);
        });
        c.number(ui, "Line height", percent(50.0, 250.0), |t| t.line_height, |t, v| t.line_height = v);
        c.number(ui, "Letter spacing", percent(-20.0, 100.0), |t| t.spacing, |t, v| t.spacing = v);
        c.number(ui, "Wrap width", percent(0.0, 100.0), |t| t.wrap, |t, v| t.wrap = v);
        super::caption(ui, "Wrap width 0 breaks lines only where you do.");
    });

    w::Section::new("Outline and shadow").show(ui, |ui| {
        c.number(ui, "Outline", percent(0.0, 40.0), |t| t.outline, |t, v| t.outline = v);
        c.color(ui, "Outline colour", |t| t.outline_color, |t, v| t.outline_color = v);
        c.number(ui, "Shadow", percent(0.0, 40.0), |t| t.shadow, |t, v| t.shadow = v);
        c.color(ui, "Shadow colour", |t| t.shadow_color, |t, v| t.shadow_color = v);
    });

    w::Section::new("Box behind").closed().changed(c.lead.box_opacity > 0.0).show(ui, |ui| {
        c.number(ui, "Box opacity", percent(0.0, 100.0), |t| t.box_opacity, |t, v| t.box_opacity = v);
        c.color(ui, "Box colour", |t| t.box_color, |t, v| t.box_color = v);
        c.number(ui, "Round corners", percent(0.0, 100.0), |t| t.box_round, |t, v| t.box_round = v);
    });

    w::Section::new("Spoken word").closed().changed(c.lead.highlight).show(ui, |ui| {
        w::row(ui, "", |ui| c.check(ui, "Highlight the word being said", |t| t.highlight, |t, v| t.highlight = v));
        c.color(ui, "Highlight colour", |t| t.highlight_color, |t, v| t.highlight_color = v);
        w::row(ui, "", |ui| c.check(ui, "As a box behind it", |t| t.highlight_box, |t, v| t.highlight_box = v));
    });

    w::Section::new("Animation").id("text-animation").show(ui, |ui| {
        let speed = || Meta { default: 100.0, soft_max: 300.0, ..percent(10.0, 1000.0) };
        c.anim(ui, "Comes in", |t| t.anim_in, |t, v| t.anim_in = v);
        if c.lead.anim_in != TextAnim::None {
            c.number(ui, "Speed in", speed(), |t| t.in_speed, |t, v| t.in_speed = v);
        }
        c.anim(ui, "Leaves", |t| t.anim_out, |t, v| t.anim_out = v);
        if c.lead.anim_out != TextAnim::None {
            c.number(ui, "Speed out", speed(), |t| t.out_speed, |t, v| t.out_speed = v);
        }
    });
}
