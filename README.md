<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/banner-dark.png">
  <img src="docs/images/banner-light.png" alt="q-edit: video editing on your own computer: timeline, captions, export." width="100%">
</picture>

<p align="center">
  <b>A fast video editor for Windows: timeline, colour, sound, captions from speech and export, all on your own computer.</b>
</p>

<p align="center">
  <a href="https://github.com/nrbrtuwu/q-edit/releases/latest"><img src="https://img.shields.io/github/v/release/nrbrtuwu/q-edit" alt="Latest release"></a>
  <a href="https://github.com/nrbrtuwu/q-edit/releases"><img src="https://img.shields.io/github/downloads/nrbrtuwu/q-edit/total" alt="Downloads"></a>
  <a href="https://github.com/nrbrtuwu/q-edit/actions/workflows/build.yml"><img src="https://github.com/nrbrtuwu/q-edit/actions/workflows/build.yml/badge.svg?branch=main" alt="Build"></a>
  <img src="https://img.shields.io/badge/Windows%2010%20%2F%2011-x64%20%7C%20ARM64-0078d4" alt="Windows 10 and 11, x64 and ARM64">
  <img src="https://img.shields.io/badge/Rust%20%2B%20Vulkan-b7410e" alt="Written in Rust, drawn with Vulkan">
</p>

<p align="center">
  <a href="#download-and-install">Download</a> ·
  <a href="#features">Features</a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="#keyboard-shortcuts">Shortcuts</a> ·
  <a href="#faq">FAQ</a> ·
  <a href="docs/BUILDING.md">Building</a> ·
  <a href="CHANGELOG.md">Changelog</a>
</p>

![The q-edit window: media, viewer with a caption, inspector, and a timeline with three video and three audio tracks](docs/images/main.png)

## Why q-edit

For cutting a clip, stacking a few layers, adding captions and exporting, you should not need an account,
an upload or a large editing suite. q-edit is one small program with the tools and the layout of a
professional editor:

- **Quick.** Written in Rust, and the graphics card draws the window and the video through Vulkan.
- **Private.** Nothing is uploaded, captions included. No account.
- **What you see is what you get.** The viewer and the export draw every picture with the same code.
- **Yours to arrange.** Five workspaces, panels you can move, shortcuts you can change, more than a hundred preferences.

## Features

### Timeline and editing

![The timeline filling the window, with filmstrips and waveforms](docs/images/timeline.png)

| | |
| --- | --- |
| **Tracks** | Any number of video and audio tracks, with filmstrips and waveforms; name, lock, mute, hide or solo them. |
| **Tools** | Select, blade, slip, slide, select forward; ripple and roll at every cut. |
| **Cutting** | Split, trim to the playhead, lift, cut out a marked part, freeze frame, close gaps. |
| **Source viewer** | Mark a part of a file and insert, overwrite, append or replace with it. |
| **Speed** | Slower, faster or backwards, with or without pitch correction; speed curves within a clip, and smooth slow motion with optical flow. |
| **Transitions** | 40 kinds, from the dissolve to whips, zooms and 3D, with moving previews. |
| **Edits to music** | Finds the beat; cuts clips to it, and puts zooms, flashes, shakes and changes of speed on it. |
| **Nesting and markers** | Several sequences in a project, one inside another; markers, which can be exported as YouTube chapters. |

### Colour and effects

![The colour workspace: scopes, viewer, colour wheels and sliders](docs/images/colour.png)

| | |
| --- | --- |
| **Grading** | Lift, gamma and gain wheels, exposure, contrast, temperature, saturation and more, LUT files. |
| **Scopes** | Waveform, parade, vectorscope and histogram, up to four at a time. |
| **Looks** | Ready-made looks and your own; match a clip to another one, or copy its grade. |
| **Effects** | 42 effects such as blur, glow, green screen, camera shake or VHS, plus a blur box that hides a face or a name. |
| **Masks** | Cut out a part or limit effects to it, let the mask follow what moves, put text behind a person. |
| **Keyframes** | Animate position, zoom, rotation, opacity, colours, volume and the settings of effects. |
| **On the picture** | Move, scale, rotate and crop clips in the viewer, with guides and snapping. |

### Captions and titles

![Captions on a video, with the spoken word highlighted](docs/images/captions.gif)

![The captions workspace: the list of captions, the viewer and the styles in the inspector](docs/images/captions.png)

| | |
| --- | --- |
| **From speech, offline** | English, Hungarian and more than 20 other languages, or automatic detection. |
| **Word highlight** | The word being said lights up, in a colour you pick. |
| **Styles and animation** | Ready-made styles and your own; font, colours, outline, box; pop, slide up or word by word. |
| **Editing** | All captions in one list: type, split, join, shift, find and replace. |
| **Subtitle files** | Import and export `.srt` and `.vtt`. |

### Sound

![The audio workspace: timeline and mixer, with the sound settings of a clip in the inspector](docs/images/sound.png)

| | |
| --- | --- |
| **Mixer** | Volume, pan, mute, solo and level for every track, loudness meters for the whole mix. |
| **Clips** | Volume, pan, equaliser and fades; voice clean-up; music that gets quieter while somebody speaks. |
| **Tools** | Match loudness, cut out pauses, markers on the beat of the music. |
| **Recording** | Record your voice while the video plays (**R**). |

### Projects and export

<table>
  <tr>
    <td width="50%" valign="top"><img src="docs/images/export.png" alt="The export workspace with presets by purpose and the detailed options"></td>
    <td width="50%" valign="top"><img src="docs/images/start.png" alt="The start screen with recent projects and project shapes"></td>
  </tr>
</table>

| | |
| --- | --- |
| **Presets by purpose** | YouTube, TikTok, Instagram, Discord under 10 MB, ProRes, GIF, sound only and more, plus your own. |
| **Queue** | Exports run in the background while you go on editing. |
| **Command line** | `q-edit render project.qedit film.mp4` |
| **Proxies** | Small copies of heavy files for smooth editing; the export uses the originals. |
| **Safety** | Recovery after a crash, earlier versions of a project, finding moved files again. |
| **Templates** | Keep a logo or an outro in place for every new video. |

## Download and install

Get the installer from the [latest release](https://github.com/nrbrtuwu/q-edit/releases/latest):

| Your PC | File |
| --- | --- |
| Intel or AMD (most PCs) | `q-edit-Setup-<version>.exe` |
| Windows on ARM (Snapdragon) | `q-edit-Setup-<version>-arm64.exe` (not yet tested on ARM hardware) |

It needs Windows 10 or 11 and a graphics card with Vulkan or Direct3D 12. FFmpeg and whisper.cpp are
included, so there is nothing else to install. By default q-edit is installed for your user only and
needs no administrator rights.

**Windows SmartScreen** may show "Windows protected your PC". That is because the installer is not
code-signed, so Windows does not know the publisher. Click **More info**, then **Run anyway**. If you
would rather not, [build it yourself](docs/BUILDING.md).

## Quick start

1. Start q-edit and pick a shape, or drop your videos on the start screen.
2. Drag videos, pictures and music from the media panel onto the timeline.
3. Cut: press **Ctrl+B** to split at the playhead, **Del** to delete, or drag a clip's edge to trim.
4. Press **Ctrl+Shift+C** to make captions from what is said.
5. Press **Ctrl+E**, choose what the video is for, and export.

**Ctrl+K** finds every command, setting and clip by name.

## Keyboard shortcuts

**F1** shows them all on a keyboard; every one can be changed there.

| Keys | Action |
| --- | --- |
| Space, J / K / L | Play or pause; backwards / stop / faster |
| , / . | Back / forward one frame |
| V, B, Y, U | Select, blade, slip, slide |
| Ctrl+B | Split at the playhead |
| Q / W | Cut away the start / the end of a clip up to the playhead |
| Del / Shift+Del | Delete / delete and close the gap |
| I / O, Ctrl+Shift+X | Mark in / mark out, cut out what is between them |
| Ctrl+T, Ctrl+R, Shift+F | Transition, speed, freeze frame |
| T, Shift+B, R | Title, blur box, record your voice |
| M, S | Marker, snapping on or off |
| C, Shift+C, F11 | Crop the clip, crop the whole frame, full screen |
| Alt+1 to Alt+5 | Workspaces |
| Ctrl+S, Ctrl+E | Save, export |

**Coming from version 2?** A few keys have moved: **B** is the blade now and the blur box is **Shift+B**; **C**
crops the clip and **Shift+C** the whole frame. Projects of version 2 open as they are.
[docs/PARITY.md](docs/PARITY.md) lists every feature and what became of it. The Python code of version 2 is under the tag
[v2.0.1](https://github.com/nrbrtuwu/q-edit/tree/v2.0.1).

## Formats and encoders

| | |
| --- | --- |
| **Video in** | MP4, MOV, MKV, AVI, WebM, GIF, WMV, MTS, MXF and whatever else FFmpeg reads |
| **Pictures in** | PNG, JPG, WebP, BMP, TIFF, HEIC, AVIF, PSD and more |
| **Sound in** | MP3, WAV, M4A, AAC, FLAC, OGG, Opus, WMA, AIFF and more |
| **Video out** | MP4, MOV, MKV, WebM, GIF, WebP, PNG pictures |
| **Sound out** | MP3, M4A, WAV, FLAC |

| Encoder | H.264 | H.265 | AV1 | VP9 |
| --- | :---: | :---: | :---: | :---: |
| Processor (x264, x265, SVT-AV1, libvpx) | yes | yes | yes | yes |
| AMD graphics (AMF) | yes | yes | yes | |
| NVIDIA graphics (NVENC) | yes | yes | yes | |
| Intel graphics (Quick Sync) | yes | yes | yes | |

ProRes and DNxHR are there for passing a video on to another editor. q-edit tries the graphics card's
encoders and offers the ones that work on your PC. The ARM64 build has no VP9 encoder; WebM is AV1 there.

## FAQ

**Is anything uploaded?**
No. Editing, captions and export happen on your PC. The one download q-edit makes is a speech model, from
[Hugging Face](https://huggingface.co/ggerganov/whisper.cpp), the first time you make captions.

**Why do captions take long the first time?**
The speech model is downloaded then: 190 MB for Fast, 574 MB for Accurate. Afterwards it is reused.

**Does captioning need a graphics card?**
No. q-edit uses the card through Vulkan (AMD, NVIDIA, Intel) and falls back to the processor if that
fails. The ARM64 build uses OpenCL for Snapdragon graphics.

**Where are my projects and settings?**
Projects are `.qedit` files wherever you save them; they point to your media, which stays where it is.
Settings, templates, recovery copies and speech models are in `%APPDATA%\q-edit`.

**Playback stutters. What helps?**
Choose a lower quality above the viewer (the export is not affected), or make proxies: right-click a file in
the media panel. Heavy 4K footage played backwards still stutters.

## Building and contributing

```
git clone https://github.com/nrbrtuwu/q-edit
cd q-edit
cargo run --release -p q-edit
```

This needs [Rust](https://rustup.rs), the Visual Studio C++ build tools and FFmpeg on `PATH`.
[docs/BUILDING.md](docs/BUILDING.md) has the details, also for the installers.

| Folder | What is in it |
| --- | --- |
| [crates/core](crates/core) | the project: clips, tracks, time, undo, files |
| [crates/media](crates/media) | reading files, thumbnails, speech recognition |
| [crates/render](crates/render) | the picture: layers, effects, colour, text, scopes |
| [crates/audio](crates/audio) | the mix, playing and recording |
| [crates/engine](crates/engine) | playback and export |
| [crates/app](crates/app) | the window |
| [assets](assets) | the 199 icons, drawn for q-edit, and the logo |
| [docs](docs) | [architecture](docs/ARCHITECTURE.md), [interface](docs/UI.md), [icons](docs/ICONS.md), [building](docs/BUILDING.md) |

Bug reports and ideas are welcome in the [issues](https://github.com/nrbrtuwu/q-edit/issues). For code, see
[CONTRIBUTING.md](CONTRIBUTING.md). Reports help most where nobody has tested yet: ARM hardware, voice
recording with real microphones, NVIDIA and Intel graphics cards.

## Credits

| Component | Use | Licence |
| --- | --- | --- |
| [FFmpeg](https://ffmpeg.org), builds by [BtbN](https://github.com/BtbN/FFmpeg-Builds) | reading and writing media (separate program, bundled) | GPL |
| [whisper.cpp](https://github.com/ggml-org/whisper.cpp) | speech recognition (separate program, bundled) | MIT |
| [egui](https://github.com/emilk/egui) and [wgpu](https://wgpu.rs) | the interface and the way to the graphics card | MIT / Apache-2.0 |
| [Montserrat](https://github.com/JulietaUla/Montserrat) | default caption font (bundled) | [SIL OFL](assets/fonts/Montserrat-OFL.txt) |
| [Inno Setup](https://jrsoftware.org/isinfo.php) | the installers | Inno Setup License |

[THIRD-PARTY.md](THIRD-PARTY.md) lists all of them. The footage in the screenshots is generated by
[an example of the program](crates/app/examples/demo_footage).
