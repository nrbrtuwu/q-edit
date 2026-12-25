# What version 2 could do, and version 3

Every feature of 2.0.1 and what became of it. "Tested" means that an automatic test uses it with real files or real key
presses; "read" means that the code was read and looks right, but nobody has tried it here. Tests: `crates/app/tests/whole.rs` (a video from the
first click to the file), `parity.rs`, `old.rs` (projects of version 2), `robust.rs`, and those next to the code.

## Projects

| Feature | State |
|---|---|
| New project with a shape or any size | done, tested |
| Start from a video, which sets size and frame rate | done, tested: "Start from your files", or drop them on the start screen |
| Drop files, folders and subtitles from Explorer | done; import tested, the drag itself read |
| Open, save, save as, recent projects | done, tested |
| Opening projects of version 1 and 2 | done, tested against 18 pictures rendered by version 2 (zoom, place, crop, flip, speed, captions, a blur box, a slide): places agree within a pixel, colours differ slightly, see below |
| Recovery after a crash | done, tested: belongs to its project again, and is no longer offered once it is saved |
| Missing files stay and can be found again | done; keeping them and finding them in another folder is tested, the window read |
| Templates with clips that grow with the video | done, tested, with a picture |
| Project size and frame rate can be changed later | done, read |
| .qedit files open with a double click | in the installer, not tried |

## Timeline

| Feature | State |
|---|---|
| Any number of tracks; name, lock, mute, hide, solo, height | done, read |
| Split, trim, trim to playhead (Q, W), delete, ripple delete | done, tested |
| Ctrl + drag an edge ripples | done, tested next to the code |
| Move, overwrite on drop, snapping, linked selection, Alt for one | done, tested next to the code |
| Shift + drag selects with a box | different: dragging on an empty place does it without Shift |
| Copy, cut, paste, paste and make room, paste settings | done; settings can be chosen one by one |
| Freeze frame | done, tested: same colours as the video |
| Cut out marked part | done, read; also lift and keep only |
| Ripple edits take caption tracks and markers along | different: every track that isn't locked moves along |
| Transitions | done, tested; more kinds, also dragged from a panel |
| Markers, chapters for YouTube | done, read |
| Replace file | done, tested |
| Undo, redo | done, tested over a whole video |
| Adding media | different: at the playhead, on the chosen track or the first one with room, so nothing is overwritten; "Add at the end" does what version 2 did |

## Picture

| Feature | State |
|---|---|
| Zoom, position, rotation, flip, opacity, fades | done, tested; also keyframes |
| Cropping a clip | different: the rest stays as large as it was; old projects are converted, tested |
| Cropping the whole video, output size | done, old projects tested; key Shift+C, C crops the clip |
| Brightness, contrast, saturation, temperature | different: gentler with highlights and shadows, so old projects look slightly different (up to 6 of 255 on average with strong settings) |
| Ready-made filters | done as looks in the colour panel, read |
| Slow zoom, blurred background | done, tested |
| Blur box: blur or pixels | done, tested; key Shift+B, B is the blade now |
| Transparent pictures | done, tested |

## Sound

| Feature | State |
|---|---|
| Volume, pan, fades, clean voice | done, tested against the mixer |
| Several audio streams in a file | done, read |
| Track volume, solo, music that ducks | done, tested; how much it ducks can be chosen in the track's menu |
| Auto volume | done as "Match loudness", tested |
| Cut out pauses | done, tested |
| Record a voice (R) | done, but never tried with a real microphone |
| Speed with or without pitch | done, tested next to the code |
| Preview volume and mute | done, read |

## Captions and text

| Feature | State |
|---|---|
| Auto captions, 24 languages or automatic | done, tested in English |
| Short or long, model, language, style | done; the same choices are in the preferences |
| Word highlight | done, read; the comparison with version 2 has it switched off |
| Outline, box, upper case, fonts | done, tested against version 2 |
| Ready-made styles | done, read |
| Pop, slide up, word by word | word by word tested against version 2, the others read |
| List with find and replace, merge | done, read |
| .srt and .vtt in and out | done, tested |
| Text (T), ready for typing | done, tested |

## Export

| Feature | State |
|---|---|
| Presets by purpose, own presets | done, tested; **own presets of version 2 are not taken over** |
| MP4, MKV, WebM, MOV, GIF, sound only, target size | done, tested |
| Subtitle file beside the video | done, tested |
| Save the picture at the playhead | done, read |
| Nothing left behind after cancelling or closing q-edit | done, tested |
| Command line | done, tested: `q-edit render project.qedit film.mp4` |

## Keys that changed

| Key | Version 2 | Version 3 |
|---|---|---|
| B | blur box | blade; the blur box is Shift+B |
| C | crop the video | crop the clip; the video is Shift+C |
| Z | zoom to the selection | zoom tool; the selection is Alt+Z |
| Home, End | in and out mark, else start and end | always start and end; the marks are Shift+I and Shift+O |
| N | snapping | the same, also S |

All others are the same, and every key can be changed in the shortcuts window.

## Only checked in part

- A disk that fills up during an export: the message is there, but no full disk was tried.
- Files over 4 GB: sizes are counted in 64 bits, but no such file was tried. A file of three hours was, and works.
- Graphics cards other than AMD, and computers with ARM processors.
