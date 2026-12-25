//! Everything about the look of titles and captions. The captions panel uses [`text_controls`] too.
use crate::App;
use crate::icons::Icon;
use crate::theme::{self, theme};
use crate::widgets as w;
use egui::{Align, Rect, TextureHandle, TextureOptions, Ui, pos2, vec2};
use qedit_core::{Align as TextAlign, ClipId, Color, Meta, Text, TextAnim, Unit};
use qedit_render::text::{FontInfo, TextEngine};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

/// The engine that draws the font menu's samples.
fn engine() -> &'static TextEngine {
    static ENGINE: OnceLock<TextEngine> = OnceLock::new();
    ENGINE.get_or_init(TextEngine::new)
}

/// The installed fonts, once they have been read; the first call starts reading them in the background.
fn fonts(app: &mut App) -> Option<&'static [FontInfo]> {
    static LIST: OnceLock<Vec<FontInfo>> = OnceLock::new();
    static ASKED: OnceLock<()> = OnceLock::new();
    if LIST.get().is_none() && ASKED.set(()).is_ok() {
        app.jobs.quietly(
            |_| Ok(engine().fonts()),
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
            let p = engine().sample(font, text, px as f64);
            (p.width > 0 && p.height > 0).then(|| {
                let size = [p.width as usize, p.height as usize];
                let image = egui::ColorImage::from_rgba_premultiplied(size, &p.rgba);
                ui.ctx().load_texture("font sample", image, TextureOptions::LINEAR)
            })
        })
        .clone()
}

fn font_menu(app: &mut App, ui: &mut Ui, now: &str) -> Option<String> {
    let Some(list) = fonts(app) else {
        w::spinner(ui, 16.0);
        return None;
    };
    let selected = list.iter().position(|f| f.name == now);
    let picked = w::Combo::new(now).name("Font").search("Search fonts").show_with(
        ui,
        selected,
        list.len(),
        |i| list[i].name.clone(),
        |ui, i, rect| {
            let t = theme(ui);
            let f = &list[i];
            let (name, shown) = w::cut_left(rect, rect.width() * 0.64);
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
    picked.map(|i| list[i].name.clone())
}

/// Ready-made looks of text.
fn built_in() -> Vec<(&'static str, Text)> {
    let base = Text::default();
    let yellow = Color::rgb(255, 214, 10);
    vec![
        ("Outline", base.clone()),
        ("Plain", Text { outline: 0.0, shadow: 6.0, ..base.clone() }),
        ("Boxed", Text { outline: 0.0, box_opacity: 75.0, ..base.clone() }),
        ("Highlight", Text { highlight: true, upper: true, outline: 10.0, ..base.clone() }),
        ("Marker", Text { highlight: true, highlight_box: true, highlight_color: Color::rgb(80, 110, 255), ..base.clone() }),
        ("Yellow", Text { color: yellow, outline: 10.0, anim_in: TextAnim::Pop, ..base }),
    ]
}

/// Takes over the look, not the words.
fn restyle(t: &mut Text, look: &Text) {
    let words = std::mem::take(&mut t.words);
    let text = std::mem::take(&mut t.text);
    let caption = t.caption;
    *t = Text { text, words, caption, ..look.clone() };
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
        if r.changed() {
            c.app.ed.begin("Type text");
            c.app.ed.live(|p| {
                if let Some(t) = p.seq_mut().clip_mut(id).and_then(|c| c.text_mut()) {
                    t.text = words;
                }
            });
        }
        if r.lost_focus() {
            c.app.ed.end();
        }
    } else {
        w::note(ui, "Select one clip to change its words. Everything below applies to all.");
    }

    w::Section::new("Style").show(ui, |ui| {
        let own = c.app.ui.inspector.styles.clone();
        let mut remove = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            for (name, look) in built_in() {
                if w::Btn::new(name).small().show(ui).clicked() {
                    c.apply("Change text style", |t| restyle(t, &look));
                }
            }
            for (i, (name, look)) in own.iter().enumerate() {
                let r = w::Btn::new(name).small().help("Right click to delete this style.").show(ui);
                if r.clicked() {
                    c.apply("Change text style", |t| restyle(t, look));
                }
                r.context_menu(|ui| {
                    if w::MenuItem::new("Delete style").icon(Icon::Delete).danger().show(ui).clicked() {
                        remove = Some(i);
                        ui.close();
                    }
                });
            }
            if w::IconBtn::new(Icon::Plus, "Save this style").small().show(ui).clicked() {
                let name = format!("My style {}", own.len() + 1);
                let look = Text { text: String::new(), words: vec![], ..c.lead.clone() };
                c.app.ui.inspector.styles.push((name, look));
            }
        });
        if let Some(i) = remove {
            c.app.ui.inspector.styles.remove(i);
        }
    });

    w::Section::new("Font").id("text-font").show(ui, |ui| {
        let now = c.lead.font.clone();
        w::row(ui, "Font", |ui| {
            if let Some(name) = font_menu(c.app, ui, &now) {
                c.apply("Change font", |t| t.font = name.clone());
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
        c.anim(ui, "Comes in", |t| t.anim_in, |t, v| t.anim_in = v);
        c.anim(ui, "Leaves", |t| t.anim_out, |t, v| t.anim_out = v);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_style_keeps_the_words() {
        let mut t = Text { text: "Hello".into(), caption: true, ..Text::default() };
        let boxed = built_in().into_iter().find(|s| s.0 == "Boxed").unwrap().1;
        restyle(&mut t, &boxed);
        assert_eq!((t.text.as_str(), t.caption, t.box_opacity), ("Hello", true, 75.0));
    }
}
