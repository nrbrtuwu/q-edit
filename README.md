<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/banner-dark.png">
  <img src="docs/images/banner-light.png" alt="q-edit: video editing on your own computer: timeline, captions, export." width="100%">
</picture>

<p align="center">
  <b>A small multi-track video editor for Windows that makes captions from speech and keeps your files on your computer.</b>
</p>

<p align="center">
  <a href="https://github.com/nrbrtuwu/q-edit/releases/latest"><img src="https://img.shields.io/github/v/release/nrbrtuwu/q-edit" alt="Latest release"></a>
  <a href="https://github.com/nrbrtuwu/q-edit/releases"><img src="https://img.shields.io/github/downloads/nrbrtuwu/q-edit/total" alt="Downloads"></a>
  <img src="https://img.shields.io/badge/Windows%2010%20%2F%2011-x64%20%7C%20ARM64-0078d4" alt="Windows 10 and 11, x64 and ARM64">
  <img src="https://img.shields.io/badge/Python-3-3776ab" alt="Written in Python 3">
</p>

<p align="center">
  <a href="#download-and-install">Download</a> ·
  <a href="#features">Features</a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="#keyboard-shortcuts">Shortcuts</a> ·
  <a href="#faq">FAQ</a> ·
  <a href="CHANGELOG.md">Changelog</a>
</p>

![The q-edit window: media, viewer with a caption, inspector, and a timeline with three video and three audio tracks](docs/images/main.png)

## Why q-edit

For cutting a clip, stacking a few layers, adding captions and exporting, you should not need an account,
an upload or a large editing suite. q-edit is one window with a timeline, a preview and an inspector. It
renders with [FFmpeg](https://ffmpeg.org), so the preview, playback and the exported file come from the
same description of your timeline. Speech recognition runs on your own machine with
[whisper.cpp](https://github.com/ggml-org/whisper.cpp).

## Features

### Captions

![Captions on a video, with the spoken word highlighted](docs/images/captions.gif)

![The captions workspace: the list of captions, the viewer and the styles in the inspector](docs/images/captions.png)

| | |
| --- | --- |
| **From speech, offline** | English, Hungarian and 22 more languages, or automatic detection. Short or long captions. |
| **Word highlight** | The word being said lights up, in a colour you pick. |
| **Styles and animation** | Ready-made styles, font, colours, outline, box, and pop, slide up or word by word. |
| **Editing** | Change one on the preview or in the inspector, or all of them in a list with find and replace. |
| **Subtitle files** | Import and export `.srt` and `.vtt`. |
| **Text** | The same tools for titles you type yourself (**T**). |

### Timeline and editing

![The timeline filling the window, with filmstrips and waveforms](docs/images/timeline.png)

| | |
| --- | --- |
| **Tracks** | Any number of video and audio tracks, with filmstrips and waveforms; name, lock, mute, hide or solo them. |
| **Cutting** | Split, trim, ripple delete, ripple trim (Ctrl + drag an edge), freeze frame, box selection. |
| **Pasting** | Paste over, paste and make room, or paste only the settings of a clip. |
| **Importing** | Drop videos, pictures, sounds, subtitles or folders from Explorer. A video with several audio tracks (game and mic) gets a clip for each. |
| **Speed** | 10 to 400 %, with or without pitch correction. |
| **Transitions and markers** | Dissolve and slide transitions; markers, which can be exported as YouTube chapters. |

### Picture and colour

![The colour workspace: scopes, viewer, colour wheels and sliders](docs/images/colour.png)

| | |
| --- | --- |
| **On the preview** | Drag to move a clip, pull a corner to scale it. |
| **Transform** | Zoom, position, rotation, flip, cropping, opacity and fades. |
| **Colour** | Brightness, contrast, saturation, temperature and ready-made filters. |
| **Effects** | Slow zoom, a blurred background for videos of another shape, a blur box that hides a face or a name. |

### Sound

![The audio workspace: timeline and mixer, with the sound settings of a clip in the inspector](docs/images/sound.png)

| | |
| --- | --- |
| **Mixing** | Volume, pan and fades per clip, volume per track, music that gets quieter while somebody speaks. |
| **Voice** | Clean-up, auto volume (as loud as other videos online), cutting out all pauses at once. |
| **Recording** | Record your voice while the video plays (**R**). |

### Projects and export

<table>
  <tr>
    <td width="50%" valign="top"><img src="docs/images/export.png" alt="The export workspace with presets by purpose and the detailed options"></td>
    <td width="50%" valign="top"><img src="docs/images/start.png" alt="The start window with recent projects and project shapes"></td>
  </tr>
</table>

| | |
| --- | --- |
| **Presets by purpose** | YouTube, TikTok, Discord under 10 MB, GIF, sound only and more, plus your own presets. |
| **Every setting** | Format, codec, encoder speed, quality or target size, frame rate, sound. |
| **Shapes** | Wide, tall, square, portrait or any size; crop the whole video and save single frames. |
| **Projects** | `.qedit` files, recovery after a crash, finding moved files again. |
| **Templates** | Keep a logo or an outro in place for every new video. |

## Download and install

Get the installer from the [latest release](https://github.com/nrbrtuwu/q-edit/releases/latest):

| Your PC | File |
| --- | --- |
| Intel or AMD (most PCs) | `q-edit-Setup-<version>.exe` |
| Windows on ARM (Snapdragon) | `q-edit-Setup-<version>-arm64.exe` (not yet tested on ARM hardware) |

FFmpeg and whisper.cpp are included, so there is nothing else to install. By default q-edit is installed
for your user only and needs no administrator rights.

**Windows SmartScreen** may show "Windows protected your PC". That is because the installer is not
code-signed, so Windows does not know the publisher. Click **More info**, then **Run anyway**. If you
would rather not, [run it from source](#run-from-source).

## Quick start

1. Start q-edit and pick a shape in the Projects window (or **From a video…**).
2. Drag your videos, pictures and music onto the timeline.
3. Cut: move the playhead and press **Ctrl+B** to split, **Del** to delete, or drag a clip's edge to trim.
4. Right-click a clip with speech and choose **Auto captions…**.
5. Press **Ctrl+E**, choose what the video is for, and export.

## Keyboard shortcuts

Press **F1** in the app for the full list.

| Keys | Action |
| --- | --- |
| Space | Play / pause |
| J / K / L | Slower / stop / faster |
| , / . | Back / forward one frame |
| Ctrl+B | Split at the playhead |
| Q / W | Cut away the start / the end of a clip up to the playhead |
| Del / Shift+Del | Delete / delete and close the gap |
| T / B / R | Text / blur box / record your voice |
| Ctrl+T, Shift+F | Transition, freeze frame |
| I / O | Mark in / mark out |
| Ctrl+Shift+X | Cut out what is between the marks |
| M | Marker |
| C, F11 | Crop, fullscreen preview |
| Ctrl+S, Ctrl+E | Save, export |

## Formats and encoders

| | |
| --- | --- |
| **Video in** | MP4, MOV, MKV, AVI, WebM, M4V, GIF, WMV, FLV, TS, MTS, M2TS, MPG, MPEG, 3GP, OGV |
| **Pictures in** | PNG, JPG, BMP, WebP |
| **Sound in** | MP3, WAV, M4A, AAC, FLAC, OGG, Opus, WMA |
| **Subtitles in and out** | SRT, VTT |
| **Video out** | MP4, MKV, MOV, WebM, GIF |
| **Sound out** | MP3, M4A, WAV |

| Encoder | H.264 | H.265 | AV1 | VP9 |
| --- | :---: | :---: | :---: | :---: |
| Processor (x264, x265, SVT-AV1, libvpx) | yes | yes | yes | yes |
| AMD graphics (AMF) | yes | yes | yes | |
| NVIDIA graphics (NVENC) | yes | yes | yes | |
| Intel graphics (Quick Sync) | yes | yes | yes | |

q-edit tests the graphics card encoders when it starts and offers the ones that work on your PC. Which of
them that is depends on the card and its driver. The ARM64 build has no VP9 encoder; WebM is AV1 there.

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
The installed app keeps settings, templates, recovery copies and speech models in `%APPDATA%\q-edit`.
From source, settings and templates are kept next to the script.

**What happens after a crash?**
Unsaved work is saved to a recovery copy every 20 seconds and offered at the next start.

## Run from source

Needs Python 3, FFmpeg on PATH (`winget install ffmpeg`), and:

```
git clone https://github.com/nrbrtuwu/q-edit
cd q-edit
pip install pillow tkinterdnd2
python clip_editor.py
```

`tkinterdnd2` is optional; without it everything works except dragging files in from Explorer. For auto
captions, put `whisper-cli.exe` on PATH, or unzip `whisper-bin-x64.zip` from the
[whisper.cpp releases](https://github.com/ggml-org/whisper.cpp/releases) into `packaging/whisper_dl/bin`.

## Tests

```
python tests/test_editor.py
```

The tests drive the real app with small generated videos (your files are not touched) and check, among
other things, that the preview shows what the export renders. Name a group or a test to run only that:
`python tests/test_editor.py Captions Sound.test_fast_playback`. They need FFmpeg and Pillow.

## Building the installers

| Script | Result |
| --- | --- |
| [packaging/build.ps1](packaging/build.ps1) | `packaging/Output/q-edit-Setup-<version>.exe`, with PyInstaller and Inno Setup |
| [packaging/build_arm64.ps1](packaging/build_arm64.ps1) | `q-edit-Setup-<version>-arm64.exe`, built on an x64 PC |

The downloads each one needs first are listed in the comments at its top. PyInstaller cannot cross-build,
so the ARM64 installer ships an ARM64 Python with `clip_editor.py` instead of a packaged program.

## Project structure

```
clip_editor.py        the whole application
video_edit.py         older command-line tool: trim, crop, watermark
fonts/                the bundled caption font
tests/                tests that drive the app
packaging/            installer scripts
tools/make_demo.py    renders the footage seen in the screenshots
docs/images/          pictures for this page
```

## Roadmap

- A native rewrite in Rust with a Vulkan-drawn interface is in the works on the `rust` branch.
- Testing that has not been done yet and where reports help: ARM hardware, voice recording with a real
  microphone, NVIDIA and Intel graphics cards.

## Contributing

Bug reports and ideas are welcome in the [issues](https://github.com/nrbrtuwu/q-edit/issues). Code
changes: see [CONTRIBUTING.md](CONTRIBUTING.md).

## Credits

| Component | Use | Licence |
| --- | --- | --- |
| [FFmpeg](https://ffmpeg.org), builds by [BtbN](https://github.com/BtbN/FFmpeg-Builds) | decoding, rendering, export (bundled) | GPL |
| [whisper.cpp](https://github.com/ggml-org/whisper.cpp) | speech recognition (bundled) | MIT |
| [llama.cpp](https://github.com/ggml-org/llama.cpp) `ggml-vulkan.dll` | captions on the graphics card (x64, bundled) | MIT |
| [Montserrat](https://github.com/JulietaUla/Montserrat) SemiBold | default caption font (bundled) | [SIL OFL](fonts/Montserrat-OFL.txt) |
| [Python](https://www.python.org) | the language; bundled in the installers | PSF |
| [Pillow](https://python-pillow.org) | preview pictures | MIT-CMU |
| [tkinterdnd2](https://github.com/Eliav2/tkinterdnd2) | drag and drop from Explorer | MIT |
| [PyInstaller](https://pyinstaller.org) | packaging the x64 app | GPL with an exception for packaged apps |
| [Inno Setup](https://jrsoftware.org/isinfo.php) | the installers | Inno Setup License |

The footage in the screenshots is generated by `tools/make_demo.py`.
