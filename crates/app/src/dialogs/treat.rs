//! Styles for the sound of clips: slowed + reverb, sped up, muffled and so on, and muffled until the playhead.
use crate::icons::Icon;
use crate::{App, Cmd};
use qedit_core::{ClipId, TREATMENTS, Time, TrackKind, clear_at, edit, treat, treatment_of};

/// The sounds among the selected clips; a selected picture counts through its linked sound.
fn sounds(app: &App) -> Vec<ClipId> {
    let seq = app.ed.project().seq();
    let mut ids = edit::linked(seq, app.sel.clips.as_slice());
    ids.retain(|&id| seq.find(id).is_some_and(|(r, _)| r.kind == TrackKind::Audio));
    ids
}

fn has_sound(app: &App) -> bool {
    app.start.is_none() && !sounds(app).is_empty()
}

/// Gives the sounds the style number `i`.
pub(crate) fn apply(app: &mut App, ids: &[ClipId], i: usize) {
    let t = &TREATMENTS[i];
    let label = if i == 0 { "Remove sound style".to_owned() } else { format!("Sound style: {}", t.name) };
    app.ed.edit(&label, |p| treat(p, ids, t));
}

fn is(app: &App, i: usize) -> bool {
    let ids = sounds(app);
    !ids.is_empty() && ids.iter().all(|&id| app.ed.project().seq().clip(id).and_then(treatment_of) == Some(i))
}

/// Muffled up to the playhead, clear from there.
pub(crate) fn clear_here(app: &mut App, ids: &[ClipId]) {
    let (at, before) = (app.playhead, app.ed.revision());
    app.ed.edit("Muffled until the playhead", |p| clear_at(p, ids, at, Time::from_secs(0.06)));
    if app.ed.revision() == before {
        app.toasts.info("Put the playhead inside the sound first, where it should become clear.");
    }
}

macro_rules! styles {
    ($($i:literal $id:literal $icon:ident;)*) => {
        /// One command for each style, and the one that clears a muffled sound.
        pub const CMDS: &[Cmd] = &[
            $(Cmd {
                id: $id,
                name: TREATMENTS[$i].name,
                help: TREATMENTS[$i].help,
                menu: "Clip/Sound/Style",
                at: 730 + $i,
                icon: Some(Icon::$icon),
                on: has_sound,
                checked: Some(|app| is(app, $i)),
                run: |app| {
                    let ids = sounds(app);
                    apply(app, &ids, $i)
                },
                ..Cmd::NEW
            },)*
            Cmd {
                id: "muffled-until-here",
                name: "Muffled until the playhead",
                help: "Muffles the sound up to the playhead and lets it be clear from there on. Put the playhead on the drop.",
                menu: "Clip/Sound",
                at: 705,
                icon: Some(Icon::Curve),
                on: has_sound,
                run: |app| {
                    let ids = sounds(app);
                    clear_here(app, &ids)
                },
                ..Cmd::NEW
            },
        ];
    };
}

styles! {
    0 "sound-style-none" Reset;
    1 "sound-slowed-reverb" Waveform;
    2 "sound-sped-up" Waveform;
    3 "sound-muffled" Waveform;
    4 "sound-phone" Waveform;
    5 "sound-bass-boosted" Waveform;
    6 "sound-big-hall" Waveform;
    7 "sound-echo" Waveform;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;
    use qedit_core::Prop;

    #[test]
    fn every_style_has_its_command() {
        assert_eq!(CMDS.len(), TREATMENTS.len() + 1);
        let mut app = testing::app(testing::sample());
        let id = (app.ed.project().seq().audio.iter().flat_map(|t| &t.clips).next()).unwrap().id;
        app.sel.clips.only(id);
        for (i, c) in CMDS[..TREATMENTS.len()].iter().enumerate() {
            assert!((c.on)(&app));
            (c.run)(&mut app);
            assert!((c.checked.unwrap())(&app), "{}", c.id);
            assert_eq!(app.ed.project().seq().clip(id).and_then(treatment_of), Some(i));
        }
        (CMDS[0].run)(&mut app);
        let c = app.ed.project().seq().clip(id).unwrap().clone();
        app.seek(c.start + c.dur.scale(0.5));
        clear_here(&mut app, &[id]);
        let c = app.ed.project().seq().clip(id).unwrap();
        assert!(c.get(Prop::Muffle, c.start) > 50.0 && c.get(Prop::Muffle, c.end()) == 0.0);
    }
}
