# Changelog

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Dates are those of the
GitHub releases. Versions 1.1.1 to 1.7.1 were put on GitHub together when the code was published.
There is no 1.6.0 installer.

## [3.1.1] - 2026-12-27

### Fixed
- Sliders and number fields stopped following the mouse after the first step when everything in their section was
  still at its default, or came back to it. Dials and open colour pickers had the same fault.
- The sliders for a width and height of their own disappeared under the mouse at 100 %.
- Sliders stick less to their default, so that small changes are easier.
- The hint of "Smooth motion" said that clips at normal speed stay as they are. They get pictures in between, too, when
  the project has more pictures per second than the video.

## [3.1.0] - 2026-12-27

Tools for edits to music, as on TikTok, and for AMVs.

### Added
- Speed curves (time remapping): the speed of a clip changes within it. Points are dragged on the timeline or in the
  inspector's graph, with nine ready-made curves; the sound follows, with its pitch kept or like a tape.
- Smooth slow motion: pictures in between are blended or made with optical flow.
- Motion blur for animated clips, transitions and shaking, or for the video itself.
- q-edit finds the beats of music, shows them on the clip and snaps to them. "Cut to the beat" (Ctrl+Shift+K) makes an
  edit from your clips and a song. Zoom punches, flashes, shakes and five more hits go on every beat or on single ones,
  and clips can slow down on the beat and speed up between.
- Masks: cut out a part of a clip with a rectangle, an ellipse or a line you draw, or limit effects to it. They can be
  animated and follow what moves. "Text behind a person" puts a text between somebody and the background.
- 18 effects, among them motion tile, deep glow, VHS, speed lines and impact frame; 18 transitions, among them whips,
  zoom through and 3D cube; 12 looks for edits with adjustable strength. Camera shake has more settings.
- Effects, colours and movement of a clip can be saved as a preset.
- "Split at every shot" finds the cuts in a video.
- Sound styles such as slowed + reverb, muffled or phone, with pitch, reverb and echo, and a Sounds panel with 30
  whooshes, impacts, risers and drops.
- Transitions have a speed, from very fast to very slow. "Speed of transitions" (Ctrl+Alt+T) changes all of them at once.
- Titles and captions come and go faster or slower, and "Speed of animations" speeds up keyframes.

### Fixed
- Changing the speed of a video in the inspector left its sound behind.
- `q-edit render` stopped when the program that read its progress ended.
- Clips played backwards could lose their last picture, and were read more slowly than needed in exports.

## [3.0.0] - 2026-12-25

q-edit is written anew in Rust. The window and the video are drawn by the graphics card, with Vulkan or, where
that is missing, Direct3D 12. [docs/PARITY.md](docs/PARITY.md) compares every feature of version 2.

### Added
- Workspaces for editing, colour, audio, captions and export, with panels that can be moved, closed and
  brought back. 193 icons drawn for q-edit.
- Keyframes for position, zoom, rotation, opacity, colours, volume and the settings of effects.
- Colour wheels, LUT files, scopes, looks, matching one clip to another, comparing before and after.
- 24 effects and 22 transitions, with moving previews.
- A source viewer, slip and slide tools, clips that play backwards, sequences inside of sequences.
- A mixer with levels and loudness, an equaliser, markers on the beat.
- An export queue that works in the background, more formats (ProRes, DNxHR, FLAC, WebP, PNG pictures), and
  `q-edit render` for the command line.
- Proxies for heavy files, a media panel with folders and search, earlier versions of a project.
- Command search (Ctrl+K), shortcuts that can be changed, and more than a hundred preferences.

### Removed
- The Python program and the command-line script `video_edit.py`. Their code is under the tag v2.0.1.

### Changed
- B is the blade; the blur box is Shift+B. C crops the clip; Shift+C crops the whole frame.
- Added media goes on the first track with room at the playhead, so nothing is overwritten.
- Dragging on an empty part of the timeline selects clips without holding Shift.
- Strong colour settings look slightly different from version 2.
- Export presets you made in version 2 have to be made again.

### Hardly or not tested yet
- Real microphones, NVIDIA and Intel graphics cards, Windows on ARM, files over 4 GB.

## [2.0.1] - 2026-12-25

### Fixed
- Windows on ARM: two-finger touchpad scrolling and pinch zoom now work (tested with simulated input only).

## [2.0.0] - 2026-12-25

### Added
- Export presets by purpose (YouTube, TikTok, Discord, GIF, sound only and more), your own presets, and
  every setting under "More options".
- Colours and filters, transitions, blurred background, slow zoom and a blur box.
- Caption styles and animations, 22 more languages, `.srt` / `.vtt` import and export, one window to
  edit all captions.
- Voice recording, voice clean-up, auto volume, cutting out pauses, volume per track, music ducking.
- Markers, locked and named tracks, ripple trim, paste and make room, freeze frame, box selection.
- J / K / L playback and a fullscreen preview (F11).
- Recovery of unsaved work and finding missing files again.

### Changed
- Clearer look: menus, labelled buttons, a bigger preview, a start window with project pictures.
- Timelines with many cuts are exported frame-exact.
- Adding things is under the Add menu, captions have their own menu, cropping is behind the Crop button.

### Fixed
- A failed export no longer ruins an existing file.

## [1.15.0] - 2026-11-07

### Added
- Text element (T): a title you type yourself.

## [1.14.1] - 2026-11-06

### Fixed
- 60 fps and other non-30 fps videos keep their frame rate again (stuck at 30 since 1.8.0).

## [1.14.0] - 2026-11-06

### Added
- Videos with several audio tracks get one audio clip per track.

## [1.13.1] - 2026-11-04

### Fixed
- Typing in the caption box no longer triggers window shortcuts such as Delete or Play.

## [1.13.0] - 2026-11-04

### Changed
- Montserrat SemiBold, bundled with q-edit, is the default caption font.

## [1.12.0] - 2026-11-04

### Added
- Installer for Windows on ARM (not tested on ARM hardware).

### Fixed
- A pinned shortcut and the window group together on the taskbar.

## [1.11.0] - 2026-11-03

### Added
- Caption font choice listing every installed font.

### Changed
- More accurate word timing, and long sentences are split into balanced captions.

### Fixed
- With a language picked, sentences in other languages and captions made up over silence are left out.

## [1.10.0] - 2026-11-03

### Added
- Highlight of the spoken word in captions.
- Captions on the graphics card through Vulkan, with the processor as fallback.

## [1.9.0] - 2026-11-03

### Added
- Offline auto captions with whisper.cpp (English, Hungarian or automatic).
- "Delete track" in a clip's right-click menu.

## [1.8.1] - 2026-11-02

### Changed
- The playhead snaps to cuts and in / out marks when Snap is on.

### Fixed
- Sound no longer starts before the picture during playback of busy timelines.

## [1.8.0] - 2026-11-02

### Added
- Choice of project resolution.
- Clip speed from 10 to 400 %, with pitch correction.

### Changed
- Smoother dragging, trimming and scrolling.

## [1.7.2] - 2026-11-02

### Added
- Copy, cut and paste clips.
- The playhead can go past the last clip.

### Fixed
- Clicking the preview grabs the topmost clip; sideways phone videos get the right box.

## [1.7.1] - 2026-11-02

### Added
- The Projects window at startup.

## [1.7.0] - 2026-11-02

### Added
- Projects (`.qedit`) and templates.

### Removed
- The TikTok uploader (gone since 1.6.0).

## [1.5.0] - 2026-11-02

### Added
- Move and scale clips on the preview.

### Changed
- Smoother inspector sliders and a bigger playhead.

## [1.4.0] - 2026-11-02

### Added
- The preview follows inspector sliders live, and a playback volume slider.

## [1.3.0] - 2026-11-02

### Added
- Inspector (zoom, position, rotation, flip, cropping, opacity, fades, volume, pan).
- Filmstrip thumbnails and waveforms.

## [1.2.0] - 2026-11-02

### Added
- Drag and drop from Explorer.

### Removed
- The PNG watermark tool.

## [1.1.1] - 2026-11-02

First version on GitHub: multi-track timeline, crop and export presets with GPU encoding.

### Changed
- Renamed from Clip Editor to q-edit; settings move over.

[2.0.1]: https://github.com/nrbrtuwu/q-edit/releases/tag/v2.0.1
[2.0.0]: https://github.com/nrbrtuwu/q-edit/releases/tag/v2.0.0
[1.15.0]: https://github.com/nrbrtuwu/q-edit/releases/tag/v1.15.0
[1.14.1]: https://github.com/nrbrtuwu/q-edit/releases/tag/v1.14.1
[1.14.0]: https://github.com/nrbrtuwu/q-edit/releases/tag/v1.14.0
[1.13.1]: https://github.com/nrbrtuwu/q-edit/releases/tag/v1.13.1
[1.13.0]: https://github.com/nrbrtuwu/q-edit/releases/tag/v1.13.0
[1.12.0]: https://github.com/nrbrtuwu/q-edit/releases/tag/v1.12.0
[1.11.0]: https://github.com/nrbrtuwu/q-edit/releases/tag/v1.11.0
[1.10.0]: https://github.com/nrbrtuwu/q-edit/releases/tag/v1.10.0
[1.9.0]: https://github.com/nrbrtuwu/q-edit/releases/tag/v1.9.0
[1.8.1]: https://github.com/nrbrtuwu/q-edit/releases/tag/v1.8.1
[1.8.0]: https://github.com/nrbrtuwu/q-edit/releases/tag/v1.8.0
[1.7.2]: https://github.com/nrbrtuwu/q-edit/releases/tag/v1.7.2
[1.7.1]: https://github.com/nrbrtuwu/q-edit/releases/tag/v1.7.1
[1.7.0]: https://github.com/nrbrtuwu/q-edit/releases/tag/v1.7.0
[1.5.0]: https://github.com/nrbrtuwu/q-edit/releases/tag/v1.5.0
[1.4.0]: https://github.com/nrbrtuwu/q-edit/releases/tag/v1.4.0
[1.3.0]: https://github.com/nrbrtuwu/q-edit/releases/tag/v1.3.0
[1.2.0]: https://github.com/nrbrtuwu/q-edit/releases/tag/v1.2.0
[1.1.1]: https://github.com/nrbrtuwu/q-edit/releases/tag/v1.1.1
