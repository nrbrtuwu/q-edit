# How q-edit 3 is built

q-edit is a video editor for Windows, written in Rust. The interface is [egui](https://github.com/emilk/egui),
drawn by [wgpu](https://wgpu.rs) on **Vulkan** (Direct3D 12 when there is no Vulkan). The picture is put together
on the graphics card by q-edit's own compositor, so the preview shows exactly what the export writes. FFmpeg
decodes and encodes, as separate programs connected by pipes; whisper.cpp turns speech into captions.

```
            crates/app      q-edit.exe: windows, panels, commands, settings
                 |
            crates/engine   playing, scrubbing, exporting: brings the parts together
           /     |      \
 crates/render   |   crates/audio     compositor, effects, text  |  mixer, meters, sound card, recording
           \     |      /
            crates/media    FFmpeg and whisper: probing, frames, sound, thumbnails, waveforms, encoders
                 |
            crates/core     project model, editing operations, undo, project files: no devices, no UI
```

A crate may only use those below it.

## Rules that hold everywhere

- **Time** is `Time` (ticks, see `core/time.rs`), never float seconds. Everything on the timeline starts on a frame.
- **All edits** go through `Editor::edit("Label", |project| ...)`, or `begin / live / end` for drags. One user action =
  one undo step with a label that says what happened ("Split clip", "Change opacity").
- **Editing rules live in `core`** as functions on `Project` / `Sequence` with tests, not in the UI.
- **Preview = export.** Both render a `Scene` with the same `Renderer` and mix with the same `Mixer`. Nothing visible or
  audible is implemented twice.
- **The UI thread never waits.** Files, FFmpeg, decoding and rendering of thumbnails run in background threads; results
  come back through channels or `Arc`s, followed by `ctx.request_repaint()`.
- **Nothing the user made gets lost:** files are written with `paths::write_file`, unsaved work is autosaved, missing
  media stays in the project as offline.
- **No data leaves the computer.** The only download is a speech model, when the user asks for captions.
- Errors reach the user in plain words with what to do next; details go to the log file.

## crates/core

`model.rs` (Project > Sequence > Track > Clip, media pool, text, transitions), `props.rs` (every number of a clip, one table
with names, ranges and defaults; keyframes), `effects.rs` (table of effects), `history.rs` (Editor), `time.rs`, `paths.rs`.

- Clips lie in `Track::clips`, sorted, never overlapping. A clip on a video track is a picture, on an audio track a sound;
  a video file's picture and sound are two clips with the same `link`.
- A clip's speed can change (`Clip::ramp`, `ramp.rs`). Between timeline and source only `source_time`, `timeline_time`,
  `source_after`, `timeline_len`, `source_end` and `speed_at` are right; never multiply by `Clip::speed`, which is a factor on
  top. The speed changes evenly over timeline time, so that both directions are plain formulas.
- Keyframes and word times are in the clip's **source time**, so they stay with the content when it is moved, trimmed,
  split or sped up. `Clip::get(prop, t)` takes timeline time and does the conversion.
- `Zoom` 100 % means fitted into the frame. `PosY` counts upwards.
- `edit.rs`: placing (overwrite / insert), split, trims (normal, ripple, roll, slip, slide), moving, deleting (lift / ripple),
  gaps, linking, speed, copy / paste / paste attributes, freeze frame, markers, tracks, snapping points.
  Locked tracks are never changed. Ripple edits move all unlocked tracks and markers together.
- `file.rs`: `.qedit` project files (JSON of `Project`); `legacy.rs`: import of versions 1.x and 2.x; `templates.rs`;
  `autosave.rs`: recovery and backups; `subtitles.rs`: .srt / .vtt; `captions.rs`: words to captions, text styles.

- `mask.rs`: masks on clips (`Clip.masks`): rectangle, ellipse or a path, with numbers and paths that can have keyframes. They
  live in the clip's own picture, so they move with it. `Clip.mask_effects`: they don't cut, they say where colours and
  effects work. `edit::add_mask`, `edit::text_behind`.

## crates/media

FFmpeg runs as a program of its own, through pipes. Dropping a `Program`, using its `Cancel` or the end of q-edit kills
it with everything it started; none of that waits.

- `Tools::get()`: ffmpeg / ffprobe / whisper-cli: next to q-edit.exe (`ffmpeg\`, `whisper\`), in `QEDIT_FFMPEG`, or on PATH.
- `probe(path) -> Result<(MediaKind, MediaInfo)>`, `media_files(folder)`. `info.start` is the time stamp that counts as
  0. Picture and sound are decoded separately, but both count from there, so they stay in step.
- `FrameStream::open(&FrameSpec)`, `.next() -> Option<Arc<Frame>>`, `.skip(n)`: frame n is exactly what the file shows at
  `start + n / fps * speed`, also for varying frame rates and backwards. `still(&FrameSpec) -> Result<Frame>`: one
  picture. Colours are converted to BT.709 here (HDR is tone mapped), so nobody above has to care. Memory of dropped
  frames is used again. The graphics card only decodes from 1440p on: below that the processor is quicker.
- `PcmStore::get(&PcmKey) -> Arc<dyn Sound>`: whole audio streams, decoded once into the cache, readable while they grow.
  What a reader misses is decoded next, wherever it is in the file. Backwards is a view of the same samples.
- `Art`: thumbnails (`thumb(media, time, step, height)`, `poster(media)`) and waveforms (`peaks(media, stream)`, then
  `.columns(...)`) from background threads, cached on disk; gives the nearest there is until the right one is ready and
  calls the notify function then. `step` is the time one tile
  covers, so that zoom levels share pictures; `Picture::rough` marks a key picture that stands in for the exact one.
- `encoders()`: which video encoders work on this PC, tested by encoding a few frames (AMF, NVENC, QSV, CPU).
  `Encoder::args`, `audio_args`, `Container` know what FFmpeg wants to hear.
- `make_proxy(media, progress, cancel)`: small copies of key pictures only. `cache_size`, `limit_cache`, `clear_cache`.
- `whisper` (captions), `loudness` and `silence` analysis.
- `shots` compares the pictures of a clip, very small, and says where a new shot starts.
- `beats`: tempo, beats, bass hits and drops of a song, and `lively`, where in a video the most happens. Both are cached.
  Beats are kept in `Media.beats`; `core::edit` has what is done with them: `beat_times`, `add_hits`, `speed_on_beats`,
  `cut_to_beat`. A new kind of hit is a line in `HITS` (core/src/edit/hits.rs) and a command in app/src/dialogs/beats.rs.

## crates/render

- `Gpu { device, queue }`: the one egui uses, or `Gpu::headless()` for exports from the command line and tests.
- `scene(project, sequence, t) -> Scene`: which layers are visible and all their numbers at that moment. Pure function.
  `Scene::needs()` lists the frames it wants: clip, media, source time.
- `Renderer::render(&scene, frames, width, height) -> Texture`: draws at any size. Sizes in props are pixels of the sequence
  and scale along. Blending happens on gamma encoded values (as in most editors), in 16 bit float textures.
- `clip_quad(project, sequence, clip, t)`: corners of a clip in sequence pixels, for selecting and dragging in the viewer.
- `text.rs`: shaping (rustybuzz), outlines and boxes (tiny-skia), cached as textures.
- `flow.rs`, `shaders/flow.wgsl`: pictures between two of a file (`Clip.between`) and motion blur (`Prop::MotionBlur`). For
  slow clips `Need::each` asks for two neighbouring pictures, `Mid` says how far it is between them. Optical flow is kept for
  a pair, falls back to a blend where it finds nothing, and isn't used without a graphics card. Nothing is mixed at a cut.
  `cargo run --release -p qedit-render --example between` compares with real pictures and measures the time.
- `Readback`: finished frames back to memory as NV12, several in flight, for the encoder.
- `Scopes`: waveform, parade, vectorscope and histogram of a texture.
- Effects and transitions for edits: which passes they are made of is in `edits.rs` and `moves.rs`, what they look like in
  `shaders/edits.wgsl` and `shaders/moves.wgsl`. Direct3D's compiler gives up on `v[i] = ..` for vectors in loops: run the
  tests with `QEDIT_SOFTWARE=1` after changing a shader. `examples/sheet.rs` draws all of them (`TALL=1`, `TIME=1`).

- Masks (renderer/mask.rs) are drawn small by the processor, kept as long as they don't change, and softened and applied on the
  graphics card before the effects, so that shadows and glow go around what is cut out. `clip_space` is the way between the
  frame and a clip's own picture.

## crates/audio

- `Mixer::mix(at, out, meters)`: the sequence's sound from sample `at` on: volume with keyframes, pan, fades, crossfades,
  equalizer, track volume, solo, ducking, a limiter on the sum. Same result whether for the sound card or a file.
- `Output`: the sound card (cpal). Its clock is the playback clock. `Recorder`: microphone to WAV.
- `Meters`: peak and RMS for every track and the sum.

- `treat.rs`: muffled, thin, bass boost, echo and reverb of a clip (the props of `Group::Treat`). Echo and reverb go on after
  the clip's end; after a jump they are run over what came before, so that it sounds the same wherever playing starts.
  The pitch is changed by FFmpeg (`PcmKey::pitch`). Ready-made styles are in `core/treat.rs`.
- `sounds.rs`: sound effects that are calculated. Projects use them as WAV files in the user folder, which are made again
  when they are missing. Never change the `id` of one.

## crates/engine

- `Engine::new(gpu, project, Output, Options, on_frame)`: `set_project(Arc<Project>)` after every edit, `open_project` for another
  one, `set_sequence`, `seek`, `play(rate, until)`, `pause`, `loop_range`, `position`, `set_view(size, part)`, `frame() -> Picture`
  (texture, time, whether it is exact), `meters()`, `stats()`. `on_frame` wakes the interface. Nothing waits, except
  `snapshot(gpu, project, sequence, t, w, h)`: one picture from the original files.
- `engine.rs` has the clock: the sound card's position decides which picture is shown. `director.rs` is one thread that draws
  three pictures ahead, leaves out what is too late, and halves the size (`Quality::Auto`) if that happens often.
- `feed.rs`: what will be needed is a list of moments; each decoder ("lane") delivers one file in even steps. A lane that gets to
  a wanted picture soon goes on, else a new one is opened there. Playing, cuts, nested sequences, stepping and dragging are the
  same thing to it. `frames.rs` keeps decoded pictures by file and number; a quarter of the memory is for small ones around a
  standing playhead, so that dragging it shows the right moment at once and the sharp picture right after.
- Proxies are for playing and moving; when the playhead rests, the original is shown.
- `QEDIT_SILENT=1`: nothing is ever heard, only the clock runs. Tests use `Output::silent()`.
- `export::export(&Task, &Control) -> Result<Done>`: a file from a snapshot of the project (`Task`: sequence, range,
  `Settings`, path). It waits; run it in a thread. `Control`: progress, speed, time left, a small picture, pause, cancel.
  Written to "name.exporting.mp4" and renamed when complete; nothing stays behind otherwise.
  - `frames.rs` plans the scenes 45 pictures ahead and gives every `Need` to a decoder whose next picture is exactly that
    one; a new decoder is opened (early) at every jump. A frame that is missing is an error, never the last one again.
  - Pictures go to FFmpeg as NV12, or as RGBA where more colour is kept (ProRes, DNxHR, GIF, PNG); the sound comes from
    the `Mixer` through a named pipe (`media::SideInput`). If an encoder fails, the next one that works takes over.
  - `presets()` and `Settings` say what can be chosen; `Settings::frame / fps / estimate / encoders` what comes of it.
  - `still(...)`, `Stills`: single pictures exactly as exported, in the background for the export page.

- `follow::follow(&Follow, ..)`: finds out how something moves through a file, for masks and what is attached to them.

## crates/app

- `App`: `ed` (Editor), `sel` (selection), `engine`, `art`, `settings` (saved preferences), `ui` (layout, tool, open windows, toasts),
  `jobs` (background tasks with progress).
- `commands.rs`: every action is a `Cmd { id, name, menu, icon, keys, run, on, checked }`. Menus, toolbars, context menus, the
  command search (Ctrl+K) and the shortcut editor are all made from this table. Each module brings its own `CMDS`.
- `panels/`: one file or folder per panel, `pub fn show(app: &mut App, ui: &mut Ui)`. Panels can be docked anywhere
  (egui_tiles); workspaces (Edit, Colour, Audio, Captions, Export) are saved arrangements.
- `widgets/`: q-edit's own controls. Panels use these, never plain egui buttons or sliders, so everything looks alike.
- `theme.rs`: all colours, sizes and fonts. No colour is written anywhere else.

## Look

Calm, dense and precise, like the tools people edit with all day. The picture is the brightest thing on screen.

- **Colours** (dark theme "Graphite"): window `#0F1012`, panel `#17181B`, header `#1C1D21`, control `#25272C`, hover `#2E3036`,
  pressed `#373A41`, input `#101114`, popup `#1F2125`, line `#2A2C31`, soft line `#212327`; text `#E4E6EB`, dim `#A4A8B2`,
  faint `#7E838F`; accent `#4C8DFF` (users can pick another), good `#3FB67A`, warning `#E5A53A`, error `#E5534B`, playhead
  `#FF5A4F`. Clips: video `#35588F`, picture `#3D6A8A`, sound `#2C6E5A`, text `#8A6324`, blur box `#6A4C93`, colour `#50555F`,
  adjustment `#7A4B6E`, nested `#3B7A86`. Grey is neutral on purpose: a tinted interface makes people grade colours wrong.
- **Type:** the font of Windows itself, Segoe UI (regular and semibold), read from the system, so nothing has to be bundled;
  12.5 pt; 11 pt for labels and secondary text; semibold only for titles and the active tab. Its figures all have the same
  width, so timecodes and values don't jump. Code and paths: Cascadia Mono or Consolas. Sentence case, no capitals for headings.
- **Sizes:** 4 pt grid. Controls 24 pt high, toolbars 34, panel headers 30, corner radius 4 (controls), 6 (popups, tiles).
  Panels are separated by 2 pt of window colour, not by boxes in boxes.
- **Icons:** our own set, `assets/icons`, 20 x 20 grid, 1.5 line, round ends; drawn at 16 or 20 pt in the text colour.
- **States:** everything clickable reacts to hover within 100 ms, has a tooltip with its name, shortcut and, where useful, one
  sentence of help. Disabled things stay visible at 40 %. Keyboard focus is visible.
- **Words:** say what happens, in plain words. No jargon without a tooltip, no exclamation marks, no emoji.
- No gradients, glows, drop shadows (except under popups) or decoration that carries no information.
