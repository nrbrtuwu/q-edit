# q-edit

A small, fast desktop video editor for Windows: a multi-track timeline, automatic captions and quick
exports. Everything happens on your computer.

## Features

**Editing**
- Any number of video and audio tracks, with filmstrips, waveforms, snapping and undo; tracks can be
  named, locked, muted, hidden or heard alone
- Split, trim, ripple delete, ripple trim (Ctrl + drag an edge), paste and make room, paste only the
  settings, freeze frame, markers (also as chapters for YouTube), box selection
- Drop videos, pictures, sounds, subtitles or whole folders from Explorer; a video with several audio
  tracks (game + mic) gets one clip for each
- Speed from 10 to 400%, with or without pitch correction
- Transitions between clips: dissolve or slide

**Picture**
- Zoom, position, rotation, flip, cropping, opacity and fades, right on the preview or with sliders
- Brightness, contrast, colour and warmth, ready-made filters, slow zoom, a blurred background for videos
  of another shape, and a blur box that hides a face or a name
- Text with fonts, colours, outline, box and animations (pop, slide up, word by word)

**Sound**
- Volume, pan and fades per clip, volume per track, music that gets quieter while somebody speaks
- Auto volume (as loud as other videos online), voice clean-up, and cutting out all pauses at once
- Record your voice while the video plays

**Captions**
- Made from speech with [whisper.cpp](https://github.com/ggml-org/whisper.cpp), offline, on the GPU (AMD,
  NVIDIA, Intel via Vulkan) or the CPU, in English, Hungarian and 22 more languages. The spoken word lights
  up. The speech model (Fast 190 MB or Accurate 574 MB) is downloaded on first use
- Edit all of them as a list with find and replace; import and export .srt / .vtt

**Projects and export**
- `.qedit` projects with recovery after a crash, pictures of recent projects, and reusable templates (a
  logo or an outro that stretches to whatever video you drop in)
- Export presets by what the video is for (YouTube, TikTok, Discord under 10 MB, GIF, sound only, ...),
  your own presets, or every setting by hand: MP4 / MKV / MOV / WebM, H.264 / H.265 / AV1 / VP9, GPU
  encoding on AMD, NVIDIA and Intel
- Crop to any shape and export at any size; save a single frame as a picture

## Good to know

| Key | |
| --- | --- |
| Space, J / K / L | play and stop; slower, stop, faster |
| Ctrl+B, Q, W | split; cut away the start / the end up to the playhead |
| Del, Shift+Del | delete; delete and close the gap |
| T, B, R, M | text, blur box, record your voice, marker |
| Ctrl+T, Shift+F | transition, freeze frame |
| I, O, Ctrl+Shift+X | mark in, mark out, cut out what is between them |
| C, F11 | crop, preview on the whole screen |
| F1 | all shortcuts |

## Run from source

Needs Python 3, [FFmpeg](https://ffmpeg.org) on PATH (`winget install ffmpeg`), and:

```
pip install pillow tkinterdnd2
python clip_editor.py
```

`tkinterdnd2` is optional; without it everything works except dragging files in from Explorer.

## Tests

```
python tests/test_editor.py
```

They drive the real app with small generated videos (nothing of yours is touched) and check, among other
things, that the preview shows what the export renders. Name a group or a test to run only that:
`python tests/test_editor.py Captions Sound.test_fast_playback`. Needs only FFmpeg and Pillow.

## Build the installers

See the comments at the top of [packaging/build.ps1](packaging/build.ps1). It builds
`packaging/Output/q-edit-Setup-<version>.exe` with PyInstaller and Inno Setup and bundles FFmpeg.

[packaging/build_arm64.ps1](packaging/build_arm64.ps1) builds `q-edit-Setup-<version>-arm64.exe` for
Windows on ARM (Snapdragon PCs) on a normal x64 PC: PyInstaller can't cross-build, so it ships an ARM64
Python (unpacked from python.org's installer by `arm64_python.py`) with `clip_editor.py`, the ARM64
FFmpeg and the ARM64 whisper.cpp build with Snapdragon (Adreno) GPU support. `check_arch.py` checks
that every program file in it is ARM64. The ARM64 build is untested on real ARM hardware.

## Third-party software

The installer bundles [FFmpeg](https://ffmpeg.org) (GPL build from
[BtbN/FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds)) and
[whisper.cpp](https://github.com/ggml-org/whisper.cpp)'s whisper-cli (MIT); their licenses are installed
alongside them. The caption font [Montserrat](https://github.com/JulietaUla/Montserrat) SemiBold is
bundled under the SIL Open Font License (`fonts/Montserrat-OFL.txt`). Speech models come from [ggerganov/whisper.cpp](https://huggingface.co/ggerganov/whisper.cpp)
on Hugging Face. When running from source, put whisper-cli.exe on PATH (or unzip whisper-bin-x64.zip into
`packaging/whisper_dl/bin`) for auto captions.
