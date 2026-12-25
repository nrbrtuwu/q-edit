# Changelog

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Dates are those of the
GitHub releases. Versions 1.1.1 to 1.7.1 were put on GitHub together when the code was published.
There is no 1.6.0 installer.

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
