//! The effects of the selected clips, one section each, in the order they are applied.
use super::keys::{self, Num};
use crate::App;
use crate::drag::{self, Drag};
use crate::icons::Icon;
use crate::panels::{Panel, effects as library};
use crate::widgets as w;
use egui::{Rect, Stroke, Ui};
use qedit_core::{Clip, ClipId, Effect, EffectKind, Preset};

fn each(app: &mut App, ids: &[ClipId], label: &str, f: impl Fn(&mut Clip)) {
    app.ed.edit(label, |p| {
        for &id in ids {
            if let Some(c) = p.seq_mut().clip_mut(id) {
                f(c);
            }
        }
    });
}

/// The effect at `i` if it is of this kind.
fn same(c: &mut Clip, i: usize, kind: EffectKind) -> Option<&mut Effect> {
    c.effects.get_mut(i).filter(|e| e.kind == kind)
}

/// Moves effect `from` to the place `to`.
fn reorder(c: &mut Clip, from: usize, to: usize) {
    if from < c.effects.len() && to < c.effects.len() {
        let e = c.effects.remove(from);
        c.effects.insert(to, e);
    }
}

#[derive(Clone, Copy)]
enum Do {
    Move(usize, usize),
    Remove(usize),
    CopyToOthers(usize),
    Save(usize),
}

fn add_menu(app: &mut App, ui: &mut Ui) {
    let mut group = "";
    for m in qedit_core::EFFECTS {
        if m.group == group {
            continue;
        }
        group = m.group;
        w::submenu(ui, None, group, |ui| {
            for m in qedit_core::EFFECTS.iter().filter(|x| x.group == m.group) {
                if w::menu_item(ui, None, m.name) {
                    let effects = vec![Effect::new(m.kind)];
                    let look = Preset { name: m.name.into(), effects, ..Preset::default() };
                    library::apply(app, &look);
                    ui.close();
                }
            }
        });
    }
}

/// The effects page.
pub(super) fn show(app: &mut App, ui: &mut Ui, ids: &[ClipId]) {
    let s = app.ed.project().seq();
    let Some(lead) = ids.first().and_then(|&id| s.clip(id)).cloned() else { return };
    let area = ui.max_rect();
    ui.horizontal(|ui| {
        let r = w::Btn::new("Add effect").icon(Icon::Plus).arrow().show(ui);
        w::menu_below(&r, |ui| add_menu(app, ui));
        if w::Btn::new("Library").icon(Icon::Effects).quiet().show(ui).clicked() {
            app.dock.show_panel(Panel::Effects);
        }
    });
    if lead.effects.is_empty() {
        ui.add_space(6.0);
        w::note(ui, "No effects. Add one here, or drag one from the library onto the clip.");
    }

    let mut todo = None;
    let mut heads: Vec<Rect> = vec![];
    let mut dragged = None;
    for (i, e) in lead.effects.iter().enumerate() {
        let m = e.kind.meta();
        let mut on = e.on;
        let changed = *e != Effect { on: e.on, file: e.file.clone(), ..Effect::new(e.kind) };
        let id = format!("fx{i}-{}", m.name);
        let out = w::Section::new(m.name).id(&id).changed(changed).switch(&mut on).show(ui, |ui| {
            for (p, meta) in m.params.iter().enumerate() {
                keys::number(app, ui, ids, Num::Fx(i, e.kind, p), meta.name);
            }
            if let Some(mut color) = e.color {
                let edit = w::row(ui, "Colour", |ui| w::swatch(ui, &mut color, "Effect colour", false));
                app.change(&edit, "Change effect colour", |p| {
                    for &id in ids {
                        if let Some(x) = p.seq_mut().clip_mut(id).and_then(|c| same(c, i, e.kind)) {
                            x.color = Some(color);
                        }
                    }
                });
            }
            if m.file {
                let name = e.file.as_ref().and_then(|f| f.file_name());
                let name = name.map_or_else(|| "Choose a .cube file".into(), |n| n.to_string_lossy().into_owned());
                w::row(ui, "File", |ui| {
                    if w::Btn::new(&name).icon(Icon::Lut).small().show(ui).clicked() {
                        let ids = ids.to_vec();
                        let kind = e.kind;
                        app.ask_open("lut", "Choose a LUT", &[("LUT", &["cube"])], move |app, files| {
                            let file = files.into_iter().next();
                            each(app, &ids, "Choose LUT", |c| {
                                if let Some(x) = same(c, i, kind) {
                                    x.file = file.clone();
                                }
                            });
                        });
                    }
                });
            }
            ui.horizontal(|ui| {
                w::right(ui, |ui| {
                    let n = lead.effects.len();
                    for (icon, name, enabled, what) in [
                        (Icon::Trash, "Remove effect", true, Do::Remove(i)),
                        (Icon::Save, "Save as preset", true, Do::Save(i)),
                        (Icon::ArrowDown, "Move down", i + 1 < n, Do::Move(i, i + 1)),
                        (Icon::ArrowUp, "Move up", i > 0, Do::Move(i, i.saturating_sub(1))),
                    ] {
                        if w::IconBtn::new(icon, name).small().enabled(enabled).show(ui).clicked() {
                            todo = Some(what);
                        }
                    }
                });
            });
        });
        if out.switched {
            each(app, ids, "Switch effect", |c| {
                if let Some(x) = same(c, i, e.kind) {
                    x.on = on;
                }
            });
        }
        if out.reset {
            each(app, ids, "Reset effect", |c| {
                if let Some(x) = same(c, i, e.kind) {
                    *x = Effect { on: x.on, file: x.file.take(), ..Effect::new(x.kind) };
                }
            });
        }
        if out.header.dragged() {
            dragged = Some(i);
        }
        if out.header.drag_stopped()
            && let Some(at) = ui.input(|x| x.pointer.latest_pos())
        {
            // above the middle of a header = before that effect
            let before = heads.iter().position(|h| at.y < h.center().y);
            let to = before.unwrap_or_else(|| {
                let below = at.y > out.header.rect.center().y;
                if below { lead.effects.len() - 1 } else { i }
            });
            todo = Some(Do::Move(i, if to > i { to - 1 } else { to }));
        }
        heads.push(out.header.rect);
        out.header.context_menu(|ui| {
            let n = lead.effects.len();
            for (text, icon, enabled, what) in [
                ("Move up", Icon::ArrowUp, i > 0, Do::Move(i, i.saturating_sub(1))),
                ("Move down", Icon::ArrowDown, i + 1 < n, Do::Move(i, i + 1)),
                ("Copy to the other selected clips", Icon::Copy, ids.len() > 1, Do::CopyToOthers(i)),
                ("Save as preset", Icon::Save, true, Do::Save(i)),
                ("Remove", Icon::Trash, true, Do::Remove(i)),
            ] {
                if w::MenuItem::new(text).icon(icon).enabled(enabled).show(ui).clicked() {
                    todo = Some(what);
                    ui.close();
                }
            }
        });
    }
    if dragged.is_some()
        && let Some(at) = ui.input(|x| x.pointer.latest_pos())
        && let Some(h) = heads.iter().min_by(|a, b| (a.top() - at.y).abs().total_cmp(&(b.top() - at.y).abs()))
    {
        let t = crate::theme::theme(ui);
        ui.painter().hline(h.x_range(), h.top() - 2.0, Stroke::new(2.0, t.accent));
    }
    match todo {
        Some(Do::Move(from, to)) if from != to => each(app, ids, "Move effect", |c| reorder(c, from, to)),
        Some(Do::Remove(i)) => {
            let kind = lead.effects[i].kind;
            each(app, ids, "Remove effect", |c| {
                if same(c, i, kind).is_some() {
                    c.effects.remove(i);
                }
            });
        }
        Some(Do::CopyToOthers(i)) => {
            let effect = lead.effects[i].clone();
            each(app, &ids[1..], "Copy effect", |c| c.effects.push(effect.clone()));
        }
        Some(Do::Save(i)) => library::save_effect(app, &lead, i),
        _ => {}
    }
    // effects, looks and presets dragged here from the library
    let rest = area;
    if let Some(d) = drag::over(ui, rest)
        && matches!(*d, Drag::Look(_))
    {
        drag::say(ui, "Add to the selected clip");
    }
    if drag::active(ui.ctx()).is_some_and(|d| matches!(*d, Drag::Look(_)))
        && let Some(Drag::Look(look)) = drag::dropped(ui, rest)
    {
        library::apply(app, &look);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use qedit_core::{Source, Time};

    #[test]
    fn effects_move_within_the_stack() {
        let mut c = Clip::new(ClipId(1), Source::Adjustment, Time::ZERO, Time(10));
        c.effects = [EffectKind::Blur, EffectKind::Glow, EffectKind::Sepia].map(Effect::new).to_vec();
        reorder(&mut c, 2, 0);
        reorder(&mut c, 0, 9);
        let kinds: Vec<_> = c.effects.iter().map(|e| e.kind).collect();
        assert_eq!(kinds, [EffectKind::Sepia, EffectKind::Blur, EffectKind::Glow]);
    }
}
