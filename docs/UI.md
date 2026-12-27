# Building the interface

How to fill a panel, add commands, settings and dialogs without reading the rest of `crates/app`. The look itself is
described in ARCHITECTURE.md under "Look". Everything gets `app: &mut App`; `use crate::widgets as w;`.

## A panel

One file, `src/panels/<name>.rs`, with these six items. The rest of the program finds them through the table in
`panels/mod.rs`; you only edit your own file. `panels/history.rs` is a small complete example.

```rust
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {                 // app.ui.media
    pub tiles: bool,               // kept from one run to the next by itself
    #[serde(skip)]
    filter: String,                // not kept
}
pub fn show(app: &mut App, ui: &mut Ui)      // the content; `ui` fills the panel, nothing can be drawn outside
pub fn header(app: &mut App, ui: &mut Ui)    // small buttons in the panel's header, from right to left
pub const CMDS: &[Cmd]                       // its commands
pub fn can(app: &App, what: Action) -> bool  // Cut Copy Paste Duplicate Delete SelectAll Deselect Rename: possible?
pub fn act(app: &mut App, what: Action)      // do it (the shortcuts and menu items for these exist already)
```

These common commands go to the panel used last (`app.focus`) if it has things of its own to select, else to the
timeline. Threads and channels belong into `State` with `#[serde(skip)]`. A panel nobody sees needn't work:
`app.dock.is_visible(Panel::Scopes)`. To open one: `app.dock.show_panel(Panel::Inspector)`.

Layout inside a panel: `w::toolbar(ui, |ui| ..)` at the top, then `w::body(ui, "id", |ui| ..)` for sections and rows that
scroll, or `w::list` / `w::tiles`. For exact places cut rectangles, `let (head, rest) = w::cut_top(rect, 30.0)`
(also `cut_bottom`, `cut_left`, `cut_right`), and draw with `w::at(ui, rect, |ui| ..)`.

## Changing the project

`app.ed` (`qedit_core::Editor`) holds it; read with `app.ed.project()` (`&Arc<Project>`, clone it to keep it).

```rust
app.ed.edit("Delete clip", |p| edit::delete(p, ..));                     // in one go = one step in the history
let e = w::slider(ui, &mut v, Prop::Opacity.meta());                     // a control: a drag is one step
app.change(&e, "Change opacity", |p| set(p, v));                         // called for every movement
```

For drags you handle yourself: `app.ed.begin(label)` when they start, `app.ed.restart()` + `app.ed.live(|p| ..)` for every
movement, `app.ed.end()` at the end. Esc calls a drag off: the project is put back and `app.drag_cancelled()` is true
until the button is let go. Labels are written like commands: "Move clip".

`app.sel` is what is selected: `clips` and `media` (`Picked`: `only`, `add`, `toggle`, `set`, `extend`, `lead` = the last
one), `track`, `gap`, `transition`, `marker`. What is deleted drops out by itself. `app.sel.lead(p)` is the clip to show
values of. `app.playhead`, `app.seek(t)`, `app.play()`, `app.pause()`, `app.transport.playing()`, `app.fps()`.

`app.picture(size, part, sharp)` gives the engine's picture as a texture for egui, `app.engine()` the engine itself (snapshots,
statistics); it follows the project, the playhead and the settings by itself (playback.rs). It wakes the interface for every
picture, so nobody has to repaint while playing.

The viewer shows the open sequence through `viewer::shown(app)`: usually the project itself, else a changed copy of it (before
and after side by side, without grades, without the crop that is being edited). What is on screen is `app.shown_picture()`;
`viewer::measured(app)` hands it to the scopes when it is the whole frame. The source viewer has an engine of its own:
`source::open(app, media, at)`. While its panel is the active one (`app.focus`), the commands for playing and marking mean the
source, see `source::instead`.

## Commands

Everything that can be done is a `Cmd` in `CMDS` of the file it belongs to; menus, shortcuts, tooltips, Ctrl+K and the
F1 list follow from that. Fields: `id` ("ripple-delete"), `name` (menu text), `help` (one sentence), `menu` ("Clip" or
"Clip/Speed"; menus: File Edit Add Clip Timeline Mark Captions Playback View Help), `at` (place in the menu, a line where
the hundreds change), `icon`, `keys` (`&["Ctrl+B"]`), `repeat`, `typing` (also in text fields), `on` (possible now?),
`checked` (for on/off), `run`. End with `..Cmd::NEW`. A test fails when ids or keys collide.

```rust
commands::cmd_button(ui, app, "split");                 // toolbar button; cmd_button_small for headers
commands::cmd_text_button(ui, app, "import", "Import"); // with text
commands::context(&response, app, &["cut", "copy", "-", ">Clip/Speed"]); // right click; "-" line, ">" a submenu
commands::menu(ui, app, &["split", "delete"]);          // the same lines in a menu of yours
app.run("play");                                        // by hand
commands::empty(ui, app, Icon::Film, "No clip open", "One sentence.", "import"); // empty panel, button = command
```

Names others count on: `import`, `split`, `ripple-delete`, `marker-add`, `captions-create`, `export`, `preferences`.
Missing ones are simply not shown.

## Settings, work in the background, messages

- **Settings:** `app.settings.timeline.snap` etc.; change fields freely, they are saved by themselves. A new one is a line
  in `settings! { .. }` in settings.rs with its doc comment (which is also its help text) and default. Choices with a
  name for people go into `choices!`, `Follow::ALL` is then what `w::combo` wants. `app.memory` is for what isn't a
  choice (recent files, folders).
- **Work:** `app.jobs.start("Reading media", |job| { job.progress(0.5); if job.cancelled() {..} Ok(x) }, |app, result| ..)`
  runs in a thread, is listed in the status bar, and hands the result back on the interface thread. `quietly` = not
  listed. From threads of your own: `let r = app.remote(); r.run(|app| ..); r.repaint();`. Never wait on the interface
  thread, not even for the disk.
- **Messages:** `app.toasts.info / good / warn / error("..")`, `app.toasts.with(Tone::Good, "Done", "Show", |app| ..)`.
  Errors: what happened and what to do, in plain words; details go to `log::error!`.
- **Questions:** `app.open(Ask::new("Delete the bin?", "The files stay.").button("Delete", |app| ..))`.
- **Dialogs:** a struct with `impl Dialog { title, width, show }`, opened with `app.open(..)`; `show` returns false to close.
  Its buttons: `match overlay::buttons(ui, "Create", valid, &["Cancel"]) { Some(0) => .., None => .., _ => .. }`.
- **Files:** `app.ask_open("import", "Import media", &[("Video", &["mp4", "mov"])], |app, files| ..)`, `ask_save`,
  `ask_folder`: Windows' dialogs, without blocking. `window::show_in_folder(path)`, `open_file`, `open_link`.
- **Status bar:** `app.status.dropped`, `.cache`; a hint for what is under the mouse: `w::hint(ui.ctx(), "..")`.
- **Files dropped or given at the start** that nobody else took wait in `app.incoming` for the media panel.

## Drag and drop between panels

The payload is `drag::Drag`: `Files` (Explorer), `Media { ids, part }`, `New` (a clip without a file: title, colour,
adjustment, blur box, sequence), `Look` (effects and numbers for a clip), `Transition`, `TextStyle`.

```rust
drag::source(ui, &item.response, || Drag::Transition(kind));      // start; the response needs a drag sense
if let Some(d) = drag::over(ui, rect) { drag::say(ui, "Insert on V2"); /* draw where it would land */ }
if let Some(d) = drag::dropped(ui, rect) { .. }                   // let go here
```

## Widgets

Those that change a value return `Edit` (for `app.change`) or a `Response` with `changed()`.

| | |
|---|---|
| `Btn::new(text)` `.icon .primary .quiet .danger .small .on .enabled .arrow .width .keys .help` `.show(ui)` | `if Btn::new("Export").primary().show(ui).clicked()`; short: `w::button(ui, "OK")` |
| `IconBtn::new(icon, name)` `.on .enabled .small .big .color .keys .help` `.show(ui)` | short: `w::icon_button(ui, Icon::Plus, "Add track")` |
| `check(ui, &mut bool, text)`, `switch(ui, &mut bool, name)` | `w::check(ui, &mut s.snap, "Snap")` |
| `segmented(ui, &mut T, &[(T, text)])`, `segmented_icons(ui, &mut T, &[(T, icon, name)])`, `tabs(..)` | `w::segmented(ui, &mut fit, FitMode::ALL)` |
| `combo(ui, &mut T, &[(T, text)])`; `Combo::new(current).width .search` `.show(ui, selected, n, \|i\| text)` | long lists can be searched; `show_with` draws rows by yourself |
| `text_field(ui, &mut String, hint)`, `text_field_sized(.., width)`, `search_field(..)`, `text_area(.., rows)` | `w::search_field(ui, &mut state.filter, "Search")` |
| `rename(ui, id, rect, name, font, color, start) -> Option<String>` | a name that is edited in place |
| `NumberField::new(&mut f64, &Meta)` `.width .mixed .name .unit("pt")` `.show(ui)`; `slider(ui, &mut f64, &Meta)`, `slider_mixed(.., bool)`, `slider_bar(.., width)`, `dial(ui, &mut deg, size)` | ranges from `Prop::Zoom.meta()` or `Meta { unit: Unit::Px, ..w::number(default, min, max) }` |
| `swatch(ui, &mut Color, name, alpha)`, `picker(..)`; `eyedropper(ctx)`, `pick_color(ctx, Some(c))` | the viewer answers the eyedropper |
| `Section::new(title)` `.id .closed .changed .switch .help` `.show(ui, \|ui\| ..)` | `.reset` of the result: put everything back |
| `row(ui, label, \|ui\| ..)`, `Row::new(label).changed .help .show(..)` | label left, control right |
| `body`, `toolbar`, `right(ui, \|ui\| ..)`, `gap(ui)`, `separator`, `split(ui, id, side_by_side, first, min)` | parts of a panel; `split` gives two rectangles |
| `list(ui, id, &ids, height, &mut picked, \|ui, i, item\| ..)`, `tiles(ui, id, &ids, size, &mut picked, ..)` | selection and keys work by themselves; `.open`, `.rename`, `.changed`; `tile_ground(ui, item, text_height)` |
| `MenuItem::new(text)` `.icon .dot .keys .checked .danger .enabled` `.show(ui)`, `submenu`, `menu_line`, `menu_below(&button, ..)`, `popup(&button, ..)` | menus that aren't commands |
| `progress(ui, Option<f32>, width)`, `spinner(ui, size)`, `spinner_at`, `meter(painter, rect, Level, range, &theme)`, `meter_scale(painter, rect, range, &theme)` for the numbers beside it | `None` = can't be told |
| `badge`, `badge_colored`, `key_caps(ui, "Ctrl+S")`, `note(ui, text)`, `tip(response, name, keys, help)`, `empty(..)` | small parts |
| `icon(ui, Icon::X, 16.0, color)`, `icon_at(painter, icon, rect, color)`, `text_in(painter, rect, text, font, color, align)`, `text_width` | drawing by hand; `react`, `fade`, `focus_ring` for own controls |

A drag belongs to the id of a control, and egui numbers controls in the order they are drawn: when something appears above
one that is being dragged, the drag dies silently. The contents of a `Section` and of a `Row` have ids from their names
(`steady_id`), so put what can be dragged into a row, or give it an id of its own with `ui.interact`. `tests/sliders.rs` drags
everything with a number in the panels; it looks at the numbers, as egui goes on believing that something is dragged.

Colours only from `let t = theme(ui)` (`t.text`, `t.dim`, `t.accent`, `t.clip(..)`, `t.label(..)`, `t.level(db)`), fonts from
`theme::{body, small, bold(size), mono(size)}`, sizes `t.row`, `t.toolbar`, `t.head`. Pictures from files:
`pictures::file(ctx, path)`, `fit`, `cover`.

## Tests and pictures

- `testing::app(testing::sample())` is the program without a window, for `app.run("split")` and the like. The sample
  project is made of demo footage: `cargo run --release -p q-edit --example demo_footage -- <folder>` makes it, and
  `QEDIT_DEMO` says where it is if a test needs the files.
- `testing::Stage::new(|app| ..)` is the whole window drawn into memory, `Stage::sized(size, scale, ..)` another size.
  `click("Export")`, `drag(from, to)`, `find("Titles")` (its middle), `has(..)`, `hover(x, y)`, `key(modifiers, key)`,
  `type_text(..)`, `app()`, `run()`. Everything has to have a name for this, as it does for screen readers: give fields
  without a `row` label a `.name(..)`.
- `s.picture("name")` writes `target/pictures/name.png` (folder: `QEDIT_PICTURES`). Look at yours before you are done.
  `Stage::with_gpu(size, scale, ..)` also sets `app.gpu`, so that the viewer and the scopes show their content.
- `cargo test -p q-edit --test look -- --ignored` renders all workspaces, dialogs, menus and empty states, and every
  widget. `QEDIT_LOOK=edit,dialog-` makes only those whose names start like this, `readme` those of docs/images (made
  smaller afterwards with a palette of 256 colours).

Pictures from files (posters, thumbnails that are files) come from `pictures::file(ctx, path)`, which reads them in the
background; draw them with `pictures::fit` or `pictures::cover`. Icons are tinted masks: `w::icon_at(painter, icon, rect,
color)`, best at 16 or 20 points. `QEDIT_ICONS=folder` shows changed drawings without building anew.

In the real program `QEDIT_BACKEND=vulkan|dx12|gl` picks the graphics interface, `QEDIT_HOME` moves settings, cache and logs.