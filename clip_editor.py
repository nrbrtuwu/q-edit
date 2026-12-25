#!/usr/bin/env python3
"""
q-edit: a small dark-mode multi-track video editor (cut, splice, crop, export).

Needs:  Python 3, FFmpeg on PATH (ffplay too, for preview sound), Pillow, tkinterdnd2 (optional,
        for dragging files in from Explorer)
        winget install ffmpeg
        pip install pillow tkinterdnd2
Run:    python clip_editor.py

Shortcuts: Help > Keyboard shortcuts (F1), listed in App.shortcuts().
"""

import copy
import ctypes
from array import array
import hashlib
import html
import json
import locale
import math
import os
import queue
import re
import shutil
import struct
import subprocess
import sys
import threading
import time
import tkinter as tk
import traceback
import urllib.request
import wave
import webbrowser
import tkinter.font as tkfont
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from fractions import Fraction
from io import BytesIO
from pathlib import Path
from tkinter import colorchooser, filedialog, messagebox, simpledialog, ttk

try:
    from PIL import Image, ImageDraw, ImageFilter, ImageFont, ImageOps, ImageTk
except ImportError:
    print("Pillow is missing. Install it with:  pip install pillow")
    sys.exit(1)

try:   # drag and drop from Explorer (pip install tkinterdnd2); the app works without it
    from tkinterdnd2 import DND_FILES, TkinterDnD
except ImportError:
    TkinterDnD = None


NOWIN = subprocess.CREATE_NO_WINDOW if os.name == "nt" else 0
# background work (thumbnails, waveforms) yields the CPU to the UI and playback
BGWIN = NOWIN | (subprocess.BELOW_NORMAL_PRIORITY_CLASS if os.name == "nt" else 0)
# project resolutions offered in the Projects window and in File > Project settings
RESOLUTIONS = ["1920x1080   16:9 Full HD", "1080x1920   9:16 vertical (TikTok, Reels, Shorts)",
               "3840x2160   16:9 4K", "2560x1440   16:9 1440p", "1280x720   16:9 HD",
               "1080x1080   1:1 square", "1080x1350   4:5 portrait", "1440x1080   4:3"]
GUIDES = ["None", "Safe area", "Thirds"]
WEBSITE = "https://github.com/nrbrtuwu/q-edit"
RATIOS = {"Free": None, "16:9": 16 / 9, "9:16": 9 / 16, "1:1": 1.0, "4:5": 4 / 5, "4:3": 4 / 3}
HANDLE = 6
MIN_CROP = 32
PREVIEW_FPS_CAP = 30
SOUND_LEAD = 0.12   # s: ffplay needs about this long to open the device, so its sound starts ahead
IMAGE_EXT = {".png", ".jpg", ".jpeg", ".jfif", ".bmp", ".webp"}
VIDEO_EXT = {".mp4", ".mov", ".mkv", ".avi", ".webm", ".m4v", ".gif", ".wmv", ".flv", ".ts", ".mts",
             ".m2ts", ".mpg", ".mpeg", ".3gp", ".ogv"}
AUDIO_EXT = {".mp3", ".wav", ".m4a", ".aac", ".flac", ".ogg", ".opus", ".wma"}
SUB_EXT = {".srt", ".vtt"}   # subtitle files: they become captions
MEDIA_EXT = IMAGE_EXT | VIDEO_EXT | AUDIO_EXT | SUB_EXT
IMAGE_DUR = 5.0
MIN_CLIP = 0.05
MEDIA_TYPES = [(name, " ".join(f"*{e}" for e in sorted(exts))) for name, exts in (
    ("Media", MEDIA_EXT), ("Videos", VIDEO_EXT), ("Images", IMAGE_EXT), ("Sound", AUDIO_EXT),
    ("Subtitles", SUB_EXT))] + \
    [("All files", "*.*")]
APP_VERSION = "2.0.1"
# True when installed: the x64 build's q-edit.exe, or the ARM64 build, which runs this script
# on its own ARM64 Python and ships an "installed" marker file next to it
FROZEN = getattr(sys, "frozen", False) or (Path(__file__).parent / "installed").exists()
APP_DIR = Path(sys.executable).parent if getattr(sys, "frozen", False) else Path(__file__).parent
DATA_DIR = Path(getattr(sys, "_MEIPASS", APP_DIR))
ICON_FILE = DATA_DIR / "clip_editor.ico"
# the install folder is read-only, so the installed app keeps settings in %APPDATA%
SETTINGS_FILE = (Path(os.environ.get("APPDATA", Path.home())) / "q-edit" / "settings.json"
                 if FROZEN else APP_DIR / "clip_editor_settings.json")
PROJECT_EXT = ".qedit"
PROJECT_TYPES = [("q-edit project", "*.qedit")]
TEMPLATES_DIR = SETTINGS_FILE.parent / "templates"   # one folder per template, media copied in
# auto captions: whisper.cpp's whisper-cli turns speech into timed words; the speech model is
# downloaded the first time (shared by the script and the installed app, as it is large)
USER_DIR = Path(os.environ.get("APPDATA", Path.home())) / "q-edit"
MODELS_DIR = USER_DIR / "models"
CACHE_DIR = USER_DIR / "cache"   # caption .ass files, the caption font, the clips' audio for whisper
RECOVERY_DIR = USER_DIR / "recovery"   # unsaved work, written while editing; see App.autosave()
AUTOSAVE_SECS = 20
MODEL_URL = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/"
WHISPER_MODELS = {"Fast": ("ggml-small-q5_1.bin", 190), "Accurate": ("ggml-large-v3-turbo-q5_0.bin", 574)}
DTW_PRESETS = {"ggml-small-q5_1.bin": "small", "ggml-large-v3-turbo-q5_0.bin": "large.v3.turbo"}
# whisper's DTW word times come out this late; measured against speech with known word times
# (with the snap to the sound's onset after it: typical error 50 ms, none over 0.3 s)
DTW_SHIFT = 0.17
CAPTION_LANGS = {"English": "en", "Hungarian": "hu", "Detect automatically": "auto", "Croatian": "hr",
                 "Czech": "cs", "Danish": "da", "Dutch": "nl", "Finnish": "fi", "French": "fr",
                 "German": "de", "Greek": "el", "Indonesian": "id", "Italian": "it",
                 "Norwegian": "no", "Polish": "pl", "Portuguese": "pt", "Romanian": "ro",
                 "Russian": "ru", "Serbian": "sr", "Slovak": "sk", "Slovenian": "sl",
                 "Spanish": "es", "Swedish": "sv", "Turkish": "tr", "Ukrainian": "uk"}
CAPTION_LENGTHS = {"Short (a few words, TikTok style)": 18, "Long (up to two lines)": 42}
FONTS_DIR = Path(os.environ.get("WINDIR", r"C:\Windows")) / "Fonts"
# default caption font: comes with q-edit (fonts/, SIL OFL), the free stand-in for Proxima Nova
# Semibold, TikTok's "Classic" text style
CAPTION_FONT = "Montserrat SemiBold"
CAPTION_POS = -0.27   # where captions go, in frame heights above the middle
FALLBACK_FONTS = ["Montserrat SemiBold", "Segoe UI Bold", "Arial Bold"]   # for missing fonts / letters
# a few of the most common words, to tell English and Hungarian sentences apart
EN_WORDS = set("""the a an and or but of to in on at for with is are was were be been it this that
these those you your i we they he she my our me us not no do does did have has had will would can
could just so what if there here all about from up out get got like know""".split())
HU_WORDS = set("""a az és hogy nem is egy de ez az meg van volt lesz csak már még mert ha mint vagy
itt ott én te ő mi ti ők nekem neked engem téged ezt azt sem pedig akkor most nagyon kell lehet
igen jó mit miért hol hogyan vagyok vagy vagyunk szia sziasztok köszönöm""".split())
HU_LETTERS = set("áéíóöőúüű")
HL_COLORS = {"Yellow": "#FFE000", "Green": "#3CFF6A", "Cyan": "#3CDCFF", "Pink": "#FF50D2",
             "Orange": "#FF9A1E", "Red": "#FF3C3C"}   # the spoken word in a caption
PALETTE = dict({"White": "#FFFFFF", "Black": "#000000", "Grey": "#808080"}, **HL_COLORS,
               **{"Blue": "#2E7BFF", "Purple": "#9A4DFF"})
# looks for captions and texts; the keys are clip settings (see CLIP_DEFAULTS)
# how a caption or text comes in
TEXT_ANIMS = ["None", "Pop", "Slide up", "Word by word"]
SLIDE_SECS, SLIDE_WAY = 0.15, 0.04   # seconds; share of the frame's height


def pop_size(t):
    """How big a caption that pops in is, t seconds after its start."""
    if t < 0.12:
        return 0.6 + 0.5 * max(t, 0) / 0.12
    return 1.1 - 0.1 * (t - 0.12) / 0.08 if t < 0.2 else 1.0


TEXT_LOOK = ("font", "text_color", "outline", "outline_color", "box", "box_color", "upper",
             "highlight", "hl_color", "anim")
TEXT_STYLES = {
    "Classic": {},
    "Boxed": {"outline": 0.0, "box": 75.0},
    "Black on white": {"text_color": "#000000", "outline": 0.0, "box": 100.0, "box_color": "#FFFFFF",
                       "hl_color": "Red"},
    "Loud": {"upper": True, "outline": 170.0, "hl_color": "Green"},
    "Yellow": {"text_color": "#FFE000", "outline": 130.0, "hl_color": "#FFFFFF"},
    "Plain": {"outline": 0.0, "highlight": False}}


def migrate_settings_dir():
    """Before 1.1.1 the app was called Clip Editor and kept its settings in %APPDATA%\\Clip Editor."""
    old = SETTINGS_FILE.parent.parent / "Clip Editor"
    if FROZEN and old.is_dir() and not SETTINGS_FILE.parent.exists():
        try:
            old.rename(SETTINGS_FILE.parent)
        except OSError:
            pass


def load_settings():
    """{"export": {...last export settings}, "preview_volume": int, "recent": [project paths]}"""
    try:
        s = json.loads(SETTINGS_FILE.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {}
    if not isinstance(s, dict):
        return {}
    return {"export": s} if "preset" in s else s   # 1.0.0 stored the export settings bare


def save_settings(s):
    try:
        SETTINGS_FILE.parent.mkdir(parents=True, exist_ok=True)
        tmp = SETTINGS_FILE.with_suffix(".tmp")   # replaced in one go: a crash can't cut it in half
        tmp.write_text(json.dumps(s, indent=2), encoding="utf-8")
        os.replace(tmp, SETTINGS_FILE)
    except OSError:
        pass


def lock_file(path):
    """Opens and locks a small file for as long as this process lives (Windows lets go of it
    even after a crash). None when another running q-edit holds it."""
    try:
        path.parent.mkdir(parents=True, exist_ok=True)
        f = open(path, "a+b")
    except OSError:
        return None
    try:
        if os.name == "nt":
            import msvcrt
            f.seek(0)
            msvcrt.locking(f.fileno(), msvcrt.LK_NBLCK, 1)
        else:
            import fcntl
            fcntl.flock(f, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except OSError:
        f.close()
        return None
    return f


def lost_projects():
    """[(file, data)] of work that a crashed q-edit left behind, newest first. The files of
    other q-edit windows that are still open are skipped: their lock is taken."""
    out = []
    for f in RECOVERY_DIR.glob("*" + PROJECT_EXT) if RECOVERY_DIR.is_dir() else []:
        lock = lock_file(f.with_suffix(".lock"))
        if not lock:
            continue
        lock.close()
        try:
            data = json.loads(f.read_text(encoding="utf-8"))
            if data.get("app") == "q-edit" and data.get("clips"):
                out.append((f, data))
                continue
        except (OSError, ValueError, AttributeError):
            pass
        forget_recovery(f)
    return sorted(out, key=lambda x: x[1].get("recovery", {}).get("time", 0), reverse=True)


def forget_recovery(f):
    for p in (f, f.with_suffix(".lock")):
        try:
            os.remove(p)
        except OSError:
            pass


def log_error(text):
    """Unexpected errors go to errors.log (the installed app has no console to print them to)."""
    try:
        USER_DIR.mkdir(parents=True, exist_ok=True)
        log = USER_DIR / "errors.log"
        if log.exists() and log.stat().st_size > 500_000:
            log.unlink()
        with open(log, "a", encoding="utf-8") as f:
            f.write(f"--- {time.strftime('%Y-%m-%d %H:%M:%S')}  q-edit {APP_VERSION}\n{text}\n")
    except OSError:
        pass

# ---------------------------------------------------------------- theme
BG, PANEL, FIELD, BORDER = "#16161a", "#1e1e24", "#2a2a33", "#383844"
FG, MUTED, ACCENT, ACCENT_H = "#e8e8ee", "#8c8c9a", "#5b8cff", "#7ca3ff"
HOVER, CANVAS_BG, CUT = "#34343f", "#0e0e11", "#2f4f9e"
UI_FONT = ("Segoe UI", 10)
SMALL_FONT = ("Segoe UI", 9)
# timeline
HEAD_W, RULER_H, VT_H, AT_H = 138, 24, 58, 44
EDGE, SNAP_PX = 6, 8
LANE, HEAD_BG, PLAYHEAD = "#1a1a20", "#25252d", "#ff4d4d"
CLIP_V, CLIP_V_D, CLIP_A, CLIP_A_D = "#3b5f8f", "#2a4468", "#2f7a55", "#1f553b"
CLIP_C, CLIP_C_D = "#9a6a2a", "#6e4b1c"   # captions
CLIP_B, CLIP_B_D = "#6b4a94", "#4c346b"   # blur boxes
TICKS = [0.1, 0.2, 0.5, 1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 1800]
TRACK_MIN_H, TRACK_MAX_H = 24, 160
# per-clip settings edited in the inspector; stored flat on the clip dict, missing = default
CLIP_DEFAULTS = {"zoom": 1.0, "pos_x": 0.0, "pos_y": 0.0, "rotation": 0.0, "flip_h": False,
                 "flip_v": False, "crop_l": 0.0, "crop_r": 0.0, "crop_t": 0.0, "crop_b": 0.0,
                 "opacity": 100.0, "fade_in": 0.0, "fade_out": 0.0, "volume": 0.0, "pan": 0.0,
                 "bright": 0.0, "contrast": 0.0, "satur": 0.0, "temp": 0.0, "blur_bg": False,
                 "slow_zoom": 0.0, "anim": "None", "hide": "Blur", "box_w": 30.0, "box_h": 20.0, "strength": 50.0,
                 "trans": 0.0, "trans_kind": "Dissolve", "clean": False, "speed": 100.0, "keep_pitch": True, "highlight": True, "hl_color": "Yellow",
                 "font": "Montserrat SemiBold", "text_color": "#FFFFFF", "outline": 100.0,
                 "outline_color": "#000000", "box": 0.0, "box_color": "#000000", "upper": False}
THUMB_H = 72          # height thumbnails are extracted at
PEAKS_PER_SEC = 100   # waveform resolution
# speech without hum and hiss, and evenly loud. The noise filter's output is 25 ms late
CLEAN_VOICE = ["highpass=f=80", "afftdn=nr=12:nf=-40:tn=1", "atrim=start_sample=1200",
               "asetpts=PTS-STARTPTS",
               "acompressor=threshold=0.1:ratio=3:attack=10:release=200:makeup=2"]
DUCK = "sidechaincompress=threshold=0.03:ratio=8:attack=20:release=400"   # music under a voice
LIMIT = "alimiter=limit=0.95:level=0:latency=1"   # loud parts are held back instead of crackling
LOUDNESS = -16.0      # LUFS "Auto volume" aims for: as loud as speech in most online videos
COLOURS = ("bright", "contrast", "satur", "temp")
FILTERS = {"None": {}, "Vivid": {"contrast": 12.0, "satur": 30.0},
           "Warm": {"temp": 35.0, "satur": 8.0}, "Cold": {"temp": -35.0},
           "Black & white": {"satur": -100.0, "contrast": 10.0},
           "Faded": {"contrast": -25.0, "bright": 8.0, "satur": -20.0},
           "Night": {"bright": -20.0, "contrast": 10.0, "temp": -30.0},
           "Old film": {"satur": -65.0, "temp": 60.0, "contrast": -8.0}}
# how a clip comes in over the one before it: which way it slides, as shares of the frame
TRANSITIONS = {"Dissolve": None, "Slide from the right": (1, 0), "Slide from the left": (-1, 0),
               "Slide from below": (0, 1), "Slide from above": (0, -1)}
TRACK_DB = (6, 3, 0, -3, -6, -10, -15, -20, -30)
# glyphs from Segoe Fluent Icons / Segoe MDL2 Assets (built into Windows 10/11)
ICON = {k: chr(int(v, 16)) for k, v in dict(
    open="E8E5", add="E710", image="EB9F", video="E714", music="E8D6", cut="E8C6",
    delete="E74D", ripple="E750", undo="E7A7", redo="E7A6", zin="E8A3", zout="E71F", fit="E9A6",
    export="E898", vol="E767", mute="E74F", link="E71B", loop="E8EE", play="E768", pause="E769",
    prev="E892", lock="E72E", crop="E7A8", captions="E7F0", folder="E8B7", next="E893", cancel="E711", eye="E7B3", hide="ED1A", text="E8D2").items()}
ICON_FONT = "Segoe MDL2 Assets"  # replaced by Segoe Fluent Icons in apply_theme when installed


def apply_theme(root):
    global ICON_FONT
    if "Segoe Fluent Icons" in tkfont.families(root):
        ICON_FONT = "Segoe Fluent Icons"
    st = ttk.Style(root)
    st.theme_use("clam")
    root.configure(bg=BG)
    st.configure(".", background=BG, foreground=FG, fieldbackground=FIELD, bordercolor=BORDER,
                 lightcolor=BG, darkcolor=BG, troughcolor=FIELD, focuscolor=BG,
                 selectbackground=ACCENT, selectforeground="white", insertcolor=FG, font=UI_FONT)
    for name, bg in (("TFrame", BG), ("Panel.TFrame", PANEL)):
        st.configure(name, background=bg)
    st.configure("TLabel", background=BG, foreground=FG)
    st.configure("Panel.TLabel", background=PANEL, foreground=FG)
    st.configure("Muted.TLabel", background=BG, foreground=MUTED)
    st.configure("PanelMuted.TLabel", background=PANEL, foreground=MUTED)
    st.configure("Head.TLabel", background=BG, foreground=ACCENT, font=("Segoe UI Semibold", 10))
    st.configure("Time.TLabel", background=PANEL, foreground=FG, font=("Consolas", 10))

    st.configure("TButton", background=FIELD, foreground=FG, bordercolor=BORDER, lightcolor=FIELD,
                 darkcolor=FIELD, padding=(12, 6), relief="flat")
    st.map("TButton",
           background=[("disabled", PANEL), ("pressed", BORDER), ("active", HOVER)],
           lightcolor=[("pressed", BORDER), ("active", HOVER)],
           darkcolor=[("pressed", BORDER), ("active", HOVER)],
           bordercolor=[("active", ACCENT)], foreground=[("disabled", MUTED)])
    st.configure("Accent.TButton", background=ACCENT, foreground="white", bordercolor=ACCENT,
                 lightcolor=ACCENT, darkcolor=ACCENT, font=("Segoe UI Semibold", 10))
    st.map("Accent.TButton",
           background=[("disabled", BORDER), ("pressed", "#4a76e0"), ("active", ACCENT_H)],
           lightcolor=[("pressed", "#4a76e0"), ("active", ACCENT_H)],
           darkcolor=[("pressed", "#4a76e0"), ("active", ACCENT_H)],
           bordercolor=[("active", ACCENT_H)])
    # compact flat toolbar buttons; ToolOn = toggled on
    for sty, bg, fg in (("Tool.TButton", PANEL, FG), ("ToolOn.TButton", "#2d3f66", "white"),
                        ("Bar.TButton", BG, FG)):
        st.configure(sty, background=bg, foreground=fg, bordercolor=bg, lightcolor=bg,
                     darkcolor=bg, padding=(7, 3), font=(ICON_FONT, 11))
        st.map(sty, background=[("disabled", bg), ("pressed", BORDER), ("active", HOVER)],
               lightcolor=[("pressed", BORDER), ("active", HOVER)],
               darkcolor=[("pressed", BORDER), ("active", HOVER)],
               bordercolor=[("active", HOVER)], foreground=[("disabled", MUTED)])
    for sty in ("ToolText.TButton", "ToolTextOn.TButton"):
        st.configure(sty, padding=(6, 3), font=SMALL_FONT)
    st.configure("ToolText.TButton", background=PANEL, bordercolor=PANEL, lightcolor=PANEL,
                 darkcolor=PANEL)
    st.configure("ToolTextOn.TButton", background="#2d3f66", foreground="white",
                 bordercolor="#2d3f66", lightcolor="#2d3f66", darkcolor="#2d3f66")
    st.configure("PlayTool.TButton", background=ACCENT, foreground="white", bordercolor=ACCENT,
                 lightcolor=ACCENT, darkcolor=ACCENT, padding=(10, 3), font=(ICON_FONT, 11))
    st.map("PlayTool.TButton", background=[("active", ACCENT_H)], lightcolor=[("active", ACCENT_H)],
           darkcolor=[("active", ACCENT_H)], bordercolor=[("active", ACCENT_H)])
    st.configure("Small.Accent.TButton", padding=(12, 3))
    st.configure("Flat.TButton", background=BG, foreground=ACCENT, bordercolor=BG, lightcolor=BG,
                 darkcolor=BG, padding=(0, 3))
    st.map("Flat.TButton", background=[("active", BG)], foreground=[("active", ACCENT_H)],
           bordercolor=[("active", BG)], lightcolor=[("active", BG)], darkcolor=[("active", BG)])
    for sty in ("Tool.TButton", "ToolOn.TButton", "Bar.TButton", "ToolText.TButton",
                "ToolTextOn.TButton", "PlayTool.TButton"):
        st.configure(sty, width=0)
    for sty, fg in (("Quiet.TButton", MUTED), ("QuietOn.TButton", ACCENT_H)):   # text in the menu bar
        st.configure(sty, background=BG, foreground=fg, bordercolor=BG, lightcolor=BG, darkcolor=BG,
                     padding=(8, 3), width=0)
        st.map(sty, background=[("pressed", BORDER), ("active", HOVER)], foreground=[("active", FG)],
               lightcolor=[("active", HOVER)], darkcolor=[("active", HOVER)],
               bordercolor=[("active", HOVER)])
    st.configure("Label.ToolText.TButton", foreground=FG, padding=(7, 3))
    st.configure("Chip.TButton", padding=(9, 3), font=SMALL_FONT, width=0)   # small, in a panel
    st.configure("Bar.TFrame", background=BG)
    st.configure("Small.TCombobox", padding=2)
    st.configure("Small.TEntry", padding=3)

    st.configure("TCombobox", fieldbackground=FIELD, background=FIELD, foreground=FG, arrowcolor=FG,
                 bordercolor=BORDER, lightcolor=FIELD, darkcolor=FIELD, padding=4)
    st.map("TCombobox", fieldbackground=[("readonly", FIELD), ("disabled", PANEL)],
           foreground=[("readonly", FG), ("disabled", MUTED)],
           selectbackground=[("readonly", FIELD)], selectforeground=[("readonly", FG)],
           bordercolor=[("focus", ACCENT), ("hover", ACCENT)], background=[("active", HOVER)])
    root.option_add("*TCombobox*Listbox.background", FIELD)
    root.option_add("*TCombobox*Listbox.foreground", FG)
    root.option_add("*TCombobox*Listbox.selectBackground", ACCENT)
    root.option_add("*TCombobox*Listbox.selectForeground", "white")
    root.option_add("*TCombobox*Listbox.font", UI_FONT)
    root.option_add("*TCombobox*Listbox.borderWidth", 0)

    st.configure("TEntry", fieldbackground=FIELD, foreground=FG, bordercolor=BORDER,
                 lightcolor=FIELD, darkcolor=FIELD, padding=5, insertcolor=FG)
    st.map("TEntry", bordercolor=[("focus", ACCENT)], fieldbackground=[("disabled", PANEL)],
           foreground=[("disabled", MUTED)])
    for sty, bg in (("Horizontal.TScale", BG), ("Panel.Horizontal.TScale", PANEL)):
        st.configure(sty, background=ACCENT, troughcolor=FIELD, bordercolor=bg,
                     lightcolor=ACCENT, darkcolor=ACCENT, gripcount=0, sliderthickness=14)
        st.map(sty, background=[("active", ACCENT_H)])
    st.configure("Horizontal.TProgressbar", background=ACCENT, troughcolor=FIELD, bordercolor=PANEL,
                 lightcolor=ACCENT, darkcolor=ACCENT, thickness=8)
    tick_boxes(root, st)
    for sty, bg in (("TCheckbutton", BG), ("Panel.TCheckbutton", PANEL),
                    ("TRadiobutton", BG), ("Panel.TRadiobutton", PANEL)):
        st.configure(sty, background=bg, foreground=FG, padding=(0, 2))
        st.map(sty, background=[("active", bg)], foreground=[("disabled", MUTED)])
    st.configure("TSeparator", background=BORDER)
    # scrollbars without arrows; they disappear while everything fits (Tk disables them then)
    for way, sticky in (("Horizontal", "we"), ("Vertical", "ns")):
        st.layout(f"{way}.TScrollbar", [(f"{way}.Scrollbar.trough", {"sticky": sticky, "children": [
            (f"{way}.Scrollbar.thumb", {"expand": "1", "sticky": "nswe"})]})])
        for sty, bg in ((f"{way}.TScrollbar", BG), (f"Panel.{way}.TScrollbar", PANEL)):
            st.configure(sty, background=BORDER, troughcolor=bg, bordercolor=bg, lightcolor=BORDER,
                         darkcolor=BORDER, gripcount=0, arrowsize=11, width=11)
            st.map(sty, **{k: [("disabled", bg), ("pressed", MUTED), ("active", "#4c4c5c")]
                           for k in ("background", "lightcolor", "darkcolor")})


def tick_boxes(root, st):
    """Check boxes and radio buttons drawn by us: the theme's own are a few pixels big on a sharp
    screen."""
    px = round(16 * root.winfo_fpixels("1i") / 96)
    big = 4   # drawn larger, then made smaller: smooth edges
    root.tick_images = []

    def draw(round_, on, edge, fill):
        n, w = px * big, max(1, round(px / 12)) * big
        im = Image.new("RGBA", (n + round(px * 0.45) * big, n))   # with the gap before the text
        d = ImageDraw.Draw(im)
        box = (big // 2, big // 2, n - big // 2 - 1, n - big // 2 - 1)
        if round_:
            d.ellipse(box, fill=fill, outline=edge, width=w)
            if on:
                d.ellipse([n * 0.31, n * 0.31, n * 0.69 - 1, n * 0.69 - 1], fill=on)
        else:
            d.rounded_rectangle(box, n * 0.2, fill=fill, outline=edge, width=w)
            if on:
                d.line([(n * 0.25, n * 0.52), (n * 0.43, n * 0.70), (n * 0.76, n * 0.32)], fill=on,
                       width=round(n * 0.12), joint="curve")
        ph = ImageTk.PhotoImage(im.resize((im.width // big, px), Image.LANCZOS), master=root)
        root.tick_images.append(ph)   # Tk itself doesn't keep them
        return ph

    for name, round_ in (("Checkbutton", False), ("Radiobutton", True)):
        st.element_create(f"q.{name}", "image", draw(round_, None, "#5a5a6a", FIELD),
                          ("disabled", "selected", draw(round_, MUTED, BORDER, PANEL)),
                          ("disabled", draw(round_, None, BORDER, PANEL)),
                          ("selected", "active", draw(round_, "white", ACCENT_H, ACCENT_H)),
                          ("selected", draw(round_, "white", ACCENT, ACCENT)),
                          ("active", draw(round_, None, ACCENT, HOVER)))
        st.layout(f"T{name}", [(f"{name}.padding", {"sticky": "nswe", "children": [
            (f"q.{name}", {"side": "left", "sticky": ""}),
            (f"{name}.label", {"side": "left", "sticky": "nswe"})]})])


def icon_picture(master, icon, color=FG):
    """An icon as a picture, to stand in a button next to its label; None without the icon font."""
    name = "SegoeIcons.ttf" if ICON_FONT == "Segoe Fluent Icons" else "segmdl2.ttf"
    px = round(15 * master.winfo_fpixels("1i") / 96)
    try:
        font = ImageFont.truetype(str(Path(os.environ.get("WINDIR", "C:/Windows")) / "Fonts" / name), px)
    except OSError:
        return None
    im = Image.new("RGBA", (px + 2, px + 2))
    ImageDraw.Draw(im).text((im.width / 2, im.height / 2), ICON[icon], font=font, fill=color, anchor="mm")
    return ImageTk.PhotoImage(im, master=master)


def dark_titlebar(win):
    if os.name != "nt":
        return
    try:
        win.update_idletasks()
        hwnd = ctypes.windll.user32.GetParent(win.winfo_id())
        val = ctypes.c_int(1)
        for attr in (20, 19):
            if ctypes.windll.dwmapi.DwmSetWindowAttribute(
                    hwnd, attr, ctypes.byref(val), ctypes.sizeof(val)) == 0:
                break
    except Exception:
        pass


# ---------------------------------------------------------------- ffmpeg helpers
def cp(clip, key):
    return clip.get(key, CLIP_DEFAULTS[key])


def warmth(c):
    """What the clip's temperature multiplies red, green and blue by; its brightness stays."""
    t = cp(c, "temp") / 400
    n = 0.2126 * (1 + t) + 0.7152 + 0.0722 * (1 - t)
    return (1 + t) / n, 1 / n, (1 - t) / n


def tone(c):
    """(contrast, saturation as factors, brightness to add with 1 = white)."""
    return 1 + cp(c, "contrast") / 100, 1 + cp(c, "satur") / 100, cp(c, "bright") / 250


def tint(im, c):
    """The clip's colour settings on a PIL picture, the way video_chain() does it in FFmpeg."""
    if not any(cp(c, k) for k in COLOURS):
        return im
    alpha = im.getchannel("A") if im.mode == "RGBA" else None
    im = im.convert("RGB")
    if cp(c, "temp"):
        r, g, b = warmth(c)
        im = im.convert("RGB", (r, 0, 0, 0, 0, g, 0, 0, 0, 0, b, 0))
    k, s, add = tone(c)
    if (k, s, add) != (1, 1, 0):
        y = [w * (k - s) for w in (0.2126, 0.7152, 0.0722)]
        off = (0.5 - 0.5 * k + add) * 255
        im = im.convert("RGB", (y[0] + s, y[1], y[2], off, y[0], y[1] + s, y[2], off,
                                y[0], y[1], y[2] + s, off))
    if alpha:
        im.putalpha(alpha)
    return im


def hidden_spot(c, vw, vh, W, H):
    """A blur box in a W x H render: (x, y, width, height, strength) in whole even pixels, inside the
    frame; None when it is outside. Strength is a blur radius or the size of the squares."""
    k = W / max(vw, 1)
    w, h = (cp(c, key) / 100 * side * cp(c, "zoom") for key, side in (("box_w", W), ("box_h", H)))
    cx, cy = W / 2 + cp(c, "pos_x") * k, H / 2 - cp(c, "pos_y") * k
    x0, x1 = (min(max(round(v / 2) * 2, 0), W // 2 * 2) for v in (cx - w / 2, cx + w / 2))
    y0, y1 = (min(max(round(v / 2) * 2, 0), H // 2 * 2) for v in (cy - h / 2, cy + h / 2))
    if x1 - x0 < 2 or y1 - y0 < 2:
        return None
    size = (0.1 + 0.9 * cp(c, "strength") / 100) * min(W, H) * (0.05 if cp(c, "hide") == "Blur" else 0.09)
    return x0, y0, x1 - x0, y1 - y0, max(1 if cp(c, "hide") == "Blur" else 2, round(size))


def hide_spot(im, spot, kind):
    """Blurs / pixelates that part of a PIL picture in place, like graph() does."""
    x, y, w, h, n = spot
    part = im.crop((x, y, x + w, y + h))
    if kind == "Blur":
        part = part.filter(ImageFilter.BoxBlur(n)).filter(ImageFilter.BoxBlur(n))
    else:
        part = part.resize((max(1, round(w / n)), max(1, round(h / n))), Image.BOX).resize(
            (w, h), Image.NEAREST)
    im.paste(part, (x, y))


def backdrop_size(W, H):
    """The blurred background is made this small and blown up, so it is as blurred in the preview
    as in the export."""
    k = 96 / max(W, H)
    return max(2, round(W * k / 2) * 2), max(2, round(H * k / 2) * 2)


def backdrop(im, W, H):
    """A picture blown up to cover W x H, blurred and darker."""
    small = ImageOps.fit(im.convert("RGB"), backdrop_size(W, H), Image.BILINEAR)
    small = small.filter(ImageFilter.BoxBlur(5)).point(lambda v: round(v * 0.65))
    return small.resize((W, H), Image.BICUBIC)


def zoom_inset(c, at):
    """Slow zoom: the share of the picture cut off on each side at `at` (0-1) of the clip."""
    k = cp(c, "slow_zoom") / 100
    z = 1 + (at * k if k > 0 else (1 - at) * -k)
    return (1 - 1 / z) / 2


MIN_PPS = 0.05   # timeline zoom, pixels per second: 5 hours fit on a screen


def fmt_time(t):
    m, s = divmod(round(max(t, 0), 2), 60)
    h, m = divmod(int(m), 60)
    return f"{h}:{m:02d}:{s:05.2f}" if h else f"{m}:{s:05.2f}"


def parse_time(text, now=0.0):
    """'1:02:03.5', '2:03', '83' or '83,5' -> seconds; '+5' / '-5' = from now. None if it isn't a
    time."""
    m = re.fullmatch(r"\s*([+-]?)(?:(?:(\d+):)?(\d+):)?(\d+(?:[.,]\d*)?)\s*", text)
    if not m:
        return None
    t = int(m[2] or 0) * 3600 + int(m[3] or 0) * 60 + float(m[4].replace(",", "."))
    return max(0.0, now + (t if m[1] == "+" else -t) if m[1] else t)


def probe(path):
    """Returns {"dur", "fps", "audio", "astreams" (how many audio streams), "video", "size" (as
    shown: turned upright, square pixels), "vdur" (length of the picture, 0 = not known),
    "alpha" (may be see-through), "hdr", "matrix" (how its colours are stored),
    "vfr" (varying frame rate)}."""
    r = subprocess.run(
        ["ffprobe", "-v", "error", "-show_entries",
         "format=duration:stream=codec_type,avg_frame_rate,r_frame_rate,width,height,duration,"
         "pix_fmt,color_space,color_transfer,sample_aspect_ratio:stream_disposition=attached_pic:"
         "stream_tags=rotate:stream_side_data=rotation",
         "-of", "json", path],
        capture_output=True, text=True, encoding="utf-8", errors="replace", creationflags=NOWIN)
    try:
        info = json.loads(r.stdout)
    except ValueError:
        return {"dur": 0.0, "fps": 30.0, "audio": False, "astreams": 0, "video": False}

    def num(v):
        try:
            return float(v or 0)
        except ValueError:   # "N/A"
            return 0.0
    dur, vdur = num(info.get("format", {}).get("duration")), 0.0
    fps, astreams, got_video, size, alpha, hdr = 30.0, 0, False, None, False, False
    matrix, vfr = "auto", False
    for s in info.get("streams", []):
        if s.get("codec_type") == "audio":   # OBS & co. record game, mic, ... as separate streams
            astreams += 1
        elif s.get("codec_type") == "video" and not got_video:
            if (s.get("disposition") or {}).get("attached_pic"):
                continue   # a song's cover picture is not a video
            got_video = True
            vdur = num(s.get("duration"))
            alpha = bool(re.match(r"yuva|rgba|argb|bgra|abgr|gbrap|ya\d|pal8", s.get("pix_fmt") or ""))
            hdr = s.get("color_transfer") in ("smpte2084", "arib-std-b67")
            if s.get("width") and s.get("height"):
                w, h = int(s["width"]), int(s["height"])
                if s.get("color_space", "unknown") == "unknown" and "yuv" in (s.get("pix_fmt") or ""):
                    matrix = "bt709" if h >= 720 else "smpte170m"   # not noted: what players assume
                n, _, d = (s.get("sample_aspect_ratio") or "1:1").partition(":")
                sar = num(n) / num(d) if num(n) and num(d) else 1.0
                size = (round(w * sar), h)
                # phone videos are often stored sideways with a rotation flag; FFmpeg shows them
                # upright, so the size has to be turned too
                rot = (s.get("tags") or {}).get("rotate") or next(
                    (d.get("rotation") for d in s.get("side_data_list") or [] if "rotation" in d), 0)
                try:
                    if round(float(rot)) % 180 == 90:
                        size = size[::-1]
                except (TypeError, ValueError):
                    pass
            rates = []
            for key in ("avg_frame_rate", "r_frame_rate"):
                n, _, d = (s.get(key) or "0/0").partition("/")
                rates.append(num(n) / num(d) if num(d) else 0.0)
            fps = next((v for v in rates if 1 < v <= 240), 30.0)
            vfr = rates[1] > 0 and rates[0] < rates[1] * 0.995
    if dur <= 0 and (got_video or astreams):   # browser recordings don't store their length
        dur = measure_length(path)
    return {"dur": dur, "fps": fps, "audio": astreams > 0, "astreams": astreams, "video": got_video,
            "size": size, "vdur": vdur, "alpha": alpha, "hdr": hdr, "matrix": matrix, "vfr": vfr}


def measure_length(path):
    """Reads through a file (without decoding it) to see how long it is."""
    out = subprocess.run(["ffmpeg", "-v", "error", "-nostats", "-progress", "pipe:1", "-i", path,
                          "-c", "copy", "-f", "null", "-"], capture_output=True, text=True,
                         encoding="utf-8", errors="replace", creationflags=NOWIN).stdout
    times = re.findall(r"out_time_us=(\d+)", out)
    return int(times[-1]) / 1e6 if times else 0.0


# phones film in HDR by default; without this it looks grey and washed out next to normal video
HDR_TO_SDR = ("zscale=t=linear:npl=203,format=gbrpf32le,zscale=p=bt709,tonemap=mobius:desat=0,"
              "zscale=t=bt709:m=bt709:r=tv,format=yuv420p")


# everything is mixed and exported as BT.709, which is what players expect of HD video
BT709 = "colorspace=bt709:color_primaries=bt709:color_trc=bt709:range=tv"
BT709_OUT = ["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709",
             "-color_range", "tv"]


def open_picture(path):
    """An image file upright (phones only note the rotation) as RGB, or RGBA if it is see-through."""
    with Image.open(path) as im:
        im = ImageOps.exif_transpose(im)
        alpha = im.mode in ("RGBA", "LA", "PA") or "transparency" in im.info
        return im.convert("RGBA" if alpha else "RGB")


def fades(c):
    """(fade in, fade out) in seconds, never longer than the clip: FFmpeg refuses that. The new
    clip of a dissolve fades in over the old one, and so does the sound of any transition."""
    fi = cp(c, "fade_in")
    if c["kind"] == "a" or cp(c, "trans_kind") == "Dissolve":
        fi = max(fi, cp(c, "trans"))
    if cp(c, "anim") == "Slide up":
        fi = max(fi, SLIDE_SECS)
    return min(fi, c["dur"]), min(cp(c, "fade_out"), c["dur"])


def slide_in(c, local):
    """(x, y) share of the frame a clip is still away from its place, `local` s after its start."""
    if cp(c, "anim") == "Slide up" and local < SLIDE_SECS:
        return 0.0, SLIDE_WAY * (1 - max(local, 0.0) / SLIDE_SECS)
    way, d = TRANSITIONS.get(cp(c, "trans_kind")), min(cp(c, "trans"), c["dur"])
    if not way or not d or local >= d:
        return 0.0, 0.0
    rest = (1 - max(local, 0.0) / d) ** 3
    return way[0] * rest, way[1] * rest


def long_cmd(cmd):
    """(command, working folder or None). Windows allows 32,767 characters per command, which a
    timeline with many cuts goes past: then the filter graph goes into a file, and the media
    files are named relative to the folder most of them are in."""
    if len(subprocess.list2cmdline(cmd)) < 30000:
        return cmd, None
    cmd = list(cmd)
    i = cmd.index("-filter_complex")
    path = CACHE_DIR / f"graph_{hashlib.md5(cmd[i + 1].encode('utf-8')).hexdigest()[:16]}.txt"
    CACHE_DIR.mkdir(parents=True, exist_ok=True)
    path.write_text(cmd[i + 1], encoding="utf-8")
    cmd[i:i + 2] = ["-/filter_complex", str(path)]
    files = [k + 1 for k, a in enumerate(cmd[:-1]) if a == "-i" and os.path.isabs(cmd[k + 1])]
    folders = [os.path.dirname(cmd[k]) for k in files]
    if not folders:
        return cmd, None
    cwd = max(set(folders), key=folders.count)
    for k, d in zip(files, folders):
        if d == cwd:
            cmd[k] = os.path.basename(cmd[k])
    return cmd, cwd


def run_chain(cmds, size, start):
    """The output of several FFmpeg runs as one stream, in blocks of `size` bytes. The next run is
    started as soon as the current one delivers, so there is no pause in between."""
    nxt = start(cmds[0])
    for i in range(len(cmds)):
        p, nxt, ahead = nxt, None, False
        while p:
            buf = p.stdout.read(size)
            if not ahead and i + 1 < len(cmds):
                nxt, ahead = start(cmds[i + 1]), True
            if buf:
                yield buf
            if len(buf) < size:
                break
        if p:
            p.stdout.close()


def read_media(path):
    """Media info for the timeline, or None if FFmpeg can't use it. Safe to call from a thread."""
    if Path(path).suffix.lower() in IMAGE_EXT:
        try:
            im = open_picture(path)
        except (OSError, ValueError, Image.DecompressionBombError):
            return None
        return {"dur": 0.0, "fps": 30.0, "audio": False, "astreams": 0, "video": True, "image": True,
                "size": im.size, "alpha": im.mode == "RGBA"}
    info = probe(path)
    if info["dur"] > 0 and (info["video"] or info["audio"]):
        return dict(info, image=False)
    return None


def extract_thumbs(path, m):
    """(seconds per thumbnail, [images THUMB_H high]) for a clip's filmstrip; step 0 = a still."""
    if m["image"]:
        try:
            im = open_picture(path)
            im.thumbnail((THUMB_H * 4, THUMB_H))
            if im.mode == "RGBA":   # see-through parts show the timeline's dark background
                back = Image.new("RGB", im.size, CANVAS_BG)
                back.paste(im, mask=im)
                im = back
            return 0, [im]
        except (OSError, ValueError):
            return 0, []
    step = max(0.25, m["dur"] / 240)
    # long files: decode keyframes only, which is many times faster
    cmd = (["ffmpeg", "-v", "error"] + (["-skip_frame", "nokey"] if m["dur"] > 120 else []) +
           ["-i", path, "-an", "-vf", f"fps=1/{step:.4f}," + (f"{HDR_TO_SDR}," if m.get("hdr") else "")
            + f"scale=-2:{THUMB_H}",
            "-f", "image2pipe", "-c:v", "bmp", "-"])
    out = subprocess.run(cmd, capture_output=True, creationflags=BGWIN).stdout
    imgs, i = [], 0
    while i + 6 <= len(out):   # concatenated BMPs; each header holds its own size
        size = int.from_bytes(out[i + 2:i + 6], "little")
        if size <= 0:
            break
        try:
            imgs.append(Image.open(BytesIO(out[i:i + size])).convert("RGB"))
        except OSError:
            break
        i += size
    return step, imgs


def astreams(m):
    """How many audio streams a probed file has (probes cached before 1.14.0 only said yes / no)."""
    return m.get("astreams", 1 if m.get("audio") else 0)


def strip_file(path, what):
    """Where the filmstrip / waveform of a file is kept between sessions; another name as soon as
    the file changes."""
    st = os.stat(path)
    key = hashlib.md5(f"{path}|{st.st_size}|{st.st_mtime_ns}|{what}".encode("utf-8")).hexdigest()
    return CACHE_DIR / "strips" / key


def saved_thumbs(path, m):
    """extract_thumbs(), from the cache when this file was on a timeline before. The pictures are
    kept side by side in one JPEG."""
    if m["image"]:
        return extract_thumbs(path, m)
    try:
        base = strip_file(path, "thumbs2")
        f = next(iter(base.parent.glob(base.name + "_*.jpg")), None)
        if f:
            with Image.open(f) as im:
                n, sheet = int(f.stem.split("_")[1]), im.convert("RGB")
            os.utime(f)
            w = sheet.width // n
            return max(0.25, m["dur"] / 240), [sheet.crop((i * w, 0, i * w + w, sheet.height))
                                               for i in range(n)]
    except (OSError, ValueError, ZeroDivisionError):
        base = None
    step, imgs = extract_thumbs(path, m)
    if base and imgs and imgs[0].width * len(imgs) < 65000:   # as wide as a JPEG can be
        try:
            w, h = imgs[0].size
            sheet = Image.new("RGB", (w * len(imgs), h))
            for i, im in enumerate(imgs):
                sheet.paste(im, (i * w, 0))
            base.parent.mkdir(parents=True, exist_ok=True)
            sheet.save(f"{base}.tmp", "JPEG", quality=85, subsampling=0)
            os.replace(f"{base}.tmp", f"{base}_{len(imgs)}.jpg")
        except (OSError, ValueError):
            pass
    return step, imgs


def saved_peaks(path, stream=0):
    """extract_peaks(), from the cache when it is there."""
    try:
        f = strip_file(path, f"peaks{stream}").with_suffix(".peaks")
        if f.exists():
            os.utime(f)
            return f.read_bytes()
    except OSError:
        f = None
    peaks = extract_peaks(path, stream)
    if f and peaks:
        try:
            f.parent.mkdir(parents=True, exist_ok=True)
            tmp = f.with_suffix(f".{os.getpid()}.tmp")
            tmp.write_bytes(peaks)
            os.replace(tmp, f)
        except OSError:
            pass
    return peaks


# a folder of files would otherwise start one FFmpeg for each at the same moment
MEDIA_JOBS = threading.Semaphore(3)


def extract_peaks(path, stream=0):
    """Waveform of one audio stream: loudest sample per 1/PEAKS_PER_SEC s, 0-255."""
    rate = 8000
    raw = subprocess.run(["ffmpeg", "-v", "error", "-i", path, "-map", f"0:a:{stream}", "-ac", "1",
                          "-af", f"aresample={rate}:async=1:first_pts=0", "-f", "s16le", "-"],
                         capture_output=True, creationflags=BGWIN).stdout
    a = array("h")
    a.frombytes(raw[:len(raw) // 2 * 2])
    n = rate // PEAKS_PER_SEC
    return bytes(min(255, max(-min(a[i:i + n]), max(a[i:i + n])) * 255 // 32767)
                 for i in range(0, len(a) - n + 1, n))


def grab_frame(path, t):
    cmd = ["ffmpeg", "-v", "error", "-ss", f"{t:.3f}", "-i", path, "-frames:v", "1",
           "-f", "image2pipe", "-c:v", "bmp", "-"]
    return run_bmp(cmd)


def run_bmp(cmd):
    out = subprocess.run(cmd, capture_output=True, creationflags=NOWIN).stdout
    if not out:
        return None
    return Image.open(BytesIO(out)).convert("RGB")


def whisper_exe():
    """whisper-cli: next to the installed app, from packaging/whisper_dl when running the
    script, or on PATH."""
    for p in (APP_DIR / "whisper" / "whisper-cli.exe",
              APP_DIR / "packaging" / "whisper_dl" / "bin" / "Release" / "whisper-cli.exe"):
        if p.exists():
            return str(p)
    return shutil.which("whisper-cli")


_cap_fonts, _font_list, _glyphs = {}, None, {}


def installed_fonts():
    """{font name: (file, index in a .ttc)} of the fonts that come with q-edit (fonts/, e.g.
    "Montserrat SemiBold") and the ones installed for everyone and for this user, as Windows
    lists them (e.g. "Segoe UI Bold")."""
    global _font_list
    if _font_list is None:
        _font_list = {}
        for f in sorted((DATA_DIR / "fonts").glob("*.[ot]tf")):
            try:
                family, style = ImageFont.truetype(str(f), 20).getname()
            except OSError:
                continue
            _font_list[family if style in (None, "", "Regular") else f"{family} {style}"] = (str(f), 0)
        try:
            import winreg
        except ImportError:
            return _font_list
        key = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts"
        for hive in (winreg.HKEY_LOCAL_MACHINE, winreg.HKEY_CURRENT_USER):
            try:
                with winreg.OpenKey(hive, key) as k:
                    for i in range(winreg.QueryInfoKey(k)[1]):
                        name, value, _ = winreg.EnumValue(k, i)
                        path = Path(value) if os.path.isabs(value) else FONTS_DIR / value
                        ext = path.suffix.lower()
                        if ext not in (".ttf", ".otf", ".ttc"):
                            continue
                        name = re.sub(r"\s*\((TrueType|OpenType)\)$", "", name)
                        for n, part in enumerate(name.split(" & ")):   # the bundled copy wins
                            _font_list.setdefault(part.strip(), (str(path), n if ext == ".ttc" else 0))
            except OSError:
                pass
    return _font_list


def font_face(name):
    """An installed font's name for `name` (spaces and case don't matter), else the fallback."""
    fonts = installed_fonts()
    if name in fonts:
        return name
    squash = {k.lower().replace(" ", ""): k for k in fonts}
    hit = squash.get((name or "").lower().replace(" ", ""))
    return hit or next((f for f in FALLBACK_FONTS if f in fonts), None)


def win_em(path, index=0):
    """em size / line height the way libass sizes a font: unitsPerEm / (usWinAscent +
    usWinDescent) from the font file's head and OS/2 tables (index = face in a .ttc). None if
    the file can't be read that way."""
    try:
        with open(path, "rb") as f:
            def at(pos, fmt):
                f.seek(pos)
                return struct.unpack(fmt, f.read(struct.calcsize(fmt)))
            base = 0
            if at(0, ">4s")[0] == b"ttcf":
                base = at(12 + 4 * index, ">I")[0]
            tables = {}
            for i in range(at(base + 4, ">H")[0]):
                tag, _, off, _ = at(base + 12 + 16 * i, ">4sIII")
                tables[tag] = off
            upem = at(tables[b"head"] + 18, ">H")[0]
            asc, desc = at(tables[b"OS/2"] + 74, ">HH")
        return upem / (asc + desc) if asc + desc else None
    except (OSError, KeyError, struct.error):
        return None


def caption_font(size, name=CAPTION_FONT):
    """The caption font at a libass font size: libass sizes a font by its line height (ascent
    + descent), PIL by its em, so the PIL size is converted to make both draw the same text."""
    size, face = max(4, int(round(size))), font_face(name)
    key = (size, face)
    if key not in _cap_fonts:
        if len(_cap_fonts) > 64:
            _cap_fonts.clear()
        try:
            path, index = installed_fonts()[face]
            em = win_em(path, index)
            if not em:
                a, d = ImageFont.truetype(path, 1000, index=index).getmetrics()
                em = 1000 / (a + d)
            _cap_fonts[key] = ImageFont.truetype(path, max(4, round(size * em)), index=index)
        except (KeyError, OSError):
            _cap_fonts[key] = ImageFont.load_default()
    return _cap_fonts[key]


def has_glyphs(name, text):
    """False when the font draws any letter of text as its "missing" box (e.g. ő in a font
    made for another alphabet)."""
    font = caption_font(48, name)
    if "notdef" not in _glyphs.setdefault(name, {}):
        _glyphs[name]["notdef"] = bytes(font.getmask("\U000F0000"))
    seen = _glyphs[name]
    for ch in set(text) - set(" \n"):
        if ch not in seen:
            seen[ch] = bytes(font.getmask(ch)) != seen["notdef"]
        if not seen[ch]:
            return False
    return True


def cap_font(c):
    """The font a caption is drawn with: its own, or the first fallback that is there and has all
    of the caption's letters."""
    face, text = font_face(cp(c, "font")), shown_text(c)
    if face and has_glyphs(face, text):
        return face
    fonts = installed_fonts()
    return next((f for f in FALLBACK_FONTS if f in fonts and has_glyphs(f, text)), face)


def shown_text(c):
    return c["caption"].upper() if cp(c, "upper") else c["caption"]


def hl_color(c):
    """The spoken word's colour: a name from HL_COLORS or any #RRGGBB."""
    v = cp(c, "hl_color")
    return HL_COLORS.get(v) or (v if re.fullmatch(r"#[0-9A-Fa-f]{6}", v) else HL_COLORS["Yellow"])


def caption_style(vw, vh):
    """(font size, outline) of captions in frame pixels: about 8.5% of the short side."""
    fs = max(12, round(min(vw, vh) * 0.085))
    return fs, max(1, round(fs * 0.09))


def caption_lines(text, vw, vh, face=CAPTION_FONT):
    """Wraps a caption to 88% of the frame width (explicit line breaks are kept). Done here, not
    by libass, so the preview's own drawing breaks the lines at the same words."""
    fs, _ = caption_style(vw, vh)
    font, out = caption_font(fs, face), []
    for para in text.split("\n"):
        line = ""
        for word in para.split():
            test = f"{line} {word}".strip()
            if line and font.getlength(test) > vw * 0.88:
                out.append(line)
                line = word
            else:
                line = test
        if line:
            out.append(line)
    return out or [""]


def box_pad(fs):
    """Background box around a text: space left / right and above / below, corner radius."""
    return fs * 0.32, fs * 0.14, fs * 0.22


def caption_size(c, vw, vh):
    """(width, height) of a caption in frame pixels at size 1, with its outline or box."""
    fs, bord = caption_style(vw, vh)
    face, b = cap_font(c), max(0.0, bord * cp(c, "outline") / 100)
    lines = caption_lines(shown_text(c), vw, vh, face)
    w = max(caption_font(fs, face).getlength(t) for t in lines)
    px, py, _ = box_pad(fs) if cp(c, "box") else (0, 0, 0)
    return w + 2 * max(b, px), fs * len(lines) + 2 * max(b, py)


def caption_image(c, vw, vh, scale, active=None, upto=None):
    """A caption clip drawn like the export draws it (centered lines, outline, box), at `scale`
    times frame pixels, as RGBA. active = index of the word drawn in the highlight colour; upto =
    how many words are shown (None = all)."""
    face = cap_font(c)
    fs, bord = caption_style(vw, vh)
    font = caption_font(fs * scale, face)
    lines = caption_lines(shown_text(c), vw, vh, face)
    lh, b = max(1, round(fs * scale)), round(bord * cp(c, "outline") / 100 * scale)
    if cp(c, "outline"):
        b = max(1, b)
    widths = [font.getlength(t) for t in lines]
    px, py, radius = (round(v * scale) for v in box_pad(fs)) if cp(c, "box") else (0, 0, 0)
    W, H = int(max(widths) + 2 * max(b, px) + 2), int(lh * len(lines) + 2 * max(b, py))
    im = Image.new("RGBA", (max(W, 2), max(H, 2)), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    stroke = dict(stroke_width=b, stroke_fill=cp(c, "outline_color")) if b else {}
    top = max(b, py) + (lh - sum(font.getmetrics())) / 2
    n = 0   # words before this line
    for i, (t, w) in enumerate(zip(lines, widths)):
        x, y = (W - w) / 2, top + i * lh
        words = t.split(" ")
        shown = t if upto is None else " ".join(words[:max(upto - n, 0)])
        d.text((x, y), shown, font=font, fill=cp(c, "text_color"), **stroke)
        if active is not None and n <= active < n + len(words):
            j = active - n
            pre = " ".join(words[:j]) + (" " if j else "")
            d.text((x + font.getlength(pre), y), words[j], font=font, fill=hl_color(c), **stroke)
        n += len(words)
    if cp(c, "box"):
        back = Image.new("RGBA", im.size, (0, 0, 0, 0))
        rgb = tuple(int(cp(c, "box_color")[k:k + 2], 16) for k in (1, 3, 5))
        ImageDraw.Draw(back).rounded_rectangle((0, 0, W - 1, H - 1), min(radius, H // 2),
                                               fill=rgb + (round(2.55 * cp(c, "box")),))
        im = Image.alpha_composite(back, im)
    return im


def ass_box(w, h, r):
    """A rounded rectangle as an ASS drawing."""
    k = r * 0.45   # control points of a quarter circle
    return (f"m {r:.0f} 0 l {w - r:.0f} 0 b {w - k:.0f} 0 {w:.0f} {k:.0f} {w:.0f} {r:.0f} "
            f"l {w:.0f} {h - r:.0f} b {w:.0f} {h - k:.0f} {w - k:.0f} {h:.0f} {w - r:.0f} {h:.0f} "
            f"l {r:.0f} {h:.0f} b {k:.0f} {h:.0f} 0 {h - k:.0f} 0 {h - r:.0f} "
            f"l 0 {r:.0f} b 0 {k:.0f} {k:.0f} 0 {r:.0f} 0")


def parse_subtitles(path):
    """[(start, end, text)] of an .srt / .vtt file."""
    raw = Path(path).read_bytes()
    for enc in ("utf-8-sig", "utf-16" if raw[:2] in (b"\xff\xfe", b"\xfe\xff") else "utf-8",
                locale.getpreferredencoding(False), "latin-1"):
        try:
            text = raw.decode(enc)
            break
        except (UnicodeError, LookupError):
            continue
    stamp = r"(?:(\d+):)?(\d{1,2}):(\d{1,2})[,.](\d{1,3})"
    out = []
    for block in re.split(r"\n[ \t]*\n", text.replace("\r\n", "\n").replace("\r", "\n")):
        m = re.search(stamp + r"\s*-->\s*" + stamp + r"[^\n]*\n(.*)", block, re.S)
        if m:
            g = m.groups()
            a, b = (int(h or 0) * 3600 + int(mi) * 60 + int(s) + int(ms.ljust(3, "0")) / 1000
                    for h, mi, s, ms in (g[0:4], g[4:8]))
            words = html.unescape(re.sub(r"<[^>]*>|\{\\[^}]*\}", "", g[8])).strip()
            if words and b > a:
                out.append((a, b, words))
    return sorted(out)


def srt_text(caps):
    """[(start, end, text)] as the contents of an .srt file."""
    def stamp(t):
        ms = max(0, round(t * 1000))
        return f"{ms // 3600000:02d}:{ms // 60000 % 60:02d}:{ms // 1000 % 60:02d},{ms % 1000:03d}"
    return "\n".join(f"{n}\n{stamp(a)} --> {stamp(b)}\n{text}\n"
                     for n, (a, b, text) in enumerate(caps, 1))


def caption_words(c):
    """[(start, end, word)] of a caption in its own time (inp-based, so trims and splits keep
    them in place). The words recognized with the caption, or, once its text was edited into a
    different number of words, the text spread evenly over the clip."""
    words = c["caption"].split()
    timed = c.get("words") or []
    if len(timed) == len(words):
        return [(a, b, w) for (a, b, _), w in zip(timed, words)]
    n = max(len(words), 1)
    a0, d = c["inp"], c["dur"]
    if cp(c, "anim") == "Word by word":   # typed text: the words come quickly, then it stays
        d = min(d, 0.25 * n)
    return [(a0 + d * i / n, a0 + d * (i + 1) / n, w) for i, w in enumerate(words)]


def active_word(c, t):
    """Index of the word being said at timeline time t (the last one that has started)."""
    local = c["inp"] + (t - c["start"])
    idx = None
    for i, (a, _, _) in enumerate(caption_words(c)):
        if a <= local + 1e-6:
            idx = i
    return idx


def ass_color(hexcolor):
    """'#RRGGBB' -> ASS '&HBBGGRR&'."""
    h = hexcolor.lstrip("#")
    return f"&H{h[4:6]}{h[2:4]}{h[0:2]}&".upper()


def ass_time(t):
    cs = max(0, int(round(t * 100)))
    return f"{cs // 360000}:{cs // 6000 % 60:02d}:{cs // 100 % 60:02d}.{cs % 100:02d}"


def ff_path(path):
    """A path inside a filtergraph option ('C\\:/dir/file')."""
    return str(path).replace("\\", "/").replace(":", "\\:").replace("'", "'\\\\\\''")


def audio_envelope(wav):
    """Loudness in dB of a 16 kHz mono WAV, per 10 ms."""
    with wave.open(str(wav)) as w:
        a = array("h", w.readframes(w.getnframes()))
    return [10 * math.log10(sum(v * v for v in a[i:i + 160]) / 160 + 1)
            for i in range(0, len(a) - 159, 160)]


def snap_onsets(starts, env, back=0.25, fwd=0.12, rise_db=12):
    """Moves each word start to the strongest rise in loudness near it (where the word's sound
    begins), never past its neighbours; a start with no clear rise nearby stays."""
    out = []
    for i, t in enumerate(starts):
        lo, hi = int((t - back) * 100), int((t + fwd) * 100)
        if out:
            lo = max(lo, int(out[-1] * 100) + 5)
        if i + 1 < len(starts):
            hi = min(hi, int(starts[i + 1] * 100) - 3)
        lo, hi = max(lo, 3), min(hi, len(env) - 1)
        best, bt = 0.0, t
        for k in range(lo, hi + 1):
            rise = env[k] - min(env[k - 3:k])
            if rise > best:
                best, bt = rise, k / 100
        out.append(bt if best >= rise_db else t)
    return out


def whisper_sentences(data, env):
    """whisper-cli -ojf -dtw output -> sentences [(start, end, text, [(start, end, word)])] in
    seconds of the WAV. Word starts: DTW token times, DTW_SHIFT earlier, snapped to the onset of
    the sound; a word ends where the next one starts, or earlier at a silence."""
    sents = []
    for seg in data.get("transcription", []):
        words = []
        for t in seg.get("tokens", []):
            txt = t.get("text", "")
            if txt.startswith("[_") or not txt.strip():
                continue
            at = t["t_dtw"] / 100 if t.get("t_dtw", -1) >= 0 else t["offsets"]["from"] / 1000
            if txt.startswith(" ") or not words:
                words.append([at - DTW_SHIFT, txt.strip()])
            else:
                words[-1][1] += txt   # the rest of a word split into several tokens
        if words:
            sents.append([seg["offsets"]["from"] / 1000, seg["offsets"]["to"] / 1000,
                          seg.get("text", "").strip(), words])
    flat = [w for s in sents for w in s[3]]
    for w, t in zip(flat, snap_onsets([max(0.0, w[0]) for w in flat], env)):
        w[0] = t
    srt = sorted(env)
    quiet = srt[len(srt) // 10] + max(6.0, (srt[len(srt) * 9 // 10] - srt[len(srt) // 10]) * 0.25) \
        if srt else 0.0
    out, i = [], -1
    for s in sents:
        ws = []
        for w in s[3]:
            i += 1
            nxt = flat[i + 1][0] if i + 1 < len(flat) else w[0] + 1.0
            end, k, run = nxt, int((w[0] + 0.12) * 100), 0
            while k < min(int(nxt * 100), len(env)):   # 0.25 s of quiet ends the word
                run = run + 1 if env[k] < quiet else 0
                if run >= 25:
                    end = (k - 24) / 100
                    break
                k += 1
            ws.append((w[0], max(end, w[0] + 0.05), w[1]))
        loud = max(env[int(ws[0][0] * 100):int(ws[-1][1] * 100) + 1] or [0.0])
        out.append((ws[0][0], ws[-1][1], s[2], ws, loud > quiet))
    return out


def text_language(text):
    """'en' or 'hu' when the words clearly say so, else None."""
    words = re.findall(r"[^\W\d_]+", text.lower())
    hu = sum(w in HU_WORDS for w in words) + 2 * sum(any(ch in HU_LETTERS for ch in w) for w in words)
    en = sum(w in EN_WORDS for w in words)
    if en >= 2 and en > hu:
        return "en"
    if hu >= 2 and hu > en:
        return "hu"
    return None


def group_words(words, max_chars):
    """Timed words -> captions [(start, end, text, words)]: a caption ends at a sentence end, a
    pause, or when it would get longer than max_chars."""
    caps, cur = [], []

    def flush():
        """A phrase too long for one caption is cut into even parts, so no caption is left
        with one or two stray words."""
        if not cur:
            return
        n = -(-len(" ".join(w for _, _, w in cur)) // max_chars)
        target = len(" ".join(w for _, _, w in cur)) / max(n, 1)
        part, size = [], 0
        for item in cur:
            add = len(item[2]) + (1 if part else 0)
            if part and n > 1 and size + add / 2 > target:
                caps.append([part[0][0], part[-1][1], " ".join(w for _, _, w in part), part])
                part, size, n, add = [], 0, n - 1, len(item[2])
            part.append(item)
            size += add
        caps.append([part[0][0], part[-1][1], " ".join(w for _, _, w in part), part])
        cur.clear()
    for a, b, w in words:
        if cur:
            text = " ".join(x for _, _, x in cur)
            if (a - cur[-1][1] > 0.7 or text[-1] in ".?!"
                    or b - cur[0][0] > (3.0 if max_chars < 30 else 6.0) * 2):
                flush()
        cur.append((a, b, w))
    flush()
    for i, c in enumerate(caps):   # stay up a moment after the last word, but not into the next
        nxt = caps[i + 1][0] if i + 1 < len(caps) else c[1] + 0.4
        c[1] = max(min(c[1] + 0.3, nxt), min(c[0] + 0.4, nxt))
    return [tuple(c) for c in caps if c[1] - c[0] >= 0.05 and c[2].strip()]


def spd(c):
    """A clip's speed as a factor (2.0 = twice as fast): seconds of file per timeline second."""
    return cp(c, "speed") / 100


def speed_filters(c):
    """Audio filters for a clip's speed: atempo keeps the pitch (it takes 0.5-100 per
    instance, so slow speeds chain it), asetrate shifts the pitch along like a tape."""
    k = spd(c)
    if abs(k - 1) < 1e-6:
        return []
    if not cp(c, "keep_pitch"):
        return [f"asetrate={round(48000 * k)}", "aresample=48000"]
    out = []
    while k < 0.5:
        out.append("atempo=0.5")
        k /= 0.5
    return out + [f"atempo={k:.5f}"]


def size_of(text):
    """'1920x1080   16:9 Full HD' or '1920 x 1080' -> (1920, 1080), even; None if not a size."""
    m = re.match(r"\s*(\d+)\s*[x×*]\s*(\d+)", text or "")
    if not m:
        return None
    w, h = int(m.group(1)) // 2 * 2, int(m.group(2)) // 2 * 2
    return (w, h) if 16 <= w <= 8192 and 16 <= h <= 8192 else None


def parse_size(text):
    text = text.strip().lower()
    if not text:
        return None
    w, h = (int(v) for v in text.split("x"))
    if w < 16 or h < 16:
        raise ValueError
    return w // 2 * 2, h // 2 * 2


# ---------------------------------------------------------------- encoders
# label, ffmpeg encoder, family, codec kind
CODECS = [
    ("H.264  (CPU, x264)", "libx264", "x26x", "h264"),
    ("H.265 / HEVC  (CPU, x265)", "libx265", "x26x", "hevc"),
    ("AV1  (CPU, SVT-AV1)", "libsvtav1", "svtav1", "av1"),
    ("VP9  (CPU)", "libvpx-vp9", "vp9", "vp9"),
    ("H.264  (AMD GPU)", "h264_amf", "amf", "h264"),
    ("H.265  (AMD GPU)", "hevc_amf", "amf", "hevc"),
    ("AV1  (AMD GPU)", "av1_amf", "amf", "av1"),
    ("H.264  (NVIDIA GPU)", "h264_nvenc", "nvenc", "h264"),
    ("H.265  (NVIDIA GPU)", "hevc_nvenc", "nvenc", "hevc"),
    ("AV1  (NVIDIA GPU)", "av1_nvenc", "nvenc", "av1"),
    ("H.264  (Intel GPU)", "h264_qsv", "qsv", "h264"),
    ("H.265  (Intel GPU)", "hevc_qsv", "qsv", "hevc"),
]
HW_FAMILIES = {"amf", "nvenc", "qsv"}
# (best, worst) quality value per encoder or family
QRANGE = {"libx264": (14, 34), "libx265": (16, 36), "libsvtav1": (18, 52),
          "libvpx-vp9": (15, 50), "amf": (14, 38), "nvenc": (16, 40), "qsv": (16, 40)}
QNAME = {"x26x": "CRF", "svtav1": "CRF", "vp9": "CRF", "amf": "QP", "nvenc": "CQ", "qsv": "ICQ"}
CONTAINERS = {"mp4": {"h264", "hevc", "av1", "vp9"}, "mkv": {"h264", "hevc", "av1", "vp9"},
              "mov": {"h264", "hevc"}, "webm": {"vp9", "av1"},
              "gif": set(), "mp3": set(), "m4a": set(), "wav": set()}
SOUND_ONLY = {"mp3": ["-c:a", "libmp3lame", "-b:a"], "m4a": ["-c:a", "aac", "-b:a"],
              "wav": ["-c:a", "pcm_s16le"]}
AUDIO = {"AAC": "aac", "Opus": "opus", "No audio": "none"}
AUDIO_OK = {"mp4": {"aac", "opus", "none"}, "mkv": {"aac", "opus", "none"},
            "mov": {"aac", "none"}, "webm": {"opus", "none"}, "gif": {"none"}, "mp3": {"aac"},
            "m4a": {"aac"}, "wav": {"aac"}}
SPEEDS = ["Fast", "Balanced", "Slow (smaller file)"]
GIF_FPS, GIF_SIDE = 15, 640   # a GIF is made at most this fast and this big, or it gets huge
FPS_OPTS = ["Source", "24", "25", "30", "50", "60"]
AUDIO_BR = ["96", "128", "160", "192", "256", "320"]


DETECTING = "Detecting encoders..."


def detect_encoders():
    """Returns (usable video codecs, opus encoder name or None)."""
    try:
        out = subprocess.run(["ffmpeg", "-hide_banner", "-encoders"], capture_output=True, text=True,
                             encoding="utf-8", errors="replace", creationflags=NOWIN).stdout
    except OSError:
        return [], None
    names = {m.group(2) for m in re.finditer(r"^\s*([VA])[\w.]{5}\s+(\S+)", out, re.M)}
    found = [c for c in CODECS if c[1] in names]

    def works(c):
        pix = "nv12" if c[2] == "qsv" else "yuv420p"
        try:
            r = subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i",
                                "color=black:s=640x360:d=0.2", "-frames:v", "3", "-pix_fmt", pix,
                                "-c:v", c[1], "-f", "null", "-"],
                               capture_output=True, creationflags=NOWIN, timeout=25)
            return r.returncode == 0
        except (OSError, subprocess.TimeoutExpired):
            return False

    hw = [c for c in found if c[2] in HW_FAMILIES]
    with ThreadPoolExecutor(max_workers=4) as ex:
        ok = dict(zip([c[1] for c in hw], ex.map(works, hw)))
    usable = [c for c in found if c[2] not in HW_FAMILIES or ok.get(c[1])]
    opus = "libopus" if "libopus" in names else ("opus" if "opus" in names else None)
    return usable, opus


def quality_value(codec, quality):
    lo, hi = QRANGE.get(codec[1], QRANGE.get(codec[2], (18, 34)))
    return round(lo + (hi - lo) * (1 - quality / 100))


def video_args(codec, speed, mode, quality, kbps, container):
    _, enc, fam, kind = codec
    q = quality_value(codec, quality)
    a = ["-c:v", enc]
    if fam == "x26x":
        a += ["-preset", ["veryfast", "medium", "slow"][speed]]
    elif fam == "svtav1":
        a += ["-preset", ["10", "8", "6"][speed]]
    elif fam == "vp9":
        a += ["-deadline", "good", "-cpu-used", ["5", "3", "1"][speed], "-row-mt", "1"]
    elif fam == "amf":
        a += ["-quality", ["speed", "balanced", "quality"][speed]]
    elif fam == "nvenc":
        a += ["-preset", ["p2", "p5", "p7"][speed]]
    elif fam == "qsv":
        a += ["-preset", ["veryfast", "medium", "slower"][speed]]

    if mode == "quality":
        if fam in ("x26x", "svtav1"):
            a += ["-crf", str(q)]
        elif fam == "vp9":
            a += ["-crf", str(q), "-b:v", "0"]
        elif fam == "amf":
            a += ["-rc", "cqp", "-qp_i", str(q), "-qp_p", str(q)]
        elif fam == "nvenc":
            a += ["-rc", "vbr", "-cq", str(q), "-b:v", "0"]
        elif fam == "qsv":
            a += ["-global_quality", str(q)]
    else:
        k = max(100, int(kbps))
        a += ["-b:v", f"{k}k"]
        if fam != "svtav1":
            a += ["-maxrate", f"{int(k * 1.5)}k", "-bufsize", f"{k * 2}k"]
        if fam == "amf":
            a += ["-rc", "vbr_peak"]
        elif fam == "nvenc":
            a += ["-rc", "vbr"]

    a += ["-pix_fmt", "nv12" if fam == "qsv" else "yuv420p"] + BT709_OUT
    if kind == "hevc" and container in ("mp4", "mov"):
        a += ["-tag:v", "hvc1"]
    if enc == "libx265":
        a += ["-x265-params", "log-level=error"]
    return a


def audio_args(audio, abr, opus_enc):
    if audio == "none":
        return ["-an"]
    if audio == "opus":
        a = ["-c:a", opus_enc or "libopus", "-b:a", f"{abr}k"]
        return a + (["-strict", "-2"] if opus_enc == "opus" else [])
    return ["-c:a", "aac", "-b:a", f"{abr}k"]


# ---------------------------------------------------------------- playback
WAV_HEAD = (b"RIFF\xff\xff\xff\xffWAVEfmt " + struct.pack("<IHHIIHH", 16, 1, 2, 48000, 192000, 4, 16)
            + b"data\xff\xff\xff\xff")   # 48 kHz stereo 16 bit, length unknown


class Runs:
    """A group of programs that are stopped together, from any thread."""

    def __init__(self):
        self.lock, self.procs, self.stopped = threading.Lock(), [], False

    def start(self, cmd, **kw):
        """Popen, or None once stopped."""
        cmd, cwd = long_cmd(cmd)
        with self.lock:
            if self.stopped:
                return None
            kw = {"stdin": subprocess.DEVNULL, "stdout": subprocess.PIPE,
                  "stderr": subprocess.DEVNULL, "creationflags": NOWIN, "cwd": cwd, **kw}
            p = subprocess.Popen(cmd, **kw)
            self.procs = [q for q in self.procs if q.poll() is None] + [p]
            return p

    def stop(self):
        with self.lock:
            self.stopped = True
            for p in self.procs:
                try:
                    p.kill()
                except OSError:
                    pass


class Player:
    """Reads raw RGB frames from ffmpeg in a thread and plays the sound with ffplay.
    vcmds / acmds are commands for one stretch of the timeline each (App.windows()), played one
    after another: a timeline with 200 cuts would take many seconds to open all at once.
    The picture's graph can take a while to start, so ffplay is only started once the first frame
    is there; the sound's ffmpeg starts right away and waits in its pipe. acmds start SOUND_LEAD
    later than the picture, which covers ffplay's own start-up."""

    def __init__(self, vcmds, acmds, size, fps, volume=100):
        self.w, self.h = size
        self.fps = fps
        self.stopped = False
        self.first_at = None   # perf_counter() when the first frame came in: the clock's zero
        self.go = threading.Event()   # set with the first frame: the sound may start
        self.frames = queue.Queue(maxsize=8)
        self.errors = CACHE_DIR / "play_errors.txt"
        self.runs, self.sound = Runs(), None
        self.volume = volume
        self.start_sound(acmds)
        threading.Thread(target=self._read, args=(vcmds,), daemon=True).start()

    def start_sound(self, acmds):
        if acmds and self.volume >= 1 and shutil.which("ffplay"):
            self.sound = Runs()
            threading.Thread(target=self._play_sound, args=(self.sound, acmds, self.volume),
                             daemon=True).start()

    def _play_sound(self, runs, acmds, volume):
        out = None
        try:
            for block in run_chain(acmds, 1 << 16, runs.start):
                if not out:
                    self.go.wait()
                    out = runs.start(["ffplay", "-nodisp", "-autoexit", "-loglevel", "quiet",
                                      "-volume", str(int(min(max(volume, 0), 100))), "-i", "-"],
                                     stdin=subprocess.PIPE, stdout=subprocess.DEVNULL)
                    if not out:
                        return
                    out.stdin.write(WAV_HEAD)
                out.stdin.write(block)
            if out:
                out.stdin.close()
        except (OSError, ValueError):   # stopped while writing
            pass

    def set_sound(self, acmds, volume):
        """(Re)starts the sound; used for a volume change while the picture keeps playing."""
        if self.sound:
            self.sound.stop()
            self.sound = None
        self.volume = volume
        self.start_sound(acmds)

    def _put(self, item):
        while not self.stopped:
            try:
                self.frames.put(item, timeout=0.1)
                return
            except queue.Full:
                pass

    def _read(self, vcmds):
        n = self.w * self.h * 3
        try:
            CACHE_DIR.mkdir(parents=True, exist_ok=True)
            log = open(self.errors, "wb")
        except OSError:
            log = subprocess.DEVNULL
        try:
            for buf in run_chain(vcmds, n, lambda cmd: self.runs.start(cmd, stderr=log)):
                if self.stopped:
                    return
                if len(buf) == n:
                    if self.first_at is None:
                        self.first_at = time.perf_counter()
                        self.go.set()
                    self._put(buf)
        except (OSError, ValueError):
            pass
        finally:
            if log is not subprocess.DEVNULL:
                log.close()
            self.go.set()   # no picture at all: play the sound anyway
            self._put(None)

    def error(self):
        try:
            return self.errors.read_text(encoding="utf-8", errors="replace").strip()[-400:]
        except OSError:
            return ""

    def stop(self):
        self.stopped = True
        self.runs.stop()
        if self.sound:
            self.sound.stop()
        self.go.set()


# ---------------------------------------------------------------- export dialog
class ExportDialog(tk.Toplevel):
    """What the video is for (a preset), and under "More options" every setting behind it."""

    def __init__(self, app):
        super().__init__(app.root)
        self.app = app
        self.title("Export")
        self.configure(bg=BG)
        self.resizable(False, False)
        self.transient(app.root)
        self.codecs = app.codecs or [CODECS[0]]
        self.by_label = {c[0]: c for c in self.codecs}
        self.by_enc = {c[1]: c for c in self.codecs}
        self.applying = False
        self.own = {k: v for k, v in (app.settings.get("export_presets") or {}).items()
                    if isinstance(v, dict)}

        s = app.exp_settings
        speed = s.get("speed", 1)
        self.v = {
            "preset": tk.StringVar(value=s.get("preset", "Balanced")),
            "container": tk.StringVar(value=s.get("container", "mp4")),
            "codec": tk.StringVar(value=self.label_for(s.get("codec", "libx264"))),
            "speed": tk.StringVar(value=SPEEDS[speed if speed in (0, 1, 2) else 1]),
            "mode": tk.StringVar(value=s.get("mode", "quality")),
            "quality": tk.DoubleVar(value=s.get("quality", 70)),
            "target": tk.StringVar(value=s.get("target", "9.5")),
            "fps": tk.StringVar(value=s.get("fps", "Source")),
            "audio": tk.StringVar(value=s.get("audio", "AAC")),
            "abr": tk.StringVar(value=s.get("abr", "192")),
        }
        self.srt = tk.BooleanVar(value=bool(s.get("srt")))
        if self.v["preset"].get() not in list(self.presets()) + ["Custom"]:
            self.v["preset"].set("Custom")

        body = ttk.Frame(self, padding=(20, 16, 20, 16))
        body.pack(fill="both")
        ttk.Label(body, text="What is it for?", style="Head.TLabel").pack(anchor="w", pady=(0, 6))
        self.list = ttk.Frame(body)
        self.list.pack(fill="x")
        self.fill_presets()

        self.more = tk.BooleanVar(value=bool(app.settings.get("export_more")))
        self.more_btn = ttk.Button(body, style="Flat.TButton", takefocus=False, command=self.flip_more)
        self.more_btn.pack(anchor="w", pady=(10, 0))
        self.adv = ttk.Frame(body, style="Panel.TFrame", padding=(14, 10, 14, 12))
        self.build_advanced(self.adv)

        self.foot = ttk.Frame(body)
        self.foot.pack(fill="x", pady=(12, 0))
        self.warn = ttk.Label(self.foot, foreground="#ffc14d", justify="left", wraplength=470)
        self.summary = ttk.Label(self.foot, style="Muted.TLabel", justify="left")
        self.summary.pack(anchor="w")
        if any("words" in c for c in app.clips if "caption" in c):
            ttk.Checkbutton(self.foot, text="Also save the captions as an .srt file (for YouTube)",
                            variable=self.srt, takefocus=False).pack(anchor="w", pady=(8, 0))
        btns = ttk.Frame(body)
        btns.pack(fill="x", pady=(16, 0))
        ttk.Button(btns, text="Export…", style="Accent.TButton", command=self.go,
                   takefocus=False).pack(side="right")
        ttk.Button(btns, text="Cancel", command=self.destroy, takefocus=False).pack(
            side="right", padx=(0, 8))

        self.v["preset"].trace_add("write", lambda *a: self.apply_preset())
        self.v["container"].trace_add("write", lambda *a: (self.changed(), self.refresh()))
        for k in ("codec", "speed", "mode", "quality", "target", "fps", "audio", "abr"):
            self.v[k].trace_add("write", lambda *a: self.changed())
        self.show_more()
        self.refresh()

        self.bind("<Escape>", lambda e: self.destroy())
        self.bind("<Return>", lambda e: self.go())
        dark_titlebar(self)
        center_on(self, app.root)
        self.grab_set()
        self.focus_set()

    def fill_presets(self):
        for w in self.list.winfo_children():
            w.destroy()
        for r, (name, p) in enumerate(self.presets().items()):
            ttk.Radiobutton(self.list, text=name, value=name, variable=self.v["preset"],
                            takefocus=False).grid(row=r, column=0, sticky="w", pady=2)
            text = ttk.Label(self.list, text=p.get("about", "Your own preset"), style="Muted.TLabel",
                             font=SMALL_FONT)
            text.grid(row=r, column=1, sticky="w", padx=(14, 0))
            text.bind("<Button-1>", lambda e, n=name: self.v["preset"].set(n))
            if name in self.own:
                x = ttk.Label(self.list, text="Delete", style="Muted.TLabel", font=SMALL_FONT,
                              cursor="hand2")
                x.grid(row=r, column=2, padx=(14, 0))
                x.bind("<Button-1>", lambda e, n=name: self.delete_preset(n))

    def build_advanced(self, box):
        box.columnconfigure(1, weight=1)
        r = 0

        def row(label, widget, extra=None):
            nonlocal r
            ttk.Label(box, text=label, style="PanelMuted.TLabel").grid(row=r, column=0, sticky="w",
                                                                       padx=(0, 14), pady=4)
            widget.grid(row=r, column=1, sticky="ew", pady=4)
            if extra:
                extra.grid(row=r, column=2, columnspan=2, sticky="w", padx=(8, 0))
            r += 1

        def combo(var, values, width=32):
            return ttk.Combobox(box, textvariable=var, values=values, state="readonly", width=width)
        row("Format", combo(self.v["container"], list(CONTAINERS)))
        self.codec_cb = combo(self.v["codec"], [])
        row("Codec", self.codec_cb)
        self.speed_cb = combo(self.v["speed"], SPEEDS)
        row("Encoder speed", self.speed_cb)
        modes = ttk.Frame(box, style="Panel.TFrame")
        self.mode_btns = [ttk.Radiobutton(modes, text=text, value=value, variable=self.v["mode"],
                                          style="Panel.TRadiobutton", takefocus=False)
                          for text, value in (("Constant quality", "quality"), ("File size", "size"))]
        for b in self.mode_btns:
            b.pack(side="left", padx=(0, 14))
        row("Aim for", modes)
        self.q_field = SlideField(box, r, "Quality", 0, 100, 1, "{:.0f}%", 70,
                                  lambda v: self.v["quality"].set(v), lambda: None)
        self.q_field.show(self.v["quality"].get())
        r += 1
        self.size_entry = ttk.Entry(box, textvariable=self.v["target"], width=10)
        row("Size", self.size_entry, ttk.Label(box, text="MB", style="PanelMuted.TLabel"))
        self.fps_cb = combo(self.v["fps"], FPS_OPTS)
        row("Frame rate", self.fps_cb)
        self.audio_cb = combo(self.v["audio"], [])
        row("Sound", self.audio_cb)
        self.abr_cb = combo(self.v["abr"], AUDIO_BR)
        row("Sound quality", self.abr_cb, ttk.Label(box, text="kbps", style="PanelMuted.TLabel"))
        ttk.Button(box, text="Save as my preset…", style="Chip.TButton", takefocus=False,
                   command=self.save_preset).grid(row=r, column=0, columnspan=4, sticky="w", pady=(6, 0))

    def flip_more(self):
        self.more.set(not self.more.get())
        self.app.settings["export_more"] = self.more.get()
        self.show_more()

    def show_more(self):
        on = self.more.get()
        self.more_btn.config(text="Fewer options  \u25b4" if on else "More options  \u25be")
        if on:
            self.adv.pack(fill="x", pady=(6, 0), after=self.more_btn)
        else:
            self.adv.pack_forget()

    def label_for(self, enc):
        c = self.by_enc.get(enc)
        return c[0] if c else self.codecs[0][0]

    def presets(self):
        def p(about, container="mp4", codec="libx264", speed=1, mode="quality", quality=70,
              fps="Source", audio="AAC", abr="192", **more):
            return dict(about=about, container=container, codec=codec, speed=speed, mode=mode,
                        quality=quality, fps=fps, audio=audio, abr=abr, **more)
        x265 = "libx265" if "libx265" in self.by_enc else "libx264"
        out = {"Balanced": p("Good quality at a normal size. Plays everywhere"),
               "High quality": p("For YouTube, or to keep. Bigger file", speed=2, quality=85, abr="256"),
               "TikTok, Reels, Shorts": p("What the phone apps like best", quality=80),
               "Small file": p("About half the size. Newer devices only", codec=x265, quality=50,
                               abr="128"),
               "Discord (under 10 MB)": p("As good as fits in 10 MB", mode="size", target="9.5",
                                          fps="30", abr="96")}
        gpu = next((c for fam in ("amf", "nvenc", "qsv") for c in self.codecs
                    if c[2] == fam and c[3] == "h264"), None)
        if gpu:
            out["Fast export (GPU)"] = p("Your graphics card does the work", codec=gpu[1], quality=72)
        out["Sound only"] = p("An MP3 of what you hear", container="mp3")
        out["GIF"] = p("A short loop without sound", container="gif", fps="Source")
        return dict(out, **self.own)

    def apply_preset(self):
        p = self.presets().get(self.v["preset"].get())
        if not p or self.applying:
            return
        self.applying = True
        for k, val in p.items():
            if k == "codec":
                val = self.label_for(val)
            elif k == "speed":
                val = SPEEDS[val]
            if k in self.v:
                self.v[k].set(val)
        self.applying = False
        self.refresh()

    def save_preset(self):
        name = simpledialog.askstring("My preset", "Name of the preset:", parent=self)
        name = (name or "").strip()
        if not name:
            return
        if name in self.presets() and name not in self.own or name == "Custom":
            messagebox.showerror("My preset", "There is already a preset with that name.", parent=self)
            return
        s = self.collect()
        self.own[name] = {k: s[k] for k in ("container", "codec", "speed", "mode", "quality", "target",
                                            "fps", "audio", "abr")}
        self.keep_presets()
        self.v["preset"].set(name)

    def delete_preset(self, name):
        if messagebox.askyesno("My preset", f"Delete the preset {name}?", parent=self):
            self.own.pop(name, None)
            self.keep_presets()
            if self.v["preset"].get() == name:
                self.changed()

    def keep_presets(self):
        self.app.settings["export_presets"] = self.own
        save_settings(self.app.settings)
        self.fill_presets()

    def changed(self):
        if self.applying:
            return
        if self.v["preset"].get() != "Custom":
            self.applying = True
            self.v["preset"].set("Custom")
            self.applying = False
        self.update_labels()

    def refresh(self):
        cont = self.v["container"].get()
        codecs = [c[0] for c in self.codecs if c[3] in CONTAINERS[cont]]
        self.codec_cb.config(values=codecs)
        auds = [k for k, v in AUDIO.items() if v in AUDIO_OK[cont]
                and not (v == "opus" and not self.app.opus_enc)
                and not (v != "none" and not self.app.any_audio())] or ["No audio"]
        self.audio_cb.config(values=auds)
        was = self.applying
        self.applying = True
        if codecs and self.v["codec"].get() not in codecs:
            self.v["codec"].set(codecs[0])
        if self.v["audio"].get() not in auds:
            self.v["audio"].set(auds[0])
        self.applying = was
        self.update_labels()

    def update_labels(self):
        cont = self.v["container"].get()
        codec = self.by_label.get(self.v["codec"].get(), self.codecs[0])
        sound, gif = cont in SOUND_ONLY, cont == "gif"
        video = not sound and not gif
        size_mode = video and self.v["mode"].get() == "size"

        def able(w, on, combo=True):
            w.state((["!disabled"] + (["readonly"] if combo else [])) if on else ["disabled"])
        for w in (self.codec_cb, self.speed_cb):
            able(w, video)
        for w in self.mode_btns:
            able(w, video, False)
        able(self.fps_cb, not sound)
        able(self.size_entry, size_mode, False)
        self.q_field.show(self.v["quality"].get())
        aud = AUDIO.get(self.v["audio"].get(), "none")
        able(self.audio_cb, video)
        able(self.abr_cb, aud != "none" and cont != "wav")

        app = self.app
        ow, oh = app.gif_size() if gif else app.output_dims()
        rs, re = app.render_range()
        fps = self.v["fps"].get()
        if fps == "Source":
            fps = f"{min(app.pfps, GIF_FPS) if gif else app.pfps:.3g}"
        lines = ("Sound" if sound else f"{ow} x {oh}   ·   {fps} fps") + \
            f"   ·   {fmt_time(re - rs)}   ·   .{cont}"
        warn = []
        if size_mode:
            kb = self.video_kbps()
            if kb and kb >= 100:
                lines += f"   ·   about {kb} kbps"
            else:
                warn.append("That size is too small for a video this long.")
        self.summary.config(text=lines)
        if app.mark_in is not None or app.mark_out is not None:
            warn.append(f"Only the part between the in and out marks: {fmt_time(rs)} – {fmt_time(re)}")
        if not sound:
            shown = [c for c in app.clips if c["kind"] == "v"
                     and not app.vtracks[c["track"]]["hidden"] and not app.offline(c)]
            last = max((c["start"] + c["dur"] for c in shown), default=0.0)
            if last < re - 0.5:
                warn.append(f"There is no picture after {fmt_time(last)}: it will be black there"
                            if last > rs else "There is no picture here: it will be black")
        if sound and not app.any_audio():
            warn.append("There is nothing to hear on the timeline.")
        if any(app.offline(c) for c in app.clips):
            warn.append("Some files are missing (red clips); they are left out.")
        if self.v["preset"].get().startswith("TikTok") and ow >= oh:
            warn.append("The picture is not vertical. File > Project settings makes it 1080 x 1920.")
        if gif and re - rs > 30:
            warn.append("A GIF this long gets very big.")
        if warn:
            self.warn.config(text="\n".join(warn))
            self.warn.pack(anchor="w", pady=(0, 8), before=self.summary)
        else:
            self.warn.pack_forget()

    def video_kbps(self):
        try:
            mb = float(self.v["target"].get().replace(",", "."))
        except ValueError:
            return None
        length = max(self.app.render_len(), 0.1)
        aud = AUDIO.get(self.v["audio"].get(), "none")
        a_kbps = 0 if aud == "none" else int(self.v["abr"].get())
        return int(mb * 8192 / length * 0.94 - a_kbps)

    def collect(self):
        """The settings as they are saved and used by App.export_plan()."""
        codec = self.by_label.get(self.v["codec"].get(), self.codecs[0])
        return {
            "preset": self.v["preset"].get(), "container": self.v["container"].get(),
            "codec": codec[1], "speed": SPEEDS.index(self.v["speed"].get()),
            "mode": self.v["mode"].get(), "quality": round(self.v["quality"].get()),
            "target": self.v["target"].get(), "fps": self.v["fps"].get(),
            # a project without sound can only pick "No audio": not a choice to remember
            "audio": self.v["audio"].get() if self.app.any_audio() and self.v["container"].get() != "gif"
            else self.app.exp_settings.get("audio", "AAC"), "abr": self.v["abr"].get(),
            "srt": self.srt.get()}

    def go(self):
        settings, app = self.collect(), self.app
        ext = settings["container"]
        size_mode = settings["mode"] == "size" and ext not in SOUND_ONLY and ext != "gif"
        kbps = self.video_kbps() if size_mode else 0
        if size_mode and (not kbps or kbps < 100):
            messagebox.showerror("Export", "That target size is too small for this clip length.",
                                 parent=self)
            return
        if ext in SOUND_ONLY and not app.any_audio():
            messagebox.showerror("Export", "There is nothing to hear on the timeline.", parent=self)
            return
        first = Path(app.first_file() or "video")
        out = filedialog.asksaveasfilename(
            parent=self, defaultextension=f".{ext}", initialdir=app.export_dir() or str(first.parent),
            initialfile=f"{app.export_name(first.stem)}.{ext}", filetypes=[(ext.upper(), f"*.{ext}")])
        if not out:
            return
        if app.uses_file(out):
            messagebox.showerror("Export", f"{Path(out).name} is one of the files on the timeline. "
                                           f"Exporting over it would destroy it, so pick another "
                                           f"name.", parent=self)
            return
        app.settings["export_dir"] = str(Path(out).parent)
        app.exp_settings = settings
        app.settings["export"] = settings
        app.settings.pop("tiktok_after", None)
        save_settings(app.settings)
        self.destroy()
        if settings["srt"] and app.caption_list():
            app.export_subtitles(str(Path(out).with_suffix(".srt")))
        app.start_export(out, settings, self.by_enc.get(settings["codec"], self.codecs[0]), kbps)


# ---------------------------------------------------------------- projects and templates
def center_on(win, parent):
    win.update_idletasks()
    x = parent.winfo_rootx() + (parent.winfo_width() - win.winfo_width()) // 2
    y = parent.winfo_rooty() + (parent.winfo_height() - win.winfo_height()) // 3
    win.geometry(f"+{max(x, 0)}+{max(y, 0)}")


def show_file(path):
    """Opens the file's folder with the file selected."""
    if os.name == "nt":
        subprocess.Popen(f'explorer /select,"{os.path.normpath(path)}"')


def open_file(path):
    """In the program Windows uses for it."""
    try:
        os.startfile(path)
    except (OSError, AttributeError):
        pass


def keep_awake(on):
    """No sleep while something long runs."""
    try:
        ctypes.windll.kernel32.SetThreadExecutionState(0x80000001 if on else 0x80000000)
    except AttributeError:
        pass


def flash_window(win):
    """Flashes the taskbar button when q-edit is not the window in front."""
    try:
        hwnd = ctypes.windll.user32.GetParent(win.winfo_id())
        if ctypes.windll.user32.GetForegroundWindow() != hwnd:
            ctypes.windll.user32.FlashWindow(hwnd, True)
    except AttributeError:
        pass


def clean_cache():
    """Removes the files old renders left behind."""
    for pattern, days in (("cap_*.ass", 1), ("captions_*.wav", 1), ("graph_*.txt", 1), ("export_*", 1),
                          ("strips/*", 60), ("projects/*", 400)):
        for f in CACHE_DIR.glob(pattern):
            try:
                if time.time() - f.stat().st_mtime > days * 86400:
                    f.unlink()
            except OSError:
                pass


def clean_clips(data):
    """The usable clips of a project file that may be damaged or edited by hand."""
    out = []
    for c in data.get("clips") or []:
        try:
            c = dict(c, start=max(0.0, float(c["start"])), inp=max(0.0, float(c["inp"])),
                     dur=float(c["dur"]), track=min(max(0, int(c["track"])), 99), id=int(c["id"]),
                     path=str(c["path"]), link=c.get("link"))
        except (KeyError, TypeError, ValueError):
            continue
        if c["kind"] in ("v", "a") and c["dur"] > 0 and math.isfinite(c["start"] + c["dur"]):
            out.append(c)
    return out


def keep_file(path):
    """A copy of a template's file (a hard link, so it takes no space) that stays when the
    template is changed or deleted: projects made from it go on using it."""
    src = Path(path)
    st = src.stat()
    key = hashlib.md5(f"{src}|{st.st_size}|{st.st_mtime_ns}".encode("utf-8")).hexdigest()[:12]
    dest = USER_DIR / "template_media" / key / src.name
    if not dest.exists():
        dest.parent.mkdir(parents=True, exist_ok=True)
        try:
            os.link(src, dest)
        except OSError:   # another drive
            shutil.copy2(src, dest)
    return str(dest)


def list_templates():
    """[(folder, data)] of saved templates, by name."""
    out = []
    if TEMPLATES_DIR.is_dir():
        for d in TEMPLATES_DIR.iterdir():
            f = d / ("template" + PROJECT_EXT)
            try:
                data = json.loads(f.read_text(encoding="utf-8"))
            except (OSError, ValueError):
                continue
            if isinstance(data, dict):
                if not isinstance(data.get("template"), dict):
                    data["template"] = {}
                out.append((d, data))
    return sorted(out, key=lambda x: x[1].get("template", {}).get("name", x[0].name).lower())


class TemplateSaveDialog(tk.Toplevel):
    """Save the current project as a template: a name, which clips to keep, and whether the
    kept clips stretch to the length of the video added later."""

    def __init__(self, app):
        super().__init__(app.root)
        self.app = app
        self.title("Save as template")
        self.configure(bg=BG)
        self.resizable(False, False)
        self.transient(app.root)
        body = ttk.Frame(self, padding=18)
        body.pack(fill="both")
        ttk.Label(body, text="Template name", style="Head.TLabel").pack(anchor="w")
        self.name = tk.StringVar(value="My template")
        en = ttk.Entry(body, textvariable=self.name, width=40)
        en.pack(fill="x", pady=(4, 12))
        en.select_range(0, "end")
        en.focus_set()

        ttk.Label(body, text="Keep these clips", style="Head.TLabel").pack(anchor="w")
        ttk.Label(body, text="Leave out the clips you will replace each time, like your main video.",
                  style="Muted.TLabel").pack(anchor="w", pady=(0, 4))
        clips = sorted(app.clips, key=lambda c: (c["kind"] != "v", -c["track"] if c["kind"] == "v"
                                                 else c["track"], c["start"]))
        # by default keep what isn't on V1 / A1 (logos, overlays, music), or everything if that's all
        upper = any(c["track"] > 0 for c in clips)
        self.keep, rows = {}, {}   # one row per file and track, however often it was cut
        for c in clips:
            rows.setdefault((c["kind"], c["track"], "caption" in c, c["path"]), []).append(c)
        wrap = ttk.Frame(body)
        wrap.pack(fill="x")
        cv = tk.Canvas(wrap, bg=BG, highlightthickness=0, width=440)
        box = ttk.Frame(cv)
        for (kind, track, caption, path), part in rows.items():
            var = tk.BooleanVar(value=track > 0 if upper else True)
            for c in part:
                self.keep[c["id"]] = var
            n = len(part)
            name = ((f"{n} captions / texts" if n > 1 else part[0]["caption"].replace("\n", " ")[:40])
                    if caption else Path(path).name[:50] + (f"   ({n} pieces)" if n > 1 else ""))
            ttk.Checkbutton(box, variable=var, takefocus=False,
                            text=f"{kind.upper()}{track + 1}   {name}   {fmt_time(part[0]['start'])} – "
                                 f"{fmt_time(max(c['start'] + c['dur'] for c in part))}"
                            ).pack(anchor="w")
        box.update_idletasks()
        cv.create_window(0, 0, window=box, anchor="nw")
        cv.configure(height=min(box.winfo_reqheight(), 260),
                     scrollregion=(0, 0, 0, box.winfo_reqheight()))
        if box.winfo_reqheight() > 260:
            sb = ttk.Scrollbar(wrap, orient="vertical", command=cv.yview)
            cv.configure(yscrollcommand=sb.set)
            sb.pack(side="right", fill="y")
            on_wheel(self, lambda e: scroll_list(cv, e), 12)
        cv.pack(side="left", fill="x", expand=True)
        self.stretch = tk.BooleanVar(value=True)
        ttk.Checkbutton(body, text="Stretch kept clips to the length of the video you add",
                        variable=self.stretch, takefocus=False).pack(anchor="w", pady=(12, 0))
        ttk.Label(body, text=f"Frame size {app.vw} x {app.vh}, crop, output size and export "
                             f"settings are saved too. Media files are copied into the template.",
                  style="Muted.TLabel", wraplength=420, justify="left").pack(anchor="w", pady=(8, 0))
        btns = ttk.Frame(body)
        btns.pack(anchor="e", pady=(16, 0))
        ttk.Button(btns, text="Cancel", command=self.destroy, takefocus=False).pack(side="left")
        ttk.Button(btns, text="Save template", style="Accent.TButton", command=self.save,
                   takefocus=False).pack(side="left", padx=(8, 0))
        self.bind("<Escape>", lambda e: self.destroy())
        self.bind("<Return>", lambda e: self.save())
        dark_titlebar(self)
        center_on(self, app.root)
        self.grab_set()

    def save(self):
        name = self.name.get().strip()
        folder = re.sub(r'[<>:"/\\|?*]', "", name).strip(" .")
        if not folder:
            messagebox.showerror("Save as template", "Give the template a name.", parent=self)
            return
        kept = [c for c in self.app.clips if self.keep[c["id"]].get()]
        dest = TEMPLATES_DIR / folder
        if dest.exists() and not messagebox.askyesno(
                "Save as template", f"A template called {name} already exists. Replace it?",
                parent=self):
            return
        if self.app.save_template(dest, name, kept, self.stretch.get()):
            self.destroy()


def project_picture(path):
    """Where the small picture of a project for the Projects window is kept."""
    key = hashlib.md5(os.path.normcase(str(path)).encode("utf-8")).hexdigest()
    return CACHE_DIR / "projects" / f"{key}.jpg"


def ago(t):
    """'3 hours ago' for a time in the past."""
    m = max(0, time.time() - t) / 60
    for size, name in ((1440, "day"), (60, "hour"), (1, "minute")):
        n = int(m // size)
        if n > 30 and name == "day":
            return time.strftime("%d %B %Y", time.localtime(t))
        if n:
            return f"{n} {name}{'' if n == 1 else 's'} ago"
    return "just now"


class ProjectPicker(tk.Toplevel):
    """The project window (also shown at startup): recent projects, a new one in some shape, from a
    video or from one of the saved templates."""
    TW, TH = 176, 99
    SHAPES = [((1920, 1080), "Wide", "16:9   YouTube, screens"),
              ((1080, 1920), "Tall", "9:16   TikTok, Shorts, Reels"),
              ((1080, 1080), "Square", "1:1   Instagram, Facebook"),
              ((1080, 1350), "Portrait", "4:5   Instagram feed")]

    def __init__(self, app):
        super().__init__(app.root)
        self.app = app
        self.title("Projects")
        self.configure(bg=BG)
        self.transient(app.root)
        self.geometry(f"{min(1080, self.winfo_screenwidth() - 40)}x{min(720, self.winfo_screenheight() - 90)}")
        self.minsize(520, 380)
        self.choice = None          # ("size", (w, h)) or ("template", folder)
        body = ttk.Frame(self, padding=(18, 14, 18, 14))
        body.pack(fill="both", expand=True)
        btns = ttk.Frame(body)
        btns.pack(side="bottom", fill="x", pady=(12, 0))
        res = ttk.Frame(body)
        res.pack(side="bottom", fill="x", pady=(10, 0))
        ttk.Label(res, text="Resolution").pack(side="left", padx=(0, 8))
        last = app.settings.get("frame") or (1920, 1080)
        self.res = tk.StringVar(value=self.res_name(last))
        cb = ttk.Combobox(res, textvariable=self.res, values=RESOLUTIONS, width=38)
        cb.pack(side="left")
        ttk.Label(res, text="or type any size, like 1440x1800", style="Muted.TLabel"
                  ).pack(side="left", padx=(10, 0))
        ttk.Button(btns, text="Open project…", command=lambda: self.open(None),
                   takefocus=False).pack(side="left")
        self.del_btn = ttk.Button(btns, text="Delete template", command=self.delete,
                                  takefocus=False)
        ttk.Button(btns, text="Create", style="Accent.TButton", command=self.create,
                   takefocus=False).pack(side="right")
        ttk.Button(btns, text="Cancel", command=self.destroy, takefocus=False).pack(side="right",
                                                                                   padx=(0, 8))
        wrap = ttk.Frame(body)
        wrap.pack(fill="both", expand=True)
        self.cv = tk.Canvas(wrap, bg=BG, highlightthickness=0)
        sb = ttk.Scrollbar(wrap, orient="vertical", command=self.cv.yview)
        self.cv.configure(yscrollcommand=sb.set)
        sb.pack(side="right", fill="y")
        self.cv.pack(side="left", fill="both", expand=True)
        self.grid = ttk.Frame(self.cv)
        self.cv.create_window(0, 0, window=self.grid, anchor="nw")
        self.cv.bind("<Configure>", lambda e: self.layout())
        on_wheel(self, self.wheel, 12)
        self.fill()
        self.res.trace_add("write", lambda *a: self.show_shape())
        self.bind("<Escape>", lambda e: self.destroy())
        self.bind("<Return>", lambda e: self.create())
        dark_titlebar(self)
        center_on(self, app.root)
        self.grab_set()

    @staticmethod
    def res_name(size):
        """A size as the Resolution box shows it."""
        return next((r for r in RESOLUTIONS if size_of(r) == tuple(size)), f"{size[0]}x{size[1]}")

    def wheel(self, e):
        if e.widget.winfo_class() != "TCombobox":
            scroll_list(self.cv, e)

    def fill(self):
        for w in self.grid.winfo_children():
            w.destroy()
        self.tiles, self.photos, self.frames, self.sections = {}, [], {}, []
        recent = [p for p in self.app.settings.get("recent", []) if os.path.exists(p)][:8]
        if recent:
            self.section("Recent projects", "")
            for path in recent:
                self.tile(("recent", path), Path(path).stem, ago(os.path.getmtime(path)),
                          project_picture(path))
        self.section("New project", "Which shape should the video have? It can be changed later.")
        for size, name, use in self.SHAPES:
            self.tile(("size", size), name, use, self.shape_picture(*size))
        self.tile(("video", None), "From a video…", "in the shape of the video", self.plus_picture())
        templates = list_templates()
        if templates:
            self.section("Templates", "Made with File > Save as template")
        for folder, d in templates:
            t = d.get("template", {})
            w, h = d.get("frame") or (0, 0)
            if w:
                self.frames[folder] = (int(w), int(h))
            n = len(d.get("clips", []))
            info = (f"{w} x {h}   ·   " if w else "") + f"{n} clip{'' if n == 1 else 's'}"
            self.tile(("template", folder), t.get("name", folder.name), info, folder / "preview.png")
        self.select(None)
        self.layout()

    def section(self, title, hint):
        head = ttk.Frame(self.grid)
        head.pack(anchor="w", pady=(16 if self.sections else 0, 8))
        ttk.Label(head, text=title, style="Head.TLabel").pack(side="left")
        ttk.Label(head, text=hint, style="Muted.TLabel", font=SMALL_FONT).pack(side="left", padx=(12, 0))
        f = ttk.Frame(self.grid)
        f.pack(anchor="w")
        self.sections.append((f, []))

    def shape_picture(self, w, h):
        img = Image.new("RGB", (self.TW * 2, self.TH * 2), "#0e0e11")
        k = min(self.TW * 1.5 / w, self.TH * 1.56 / h)
        x, y = self.TW - w * k / 2, self.TH - h * k / 2
        ImageDraw.Draw(img).rounded_rectangle((x, y, x + w * k, y + h * k), 8, fill="#23232c",
                                              outline="#6b6b7c", width=3)
        return img.resize((self.TW, self.TH), Image.LANCZOS)

    def plus_picture(self):
        img = Image.new("RGB", (self.TW, self.TH), "#0e0e11")
        d, x, y = ImageDraw.Draw(img), self.TW // 2, self.TH // 2
        d.line((x - 11, y, x + 11, y), fill=ACCENT, width=2)
        d.line((x, y - 11, x, y + 11), fill=ACCENT, width=2)
        return img

    def tile(self, key, title, info, thumb):
        parent, tiles = self.sections[-1]
        f = tk.Frame(parent, bg=PANEL, highlightthickness=2, highlightbackground=PANEL,
                     cursor="hand2", padx=6, pady=6)
        img = thumb if isinstance(thumb, Image.Image) else Image.new("RGB", (self.TW, self.TH), "#0e0e11")
        if img is not thumb:
            try:
                with Image.open(thumb) as im:
                    im = im.convert("RGB")
                    im.thumbnail((self.TW, self.TH))
                    img.paste(im, ((self.TW - im.width) // 2, (self.TH - im.height) // 2))
            except OSError:
                pass
        ph = ImageTk.PhotoImage(img, master=self)
        self.photos.append(ph)
        pic = tk.Label(f, image=ph, bg=PANEL, bd=0)
        pic.pack()
        font = tkfont.Font(root=self, font=("Segoe UI Semibold", 10))
        while title and font.measure(title) > self.TW:
            title = title.rstrip("…")[:-1] + "…" if len(title) > 2 else ""
        t = tk.Label(f, text=title, bg=PANEL, fg=FG, font=("Segoe UI Semibold", 10), anchor="w")
        t.pack(fill="x", pady=(5, 0))
        i = tk.Label(f, text=info, bg=PANEL, fg=MUTED, font=("Segoe UI", 8), anchor="w")
        i.pack(fill="x")
        for w in (f, pic, t, i):
            w.bind("<Button-1>", lambda e, k=key: self.click(k))
            w.bind("<Double-Button-1>", lambda e, k=key: self.create() if k == self.choice else None)
            w.bind("<Enter>", lambda e, f=f, k=key: f.config(
                highlightbackground=ACCENT if k == self.choice else "#4c4c5c"))
            w.bind("<Leave>", lambda e, f=f, k=key: f.config(
                highlightbackground=ACCENT if k == self.choice else PANEL))
            if key[0] == "recent":
                w.bind("<Button-3>", lambda e, p=key[1]: self.recent_menu(e, p))
        if key[0] == "recent":
            Tip(f, key[1])
        self.tiles[key] = f
        tiles.append(f)

    def layout(self):
        for _, tiles in self.sections:
            tw = max(f.winfo_reqwidth() for f in tiles) + 10 if tiles else 1
            cols = max(1, (self.cv.winfo_width() + 10) // tw)
            for n, f in enumerate(tiles):
                f.grid(row=n // cols, column=n % cols, padx=(0, 10), pady=(0, 10), sticky="nw")
        self.grid.update_idletasks()
        self.cv.configure(scrollregion=(0, 0, 0, self.grid.winfo_reqheight()))

    def click(self, key):
        if key[0] == "recent":
            self.open(key[1])
        elif key[0] == "video":
            exts = " ".join(f"*{e}" for e in sorted(MEDIA_EXT))
            path = filedialog.askopenfilename(parent=self, initialdir=self.app.last_dir, filetypes=[
                ("Videos and pictures", exts)] + MEDIA_TYPES)
            if path:
                self.destroy()
                self.app.open_any(path)
        else:
            self.select(key)

    def select(self, key):
        """The key of a shape or template tile; None = the shape of the size in the Resolution box."""
        kind, what = key or (None, None)
        if kind == "size":
            now = size_of(self.res.get())
            if not now or abs(now[0] / now[1] - what[0] / what[1]) > 0.01:
                self.res.set(self.res_name(what))   # 4K stays 4K when it has that shape already
        elif what in self.frames:   # a template suggests its own size
            self.res.set(self.res_name(self.frames[what]))
        self.choice = key
        self.show_shape()
        if kind == "template":
            self.del_btn.pack(side="left", padx=(8, 0))
        else:
            self.del_btn.pack_forget()

    def show_shape(self):
        """Marks the tile that is chosen: a template, or the shape of the resolution."""
        if not self.choice or self.choice[0] != "template":
            w, h = size_of(self.res.get()) or (0, 1)
            self.choice = next((k for k in self.tiles if k[0] == "size"
                                and abs(k[1][0] / k[1][1] - w / h) < 0.01), None)
        for k, f in self.tiles.items():
            f.config(highlightbackground=ACCENT if k == self.choice else PANEL)

    def recent_menu(self, e, path):
        menu = tk.Menu(self, tearoff=0, bg=FIELD, fg=FG, activebackground=ACCENT,
                       activeforeground="white", bd=0, font=UI_FONT)
        menu.add_command(label="Open", command=lambda: self.open(path))
        menu.add_command(label="Show in folder", command=lambda: show_file(path))
        menu.add_command(label="Remove from this list", command=lambda: (
            self.app.drop_recent(path), self.fill()))
        menu.tk_popup(e.x_root, e.y_root)

    def delete(self):
        if not self.choice or self.choice[0] != "template":
            return
        folder = self.choice[1]
        if messagebox.askyesno("Delete template", f"Delete the template {folder.name}?\n"
                                                  "Projects made from it are not affected.",
                               parent=self):
            shutil.rmtree(folder, ignore_errors=True)
            self.choice = None
            self.fill()

    def create(self):
        size = size_of(self.res.get())
        if not size:
            messagebox.showerror("Resolution", "Type a size like 1920x1080 (16 to 8192 px).",
                                 parent=self)
            return
        choice = self.choice[1] if self.choice and self.choice[0] == "template" else None
        self.destroy()
        self.app.settings["frame"] = list(size)
        save_settings(self.app.settings)
        self.app.start_project(choice, size)

    def open(self, path):
        """A recent project, or (None) pick one / a video with the Open dialog."""
        if not path:
            path = filedialog.askopenfilename(
                parent=self, initialdir=self.app.last_dir, filetypes=PROJECT_TYPES)
            if not path:
                return
        self.destroy()
        self.app.open_any(path)


class AboutDialog(tk.Toplevel):
    """Help > About q-edit."""

    def __init__(self, app):
        super().__init__(app.root)
        self.title("About q-edit")
        self.configure(bg=BG)
        self.transient(app.root)
        self.resizable(False, False)
        body = ttk.Frame(self, padding=(24, 20, 24, 16))
        body.pack(fill="both", expand=True)
        ttk.Label(body, text="q-edit", font=("Segoe UI Semibold", 18)).pack(anchor="w")
        ttk.Label(body, text=f"Version {APP_VERSION}", style="Muted.TLabel").pack(anchor="w")
        ttk.Label(body, text="A small video editor: cut, layer, caption and export. Everything happens "
                             "on this computer; no video or sound is sent anywhere.",
                  wraplength=430, justify="left").pack(anchor="w", pady=(12, 12))
        ttk.Label(body, text="Made with", style="Head.TLabel").pack(anchor="w")
        ttk.Label(body, text="FFmpeg (GPL)  ·  whisper.cpp (MIT)  ·  Pillow (MIT-CMU)  ·  tkinterdnd2 "
                             "(MIT)  ·  Montserrat font (SIL OFL)  ·  Python and Tk",
                  style="Muted.TLabel", wraplength=430, justify="left").pack(anchor="w", pady=(2, 14))
        btns = ttk.Frame(body)
        btns.pack(fill="x")
        ttk.Button(btns, text="Close", style="Accent.TButton", command=self.destroy,
                   takefocus=False).pack(side="right")
        ttk.Button(btns, text="Website and new versions", takefocus=False,
                   command=lambda: webbrowser.open(WEBSITE)).pack(side="left")
        ttk.Button(btns, text="Settings folder", takefocus=False,
                   command=lambda: open_file(SETTINGS_FILE.parent)).pack(side="left", padx=8)
        self.bind("<Escape>", lambda e: self.destroy())
        dark_titlebar(self)
        center_on(self, app.root)
        self.focus_set()


def microphones(text=None):
    """[(name, how FFmpeg opens it)] of the microphones Windows has."""
    if text is None:
        text = subprocess.run(["ffmpeg", "-hide_banner", "-list_devices", "true", "-f", "dshow", "-i",
                               "dummy"], capture_output=True, creationflags=NOWIN
                              ).stderr.decode("utf-8", "replace")
    return [(m[1], m[2] or m[1]) for m in re.finditer(
        r'"([^"\r\n]+)" \([^)\r\n]*audio[^)\r\n]*\)[^\r\n]*(?:\r?\n[^\r\n]*Alternative name "([^"\r\n]+)")?', text)]


def mic_input(device):
    return ["-f", "dshow", "-audio_buffer_size", "40", "-i", f"audio={device}"]


class Recorder:
    """Records a microphone into a WAV file (48 kHz mono) until stop()."""

    def __init__(self, source, path):
        self.path = path
        self.level = 0.0       # loudest sample of the last moment, 0-1
        self.first_at = None   # perf_counter() of the first sample
        self.samples, self.error = 0, ""
        self.proc = subprocess.Popen(["ffmpeg", "-v", "error", *source, "-ac", "1", "-ar", "48000", "-f",
                                      "s16le", "-"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                     stderr=subprocess.PIPE, creationflags=NOWIN)
        self.thread = threading.Thread(target=self._read, daemon=True)
        self.thread.start()

    def _read(self):
        path = Path(self.path)
        try:
            path.parent.mkdir(parents=True, exist_ok=True)
            with wave.open(str(path), "wb") as w:
                w.setnchannels(1)
                w.setsampwidth(2)
                w.setframerate(48000)
                rest = b""
                while True:
                    data = self.proc.stdout.read1(9600)
                    if not data:
                        break
                    data = rest + data
                    rest = data[len(data) // 2 * 2:]
                    data = data[:len(data) // 2 * 2]
                    if self.first_at is None:
                        self.first_at = time.perf_counter() - len(data) / 96000
                    w.writeframes(data)
                    self.samples += len(data) // 2
                    v = struct.unpack(f"<{len(data) // 2}h", data)
                    self.level = max(max(v, default=0), -min(v, default=0)) / 32768
        except (OSError, ValueError, wave.Error) as e:
            self.error = str(e)
        self.error = self.error or self.proc.stderr.read().decode("utf-8", "replace").strip()[-300:]

    def running(self):
        return self.thread.is_alive()

    def stop(self):
        try:
            self.proc.stdin.write(b"q")   # FFmpeg's own way: nothing of the end gets lost
            self.proc.stdin.close()
            self.proc.wait(2)
        except (OSError, ValueError, subprocess.TimeoutExpired):
            self.proc.kill()
        self.thread.join(2)


class VoiceDialog(tk.Toplevel):
    """Add > Your voice: records the microphone while the video plays, from the playhead on."""

    def __init__(self, app):
        super().__init__(app.root)
        self.app, self.rec, self.job, self.mics = app, None, None, []
        app.pause()
        self.title("Record your voice")
        self.configure(bg=BG)
        self.transient(app.root)
        self.resizable(False, False)
        body = ttk.Frame(self, padding=(18, 16, 18, 14))
        body.pack(fill="both", expand=True)
        ttk.Label(body, text="Microphone").grid(row=0, column=0, sticky="w", padx=(0, 12))
        self.mic = tk.StringVar(value="Looking for microphones…")
        self.box = ttk.Combobox(body, textvariable=self.mic, state="readonly", width=38)
        self.box.grid(row=0, column=1, sticky="ew")
        self.hear = tk.BooleanVar(value=app.settings.get("voice_hear", False))
        self.hear_box = ttk.Checkbutton(body, text="Play the sound of the video too (only with headphones)",
                                        variable=self.hear, takefocus=False)
        self.hear_box.grid(row=1, column=0, columnspan=2, sticky="w", pady=(10, 4))
        self.meter = tk.Canvas(body, height=10, bg=FIELD, highlightthickness=0)
        self.meter.grid(row=2, column=0, columnspan=2, sticky="ew", pady=(8, 4))
        self.note = ttk.Label(body, text=f"The recording starts at the playhead ({fmt_time(app.cur)}) and gets "
                                         f"a track of its own.", style="Muted.TLabel", wraplength=430,
                              justify="left")
        self.note.grid(row=3, column=0, columnspan=2, sticky="w", pady=(2, 0))
        btns = ttk.Frame(body)
        btns.grid(row=4, column=0, columnspan=2, sticky="e", pady=(14, 0))
        ttk.Button(btns, text="Cancel", command=self.destroy, takefocus=False).pack(side="left", padx=(0, 8))
        self.go_btn = ttk.Button(btns, text="Record", style="Accent.TButton", command=self.toggle,
                                 takefocus=False)
        self.go_btn.pack(side="left")
        self.go_btn.state(["disabled"])
        self.bind("<Escape>", lambda e: self.destroy())
        for key in ("<space>", "<Return>"):
            self.bind(key, lambda e: self.toggle())
        dark_titlebar(self)
        center_on(self, app.root)
        self.grab_set()
        self.focus_set()
        found = []
        look = threading.Thread(target=lambda: found.extend(microphones()), daemon=True)
        look.start()

        def ready():
            if look.is_alive():
                self.job = self.after(80, ready)
                return
            self.mics = found
            names = [m[0] for m in found]
            last = app.settings.get("mic")
            self.box.config(values=names)
            self.mic.set(last if last in names else names[0] if names else "No microphone found")
            self.go_btn.state(["!disabled"] if names else ["disabled"])
        ready()

    def toggle(self):
        if self.rec:
            self.finish()
        elif self.mics and not self.go_btn.instate(["disabled"]):
            self.go_btn.state(["disabled"])
            self.box.state(["disabled"])
            self.hear_box.state(["disabled"])
            self.count(3)

    def count(self, n):
        if n:
            self.note.config(text=f"Starting in {n}…")
            self.job = self.after(700, lambda: self.count(n - 1))
        else:
            self.begin()

    def begin(self):
        app, name = self.app, self.mic.get()
        app.settings.update(mic=name, voice_hear=self.hear.get())
        save_settings(app.settings)
        device = next((d for n, d in self.mics if n == name), name)
        path = USER_DIR / "recordings" / f"Voice {time.strftime('%Y-%m-%d %H.%M.%S')}.wav"
        self.rec = Recorder(mic_input(device), path)
        self.at = app.on_frame(app.cur)
        self.player = None
        self.loop_was, self.mute_was = app.loop.get(), app.mute.get()
        self.go_btn.config(text="Stop")
        self.note.config(text="Waiting for the microphone…")
        self.t0 = time.perf_counter()
        self.tick()

    def tick(self):
        """Starts the video once the microphone runs; then shows time and loudness."""
        self.job = self.after(50, self.tick)
        app, rec = self.app, self.rec
        if not rec.running() or rec.first_at is None and time.perf_counter() - self.t0 > 8:
            self.after_cancel(self.job)
            rec.stop()
            error, self.rec = rec.error, None
            self.stop_video()
            self.destroy()
            log_error(f"microphone: {error}")
            messagebox.showerror("Record your voice", "The microphone could not be used.\n\nIs it plugged in, "
                                 "and may desktop apps use it? See Windows Settings > Privacy & security > "
                                 "Microphone.")
            return
        if rec.first_at is None:
            return
        if self.go_btn.instate(["disabled"]):
            self.go_btn.state(["!disabled"])
            if app.clips and self.at < app.tl_end() - 0.1:
                app.loop.set(False)
                app.mute.set(self.mute_was or not self.hear.get())
                app.cur, app.rate = self.at, 1.0
                app.play()
                self.player = app.player
        self.note.config(text=f"Recording   {fmt_time(rec.samples / 48000)}   ·   Space stops")
        w, x = self.meter.winfo_width(), 0
        if rec.level > 0.001:
            x = w * min(max(1 + 20 * math.log10(rec.level) / 50, 0), 1)   # -50 dB to full
        self.meter.delete("all")
        self.meter.create_rectangle(0, 0, x, 12, outline="", fill="#ff4d4d" if rec.level > 0.97 else
                                    "#ffc14d" if rec.level > 0.7 else "#4cc38a")

    def stop_video(self):
        self.app.pause()
        self.app.loop.set(self.loop_was)
        self.app.mute.set(self.mute_was)

    def finish(self):
        if self.go_btn.instate(["disabled"]):
            return
        rec, self.rec = self.rec, None
        self.after_cancel(self.job)
        rec.stop()
        # the first sample was there before the first picture: that much is skipped
        shown = self.player and self.player.first_at
        early = max(shown - rec.first_at, 0.0) if shown else 0.0
        self.stop_video()
        self.destroy()
        self.app.add_voice(rec.path, self.at, early)

    def destroy(self):
        if self.job:
            self.after_cancel(self.job)
        if self.rec:   # cancelled while recording
            rec, self.rec = self.rec, None
            rec.stop()
            self.stop_video()
            try:
                os.remove(rec.path)
            except OSError:
                pass
        super().destroy()


class CaptionDialog(tk.Toplevel):
    """Auto captions: language, model (Fast / Accurate) and caption length."""

    def __init__(self, app, clips):
        super().__init__(app.root)
        self.app, self.clips = app, clips
        self.title("Auto captions")
        self.configure(bg=BG)
        self.transient(app.root)
        self.resizable(False, False)
        prev = app.settings.get("captions", {})
        body = ttk.Frame(self, padding=(18, 16, 18, 14))
        body.pack(fill="both", expand=True)
        names = sorted({Path(c["path"]).name for c in clips})
        ttk.Label(body, text="Auto captions", style="Head.TLabel").grid(row=0, column=0,
                                                                       columnspan=2, sticky="w")
        ttk.Label(body, text=", ".join(names)[:70], style="Muted.TLabel").grid(
            row=1, column=0, columnspan=2, sticky="w", pady=(0, 10))
        self.lang = tk.StringVar(value=prev.get("lang", "English"))
        self.model = tk.StringVar(value=prev.get("model", "Accurate"))
        self.length = tk.StringVar(value=prev.get("length", next(iter(CAPTION_LENGTHS))))
        ttk.Label(body, text="Language").grid(row=2, column=0, sticky="w", padx=(0, 14), pady=4)
        ttk.Combobox(body, textvariable=self.lang, values=list(CAPTION_LANGS), state="readonly",
                     width=34).grid(row=2, column=1, sticky="w")
        ttk.Label(body, text="Caption length").grid(row=3, column=0, sticky="w", padx=(0, 14), pady=4)
        ttk.Combobox(body, textvariable=self.length, values=list(CAPTION_LENGTHS),
                     state="readonly", width=34).grid(row=3, column=1, sticky="w")
        ttk.Label(body, text="Speech model").grid(row=4, column=0, sticky="nw", padx=(0, 14), pady=4)
        models = ttk.Frame(body)
        models.grid(row=4, column=1, sticky="w", pady=4)
        for name, desc in (("Accurate", "best for Hungarian, slower"), ("Fast", "quick, best for clear English")):
            file, mb = WHISPER_MODELS[name]
            have = (MODELS_DIR / file).exists()
            ttk.Radiobutton(models, text=f"{name}: {desc}", value=name, variable=self.model,
                            takefocus=False).pack(anchor="w")
            ttk.Label(models, text=("downloaded" if have else f"downloads {mb} MB once"),
                      style="Muted.TLabel").pack(anchor="w", padx=(22, 0), pady=(0, 4))
        ttk.Label(body, text="Captions go on a new video track at the top. Click one to fix "
                             "its text, move or size it in the inspector.", style="Muted.TLabel",
                  wraplength=420, justify="left").grid(row=5, column=0, columnspan=2, sticky="w",
                                                       pady=(8, 0))
        btns = ttk.Frame(body)
        btns.grid(row=6, column=0, columnspan=2, sticky="ew", pady=(14, 0))
        ttk.Button(btns, text="Create captions", style="Accent.TButton", command=self.ok,
                   takefocus=False).pack(side="right")
        ttk.Button(btns, text="Cancel", command=self.destroy, takefocus=False).pack(side="right",
                                                                                   padx=(0, 8))
        self.bind("<Return>", lambda e: self.ok())
        self.bind("<Escape>", lambda e: self.destroy())
        dark_titlebar(self)
        center_on(self, app.root)
        self.grab_set()

    def ok(self):
        choice = {"lang": self.lang.get(), "model": self.model.get(), "length": self.length.get()}
        self.app.settings["captions"] = choice
        save_settings(self.app.settings)
        self.destroy()
        self.app.start_captions(self.clips, CAPTION_LANGS[choice["lang"]],
                                WHISPER_MODELS[choice["model"]][0], CAPTION_LENGTHS[choice["length"]])


def quiet_parts(level, limit, least, pad, rate=PEAKS_PER_SEC):
    """[(from, to)] seconds where level (one byte per 1/rate s) stays under limit for at least
    `least` s, shortened by pad where sound comes before or after."""
    marks = bytes(level).translate(bytes(1 if v >= limit else 0 for v in range(256)))
    out = []
    for m in re.finditer(b"\0{%d,}" % max(1, round(least * rate)), marks):
        a = m.start() / rate + (pad if m.start() else 0)
        b = m.end() / rate - (pad if m.end() < len(marks) else 0)
        if b - a >= 0.05:
            out.append((a, b))
    return out


class PausesDialog(tk.Toplevel):
    """Clip > Cut out pauses: marks what would go in red on the timeline while it is open."""

    def __init__(self, app, clips):
        super().__init__(app.root)
        self.app, self.clips = app, clips
        self.start = min(c["start"] for c in clips)
        self.title("Cut out pauses")
        self.configure(bg=BG)
        self.resizable(False, False)
        self.transient(app.root)
        body = ttk.Frame(self, padding=(20, 16, 20, 16))
        body.pack()
        tracks = sorted({c["track"] for c in clips})
        self.track = tk.StringVar(value=f"A{tracks[0] + 1}")
        focus = next((c for c in clips if c["id"] == app.insp_focus), None)
        if focus:
            self.track.set(f"A{focus['track'] + 1}")
        if len(tracks) > 1:   # game sound and microphone, for example
            row = ttk.Frame(body)
            row.pack(fill="x", pady=(0, 8))
            ttk.Label(row, text="Listen for the voice on").pack(side="left")
            box = ttk.Combobox(row, textvariable=self.track, state="readonly", width=12,
                               values=[f"A{t + 1}" for t in tracks] + ["all of them"])
            box.pack(side="left", padx=8)
            box.bind("<<ComboboxSelected>>", lambda e: self.listen())
        grid = ttk.Frame(body, style="Panel.TFrame", padding=(12, 8))
        grid.pack(fill="x")
        grid.columnconfigure(1, weight=1, minsize=220)
        self.fields = [SlideField(grid, r, label, lo, hi, step, fmt, default, lambda v: self.find(),
                                  lambda: None)
                       for r, (label, lo, hi, step, fmt, default) in enumerate((
                           ("Quieter than", -48, -6, 0.5, "{:.0f} dB", -35),
                           ("Longer than", 0.2, 3, 0.05, "{:.2f} s", 0.6),
                           ("Keep around speech", 0, 0.6, 0.01, "{:.2f} s", 0.12)))]
        self.text = ttk.Label(body, text="", style="Muted.TLabel")
        self.text.pack(anchor="w", pady=(10, 0))
        btns = ttk.Frame(body)
        btns.pack(fill="x", pady=(14, 0))
        self.go_btn = ttk.Button(btns, text="Cut them out", style="Accent.TButton", takefocus=False,
                                 command=self.go)
        self.go_btn.pack(side="right")
        ttk.Button(btns, text="Cancel", command=self.destroy, takefocus=False).pack(
            side="right", padx=(0, 8))
        self.listen()
        self.bind("<Escape>", lambda e: self.destroy())
        self.bind("<Return>", lambda e: self.go())
        dark_titlebar(self)
        center_on(self, app.root)
        self.grab_set()
        self.focus_set()

    def listen(self):
        """Loudness over time of the picked track(s), and a limit between its noise and its voice."""
        clips = [c for c in self.clips if self.track.get() in (f"A{c['track'] + 1}", "all of them")]
        self.start = min(c["start"] for c in clips)
        n = round((max(c["start"] + c["dur"] for c in clips) - self.start) * PEAKS_PER_SEC)
        level, there = bytearray(n), bytearray(n)
        for c in clips:
            pk, k = self.app.peaks[c["path"], c.get("stream", 0)], spd(c)
            first = round((c["start"] - self.start) * PEAKS_PER_SEC)
            for i in range(first, min(n, first + round(c["dur"] * PEAKS_PER_SEC))):
                at = int(c["inp"] * PEAKS_PER_SEC + (i - first) * k)
                level[i] = max(level[i], pk[at] if at < len(pk) else 0)
                there[i] = 1
        heard = sorted(v for v, t in zip(level, there) if t)
        if heard:
            low, high = (20 * math.log10(max(heard[int(len(heard) * q)], 1) / 255) for q in (0.1, 0.9))
            if high - low > 10:
                self.fields[0].default = round(min(max(low + (high - low) * 0.35, -45.0), -12.0))
                self.fields[0].show(self.fields[0].default)
        self.level = bytes(v if t else 255 for v, t in zip(level, there))   # gaps are left alone
        self.find()

    def find(self):
        db, least, pad = (f.value for f in self.fields)
        parts = quiet_parts(self.level, 255 * 10 ** (db / 20), max(least, 2 * pad + 0.05), pad)
        fps = self.app.pfps or 30.0   # whole frames, so picture and sound are cut alike
        self.spans = [(math.ceil((self.start + a) * fps - 1e-6) / fps,
                       math.floor((self.start + b) * fps + 1e-6) / fps) for a, b in parts]
        self.spans = [(a, b) for a, b in self.spans if b > a]
        cut = sum(b - a for a, b in self.spans)
        n = len(self.spans)
        self.text.config(text=f"{n} pause{'' if n == 1 else 's'}, {fmt_time(cut)} shorter   ·   shown "
                              f"in red on the timeline" if n else "No pauses found with these settings")
        self.go_btn.state(["!disabled" if n else "disabled"])
        self.app.cut_preview = self.spans
        self.app.draw_timeline_soon()

    def go(self):
        app, spans = self.app, self.spans
        if not spans:
            return
        ids = {i for c in self.clips for i in app.linked(c)}
        tracks = sorted({(c["kind"], c["track"]) for c in app.clips if c["id"] in ids})
        before = app.snapshot()
        app.cut_out(spans, tracks)
        app.sel.clear()
        app.cur = min(app.cur, app.tl_end())
        self.destroy()
        app.commit(before)
        n, cut = len(spans), sum(b - a for a, b in spans)
        app.status.config(text=f"{n} pause{'' if n == 1 else 's'} cut out   ·   {fmt_time(cut)} shorter")

    def destroy(self):
        self.app.cut_preview = []
        self.app.draw_timeline_soon()
        super().destroy()


class CaptionsWindow(tk.Toplevel):
    """Captions > Edit all captions: every caption as a line of text, with find and replace."""

    def __init__(self, app):
        super().__init__(app.root)
        self.app = app
        self.ids = [c["id"] for c in app.caption_list()]
        self.title("Edit captions")
        self.configure(bg=BG)
        self.transient(app.root)
        self.geometry("760x560")
        self.minsize(480, 300)
        body = ttk.Frame(self, padding=(18, 14, 18, 14))
        body.pack(fill="both", expand=True)
        ttk.Label(body, text="One line per caption. Change the text after the bar; delete a line to "
                             "delete its caption. \u201c / \u201d is a line break.",
                  style="Muted.TLabel", wraplength=700, justify="left").pack(anchor="w", pady=(0, 8))
        find = ttk.Frame(body)
        find.pack(fill="x", pady=(0, 8))
        self.old, self.new = tk.StringVar(), tk.StringVar()
        ttk.Label(find, text="Find").pack(side="left")
        ttk.Entry(find, textvariable=self.old, width=20).pack(side="left", padx=(6, 12))
        ttk.Label(find, text="Replace with").pack(side="left")
        ttk.Entry(find, textvariable=self.new, width=20).pack(side="left", padx=(6, 8))
        ttk.Button(find, text="Replace all", command=self.replace, takefocus=False).pack(side="left")
        self.note = ttk.Label(find, text="", style="Muted.TLabel")
        self.note.pack(side="left", padx=10)
        btns = ttk.Frame(body)
        btns.pack(side="bottom", fill="x", pady=(12, 0))
        ttk.Button(btns, text="Save changes", style="Accent.TButton", command=self.save,
                   takefocus=False).pack(side="right")
        ttk.Button(btns, text="Cancel", command=self.destroy, takefocus=False).pack(
            side="right", padx=(0, 8))
        wrap = ttk.Frame(body)
        wrap.pack(fill="both", expand=True)
        self.text = tk.Text(wrap, bg=FIELD, fg=FG, insertbackground=FG, relief="flat", font=UI_FONT,
                            padx=8, pady=6, undo=True, wrap="none", spacing3=3)
        sb = ttk.Scrollbar(wrap, orient="vertical", command=self.text.yview)
        self.text.configure(yscrollcommand=sb.set)
        sb.pack(side="right", fill="y")
        self.text.pack(side="left", fill="both", expand=True)
        for n, i in enumerate(self.ids, 1):
            c = app.by_id(i)
            self.text.insert("end", f"{n:>4}   {fmt_time(c['start']):>8}  | " +
                             c["caption"].replace("\n", " / ") + "\n")
        self.text.edit_reset()
        self.bind("<Escape>", lambda e: self.destroy())
        dark_titlebar(self)
        center_on(self, app.root)
        self.text.focus_set()
        self.text.mark_set("insert", "1.end")
        self.grab_set()

    def lines(self):
        """{caption number: text} of what the box holds."""
        out = {}
        for line in self.text.get("1.0", "end-1c").splitlines():
            m = re.match(r"\s*(\d+)[^|]*\|\s?(.*)", line)
            if m and 1 <= int(m[1]) <= len(self.ids):
                out[int(m[1])] = "\n".join(x.strip() for x in m[2].split(" / ")).strip()
        return out

    def replace(self):
        if not self.old.get():
            return
        n, want = 0, re.compile(re.escape(self.old.get()), re.I)
        for k in range(1, int(self.text.index("end-1c").split(".")[0]) + 1):
            line = self.text.get(f"{k}.0", f"{k}.end")
            head, bar, text = line.partition("|")
            text, found = want.subn(lambda m: self.new.get(), text)
            if bar and found:
                n += found
                self.text.replace(f"{k}.0", f"{k}.end", head + bar + text)
        self.note.config(text=f"{n} replaced" if n else "Not found")

    def save(self):
        app, texts = self.app, self.lines()
        before, gone = app.snapshot(), set()
        for n, i in enumerate(self.ids, 1):
            c = next((c for c in app.clips if c["id"] == i), None)
            if c and texts.get(n):
                c["caption"] = texts[n]
            elif c:
                gone.add(i)
        app.clips = [c for c in app.clips if c["id"] not in gone]
        app.commit(before)
        app.refresh_inspector(force=True)
        self.destroy()


class ShortcutsDialog(tk.Toplevel):
    """Help > Keyboard shortcuts: App.shortcuts() in two columns."""

    def __init__(self, app):
        super().__init__(app.root)
        self.title("Keyboard shortcuts")
        self.configure(bg=BG)
        self.transient(app.root)
        self.resizable(False, False)
        body = ttk.Frame(self, padding=(20, 14, 20, 16))
        body.pack(fill="both", expand=True)
        groups = app.shortcuts()
        for col, part in enumerate((groups[:1] + groups[2:4], groups[1:2] + groups[4:])):
            side = ttk.Frame(body)
            side.grid(row=0, column=col, sticky="n", padx=(0 if col == 0 else 36, 0))
            r = 0
            for title, rows in part:
                ttk.Label(side, text=title, style="Head.TLabel").grid(
                    row=r, column=0, columnspan=2, sticky="w", pady=(12 if r else 0, 4))
                r += 1
                for keys, text, _ in rows:
                    if text:
                        ttk.Label(side, text=keys, font=("Segoe UI Semibold", 9)).grid(
                            row=r, column=0, sticky="w", padx=(0, 18), pady=1)
                        ttk.Label(side, text=text, style="Muted.TLabel", font=SMALL_FONT).grid(
                            row=r, column=1, sticky="w", pady=1)
                        r += 1
        self.bind("<Escape>", lambda e: self.destroy())
        self.bind("<F1>", lambda e: self.destroy())
        dark_titlebar(self)
        center_on(self, app.root)
        self.focus_set()


FPS_AUTO = "From the first video"


def ask_settings(parent, size, fps):
    """Project settings: (w, h) and the frame rate (None = from the first video), or None."""
    win = tk.Toplevel(parent)
    win.title("Project settings")
    win.configure(bg=BG)
    win.transient(parent)
    win.resizable(False, False)
    body = ttk.Frame(win, padding=(18, 16, 18, 14))
    body.pack(fill="both", expand=True)
    ttk.Label(body, text="Resolution").grid(row=0, column=0, sticky="w", padx=(0, 14), pady=4)
    var = tk.StringVar(value=next((r for r in RESOLUTIONS if size_of(r) == size), "%dx%d" % size))
    box = ttk.Combobox(body, textvariable=var, values=RESOLUTIONS, width=44)
    box.grid(row=0, column=1, pady=4)
    ttk.Label(body, text="Every clip is fit into this frame; positions scale along.",
              style="Muted.TLabel").grid(row=1, column=1, sticky="w", pady=(0, 8))
    ttk.Label(body, text="Frame rate").grid(row=2, column=0, sticky="w", padx=(0, 14), pady=4)
    rate = tk.StringVar(value=f"{fps:g}" if fps else FPS_AUTO)
    ttk.Combobox(body, textvariable=rate, values=[FPS_AUTO] + FPS_OPTS[1:], width=44
                 ).grid(row=2, column=1, pady=4)
    ttk.Label(body, text="Frames per second of the export.", style="Muted.TLabel").grid(
        row=3, column=1, sticky="w")
    out = []

    def ok():
        size = size_of(var.get())
        if not size:
            messagebox.showerror("Resolution", "Type a size like 1920x1080 (16 to 8192 px).",
                                 parent=win)
            return
        fps = None
        if rate.get().strip() not in ("", FPS_AUTO):
            try:
                fps = float(rate.get().replace(",", "."))
            except ValueError:
                fps = 0.0
            if not 1 <= fps <= 240:
                messagebox.showerror("Frame rate", "Type a number from 1 to 240.", parent=win)
                return
        out.append((size, fps))
        win.destroy()
    btns = ttk.Frame(body)
    btns.grid(row=4, column=0, columnspan=2, sticky="ew", pady=(14, 0))
    ttk.Button(btns, text="OK", style="Accent.TButton", command=ok).pack(side="right")
    ttk.Button(btns, text="Cancel", command=win.destroy).pack(side="right", padx=(0, 8))
    win.bind("<Return>", lambda e: ok())
    win.bind("<Escape>", lambda e: win.destroy())
    dark_titlebar(win)
    center_on(win, parent)
    box.focus_set()
    win.grab_set()
    parent.wait_window(win)
    return out[0] if out else None


# ---------------------------------------------------------------- wheel and touchpad
def on_wheel(w, f, step=120, sideways=None, everywhere=False):
    """Calls f(event) when the mouse wheel turns over w; event.delta is 120 for each notch.
    Tk 8.6 turns a touchpad into such notches by itself. Tk 9 (in the ARM build) reports it apart,
    see touchpad()."""
    def bind(event, fn):
        w.bind_all(event, fn, add="+") if everywhere else w.bind(event, fn)
    bind("<MouseWheel>", f)
    if tk.TkVersion >= 9:
        bind("<TouchpadScroll>", touchpad(f, step, sideways))


def touchpad(f, step=120, sideways=None):
    """Handler for Tk 9's <TouchpadScroll>: many small movements, up/down and sideways packed into
    one number. f(event), and sideways(event) for the other direction (more than 0 = to the left),
    get them as event.delta in multiples of step; what is left over waits for the next event."""
    rest, last = [0, 0], [0.0]

    def scroll(e):
        now, packed, result = time.perf_counter(), e.delta, None
        if now - last[0] > 1.5:   # a new swipe
            rest[:] = 0, 0
        last[0] = now
        for i, (part, call) in enumerate(((packed, f), (packed >> 16, sideways))):
            rest[i] += (part & 0xFFFF ^ 0x8000) - 0x8000   # 16 bits with a sign
            e.delta = int(rest[i] / step) * step
            rest[i] -= e.delta
            if e.delta and call:
                result = call(e) or result
        return result
    return scroll


def scroll_list(cv, e):
    """Scrolls a canvas up or down: a tenth of its height for each notch."""
    top, bottom = cv.yview()
    if (top, bottom) == (0.0, 1.0):
        return
    if e.delta % 120:
        cv.yview_moveto(top - (bottom - top) / 10 * e.delta / 120)
    else:
        cv.yview_scroll(-e.delta // 120, "units")


# ---------------------------------------------------------------- inspector control
class SlideField:
    """DaVinci-style number control on one grid row: label, optional slider, value box, reset.
    Drag the value box sideways to change it (Shift = fine, Ctrl = coarse), click it to type,
    use the wheel to nudge, double-click the slider or click the arrow to reset."""
    typing = None   # closes the field that is being typed in, if any

    @staticmethod
    def finish():
        """Applies a value that is still being typed: before another clip is selected, or it
        would end up on that one."""
        if SlideField.typing:
            SlideField.typing(True)

    def __init__(self, parent, row, label, lo, hi, step, fmt, default, on_change, on_end,
                 slider=True):
        self.lo, self.hi, self.step, self.fmt, self.default = lo, hi, step, fmt, default
        self.on_change, self.on_end = on_change, on_end
        self.value, self.editor = default, None
        ttk.Label(parent, text=label, style="PanelMuted.TLabel").grid(row=row, column=0,
                                                                      sticky="w", padx=(0, 8))
        self.cv = None
        if slider:
            self.cv = tk.Canvas(parent, height=22, bg=PANEL, highlightthickness=0, cursor="hand2")
            self.cv.grid(row=row, column=1, sticky="ew", padx=(0, 8))
            self.cv.bind("<Configure>", lambda e: self.draw())
            self.cv.bind("<ButtonPress-1>", self.slide)
            self.cv.bind("<B1-Motion>", self.slide)
            self.cv.bind("<ButtonRelease-1>", lambda e: self.on_end())
            self.cv.bind("<Double-Button-1>", lambda e: self.set(self.default, end=True))
            on_wheel(self.cv, self.wheel, 30)
        self.box = tk.Label(parent, bg=FIELD, fg=FG, font=("Consolas", 10), width=9, anchor="e",
                            padx=6, pady=2, cursor="sb_h_double_arrow", highlightthickness=1,
                            highlightbackground=BORDER)
        self.box.grid(row=row, column=2, pady=2, sticky="e")
        self.box.bind("<ButtonPress-1>", self.press)
        self.box.bind("<B1-Motion>", self.scrub)
        self.box.bind("<ButtonRelease-1>", self.release)
        on_wheel(self.box, self.wheel, 30)
        self.box.bind("<Enter>", lambda e: self.box.config(highlightbackground=ACCENT))
        self.box.bind("<Leave>", lambda e: self.box.config(highlightbackground=BORDER))
        reset = tk.Label(parent, text=ICON["undo"], bg=PANEL, fg=MUTED, font=(ICON_FONT, 9),
                         cursor="hand2", padx=4)
        reset.grid(row=row, column=3, padx=(4, 0))
        reset.bind("<Button-1>", lambda e: self.set(self.default, end=True))
        reset.bind("<Enter>", lambda e: reset.config(fg=FG))
        reset.bind("<Leave>", lambda e: reset.config(fg=MUTED))
        Tip(reset, f"Reset {label.lower()}")
        self.show(default)

    def show(self, v):
        """Displays a value from the model (no callbacks)."""
        self.value = v
        self.box.config(text=self.fmt.format(v))
        self.draw()

    def set(self, v, end=False):
        v = min(max(v, self.lo), self.hi)
        if v != self.value:
            self.show(v)
            self.on_change(v)
        if end:
            self.on_end()

    def draw(self):
        if not self.cv:
            return
        c = self.cv
        c.delete("all")
        w, mid = c.winfo_width(), 11
        if w < 24:
            return
        x0, x1 = 8, w - 8

        def x_of(v):
            return x0 + (x1 - x0) * (min(max(v, self.lo), self.hi) - self.lo) / (self.hi - self.lo)
        c.create_line(x0, mid, x1, mid, fill=BORDER, width=4, capstyle="round")
        x, xd = x_of(self.value), x_of(self.default)
        if abs(x - xd) >= 1:   # filled from the default, so a changed value stands out
            c.create_line(xd, mid, x, mid, fill=ACCENT, width=4)
        c.create_line(xd, mid - 5, xd, mid + 5, fill=MUTED)
        c.create_oval(x - 7, mid - 7, x + 7, mid + 7, fill="white", outline=ACCENT, width=2)

    def slide(self, e):
        w = self.cv.winfo_width()
        v = self.lo + (self.hi - self.lo) * (e.x - 8) / max(w - 16, 1)
        if abs(v - self.default) <= (self.hi - self.lo) * 0.012:   # sticks to the default
            v = self.default
        self.set(round(v / self.step) * self.step)

    def press(self, e):
        self.px, self.pv, self.moved = e.x_root, self.value, False

    def scrub(self, e):
        dx = e.x_root - self.px
        if not self.moved and abs(dx) < 3:
            return
        self.moved = True
        mul = 0.1 if e.state & 0x1 else (10 if e.state & 0x4 else 1)
        self.set(self.pv + dx * self.step * mul)

    def release(self, e):
        if self.moved:
            self.on_end()
        else:
            self.edit()

    def wheel(self, e):
        mul = 0.1 if e.state & 0x1 else (10 if e.state & 0x4 else 1)
        # no end: a run of notches is one undo step, closed after half a second of quiet
        self.set(self.value + e.delta // 30 * self.step * mul)
        return "break"

    def edit(self):
        """Type a value: Enter applies, Esc cancels."""
        if self.editor:
            return
        en = self.editor = tk.Entry(self.box.master, bg=FIELD, fg=FG, insertbackground=FG,
                                    relief="flat", font=("Consolas", 10), justify="right",
                                    highlightthickness=1, highlightcolor=ACCENT,
                                    highlightbackground=ACCENT)
        en.insert(0, re.sub(r"[^0-9.+-]", "", self.fmt.format(self.value)))
        en.select_range(0, "end")
        en.place(in_=self.box, x=0, y=0, relwidth=1, relheight=1)
        en.focus_set()

        def done(apply):
            if self.editor is None:
                return
            text, self.editor, SlideField.typing = en.get(), None, None
            en.destroy()
            if apply:
                try:
                    self.set(float(re.sub(r"[^0-9.+-]", "", text.replace(",", "."))), end=True)
                except ValueError:
                    pass
        en.bind("<Return>", lambda e: done(True))
        en.bind("<KP_Enter>", lambda e: done(True))
        en.bind("<Escape>", lambda e: done(False))
        en.bind("<FocusOut>", lambda e: done(True))
        SlideField.typing = done


class Swatch(tk.Canvas):
    """A colour button: click for a list of colours, or any other one."""
    icons = {}

    def __init__(self, parent, title, on_pick):
        super().__init__(parent, width=26, height=18, bg=PANEL, highlightthickness=0, cursor="hand2")
        self.title, self.on_pick, self.color = title, on_pick, "#FFFFFF"
        self.bind("<Button-1>", lambda e: self.choose())
        Tip(self, title)
        self.show(self.color)

    def show(self, color):
        self.color = color
        self.delete("all")
        self.create_rectangle(1, 1, 24, 16, fill=color, outline=MUTED)

    def choose(self):
        menu = tk.Menu(self, tearoff=0, bg=FIELD, fg=FG, activebackground=ACCENT,
                       activeforeground="white", bd=0, font=UI_FONT)
        for name, color in PALETTE.items():
            if color not in Swatch.icons:
                im = Image.new("RGB", (16, 16), color)
                ImageDraw.Draw(im).rectangle((0, 0, 15, 15), outline=MUTED)
                Swatch.icons[color] = ImageTk.PhotoImage(im)
            menu.add_command(label=f"  {name}", image=Swatch.icons[color], compound="left",
                             command=lambda c=color: self.on_pick(c))
        menu.add_separator()
        menu.add_command(label="Other colour…", command=self.other)
        menu.tk_popup(self.winfo_rootx(), self.winfo_rooty() + 20)

    def other(self):
        color = colorchooser.askcolor(self.color, title=self.title, parent=self.winfo_toplevel())[1]
        if color:
            self.on_pick(color.upper())


# ---------------------------------------------------------------- main window
class Tip:
    """Small hover tooltip."""

    def __init__(self, widget, text):
        self.w, self.text, self.win, self.job = widget, text, None, None
        widget.bind("<Enter>", lambda e: self.arm(), add="+")
        widget.bind("<Leave>", lambda e: self.hide(), add="+")
        widget.bind("<ButtonPress>", lambda e: self.hide(), add="+")

    def arm(self):
        self.hide()
        self.job = self.w.after(450, self.show)

    def show(self):
        self.job = None
        self.win = tk.Toplevel(self.w)
        self.win.wm_overrideredirect(True)
        self.win.attributes("-topmost", True)
        tk.Label(self.win, text=self.text, bg="#0b0b0e", fg=FG, font=SMALL_FONT, padx=7, pady=3,
                 highlightthickness=1, highlightbackground=BORDER).pack()
        self.win.update_idletasks()
        x, y = self.w.winfo_rootx(), self.w.winfo_rooty() + self.w.winfo_height() + 4
        if y + self.win.winfo_reqheight() > self.w.winfo_vrooty() + self.w.winfo_vrootheight():
            y = self.w.winfo_rooty() - self.win.winfo_reqheight() - 4
        # not past the window's right edge, where the screen may end
        top = self.w.winfo_toplevel()
        x = max(min(x, top.winfo_rootx() + top.winfo_width() - self.win.winfo_reqwidth()), top.winfo_rootx())
        self.win.geometry(f"+{x}+{y}")

    def hide(self):
        if self.job:
            self.w.after_cancel(self.job)
            self.job = None
        if self.win:
            self.win.destroy()
            self.win = None


def tc(t, step):
    m, s = divmod(t + 1e-6, 60)
    return f"{int(m)}:{s:04.1f}" if step < 1 else f"{int(m)}:{int(s):02d}"


class App:
    def __init__(self, root):
        self.root = root
        root.title("q-edit")
        if ICON_FILE.exists():
            try:
                root.iconbitmap(default=str(ICON_FILE))
            except tk.TclError:
                pass
        root.minsize(820, 600)
        apply_theme(root)

        self.q = queue.Queue()
        # timeline: clips sit on tracks. Higher video tracks cover lower ones, audio tracks mix.
        # clip = {"id", "kind" ("v"/"a"), "track", "path", "start", "inp", "dur", "link"}
        self.media = {}
        self.vtracks = [{"hidden": False}]
        self.atracks = [{"muted": False}]
        self.clips = []
        self.sel, self.sel_drawn = set(), set()
        self.next_id = 1
        self.undo_stack, self.redo_stack = [], []
        self.project_no = 0   # counts opened projects: captions being made belong to one of them
        self.vw = self.vh = 0
        self.pfps, self.fps_fixed = 30.0, False   # fixed = picked by hand, not from the first video
        self.cur = 0.0
        self.mark_in = self.mark_out = None
        self.pps, self.view_t, self.yoff = 40.0, 0.0, 0.0
        self.tdrag = self.hover = None
        self.drop = None   # files being dragged in from Explorer: {"key", "paths", "target"}
        self.tl_job = None   # pending draw_timeline_soon()
        self.clipboard = []   # copied clips, start relative to the earliest one
        self.nudged = None    # ((selection, undo steps), time) of the last nudge
        self.cut_preview = []
        self.rate = 1.0     # playback speed of the preview
        self.markers = []   # [time, name] on the ruler, in order
        self.thumbs, self.peaks, self.tiles = {}, {}, {}   # timeline filmstrips and waveforms
        self.crop = [0.0, 0.0, 0.0, 0.0]
        self.frame = self.frame_photo = self.photo_key = None
        self.req = self.still_token = 0
        self.after_id = self.tick_id = None
        # while scrubbing: one still at a time, and the newest playhead position right after it
        self.still_busy = self.still_again = False
        self.trim_t = None    # the frame shown while a clip's edge is dragged
        # live inspector preview: source frames decoded once, then edited in memory
        self.src_cache, self.src_pending = {}, set()
        self.live_job = self.live_wanted = self.replay_job = self.vol_job = None
        self.drag = None
        self.s, self.ox, self.oy, self.dw, self.dh = 1.0, 0, 0, 1, 1
        self.player = None
        self.resume = False
        self.export_proc = None
        self.export_out = self.export_part = None   # the target, and the file being written
        self.export_done = None   # share of a running export that is finished
        self.cancelled = False
        self.codecs, self.opus_enc = [c for c in CODECS if c[1] == "libx264"], "libopus"
        self.settings = load_settings()
        self.exp_settings = self.settings.get("export", {})
        self.last_dir = None
        self.project_path = None     # the .qedit file, None while untitled
        self.saved_key = None        # project state at the last save / open (for "unsaved")
        self.title_tick = 0
        self.recovery = RECOVERY_DIR / f"{os.getpid()}-{int(time.time())}{PROJECT_EXT}"
        self.recovery_lock = None    # held while this window lives, once there is something to save
        self.recovery_key = None     # what the recovery file holds
        self.recovery_at = time.monotonic()
        root.report_callback_exception = self.on_error

        self.build_ui()
        self.open_window()
        self.saved_key = self.state_key()
        self.update_title()
        dark_titlebar(root)
        root.protocol("WM_DELETE_WINDOW", self.on_close)
        self.root.after(50, self.poll)
        threading.Thread(target=lambda: self.q.put(("encoders", *detect_encoders())),
                         daemon=True).start()

    # ---------- UI ----------
    def btn(self, parent, text, cmd, style="TButton", tip=None, **kw):
        b = ttk.Button(parent, text=text, command=cmd, style=style, takefocus=False, **kw)
        if tip:
            Tip(b, tip)
        return b

    def tool(self, parent, icon, cmd, tip, pad=0):
        b = self.btn(parent, ICON[icon], cmd, style="Tool.TButton", tip=tip)
        b.pack(side="left", padx=(pad, 0))
        return b

    def tool_text(self, parent, icon, text, cmd, tip):
        """Toolbar button with an icon and a label."""
        pic = icon_picture(self.root, icon)
        b = self.btn(parent, text, cmd, style="Label.ToolText.TButton", tip=tip)
        b.pack(side="left")
        if pic:
            b.picture = pic   # Tk doesn't keep it
            b.config(image=pic, compound="left")
            b.config(text=" " + text)
        return b, bool(pic)

    def fit_toolbar(self, tb, width):
        """Leaves things out when the toolbar would not fit in the window: first the labels, then
        In / Out / Clear, which have keys too, then the volume."""
        if width == self.tb_width:
            return
        self.tb_width = width
        for labels, marks, volume in ((True, True, True), (False, True, True), (False, False, True),
                                      (False, False, False)):
            for b, icon in self.labelled:
                if icon:
                    b.config(compound="left" if labels else "image")
            if marks and not self.marks_box.winfo_manager():
                self.marks_box.pack(side="left", after=self.redo_btn)
            elif not marks:
                self.marks_box.pack_forget()
            if volume and not self.vol_cv.winfo_manager():
                self.vol_cv.pack(side="right", padx=(0, 4), after=self.right_sep)
            elif not volume:
                self.vol_cv.pack_forget()
            if sum(w.winfo_reqwidth() + 5 for w in tb.winfo_children() if w.winfo_manager()) <= width:
                break

    def toggle(self, parent, var, text, tip, icons=None, command=None):
        """Flat button bound to a BooleanVar; highlighted while on. icons = (on, off) glyphs."""
        b = self.btn(parent, "", None, tip=tip)

        def show(*_):
            on = var.get()
            if icons:
                b.config(text=ICON[icons[0] if on else icons[1]],
                         style="ToolOn.TButton" if on else "Tool.TButton")
            else:
                b.config(text=text, style="ToolTextOn.TButton" if on else "ToolText.TButton")

        def flip():
            var.set(not var.get())
            if command:
                command()
        b.config(command=flip)
        var.trace_add("write", show)
        show()
        return b

    def sep(self, parent):
        ttk.Separator(parent, orient="vertical").pack(side="left", fill="y", padx=5, pady=3)

    def build_menu(self):
        bar = ttk.Frame(self.root, style="Bar.TFrame", padding=(4, 3, 10, 3))
        bar.pack(fill="x")

        def menu(label, items):
            mb = tk.Menubutton(bar, text=label, bg=BG, fg=FG, activebackground=HOVER,
                               activeforeground=FG, relief="flat", bd=0, padx=10, pady=3,
                               font=UI_FONT, highlightthickness=0)
            m = tk.Menu(mb, tearoff=0, bg=FIELD, fg=FG, activebackground=ACCENT,
                        activeforeground="white", bd=0, relief="flat", font=UI_FONT,
                        selectcolor=FG)
            for it in items:
                if it is None:
                    m.add_separator()
                elif it[0] == "check":
                    m.add_checkbutton(label=it[1], accelerator=it[2], variable=it[3],
                                      command=it[4] if len(it) > 4 else None)
                else:
                    m.add_command(label=it[0], accelerator=it[1], command=it[2])
            mb["menu"] = m
            mb.pack(side="left")
            return m

        file_menu = menu("File", [("New project…", "Ctrl+N", self.new_project),
                                  ("Open…", "Ctrl+O", self.open_any), None,
                                  ("Save", "Ctrl+S", self.save_project),
                                  ("Save as…", "Ctrl+Shift+S", lambda: self.save_project(True)),
                                  ("Save as template…", "", self.save_as_template), None,
                                  ("Import media…", "Ctrl+I", self.add_media),
                                  ("Find missing files…", "", self.find_missing),
                                  ("Project settings…", "", self.change_settings), None,
                                  ("Export…", "Ctrl+E", self.export),
                                  ("Save frame as picture…", "Ctrl+Shift+E", self.save_frame), None,
                                  ("Exit", "Alt+F4", self.on_close)])
        self.recent_menu = tk.Menu(file_menu, tearoff=0, bg=FIELD, fg=FG, activebackground=ACCENT,
                                   activeforeground="white", bd=0, relief="flat", font=UI_FONT,
                                   postcommand=self.fill_recent)
        file_menu.insert_cascade(2, label="Open recent", menu=self.recent_menu)
        menu("Edit", [("Undo", "Ctrl+Z", self.undo), ("Redo", "Ctrl+Y", self.redo), None,
                      ("Cut", "Ctrl+X", lambda: self.copy_sel(True)),
                      ("Copy", "Ctrl+C", self.copy_sel),
                      ("Paste at playhead", "Ctrl+V", self.paste),
                      ("Paste and make room", "Ctrl+Shift+V", lambda: self.paste(insert=True)),
                      ("Paste only the settings", "Ctrl+Alt+V", self.paste_settings),
                      ("Duplicate", "Ctrl+D", self.duplicate), None,
                      ("Delete", "Del", self.delete_sel),
                      ("Delete and close the gap", "Shift+Del", lambda: self.delete_sel(True)), None,
                      ("Select all", "Ctrl+A", lambda: self.select(c["id"] for c in self.clips)),
                      ("Select from playhead on", "Ctrl+Shift+A", self.select_after),
                      ("Deselect", "Esc", self.escape), None,
                      ("check", "Snapping", "N", self.snap),
                      ("check", "Closing a gap moves all tracks", "", self.ripple_all, self.save_ripple)])
        menu("Add", [("Media…", "Ctrl+I", self.add_media),
                     ("Text", "T", self.add_text),
                     ("Blur box", "B", self.add_blur),
                     ("Marker", "M", self.add_marker),
                     ("Your voice…", "R", lambda: VoiceDialog(self)), None,
                     ("Video track", "", lambda: self.add_track("v")),
                     ("Audio track", "", lambda: self.add_track("a"))])
        menu("Clip", [("Split at playhead", "Ctrl+B", self.split),
                      ("Trim start to playhead", "Q", lambda: self.trim_to_playhead("left")),
                      ("Trim end to playhead", "W", lambda: self.trim_to_playhead("right")),
                      ("Link / unlink", "", self.toggle_link), None,
                      ("Add / remove a transition", "Ctrl+T", self.add_transition),
                      ("Freeze frame", "Shift+F", self.freeze_frame), None,
                      ("Auto volume", "", self.auto_volume),
                      ("Cut out pauses…", "", self.cut_pauses), None,
                      ("Mark in", "I", self.set_start), ("Mark out", "O", self.set_end),
                      ("Clear marks", "", self.clear_marks),
                      ("Cut out the marked part", "Ctrl+Shift+X", self.cut_marked),
                      ("Keep only the marked part", "", lambda: self.cut_marked(True))])
        menu("Captions", [("Auto captions…", "", self.auto_captions),
                          ("Edit all captions…", "", self.edit_captions), None,
                          ("Import captions (.srt, .vtt)…", "", lambda: self.add_media(
                              filedialog.askopenfilenames(initialdir=self.last_dir, filetypes=[
                                  ("Captions", " ".join("*" + e for e in sorted(SUB_EXT)))]) or [])),
                          ("Export captions (.srt)…", "", self.export_subtitles), None,
                          ("Copy markers as chapters", "", self.copy_chapters)])
        self.view_menu = menu("View", [("Zoom in", "+", lambda: self.zoom(1.5)),
                                       ("Zoom out", "−", lambda: self.zoom(1 / 1.5)),
                                       ("Zoom to fit", "Shift+Z", self.zoom_fit),
                                       ("Zoom to the selection", "Z", self.zoom_sel), None,
                                       ("Fullscreen preview", "F11", self.toggle_full), None,
                                       ("check", "Loop playback", "", self.loop),
                                       ("check", "Mute preview", "", self.mute, self.restart_if_playing)])
        guides = tk.Menu(self.view_menu, tearoff=0, bg=FIELD, fg=FG, activebackground=ACCENT,
                         activeforeground="white", bd=0, relief="flat", font=UI_FONT, selectcolor=FG)
        for name in GUIDES:
            guides.add_radiobutton(label=name, value=name, variable=self.guides, command=self.pick_guides)
        self.view_menu.insert_cascade(6, label="Guides on the preview", menu=guides)
        menu("Help", [("Keyboard shortcuts", "F1", self.show_shortcuts), None,
                      ("About q-edit", "", lambda: AboutDialog(self))])

        self.export_btn = self.btn(bar, "Export", self.export, style="Small.Accent.TButton",
                                   tip="Export video  (Ctrl+E)")
        self.export_btn.pack(side="right")
        self.format_btn = self.btn(bar, "", self.change_settings, style="Quiet.TButton",
                                   tip="Resolution and frame rate of the project")
        self.format_btn.pack(side="right", padx=(0, 10))
        self.crop_btn = self.btn(bar, "Crop", self.toggle_crop, style="Quiet.TButton",
                                 tip="Crop the whole video, or give it another shape  (C)")
        self.crop_btn.pack(side="right", padx=(0, 2))
        bar.bind("<Configure>", lambda e: self.show_format())
        # shown while cropping
        self.crop_box = ttk.Frame(self.root, style="Panel.TFrame", padding=(12, 4))
        self.menu_bar = bar
        self.ratio = tk.StringVar(value="Free")
        self.ratio_was = "Free"
        self.ratio.trace_add("write", lambda *a: self.root.after_idle(
            lambda: setattr(self, "ratio_was", self.ratio.get())))
        ttk.Label(self.crop_box, text="Shape", style="PanelMuted.TLabel").pack(side="left")
        cb = ttk.Combobox(self.crop_box, textvariable=self.ratio, values=list(RATIOS), width=5,
                          state="readonly", takefocus=False, style="Small.TCombobox")
        cb.pack(side="left", padx=(6, 12))
        cb.bind("<<ComboboxSelected>>", lambda e: self.pick_ratio())
        ttk.Label(self.crop_box, text="Output size", style="PanelMuted.TLabel").pack(side="left")
        self.outsize = tk.StringVar()
        self.outsize.trace_add("write", lambda *a: self.on_outsize())
        out_entry = ttk.Entry(self.crop_box, textvariable=self.outsize, width=10, style="Small.TEntry")
        out_entry.pack(side="left", padx=(6, 10))
        out_entry.bind("<Return>", lambda e: self.root.focus_set())
        out_entry.bind("<FocusIn>", lambda e: setattr(self, "size_before", self.snapshot()))
        out_entry.bind("<FocusOut>", lambda e: self.size_before and self.add_undo(self.size_before))
        self.size_before = None
        Tip(out_entry, "For example 1080x1920. Empty = as big as the crop box")
        self.btn(self.crop_box, "Whole frame", self.uncrop, style="Chip.TButton",
                 tip="Back to the whole picture").pack(side="left")
        self.btn(self.crop_box, "Done", self.toggle_crop, style="Small.Accent.TButton").pack(side="right")

    def cropped(self):
        """True when the export is not simply the whole project frame."""
        return bool(self.vw) and (tuple(round(v) for v in self.crop) != (0, 0, self.vw, self.vh)
                                  or self.output_dims() != (self.vw, self.vh))

    def toggle_crop(self):
        """C: the crop box can be moved and resized only while this is on, so it never gets in the
        way of the clips."""
        if not self.crop_on and not self.vw:
            return
        self.pause()
        self.crop_on = not self.crop_on
        if self.crop_on:
            self.crop_box.pack(fill="x", padx=6, pady=(0, 4), after=self.menu_bar)
            self.status.config(text="Drag the box or its corners   ·   C or Esc when you are done")
        else:
            self.root.focus_set()
            self.crop_box.pack_forget()
            self.status.config(text="")
        self.redraw()
        self.show_format()

    def uncrop(self):
        before = self.snapshot()
        self.root.focus_set()
        self.ratio.set("Free")
        self.outsize.set("")
        self.crop = [0, 0, self.vw, self.vh]
        self.redraw()
        self.show_format()
        self.add_undo(before)

    def show_format(self):
        """Project resolution and crop, on their buttons in the menu bar."""
        text = f"{self.vw} x {self.vh}   ·   {round(self.pfps, 2):g} fps" if self.vw else ""
        if self.menu_bar.winfo_width() < 900 * self.root.winfo_fpixels("1i") / 96:
            text = ""   # too narrow; it can be changed in the File menu
        if text != self.format_btn.cget("text"):
            self.format_btn.config(text=text)
        w, h = self.output_dims() if self.vw else (0, 0)
        text = f"Crop  {w} x {h}" if self.cropped() else "Crop"
        style = "QuietOn.TButton" if self.crop_on or self.cropped() else "Quiet.TButton"
        if (text, style) != (self.crop_btn.cget("text"), str(self.crop_btn.cget("style"))):
            self.crop_btn.config(text=text, style=style)

    def pick_guides(self):
        self.settings["guides"] = self.guides.get()
        save_settings(self.settings)
        self.redraw()

    def draw_guides(self):
        """Lines over the part that is exported; only in the preview."""
        if self.guides.get() == GUIDES[0] or self.full and self.player:
            return
        x, y, w, h = self.crop
        if self.guides.get() == "Thirds":
            lines = [(x + w * k, y, x + w * k, y + h) for k in (1 / 3, 2 / 3)] + \
                    [(x, y + h * k, x + w, y + h * k) for k in (1 / 3, 2 / 3)]
        else:
            # tall: TikTok, Shorts and Reels put their name, text and buttons around this
            l, t, r, b = (0.06, 0.08, 0.13, 0.20) if h > w * 1.4 else (0.05, 0.05, 0.05, 0.05)
            x0, y0, x1, y1 = x + w * l, y + h * t, x + w * (1 - r), y + h * (1 - b)
            lines = [(x0, y0, x1, y0), (x1, y0, x1, y1), (x1, y1, x0, y1), (x0, y1, x0, y0)]
        for a, b, c, d in lines:
            ends = *self.to_cv(a, b), *self.to_cv(c, d)
            self.cv.create_line(*ends, fill="#000000", tags="guide")
            self.cv.create_line(*ends, fill="#ffd24a", dash=(5, 4), tags="guide")

    def toggle_full(self):
        """F11: only the preview, on the whole screen. Esc or F11 again brings the rest back."""
        root = self.root
        if self.full:
            state, self.full = self.full, None
            root.attributes("-fullscreen", False)
            self.menu_bar.pack(fill="x", before=self.paned)
            if self.crop_on:
                self.crop_box.pack(fill="x", padx=6, pady=(0, 4), after=self.menu_bar)
            self.status_bar.pack(side="bottom", fill="x", padx=6, pady=(4, 6), before=self.paned)
            self.paned.paneconfigure(self.tl_panel, hide=False)
            self.hpane.paneconfigure(self.insp_panel, hide=False)

            def back():
                if not self.full:
                    self.paned.sash_place(0, 0, state["split"])
                    self.hpane.sash_place(0, state["side"], 0)
            root.update_idletasks()
            root.after(60, back)
        elif self.vw:
            SlideField.finish()
            self.full = {"split": self.paned.sash_coord(0)[1], "side": self.hpane.sash_coord(0)[0]}
            root.focus_set()
            for w in (self.menu_bar, self.crop_box, self.status_bar):
                w.pack_forget()
            self.paned.paneconfigure(self.tl_panel, hide=True)
            self.hpane.paneconfigure(self.insp_panel, hide=True)
            root.attributes("-fullscreen", True)
            note = tk.Label(self.cv, text="Space or a click plays   ·   Esc goes back", bg="#0b0b0e", fg=FG,
                            font=UI_FONT, padx=14, pady=7)
            note.place(relx=0.5, y=24, anchor="n")
            root.after(2600, note.destroy)
        self.redraw()
        self.schedule_frame(200)

    def escape(self):
        if self.full:
            self.toggle_full()
        elif self.crop_on:
            self.toggle_crop()
        else:
            self.select(set())

    def save_ripple(self):
        self.settings["ripple_all"] = self.ripple_all.get()
        save_settings(self.settings)

    def show_shortcuts(self):
        ShortcutsDialog(self)

    def build_ui(self):
        self.guides = tk.StringVar(value=self.settings.get("guides", ""))
        if self.guides.get() not in GUIDES:
            self.guides.set(GUIDES[0])
        self.full = None       # while the preview fills the screen: how the panels stood
        self.crop_on = False   # cropping: the box in the preview can be dragged
        self.snap = tk.BooleanVar(value=True)
        self.loop = tk.BooleanVar(value=True)
        self.mute = tk.BooleanVar(value=False)
        self.ripple_all = tk.BooleanVar(value=self.settings.get("ripple_all", False))
        self.build_menu()

        # status bar at the very bottom: export progress
        st = ttk.Frame(self.root, style="Panel.TFrame", padding=(10, 4))
        st.pack(side="bottom", fill="x", padx=6, pady=(4, 6))
        self.status_bar = st
        self.prog = ttk.Progressbar(st, length=160, maximum=100)
        self.prog_shown = False
        self.cap_btn = self.btn(st, "Cancel captions", self.cancel_captions,
                                style="Chip.TButton")   # shown while captions are made
        self.status = ttk.Label(st, text=DETECTING, style="PanelMuted.TLabel")
        self.status.pack(side="left", padx=(2, 10))
        self.cap_proc = None   # None = idle, False = starting, a Popen while whisper runs
        self.cap_cancel = False
        self.done_box = ttk.Frame(st, style="Panel.TFrame")   # after an export
        for text, cmd in (("Play it", lambda: open_file(self.export_out)),
                          ("Show in folder", lambda: show_file(self.export_out))):
            self.btn(self.done_box, text, cmd, style="Chip.TButton").pack(side="left", padx=(0, 6))
        self.cap_found, self.cap_project = [], 0
        self.cap_gpu = None    # False once the GPU failed this session (then only the CPU)
        # preview above, timeline below; drag the bar between them to resize
        self.paned = tk.PanedWindow(self.root, orient="vertical", bg=BG, bd=0, sashwidth=6,
                                    sashrelief="flat", sashcursor="sb_v_double_arrow",
                                    opaqueresize=True)
        self.paned.pack(fill="both", expand=True, padx=6)
        # top: preview with the inspector on its right (drag the bar to resize)
        self.hpane = tk.PanedWindow(self.paned, orient="horizontal", bg=BG, bd=0, sashwidth=6,
                                    sashrelief="flat", sashcursor="sb_h_double_arrow",
                                    opaqueresize=True)
        self.paned.add(self.hpane, minsize=120, stretch="always")
        self.cv = tk.Canvas(self.hpane, bg=CANVAS_BG, highlightthickness=0)
        self.hpane.add(self.cv, minsize=200, stretch="always")
        self.build_inspector()
        self.cv.bind("<Configure>", lambda e: (self.redraw(), self.schedule_frame(200)))
        self.cv.bind("<ButtonPress-1>", self.on_press)
        self.cv.bind("<B1-Motion>", self.on_drag)
        self.cv.bind("<ButtonRelease-1>", self.on_release)
        self.cv.bind("<Motion>", self.on_hover)
        self.empty_hover = False
        self.cv.bind("<Leave>", lambda e: self.empty_hover and (
            setattr(self, "empty_hover", False), self.redraw()))

        panel = ttk.Frame(self.paned, style="Panel.TFrame", padding=(6, 4, 6, 6))
        self.paned.add(panel, minsize=170, stretch="never")
        self.tl_panel, self.placed = panel, False
        self.paned.bind("<Configure>", self.place_panes)

        # one toolbar row: transport, edit tools, track tools, view toggles
        tb = ttk.Frame(panel, style="Panel.TFrame")
        tb.pack(fill="x", pady=(0, 4))
        self.tool(tb, "prev", lambda: self.seek(self.render_range()[0]), "Go to in  (Home)")
        self.play_btn = self.btn(tb, ICON["play"], self.toggle_play, style="PlayTool.TButton",
                                 tip="Play / pause  (Space)")
        self.play_btn.pack(side="left", padx=3)
        self.tool(tb, "next", lambda: self.seek(self.render_range()[1]), "Go to out  (End)")
        self.time_lbl = ttk.Label(tb, text="0:00.00 / 0:00.00", style="Time.TLabel")
        self.time_lbl.pack(side="left", padx=(10, 4))
        self.time_lbl.config(cursor="hand2")
        self.time_lbl.bind("<Button-1>", lambda e: self.type_time())
        Tip(self.time_lbl, "Click to type a time to go to  (G)")
        self.sep(tb)
        self.labelled = [   # (button, its label); only the icons when the window is narrow
            self.tool_text(tb, "add", "Import", self.add_media, "Import videos, pictures or sound  (Ctrl+I)"),
            self.tool_text(tb, "text", "Text", self.add_text, "Add text at the playhead  (T)"),
            self.tool_text(tb, "captions", "Captions", self.auto_captions,
                           "Turn speech into captions")]
        self.sep(tb)
        self.tool(tb, "cut", self.split, "Split at playhead  (Ctrl+B)")
        self.tool(tb, "delete", self.delete_sel, "Delete  (Del)")
        self.tool(tb, "ripple", lambda: self.delete_sel(True), "Delete and close the gap  (Shift+Del)")
        self.tool(tb, "link", self.toggle_link, "Link / unlink picture and sound")
        self.sep(tb)
        self.tool(tb, "undo", self.undo, "Undo  (Ctrl+Z)")
        self.redo_btn = self.tool(tb, "redo", self.redo, "Redo  (Ctrl+Y)")
        self.marks_box = ttk.Frame(tb, style="Panel.TFrame")
        self.marks_box.pack(side="left")
        self.sep(self.marks_box)
        for text, cmd, tip in (("In", self.set_start, "Mark in: export and loop from here  (I)"),
                               ("Out", self.set_end, "Mark out: export and loop to here  (O)"),
                               ("Clear", self.clear_marks, "Clear the in and out marks")):
            self.btn(self.marks_box, text, cmd, style="ToolText.TButton", tip=tip).pack(
                side="left", padx=(0, 2))
        self.tb_width = 0
        tb.bind("<Configure>", lambda e: self.fit_toolbar(tb, e.width))

        for w in (self.btn(tb, ICON["fit"], self.zoom_fit, style="Tool.TButton",
                           tip="Zoom to fit  (Shift+Z)"),
                  self.btn(tb, ICON["zin"], lambda: self.zoom(1.5), style="Tool.TButton",
                           tip="Zoom in  (+)"),
                  self.btn(tb, ICON["zout"], lambda: self.zoom(1 / 1.5), style="Tool.TButton",
                           tip="Zoom out  (−)")):
            w.pack(side="right")
        self.right_sep = ttk.Separator(tb, orient="vertical")
        self.right_sep.pack(side="right", fill="y", padx=8, pady=3)
        self.pvol = tk.DoubleVar(value=self.settings.get("preview_volume", 100))
        self.vol_cv = tk.Canvas(tb, width=64, height=24, bg=PANEL, highlightthickness=0,
                                cursor="hand2")
        self.vol_cv.pack(side="right", padx=(0, 4))
        for ev in ("<ButtonPress-1>", "<B1-Motion>"):
            self.vol_cv.bind(ev, lambda e: self.set_pvol(100 * (e.x - 7) / 50))
        on_wheel(self.vol_cv, lambda e: self.set_pvol(self.pvol.get() + e.delta // 24), 24)
        self.draw_pvol()
        Tip(self.vol_cv, "Playback volume (preview only, not the export)")
        for w in (self.toggle(tb, self.mute, None, "Mute preview sound", ("mute", "vol"),
                              self.restart_if_playing),
                  self.toggle(tb, self.loop, None, "Loop playback (in / out range)", ("loop", "loop")),
                  self.toggle(tb, self.snap, "Snap", "Snap clips to edges and playhead  (N)")):
            w.pack(side="right", padx=(2, 0))
        self.range_lbl = ttk.Label(tb, text="", style="PanelMuted.TLabel", font=SMALL_FONT)
        self.range_lbl.pack(side="right", padx=(0, 8))

        self.hs = ttk.Scrollbar(panel, orient="horizontal", command=self.on_hscroll,
                                style="Panel.Horizontal.TScrollbar")
        self.hs.pack(side="bottom", fill="x", pady=(2, 0))
        self.vs = ttk.Scrollbar(panel, orient="vertical", command=self.on_vscroll,
                                style="Panel.Vertical.TScrollbar")
        self.vs.pack(side="right", fill="y", padx=(2, 0))
        self.tl = tk.Canvas(panel, height=self.rows()[-1][3] + 40, bg=LANE, highlightthickness=0)
        self.tl.pack(fill="both", expand=True)
        self.tl.bind("<Configure>", lambda e: self.draw_timeline())
        self.tl.bind("<ButtonPress-1>", self.on_tl_press)
        self.tl.bind("<B1-Motion>", self.on_tl_drag)
        self.tl.bind("<ButtonRelease-1>", self.on_tl_release)
        self.tl.bind("<Double-Button-1>", self.on_tl_double)
        self.tl.bind("<ButtonPress-3>", self.on_tl_right)
        self.tl.bind("<Motion>", self.on_tl_hover)
        self.tl.bind("<Leave>", lambda e: self.set_hover(None))
        on_wheel(self.tl, self.on_tl_wheel, 6, self.on_tl_sideways)

        self.keys = {k: fn for _, rows in self.shortcuts() for names, _, fn in rows if fn
                     for k in names.split(" / ")}
        self.keys_typing = {self.keys[k] for k in ("Ctrl+N", "Ctrl+O", "Ctrl+S", "Ctrl+Shift+S",
                                                   "Ctrl+I", "Ctrl+E", "F1")}
        self.root.bind("<KeyPress>", self.on_key)
        for k in "oein":   # Tk's own Emacs-like keys would run too (Ctrl+O adds a line, ...)
            self.root.unbind_class("Text", f"<Control-{k}>")
        # the wheel scrolls the panel; it must not change a list it happens to pass over
        for ev in ["<MouseWheel>"] + ["<TouchpadScroll>"] * (tk.TkVersion >= 9):
            self.root.unbind_class("TCombobox", ev)
        self.root.bind_class("TCombobox", "<<ComboboxSelected>>", self.on_picked)
        self.update_range()
        self.setup_dnd()

    def open_window(self):
        """Size and place of the window: as it was left, when that is still on a screen."""
        root, sw, sh = self.root, self.root.winfo_screenwidth(), self.root.winfo_screenheight()
        w, h = min(1500, int(sw * 0.86)), min(1000, int(sh * 0.86))
        x, y = (sw - w) // 2, (sh - h) // 3
        saved = self.settings.get("window")
        saved = saved if isinstance(saved, dict) else {}
        try:
            w1, h1, x1, y1 = (int(v) for v in saved["place"])
            get = ctypes.windll.user32.GetSystemMetrics   # all screens together
            left, top, wide, high = (get(n) for n in (76, 77, 78, 79))
            if w1 >= 820 and h1 >= 600 and left - 50 <= x1 <= left + wide - 200 and \
                    top - 20 <= y1 <= top + high - 200:
                w, h, x, y = min(w1, wide), min(h1, high), x1, y1
        except (KeyError, TypeError, ValueError, AttributeError):
            pass
        root.geometry(f"{w}x{h}+{x}+{y}")
        if saved.get("maximized"):
            root.state("zoomed")

    def place_panes(self, e=None):
        """Once the window has its size: the preview gets most of it, or what the user gave it."""
        if self.placed or self.paned.winfo_height() < 300 or not self.root.winfo_ismapped():
            return
        if abs(self.hpane.winfo_width() - self.paned.winfo_width()) > 4:   # not laid out yet
            self.root.after(20, self.place_panes)
            return
        self.placed = True
        saved = self.settings.get("window")
        saved = saved if isinstance(saved, dict) else {}
        h, w = self.paned.winfo_height(), self.paned.winfo_width()

        def share(key, usual, low, high):
            v = saved.get(key)
            return min(max(v if isinstance(v, (int, float)) else usual, low), high)

        def place():
            self.paned.sash_place(0, 0, round(h * share("split", 0.6, 0.2, 0.85)))
            self.hpane.sash_place(0, round(w * share("side", 1 - 390 / max(w, 1), 0.3, 0.85)), 0)
        self.root.after_idle(place)

    def keep_window(self):
        """Remembers the window for next time (called when it closes)."""
        root = self.root
        big = root.state() == "zoomed"
        old = self.settings.get("window")
        now = {"maximized": big, "place": [root.winfo_width(), root.winfo_height(), root.winfo_x(),
                                           root.winfo_y()]}
        if big or root.state() == "iconic":
            now["place"] = (old if isinstance(old, dict) else {}).get("place")
        if self.placed:
            now["split"] = round(self.paned.sash_coord(0)[1] / max(self.paned.winfo_height(), 1), 3)
            now["side"] = round(self.hpane.sash_coord(0)[0] / max(self.hpane.winfo_width(), 1), 3)
        self.settings["window"] = now
        save_settings(self.settings)

    def shortcuts(self):
        """[(group, [(keys, what they do, function)])]: the key bindings and the help window. Keys
        are written like "Ctrl+Shift+S", several for one action with " / " between them;
        function None = a mouse gesture, only listed."""
        return [
            ("Playback", [
                ("Space", "Play / pause", self.toggle_play),
                ("L / J", "Play; faster / slower", None),
                ("L", "", lambda: self.faster(1)), ("J", "", lambda: self.faster(-1)),
                ("K", "Stop playing", self.pause),
                (", / .", "Back / forward one frame", None),
                (",", "", lambda: self.step_frames(-1)), (".", "", lambda: self.step_frames(1)),
                ("Left / Right", "Back / forward 1 s   (Shift: 5 s)", None),
                ("Left", "", lambda: self.step(-1)), ("Right", "", lambda: self.step(1)),
                ("Shift+Left", "", lambda: self.step(-5)), ("Shift+Right", "", lambda: self.step(5)),
                ("Up / Down", "Previous / next cut", None),
                ("Up", "", lambda: self.goto_cut(-1)), ("Down", "", lambda: self.goto_cut(1)),
                ("Home", "Go to the in mark or the start", lambda: self.seek(self.render_range()[0])),
                ("End", "Go to the out mark or the end", lambda: self.seek(self.render_range()[1])),
                ("I", "Mark in: export and loop from here", self.set_start),
                ("O", "Mark out: export and loop to here", self.set_end),
                ("G", "Type a time to go to", self.type_time)]),
            ("Editing", [
                ("Ctrl+B", "Split at the playhead", self.split),
                ("Q", "Cut away the clip's start up to the playhead", lambda: self.trim_to_playhead("left")),
                ("W", "Cut away the clip's end from the playhead on", lambda: self.trim_to_playhead("right")),
                ("Del / Backspace", "Delete the selected clips", self.delete_sel),
                ("Shift+Del / Shift+Backspace", "Ripple delete: also closes the gap",
                 lambda: self.delete_sel(True)),
                ("Alt+Left / Alt+Right", "Nudge clips one frame   (with Shift: 10)", None),
                ("Alt+Left", "", lambda: self.nudge(-1)), ("Alt+Right", "", lambda: self.nudge(1)),
                ("Alt+Shift+Left", "", lambda: self.nudge(-10)),
                ("Alt+Shift+Right", "", lambda: self.nudge(10)),
                ("T", "Add text at the playhead", self.add_text),
                ("B", "Add a blur box: hides a face or a name", self.add_blur),
                ("R", "Record your voice while the video plays", lambda: VoiceDialog(self)),
                ("Ctrl+D", "Duplicate the selected clips", self.duplicate),
                ("Ctrl+C", "Copy", self.copy_sel),
                ("Ctrl+X", "Cut", lambda: self.copy_sel(True)),
                ("Ctrl+V", "Paste at the playhead", self.paste),
                ("Ctrl+T", "Add or remove a transition at the cut", self.add_transition),
                ("Ctrl+Shift+V", "Paste and make room for it", lambda: self.paste(insert=True)),
                ("Ctrl+Alt+V", "Paste only the settings of the copied clip", self.paste_settings),
                ("Shift+F", "Freeze frame: the picture stands still for 2 s", self.freeze_frame),
                ("Ctrl+drag an edge", "Trim, and what comes after follows", None),
                ("Ctrl+Shift+X", "Cut out everything between the in and out marks", self.cut_marked),
                ("Ctrl+Z", "Undo", self.undo),
                ("Ctrl+Y / Ctrl+Shift+Z", "Redo", self.redo)]),
            ("Selecting", [
                ("Click", "Select a clip and what it is linked to   (Alt: only it)", None),
                ("Shift+click", "Add to the selection", None),
                ("Shift+drag", "On empty timeline: a box around clips", None),
                ("Ctrl+A", "Select everything", lambda: self.select(c["id"] for c in self.clips)),
                ("Ctrl+Shift+A", "Select everything from the playhead on", self.select_after),
                ("C", "Crop the whole video, or stop cropping", self.toggle_crop),
                ("Esc", "Deselect; stop cropping", self.escape)]),
            ("Timeline", [
                ("+ / -", "Zoom in / out", None),
                ("+", "", lambda: self.zoom(1.5)), ("-", "", lambda: self.zoom(1 / 1.5)),
                ("Ctrl+wheel", "Zoom at the mouse", None),
                ("Wheel", "Scroll   (Shift: up and down through the tracks)", None),
                ("Shift+Z", "Zoom to fit", self.zoom_fit),
                ("Z", "Zoom to the selected clips", self.zoom_sel),
                ("M", "Set a marker; on a marker: name it", self.add_marker),
                ("F11", "Preview on the whole screen", self.toggle_full),
                ("N", "Snapping on / off", lambda: self.snap.set(not self.snap.get()))]),
            ("Project", [
                ("Ctrl+N", "New project", self.new_project),
                ("Ctrl+O", "Open a project or a video", self.open_any),
                ("Ctrl+S", "Save", self.save_project),
                ("Ctrl+Shift+S", "Save as", lambda: self.save_project(True)),
                ("Ctrl+I", "Import media", self.add_media),
                ("Ctrl+E", "Export", self.export_key),
                ("Ctrl+Shift+E", "Save the frame at the playhead as a picture", self.save_frame),
                ("F1", "This list", self.show_shortcuts)]),
        ]

    def on_picked(self, e):
        """After a pick from a list the keyboard goes back to the timeline."""
        e.widget.selection_clear()
        if e.widget.winfo_toplevel() is self.root:
            self.root.focus_set()

    KEY_NAMES = {"space": "Space", "comma": ",", "period": ".", "plus": "+", "equal": "+",
                 "KP_Add": "+", "minus": "-", "KP_Subtract": "-", "Delete": "Del",
                 "BackSpace": "Backspace", "Escape": "Esc"}

    def on_key(self, e):
        """Window shortcuts, except while typing: in any text box (the Caption box is a tk.Text)
        keys like Backspace, the arrows and Space edit the text instead."""
        w = e.widget
        typing = isinstance(w, (tk.Entry, ttk.Entry, tk.Text, tk.Spinbox, ttk.Spinbox)) and not (
            isinstance(w, ttk.Combobox) and str(w.cget("state")) == "readonly")
        # the letter is compared without case and Shift is read from the key itself, so Caps Lock
        # doesn't turn Ctrl+Z into Ctrl+Shift+Z
        key = self.KEY_NAMES.get(e.keysym, e.keysym.upper() if len(e.keysym) == 1 else e.keysym)
        mods = ("Ctrl+" if e.state & 0x4 else "") + ("Alt+" if e.state & 0x20000 else "")
        fn = self.keys.get(mods + ("Shift+" if e.state & 0x1 else "") + key)
        if not fn and key in "+-,.":   # Shift is only how some keyboards type these
            fn = self.keys.get(mods + key)
        if not fn or typing and fn not in self.keys_typing:
            return None
        edit = self.drag or (self.tdrag if self.tdrag and self.tdrag["mode"] != "scrub" else None)
        if edit:   # in the middle of a mouse edit: Esc takes it back, other keys wait
            if key == "Esc" and "before" in edit:
                self.drag = self.tdrag = self.trim_t = None
                self.restore(edit["before"])
            return "break"
        fn()
        return "break"

    # ---------- coordinates ----------
    def layout(self):
        cw, ch = max(self.cv.winfo_width(), 1), max(self.cv.winfo_height(), 1)
        self.s = min(cw / self.vw, ch / self.vh)
        self.dw, self.dh = max(2, int(self.vw * self.s)), max(2, int(self.vh * self.s))
        self.ox, self.oy = (cw - self.dw) // 2, (ch - self.dh) // 2

    def to_cv(self, x, y):
        return self.ox + x * self.s, self.oy + y * self.s

    def to_src(self, x, y):
        return (x - self.ox) / self.s, (y - self.oy) / self.s

    # ---------- drawing ----------
    def redraw(self):
        cv = self.cv
        cv.delete("all")
        if self.vw:
            self.layout()
        if not self.clips:
            if self.vw:
                box = self.ox, self.oy, self.ox + self.dw, self.oy + self.dh
            else:
                box = 0, 0, cv.winfo_width(), cv.winfo_height()
            cv.create_rectangle(*box, fill="#000000", outline="")
            cx, cy = (box[0] + box[2]) / 2, (box[1] + box[3]) / 2
            w = min(max(box[2] - box[0], cv.winfo_width() * 0.6) - 24, 460) / 2
            over = "white" if self.empty_hover else FG
            cv.create_rectangle(cx - w, cy - 74, cx + w, cy + 74, dash=(6, 4), fill="#000000",
                                outline=ACCENT if self.empty_hover else BORDER)
            cv.create_text(cx, cy - 34, text=ICON["add"], fill=ACCENT, font=(ICON_FONT, 20))
            cv.create_text(cx, cy + 8, text="Drop videos, pictures or music here", fill=over,
                           font=("Segoe UI Semibold", 12), width=2 * w - 16, justify="center")
            cv.create_text(cx, cy + 40, text="or click to choose files", fill=MUTED, font=UI_FONT)
        elif self.frame is not None:
            key = (self.frame, self.dw, self.dh, self.crop_on, *(round(v) for v in self.crop))
            # compared by the picture itself: an id can be used again
            if self.photo_key is None or key[0] is not self.photo_key[0] or key[1:] != self.photo_key[1:]:
                img = self.frame
                if img.size != (self.dw, self.dh):
                    img = img.resize((self.dw, self.dh), Image.BILINEAR)
                x, y, w, h = (round(v * self.s) for v in self.crop)
                if w < self.dw - 1 or h < self.dh - 1:   # what is cropped away
                    dark = img.point([round(v * (0.35 if self.crop_on else 0.15)) for v in range(256)] * 3)
                    dark.paste(img.crop((x, y, x + w, y + h)), (x, y))
                    img = dark
                self.frame_photo = ImageTk.PhotoImage(img)
                self.photo_key = key
            cv.create_image(self.ox, self.oy, image=self.frame_photo, anchor="nw")

        x, y, w, h = self.crop
        x1, y1 = self.to_cv(x, y)
        x2, y2 = self.to_cv(x + w, y + h)

        self.draw_guides()
        tgt = None if self.crop_on or self.full else self.preview_target()
        if tgt:   # on-screen transform box of the selected clip (drag inside / corners)
            pts = self.clip_corners(tgt)
            cv.create_polygon(*[v for p in pts for v in p], outline="#ffffff", fill="", width=1,
                              dash=(6, 3))
            for hx, hy in pts:
                cv.create_rectangle(hx - 5, hy - 5, hx + 5, hy + 5, fill="#ffffff",
                                    outline="#000000")
            cx, cy = self.to_cv(*self.clip_geom(tgt)[:2])
            cv.create_line(cx - 7, cy, cx + 8, cy, fill="#ffffff")
            cv.create_line(cx, cy - 7, cx, cy + 8, fill="#ffffff")
        if not self.crop_on or self.full:
            return
        cv.create_rectangle(x1, y1, x2, y2, outline=ACCENT, width=2)
        for hx, hy in ((x1, y1), (x2, y1), (x1, y2), (x2, y2)):
            cv.create_rectangle(hx - HANDLE, hy - HANDLE, hx + HANDLE, hy + HANDLE,
                                fill=ACCENT, outline="white")
        ow, oh = self.output_dims()
        tag = f"{int(w) // 2 * 2} x {int(h) // 2 * 2}"
        if (ow, oh) != (int(w) // 2 * 2, int(h) // 2 * 2):
            tag += f"  →  {ow} x {oh}"
        t = cv.create_text(x1 + 10, y1 + 10, anchor="nw", fill="white", text=tag, font=UI_FONT)
        bx = cv.bbox(t)
        bg = cv.create_rectangle(bx[0] - 5, bx[1] - 3, bx[2] + 5, bx[3] + 3, fill="#000000",
                                 stipple="gray50", outline="")
        cv.tag_lower(bg, t)

    def update_time(self):
        self.time_lbl.config(text=f"{fmt_time(self.cur)} / {fmt_time(self.tl_end())}")

    def update_range(self):
        text = ""
        if self.clips and (self.mark_in is not None or self.mark_out is not None):
            rs, re = self.render_range()
            text = f"{fmt_time(rs)} – {fmt_time(re)}  ({fmt_time(re - rs)})"
        self.range_lbl.config(text=text)

    # ---------- timeline model ----------
    def new_id(self):
        self.next_id += 1
        return self.next_id

    def tracks(self, kind):
        return self.vtracks if kind == "v" else self.atracks

    def frame_t(self):
        """Time of the preview still: the playhead, kept just inside the last clip when it sits
        on its very end (past the end there is nothing, so the frame is black)."""
        if self.trim_t is not None:
            return self.trim_t
        end = self.tl_end()
        return min(self.cur, max(end - 0.05, 0.0)) if end - 0.05 <= self.cur <= end else self.cur

    def tl_end(self):
        return max((c["start"] + c["dur"] for c in self.clips), default=0.0)

    def render_range(self):
        end = self.tl_end()
        rs = self.mark_in if self.mark_in is not None and self.mark_in < end else 0.0
        re = self.mark_out if self.mark_out is not None and self.mark_out > rs else end
        return rs, min(re, end)

    def render_len(self):
        rs, re = self.render_range()
        return re - rs

    def track_off(self, kind, i):
        """Hidden, muted, or silent because another track plays solo."""
        tr = self.tracks(kind)[i]
        if kind == "v":
            return tr["hidden"]
        return tr["muted"] or not tr.get("solo") and any(t.get("solo") for t in self.atracks)

    def any_audio(self):
        rs, re = self.render_range()
        return any(c["kind"] == "a" and not self.track_off("a", c["track"])
                   and c["start"] < re and c["start"] + c["dur"] > rs for c in self.clips)

    def is_video(self, c):
        """A clip with moving pictures (not an image, a caption or sound)."""
        return c["kind"] == "v" and "caption" not in c and not self.media[c["path"]]["image"]

    def has_video(self):
        return any(self.is_video(c) for c in self.clips)

    def linked(self, c):
        """Ids of a clip and what it is linked to, without what is on locked tracks."""
        if not c["link"]:
            return {c["id"]}
        return {o["id"] for o in self.clips if o["link"] == c["link"]
                and (o is c or not self.locked(o["kind"], o["track"]))}

    def locked(self, kind, i):
        tracks = self.tracks(kind)
        return i < len(tracks) and bool(tracks[i].get("lock"))

    def refuse_locked(self, tracks):
        """True (and says so) when one of these tracks [(kind, index)] is locked."""
        for kind, i in tracks:
            if self.locked(kind, i):
                self.status.config(text=f"Track {kind.upper()}{i + 1} is locked   ·   right-click its "
                                        f"header to unlock it")
                return True
        return False

    def by_id(self, i):
        return next(c for c in self.clips if c["id"] == i)

    def snapshot(self):
        """Everything an edit can change, for undo."""
        self.insp_commit()    # typing or a slider still open: that was its own step, before this
        self.cut_links = {}   # one edit: old link -> link of the pieces cut off it (clear_range)
        return copy.deepcopy((self.clips, self.vtracks, self.atracks,
                              (self.vw, self.vh, self.crop, (self.pfps, self.fps_fixed),
                               self.ratio.get(), self.outsize.get(), self.markers)))

    def restore(self, snap):
        self.clips, self.vtracks, self.atracks, frame = copy.deepcopy(snap)
        if frame[:2] != (self.vw, self.vh):
            self.frame = None
        self.vw, self.vh, crop, (self.pfps, self.fps_fixed), ratio, outsize, self.markers = frame
        for var, value in ((self.ratio, ratio), (self.outsize, outsize)):
            if var.get() != value:
                var.set(value)   # re-shapes the crop, which is why that comes after
        self.crop = crop
        self.redraw()
        self.after_edit()

    def add_undo(self, before):
        """One undo step, unless nothing changed."""
        if before != self.snapshot():
            self.undo_stack.append(before)
            del self.undo_stack[:-100]
            self.redo_stack.clear()

    def commit(self, before):
        self.add_undo(before)
        self.after_edit()

    def undo(self):
        SlideField.finish()
        self.insp_commit()
        if self.undo_stack:
            self.pause()
            self.redo_stack.append(self.snapshot())
            self.restore(self.undo_stack.pop())

    def redo(self):
        SlideField.finish()
        self.insp_commit()
        if self.redo_stack:
            self.pause()
            self.undo_stack.append(self.snapshot())
            self.restore(self.redo_stack.pop())

    def after_edit(self):
        self.sel &= {c["id"] for c in self.clips}
        for c in self.clips:
            for k in ("fade_in", "fade_out"):
                if cp(c, k) > c["dur"]:
                    c[k] = c["dur"]
        self.cur = max(self.cur, 0.0)
        self.draw_timeline()
        self.update_range()
        self.update_time()
        if not self.clips:
            self.frame = None
            self.redraw()
        self.schedule_frame()

    def clear_range(self, kind, track, s, e, keep):
        """Overwrite: cut away whatever else sits on this track between s and e."""
        for c in list(self.clips):
            if c["kind"] != kind or c["track"] != track or c["id"] in keep:
                continue
            cs, ce = c["start"], c["start"] + c["dur"]
            if ce <= s + 1e-6 or cs >= e - 1e-6:
                continue
            if cs >= s - 1e-6 and ce <= e + 1e-6:
                self.clips.remove(c)
            elif cs < s and ce > e:   # the pieces right of the cut stay linked to each other
                link = self.cut_links.setdefault(c["link"], self.new_id()) if c["link"] else None
                right = dict(c, id=self.new_id(), start=e, inp=c["inp"] + (e - cs) * spd(c),
                             dur=ce - e, link=link)
                [right.pop(k, None) for k in ("fade_in", "trans", "trans_kind")]
                self.clips.append(right)
                c["dur"] = s - cs
                c.pop("fade_out", None)
            elif cs < s:
                c["dur"] = s - cs
            else:
                c["inp"] += (e - cs) * spd(c)
                c["dur"] = ce - e
                c["start"] = e

    # ---------- timeline editing ----------
    def add_track(self, kind):
        before = self.snapshot()
        self.tracks(kind).append({"hidden": False} if kind == "v" else {"muted": False})
        self.commit(before)

    def delete_track(self, kind, i):
        if len(self.tracks(kind)) < 2:
            return
        self.pause()
        before = self.snapshot()
        del self.tracks(kind)[i]
        self.clips = [c for c in self.clips if not (c["kind"] == kind and c["track"] == i)]
        for c in self.clips:
            if c["kind"] == kind and c["track"] > i:
                c["track"] -= 1
        self.commit(before)

    def add_transition(self, kind="Dissolve", seconds=0.5):
        """Edit > Transition: the selected clips (or the one that starts nearest to the playhead)
        come in over the clip before them. Again with the same kind takes it away; kind None too."""
        clips = [c for c in self.clips if c["kind"] == "v" and "caption" not in c]
        if not any(c["id"] in self.sel for c in clips):
            clips = sorted((c for c in clips if self.before_it(c)),
                           key=lambda c: abs(c["start"] - self.cur))[:1]
        else:
            clips = [c for c in clips if c["id"] in self.sel]
        clips = [c for c in clips if self.before_it(c) or c.get("trans")]
        if not clips:
            self.status.config(text="A transition goes between two clips that touch: click the second "
                                    "one first")
            return
        self.pause()
        before = self.snapshot()
        if all(c.get("trans") and cp(c, "trans_kind") == kind for c in clips):
            kind = None
        for i in {i for c in clips for i in self.linked(c)}:
            c = self.by_id(i)
            self.set_prop(c, "trans", min(c.get("trans") or seconds, c["dur"]) if kind else 0.0)
            self.set_prop(c, "trans_kind", kind or "Dissolve")
        self.commit(before)
        self.refresh_inspector(force=True)
        n = len(clips)
        if kind:
            self.status.config(text=f"{n} transition{'' if n == 1 else 's'} added   ·   its length is in "
                                    f"the inspector under Fade")

    def split(self):
        t = self.cur
        hit = [c for c in self.clips if c["start"] + 0.01 < t < c["start"] + c["dur"] - 0.01
               and not self.locked(c["kind"], c["track"])]
        targets = [c for c in hit if c["id"] in self.sel] or hit
        if not targets:
            return
        self.pause()
        before = self.snapshot()
        self.cut_at(t, targets)
        self.commit(before)

    def cut_at(self, t, targets):
        """Cuts these clips in two at t; the right pieces stay linked to each other."""
        newlink = {}
        for c in targets:
            k = t - c["start"]
            link = newlink.setdefault(c["link"], self.new_id()) if c["link"] else None
            right = dict(c, id=self.new_id(), start=t, inp=c["inp"] + k * spd(c),
                         dur=c["dur"] - k, link=link)
            # each fade stays at its own end; none at the cut
            [right.pop(k, None) for k in ("fade_in", "trans", "trans_kind")]
            self.clips.append(right)
            c["dur"] = k
            c.pop("fade_out", None)

    def open_gap(self, t, d, tracks):
        """The opposite of close_gaps(): makes d seconds of room at t on these tracks [(kind, index)].
        A clip that goes on past t is cut there, with what it is linked to."""
        tracks = set(tracks)
        across = [c for c in self.clips if c["start"] + 1e-3 < t < c["start"] + c["dur"] - 1e-3]
        hit = {i for c in across if (c["kind"], c["track"]) in tracks for i in self.linked(c)}
        self.cut_at(t, [c for c in across if c["id"] in hit])
        tracks |= {(c["kind"], c["track"]) for c in self.clips if c["id"] in hit}
        moved = self.shift_clips({c["id"]: -d for c in self.clips if c["start"] >= t - 1e-3
                                  and (c["kind"], c["track"]) in tracks})
        others = {}
        for c in self.clips:
            others.setdefault((c["kind"], c["track"]), []).append(c)
        for track, clips in others.items():
            if track not in tracks and not self.locked(*track) and (
                    self.ripple_all.get() or all("caption" in c for c in clips)):
                for c in clips:
                    if c["start"] >= t - 1e-3 and c["id"] not in moved:
                        c["start"] += d
        if self.ripple_all.get() or any(k == "v" for k, _ in tracks):
            for m in self.markers:
                m[0] += d if m[0] >= t - 1e-3 else 0.0

    def freeze_frame(self, seconds=2.0):
        """Clip > Freeze frame: the picture at the playhead stands still for a while."""
        c = next((c for c in self.under_playhead() if self.is_video(c) and not self.offline(c)), None)
        if not c:
            self.status.config(text="Put the playhead inside a video first")
            return
        self.pause()
        self.status.config(text="Saving the frame…")
        self.root.update_idletasks()
        t = self.on_frame(self.cur)
        at = c["inp"] + (t - c["start"]) * spd(c)
        name = f"{Path(c['path']).stem[:60]} {fmt_time(at).replace(':', '.')}"
        key = hashlib.md5(f"{c['path']}|{at:.3f}".encode("utf-8")).hexdigest()[:8]
        path = USER_DIR / "frames" / f"{name} {key}.png"
        if not path.exists():
            path.parent.mkdir(parents=True, exist_ok=True)
            m = self.media[c["path"]]
            to_rgb = HDR_TO_SDR if m.get("hdr") else f"scale=in_color_matrix={m.get('matrix', 'auto')}"
            subprocess.run(["ffmpeg", "-v", "error", "-ss", f"{at:.3f}", "-i", c["path"], "-frames:v",
                            "1", "-vf", f"{to_rgb},format=rgb24", "-update", "1", str(path)],
                           capture_output=True, creationflags=NOWIN)
        if not self.load_media(str(path)):
            messagebox.showerror("Freeze frame", "The frame at the playhead could not be read.")
            return
        before = self.snapshot()
        self.open_gap(t, seconds, [(c["kind"], c["track"])])
        still = {k: v for k, v in copy.deepcopy(c).items() if k in CLIP_DEFAULTS and k not in (
            "speed", "keep_pitch", "fade_in", "fade_out", "slow_zoom", "trans", "trans_kind")}
        still.update(id=self.new_id(), kind="v", track=c["track"], path=str(path), start=t, inp=0.0,
                     dur=seconds, link=None)
        self.clips.append(still)
        self.sel, self.insp_focus = {still["id"]}, still["id"]
        self.commit(before)
        self.status.config(text=f"The picture stands still for {seconds:.0f} s   ·   drag its end for "
                                f"more or less")

    def cut_out(self, spans, tracks):
        """Takes these times [(from, to)] out of the tracks [(kind, index)] and closes the gaps."""
        for s, e in sorted(spans, reverse=True):
            self.cut_links = {}
            for kind, i in tracks:
                self.clear_range(kind, i, s, e, ())
        self.close_gaps([({"kind": k, "track": i}, s, e) for s, e in spans for k, i in tracks])

    def all_tracks(self):
        return [(k, i) for k in "va" for i in range(len(self.tracks(k))) if not self.locked(k, i)]

    def cut_marked(self, keep=False):
        """Clip > Cut out the marked part: everything between the in and out marks goes, on all
        tracks; with keep, everything else does."""
        s, e = self.render_range()
        end = self.tl_end()
        if not self.clips or self.mark_in is None and self.mark_out is None or e <= s:
            messagebox.showinfo("q-edit", "Mark the part first: put the playhead at its start and press "
                                          "I, then at its end and press O.")
            return
        self.pause()
        before = self.snapshot()
        spans = [(a, b) for a, b in ((0.0, s), (e, end)) if b - a > 1e-3] if keep else [(s, min(e, end))]
        self.cut_out(spans, self.all_tracks())
        self.mark_in = self.mark_out = None
        self.sel.clear()
        self.cur = 0.0 if keep else s
        self.commit(before)

    def sounds_of(self, clips):
        """The sound clips among these and what they are linked to."""
        ids = {i for c in clips for i in self.linked(c)}
        return [c for c in self.clips if c["id"] in ids and c["kind"] == "a" and not self.offline(c)]

    def auto_volume(self):
        """Measures how loud the selected clips are and sets their volume to LOUDNESS."""
        clips = [dict(c) for c in self.sounds_of([c for c in self.clips if c["id"] in self.sel])]
        if not clips:
            messagebox.showinfo("Auto volume", "Select a clip with sound first.")
            return
        self.status.config(text="Listening to how loud it is…")
        project = self.project_no

        def work():
            out = {}
            for c in clips:
                f = ",".join((CLEAN_VOICE if cp(c, "clean") else []) + ["ebur128=framelog=quiet"])
                r = subprocess.run(["ffmpeg", "-hide_banner", "-nostats", "-ss", f"{c['inp']:.3f}", "-t",
                                    f"{c['dur'] * spd(c):.3f}", "-i", c["path"], "-map",
                                    f"0:a:{c.get('stream', 0)}", "-af", f, "-f", "null", "-"],
                                   capture_output=True, text=True, encoding="utf-8", errors="replace",
                                   creationflags=BGWIN, stdin=subprocess.DEVNULL)
                m = re.findall(r"I:\s+(-?[\d.]+) LUFS", r.stderr)
                if m and float(m[-1]) > -60:   # quieter is silence, or too short to tell
                    out[c["id"]] = round(min(max(LOUDNESS - float(m[-1]), -60.0), 12.0), 1)
            self.q.put(("volumes", project, out, len(clips)))
        threading.Thread(target=work, daemon=True).start()

    def set_volumes(self, volumes, count):
        before, done = self.snapshot(), []
        for c in self.clips:
            if c["id"] in volumes:
                self.set_prop(c, "volume", volumes[c["id"]])
                done.append(volumes[c["id"]])
        self.commit(before)
        self.refresh_inspector(force=True)
        self.status.config(text=("Nothing to hear in it" if not done else
                                 f"Volume set to {done[0]:+.1f} dB" if len(done) == 1 else
                                 f"Volume of {len(done)} clips set") +
                           ("   ·   some were too quiet to measure" if done and len(done) < count else ""))

    def cut_pauses(self):
        """Clip > Cut out pauses: finds the quiet parts of the selected sound."""
        clips = self.sounds_of([c for c in self.clips if c["id"] in self.sel])
        if not clips:
            messagebox.showinfo("Cut out pauses", "Select a clip with sound first.")
            return
        if any((c["path"], c.get("stream", 0)) not in self.peaks for c in clips):
            messagebox.showinfo("Cut out pauses", "The sound of this clip is still being read. Try "
                                                  "again when its waveform shows.")
            return
        self.pause()
        PausesDialog(self, clips)

    def delete_sel(self, ripple=False):
        gone = [c for c in self.clips if c["id"] in self.sel]
        if not gone:
            return
        self.pause()
        before = self.snapshot()
        self.clips = [c for c in self.clips if c["id"] not in self.sel]
        if ripple:
            self.close_gaps([(g, g["start"], g["start"] + g["dur"]) for g in gone])
            self.cur = min(gone, key=lambda c: c["start"])["start"]
        self.sel.clear()
        self.commit(before)

    def shift_clips(self, want):
        """Moves clips earlier by want[id] seconds (negative = later). What is linked moves by the
        same amount, so picture and sound stay in sync; nothing ends up over something else:
        clips stop at the one before them, and push the ones after them. Returns the ids moved."""
        def group(c):
            return ("link", c["link"]) if c["link"] else c["id"]
        move, tracks = {}, {}
        for c in self.clips:
            tracks.setdefault((c["kind"], c["track"]), []).append(c)
            if c["id"] in want:
                g = group(c)
                move[g] = min(move.get(g, 1e9), want[c["id"]], c["start"])
        for clips in tracks.values():
            clips.sort(key=lambda c: c["start"])
        for _ in range(len(self.clips) + 1):
            stable = True
            for clips in tracks.values():
                for a, b in zip(clips, clips[1:]):
                    ga, gb = group(a), group(b)
                    room = max(0.0, b["start"] - a["start"] - a["dur"]) + move.get(ga, 0.0)
                    if ga != gb and move.get(gb, 0.0) > room + 1e-9:
                        move[gb], stable = room, False
            if stable:
                break
        moved = set()
        for c in self.clips:
            by = move.get(group(c), 0.0)
            if abs(by) > 1e-9:
                c["start"] = max(0.0, c["start"] - by)
                moved.add(c["id"])
        return moved

    def close_gaps(self, holes):
        """Ripple: holes = [(clip that was there, from, to)], already empty on that clip's track;
        what comes after moves up, together with what it is linked to. Tracks with only captions /
        text go along with the video (the words belong to what is said), and with Timeline >
        Ripple all tracks every track does."""
        own = {}
        for g, s, e in sorted(holes, key=lambda h: h[1]):
            own.setdefault((g["kind"], g["track"]), []).append((s, e))
        want = {c["id"]: sum(e - s for s, e in own[c["kind"], c["track"]] if e <= c["start"] + 1e-6)
                for c in self.clips if (c["kind"], c["track"]) in own}
        old = {c["id"]: c["start"] for c in self.clips}
        moved = self.shift_clips(want)
        if any(want[c["id"]] - (old[c["id"]] - c["start"]) > 0.02 for c in self.clips
               if c["id"] in want):
            self.status.config(text="Part of the gap stays: moving further would put picture and "
                                    "sound out of sync, or over another clip")
        spans = []   # the time taken out, overlapping holes (a video and its sound) merged
        for _, s, e in sorted((h for h in holes if "caption" not in h[0]), key=lambda h: h[1]):
            if spans and s <= spans[-1][1] + 1e-6:
                spans[-1][1] = max(spans[-1][1], e)
            else:
                spans.append([s, e])
        done = 0.0   # what really closed: the other tracks must not run ahead of the video
        for k, (s, e) in enumerate(spans):
            until = spans[k + 1][0] if k + 1 < len(spans) else 1e9
            after = [old[i] - c["start"] for c in self.clips for i in [c["id"]]
                     if i in want and e - 1e-6 <= old[i] < until]
            now = min(after) if after else done + e - s
            spans[k][1] = s + max(0.0, now - done)
            done = max(done, now)
        if self.ripple_all.get() or any(k == "v" for k, _ in own):
            for m in self.markers:
                m[0] -= sum(max(0.0, min(e, m[0]) - s) for s, e in spans if s < m[0])
        others = {}
        for c in self.clips:
            others.setdefault((c["kind"], c["track"]), []).append(c)
        for track, clips in others.items():
            if track in own or self.locked(*track) or not (self.ripple_all.get() or all("caption" in c for c in clips)):
                continue
            clips = [c for c in clips if c["id"] not in moved]
            for s, e in reversed(spans):
                for c in clips:
                    cs, ce = c["start"], c["start"] + c["dur"]
                    if cs >= e - 1e-6:
                        c["start"] -= e - s
                    elif cs < s and ce > e:   # e.g. music under the cut: it just gets shorter
                        c["dur"] -= e - s
                    elif cs < s:
                        c["dur"] = min(c["dur"], s - cs)
                    else:                     # starts in the hole: only what is after it stays
                        c["inp"] += (min(e, ce) - cs) * spd(c)
                        c["dur"], c["start"] = max(ce - e, 0.0), s
            gone = {c["id"] for c in clips if c["dur"] < MIN_CLIP / 2}
            self.clips = [c for c in self.clips if c["id"] not in gone]

    def under_playhead(self):
        """What a cut at the playhead is about: the selected clips there, else the lowest video
        and what is linked to it, else whatever is there."""
        t = self.cur
        hit = [c for c in self.clips if c["start"] + 0.01 < t < c["start"] + c["dur"] - 0.01
               and not self.locked(c["kind"], c["track"])]
        chosen = [c for c in hit if c["id"] in self.sel]
        if chosen:
            return chosen
        video = sorted((c for c in hit if c["kind"] == "v" and "caption" not in c),
                       key=lambda c: c["track"])
        return [c for c in hit if c["id"] in self.linked(video[0])] if video else hit

    def trim_to_playhead(self, side):
        """Q / W: takes away the clip's part before / after the playhead and closes the gap."""
        t, targets = self.cur, self.under_playhead()
        if not targets:
            self.status.config(text="Put the playhead inside a clip first")
            return
        self.pause()
        before, holes = self.snapshot(), []
        for c in targets:
            c.pop("fill", None)
            if side == "left":
                holes.append((c, c["start"], t))
                c["inp"] += (t - c["start"]) * spd(c)
                c["dur"] -= t - c["start"]
                c["start"] = t
            else:
                holes.append((c, t, c["start"] + c["dur"]))
                c["dur"] = t - c["start"]
        self.close_gaps(holes)
        if side == "left":
            self.cur = min(s for _, s, _ in holes)
        self.commit(before)
        self.follow_playhead()

    def nudge(self, frames):
        """Alt+arrows: moves the selected clips by frames, up to their neighbours. A run of key
        presses is one undo step."""
        chosen = [c for c in self.clips if c["id"] in self.sel]
        if not chosen:
            return
        self.pause()
        dt = frames / self.pfps
        for c in chosen:
            dt = max(dt, -c["start"])
            for o in self.clips:
                if o["id"] in self.sel or (o["kind"], o["track"]) != (c["kind"], c["track"]):
                    continue
                if dt < 0 and o["start"] < c["start"]:
                    dt = min(0.0, max(dt, o["start"] + o["dur"] - c["start"]))
                elif dt > 0 and o["start"] > c["start"]:
                    dt = max(0.0, min(dt, o["start"] - c["start"] - c["dur"]))
        if abs(dt) < 1e-6:
            return
        before = self.snapshot()
        for c in chosen:
            c["start"] += dt
        run = (frozenset(self.sel), len(self.undo_stack))
        if self.nudged and self.nudged[0] == run and time.monotonic() - self.nudged[1] < 1:
            self.redo_stack.clear()
            self.after_edit()
        else:
            self.commit(before)
        self.nudged = ((frozenset(self.sel), len(self.undo_stack)), time.monotonic())

    def duplicate(self):
        """Ctrl+D: a copy of the selected clips right after them, over nothing: what is in the
        way on those tracks moves back."""
        chosen = [c for c in self.clips if c["id"] in self.sel]
        if not chosen:
            return
        self.pause()
        before = self.snapshot()
        s, e = min(c["start"] for c in chosen), max(c["start"] + c["dur"] for c in chosen)
        tracks, links, new = {(c["kind"], c["track"]) for c in chosen}, {}, []
        late = [c["start"] for c in self.clips
                if (c["kind"], c["track"]) in tracks and c["start"] >= e - 1e-6]
        push = max(0.0, 2 * e - s - min(late)) if late else 0.0
        self.shift_clips({c["id"]: -push for c in self.clips
                          if (c["kind"], c["track"]) in tracks and c["start"] >= e - 1e-6})
        for c in chosen:
            n = dict(copy.deepcopy(c), id=self.new_id(), start=c["start"] + e - s)
            n["link"] = links.setdefault(c["link"], self.new_id()) if c["link"] else None
            self.clear_range(n["kind"], n["track"], n["start"], n["start"] + n["dur"], set())
            new.append(n)
        self.clips += new
        self.sel = {n["id"] for n in new}
        self.insp_focus = new[0]["id"]
        self.commit(before)

    def select_after(self):
        self.select(c["id"] for c in self.clips if c["start"] >= self.cur - 0.01)

    def gap_at(self, kind, track, t):
        """(from, to) of the empty stretch around t on a track, None after its last clip."""
        clips = [c for c in self.clips if (c["kind"], c["track"]) == (kind, track)]
        after = [c["start"] for c in clips if c["start"] >= t - 1e-6]
        s = max([c["start"] + c["dur"] for c in clips if c["start"] < t] + [0.0])
        return (s, min(after)) if after and min(after) - s > 1e-3 and s <= t else None

    def close_gap(self, kind, track, t):
        gap = self.gap_at(kind, track, t)
        if not gap:
            return
        self.pause()
        before = self.snapshot()
        later = [c for c in self.clips if (c["kind"], c["track"]) == (kind, track)
                 and c["start"] >= gap[1] - 1e-6]
        if not self.shift_clips({c["id"]: gap[1] - gap[0] for c in later}):
            self.status.config(text="Can't close it: sound or picture linked to the next clip is in "
                                    "the way on another track")
        self.commit(before)

    def copy_sel(self, cut=False):
        """Ctrl+C / Ctrl+X: the selected clips (with their settings) go to the clipboard."""
        chosen = [c for c in self.clips if c["id"] in self.sel]
        if not chosen:
            return
        t0 = min(c["start"] for c in chosen)
        self.clipboard = [dict(copy.deepcopy(c), start=c["start"] - t0) for c in chosen]
        n = f"{len(chosen)} clip{'' if len(chosen) == 1 else 's'}"
        if cut:
            self.delete_sel()
        self.status.config(text=f"{'Cut' if cut else 'Copied'} {n}   ·   Ctrl+V pastes at the "
                                f"playhead")

    def paste_settings(self):
        """Ctrl+Alt+V: the selected clips get the look and sound of the copied one, not its cuts or
        speed."""
        chosen = [c for c in self.clips if c["id"] in self.sel]
        source = {}
        for c in self.clipboard or []:
            source.setdefault(self.ikind(c), c)
        chosen = [c for c in chosen if self.ikind(c) in source]
        if not chosen:
            self.status.config(text="Copy a clip (Ctrl+C), select others of the same kind, then paste "
                                    "its settings")
            return
        self.pause()
        before = self.snapshot()
        for c in chosen:
            for k in CLIP_DEFAULTS:
                if k not in ("speed", "keep_pitch", "trans", "trans_kind"):
                    self.set_prop(c, k, cp(source[self.ikind(c)], k))
        self.commit(before)
        self.refresh_inspector(force=True)
        n = len(chosen)
        self.status.config(text=f"Settings pasted to {n} clip{'' if n == 1 else 's'}")

    def paste(self, t=None, insert=False):
        """Ctrl+V: the clipboard goes in at the playhead (or t) on the same tracks, over what's
        there, like a drop. With insert (Ctrl+Shift+V) what's there makes room instead. The pasted
        clips are selected and the playhead moves to their end, so pasting again puts the next copy
        right after."""
        if not self.clipboard or self.refuse_locked({(c["kind"], c["track"]) for c in self.clipboard}):
            return
        self.pause()
        t = self.cur if t is None else max(t, 0.0)
        new, links = [], {}
        for c in self.clipboard:
            if not self.load_media(c["path"]):
                continue
            n = copy.deepcopy(c)
            n.update(id=self.new_id(), start=t + c["start"],
                     link=links.setdefault(c["link"], self.new_id()) if c["link"] else None)
            n.pop("fill", None)
            new.append(n)
        if not new:
            return
        before = self.snapshot()
        if not self.vw:   # pasted into an empty project: the first picture sets the frame
            m = next((self.media[n["path"]] for n in new if n["kind"] == "v"), None)
            self.vw, self.vh = (m and m.get("size")) or (1920, 1080)
            self.crop = [0.0, 0.0, float(self.vw), float(self.vh)]
            self.apply_ratio()
        if not self.has_video() and not self.fps_fixed:
            self.pfps = next((self.media[n["path"]]["fps"] for n in sorted(
                new, key=lambda n: n["start"]) if self.is_video(n)), self.pfps)
        for n in new:
            tracks = self.tracks(n["kind"])
            while len(tracks) <= n["track"]:
                tracks.append({"hidden": False} if n["kind"] == "v" else {"muted": False})
        if insert:
            self.open_gap(t, max(n["start"] + n["dur"] for n in new) - t,
                          {(n["kind"], n["track"]) for n in new})
        for n in new:
            self.clear_range(n["kind"], n["track"], n["start"], n["start"] + n["dur"], set())
        self.clips += new
        self.sel = {n["id"] for n in new}
        self.cur = max(n["start"] + n["dur"] for n in new)
        self.commit(before)
        self.follow_playhead()
        self.status.config(text=f"Pasted {len(new)} clip{'' if len(new) == 1 else 's'} at "
                                f"{fmt_time(t)}")

    def toggle_link(self):
        chosen = [c for c in self.clips if c["id"] in self.sel]
        if not chosen:
            return
        before = self.snapshot()
        if any(c["link"] for c in chosen):
            for c in chosen:
                c["link"] = None
        else:
            link = self.new_id()
            for c in chosen:
                c["link"] = link
        self.commit(before)

    def select(self, ids):
        SlideField.finish()
        ids = set(ids)
        self.sel = {c["id"] for c in self.clips if c["id"] in ids
                    and not self.locked(c["kind"], c["track"])}
        self.draw_timeline()

    # ---------- inspector ----------
    # (key, label, low, high, step per pixel when dragging the value, format, slider?)
    INSPECTOR = {
        "v": [("Transform", [("zoom", "Zoom", 0.05, 4.0, 0.005, "{:.3f}", True),
                             ("pos_x", "Position X", -10000, 10000, 1, "{:.0f}", False),
                             ("pos_y", "Position Y", -10000, 10000, 1, "{:.0f}", False),
                             ("rotation", "Rotation", -180, 180, 0.5, "{:.1f}°", True)]),
              ("Cropping", [("crop_l", "Left", 0, 49, 0.2, "{:.1f}%", True),
                            ("crop_r", "Right", 0, 49, 0.2, "{:.1f}%", True),
                            ("crop_t", "Top", 0, 49, 0.2, "{:.1f}%", True),
                            ("crop_b", "Bottom", 0, 49, 0.2, "{:.1f}%", True)]),
              ("Colour", [("bright", "Brightness", -100, 100, 1, "{:+.0f}", True),
                          ("contrast", "Contrast", -100, 100, 1, "{:+.0f}", True),
                          ("satur", "Saturation", -100, 100, 1, "{:+.0f}", True),
                          ("temp", "Temperature", -100, 100, 1, "{:+.0f}", True)]),
              ("Composite", [("opacity", "Opacity", 0, 100, 0.5, "{:.0f}%", True)]),
              ("Fade", [("fade_in", "Fade in", 0, 10, 0.02, "{:.2f} s", True),
                        ("fade_out", "Fade out", 0, 10, 0.02, "{:.2f} s", True),
                        ("trans", "Transition", 0, 3, 0.02, "{:.2f} s", True)]),
              ("Motion", [("speed", "Speed", 10, 400, 0.5, "{:.0f}%", True),
                          ("slow_zoom", "Slow zoom", -60, 60, 1, "{:+.0f}%", True)])],
        "c": [("Caption", []),
              ("Look", [("outline", "Outline", 0, 300, 1, "{:.0f}%", True),
                        ("box", "Box behind", 0, 100, 0.5, "{:.0f}%", True)]),
              ("Transform", [("zoom", "Size", 0.2, 4.0, 0.005, "{:.3f}", True),
                             ("pos_x", "Position X", -10000, 10000, 1, "{:.0f}", False),
                             ("pos_y", "Position Y", -10000, 10000, 1, "{:.0f}", False),
                             ("rotation", "Rotation", -180, 180, 0.5, "{:.1f}°", True)]),
              ("Composite", [("opacity", "Opacity", 0, 100, 0.5, "{:.0f}%", True)]),
              ("Fade", [("fade_in", "Fade in", 0, 10, 0.02, "{:.2f} s", True),
                        ("fade_out", "Fade out", 0, 10, 0.02, "{:.2f} s", True)])],
        "b": [("Blur box", [("box_w", "Width", 1, 100, 0.2, "{:.0f}%", True),
                            ("box_h", "Height", 1, 100, 0.2, "{:.0f}%", True),
                            ("strength", "Strength", 0, 100, 0.5, "{:.0f}%", True),
                            ("pos_x", "Position X", -10000, 10000, 1, "{:.0f}", False),
                            ("pos_y", "Position Y", -10000, 10000, 1, "{:.0f}", False)])],
        "a": [("Audio", [("volume", "Volume", -60, 12, 0.1, "{:+.1f} dB", True),
                         ("pan", "Pan", -1, 1, 0.01, "{:+.2f}", True)]),
              ("Fade", [("fade_in", "Fade in", 0, 10, 0.02, "{:.2f} s", True),
                        ("fade_out", "Fade out", 0, 10, 0.02, "{:.2f} s", True)]),
              ("Speed", [("speed", "Speed", 10, 400, 0.5, "{:.0f}%", True)])],
    }

    def build_inspector(self):
        box = ttk.Frame(self.hpane, style="Panel.TFrame", padding=(12, 8, 4, 8))
        self.insp_panel = box
        self.hpane.add(box, minsize=330, width=390, stretch="never")
        self.insp_kind = "v"          # tab shown: "v" (video / image), "a" or "c" (caption)
        self.insp_focus = None        # id of the clip last clicked
        self.insp_before = self.insp_job = self.insp_sig = self.insp_shown = None
        head = ttk.Frame(box, style="Panel.TFrame")
        head.pack(fill="x")
        ttk.Label(head, text="Inspector", style="Panel.TLabel",
                  font=("Segoe UI Semibold", 11)).pack(side="left")
        self.insp_tabs = {}
        for kind in ("a", "v", "c", "b"):
            self.insp_tabs[kind] = self.btn(head, "", lambda k=kind: self.set_insp_tab(k),
                                            style="ToolText.TButton")
        self.insp_name = ttk.Label(box, text="", style="PanelMuted.TLabel", font=SMALL_FONT)
        self.insp_name.pack(anchor="w", pady=(2, 6))
        self.insp_empty = ttk.Label(box, text="Click a clip on the timeline or in the preview "
                                              "to edit it.",
                                    style="PanelMuted.TLabel", wraplength=300, justify="left")
        self.insp_empty.pack(anchor="w")
        wrap = ttk.Frame(box, style="Panel.TFrame")
        wrap.pack(fill="both", expand=True)
        self.insp_cv = tk.Canvas(wrap, bg=PANEL, highlightthickness=0, width=300)
        sb = ttk.Scrollbar(wrap, orient="vertical", command=self.insp_cv.yview,
                           style="Panel.Vertical.TScrollbar")
        self.insp_cv.configure(yscrollcommand=sb.set)
        sb.pack(side="right", fill="y")
        self.insp_cv.pack(side="left", fill="both", expand=True)
        self.insp_body, self.fields = {}, {}
        for kind, groups in self.INSPECTOR.items():
            body = ttk.Frame(self.insp_cv, style="Panel.TFrame", padding=(0, 0, 10, 0))
            body.columnconfigure(1, weight=1)
            r = 0
            for title, rows in groups:
                ttk.Label(body, text=title, style="Panel.TLabel", foreground=ACCENT,
                          font=("Segoe UI Semibold", 10)).grid(row=r, column=0, columnspan=4,
                                                               sticky="w", pady=(10 if r else 0, 2))
                r += 1
                if kind == "c" and title == "Caption":   # the text, edited in place
                    self.cap_text = tk.Text(body, height=3, width=30, wrap="word", bg=FIELD,
                                            fg=FG, insertbackground=FG, relief="flat",
                                            font=UI_FONT, padx=6, pady=4, undo=False)
                    self.cap_text.grid(row=r, column=0, columnspan=4, sticky="ew", pady=(2, 2))
                    self.cap_shown = None   # id of the caption in the box
                    self.cap_text.bind("<KeyRelease>", lambda e: self.cap_typed())
                    self.cap_text.bind("<FocusOut>", lambda e: self.root.after_idle(
                        lambda: self.refresh_inspector(force=True)))
                    self.cap_text.bind("<Control-z>", lambda e: (self.undo(), "break")[1])
                    r += 1
                    ttk.Label(body, text="Enter makes a new line; Ctrl+Z undoes.",
                              style="PanelMuted.TLabel", font=SMALL_FONT).grid(
                        row=r, column=0, columnspan=4, sticky="w")
                    r += 1
                    hl = ttk.Frame(body, style="Panel.TFrame")
                    hl.grid(row=r, column=0, columnspan=4, sticky="w", pady=(6, 0))
                    var = tk.BooleanVar(value=True)
                    ttk.Checkbutton(hl, text="Highlight the spoken word", variable=var,
                                    style="Panel.TCheckbutton", takefocus=False,
                                    command=lambda v=var: (self.insp_set("c", "highlight", v.get()),
                                                           self.insp_end())).pack(side="left")
                    self.fields[("c", "highlight")] = var
                    sw = Swatch(hl, "Colour of the spoken word", lambda v: self.pick_look("hl_color", v))
                    sw.pack(side="left", padx=(8, 0))
                    self.swatches = {"hl_color": sw}
                    r += 1
                    ttk.Label(body, text="Font", style="PanelMuted.TLabel").grid(
                        row=r, column=0, sticky="w", pady=(6, 0))
                    self.font_var = tk.StringVar()
                    self.font_box = ttk.Combobox(body, textvariable=self.font_var,
                                                 state="readonly", width=26, height=20)
                    self.font_box.grid(row=r, column=1, columnspan=3, sticky="ew", pady=(6, 0))
                    self.font_box.bind("<<ComboboxSelected>>", lambda e: self.pick_font())
                    r += 1
                if title == "Look":
                    ttk.Label(body, text="Style", style="PanelMuted.TLabel").grid(
                        row=r, column=0, sticky="w")
                    self.style_var = tk.StringVar(value="Pick a style")
                    sb = ttk.Combobox(body, textvariable=self.style_var, values=list(TEXT_STYLES),
                                      state="readonly", width=26)
                    sb.grid(row=r, column=1, columnspan=3, sticky="ew", pady=(2, 4))
                    sb.bind("<<ComboboxSelected>>", lambda e: self.pick_style())
                    r += 1
                    ttk.Label(body, text="Colours", style="PanelMuted.TLabel").grid(
                        row=r, column=0, sticky="w")
                    cols = ttk.Frame(body, style="Panel.TFrame")
                    cols.grid(row=r, column=1, columnspan=3, sticky="w", pady=2)
                    for key, text in (("text_color", "Text"), ("outline_color", "Outline"),
                                      ("box_color", "Box")):
                        sw = Swatch(cols, f"{text} colour", lambda v, k=key: self.pick_look(k, v))
                        sw.pack(side="left")
                        ttk.Label(cols, text=text, style="PanelMuted.TLabel", font=SMALL_FONT).pack(
                            side="left", padx=(4, 10))
                        self.swatches[key] = sw
                    r += 1
                    var = tk.BooleanVar()
                    ttk.Checkbutton(body, text="ALL CAPITALS", variable=var, takefocus=False,
                                    style="Panel.TCheckbutton",
                                    command=lambda v=var: self.pick_look("upper", v.get())
                                    ).grid(row=r, column=1, columnspan=3, sticky="w", pady=2)
                    self.fields[("c", "upper")] = var
                    r += 1
                for key, label, lo, hi, step, fmt, slider in rows:
                    self.fields[(kind, key)] = SlideField(
                        body, r, label, lo, hi, step, fmt, CLIP_DEFAULTS[key],
                        lambda v, k=kind, key=key: self.insp_set(k, key, v), self.insp_end,
                        slider)
                    r += 1
                if title == "Look":
                    self.same_btn = self.btn(body, "Use this look for all captions", self.same_look,
                                             style="Chip.TButton", tip="Font, colours, size and "
                                             "place of this one; new captions get it too")
                    self.same_btn.grid(row=r, column=0, columnspan=4, sticky="w", pady=(4, 0))
                    r += 1
                if kind == "c" and title == "Transform":
                    ttk.Label(body, text="Place", style="PanelMuted.TLabel").grid(row=r, column=0,
                                                                                  sticky="w")
                    pl = ttk.Frame(body, style="Panel.TFrame")
                    pl.grid(row=r, column=1, columnspan=3, sticky="w", pady=(2, 0))
                    for text, y in (("Top", -CAPTION_POS), ("Middle", 0.0), ("Bottom", CAPTION_POS)):
                        self.btn(pl, text, lambda y=y: self.place_text(y),
                                 style="Chip.TButton").pack(side="left", padx=(0, 4))
                    r += 1
                if kind == "v" and title == "Transform":
                    ttk.Label(body, text="Flip", style="PanelMuted.TLabel").grid(row=r, column=0,
                                                                                 sticky="w")
                    fl = ttk.Frame(body, style="Panel.TFrame")
                    fl.grid(row=r, column=1, columnspan=3, sticky="w", pady=(2, 0))
                    for key, text in (("flip_h", "Horizontal"), ("flip_v", "Vertical")):
                        var = tk.BooleanVar()
                        ttk.Checkbutton(fl, text=text, variable=var, style="Panel.TCheckbutton",
                                        takefocus=False,
                                        command=lambda k=key, v=var: (self.insp_set("v", k, v.get()),
                                                                      self.insp_end())
                                        ).pack(side="left", padx=(0, 12))
                        self.fields[("v", key)] = var
                    r += 1
                    ttk.Label(body, text="Frame", style="PanelMuted.TLabel").grid(row=r, column=0,
                                                                                  sticky="w")
                    fr = ttk.Frame(body, style="Panel.TFrame")
                    fr.grid(row=r, column=1, columnspan=3, sticky="w", pady=(2, 0))
                    self.btn(fr, "Fit", lambda: self.fit_frame(False), style="Chip.TButton",
                             tip="The whole picture, in the middle").pack(side="left")
                    self.btn(fr, "Fill", lambda: self.fit_frame(True), style="Chip.TButton",
                             tip="No bars: what doesn't fit is cut off").pack(side="left", padx=4)
                    var = tk.BooleanVar()
                    ttk.Checkbutton(body, text="Blurred background", variable=var, takefocus=False,
                                    style="Panel.TCheckbutton",
                                    command=lambda v=var: (self.insp_set("v", "blur_bg", v.get()),
                                                           self.insp_end())
                                    ).grid(row=r + 1, column=1, columnspan=3, sticky="w", pady=(4, 0))
                    self.fields[("v", "blur_bg")] = var
                    r += 2
                if title == "Blur box":
                    ttk.Label(body, text="Look", style="PanelMuted.TLabel").grid(row=r, column=0,
                                                                                 sticky="w")
                    self.hide_var = tk.StringVar(value="Blur")
                    hb = ttk.Combobox(body, textvariable=self.hide_var, values=["Blur", "Squares"],
                                      state="readonly", width=20)
                    hb.grid(row=r, column=1, columnspan=3, sticky="ew", pady=(4, 0))
                    hb.bind("<<ComboboxSelected>>", lambda e: (
                        self.insp_set("b", "hide", self.hide_var.get()), self.insp_end()))
                    r += 1
                    ttk.Label(body, text="Hides what is under it: a face, a name, a number plate. Drag it "
                                         "in the preview; its track must be above the video.",
                              style="PanelMuted.TLabel", font=SMALL_FONT, wraplength=300,
                              justify="left").grid(row=r, column=0, columnspan=4, sticky="w", pady=(8, 0))
                    r += 1
                if title == "Audio":
                    var = tk.BooleanVar()
                    ttk.Checkbutton(body, text="Clean up voice (less noise, evenly loud)",
                                    variable=var, style="Panel.TCheckbutton", takefocus=False,
                                    command=lambda v=var: (self.insp_set("a", "clean", v.get()),
                                                           self.insp_end())
                                    ).grid(row=r, column=0, columnspan=4, sticky="w", pady=(4, 0))
                    self.fields[("a", "clean")] = var
                    row = ttk.Frame(body, style="Panel.TFrame")
                    row.grid(row=r + 1, column=0, columnspan=4, sticky="w", pady=(4, 0))
                    self.btn(row, "Auto volume", self.auto_volume, style="Chip.TButton",
                             tip="Makes it as loud as other videos online").pack(side="left")
                    self.btn(row, "Cut out pauses…", self.cut_pauses, style="Chip.TButton",
                             tip="Removes the parts where nobody talks").pack(side="left", padx=(4, 0))
                    r += 2
                if kind == "c" and title == "Fade":
                    ttk.Label(body, text="Comes in", style="PanelMuted.TLabel").grid(
                        row=r, column=0, sticky="w")
                    self.anim_var = tk.StringVar(value="None")
                    ab = ttk.Combobox(body, textvariable=self.anim_var, values=TEXT_ANIMS,
                                      state="readonly", width=20)
                    ab.grid(row=r, column=1, columnspan=3, sticky="ew", pady=(4, 0))
                    ab.bind("<<ComboboxSelected>>", lambda e: self.pick_look("anim", self.anim_var.get()))
                    r += 1
                if kind == "v" and title == "Fade":
                    self.trans_var = tk.StringVar(value="Dissolve")
                    tb = ttk.Combobox(body, textvariable=self.trans_var, values=list(TRANSITIONS),
                                      state="readonly", width=20)
                    tb.grid(row=r, column=1, columnspan=3, sticky="ew", pady=(2, 0))
                    tb.bind("<<ComboboxSelected>>", lambda e: self.pick_transition())
                    Tip(tb, "How this clip comes in over the one before it")
                    r += 1
                if title == "Colour":
                    ttk.Label(body, text="Filter", style="PanelMuted.TLabel").grid(row=r, column=0,
                                                                                   sticky="w")
                    self.filter_var = tk.StringVar(value="None")
                    fb = ttk.Combobox(body, textvariable=self.filter_var, values=list(FILTERS),
                                      state="readonly", width=20)
                    fb.grid(row=r, column=1, columnspan=3, sticky="ew", pady=(4, 0))
                    fb.bind("<<ComboboxSelected>>", lambda e: self.pick_filter())
                    r += 1
                if title in ("Speed", "Motion"):   # pitch follows the sound of the clip and its linked partner
                    var = tk.BooleanVar(value=True)
                    ttk.Checkbutton(body, text="Keep pitch (no chipmunk / slow-mo voice)",
                                    variable=var, style="Panel.TCheckbutton", takefocus=False,
                                    command=lambda k=kind, v=var: (
                                        self.insp_set(k, "keep_pitch", v.get()), self.insp_end())
                                    ).grid(row=r, column=0, columnspan=4, sticky="w", pady=(2, 0))
                    self.fields[(kind, "keep_pitch")] = var
                    r += 1
            self.btn(body, "Reset all", lambda k=kind: self.insp_reset(k),
                     style="Chip.TButton").grid(row=r, column=0, columnspan=4, sticky="w",
                                                    pady=(12, 4))
            if kind in ("v", "a"):
                self.btn(body, "Auto captions…", lambda: self.auto_captions(),
                         style="Chip.TButton").grid(row=r + 1, column=0, columnspan=4,
                                                        sticky="w", pady=(0, 4))
            self.insp_body[kind] = body
        self.insp_win = self.insp_cv.create_window(0, 0, anchor="nw")
        self.insp_cv.bind("<Configure>",
                          lambda e: self.insp_cv.itemconfig(self.insp_win, width=e.width))
        on_wheel(self.insp_cv, self.on_insp_wheel, 12, everywhere=True)
        self.refresh_inspector(force=True)

    def on_insp_wheel(self, e):
        w = e.widget
        while w is not None and w is not self.insp_cv:
            if isinstance(w, tk.Canvas) and w is not self.insp_cv or isinstance(w, tk.Label) \
                    and str(w.cget("cursor")) == "sb_h_double_arrow":
                return   # a slider / value box under the mouse takes the wheel itself
            w = getattr(w, "master", None)
        if w is self.insp_cv:
            scroll_list(self.insp_cv, e)

    @staticmethod
    def ikind(c):
        """Inspector tab of a clip: "c" for captions, "b" for blur boxes, else its kind."""
        return "b" if "blur" in c else "c" if "caption" in c else c["kind"]

    def insp_clips(self, kind):
        """Selected clips the inspector edits on this tab; the clicked one comes first."""
        chosen = [c for c in self.clips if c["id"] in self.sel and self.ikind(c) == kind]
        chosen.sort(key=lambda c: c["id"] != self.insp_focus)
        return chosen

    def set_insp_tab(self, kind):
        SlideField.finish()
        self.insp_kind = kind
        self.refresh_inspector(force=True)

    def insp_signature(self):
        clips = self.insp_clips(self.insp_kind)
        return (tuple(sorted(self.sel)), self.insp_kind, self.insp_focus,
                tuple(sorted(clips[0].items())) if clips else None)

    def refresh_inspector(self, force=False):
        kinds = [k for k in ("c", "b", "v", "a") if self.insp_clips(k)]
        if kinds and self.insp_kind not in kinds:
            self.insp_kind = kinds[0]
        sig = self.insp_signature()
        if sig == self.insp_sig and not force:
            return
        self.insp_sig = sig
        clips = self.insp_clips(self.insp_kind)
        for kind, b in self.insp_tabs.items():
            if kind in kinds:
                vc = self.insp_clips("v")
                image = kind == "v" and self.media.get(vc[0]["path"], {}).get("image")
                b.config(text="Caption" if kind == "c" else "Blur box" if kind == "b" else "Image" if image else
                         ("Video" if kind == "v" else "Audio"),
                         style="ToolTextOn.TButton" if kind == self.insp_kind else "ToolText.TButton")
                b.pack(side="right", padx=(2, 0))
            else:
                b.pack_forget()
        if not clips:
            if self.insp_shown is not None:
                self.insp_cv.itemconfig(self.insp_win, window="")
                self.insp_shown = None
            self.insp_name.config(text="")
            self.insp_empty.pack(anchor="w", after=self.insp_name)
            return
        self.insp_empty.pack_forget()
        c = clips[0]
        more = f"   (+{len(clips) - 1} more)" if len(clips) > 1 else ""
        self.insp_name.config(text=("Blur box at " + fmt_time(c["start"]) if "blur" in c else
                                    ("Caption at " if "words" in c else "Text at ") +
                                    fmt_time(c["start"]) if "caption" in c
                                    else Path(c["path"]).name[:40]) + more)
        if self.insp_shown != self.insp_kind:   # layout work only when the tab changes
            body = self.insp_body[self.insp_kind]
            self.insp_cv.itemconfig(self.insp_win, window=body)
            body.update_idletasks()
            self.insp_cv.configure(scrollregion=(0, 0, 0, body.winfo_reqheight()))
            self.insp_shown = self.insp_kind
        for (kind, key), f in self.fields.items():
            if kind != self.insp_kind:
                continue
            if isinstance(f, tk.BooleanVar):
                f.set(bool(cp(c, key)))
                continue
            if key in ("fade_in", "fade_out"):
                f.hi = max(0.1, min(10.0, c["dur"]))
            f.show(cp(c, key))
        if self.insp_kind == "v":
            self.trans_var.set(cp(c, "trans_kind"))
            self.filter_var.set(next((n for n, f in FILTERS.items()
                                      if all(cp(c, k) == f.get(k, 0.0) for k in COLOURS)), "Own"))
        if self.insp_kind == "b":
            self.hide_var.set(cp(c, "hide"))
        if self.insp_kind == "c":
            for key, sw in self.swatches.items():
                sw.show(hl_color(c) if key == "hl_color" else cp(c, key))
            self.style_var.set(next((n for n, s in TEXT_STYLES.items() if all(
                cp(c, k) == s.get(k, CLIP_DEFAULTS[k]) for k in TEXT_LOOK
                if k not in ("font", "anim") and (k != "highlight" or "words" in c))), "Custom"))
            self.anim_var.set(cp(c, "anim"))
            names = sorted(installed_fonts(), key=str.lower)
            if CAPTION_FONT not in installed_fonts():
                names.insert(0, f"{CAPTION_FONT} (not installed)")
            self.font_box.config(values=names)
            want = cp(c, "font")
            self.font_var.set(want if want in installed_fonts() else f"{want} (not installed)")
            # while typing the box is only refilled when it is about another caption or the text
            # changed behind its back (undo), so spaces at the end and an emptied box stay
            box = self.cap_text.get("1.0", "end-1c")
            typing = self.root.focus_get() is self.cap_text and self.cap_shown == c["id"]
            if box != c["caption"] and not (typing and box.strip() in ("", c["caption"])):
                self.cap_text.delete("1.0", "end")
                self.cap_text.insert("1.0", c["caption"])
            self.cap_shown = c["id"]

    def set_prop(self, c, key, value):
        if value == CLIP_DEFAULTS[key]:
            c.pop(key, None)
        else:
            c[key] = value

    def insp_set(self, kind, key, value):
        """Writes a setting to the selected clips of this kind. A run of changes (a slider drag)
        becomes one undo step, closed by insp_end() or 500 ms of quiet."""
        clips = self.insp_clips(kind)
        if not clips:
            return
        if isinstance(CLIP_DEFAULTS[key], float):
            value = float(value)
            if key in ("fade_in", "fade_out", "trans"):
                value = min(max(value, 0.0), min(c["dur"] for c in clips))
        if self.insp_before is None:
            self.insp_before = self.snapshot()
        if key in ("speed", "keep_pitch"):   # a clip's picture and sound stay in sync
            ids = {i for c in clips for i in self.linked(c)}
            clips = [c for c in self.clips if c["id"] in ids and not self.media[c["path"]]["image"]]
        if key in ("trans", "trans_kind"):
            ids = {i for c in clips for i in self.linked(c)}
            clips = [c for c in self.clips if c["id"] in ids]
        if key == "speed":
            self.set_speed(clips, value)
        for c in clips:
            self.set_prop(c, key, value)
        self.insp_sig = self.insp_signature()   # the field already shows it; no full refresh
        if self.insp_job:
            self.root.after_cancel(self.insp_job)
        self.insp_job = self.root.after(500, self.insp_commit)
        if key in ("volume", "fade_in", "fade_out", "speed", "trans"):   # the ones drawn on the timeline
            self.draw_timeline_soon()
        if self.player:
            # restarting playback on every slider step would stall it; wait until it rests
            if self.replay_job:
                self.root.after_cancel(self.replay_job)
            self.replay_job = self.root.after(300, self.replay)
        elif kind in ("v", "c", "b"):
            self.queue_live()

    def pick_transition(self):
        clips = self.insp_clips("v")
        if clips and not clips[0].get("trans"):
            self.insp_set("v", "trans", 0.5)
        self.insp_set("v", "trans_kind", self.trans_var.get())
        self.insp_end()
        self.refresh_inspector(force=True)

    def pick_filter(self):
        look = FILTERS[self.filter_var.get()]
        for key in COLOURS:
            self.insp_set("v", key, look.get(key, 0.0))
        self.insp_end()
        self.refresh_inspector(force=True)

    def fit_frame(self, fill):
        """Fit / Fill: the picture in the middle, inside the frame or covering it."""
        clips = self.insp_clips("v")
        if not clips:
            return
        before = self.snapshot()
        for c in self.insp_clips("v"):
            c.update(zoom=1.0)
            for key in ("pos_x", "pos_y", "zoom"):
                c.pop(key, None)
            if fill:
                w, h = self.clip_geom(c)[2:4]
                self.set_prop(c, "zoom", max(self.vw / w, self.vh / h))
        self.commit(before)
        self.refresh_inspector(force=True)
        self.schedule_frame()

    def pick_look(self, key, value):
        self.insp_set("c", key, value)
        self.insp_end()
        self.refresh_inspector(force=True)

    def pick_font(self):
        self.pick_look("font", self.font_var.get().replace(" (not installed)", ""))

    def pick_style(self):
        """A ready-made look; the font and how it comes in stay."""
        look = TEXT_STYLES[self.style_var.get()]
        for key in TEXT_LOOK:
            if key not in ("font", "anim") and (key != "highlight" or "words" in self.insp_clips("c")[0]):
                self.insp_set("c", key, look.get(key, CLIP_DEFAULTS[key]))
        self.insp_end()
        self.refresh_inspector(force=True)

    def place_text(self, y):
        self.insp_set("c", "pos_x", 0.0)
        self.insp_set("c", "pos_y", float(round(self.vh * y)))
        self.insp_end()
        self.refresh_inspector(force=True)

    def same_look(self):
        """The look, size and place of the clicked caption for every caption, and for the next
        ones that are made. A typed text gives its look to the other typed texts."""
        clips = self.insp_clips("c")
        if not clips:
            return
        src, before = clips[0], self.snapshot()
        src = self.by_id(src["id"])
        keys = TEXT_LOOK + ("zoom",) + (("pos_x", "pos_y") if "words" in src else ())
        others = [c for c in self.clips if self.ikind(c) == "c" and ("words" in c) == ("words" in src)]
        for c in others:
            for k in keys:
                self.set_prop(c, k, cp(src, k))
        if "words" in src:
            self.settings["caption_look"] = dict({k: cp(src, k) for k in TEXT_LOOK + ("zoom",)},
                                                 y=round(cp(src, "pos_y") / max(self.vh, 1), 4))
            save_settings(self.settings)
        self.commit(before)
        n = len(others)
        self.status.config(text=f"{n} {'caption' if 'words' in src else 'text'}{'' if n == 1 else 's'} "
                                f"look the same now" if n > 1 else "This look is used for new captions")

    def cap_typed(self):
        """Typing in the Caption box: the focused caption takes the text (one undo step per
        run of typing, like a slider)."""
        clips = self.insp_clips("c")
        text = self.cap_text.get("1.0", "end-1c").strip()
        if not clips or not text or clips[0]["caption"] == text or self.cap_shown != clips[0]["id"]:
            return
        if self.insp_before is None:
            self.insp_before = self.snapshot()
        clips[0]["caption"] = text
        self.insp_sig = self.insp_signature()
        if self.insp_job:
            self.root.after_cancel(self.insp_job)
        self.insp_job = self.root.after(800, self.insp_commit)
        self.draw_timeline_soon()
        self.queue_live()
        self.schedule_frame(500)

    def set_speed(self, clips, pct):
        """A new speed (%) keeps the same part of the file, so the clip gets shorter or longer;
        what comes after it on its track moves along, so nothing is cut or overlapped."""
        ends = {}   # track -> [(old end, how much longer)]
        for c in clips:
            if self.media[c["path"]]["image"]:
                continue
            old, new = spd(c), pct / 100
            self.set_prop(c, "speed", float(pct))
            if abs(old - new) < 1e-9:
                continue
            dur = c["dur"] * old / new
            ends.setdefault((c["kind"], c["track"]), []).append((c["start"] + c["dur"],
                                                                 dur - c["dur"]))
            c["dur"] = dur
            for k in ("fade_in", "fade_out"):
                if cp(c, k) > dur:
                    c[k] = dur
        if ends:
            self.shift_clips({c["id"]: -sum(d for end, d in ends[c["kind"], c["track"]]
                                            if end <= c["start"] + 1e-6)
                              for c in self.clips if (c["kind"], c["track"]) in ends})

    def insp_end(self):
        """A slider / value drag ended: close the undo step and fetch the exact frame."""
        self.insp_commit()
        if not self.player:
            self.schedule_frame(150)

    def queue_live(self):
        if not self.live_job:
            self.live_job = self.root.after_idle(self.run_live)

    def replay(self):
        self.replay_job = None
        self.restart_if_playing()

    def run_live(self):
        """Instant preview while something moves; the exact FFmpeg frame follows when it rests."""
        self.live_job = None
        self.live_preview()
        self.schedule_frame(450)

    def insp_commit(self):
        """Closes the open run of inspector changes: they become one undo step."""
        if self.insp_job:
            self.root.after_cancel(self.insp_job)
            self.insp_job = None
        if self.insp_before is not None:
            before, self.insp_before = self.insp_before, None
            self.add_undo(before)

    def insp_reset(self, kind):
        clips = self.insp_clips(kind)
        if not clips:
            return
        before = self.snapshot()
        keys = {k for _, rows in self.INSPECTOR[kind] for k, *_ in rows} | {"keep_pitch", "clean"}
        keys |= set(TEXT_LOOK) if kind == "c" else set()
        keys |= {"flip_h", "flip_v", "blur_bg", "trans_kind"} if kind == "v" else set()
        keys -= {"pos_y"} if kind == "c" else set()   # captions belong near the bottom
        ids = {i for c in clips for i in self.linked(c)}
        self.set_speed([c for c in self.clips if c["id"] in ids], 100.0)   # back to full length
        for c in clips:
            for k in keys:
                c.pop(k, None)
            if "words" in c:
                c["pos_y"] = float(round(self.vh * CAPTION_POS))
        self.commit(before)
        self.refresh_inspector(force=True)

    # ---------- timeline geometry ----------
    def rows(self):
        """(kind, track, y0, y1) top to bottom: video tracks highest first, then audio.
        Scrolled by yoff; rows above the ruler are hidden under it."""
        out, y = [], RULER_H - self.yoff
        for kind, i in ([("v", i) for i in range(len(self.vtracks) - 1, -1, -1)] +
                        [("a", i) for i in range(len(self.atracks))]):
            h = self.track_h(kind, i)
            out.append((kind, i, y, y + h))
            y += h
        return out

    def track_h(self, kind, i):
        return self.tracks(kind)[i].get("h", VT_H if kind == "v" else AT_H)

    def height_edge(self, x, y):
        """Track whose bottom border in the header column is under the mouse (drag to resize)."""
        if x >= HEAD_W or y < RULER_H:
            return None
        return next((r for r in self.rows() if abs(y - r[3]) <= 3), None)

    def row_at(self, y):
        if y < RULER_H:
            return None
        return next((r for r in self.rows() if r[2] <= y < r[3]), None)

    def max_yoff(self):
        content = sum(r[3] - r[2] for r in self.rows())
        return max(0.0, content - (self.tl.winfo_height() - RULER_H))

    def row_of(self, kind, i):
        return next(r for r in self.rows() if r[0] == kind and r[1] == i)

    def t2x(self, t):
        return HEAD_W + (t - self.view_t) * self.pps

    def x2t(self, x):
        return self.view_t + (x - HEAD_W) / self.pps

    def vis_secs(self):
        return max(self.tl.winfo_width() - HEAD_W, 1) / self.pps

    def pill_box(self, y0, y1):
        mid, r = (y0 + y1) // 2, min(10, (y1 - y0 - 6) // 2)
        return HEAD_W - 36, mid - r, HEAD_W - 8, mid + r

    def clip_at(self, x, y):
        r = self.row_at(y)
        if not r or x < HEAD_W or self.locked(*r[:2]):
            return None, None
        # exact hit first, so at a cut the clip under the mouse wins over its neighbour
        for slack in (0, 2):
            for c in reversed(self.clips):
                if (c["kind"], c["track"]) != r[:2]:
                    continue
                x0, x1 = self.t2x(c["start"]), self.t2x(c["start"] + c["dur"])
                if x0 - slack <= x <= x1 + slack:
                    edge = min(EDGE, (x1 - x0) / 4)
                    if x - x0 <= edge:
                        return c, "left"
                    if x1 - x <= edge:
                        return c, "right"
                    return c, "move"
        return None, None

    # ---------- timeline drawing ----------
    def draw_timeline_soon(self):
        """For mouse moves: one redraw when Tk is idle, however many events came in."""
        if not self.tl_job:
            self.tl_job = self.root.after_idle(self.draw_timeline)

    def draw_timeline(self):
        if self.tl_job:
            self.root.after_cancel(self.tl_job)
            self.tl_job = None
        if self.sel != self.sel_drawn:   # the preview shows a box around the selected clip
            self.sel_drawn = set(self.sel)
            self.redraw()
        c = self.tl
        c.delete("all")
        w, h = max(c.winfo_width(), 1), max(c.winfo_height(), 1)
        self.yoff = min(max(self.yoff, 0.0), self.max_yoff())
        rows = self.rows()
        for kind, i, y0, y1 in rows:
            c.create_line(HEAD_W, y1 - 1, w, y1 - 1, fill=BORDER)
        c.create_line(HEAD_W, rows[len(self.vtracks) - 1][3] - 1, w,
                      rows[len(self.vtracks) - 1][3] - 1, fill=MUTED)

        where = {r[:2]: r[2:] for r in rows}
        if not self.clips and not self.drop:
            for (kind, i), text in ((("v", 0), "Videos, pictures and text go here"),
                                    (("a", 0), "Sound and music go here")):
                y0, y1 = where[kind, i]
                c.create_text(HEAD_W + 14, (y0 + y1) / 2, anchor="w", text=text, fill="#5f5f6e",
                              font=UI_FONT)
        for cl in self.clips:
            x0, x1 = self.t2x(cl["start"]), self.t2x(cl["start"] + cl["dur"])
            if x1 < HEAD_W or x0 > w:
                continue
            y0, y1 = where[cl["kind"], cl["track"]]
            x0 = max(x0, HEAD_W)
            video = cl["kind"] == "v"
            caption = "caption" in cl
            body, dark = ((CLIP_B, CLIP_B_D) if "blur" in cl else (CLIP_C, CLIP_C_D) if caption else (CLIP_V, CLIP_V_D) if video
                          else (CLIP_A, CLIP_A_D))
            off = self.track_off(cl["kind"], cl["track"])
            lost = self.offline(cl)
            if lost:
                body, dark = "#7a2f35", "#54202a"
            sel = cl["id"] in self.sel
            X0 = self.t2x(cl["start"])
            cy0, cy1 = y0 + 2, y1 - 3
            c.create_rectangle(x0 + 1, cy0, x1 - 1, cy1, fill=body, outline="")
            name_h = 14 if cy1 - cy0 >= 30 and not caption else 0
            if caption:
                pass   # the text is the label
            elif video:
                self.draw_thumbs(cl, X0, x0 + 1, min(x1 - 1, w), cy0, cy1 - name_h)
            else:
                self.draw_wave(cl, X0, x0 + 1, min(x1 - 1, w), cy0, cy1 - name_h)
            for fade, a, b in (("fade_in", cl["start"], cl["start"] + cp(cl, "fade_in")),
                               ("fade_out", cl["start"] + cl["dur"],
                                cl["start"] + cl["dur"] - cp(cl, "fade_out"))):
                if cp(cl, fade):
                    xa, xb = self.t2x(a), self.t2x(b)
                    c.create_polygon(xa, cy0, xb, cy0, xa, cy1, fill="#000000", stipple="gray50",
                                     outline="")
            if cl.get("trans"):   # a bow tie: the old clip gets thinner while the new one grows
                xb = min(self.t2x(cl["start"] + cl["trans"]), x1)
                if xb > HEAD_W and X0 >= HEAD_W - 1:
                    c.create_polygon(X0 + 1, cy0, xb, cy1, xb, cy0, X0 + 1, cy1, fill="#ffffff",
                                     stipple="gray50", outline="")
            if name_h:
                c.create_rectangle(x0 + 1, cy1 - name_h, x1 - 1, cy1, fill=dark, outline="")
            if off:
                c.create_rectangle(x0 + 1, cy0, x1 - 1, cy1, fill="#000000", stipple="gray50",
                                   outline="")
            c.create_rectangle(x0 + 1, cy0, x1 - 1, cy1, outline="white" if sel else dark,
                               width=2 if sel else 1)
            if self.hover and self.hover[0] == cl["id"]:
                # trim handles: drag either end to make the clip shorter / longer
                for side, hx in (("left", x0 + 1), ("right", x1 - 6)):
                    if side == "left" and x0 > self.t2x(cl["start"]) + 1:
                        continue
                    hot = self.hover[1] == side
                    c.create_rectangle(hx, y0 + 2, hx + 5, y1 - 3, outline="",
                                       fill="#ffcc00" if hot else "#d8d8e0")
            room = int((x1 - x0 - 12) / 6.5)
            if room > 2 and y1 - y0 >= 20:
                label = f"{Path(cl['path']).name}   {fmt_time(cl['dur'])}"
                if caption:
                    label = cl["caption"].replace("\n", " ")
                elif lost:
                    label = "Missing: " + label
                if cp(cl, "speed") != 100:
                    label += f"   {cp(cl, 'speed'):.0f}%"
                if cl["link"]:
                    label = "🔗 " + label
                if len(label) > room:
                    label = label[:max(room - 1, 1)] + "…"
                c.create_text(x0 + 6, cy1 - (name_h or cy1 - cy0) / 2, anchor="w", text=label,
                              fill="white", font=SMALL_FONT)

        for s, e in self.cut_preview:   # what "Cut out pauses" would take away
            c.create_rectangle(max(self.t2x(s), HEAD_W), RULER_H, max(self.t2x(e), HEAD_W), h,
                               fill="#ff4d4d", stipple="gray25", outline="")
        if self.tdrag and self.tdrag["mode"] == "box":
            c.create_rectangle(self.tdrag["x"], self.tdrag["y"], *self.tdrag["to"], outline=ACCENT_H,
                               fill=ACCENT, stipple="gray12", tags="box")
        self.draw_drop(rows)
        self.refresh_inspector()

        c.create_rectangle(0, 0, HEAD_W, h, fill=HEAD_BG, outline="", tags="hdrbase")
        count = Counter((cl["kind"], cl["track"]) for cl in self.clips)
        for kind, i, y0, y1 in rows:
            tr = self.tracks(kind)[i]
            mid = (y0 + y1) // 2
            c.create_line(0, y1 - 1, HEAD_W, y1 - 1, fill=BORDER)
            tall = y1 - y0 >= 34
            c.create_text(10, mid - 7 if tall else mid, anchor="w", text=f"{kind.upper()}{i + 1}",
                          fill=FG, font=("Segoe UI Semibold", 10))
            if tr.get("lock"):
                c.create_text(34, mid - 7 if tall else mid, anchor="w", text=ICON["lock"], fill="#ffc14d",
                              font=(ICON_FONT, 9))
            if tall:
                n = count[kind, i]
                notes = [x for x in ("solo" if tr.get("solo") else "", "music" if tr.get("duck") else "",
                                     f"{tr['vol']:+d} dB" if tr.get("vol") else "") if x]
                c.create_text(10, mid + 8, anchor="w", text=" · ".join(notes) or
                              tr.get("name", "")[:13] or f"{n} clip{'' if n == 1 else 's'}",
                              fill="#ffc14d" if tr.get("solo") else MUTED, font=SMALL_FONT)
            px0, py0, px1, py1 = self.pill_box(y0, y1)
            if kind == "v":
                off = tr["hidden"]
                fill, icon = ("#5a2a2a", ICON["hide"]) if off else (FIELD, ICON["eye"])
            else:
                off = tr["muted"]
                fill, icon = ("#b04040", ICON["mute"]) if off else (FIELD, ICON["vol"])
            c.create_rectangle(px0, py0, px1, py1, fill=fill, outline=BORDER)
            c.create_text((px0 + px1) / 2, (py0 + py1) / 2, text=icon, fill=FG, font=(ICON_FONT, 9))
        c.create_line(HEAD_W, 0, HEAD_W, h, fill=BORDER)

        # ruler last, so tracks scrolled up slide under it
        c.create_rectangle(0, 0, w, RULER_H, fill=BG, outline="")
        step = next((s for s in TICKS if s * self.pps >= 80), TICKS[-1])
        k = math.floor(self.view_t / step)
        while True:
            t = k * step
            x = self.t2x(t)
            if x > w:
                break
            if x >= HEAD_W:
                c.create_line(x, RULER_H - 8, x, RULER_H, fill=MUTED)
                c.create_text(x + 3, 2, anchor="nw", text=tc(t, step), fill=MUTED, font=SMALL_FONT)
            xm = self.t2x(t + step / 2)
            if HEAD_W <= xm <= w:
                c.create_line(xm, RULER_H - 4, xm, RULER_H, fill=BORDER)
            k += 1
        if self.clips and (self.mark_in is not None or self.mark_out is not None):
            rs, re = self.render_range()
            xa, xb = max(self.t2x(rs), HEAD_W), min(self.t2x(re), w)
            if xb > xa:
                c.create_rectangle(xa, RULER_H - 5, xb, RULER_H, fill=ACCENT, outline="")
        for k, (t, name) in enumerate(self.markers):
            x = self.t2x(t)
            if HEAD_W - 5 < x <= w:
                c.create_polygon(x - 5, 1, x + 5, 1, x + 5, 8, x, 14, x - 5, 8, fill="#4cc38a",
                                 outline=BG)
                room = (self.t2x(self.markers[k + 1][0]) if k + 1 < len(self.markers) else w) - x - 14
                if name and room > 24:
                    text = name if len(name) * 7 < room else name[:max(int(room / 7) - 1, 1)] + "…"
                    i = c.create_text(x + 9, 2, anchor="nw", text=text, fill="#4cc38a", font=SMALL_FONT)
                    c.tag_lower(c.create_rectangle(*c.bbox(i), fill=BG, outline=""), i)
        c.create_rectangle(0, 0, HEAD_W, RULER_H, fill=HEAD_BG, outline="")
        c.create_line(0, RULER_H - 1, w, RULER_H - 1, fill=BORDER)
        c.create_text(10, RULER_H // 2, anchor="w", text="+  Track", fill=MUTED,
                      font=SMALL_FONT)
        self.draw_playhead()
        self.update_scrollbar()

    def draw_thumbs(self, cl, X0, x0, x1, y0, y1):
        """Filmstrip: tiles anchored to the clip start, each showing the frame under its middle."""
        info = self.thumbs.get(cl["path"])
        th = int(y1 - y0)
        if not info or not info[1] or th < 14:
            return
        step, imgs = info
        tw = max(8, round(th * imgs[0].width / imgs[0].height))
        x = X0 + max(0, int((x0 - X0) // tw)) * tw
        while x < x1:
            if x + tw <= x0:
                x += tw
                continue
            t = cl["inp"] + (x + tw / 2 - X0) / self.pps * spd(cl)
            idx = 0 if not step else min(len(imgs) - 1, max(0, int(t / step)))
            left, right = max(0, int(x0 - x)), int(min(tw, x1 - x))
            if right - left >= 2:
                key = (cl["path"], idx, tw, th, left, right)
                ph = self.tiles.get(key)
                if ph is None:
                    im = imgs[idx].resize((tw, th), Image.BILINEAR).crop((left, 0, right, th))
                    ph = ImageTk.PhotoImage(im)
                    while len(self.tiles) > 1500:   # the ones not drawn for longest go first
                        self.tiles.pop(next(iter(self.tiles)))
                else:
                    del self.tiles[key]
                self.tiles[key] = ph
                self.tl.create_image(x + left, y0, image=ph, anchor="nw")
            x += tw

    def draw_wave(self, cl, X0, x0, x1, y0, y1):
        """Mirrored waveform, scaled by the clip's volume."""
        pk = self.peaks.get((cl["path"], cl.get("stream", 0)))
        if not pk or y1 - y0 < 8:
            return
        mid, half = (y0 + y1) / 2, (y1 - y0) / 2 - 1
        gain = 10 ** ((cp(cl, "volume") + self.atracks[cl["track"]].get("vol", 0)) / 20)
        k = spd(cl)
        top, bottom = [], []
        for x in range(int(x0), int(x1) + 1, 2):
            ta = cl["inp"] + (x - X0) / self.pps * k
            i0 = max(0, int(ta * PEAKS_PER_SEC))
            i1 = max(i0 + 1, int((ta + 2 / self.pps * k) * PEAKS_PER_SEC))
            v = min(1.0, max(pk[i0:i1], default=0) / 255 * gain) * half
            top += (x, mid - v - 0.5)
            bottom[:0] = (x, mid + v + 0.5)
        if len(top) >= 4:
            self.tl.create_polygon(*top, *bottom, fill="#86e0ad", outline="")

    def draw_drop(self, rows):
        """Where dragged-in files will land: one ghost clip per file and track, plus an insert line."""
        if not (self.drop and self.drop.get("target")):
            return
        c = self.tl
        t, track = self.drop["target"]
        c.create_line(self.t2x(t), RULER_H, self.t2x(t), c.winfo_height(), fill=ACCENT, width=2,
                      tags="drop")
        for path in self.drop["paths"]:
            m = self.media.get(path)
            dur = self.drop_dur(path)
            kinds = ((["v"] if m["video"] else []) + ["a"] * astreams(m) if m
                     else [(self.drop["kind"])])
            extra = 0   # audio streams past the last audio track go on new tracks below it
            for n, kind in enumerate(kinds):
                tr = track + (n - (1 if m and m["video"] else 0) if kind == "a" and m else 0)
                if tr < len(self.tracks(kind)):
                    _, _, y0, y1 = self.row_of(kind, tr)
                elif kind == "v":   # a new track will be added above the top one
                    y1 = rows[0][2]
                    y0 = y1 - VT_H
                else:               # ... or below the last audio track
                    y0 = rows[-1][3] + extra * AT_H
                    y1 = y0 + AT_H
                    extra += 1
                x0, x1 = self.t2x(t), self.t2x(t + dur)
                c.create_rectangle(x0 + 1, y0 + 2, x1 - 1, y1 - 3, fill=ACCENT, stipple="gray25",
                                   outline=ACCENT, width=2, dash=(4, 2), tags="drop")
                if x1 - x0 > 30 and y1 - y0 >= 20:
                    c.create_text(x0 + 8, y0 + 5, anchor="nw", fill="white", font=SMALL_FONT,
                                  text=Path(path).name if m else Path(path).name + "  …",
                                  tags="drop")
            t += dur

    def draw_drop_layer(self):
        """Redraws only the ghost clips of a drag from Explorer (under the track headers and the
        ruler, like draw_timeline puts them), so dragging over the window stays smooth."""
        self.tl.delete("drop")
        self.draw_drop(self.rows())
        if self.tl.find_withtag("hdrbase"):
            self.tl.tag_lower("drop", "hdrbase")

    def draw_playhead(self):
        c = self.tl
        c.delete("ph")
        x = self.t2x(self.cur)
        if not self.clips or x < HEAD_W:
            return
        c.create_line(x, RULER_H - 4, x, c.winfo_height(), fill=PLAYHEAD, width=2, tags="ph")
        c.create_polygon(x - 9, 1, x + 9, 1, x + 9, RULER_H - 9, x, RULER_H, x - 9, RULER_H - 9,
                         fill=PLAYHEAD, outline="#ffffff", width=1, tags="ph")

    def follow_playhead(self):
        x = self.t2x(self.cur)
        if x < HEAD_W or x > self.tl.winfo_width() - 20:
            self.view_t = max(0.0, self.cur - self.vis_secs() * 0.1)
            self.draw_timeline()
        else:
            self.draw_playhead()

    def scroll_total(self):
        return max(self.tl_end(), self.view_t, self.cur) + self.vis_secs()

    def update_scrollbar(self):
        total = self.scroll_total()
        self.hs.set(self.view_t / total, (self.view_t + self.vis_secs()) / total)
        vis = max(self.tl.winfo_height() - RULER_H, 1)
        content = vis + self.max_yoff()
        self.vs.set(self.yoff / content, (self.yoff + vis) / content)

    def on_vscroll(self, *args):
        vis = max(self.tl.winfo_height() - RULER_H, 1)
        if args[0] == "moveto":
            self.yoff = float(args[1]) * (vis + self.max_yoff())
        elif args[0] == "scroll":
            self.yoff += int(args[1]) * (AT_H if args[2] == "units" else vis * 0.9)
        self.draw_timeline_soon()

    def on_hscroll(self, *args):
        vis = self.vis_secs()
        if args[0] == "moveto":
            self.view_t = float(args[1]) * self.scroll_total()
        elif args[0] == "scroll":
            self.view_t += int(args[1]) * vis * (0.1 if args[2] == "units" else 0.9)
        self.view_t = max(0.0, self.view_t)
        self.draw_timeline_soon()

    def zoom(self, f, x=None):
        x = x if x is not None else (self.t2x(self.cur) if self.clips else HEAD_W)
        t = self.x2t(x)
        self.pps = min(max(self.pps * f, MIN_PPS), 600.0)
        self.view_t = max(0.0, t - (x - HEAD_W) / self.pps)
        self.draw_timeline()

    def zoom_fit(self):
        self.pps = min(max((self.tl.winfo_width() - HEAD_W - 30) / max(self.tl_end(), 1.0), MIN_PPS),
                       600.0)
        self.view_t = 0.0
        self.draw_timeline()

    def zoom_sel(self):
        """Z: the selected clips fill the timeline."""
        chosen = [c for c in self.clips if c["id"] in self.sel]
        if not chosen:
            self.zoom_fit()
            return
        s, e = min(c["start"] for c in chosen), max(c["start"] + c["dur"] for c in chosen)
        width = self.tl.winfo_width() - HEAD_W
        self.pps = min(max(width * 0.9 / max(e - s, 0.1), MIN_PPS), 600.0)
        self.view_t = max(0.0, s - width * 0.05 / self.pps)
        self.draw_timeline()

    def on_tl_double(self, e):
        """Double click: names a marker or a track."""
        if e.y < RULER_H and e.x >= HEAD_W:
            m = self.marker_at(self.x2t(e.x), 7 / self.pps)
            if m:
                self.tdrag = None
                self.name_marker(m)
        elif e.x < HEAD_W - 40 and self.row_at(e.y) and not self.height_edge(e.x, e.y):
            self.tdrag = None
            self.name_track(*self.row_at(e.y)[:2])

    def on_tl_wheel(self, e):
        if e.state & 0x0004:
            self.zoom(1.25 ** (e.delta / 120), max(e.x, HEAD_W))
        elif e.state & 0x0001 or e.x < HEAD_W:
            self.yoff -= e.delta / 120 * AT_H
            self.draw_timeline_soon()
        else:
            self.on_tl_sideways(e)

    def on_tl_sideways(self, e):
        """Moves along the timeline."""
        self.view_t = max(0.0, self.view_t - e.delta / 120 * 60 / self.pps)
        self.draw_timeline_soon()

    # ---------- timeline mouse ----------
    def on_tl_hover(self, e):
        if self.tdrag:
            return
        cursor, hover = "", None
        if self.height_edge(e.x, e.y):
            cursor = "sb_v_double_arrow"
        elif e.y >= RULER_H and e.x < HEAD_W:
            r = self.row_at(e.y)
            if r:
                px0, py0, px1, py1 = self.pill_box(r[2], r[3])
                cursor = "hand2" if px0 <= e.x <= px1 and py0 <= e.y <= py1 else ""
        elif e.y < RULER_H:
            cursor = "hand2"
        else:
            cl, part = self.clip_at(e.x, e.y)
            cursor = {"left": "sb_h_double_arrow", "right": "sb_h_double_arrow",
                      "move": "fleur"}.get(part, "")
            hover = cl and (cl["id"], part)
        self.tl.config(cursor=cursor)
        self.set_hover(hover)

    def set_hover(self, hover):
        if hover != self.hover and not self.tdrag:
            self.hover = hover
            self.draw_timeline_soon()

    def track_adder(self, e):
        menu = tk.Menu(self.root, tearoff=0, bg=FIELD, fg=FG, activebackground=ACCENT,
                       activeforeground="white", bd=0, font=UI_FONT)
        menu.add_command(label="Add a video track  (for layers, text, pictures)",
                         command=lambda: self.add_track("v"))
        menu.add_command(label="Add an audio track", command=lambda: self.add_track("a"))
        menu.tk_popup(e.x_root, e.y_root)

    def on_tl_press(self, e):
        SlideField.finish()
        self.root.focus_set()
        self.tdrag = None
        r = self.height_edge(e.x, e.y)
        if r:
            self.tdrag = {"mode": "height", "kind": r[0], "i": r[1], "y": e.y,
                          "h0": r[3] - r[2], "before": self.snapshot()}
            return
        if e.y < RULER_H and e.x < HEAD_W:
            self.track_adder(e)
            return
        if not self.clips:
            return
        if e.y < RULER_H:
            if e.x >= HEAD_W:
                self.resume = self.player is not None
                self.pause()
                self.tdrag = {"mode": "scrub"}
                self.seek(self.scrub_t(e))
            return
        if e.x < HEAD_W:
            r = self.row_at(e.y)
            if r:
                px0, py0, px1, py1 = self.pill_box(r[2], r[3])
                if px0 <= e.x <= px1 and py0 <= e.y <= py1:
                    key = "hidden" if r[0] == "v" else "muted"
                    self.set_track(r[0], r[1], key, not self.tracks(r[0])[r[1]][key])
            return
        cl, part = self.clip_at(e.x, e.y)
        ripple = part in ("left", "right") and e.state & 0x0004
        additive = e.state & 0x0005 and not ripple
        if not cl:
            if additive:   # Shift / Ctrl + drag on empty timeline: a box around clips
                self.tdrag = {"mode": "box", "x": e.x, "y": e.y, "to": (e.x, e.y), "sel": set(self.sel)}
                return
            self.sel.clear()
            self.resume = self.player is not None
            self.pause()
            self.tdrag = {"mode": "scrub"}
            self.seek(self.scrub_t(e))
            self.draw_timeline()
            return
        if cl["id"] != self.insp_focus:
            self.insp_commit()   # edits to the previous clip are their own undo step
        self.insp_focus, self.insp_kind = cl["id"], self.ikind(cl)
        self.root.after_idle(self.prefetch_sources)
        group = {cl["id"]} if e.state & 0x20000 else self.linked(cl)
        if additive:
            if cl["id"] in self.sel:
                self.sel -= group
                self.draw_timeline()
                return
            self.sel |= group
        elif cl["id"] not in self.sel:
            self.sel = set(group)
        self.draw_timeline()
        ids = self.sel if part == "move" else group & self.sel   # an edge: only this clip's
        self.tdrag = {"mode": part, "id": cl["id"], "ripple": bool(ripple), "x": e.x, "y": e.y, "moved": False,
                      "before": self.snapshot(), "click": None if additive else group,
                      "orig": {i: dict(self.by_id(i)) for i in ids}}

    def on_frame(self, t):
        """The nearest frame boundary: cuts made there repeat or drop no frame."""
        return round(t * self.pfps) / self.pfps

    def scrub_t(self, e):
        """Playhead time under the mouse; with snapping on it jumps onto cuts (clip starts /
        ends) and the in / out marks within a few pixels. Shift = no snapping."""
        t = self.on_frame(max(self.x2t(e.x), 0.0))
        if not self.snap.get() or e.state & 0x0001:
            return t
        pts = [0.0] + [m for m in (self.mark_in, self.mark_out) if m is not None]
        pts += [m[0] for m in self.markers]
        for c in self.clips:
            pts += [c["start"], c["start"] + c["dur"]]
        best = min(pts, key=lambda p: abs(p - t))
        return best if abs(best - t) * self.pps <= SNAP_PX else t

    def snap_points(self, skip):
        pts = [0.0, self.cur]
        pts += [m for m in (self.mark_in, self.mark_out) if m is not None]
        pts += [m[0] for m in self.markers]
        for c in self.clips:
            if c["id"] not in skip:
                pts += [c["start"], c["start"] + c["dur"]]
        return pts

    def snap_delta(self, edges, skip):
        if not self.snap.get():
            return 0.0
        best = None
        for p in self.snap_points(skip):
            for edge in edges:
                d = p - edge
                if abs(d) * self.pps <= SNAP_PX and (best is None or abs(d) < abs(best)):
                    best = d
        return best or 0.0

    def on_tl_drag(self, e):
        d = self.tdrag
        if not d:
            return
        if d["mode"] == "scrub":
            self.seek(self.scrub_t(e))
            return
        if d["mode"] == "box":
            d["to"] = (e.x, e.y)
            (xa, xb), (ya, yb) = sorted((d["x"], e.x)), sorted((d["y"], e.y))
            hit = {(r[0], r[1]) for r in self.rows() if r[3] > ya and r[2] < yb}
            ids = {i for c in self.clips if (c["kind"], c["track"]) in hit
                   and self.t2x(c["start"]) < xb and self.t2x(c["start"] + c["dur"]) > xa
                   and not self.locked(c["kind"], c["track"]) for i in self.linked(c)}
            self.sel = d["sel"] | ids
            self.draw_timeline_soon()
            return
        if d["mode"] == "height":
            h = min(max(d["h0"] + e.y - d["y"], TRACK_MIN_H), TRACK_MAX_H)
            self.tracks(d["kind"])[d["i"]]["h"] = h
            self.draw_timeline_soon()
            return
        if not d["moved"] and abs(e.x - d["x"]) < 3 and abs(e.y - d["y"]) < 3:
            return
        if not d["moved"]:
            d["moved"] = True
            self.pause()
        dt = (e.x - d["x"]) / self.pps
        orig = d["orig"]
        me = orig[d["id"]]
        if d["mode"] == "move":
            lo = -min(o["start"] for o in orig.values())
            dt = max(dt, lo)
            dt += (self.snap_delta((me["start"] + dt, me["start"] + me["dur"] + dt), orig)
                   or self.on_frame(me["start"] + dt) - me["start"] - dt)
            dt = max(dt, lo)
            r = self.row_at(e.y)
            dtrack = r[1] - me["track"] if r and r[0] == me["kind"] else 0
            n = len(self.tracks(me["kind"]))
            if any(not 0 <= o["track"] + dtrack < n or self.locked(me["kind"], o["track"] + dtrack)
                   for o in orig.values() if o["kind"] == me["kind"]):
                dtrack = 0
            for i, o in orig.items():
                c = self.by_id(i)
                c["start"] = o["start"] + dt
                c["track"] = o["track"] + (dtrack if o["kind"] == me["kind"] else 0)
        else:
            ids = list(orig)
            lo, hi = -1e9, 1e9
            for i in ids:
                o = orig[i]
                image = self.media[o["path"]]["image"]
                if d["mode"] == "left":
                    hi = min(hi, o["dur"] - MIN_CLIP)
                    lo = max(lo, -o["start"], -1e9 if image else -o["inp"] / spd(o))
                else:
                    lo = max(lo, MIN_CLIP - o["dur"])
                    if not image:
                        hi = min(hi, (self.media[o["path"]]["dur"] - o["inp"]) / spd(o) - o["dur"])
            edge = me["start"] if d["mode"] == "left" else me["start"] + me["dur"]
            dt += self.snap_delta((edge + dt,), orig) or self.on_frame(edge + dt) - edge - dt
            dt = min(max(dt, lo), hi)
            for i in ids:
                o, c = orig[i], self.by_id(i)
                if d["mode"] == "left":
                    c["start"], c["inp"], c["dur"] = (o["start"] + dt, o["inp"] + dt * spd(o),
                                                      o["dur"] - dt)
                else:
                    c["dur"] = o["dur"] + dt
            c = self.by_id(d["id"])   # the preview shows the first / last frame that stays
            self.trim_t = c["start"] if d["mode"] == "left" else max(
                c["start"], c["start"] + c["dur"] - 1 / max(self.pfps, 1))
            self.scrub_frame()
        self.draw_timeline_soon()

    def on_tl_release(self, e):
        d, self.tdrag = self.tdrag, None
        if not d:
            return
        if d["mode"] == "scrub":
            if self.resume:
                self.resume = False
                self.play()
            else:
                self.schedule_frame()
            return
        self.trim_t = None
        if d["mode"] == "box":
            self.draw_timeline()
        elif d["mode"] == "height":
            self.add_undo(d["before"])
        elif d.get("moved"):
            if d["mode"] in ("left", "right"):   # trimmed by hand: stop stretching it
                for i in d["orig"]:
                    self.by_id(i).pop("fill", None)
                if d["ripple"]:
                    self.ripple_trim(d["mode"], d["orig"])
            keep = set(d["orig"])
            for i in d["orig"]:
                c = self.by_id(i)
                self.clear_range(c["kind"], c["track"], c["start"], c["start"] + c["dur"], keep)
            self.commit(d["before"])
        elif d.get("click") and self.sel != d["click"]:   # a click, not a drag, on one of many
            self.select(d["click"])

    def ripple_trim(self, side, orig):
        """Ctrl + dragging an edge: what comes after follows it, instead of a gap or an overwrite."""
        clips = [self.by_id(i) for i in orig]
        me, o = clips[0], orig[clips[0]["id"]]
        grown = me["dur"] - o["dur"]
        if side == "left":
            for c in clips:   # the clip starts where it did; its other end moves
                c["start"] = orig[c["id"]]["start"]
        old_end, end = o["start"] + o["dur"], o["start"] + me["dur"]
        if grown < 0:
            self.close_gaps([(c, end, old_end) for c in clips])
        elif grown > 0:
            for c in clips:
                c["dur"] -= grown
            self.open_gap(old_end, grown, {(c["kind"], c["track"]) for c in clips})
            for c in clips:
                c["dur"] += grown

    def on_tl_right(self, e):
        if e.y < RULER_H and e.x < HEAD_W or not (self.clips or self.clipboard) and e.x >= HEAD_W:
            return
        menu = tk.Menu(self.root, tearoff=0, bg=FIELD, fg=FG, activebackground=ACCENT,
                       activeforeground="white", bd=0, font=UI_FONT)
        if e.y < RULER_H:
            t = max(self.x2t(e.x), 0.0)
            m = self.marker_at(t, 7 / self.pps)
            if m:
                menu.add_command(label="Name this marker…", command=lambda: self.name_marker(m))
                menu.add_command(label="Delete this marker", command=lambda: self.drop_markers(m[0]))
            else:
                menu.add_command(label=f"Set a marker here   ({fmt_time(t)})",
                                 command=lambda: self.add_marker(t))
            some = "normal" if self.markers else "disabled"
            menu.add_command(label="Delete all markers", command=self.drop_markers, state=some)
            menu.add_separator()
            menu.add_command(label="Copy markers as chapters", command=self.copy_chapters, state=some)
            menu.tk_popup(e.x_root, e.y_root)
            return
        r = self.row_at(e.y)
        if e.x < HEAD_W:
            if not r:
                return
            self.track_menu(menu, r[0], r[1])
        else:
            cl, _ = self.clip_at(e.x, e.y)
            at = max(self.x2t(e.x), 0.0)
            paste_here = ("normal" if self.clipboard else "disabled")
            if not cl:
                menu.add_command(label=f"Paste here   ({fmt_time(at)})",
                                 command=lambda: self.paste(at), state=paste_here)
                vt = r[1] if r and r[0] == "v" else None
                menu.add_command(label=f"Add text here   ({fmt_time(at)})",
                                 command=lambda: self.add_text(at, vt))
                menu.add_command(label="Add blur box here", command=lambda: self.add_blur(at, vt))
                gap = r and self.gap_at(r[0], r[1], at)
                if gap:
                    menu.add_command(label=f"Close this gap   ({fmt_time(gap[1] - gap[0])})",
                                     command=lambda: self.close_gap(r[0], r[1], at))
                menu.tk_popup(e.x_root, e.y_root)
                return
            if cl["id"] not in self.sel:
                self.select(self.linked(cl))
            menu.add_command(label="Cut   Ctrl+X", command=lambda: self.copy_sel(True))
            menu.add_command(label="Copy   Ctrl+C", command=self.copy_sel)
            menu.add_command(label="Paste at playhead   Ctrl+V", command=self.paste, state=paste_here)
            menu.add_separator()
            menu.add_command(label="Split at playhead   Ctrl+B", command=self.split)
            menu.add_command(label="Delete   Del", command=self.delete_sel)
            menu.add_command(label="Ripple delete   Shift+Del", command=lambda: self.delete_sel(True))
            menu.add_separator()
            chosen = [c for c in self.clips if c["id"] in self.sel]
            menu.add_command(label="Unlink" if any(c["link"] for c in chosen) else
                             "Link selected clips", command=self.toggle_link,
                             state="normal" if len(chosen) > 1 or cl["link"] else "disabled")
            if any(c["kind"] == "v" and "caption" not in c and (self.before_it(c) or c.get("trans"))
                   for c in chosen):
                trans = tk.Menu(menu, tearoff=0, bg=FIELD, fg=FG, activebackground=ACCENT,
                                activeforeground="white", bd=0, font=UI_FONT)
                for name in TRANSITIONS:
                    trans.add_command(label=name, command=lambda n=name: self.add_transition(n))
                trans.add_command(label="None", command=lambda: self.add_transition(None))
                menu.add_cascade(label="Transition from the clip before", menu=trans)
            sound = "normal" if self.sounds_of(chosen) else "disabled"
            menu.add_command(label="Auto captions…", command=self.auto_captions,
                             state="normal" if self.caption_sources() else "disabled")
            menu.add_command(label="Auto volume", command=self.auto_volume, state=sound)
            menu.add_command(label="Cut out pauses…", command=self.cut_pauses, state=sound)
            if self.offline(cl):
                menu.add_command(label="Find missing files…", command=self.find_missing)
            if "caption" not in cl:
                menu.add_command(label="Replace file…", command=lambda: self.replace_media(cl))
                menu.add_command(label="Show in Explorer", command=lambda: show_file(cl["path"]),
                                 state="disabled" if self.offline(cl) else "normal")
            menu.add_separator()
            kind, i = cl["kind"], cl["track"]
            menu.add_command(label=f"Delete track {kind.upper()}{i + 1}",
                             command=lambda: self.delete_track(kind, i),
                             state="normal" if len(self.tracks(kind)) > 1 else "disabled")
        menu.tk_popup(e.x_root, e.y_root)

    def track_menu(self, menu, kind, i):
        """Right-click on a track's header."""
        tr = self.tracks(kind)[i]

        def flag(label, key):
            menu.add_command(label=("✓  " if tr.get(key) else "     ") + label,
                             command=lambda: self.set_track(kind, i, key, not tr.get(key)))
        if kind == "a":
            vol = tk.Menu(menu, tearoff=0, bg=FIELD, fg=FG, activebackground=ACCENT,
                          activeforeground="white", bd=0, font=UI_FONT)
            for db in TRACK_DB:
                vol.add_command(label=("✓  " if tr.get("vol", 0) == db else "     ") + f"{db:+d} dB"
                                .replace("+0", "0"), command=lambda db=db: self.set_track(kind, i, "vol", db))
            menu.add_cascade(label="     Volume of the track", menu=vol)
            flag("Mute", "muted")
            flag("Solo: hear only this track", "solo")
            flag("Music: quieter while other tracks are loud", "duck")
        else:
            flag("Hide", "hidden")
        flag("Lock: clicks and edits leave it alone", "lock")
        menu.add_separator()
        menu.add_command(label="     Name of the track…", command=lambda: self.name_track(kind, i))
        menu.add_command(label="     Select its clips", command=lambda: self.select(
            c["id"] for c in self.clips if (c["kind"], c["track"]) == (kind, i)))
        menu.add_command(label=f"     Add {'a video' if kind == 'v' else 'an audio'} track",
                         command=lambda: self.add_track(kind))
        menu.add_command(label=f"     Delete track {kind.upper()}{i + 1}",
                         command=lambda: self.delete_track(kind, i),
                         state="normal" if len(self.tracks(kind)) > 1 else "disabled")

    def name_track(self, kind, i):
        name = simpledialog.askstring("Track", f"Name of track {kind.upper()}{i + 1}:", parent=self.root,
                                      initialvalue=self.tracks(kind)[i].get("name", ""))
        if name is not None:
            self.set_track(kind, i, "name", name.strip()[:40])

    def set_track(self, kind, i, key, value):
        before, tr = self.snapshot(), self.tracks(kind)[i]
        if value or key in ("hidden", "muted"):
            tr[key] = value
        else:
            tr.pop(key, None)
        if key == "lock":
            self.sel = {c["id"] for c in self.clips if c["id"] in self.sel
                        and (c["kind"], c["track"]) != (kind, i)}
        self.commit(before)
        if key not in ("lock", "name"):
            self.restart_if_playing()

    # ---------- render graph ----------
    def graph(self, t0, t1, W, H, fps, video=True, audio=True):
        """FFmpeg inputs + filter parts that render the timeline from t0 to t1 at W x H.
        Returns (inputs, parts, video label, audio label, number of inputs).
        Everything is placed by whole frames / samples counted from t0, so cuts have no black
        frames or clicks. Clips that follow each other on a track and look alike (same size and
        place) are joined into one stream first: an overlay per clip made long edits slow and took
        gigabytes of memory."""
        inputs, parts, seen, tails = [], [], {}, self.tails()
        rate = Fraction(fps)
        tb = f"{rate.denominator}/{rate.numerator}"   # one frame

        def frame(t):
            return round((t - t0) * float(rate))

        def source(c, s, e):
            """(input number, seconds to skip at its start). A video and its linked sound share one
            input. Reading starts a bit early: compressed sound needs a moment to be right, and
            the picture at the cut may be from a frame well before it (varying frame rate)."""
            if self.media[c["path"]]["image"]:
                key, opts, skip = (c["path"], None, s, e), [], 0.0
            else:
                m, k = self.media[c["path"]], spd(c)
                at = min(c["inp"] + (s - c["start"]) * k, max(m["dur"] - 0.05, 0.0))
                skip = min(at, 10.0 if m.get("vfr") else 0.1)
                opts = ["-t", f"{skip + (e - s) * k + 0.05 * k + 0.02:.6f}"]
                if at > skip:   # "-ss 0" would drop sound that starts before the picture
                    opts += ["-ss", f"{at - skip:.6f}"]
                key = (c["path"], *opts, s, e)
            if key not in seen:
                seen[key] = len(seen)
                inputs.extend(opts + ["-i", c["path"]])
            return seen[key], skip

        def spans(kind, i):
            for c in sorted((c for c in self.clips if (c["kind"], c["track"]) == (kind, i)),
                            key=lambda c: c["start"]):
                s, e = max(c["start"], t0), min(c["start"] + c["dur"] + tails.get(c["id"], 0), t1)
                if e > s and not self.offline(c):
                    yield c, s, e

        vout = aout = None
        if video:
            parts.append(f"color=c=black:s={W}x{H}:r={fps},trim=end_frame={max(1, frame(t1))},"
                         f"format=yuv420p,setparams={BT709}[base]")
            vout, n = "[base]", 0
            for ti, tr in enumerate(self.vtracks):
                if tr["hidden"]:
                    continue
                caps, runs, spots = [], [], []
                for c, s, e in spans("v", ti):
                    if "blur" in c:
                        spots.append((c, frame(s), frame(e)))
                        continue
                    if "caption" in c:   # drawn by one ass filter per track, below
                        if e - s >= 0.01:
                            caps.append((c, s, e))
                        continue
                    a, b = frame(s), frame(e)
                    if b <= a:
                        continue
                    look = ((W, H), 0, 0) if cp(c, "blur_bg") else None if cp(c, "rotation") else (
                        self.fit_size(c, W, H), cp(c, "pos_x"), cp(c, "pos_y"))
                    if runs and look and runs[-1]["look"] == look and runs[-1]["end"] == a:
                        runs[-1]["clips"].append((c, s, e, b - a))
                        runs[-1]["end"] = b
                    else:
                        runs.append({"look": look, "start": a, "end": b, "clips": [(c, s, e, b - a)]})
                for run in runs:
                    alpha = any(self.see_through(c) for c, *_ in run["clips"])
                    names = []
                    for c, s, e, count in run["clips"]:
                        i, skip = source(c, s, e)
                        chain = self.video_chain(c, s, skip, count, W, H, fps, tb, alpha,
                                                 f"{n}_{len(names)}")
                        parts.append(f"[{i}:v]{chain}")
                        names.append(f"[s{n}_{len(names)}]")
                    if len(names) > 1:
                        for k, name in enumerate(names):
                            parts[k - len(names)] += name
                        parts.append(f"{''.join(names)}concat=n={len(names)}:v=1:a=0")
                    parts[-1] += f",settb={tb},setpts=N+{run['start']}[v{n}]"
                    # position is in frame pixels (Y up, like DaVinci); scaled for small previews
                    c, k = run["clips"][0][0], W / max(self.vw, 1)
                    px, py = run["look"][1:] if run["look"] else (cp(c, "pos_x"), cp(c, "pos_y"))
                    way, sx, sy = TRANSITIONS.get(cp(c, "trans_kind")), "", ""
                    if way and c.get("trans"):   # like slide_in()
                        rest = (f"pow(1-clip((t+{t0 - c['start']:.4f})/{min(c['trans'], c['dur']):.4f}"
                                f",0,1),3)")
                        sx, sy = (f"+{side}*{by}*{rest}" if by else "" for side, by in zip("WH", way))
                    parts.append(f"{vout}[v{n}]overlay=x='(W-w)/2+{px * k:.2f}{sx}':"
                                 f"y='(H-h)/2-{py * k:.2f}{sy}':eof_action=pass[o{n}]")
                    vout = f"[o{n}]"
                    n += 1
                for k, (c, a, b) in enumerate(spots):
                    spot = hidden_spot(c, self.vw, self.vh, W, H)
                    if not spot or b <= a:
                        continue
                    x, y, w, h, size = spot
                    on = f"enable='between(t,{(a - 0.5) / float(rate):.4f},{(b - 0.5) / float(rate):.4f})'"
                    if cp(c, "hide") == "Blur":   # 4:4:4: colours are blurred as far as brightness
                        how = f"format=yuv444p,avgblur={size}:{on},avgblur={size}:{on}"
                    else:
                        how = (f"format=yuv444p,scale={max(1, round(w / size))}:{max(1, round(h / size))}:flags=area,"
                               f"scale={w}:{h}:flags=neighbor")
                    t = f"{ti}_{k}"
                    parts += [f"{vout}split[ba{t}][bb{t}]",
                              f"[bb{t}]crop={w}:{h}:{x}:{y},{how},format=yuv420p[bc{t}]",
                              f"[ba{t}][bc{t}]overlay={x}:{y}:{on}[bd{t}]"]
                    vout = f"[bd{t}]"
                if caps:
                    ass, fonts = self.write_ass(caps, t0)
                    parts.append(f"{vout}ass=filename='{ff_path(ass)}':fontsdir='{ff_path(fonts)}'"
                                 f"[cap{ti}]")
                    vout = f"[cap{ti}]"
        if audio:
            labels, music = [], []   # music: tracks that get quieter while the others are loud

            def sample(t):
                return round((t - t0) * 48000)
            for ti, tr in enumerate(self.atracks):
                if self.track_off("a", ti):
                    continue
                runs = []
                for c, s, e in spans("a", ti):
                    a, b = sample(s), sample(e)
                    if b - a < 48:
                        continue
                    i, skip = source(c, s, e)
                    chain = (f"[{i}:a:{c.get('stream', 0)}]aresample=48000:async=1:first_pts=0,"
                             f"atrim=start={skip:.6f},asetpts=PTS-STARTPTS,aformat=sample_fmts=fltp:"
                             f"channel_layouts=stereo,{self.audio_chain(c, s, tails.get(c['id'], 0))}apad,"
                             f"atrim=end_sample={b - a}")
                    if runs and runs[-1]["end"] == a:
                        runs[-1]["chains"].append(chain)
                        runs[-1]["end"] = b
                    else:
                        runs.append({"start": a, "end": b, "chains": [chain]})
                for run in runs:
                    n = len(labels) + len(music)
                    if len(run["chains"]) > 1:
                        names = [f"[p{n}_{k}]" for k in range(len(run["chains"]))]
                        parts += [x + name for x, name in zip(run["chains"], names)]
                        parts.append(f"{''.join(names)}concat=n={len(names)}:v=0:a=1")
                    else:
                        parts.append(run["chains"][0])
                    parts[-1] += f",asetpts=N/SR/TB,adelay={run['start']}S:all=1[a{n}]"
                    (music if tr.get("duck") else labels).append(f"[a{n}]")
            def mix(names, out, then=""):
                """Adds up the sounds, over silence that sets the length."""
                parts.append(f"anullsrc=r=48000:cl=stereo,atrim=end_sample={max(1, sample(t1))}"
                             f"{out[:-1]}_]" if names else
                             f"anullsrc=r=48000:cl=stereo,atrim=end_sample={max(1, sample(t1))}{out}")
                if names:
                    parts.append(f"{out[:-1]}_]{''.join(names)}amix=inputs={len(names) + 1}:"
                                 f"duration=first:normalize=0{then}{out}")
            if music and labels:
                mix(labels, "[voice]")
                mix(music, "[music]")
                parts += ["[voice]asplit[voice1][voice2]", f"[music][voice2]{DUCK}[low]"]
                labels = ["[voice1]", "[low]"]
            mix(labels or music, "[amix]", "," + LIMIT)
            aout = "[amix]"
        return inputs, parts, vout, aout, len(seen)

    def before_it(self, c):
        """The clip that ends where this one starts, on the same track."""
        return next((o for o in self.clips if (o["kind"], o["track"]) == (c["kind"], c["track"])
                     and o is not c and "caption" not in o
                     and abs(o["start"] + o["dur"] - c["start"]) < 0.4 / max(self.pfps, 1)), None)

    def tails(self):
        """{clip id: seconds it goes on under the next clip, while that one comes in}."""
        out = {}
        for c in self.clips:
            if c.get("trans") and "caption" not in c:
                o = self.before_it(c)
                if o:
                    out[o["id"]] = min(c["trans"], c["dur"])
        return out

    def windows(self, t0, t1, fps, kinds="va", first=6, most=12):
        """Cuts t0..t1 into stretches that need only a few files open at a time (the first one
        fewer, so playback starts quickly), at whole frames counted from t0."""
        clips = sorted((c for c in self.clips if c["kind"] in kinds and "caption" not in c
                        and not self.offline(c)
                        and not self.track_off(c["kind"], c["track"])
                        and c["start"] < t1 and c["start"] + c["dur"] > t0),
                       key=lambda c: c["start"])
        out, a, limit = [], t0, first
        while a < t1 - 1e-6:
            clips = [c for c in clips if c["start"] + c["dur"] > a + 1e-6]
            b = max(clips[limit]["start"], a + 2.0) if len(clips) > limit else t1
            b = t0 + math.ceil((b - t0) * float(Fraction(fps)) - 1e-6) / float(Fraction(fps))
            if t1 - b < 1.0:
                b = t1
            out.append((a, b))
            a, limit = b, most
        return out

    def fit_size(self, c, W, H):
        """Size of a clip's picture (after its cropping) in a W x H render: fit, times its zoom.
        Worked out in the project's own size, so a clip that fills the frame also fills a small
        preview, whose shape is a pixel off."""
        iw, ih = (self.media.get(c["path"]) or {}).get("size") or (self.vw or W, self.vh or H)
        iw *= max(1 - (cp(c, "crop_l") + cp(c, "crop_r")) / 100, 0.02)
        ih *= max(1 - (cp(c, "crop_t") + cp(c, "crop_b")) / 100, 0.02)
        vw, vh = (self.vw, self.vh) if self.vw else (W, H)
        r = min(vw / iw, vh / ih) * cp(c, "zoom")
        return max(2, round(iw * r * W / vw / 2) * 2), max(2, round(ih * r * H / vh / 2) * 2)

    def see_through(self, c):
        """True when something under the clip can show through its picture."""
        return bool(cp(c, "opacity") < 100 or any(fades(c)) or not cp(c, "blur_bg") and (
            cp(c, "rotation") or (self.media.get(c["path"]) or {}).get("alpha")))

    def write_ass(self, caps, t0):
        """An .ass file with these caption clips, timed from t0, in frame pixels (libass scales
        it to the render size). Each clip's inspector settings become override tags. Returns
        (file, fonts folder); files are named by their content, so renders running at the same
        time never share a file that changes."""
        fs, bord = caption_style(self.vw, self.vh)
        fonts = CACHE_DIR / "fonts"
        lines, used = [], set()
        for c, s, e in caps:
            face = cap_font(c)
            used.add(face)
            # by full name ("Yu Gothic Medium"), so libass takes that exact face and not another
            # weight of the family; \b0 so it doesn't thicken a bold face again
            family, style = caption_font(fs, face).getname()
            full = family if style in (None, "", "Regular") else f"{family} {style}"
            x, y = self.vw / 2 + cp(c, "pos_x"), self.vh / 2 - cp(c, "pos_y")
            z = cp(c, "zoom") * 100
            anim = cp(c, "anim")
            base = (f"\\fn{full}\\b0\\an5"
                    f"\\fscx{z:.1f}\\fscy{z:.1f}\\bord{bord * cp(c, 'outline') / 100 * z / 100:.2f}")
            normal = ass_color(cp(c, "text_color"))
            base += f"\\1c{normal}\\3c{ass_color(cp(c, 'outline_color'))}"
            if cp(c, "rotation"):
                base += f"\\frz{-cp(c, 'rotation'):.2f}"   # libass turns counterclockwise
            if cp(c, "opacity") < 100:
                base += f"\\alpha&H{round(255 * (1 - cp(c, 'opacity') / 100)):02X}&"
            fi, fo = fades(c)
            # "\\n" in a text would become a line break; an invisible joiner in between stops that
            rows = [[w.replace("{", "(").replace("}", ")").replace("\\", "\\\u2060")
                     for w in line.split(" ")]
                    for line in caption_lines(shown_text(c), self.vw, self.vh, face)]
            # spoken-word highlight: one event per word, from its start to the next one's
            spans = [(s, e, None)]
            if cp(c, "highlight") or anim == "Word by word":
                cuts = [c["start"] + a - c["inp"] for a, _, _ in caption_words(c)]
                spans, prev = [], s
                for i, a in enumerate(cuts + [e]):
                    a = min(max(a, s), e)
                    if a > prev + 1e-3:   # a cut before s just moves the active word on
                        spans.append((prev, a, i - 1 if i else None))
                        prev = a
            hl = ass_color(hl_color(c))

            def fade(a, line=bord * cp(c, "outline") / 100 * z / 100):
                """Place, fade and movement of an event from a on; their times count from there.
                line = width of the outline."""
                t1, d = -round((a - c["start"]) * 1000), round(c["dur"] * 1000)
                tags = f"\\pos({x:.1f},{y:.1f})"
                t2 = t1 + round(SLIDE_SECS * 1000)
                if anim == "Slide up" and t2 > 0:
                    tags = f"\\move({x:.1f},{y + SLIDE_WAY * self.vh:.1f},{x:.1f},{y:.1f},{t1},{t2})"
                if anim == "Pop" and t1 > -200:
                    def size(k):
                        return f"\\fscx{z * k:.1f}\\fscy{z * k:.1f}" + (
                            f"\\bord{line * k:.2f}" if line else "")
                    # never "0" as the end: libass reads that as the end of the line
                    ta, tb = (t or 1 for t in (t1 + 120, t1 + 200))
                    tags += size(0.6) + f"\\t({t1},{ta},{size(1.1)})\\t({ta},{tb},{size(1.0)})"
                if not (fi or fo):
                    return tags
                return tags + (f"\\fade(255,0,255,{t1},{t1 + round(fi * 1000)},"
                        f"{t1 + d - round(fo * 1000)},{t1 + d})")
            if cp(c, "box"):   # one drawing under the text for the whole caption
                w, h = caption_size(c, self.vw, self.vh)
                see = 1 - cp(c, "box") / 100 * cp(c, "opacity") / 100
                tags = re.sub(r"\\\\(bord|1c|3c|alpha)[^\\\\]*", "", base)
                lines.append(f"Dialogue: 0,{ass_time(s - t0)},{ass_time(e - t0)},Cap,,0,0,0,,{{{tags}"
                             f"\\bord0\\1c{ass_color(cp(c, 'box_color'))}\\1a&H{round(255 * see):02X}&"
                             f"{fade(s, 0)}\\p1}}{ass_box(w, h, box_pad(fs)[2])}")
            for a, b, active in spans:
                tags = base + fade(a)
                out, n = [], 0
                for row in rows:
                    words = []
                    for w in row:
                        lit = n == active and cp(c, "highlight")
                        late = anim == "Word by word" and n == (0 if active is None else active + 1)
                        words.append(("{\\alpha&HFF&}" if late else "") +
                                     (f"{{\\1c{hl}}}{w}{{\\1c{normal}}}" if lit else w))
                        n += 1
                    out.append(" ".join(words))
                lines.append(f"Dialogue: 1,{ass_time(a - t0)},{ass_time(b - t0)},Cap,,0,0,0,,"
                             f"{{{tags}}}" + "\\N".join(out))
        data = ("[Script Info]\nScriptType: v4.00+\n"
                f"PlayResX: {self.vw}\nPlayResY: {self.vh}\nWrapStyle: 2\n"
                "ScaledBorderAndShadow: yes\n\n[V4+ Styles]\n"
                "Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, "
                "BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, "
                "BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n"
                f"Style: Cap,Arial,{fs},&H00FFFFFF,&H00FFFFFF,&H00000000,&H00000000,"
                f"-1,0,0,0,100,100,0,0,1,{bord},0,5,0,0,0,1\n\n[Events]\n"
                "Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n"
                + "\n".join(lines) + "\n")
        path = CACHE_DIR / f"cap_{hashlib.md5(data.encode('utf-8')).hexdigest()[:16]}.ass"
        try:
            for face in used:   # only the fonts in use, so libass starts fast
                src = Path(installed_fonts().get(face, ("",))[0])
                if src.name and not (fonts / src.name).exists():
                    fonts.mkdir(parents=True, exist_ok=True)
                    shutil.copy2(src, fonts / src.name)
            if not path.exists():
                CACHE_DIR.mkdir(parents=True, exist_ok=True)
                tmp = path.with_suffix(f".{threading.get_ident()}.tmp")
                tmp.write_text(data, encoding="utf-8")
                os.replace(tmp, path)
        except OSError:
            pass
        return path, fonts

    def video_chain(self, c, s, skip, count, W, H, fps, tb, alpha, tag):
        """Filters that turn one clip's file into exactly `count` frames from timeline time s on:
        speed, crop, flip, blurred background, fit * zoom, slow zoom, rotate, temperature, opacity,
        fades, other colours. The rgba path is only taken when a setting needs it, to keep playback
        fast. A file that ends early holds its last frame. tag = a name of its own for labels."""
        m, f = self.media[c["path"]], []
        if not m["image"]:
            # counted from where the clip starts, not from the first frame that was read: fps then
            # begins with the last frame before that point, also in a screen recording, which has
            # frames only when something moves
            f.append(f"setpts=(PTS-{skip:.6f}/TB)/{spd(c):.6f}")
            f.append(f"fps={fps}:start_time=0,tpad=stop_mode=clone:stop=-1,trim=end_frame={count}")
            if m.get("hdr"):
                f.append(HDR_TO_SDR)
        cl, cr, ct, cb = (cp(c, k) / 100 for k in ("crop_l", "crop_r", "crop_t", "crop_b"))
        if cl or cr or ct or cb:
            f.append(f"crop=w=iw*{max(1 - cl - cr, 0.02):.4f}:h=ih*{max(1 - ct - cb, 0.02):.4f}:"
                     f"x=iw*{cl:.4f}:y=ih*{ct:.4f}")
        if cp(c, "flip_h"):
            f.append("hflip")
        if cp(c, "flip_v"):
            f.append("vflip")
        w, h = self.fit_size(c, W, H)
        rot, op, zooms = math.radians(cp(c, "rotation")), cp(c, "opacity") / 100, cp(c, "slow_zoom")
        fi, fo = fades(c)
        first = round((s - c["start"]) * float(Fraction(fps)))   # frame of the clip this starts at
        matrix, to709 = m.get("matrix", "auto"), "out_color_matrix=bt709:out_range=tv"
        loop = f"loop=loop=-1:size=1:start=0,trim=end_frame={count}"
        if m["image"] and zooms:   # moves, so it can't be made once and repeated like others
            f.append(loop + f",settb={tb},setpts=N")
        own_bg = cp(c, "blur_bg")
        clear = m.get("alpha") or rot   # there are holes in the picture itself
        rgba = rot or cp(c, "temp") or op < 1 or fi or fo
        if own_bg:
            bw, bh = backdrop_size(W, H)
            f[-1:] = [(f[-1] + "," if f else "") + f"split[f{tag}][b{tag}];[b{tag}]"
                      f"scale={bw}:{bh}:force_original_aspect_ratio=increase:in_color_matrix={matrix}:"
                      f"{to709},crop={bw}:{bh},format=yuv444p,avgblur=5,lutyuv=y='(val-16)*0.65+16':"
                      f"u='(val-128)*0.65+128':v='(val-128)*0.65+128',scale={W}:{H},setsar=1"
                      f"[c{tag}];[f{tag}]null"]
        f.append(f"scale={w}:{h}:in_color_matrix={matrix}"
                 f"{'' if rgba and not zooms and not own_bg else ':' + to709},setsar=1")
        if zooms:
            rate, k = float(Fraction(fps)), zooms / 100
            at = f"min(1,(on-1+{(s - c['start']) * rate:.3f})/{c['dur'] * rate:.3f})"
            z = f"(1+{k:.4f}*{at})" if k > 0 else f"(1+{-k:.4f}*(1-{at}))"
            lo, hi = f"(0.5-0.5/{z})", f"(0.5+0.5/{z})"
            f.append(f"format={'yuva420p' if m.get('alpha') else 'yuv420p'},perspective=eval=frame:"
                     f"x0='W*{lo}':y0='H*{lo}':x1='W*{hi}':y1='H*{lo}':"
                     f"x2='W*{lo}':y2='H*{hi}':x3='W*{hi}':y3='H*{hi}'")
        if rot:
            f.append(f"format=rgba,rotate=a={rot:.5f}:c=none:ow=rotw({rot:.5f}):oh=roth({rot:.5f})")
        if own_bg:
            k = W / max(self.vw, 1)
            f.append((f"scale={to709}," if rot else "") +
                     f"format={'yuva420p' if clear else 'yuv420p'}[g{tag}];[c{tag}][g{tag}]overlay="
                     f"(W-w)/2+{cp(c, 'pos_x') * k:.2f}:(H-h)/2-{cp(c, 'pos_y') * k:.2f}")
        if rgba:
            f.append("format=rgba")
        if cp(c, "temp"):
            f.append("colorchannelmixer=rr={:.4f}:gg={:.4f}:bb={:.4f}".format(*warmth(c)))
        if op < 1:
            f.append(f"colorchannelmixer=aa={op:.3f}")
        if m["image"] and not zooms:   # decoded and scaled once, then repeated
            if not (fi or fo):
                f.append((f"scale={to709}," if rgba else "") +
                         f"format={'yuva420p' if alpha else 'yuv420p'}")
            f.append(loop)
        if fi or fo:   # fades run on clip time (fade can't start before 0)
            f.append(f"settb={tb},setpts=N+{first}")
        if fi:
            f.append(f"fade=t=in:st=0:d={fi:.3f}:alpha=1")
        if fo:
            f.append(f"fade=t=out:st={c['dur'] - fo:.3f}:d={fo:.3f}:alpha=1")
        if rgba:
            f.append(f"scale={to709}")
        f.append("format=yuva420p" if alpha else "format=yuv420p")
        k, sat, add = tone(c)
        if (k, sat, add) != (1, 1, 0):
            uv = f"'clip((val-128)*{sat:.4f}+128,16,240)'"
            f.append(f"lutyuv=y='clip((val-125.5)*{k:.4f}+{125.5 + add * 219:.3f},16,235)':u={uv}:v={uv}")
        return ",".join(f)

    def audio_chain(self, c, s, tail=0):
        """Speed, volume, pan and fades for one audio clip ('' or filters ending in a comma).
        tail = seconds it goes on, getting quieter, while the next clip comes in."""
        f = speed_filters(c)
        if cp(c, "clean"):
            f += CLEAN_VOICE
        volume = cp(c, "volume") + self.atracks[c["track"]].get("vol", 0)
        if volume:
            f.append(f"volume={volume:.2f}dB")
        pan = cp(c, "pan")
        if pan:
            f.append(f"pan=stereo|c0={min(1.0, 1 - pan):.3f}*c0|c1={min(1.0, 1 + pan):.3f}*c1")
        fi, fo = fades(c)
        if fi or fo or tail:   # on clip time, then back to 0 so adelay / amix line up as before
            f.append(f"asetpts=PTS-STARTPTS+{s - c['start']:.3f}/TB")
            if fi:
                f.append(f"afade=t=in:st=0:d={fi:.3f}")
            if fo:
                f.append(f"afade=t=out:st={c['dur'] - fo:.3f}:d={fo:.3f}")
            elif tail:
                f.append(f"afade=t=out:st={c['dur']:.3f}:d={tail:.3f}")
            f.append("asetpts=PTS-STARTPTS")
        return "".join(x + "," for x in f)

    def fps_str(self, fps):
        return f"{fps:.3f}".rstrip("0").rstrip(".")

    def preview_size(self):
        self.layout()
        return max(2, self.dw // 2 * 2), max(2, self.dh // 2 * 2)

    # ---------- still frames ----------
    def schedule_frame(self, delay=60):
        if not self.clips or self.player:
            return
        if self.after_id:
            self.root.after_cancel(self.after_id)
        self.after_id = self.root.after(delay, self.fetch_frame)

    def scrub_frame(self):
        """A still for a playhead that keeps moving: fetched right away, or as soon as the one on
        its way is there, so the picture follows the mouse instead of waiting for it to rest."""
        if not self.clips or self.player:
            return
        if self.still_busy:
            self.still_again = True
        else:
            if self.after_id:
                self.root.after_cancel(self.after_id)
            self.fetch_frame()

    # ---------- live preview ----------
    def visible_layers(self, t):
        """Visual clips under time t, bottom track first: what graph() overlays there."""
        tails, clips = self.tails(), sorted(self.clips, key=lambda c: c["start"])
        return [c for ti, tr in enumerate(self.vtracks) if not tr["hidden"]
                for c in clips if c["kind"] == "v" and c["track"] == ti
                and c["start"] <= t < c["start"] + c["dur"] + tails.get(c["id"], 0)
                and not self.offline(c)]

    def src_key(self, c, t):
        m = self.media[c["path"]]
        at = min(c["inp"] + (t - c["start"]) * spd(c), max((m["dur"] or 0) - 0.05, 0.0))
        return c["path"], 0.0 if m["image"] else round(at, 3)

    def live_preview(self):
        """Composites the preview frame in memory from cached source frames, following graph():
        crop, flip, fit * zoom, rotate, opacity and fades, then overlay at the position. Takes a
        few ms, so sliders update while they move. Returns False while a source frame loads."""
        if not self.clips or self.player:
            return False
        t = self.frame_t()
        W, H = self.preview_size()
        layers = self.visible_layers(t)
        missing = [c for c in layers if "caption" not in c and self.src_key(c, t) not in self.src_cache]
        if missing:
            self.live_wanted = True
            self.fetch_sources(missing, t, W, H)
            return False
        self.live_wanted = False
        out = Image.new("RGB", (W, H), "black")
        k = W / max(self.vw, 1)
        for c in layers:
            if "blur" in c:
                spot = hidden_spot(c, self.vw, self.vh, W, H)
                if spot:
                    hide_spot(out, spot, cp(c, "hide"))
                continue
            if "caption" in c:   # drawn with the export's font, size and outline
                word, how = active_word(c, t), cp(c, "anim")
                im = caption_image(c, self.vw, self.vh, k * cp(c, "zoom") * (
                    pop_size(t - c["start"]) if how == "Pop" else 1),
                    word if cp(c, "highlight") else None,
                    (0 if word is None else word + 1) if how == "Word by word" else None)
            else:
                im = self.src_cache[self.src_key(c, t)]
                cl, cr, ct, cb = (cp(c, x) / 100 for x in ("crop_l", "crop_r", "crop_t", "crop_b"))
                if cl or cr or ct or cb:
                    iw, ih = im.size
                    x0, y0 = round(iw * cl), round(ih * ct)
                    im = im.crop((x0, y0, max(x0 + 1, round(iw * (1 - cr))),
                                  max(y0 + 1, round(ih * (1 - cb)))))
                if cp(c, "flip_h"):
                    im = im.transpose(Image.FLIP_LEFT_RIGHT)
                if cp(c, "flip_v"):
                    im = im.transpose(Image.FLIP_TOP_BOTTOM)
                behind = backdrop(im, W, H) if cp(c, "blur_bg") else None
                i = zoom_inset(c, min((t - c["start"]) / max(c["dur"], 1e-6), 1.0))
                (iw, ih), size = im.size, self.fit_size(c, W, H)
                im = im.resize(size, Image.BILINEAR, box=(iw * i, ih * i, iw * (1 - i), ih * (1 - i)))
            place = (cp(c, "pos_x"), cp(c, "pos_y"))
            local = t - c["start"]
            away = slide_in(c, local)
            alpha = cp(c, "opacity") / 100
            fi, fo = fades(c)
            if fi and local < fi:
                alpha *= local / fi
            if fo and local > c["dur"] - fo:
                alpha *= max(0.0, (c["dur"] - local) / fo)
            rot, mask = cp(c, "rotation"), None
            if rot:   # FFmpeg's rotate turns clockwise for positive angles, PIL the other way
                im = im.convert("RGBA").rotate(-rot, resample=Image.BILINEAR, expand=True)
            if "caption" not in c:
                if behind:
                    behind.paste(im, (round((W - im.width) / 2 + place[0] * k),
                                      round((H - im.height) / 2 - place[1] * k)),
                                 im if im.mode == "RGBA" else None)
                    im, place = behind, (0, 0)
                im = tint(im, c)
            if rot or alpha < 1:
                im = im.convert("RGBA")
                if alpha < 1:
                    im.putalpha(im.getchannel("A").point(lambda v: int(v * alpha)))
                mask = im
            elif im.mode == "RGBA":
                mask = im
            out.paste(im, (round((W - im.width) / 2 + place[0] * k + away[0] * W),
                           round((H - im.height) / 2 - place[1] * k + away[1] * H)), mask)
        self.req += 1   # an FFmpeg frame still on its way has the old settings; drop it
        self.frame = out
        self.redraw()
        return True

    def fetch_sources(self, clips, t, W, H):
        """Decodes the untouched source frame of each clip at t (up to 2x the preview, so
        zooming in stays sharp) in the background."""
        todo = []
        for c in clips:
            if "caption" in c:
                continue
            key = self.src_key(c, t)
            if key not in self.src_pending and key not in self.src_cache:
                self.src_pending.add(key)
                m = self.media[c["path"]]
                todo.append((key, m["image"], f"{HDR_TO_SDR}," if m.get("hdr") else
                             f"scale=in_color_matrix={m.get('matrix', 'auto')},format=gbrp,"))
        if not todo:
            return
        bw, bh = W * 2, H * 2

        def work():
            for key, image, pre in todo:
                img = None
                if image:
                    try:
                        img = open_picture(key[0])
                        img.thumbnail((bw, bh))
                    except (OSError, ValueError):
                        pass
                else:
                    img = run_bmp(["ffmpeg", "-v", "error", "-ss", f"{key[1]:.3f}", "-i", key[0],
                                   "-frames:v", "1", "-vf",
                                   f"{pre}scale='min({bw},iw)':'min({bh},ih)':force_original_aspect_ratio="
                                   f"decrease", "-f", "image2pipe", "-c:v", "bmp", "-"])
                self.q.put(("src", key, img))
        threading.Thread(target=work, daemon=True).start()

    def prefetch_sources(self):
        """Warms the cache for the clips under the playhead, so the first slider move is live."""
        if self.clips and not self.player and self.sel:
            t = self.frame_t()
            W, H = self.preview_size()
            self.fetch_sources(self.visible_layers(t), t, W, H)

    def fetch_frame(self):
        self.after_id = None
        if not self.clips:
            return
        if not self.tdrag:   # not on every step of a scrub, that would double the work
            self.prefetch_sources()
        self.still_busy, self.still_again = True, False
        self.req += 1
        W, H = self.preview_size()
        t = self.frame_t()
        inputs, parts, vout, _, _ = self.graph(t, t + 1 / self.pfps, W, H, self.fps_str(self.pfps),
                                               audio=False)
        parts.append(f"{vout}format=rgb24[pv]")
        # one filter thread: for a single frame, starting a pool per filter takes longer than
        # the work (measured: 0.10 s instead of 0.54 s a still for 720p60, 0.19 / 0.30 for 1080p)
        cmd = (["ffmpeg", "-v", "error", "-filter_complex_threads", "1"] + inputs +
               ["-filter_complex", ";".join(parts), "-map", "[pv]", "-frames:v", "1",
                "-f", "image2pipe", "-c:v", "bmp", "-"])
        token = self.still_token = self.req

        def work():
            img = None
            try:
                img = run_bmp(cmd)
            finally:   # always answered, or scrubbing would wait for it forever
                self.q.put(("frame", token, img))
        threading.Thread(target=work, daemon=True).start()

    def poll(self):
        """Hands results from the background threads to the window. One bad message must not stop
        this: every still, thumbnail, export and caption arrives here."""
        try:
            while True:
                try:
                    msg = self.q.get_nowait()
                except queue.Empty:
                    break
                try:
                    self.on_message(msg[0], msg)
                except Exception:
                    self.on_error(*sys.exc_info())
            self.title_tick += 1
            if self.title_tick % 12 == 0:   # about twice a second
                self.update_title()
                if time.monotonic() - self.recovery_at > AUTOSAVE_SECS:
                    self.autosave()
        except Exception:
            self.on_error(*sys.exc_info())
        finally:
            self.root.after(40, self.poll)

    def on_message(self, kind, msg):
        if kind == "frame":
            _, token, img = msg
            if token == self.req and not self.player:
                if img is not None:
                    self.frame = img
                    self.redraw()
                elif self.clips:
                    self.status.config(text="The picture at this time could not be read. Is a file "
                                            "missing or damaged?")
            if token == self.still_token:
                self.still_busy = False
                if self.still_again and not self.player:
                    self.fetch_frame()
        elif kind == "dropinfo":
            if msg[2]:
                self.remember_media(msg[1], msg[2])
            if self.drop:   # the ghost clips get their real length
                self.draw_drop_layer()
        elif kind in ("thumbs", "peaks"):
            (self.thumbs if kind == "thumbs" else self.peaks)[msg[1]] = msg[2]
            self.draw_timeline()
        elif kind == "src":
            _, key, img = msg
            self.src_pending.discard(key)
            if img is not None:
                self.src_cache[key] = img
                while len(self.src_cache) > 12:   # oldest first; each one is a few MB
                    self.src_cache.pop(next(iter(self.src_cache)))
                if self.live_wanted:
                    self.live_preview()
        elif kind == "encoders":
            _, codecs, opus = msg
            if codecs:
                self.codecs, self.opus_enc = codecs, opus
            gpus = sorted({c[0].split("(")[1].rstrip(")") for c in codecs
                           if c[2] in HW_FAMILIES})
            if self.status.cget("text") == DETECTING:   # nothing more important there by now
                self.status.config(text="Ready" + (f"   ·   GPU encoding: {', '.join(gpus)}"
                                                   if gpus else "") +
                                   (f"   ·   {self.dnd_off}" if self.dnd_off else ""))
        elif kind == "cap":
            self.status.config(text=msg[1])
            if msg[2] is not None:
                self.progress(msg[2])
        elif kind == "volumes":
            if msg[1] == self.project_no:
                self.set_volumes(msg[2], msg[3])
        elif kind == "capclips":
            self.cap_found.append((msg[1], msg[2]))
        elif kind == "capdone":
            self.finish_captions(msg[1], msg[2])
        elif kind == "progress":
            self.progress(msg[1])
            self.export_done = done = msg[1]
            text, gone = f"Exporting...  {done:.0%}", time.monotonic() - self.export_t0
            if done > 0.02 and gone > 3:
                left = gone / done - gone
                text += (f"   ·   about {left / 60:.0f} min left" if left > 90 else
                         f"   ·   about {max(5, round(left / 5) * 5)} s left")
            self.status.config(text=text)
        elif kind == "done":
            self.finish_export(msg[1], msg[2])

    # ---------- playback ----------
    def toggle_play(self):
        if self.player:
            self.pause()
        else:
            self.rate = 1.0
            self.play()

    def faster(self, step):
        """L / J: plays faster or slower than normal, to look through long material. The first L
        only starts it."""
        rates = [0.5, 1.0, 1.5, 2.0, 4.0]
        if not self.player:
            if step < 0:
                self.step(-1)
                return
            self.rate = 1.0
        else:
            now = min(range(len(rates)), key=lambda i: abs(rates[i] - self.rate))
            self.rate = rates[min(max(now + step, 0), len(rates) - 1)]
            self.pause()
        self.play()
        self.status.config(text=f"Playing at {self.rate:g}x speed   ·   L faster, J slower, K stops"
                           if self.rate != 1 else "")

    def play(self):
        if not self.clips or self.player:
            return
        rs, re = self.render_range()
        loop = self.loop.get()
        end = re if loop else self.tl_end()
        if loop and not (rs <= self.cur < re - 0.05):
            self.cur = rs
        if self.cur >= end - 0.05:
            self.cur = 0.0
        if end - self.cur < 0.05:
            return
        W, H = self.preview_size()
        # played faster: fewer frames per second of timeline, shown just as quickly
        fps_s = self.fps_str(min(self.pfps, PREVIEW_FPS_CAP) / self.rate)
        vcmds = []
        for a, b in self.windows(self.cur, end, fps_s, "v"):
            inputs, parts, vout, _, _ = self.graph(a, b, W, H, fps_s, audio=False)
            vcmds.append(["ffmpeg", "-v", "error"] + inputs +
                         ["-filter_complex", ";".join(parts + [f"{vout}format=rgb24[pv]"]),
                          "-map", "[pv]", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        self.play_end = end
        self.player = Player(vcmds, self.sound_cmds(min(self.cur + SOUND_LEAD * self.rate, end), end),
                             (W, H), float(fps_s) * self.rate, self.pvol.get())
        self.play_from, self.shown, self.t0 = self.cur, 0, None
        self.play_btn.config(text=ICON["pause"])
        self.tick()

    def sound_cmds(self, start, end, preview=True):
        """ffmpeg commands that mix the timeline's audio from start to end as raw 48 kHz stereo,
        one after another (see windows()); None when there is nothing to hear."""
        if preview and self.mute.get() or not any(
                c["kind"] == "a" and not self.track_off("a", c["track"])
                and c["start"] < end and c["start"] + c["dur"] > start for c in self.clips):
            return None
        out = []
        for a, b in self.windows(start, end, "100", "a", 12, 24):
            # up to a second of run-up, thrown away: what depends on the sound before (ducking, the
            # limiter) then goes on where the previous stretch stopped
            lead = min(a, 1.0)
            inputs, parts, _, aout, _ = self.graph(a - lead, b, 2, 2, "30", video=False)
            if lead:
                parts.append(f"{aout}atrim=start_sample={round(lead * 48000)},"
                             f"asetpts=PTS-STARTPTS[cut]")
                aout = "[cut]"
            if preview and self.rate != 1:   # same pitch; exactly as long as the picture
                n = round((b - a) * 48000 / self.rate)
                parts.append(f"{aout}atempo={self.rate:g},apad,atrim=end_sample={n}[fast]")
                aout = "[fast]"
            out.append(["ffmpeg", "-v", "error"] + inputs +
                       ["-filter_complex", ";".join(parts), "-map", aout, "-f", "s16le", "-"])
        return out

    def set_pvol(self, v):
        self.pvol.set(round(min(max(v, 0), 100)))
        self.draw_pvol()
        self.on_pvol()

    def draw_pvol(self):
        c, v = self.vol_cv, self.pvol.get()
        c.delete("all")
        x = 7 + 50 * v / 100
        c.create_line(7, 12, 57, 12, fill=BORDER, width=4, capstyle="round")
        if v:
            c.create_line(7, 12, x, 12, fill=ACCENT, width=4, capstyle="round")
        c.create_oval(x - 6, 6, x + 6, 18, fill="white", outline=ACCENT, width=2)

    def on_pvol(self):
        """Volume slider: saved, and applied to the running sound once the slider rests."""
        if self.vol_job:
            self.root.after_cancel(self.vol_job)
        self.vol_job = self.root.after(250, self.apply_pvol)

    def apply_pvol(self):
        self.vol_job = None
        self.settings["preview_volume"] = round(self.pvol.get())
        save_settings(self.settings)
        if self.player:
            # the new sound starts a little ahead, as ffplay needs a moment to open the device
            t = min(self.cur + SOUND_LEAD * self.rate, self.play_end)
            self.player.set_sound(self.sound_cmds(t, self.play_end), self.pvol.get())

    def pause(self):
        if self.tick_id:
            self.root.after_cancel(self.tick_id)
            self.tick_id = None
        if self.player:
            self.player.stop()
            self.player = None
            self.play_btn.config(text=ICON["play"])
            self.redraw()

    def restart_if_playing(self):
        if self.player:
            self.pause()
            self.play()
        else:
            self.schedule_frame()

    def tick(self):
        self.tick_id = None
        p = self.player
        if not p:
            return
        latest, ended = None, False
        due = 1 if self.t0 is None else int((time.perf_counter() - self.t0) * p.fps) + 1
        while self.shown < due:
            try:
                d = p.frames.get_nowait()
            except queue.Empty:
                break
            if d is None:
                ended = True
                break
            latest = d
            self.shown += 1
            if self.t0 is None:
                self.t0 = p.first_at or time.perf_counter()
        if latest is not None:
            self.frame = Image.frombuffer("RGB", (p.w, p.h), latest, "raw", "RGB", 0, 1)
            self.cur = min(self.tl_end(), self.play_from + (self.shown - 1) * self.rate / p.fps)
            self.redraw()
            self.follow_playhead()
            self.update_time()
        if ended:
            self.pause()
            if not self.shown:   # nothing came: don't try again and again
                log_error("playback: " + p.error())
                self.status.config(text="This part could not be played   ·   " +
                                        (p.error().splitlines() or ["FFmpeg gave no picture"])[-1][:120])
                return
            if self.loop.get():
                self.cur = self.render_range()[0]
                self.play()
            return
        self.tick_id = self.root.after(5, self.tick)

    def seek(self, t):
        if not self.clips:
            return
        playing = self.player is not None
        if playing:
            self.pause()
        self.cur = max(t, 0.0)   # anywhere, also past the last clip (the preview is black there)
        self.update_time()
        self.draw_playhead()
        if playing:
            self.play()
        elif self.tdrag:
            self.scrub_frame()
        else:
            self.schedule_frame()

    def step(self, secs):
        self.seek(self.cur + secs)
        self.follow_playhead()

    def step_frames(self, n):
        """, and . : exactly onto the next / previous frame of the project."""
        self.pause()
        self.seek((round(self.cur * self.pfps) + n) / self.pfps)
        self.follow_playhead()

    def goto_cut(self, way):
        """Up / Down: the nearest clip start / end (or mark) before or after the playhead."""
        pts = {0.0} | {m for m in (self.mark_in, self.mark_out) if m is not None}
        pts |= {m[0] for m in self.markers}
        for c in self.clips:
            pts |= {c["start"], c["start"] + c["dur"]}
        pts = [p for p in pts if (p - self.cur) * way > 0.002]
        if pts:
            self.seek(min(pts, key=lambda p: abs(p - self.cur)))
            self.follow_playhead()

    def type_time(self):
        """G or a click on the time: type where to go, like 1:23.5, 83, or +5 / -5 from here."""
        if not self.clips:
            return
        lbl = self.time_lbl
        en = tk.Entry(lbl.master, bg=FIELD, fg=FG, insertbackground=FG, relief="flat",
                      font=("Consolas", 10), highlightthickness=1, highlightcolor=ACCENT,
                      highlightbackground=ACCENT)
        en.insert(0, fmt_time(self.cur))
        en.select_range(0, "end")
        en.place(in_=lbl, x=0, y=0, relwidth=1, relheight=1)
        en.focus_set()

        def done(go):
            if not en.winfo_exists():
                return
            t = parse_time(en.get(), self.cur) if go else None
            en.unbind("<FocusOut>")
            en.destroy()
            self.root.focus_set()
            if t is not None:
                self.seek(t)
                self.follow_playhead()
        en.bind("<Return>", lambda e: done(True))
        en.bind("<KP_Enter>", lambda e: done(True))
        en.bind("<Escape>", lambda e: done(False))
        en.bind("<FocusOut>", lambda e: done(False))

    # ---------- files ----------
    def open_video(self, path):
        """Starts a new, untitled project with this media file."""
        if self.clips and not messagebox.askyesno(
                "q-edit", "Start a new project with this file?\n"
                               "(Use Import media to add it to the current one.)"):
            return
        if not self.confirm_discard():
            return
        self.reset_project()
        self.add_media([path])
        self.undo_stack.clear()
        self.redo_stack.clear()

    def offline(self, c):
        """True for a clip whose file was not found."""
        return bool(self.media[c["path"]].get("offline"))

    def replace_files(self, names):
        """Points clips at other files: names = {old path: new path}. Cuts and settings stay."""
        before, done = self.snapshot(), 0
        self.pause()
        for old, new in names.items():
            m = self.load_media(new)
            if not m:
                continue
            for c in self.clips:
                if c["path"] != old or "caption" in c or not (m["video"] if c["kind"] == "v"
                                                              else c.get("stream", 0) < astreams(m)):
                    continue
                c["path"] = new
                done += 1
                if not m["image"]:   # a shorter file: the clip can't go past its end
                    c["inp"] = min(c["inp"], max(0.0, m["dur"] - MIN_CLIP * spd(c)))
                    c["dur"] = min(c["dur"], (m["dur"] - c["inp"]) / spd(c))
        self.commit(before)
        return done

    def replace_media(self, c):
        """Right-click > Replace file: another file for this clip and all others that use it."""
        old = c["path"]
        new = filedialog.askopenfilename(title=f"Replace {Path(old).name} with",
                                         initialdir=self.last_dir, filetypes=MEDIA_TYPES)
        if not new or os.path.normcase(os.path.abspath(new)) == os.path.normcase(old):
            return
        n = self.replace_files({old: str(Path(new))})
        self.status.config(text=f"{Path(new).name} is now in {n} clip{'' if n == 1 else 's'}" if n else
                           f"{Path(new).name} has no {'picture' if c['kind'] == 'v' else 'sound'}")

    def find_missing(self):
        """Asks for a folder and looks there (and in the folders inside) for the missing files."""
        lost = sorted({c["path"] for c in self.clips if self.offline(c)})
        if not lost:
            messagebox.showinfo("Find missing files", "Every file of this project is there.")
            return
        folder = filedialog.askdirectory(title=f"Where is {Path(lost[0]).name}?",
                                         initialdir=self.last_dir)
        if not folder:
            return
        want, found, seen = {Path(p).name.lower(): p for p in lost}, {}, 0
        for root, dirs, files in os.walk(folder):
            for f in files:
                old = want.get(f.lower())
                if old and old not in found:
                    found[old] = str(Path(root) / f)
            seen += len(files)
            if len(found) == len(lost) or seen > 200000:
                break
        if found:
            self.replace_files(found)
        left = len(lost) - len(found)
        self.status.config(text=f"Found {len(found)} of {len(lost)} missing files"
                                + ("" if left else "   ·   save the project to keep this"))

    def load_media(self, path, bad=None):
        """A file's probe, read if it is new. Unreadable: None and a message, or, with a list
        `bad`, its name goes there so one message can name them all."""
        if path in self.media:
            return self.media[path]
        self.status.config(text=f"Loading {Path(path).name}...")
        self.root.update_idletasks()
        m = read_media(path)
        if not m:
            if bad is None:
                messagebox.showerror("q-edit", f"{Path(path).name} could not be read as a video, "
                                               f"picture or sound.")
            else:
                bad.append(Path(path).name)
            return None
        self.remember_media(path, m)
        return m

    def add_voice(self, path, at, skip):
        """A finished recording goes on a free audio track, from its second `skip` on."""
        path = str(path)
        m = self.load_media(path)
        dur = (m["dur"] or 0) - skip if m else 0
        if dur < 0.1:
            self.status.config(text="Nothing was recorded")
            return
        before = self.snapshot()
        track = next((i for i in range(len(self.atracks)) if not self.locked("a", i) and not any(
            c["kind"] == "a" and c["track"] == i and c["start"] < at + dur and c["start"] + c["dur"] > at
            for c in self.clips)), len(self.atracks))
        while len(self.atracks) <= track:
            self.atracks.append({"muted": False})
        self.atracks[track].setdefault("name", "Voice")
        c = {"id": self.new_id(), "kind": "a", "track": track, "path": path, "start": at, "inp": skip,
             "dur": dur, "link": None}
        self.clips.append(c)
        self.sel, self.insp_focus, self.insp_kind = {c["id"]}, c["id"], "a"
        self.cur = at
        self.commit(before)
        self.status.config(text="Recorded   ·   Space plays it, Ctrl+Z takes it back   ·   “Clean up voice” on "
                                "the right removes noise")

    def remember_media(self, path, m):
        """Caches a probe and reads the clip's thumbnails / waveform in the background."""
        if path in self.media:
            return
        self.media[path] = m

        def work():
            with MEDIA_JOBS:
                if m["video"]:
                    self.q.put(("thumbs", path, saved_thumbs(path, m)))
                for k in range(astreams(m)):   # waveforms are keyed (path, audio stream)
                    self.q.put(("peaks", (path, k), saved_peaks(path, k)))
        threading.Thread(target=work, daemon=True).start()

    def add_media(self, paths=None, drop=None):
        """Puts media on the timeline. Without drop: appended at the end of V1/A1 (or the tracks of
        the selected clip). drop = (time, track index): placed there one after another, over
        whatever is in the way, like a drop in any editor; missing tracks are created."""
        if paths is None:
            paths = filedialog.askopenfilenames(initialdir=self.last_dir, filetypes=MEDIA_TYPES)
        if not paths:
            return
        for path in [p for p in paths if Path(p).suffix.lower() in SUB_EXT]:
            self.import_subtitles(path)
        paths = [p for p in paths if Path(p).suffix.lower() not in SUB_EXT]
        if not paths:
            return
        self.pause()
        before = self.snapshot()
        was_empty = not self.clips
        chosen = [c for c in self.clips if c["id"] in self.sel]
        vt = next((c["track"] for c in chosen if c["kind"] == "v" and "caption" not in c), 0)
        at = next((c["track"] for c in chosen if c["kind"] == "a"), 0)
        if drop:
            if self.refuse_locked((("v", drop[1]), ("a", drop[1]))):
                return
            vt = at = drop[1]
            cursor = 0.0 if was_empty else max(drop[0], 0.0)
        added, bad, sound_at, trimmed = [], [], None, False
        for path in paths:
            path = str(Path(path))   # one spelling: C:\\ from a drop, C:/ from the dialog
            m = self.load_media(path, bad)
            if not m:
                continue
            self.last_dir = str(Path(path).parent)
            if not self.vw and m["video"]:
                img = None if m["image"] else grab_frame(path, 0)
                size = m["size"] if m["image"] else (img.size if img else None)
                if not size:
                    bad.append(Path(path).name)
                    continue
                self.vw, self.vh = size
                self.crop = [0.0, 0.0, float(self.vw), float(self.vh)]
                self.apply_ratio()
            # the first real video sets the project's frame rate (export "Source"), whether or
            # not the frame size was picked already in the Projects window
            if m["video"] and not m["image"] and not self.has_video() and not self.fps_fixed:
                self.pfps = m["fps"]

            def end_of(kind, i):
                return max((c["start"] + c["dur"] for c in self.clips
                            if (c["kind"], c["track"]) == (kind, i)), default=0.0)
            dur = IMAGE_DUR if m["image"] else m["dur"]
            if drop:
                start = cursor
                cursor += dur
            else:
                start = max([end_of("v", vt) if m["video"] else 0.0] +
                            [end_of("a", at + k) for k in range(astreams(m))])
            # a file with several audio streams (game + mic, ...) gets one audio clip per stream on
            # tracks An, An+1, ..., all linked to its video
            parts = ([("v", vt, None)] if m["video"] else []) + \
                [("a", at + k, k) for k in range(astreams(m))]
            fade = None
            shown = max((c["start"] + c["dur"] for c in self.clips if c["kind"] == "v"
                         and "caption" not in c), default=0.0)
            if not drop and not m["video"] and shown:
                # sound added to a video goes under it, from the playhead on, on a track with room
                if sound_at is None:
                    sound_at = self.cur if self.cur < shown - 0.5 else 0.0
                start = sound_at
                if start < shown - 0.5 and start + dur > shown + 0.1:   # not on after the picture
                    dur, trimmed = shown - start, True
                    fade = min(1.5, dur / 4)
                sound_at = start + dur
                free = next((i for i in range(len(self.atracks) + 1) if not any(
                    c["kind"] == "a" and c["track"] == i and c["start"] < start + dur - 1e-6
                    and c["start"] + c["dur"] > start + 1e-6 for c in self.clips)), 0)
                parts = [("a", free + k, k) for k in range(astreams(m))]
            link = self.new_id() if len(parts) > 1 else None
            for kind, track, stream in parts:
                while len(self.tracks(kind)) <= track:
                    self.tracks(kind).append({"hidden": False} if kind == "v" else {"muted": False})
                c = {"id": self.new_id(), "kind": kind, "track": track, "path": path,
                     "start": start, "inp": 0.0, "dur": dur, "link": link}
                if stream:
                    c["stream"] = stream
                if fade:
                    c["fade_out"] = round(fade, 2)
                if drop:
                    self.clear_range(kind, track, start, start + dur, set(added))
                self.clips.append(c)
                added.append(c["id"])
        if bad:
            messagebox.showerror("Import", "These files could not be read as a video, picture or "
                                           "sound:\n\n" + "\n".join(bad[:15]))
        if not added:
            self.status.config(text="Nothing was imported")
            return
        if not self.vw:
            self.vw, self.vh = 1920, 1080
            self.crop = [0.0, 0.0, 1920.0, 1080.0]
            self.apply_ratio()
        self.sel.clear()
        if was_empty:
            self.cur = 0.0
        self.apply_fills()
        self.commit(before)
        if was_empty:
            self.zoom_fit()
        bars = next((c for c in self.clips if c["id"] in added and c["kind"] == "v" and max(
            self.vw / self.clip_geom(c)[2], self.vh / self.clip_geom(c)[3]) > 1.2
            and not (self.media[c["path"]] or {}).get("image")), None)
        self.status.config(text="The sound was cut to the length of the video. Drag its end for more"
                           if trimmed else "This video has another shape than the project: click it, then "
                           "pick Fill or Blurred background on the right" if bars else
                           f"{len(self.clips)} clips on timeline   ·   {self.vw}x{self.vh}   ·   "
                           f"{self.pfps:.2f} fps   ·   {fmt_time(self.tl_end())}")
        self.redraw()

    # ---------- drag and drop from Explorer ----------
    def setup_dnd(self):
        # said in the status bar, since a missing package otherwise just looks like a broken drop
        self.dnd_off = (f"drag & drop off: run  py -{sys.version_info[0]}.{sys.version_info[1]} -m pip install tkinterdnd2"
                        if TkinterDnD is None else "drag & drop off: tkdnd failed to load")
        if TkinterDnD is None:
            return
        try:
            TkinterDnD._require(self.root)
        except (tk.TclError, RuntimeError):
            return
        self.dnd_off = None
        # every widget in the window takes drops (a plain tk.Tk root has no dnd methods);
        # the mouse position, not the widget, decides what a drop does
        todo = list(self.root.winfo_children())
        while todo:
            w = todo.pop()
            todo += w.winfo_children()
            if isinstance(w, tk.Menu) or not hasattr(w, "drop_target_register"):
                continue
            w.drop_target_register(DND_FILES)
            for ev in ("<<DropEnter>>", "<<DropPosition>>"):
                w.dnd_bind(ev, self.on_drop_move)
            w.dnd_bind("<<DropLeave>>", self.on_drop_leave)
            w.dnd_bind("<<Drop>>", self.on_drop)

    def over_timeline(self, e):
        w = self.root.winfo_containing(e.x_root, e.y_root)
        return w is not None and str(w) == str(self.tl)

    def drop_paths(self, data):
        """Media files in a drop; folders give the media files inside them."""
        out = []
        for p in self.root.tk.splitlist(data or ""):
            p = Path(p)
            if p.is_dir():
                out += sorted(str(f) for f in p.iterdir() if f.suffix.lower() in MEDIA_EXT)
            elif p.suffix.lower() in MEDIA_EXT:
                out.append(str(p))
        return out

    def drop_dur(self, path):
        m = self.media.get(path)
        if not m:
            return 3.0   # still being read
        return IMAGE_DUR if m["image"] else m["dur"]

    def on_drop_move(self, e):
        timeline = self.over_timeline(e)
        if self.export_proc:
            return "refuse_drop"
        if not self.drop or (e.data and e.data != self.drop["key"]):
            paths = self.drop_paths(e.data)
            self.drop = {"key": e.data, "paths": paths, "target": None, "kind": "v"}
            todo = [p for p in paths if p not in self.media]
            if todo:   # read durations in the background so the ghost clips get their real length
                threading.Thread(target=lambda: [self.q.put(("dropinfo", p, read_media(p)))
                                                 for p in todo], daemon=True).start()
        paths = self.drop["paths"]
        # Windows often sends the file list only with the drop itself, so an empty list while
        # dragging is normal; refusing it would block the drop. Refuse only non-media files.
        if e.data and not paths:
            return "refuse_drop"
        # this runs for every mouse move of the drag: only redraw the ghost clips, and only
        # when where they'd land actually changed
        n = (f"{len(paths)} files" if len(paths) > 1 else Path(paths[0]).name) if paths else "files"
        old = (self.drop["target"], self.drop["kind"])
        if not timeline or not self.clips:
            self.drop["target"] = None
            text = f"Drop to add {n} to the end of the timeline"
        else:
            x = e.x_root - self.tl.winfo_rootx()
            y = e.y_root - self.tl.winfo_rooty()
            rows = self.rows()
            r = self.row_at(y) or (rows[0] if y < RULER_H else rows[-1])
            t = max(0.0, self.x2t(max(x, HEAD_W)))
            total = sum(self.drop_dur(p) for p in paths)
            # onto a cut, else onto a frame; both so sub-pixel moves cause no redraw
            snap = self.snap_delta((t, t + total), ())
            t = max(0.0, t + snap if snap else self.on_frame(round(t * self.pps) / self.pps))
            self.drop.update(target=(t, r[1]), kind=r[0])
            text = f"Drop to place {n} at {fmt_time(t)} on V{r[1] + 1} / A{r[1] + 1}"
        if self.status.cget("text") != text:
            self.status.config(text=text)
        if (self.drop["target"], self.drop["kind"]) != old:
            self.draw_drop_layer()
        return "copy"

    def on_drop_leave(self, e):
        self.drop = None
        self.status.config(text="Ready")
        self.tl.delete("drop")

    def on_drop(self, e):
        timeline = self.over_timeline(e)
        paths = self.drop_paths(e.data)
        target = self.drop and self.drop.get("target") if timeline else None
        self.drop = None
        self.tl.delete("drop")
        if not paths or self.export_proc:
            return "refuse_drop"
        # add after the drop returns, so Explorer isn't kept waiting while files are read
        self.root.after(10, lambda: self.add_media(paths, drop=target))
        return "copy"

    # ---------- crop ----------
    def get_ratio(self):
        try:
            size = parse_size(self.outsize.get())
        except ValueError:
            size = None
        if size:
            return size[0] / size[1]
        return RATIOS[self.ratio.get()]

    def pick_ratio(self):
        new, before = self.ratio.get(), self.snapshot()
        before = before[:3] + (before[3][:4] + (self.ratio_was,) + before[3][5:],)
        self.ratio_was = new
        self.apply_ratio()
        self.add_undo(before)

    def on_outsize(self):
        try:
            if parse_size(self.outsize.get()):
                self.apply_ratio()
                return
        except ValueError:
            pass
        self.redraw()

    def output_dims(self):
        try:
            size = parse_size(self.outsize.get())
        except ValueError:
            size = None
        if size:
            return size
        return max(2, int(self.crop[2]) // 2 * 2), max(2, int(self.crop[3]) // 2 * 2)

    def apply_ratio(self):
        if not self.vw:
            return
        r = self.get_ratio()
        if r is None:
            self.redraw()
            return
        if self.vw / self.vh > r:
            h = self.vh
            w = h * r
        else:
            w = self.vw
            h = w / r
        self.crop = [(self.vw - w) / 2, (self.vh - h) / 2, w, h]
        self.redraw()

    # ---------- transform on the preview ----------
    def preview_target(self):
        """The selected visual clip under the playhead (it gets the on-screen handles)."""
        if self.player or not self.clips:
            return None
        t = self.frame_t()
        sel = [c for c in self.visible_layers(t) if c["id"] in self.sel]
        if not sel:
            return None
        return next((c for c in sel if c["id"] == self.insp_focus), sel[-1])

    def clip_geom(self, c):
        """(center x, center y, width, height, rotation) of a visual clip in frame pixels,
        placed the way graph() places it."""
        if "blur" in c:
            z = cp(c, "zoom") / 100
            return (self.vw / 2 + cp(c, "pos_x"), self.vh / 2 - cp(c, "pos_y"),
                    cp(c, "box_w") * self.vw * z, cp(c, "box_h") * self.vh * z, 0.0)
        if "caption" in c:
            w, h = caption_size(c, self.vw, self.vh)
            z = cp(c, "zoom")
            return (self.vw / 2 + cp(c, "pos_x"), self.vh / 2 - cp(c, "pos_y"), w * z, h * z,
                    cp(c, "rotation"))
        m = self.media.get(c["path"]) or {}
        iw, ih = m.get("size") or (self.vw, self.vh)
        iw *= max(1 - (cp(c, "crop_l") + cp(c, "crop_r")) / 100, 0.02)
        ih *= max(1 - (cp(c, "crop_t") + cp(c, "crop_b")) / 100, 0.02)
        z = cp(c, "zoom")
        r = min(self.vw * z / iw, self.vh * z / ih)
        return (self.vw / 2 + cp(c, "pos_x"), self.vh / 2 - cp(c, "pos_y"), iw * r, ih * r,
                cp(c, "rotation"))

    def clip_corners(self, c):
        cx, cy, w, h, rot = self.clip_geom(c)
        a = math.radians(rot)   # FFmpeg rotates clockwise on screen for positive angles
        ca, sa = math.cos(a), math.sin(a)
        return [self.to_cv(cx + x * ca - y * sa, cy + x * sa + y * ca)
                for x, y in ((-w / 2, -h / 2), (w / 2, -h / 2), (w / 2, h / 2), (-w / 2, h / 2))]

    def in_clip(self, c, ex, ey):
        cx, cy, w, h, rot = self.clip_geom(c)
        sx, sy = self.to_src(ex, ey)
        a = -math.radians(rot)
        dx, dy = sx - cx, sy - cy
        x, y = dx * math.cos(a) - dy * math.sin(a), dx * math.sin(a) + dy * math.cos(a)
        return abs(x) <= w / 2 and abs(y) <= h / 2

    def hit(self, ex, ey):
        """What a click on the preview grabs (nothing in fullscreen). While cropping: the crop box's corners (resize) or the
        box itself (move). Else the selected clip's corners (scale) or the topmost clip's picture
        under the mouse (move)."""
        if self.full:
            return None, None
        if self.crop_on:
            x, y, w, h = self.crop
            for sx, sy, ax, ay in ((x, y, x + w, y + h), (x + w, y, x, y + h),
                                   (x, y + h, x + w, y), (x + w, y + h, x, y)):
                px, py = self.to_cv(sx, sy)
                if abs(ex - px) <= HANDLE + 5 and abs(ey - py) <= HANDLE + 5:
                    return "resize", (ax, ay)
            (x1, y1), (x2, y2) = self.to_cv(x, y), self.to_cv(x + w, y + h)
            return ("move" if x1 - 5 <= ex <= x2 + 5 and y1 - 5 <= ey <= y2 + 5 else None), None
        tgt = self.preview_target()
        if tgt:
            for px, py in self.clip_corners(tgt):
                if abs(ex - px) <= HANDLE + 3 and abs(ey - py) <= HANDLE + 3:
                    return "scale", tgt
        # the topmost clip under the mouse, even when another one is selected: a selected clip
        # underneath (often the full-frame video) must not swallow clicks on what's on top
        if not self.player and self.clips:
            t = self.frame_t()
            for c in reversed(self.visible_layers(t)):
                if self.in_clip(c, ex, ey):
                    return "clip", c
        return None, None

    def on_hover(self, e):
        if not self.clips and not self.crop_on:
            self.cv.config(cursor="hand2")
            if not self.empty_hover:
                self.empty_hover = True
                self.redraw()
            return
        if not self.vw or self.drag:
            return
        kind, _ = self.hit(e.x, e.y)
        self.cv.config(cursor={"resize": "crosshair", "move": "fleur", "clip": "fleur",
                               "scale": "sizing"}.get(kind, ""))

    def on_press(self, e):
        SlideField.finish()
        self.root.focus_set()
        if not self.clips and not self.crop_on:
            self.add_media()
            return
        if not self.vw:
            return
        if self.full:
            self.toggle_play()
            return
        kind, obj = self.hit(e.x, e.y)
        sx, sy = self.to_src(e.x, e.y)
        if kind in ("clip", "scale"):
            c = obj
            if c["id"] not in self.sel:
                self.insp_commit()
                self.sel = set(self.linked(c))
                click = None
            else:   # one of several: a click picks it, a drag moves them all
                click = self.linked(c)
            self.insp_focus, self.insp_kind = c["id"], self.ikind(c)
            self.draw_timeline()
            movers = [x for x in self.clips if x["id"] in self.sel and x["kind"] == "v"]
            cx, cy = self.clip_geom(c)[:2]
            self.drag = {"mode": kind, "sx": sx, "sy": sy, "moved": False, "center": (cx, cy),
                         "click": click if kind == "clip" else None,
                         "d0": max(math.hypot(sx - cx, sy - cy), 1.0), "before": self.snapshot(),
                         "orig": {x["id"]: (cp(x, "pos_x"), cp(x, "pos_y"), cp(x, "zoom"))
                                  for x in movers}}
            self.prefetch_sources()
            self.redraw()
        elif kind:
            self.drag = {"mode": kind, "anchor": obj, "sx": sx, "sy": sy, "crop": list(self.crop),
                         "before": self.snapshot()}

    def on_drag(self, e):
        d = self.drag
        if not d:
            return
        sx, sy = self.to_src(e.x, e.y)
        dx, dy = sx - d["sx"], sy - d["sy"]
        if d["mode"] in ("clip", "scale"):
            if not d["moved"] and abs(dx) * self.s < 3 and abs(dy) * self.s < 3:
                return
            d["moved"] = True
            free = e.state & 0x1   # Shift: no snapping
            cx, cy = d["center"]
            for i, (px, py, z) in d["orig"].items():
                c = self.by_id(i)
                if d["mode"] == "clip":
                    nx, ny = px + dx, py - dy
                    if not free:   # snaps to the center lines
                        nx = 0.0 if abs(nx) < 8 / self.s else nx
                        ny = 0.0 if abs(ny) < 8 / self.s else ny
                    self.set_prop(c, "pos_x", round(nx))
                    self.set_prop(c, "pos_y", round(ny))
                else:
                    nz = min(max(z * math.hypot(sx - cx, sy - cy) / d["d0"], 0.05), 8.0)
                    if not free and abs(nz - 1.0) < 0.02:
                        nz = 1.0
                    self.set_prop(c, "zoom", round(nz, 3))
            self.refresh_inspector()
            self.queue_live()
            return
        if d["mode"] == "move":
            oc = d["crop"]
            self.crop[0] = min(max(oc[0] + dx, 0), self.vw - oc[2])
            self.crop[1] = min(max(oc[1] + dy, 0), self.vh - oc[3])
        elif d["mode"] == "resize":
            self.resize_crop(d["anchor"], sx, sy)
        self.redraw()

    def on_release(self, e):
        d, self.drag = self.drag, None
        if d and d["mode"] in ("clip", "scale") and d["moved"]:
            self.commit(d["before"])
            self.refresh_inspector(force=True)
        elif d and d.get("click") and self.sel != d["click"]:
            self.select(d["click"])
        elif d:
            if d["mode"] in ("move", "resize"):
                self.add_undo(d["before"])
            self.redraw()

    def resize_crop(self, anchor, sx, sy):
        ax, ay = anchor
        sx = min(max(sx, 0), self.vw)
        sy = min(max(sy, 0), self.vh)
        # to the side of the fixed corner where the mouse is, if there is any room
        right = self.vw - ax >= MIN_CROP if sx >= ax else ax < MIN_CROP
        down = self.vh - ay >= MIN_CROP if sy >= ay else ay < MIN_CROP
        maxw = self.vw - ax if right else ax
        maxh = self.vh - ay if down else ay
        w, h = abs(sx - ax), abs(sy - ay)
        r = self.get_ratio()
        if r:
            if w / r > h:
                h = w / r
            else:
                w = h * r
            w = max(w, MIN_CROP)
            h = w / r
            if w > maxw:
                w, h = maxw, maxw / r
            if h > maxh:
                h, w = maxh, maxh * r
        else:
            w = min(max(w, MIN_CROP), maxw)
            h = min(max(h, MIN_CROP), maxh)
        self.crop = [ax if right else ax - w, ay if down else ay - h, w, h]

    # ---------- in / out marks ----------
    def set_start(self):
        if not self.clips:
            return
        self.mark_in = self.cur
        if self.mark_out is not None and self.mark_out <= self.cur:
            self.mark_out = None
        self.update_range()
        self.draw_timeline()

    def set_end(self):
        if not self.clips:
            return
        self.mark_out = self.cur
        if self.mark_in is not None and self.mark_in >= self.cur:
            self.mark_in = None
        self.update_range()
        self.draw_timeline()

    def clear_marks(self):
        self.mark_in = self.mark_out = None
        self.update_range()
        self.draw_timeline()

    # ---------- markers ----------
    def marker_at(self, t, slack):
        """The marker nearest to t, at most slack seconds away."""
        m = min(self.markers, key=lambda m: abs(m[0] - t), default=None)
        return m if m and abs(m[0] - t) <= slack else None

    def add_marker(self, t=None):
        """M: a marker at the playhead, also while playing; on a marker: its name."""
        if not self.clips:
            return
        t = self.on_frame(self.cur if t is None else t)
        m = self.marker_at(t, 0.5 / self.pfps)
        if m:
            self.name_marker(m)
            return
        before = self.snapshot()
        self.markers = sorted(self.markers + [[t, ""]])
        self.commit(before)
        self.status.config(text="Marker set   ·   M again (or a double click on it) gives it a name")

    def name_marker(self, m):
        self.pause()
        t = m[0]
        name = simpledialog.askstring("Marker", "Name of this marker:", initialvalue=m[1],
                                      parent=self.root)
        if name is not None:
            before = self.snapshot()
            self.markers = [[a, name.strip() if a == t else b] for a, b in self.markers]
            self.commit(before)

    def drop_markers(self, t=None):
        """Deletes the marker at t, or all of them."""
        before = self.snapshot()
        self.markers = [m for m in self.markers if t is not None and m[0] != t]
        self.commit(before)

    def chapters(self):
        """The markers as chapters for a YouTube description, counted from the in mark."""
        rs, re = self.render_range()
        marks = [(m[0] - rs, m[1]) for m in self.markers if rs - 1e-6 <= m[0] < re]
        if marks and marks[0][0] >= 0.5:
            marks.insert(0, (0.0, "Start"))

        def stamp(t):
            h, m, s = int(t) // 3600, int(t) // 60 % 60, int(t) % 60
            return f"{h}:{m:02d}:{s:02d}" if h else f"{m}:{s:02d}"
        return "\n".join(f"{stamp(t)} {name or f'Part {n}'}" for n, (t, name) in enumerate(marks, 1))

    def copy_chapters(self):
        text = self.chapters()
        if not text:
            messagebox.showinfo("Chapters", "Set markers where the chapters start: put the playhead there "
                                            "and press M. Press M again to give one a name.")
            return
        self.root.clipboard_clear()
        self.root.clipboard_append(text)
        n = text.count("\n") + 1
        self.status.config(text=f"{n} chapters copied. Paste them into the description of the video" +
                           ("   ·   YouTube needs at least 3" if n < 3 else ""))

    # ---------- auto captions ----------
    # ---------- auto captions ----------
    def caption_sources(self):
        """Selected clips with sound to caption: one per linked group (a video and its audio
        streams); a lone audio clip captions its own stream."""
        out, links = [], set()
        for c in self.clips:
            if c["id"] not in self.sel or "caption" in c:
                continue
            m = self.media.get(c["path"]) or {}
            if not m.get("audio") or m.get("image"):
                continue
            if c["link"]:
                if c["link"] in links:
                    continue
                links.add(c["link"])
            out.append(c)
        return out

    def auto_captions(self):
        clips = self.caption_sources()
        if not clips:
            messagebox.showinfo("Auto captions", "Select a video or audio clip with sound first.")
            return
        if self.cap_proc is not None:
            messagebox.showinfo("Auto captions", "Captions are being made already.")
            return
        if not whisper_exe():
            messagebox.showerror("Auto captions", "whisper-cli was not found. Reinstall q-edit, "
                                 "or put whisper.cpp's whisper-cli.exe on PATH.")
            return
        self.pause()
        CaptionDialog(self, clips)

    def start_captions(self, clips, lang, model, max_chars):
        jobs = [dict(c) for c in clips]
        self.cap_found, self.cap_project = [], self.project_no
        self.cap_proc = False   # running (a Popen while whisper works)
        self.cap_cancel = False
        self.cap_btn.pack(side="left", padx=(0, 10), before=self.status)
        self.progress(0)
        threading.Thread(target=self.run_captions, args=(jobs, lang, model, max_chars),
                         daemon=True).start()

    def progress(self, part):
        """The bar in the status bar: part 0-1 done, None = nothing is running (hidden)."""
        if part is not None:
            self.prog["value"] = part * 100
        if (part is not None) != self.prog_shown:
            self.prog_shown = part is not None
            if self.prog_shown:
                self.prog.pack(side="left", before=self.status, padx=(0, 10))
            else:
                self.prog.pack_forget()

    def cancel_captions(self):
        self.cap_cancel = True
        if self.cap_proc:
            try:
                self.cap_proc.kill()
            except OSError:
                pass

    def run_captions(self, jobs, lang, model, max_chars):
        """Background thread: download the model if needed, then per clip: its sound as 16 kHz
        WAV -> whisper-cli (word timestamps as JSON) -> captions on timeline time."""
        def say(text, frac=None):
            self.q.put(("cap", text, frac))
        try:
            path = MODELS_DIR / model
            if not path.exists():
                MODELS_DIR.mkdir(parents=True, exist_ok=True)
                part = path.with_suffix(".part")
                with urllib.request.urlopen(MODEL_URL + model, timeout=30) as r, open(part, "wb") as f:
                    total, got = int(r.headers.get("Content-Length") or 0), 0
                    while True:
                        if self.cap_cancel:
                            raise InterruptedError
                        block = r.read(1 << 20)
                        if not block:
                            break
                        f.write(block)
                        got += len(block)
                        say(f"Downloading the speech model...  {got / 1048576:.0f} / "
                            f"{total / 1048576:.0f} MB", got / total if total else None)
                if total and got != total:
                    raise OSError("the download was cut off")
                os.replace(part, path)
            CACHE_DIR.mkdir(parents=True, exist_ok=True)
            wav = CACHE_DIR / f"captions_{os.getpid()}.wav"
            out = CACHE_DIR / f"captions_{os.getpid()}"

            # whisper-cli can't read a path with letters like ő or é (a user name), so it works in
            # the cache folder and gets relative names
            def near(p):
                try:
                    return os.path.relpath(p, CACHE_DIR)
                except ValueError:
                    return str(p)
            for n, c in enumerate(jobs):
                if self.cap_cancel:
                    raise InterruptedError
                name = Path(c["path"]).name
                say(f"Captions {n + 1}/{len(jobs)}: reading the sound of {name}...", 0)
                k = spd(c)
                r = subprocess.run(["ffmpeg", "-y", "-v", "error", "-ss", f"{c['inp']:.3f}",
                                    "-t", f"{c['dur'] * k:.3f}", "-i", c["path"],
                                    "-map", f"0:a:{c.get('stream', 0)}", "-ac", "1",
                                    "-af", "aresample=16000:async=1:first_pts=0",
                                    "-c:a", "pcm_s16le", str(wav)], capture_output=True, text=True,
                                   encoding="utf-8", errors="replace", creationflags=NOWIN)
                if r.returncode:
                    raise OSError(r.stderr.strip()[-300:] or "FFmpeg could not read the sound")
                say(f"Captions {n + 1}/{len(jobs)}: listening to {name}...", 0)
                try:
                    os.remove(out.with_suffix(".json"))
                except OSError:
                    pass
                # GPU first (the Vulkan backend next to whisper-cli: AMD, NVIDIA, Intel); if
                # that fails (old driver, no GPU memory) the same run goes again on the CPU
                for gpu in ([True, False] if self.cap_gpu is not False else [False]):
                    where = "GPU" if gpu else "CPU"
                    self.cap_proc = subprocess.Popen(
                        [whisper_exe(), "-m", near(path), "-f", near(wav), "-l", lang, "-ojf",
                         "-of", near(out), "-dtw", DTW_PRESETS.get(model, "large.v3.turbo"),
                         "-nfa", "-sns", "-pp",   # DTW word times need flash attention off
                         "-t", str(max(2, (os.cpu_count() or 4) - 2))] + ([] if gpu else ["-ng"]),
                        stdout=subprocess.DEVNULL, stderr=subprocess.PIPE,
                        stdin=subprocess.DEVNULL, creationflags=BGWIN, text=True,
                        encoding="utf-8", errors="replace", cwd=CACHE_DIR)
                    tail, dev = [], ""
                    for line in self.cap_proc.stderr:
                        if "ggml_vulkan: 0 = " in line:   # the card's name
                            dev = line.split("= ", 1)[1].split(" (")[0].split(" |")[0].strip()
                        if gpu and "whisper_backend_init_gpu: using" in line:
                            where = f"GPU ({dev})" if dev else "GPU"
                        m = re.search(r"progress\s*=\s*(\d+)%", line)
                        if m:
                            say(f"Captions {n + 1}/{len(jobs)}: listening to {name} on the "
                                f"{where}...  {m.group(1)}%", int(m.group(1)) / 100)
                        elif line.strip():
                            tail = (tail + [line.strip()])[-4:]
                    rc = self.cap_proc.wait()
                    if self.cap_cancel:
                        raise InterruptedError
                    if not rc:
                        self.cap_gpu = gpu and where.startswith("GPU")
                        break
                    if gpu:
                        say(f"Captions {n + 1}/{len(jobs)}: the GPU failed, using the CPU...", 0)
                if rc:
                    raise OSError("whisper failed: " + " ".join(tail)[-300:])
                data = json.loads(out.with_suffix(".json").read_text(encoding="utf-8",
                                                                      errors="replace"))
                say(f"Captions {n + 1}/{len(jobs)}: checking the timing of every word...", 1)
                sents = whisper_sentences(data, audio_envelope(wav))
                keep = self.check_sentences(sents, lang, wav, path, say, f"{n + 1}/{len(jobs)}")
                words = []
                for sent, ok in zip(sents, keep):
                    for a, b, w in sent[3] if ok else []:
                        if not re.fullmatch(r"[\[(].*[\])]|[♪♫\s]+", w):   # [BLANK_AUDIO], (music)
                            words.append((c["start"] + a / k, c["start"] + b / k, w))
                end = c["start"] + c["dur"]
                caps = [(a, min(b, end), t, ws) for a, b, t, ws in group_words(words, max_chars)
                        if a < end]
                self.q.put(("capclips", c, caps))
            self.q.put(("capdone", True, ""))
        except InterruptedError:
            self.q.put(("capdone", False, ""))
        except Exception as e:   # whatever it is: without an answer captions would stay "busy"
            log_error("captions: " + traceback.format_exc())
            self.q.put(("capdone", False, str(e) or e.__class__.__name__))

    def check_sentences(self, sents, lang, wav, model, say, job):
        """Which sentences to keep: not the ones made up over silence, and with a language
        picked, only that language. Each doubtful sentence's own sound is checked by whisper's
        language detection (all in one run), plus what its words look like."""
        keep = [loud for *_, loud in sents]
        if lang not in ("en", "hu"):
            return keep
        other = "hu" if lang == "en" else "en"
        doubt = []
        for i, (a, b, text, ws, loud) in enumerate(sents):
            if not keep[i]:
                continue
            said = text_language(text)
            if said == other:
                keep[i] = False
            elif b - a >= 0.8 and len(ws) >= 2 and (
                    self.cap_gpu or said is None or lang == "en"):
                doubt.append(i)   # on the CPU only the ones the words don't settle
        if not doubt:
            return keep
        say(f"Captions {job}: checking the language of {len(doubt)} sentences...", None)
        files = []
        try:
            with wave.open(str(wav)) as w:
                rate, frames = w.getframerate(), w.readframes(w.getnframes())
            for n, i in enumerate(doubt):
                a, b = sents[i][0], sents[i][1]
                f = CACHE_DIR / f"captions_sentence{n}.wav"
                with wave.open(str(f), "wb") as o:
                    o.setnchannels(1)
                    o.setsampwidth(2)
                    o.setframerate(rate)
                    o.writeframes(frames[int(a * rate) * 2:int(b * rate) * 2])
                files.append(f)
            self.cap_proc = subprocess.Popen(
                [whisper_exe(), "-m", os.path.relpath(model, CACHE_DIR), "-l", "auto", "-dl"] +
                [x for f in files for x in ("-f", f.name)] + ([] if self.cap_gpu else ["-ng"]),
                stdout=subprocess.PIPE, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL,
                creationflags=BGWIN, text=True, encoding="utf-8", errors="replace", cwd=CACHE_DIR)
            found = re.findall(r"auto-detected language: (\w+) \(p = ([\d.]+)\)",
                               self.cap_proc.communicate()[0])
        except OSError:
            found = []
        if self.cap_cancel:
            raise InterruptedError
        for i, (code, prob) in zip(doubt, found):
            text = sents[i][2]
            hu_text = any(ch in HU_LETTERS for ch in text.lower())
            if code != lang and float(prob) >= (0.7 if lang == "en" else 0.6) and not (
                    lang == "hu" and hu_text):
                keep[i] = False
        return keep

    def caption_media(self):
        """Caption clips point at a small transparent picture, so everything that handles image
        clips (moving, trimming, saving, templates) handles them; the text is drawn by graph()."""
        path = CACHE_DIR / "caption.png"
        if not path.exists():
            CACHE_DIR.mkdir(parents=True, exist_ok=True)
            Image.new("RGBA", (16, 16), (0, 0, 0, 0)).save(path)
        path = str(path)
        if path not in self.media:
            self.media[path] = {"dur": IMAGE_DUR, "fps": 30.0, "audio": False, "video": True,
                                "image": True, "size": (16, 16)}
            self.thumbs[path] = (0, [])
        return path

    def where_now(self, src, t):
        """Where the moment of src's file that was at time t is on the timeline now: the clip may
        have been moved, trimmed, cut or sped up since. (time, speed factor) or None."""
        at = src["inp"] + (t - src["start"]) * spd(src)
        same = [c for c in self.clips if c["path"] == src["path"] and c["kind"] == src["kind"]
                and c.get("stream", 0) == src.get("stream", 0)
                and c["inp"] - 1e-3 <= at < c["inp"] + c["dur"] * spd(c)]
        c = next((c for c in same if c["id"] == src["id"]), same[0] if same else None)
        return (c["start"] + (at - c["inp"]) / spd(c), spd(src) / spd(c)) if c else None

    def add_captions(self, found, look=None):
        """Puts captions on a new video track at the top, as one undo step: found = [(the clip
        they were made from or None, [(start, end, text, words)])]."""
        caps = []
        for src, items in found:
            for a, b, text, ws in items:
                now, k = (self.where_now(src, a) or (None, 1)) if src else (a, 1)
                if now is not None:
                    caps.append([now, now + (b - a) * k, text,
                                 [[round((wa - a) * k, 3), round((wb - a) * k, 3), w] for wa, wb, w in ws]])
        if not caps:
            return 0
        before = self.snapshot()
        if not self.vw:
            self.set_frame((1920, 1080))
        path = self.caption_media()
        look = look or self.settings.get("caption_look") or {}
        first, ends, new = len(self.vtracks), [], []
        caps.sort(key=lambda c: c[0])
        for a, b, text, words in caps:   # two people at once: a second track
            k = next((k for k, e in enumerate(ends) if a >= e - 0.05), len(ends))
            if k == len(ends):
                ends.append(0.0)
                self.vtracks.append({"hidden": False})
            a = max(a, ends[k])
            ends[k] = b = max(b, a + MIN_CLIP)
            c = {"id": self.new_id(), "kind": "v", "track": first + k, "path": path, "start": a,
                 "inp": 0.0, "dur": b - a, "link": None, "caption": text, "words": words,
                 "pos_y": float(round(self.vh * look.get("y", CAPTION_POS)))}
            for key in TEXT_LOOK + ("zoom",):
                if type(look.get(key)) is type(CLIP_DEFAULTS[key]):
                    self.set_prop(c, key, look[key])
            new.append(c)
        self.clips += new
        self.sel = {c["id"] for c in new}
        self.insp_focus, self.insp_kind = new[0]["id"], "c"
        self.commit(before)
        return len(new)

    def import_subtitles(self, path):
        """An .srt / .vtt file becomes captions at the times it says."""
        try:
            caps = parse_subtitles(path)
        except OSError:
            caps = []
        if not self.add_captions([(None, [(a, b, t, []) for a, b, t in caps])]):
            messagebox.showerror("Import", f"No subtitles were found in {Path(path).name}.")
            return
        self.status.config(text=f"{len(caps)} captions from {Path(path).name}")

    def caption_list(self):
        """The captions in order of time; only if there are none, the typed texts."""
        caps = [c for c in self.clips if self.ikind(c) == "c"]
        return sorted([c for c in caps if "words" in c] or caps, key=lambda c: (c["start"], c["track"]))

    def export_subtitles(self, path=None):
        """Captions > Export captions: an .srt for YouTube and other players, from the in mark on."""
        rs, re = self.render_range()
        caps = [(max(c["start"], rs) - rs, min(c["start"] + c["dur"], re) - rs, shown_text(c))
                for c in self.caption_list() if c["start"] < re and c["start"] + c["dur"] > rs]
        if not caps:
            messagebox.showinfo("Export captions", "There are no captions. Make some with Captions > Auto "
                                                   "captions, or import an .srt file.")
            return False
        path = path or filedialog.asksaveasfilename(
            title="Export captions", defaultextension=".srt", filetypes=[("Subtitles", "*.srt")],
            initialdir=self.export_dir(),
            initialfile=self.export_name(Path(self.first_file() or "video").stem) + ".srt")
        if not path:
            return False
        try:
            Path(path).write_text(srt_text(caps), encoding="utf-8", newline="\r\n")
        except OSError as e:
            messagebox.showerror("Export captions", f"The file could not be saved:\n{e}")
            return False
        self.status.config(text=f"Saved {len(caps)} captions as {Path(path).name}")
        return True

    def edit_captions(self):
        if not self.caption_list():
            messagebox.showinfo("Edit captions", "There are no captions or texts yet.")
            return
        CaptionsWindow(self)

    def put_over(self, at, track, dur=IMAGE_DUR):
        """A new clip without a file for something drawn over the videos: `dur` s long at the playhead
        (or `at`), on that track or, when there is no room, on the lowest one that is above every
        video under it and free there (a new top track if none is)."""
        self.pause()
        if not self.vw:
            self.set_frame((1920, 1080))
        start = self.cur if at is None else at
        end = start + dur

        def busy(i):
            return self.locked("v", i) or any(
                c["kind"] == "v" and c["track"] == i and c["start"] < end - 1e-6
                and c["start"] + c["dur"] > start + 1e-6 for c in self.clips)
        if track is None or busy(track):
            under = [c["track"] for c in self.clips if c["kind"] == "v" and "caption" not in c
                     and c["start"] < end and c["start"] + c["dur"] > start]
            track = next((i for i in range(max(under, default=-1) + 1, len(self.vtracks))
                          if not busy(i)), len(self.vtracks))
        while len(self.vtracks) <= track:
            self.vtracks.append({"hidden": False})
        return {"id": self.new_id(), "kind": "v", "track": track, "path": self.caption_media(),
                "start": start, "inp": 0.0, "dur": dur, "link": None}

    def add_blur(self, at=None, track=None):
        """Add > Blur box: hides a part of the picture, for as long as the video under it."""
        t = self.cur if at is None else at
        under = [c["start"] + c["dur"] - t for c in self.clips if self.ikind(c) == "v"
                 and c["start"] <= t < c["start"] + c["dur"]]
        before = self.snapshot()
        c = dict(self.put_over(at, track, max(max(under, default=IMAGE_DUR), 0.5)), caption="Blur box",
                 blur=True)
        self.clips.append(c)
        self.sel = {c["id"]}
        self.insp_focus, self.insp_kind = c["id"], "b"
        self.commit(before)
        self.refresh_inspector(force=True)
        self.schedule_frame()
        self.status.config(text="Blur box added   ·   drag it over what should be hidden; its corners "
                                "make it bigger")

    def add_text(self, at=None, track=None, look=None):
        """A text element: a caption clip (same renderer, inspector and font) typed by hand,
        IMAGE_DUR long at the playhead (or `at`), centred, on the lowest video track that is
        above every video under it and free there (a new top track if none is)."""
        before = self.snapshot()
        c = dict(self.put_over(at, track), caption="Text", highlight=False)
        self.clips.append(c)
        self.sel = {c["id"]}
        self.insp_focus, self.insp_kind = c["id"], "c"
        self.commit(before)

        def type_now():   # ready to type over "Text"
            self.refresh_inspector(force=True)
            self.cap_text.focus_set()
            self.cap_text.tag_add("sel", "1.0", "end-1c")
            self.cap_text.mark_set("insert", "end-1c")
        self.root.after_idle(type_now)
        self.status.config(text="Text added   ·   type in the Caption box, drag it in the preview")

    def finish_captions(self, ok, err):
        found, self.cap_found = self.cap_found, []
        if self.cap_project != self.project_no:   # another project was opened meanwhile
            found, ok, err = [], False, ""
        n = self.add_captions(found) if ok or err else 0   # also what was done before a failure
        self.cap_proc = None
        self.cap_btn.pack_forget()
        self.progress(None)
        if ok:
            self.status.config(text=f"{n} captions made   ·   click one to fix its text or change its "
                                    f"look" if n else "No speech was found")
        elif err:
            self.status.config(text="Captions failed")
            messagebox.showerror("Auto captions", err)
        else:
            self.status.config(text="Captions cancelled")

    # ---------- export ----------
    def export_key(self):
        """Ctrl+E: never cancels a running export, unlike the button."""
        if self.export_proc:
            self.status.config(text="An export is already running")
        else:
            self.export()

    def export(self):
        if self.export_proc:
            self.cancelled = True
            self.export_proc.stop()
            return
        if not self.clips:
            messagebox.showinfo("q-edit", "Open a video first.")
            return
        if self.render_len() < 0.1:
            messagebox.showerror("q-edit", "The range to export is too short. "
                                                "Check the in / out marks.")
            return
        try:
            parse_size(self.outsize.get())
        except ValueError:
            messagebox.showerror("q-edit", "Output size must look like 1080x1920, or be blank.")
            return
        self.pause()
        ExportDialog(self)

    def export_dir(self):
        """The folder of the last export, while it still exists."""
        d = self.settings.get("export_dir")
        return d if d and os.path.isdir(d) else self.last_dir

    def export_name(self, stem):
        """The name offered for an export: the project's, else the first clip's."""
        return Path(self.project_path).stem if self.project_path else f"{stem}_edited"

    def first_file(self):
        """The earliest clip's file (not a caption's), for suggesting names. None = no media."""
        real = [c for c in self.clips if "caption" not in c]
        real.sort(key=lambda c: (not self.is_video(c), c["start"]))
        return real[0]["path"] if real else None

    def uses_file(self, path):
        """True when a clip on the timeline (or in the undo history's media) is this very file."""
        for p in {c["path"] for c in self.clips} | set(self.media):
            try:
                if os.path.samefile(p, path):
                    return True
            except OSError:
                continue
        return False

    def export_plan(self, out, settings, codec, kbps):
        """What run_export() has to run: {"cmd": the encoder, "length": seconds} and, for a
        timeline with many cuts, "pictures" and "sound" commands that feed it."""
        x, y, w, h = self.crop
        cw, ch = max(2, int(w) // 2 * 2), max(2, int(h) // 2 * 2)
        W, H = (self.vw + 1) // 2 * 2, (self.vh + 1) // 2 * 2
        cx = max(0, min(int(round(x)), W - cw))
        cy = max(0, min(int(round(y)), H - ch))
        rs, re = self.render_range()
        length = re - rs
        container = settings["container"]
        audio = AUDIO[settings["audio"]] if self.any_audio() else "none"
        fps = settings["fps"] if settings["fps"] != "Source" else self.fps_str(self.pfps)

        ow, oh = self.output_dims()
        finish = f"crop={cw}:{ch}:{cx}:{cy}"
        if container == "gif":
            ow, oh = self.gif_size()
            if settings["fps"] == "Source" and self.pfps > GIF_FPS:
                fps = str(GIF_FPS)
        if (ow, oh) != (cw, ch):
            finish += f",scale={ow}:{oh}"
        finish += ",setsar=1"
        head = ["ffmpeg", "-y", "-v", "error", "-nostats", "-progress", "pipe:1"]
        encode = video_args(codec, settings["speed"], settings["mode"], settings["quality"],
                            kbps, container) + audio_args(audio, settings["abr"], self.opus_enc)
        if container in ("mp4", "mov"):
            encode += ["-movflags", "+faststart"]
        plan = {"out": out, "length": length, "sound": None, "pictures": None}
        if container in SOUND_ONLY:
            plan["sound"] = self.sound_cmds(rs, re, preview=False)
            plan["mix"] = str(CACHE_DIR / f"export_{os.getpid()}.flac")
            args = SOUND_ONLY[container]
            plan["cmd"] = head + ["-i", plan["mix"]] + args + (
                [f"{settings['abr']}k"] if args[-1] == "-b:a" else []) + [out]
            return plan
        gif = ""
        if container == "gif":   # its 256 colours are picked for this very video
            audio, encode = "none", ["-loop", "0"]
            gif = (",split[g1][g2];[g1]palettegen=stats_mode=diff[gp];"
                   "[g2][gp]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle")
        windows = self.windows(rs, re, fps, "v", 24, 24)
        if len(windows) == 1:
            inputs, parts, vout, aout, _ = self.graph(rs, re, W, H, fps, audio=audio != "none")
            parts.append(f"{vout}{finish}{gif}[out]")
            plan["cmd"] = head + inputs + ["-filter_complex", ";".join(parts), "-map", "[out]"] + \
                (["-map", aout] if audio != "none" else []) + encode + [out]
            return plan
        # many cuts: rendered a stretch at a time into one encoder, as opening hundreds of files
        # at once would take gigabytes of memory; the sound is mixed to a temporary file first
        plan["pictures"], plan["frames"] = [], 0
        for a, b in windows:
            inputs, parts, vout, _, _ = self.graph(a, b, W, H, fps, audio=False)
            parts.append(f"{vout}{finish},format=yuv420p[out]")
            plan["pictures"].append(["ffmpeg", "-v", "error"] + inputs +
                                    ["-filter_complex", ";".join(parts), "-map", "[out]",
                                     "-f", "rawvideo", "-"])
            plan["frames"] += max(1, round((b - a) * float(Fraction(fps))))
        plan["frame_bytes"] = ow * oh * 3 // 2
        plan["cmd"] = head + ["-f", "rawvideo", "-pix_fmt", "yuv420p", "-s", f"{ow}x{oh}",
                              "-r", fps, "-i", "-"]
        if audio != "none":
            plan["sound"] = self.sound_cmds(rs, re, preview=False)
            plan["mix"] = str(CACHE_DIR / f"export_{os.getpid()}.flac")
            plan["cmd"] += ["-i", plan["mix"], "-map", "0:v", "-map", "1:a"]
        plan["cmd"] += (["-filter_complex", "[0:v]null" + gif] if gif else []) + encode + [out]
        return plan

    def gif_size(self):
        """Output size of a GIF: the typed one, else shrunk to GIF_SIDE."""
        w, h = self.output_dims()
        k = min(1.0, GIF_SIDE / max(w, h)) if not self.outsize.get().strip() else 1.0
        return max(2, round(w * k / 2) * 2), max(2, round(h * k / 2) * 2)

    def save_frame(self, path=None):
        """File > Save frame as picture: the frame at the playhead, as the export shows it."""
        if not self.clips:
            messagebox.showinfo("q-edit", "Open a video first.")
            return False
        self.pause()
        at = fmt_time(self.cur).replace(":", ".")
        path = path or filedialog.asksaveasfilename(
            title="Save frame as picture", defaultextension=".png", initialdir=self.export_dir(),
            initialfile=f"{self.export_name(Path(self.first_file() or 'video').stem)} {at}.png",
            filetypes=[("PNG", "*.png"), ("JPEG", "*.jpg")])
        if not path:
            return False
        t, (W, H) = self.frame_t(), ((self.vw + 1) // 2 * 2, (self.vh + 1) // 2 * 2)
        x, y, w, h = self.crop
        ow, oh = self.output_dims()
        inputs, parts, vout, _, _ = self.graph(t, t + 1 / self.pfps, W, H, self.fps_str(self.pfps),
                                               audio=False)
        parts.append(f"{vout}crop={max(2, int(w))}:{max(2, int(h))}:{int(x)}:{int(y)},"
                     f"scale={ow}:{oh},setsar=1[out]")
        r = subprocess.run(["ffmpeg", "-y", "-v", "error"] + inputs +
                           ["-filter_complex", ";".join(parts), "-map", "[out]", "-frames:v", "1",
                            "-update", "1", "-q:v", "2", path],
                           capture_output=True, text=True, encoding="utf-8", errors="replace",
                           creationflags=NOWIN)
        if r.returncode:
            messagebox.showerror("Save frame", r.stderr.strip()[-400:] or "The frame could not be saved.")
            return False
        self.export_out = path
        self.show_done(f"Saved {Path(path).name}")
        return True

    def show_done(self, text):
        """Says what was saved, with buttons to look at it."""
        self.status.config(text=text)
        self.done_box.pack(side="left", after=self.status)

    def start_export(self, out, settings, codec, kbps):
        # written next to the target under another name and moved there when it is complete, so
        # a cancelled or failed export never costs the file that was there before
        part = Path(out)
        part = part.with_name(f"{part.stem}.exporting{part.suffix}")
        plan = self.export_plan(str(part), settings, codec, kbps)
        self.export_args = (out, settings, codec, kbps)
        self.export_out, self.export_part = out, str(part)
        self.cancelled = False
        self.progress(0)
        self.export_btn.config(text="Cancel export")
        self.export_t0, self.export_done = time.monotonic(), 0.0
        self.done_box.pack_forget()
        keep_awake(True)
        self.status.config(text="Exporting...")
        self.export_proc = Runs()
        threading.Thread(target=self.run_export, args=(self.export_proc, plan), daemon=True).start()

    def run_export(self, runs, plan):
        """Background thread: runs an export_plan()."""
        ok, err, log = False, "", CACHE_DIR / f"export_{os.getpid()}.log"
        try:
            CACHE_DIR.mkdir(parents=True, exist_ok=True)
            with open(log, "wb") as errors:
                def start(cmd, **kw):
                    return runs.start(cmd, stderr=errors, **kw)
                if plan["sound"]:
                    mix = start(["ffmpeg", "-y", "-v", "error", "-f", "s16le", "-ar", "48000", "-ac", "2",
                                 "-i", "-", "-c:a", "flac", plan["mix"]],
                                stdin=subprocess.PIPE, stdout=subprocess.DEVNULL)
                    for block in run_chain(plan["sound"], 1 << 20, start) if mix else ():
                        mix.stdin.write(block)
                    if mix:
                        mix.stdin.close()
                        mix.wait()
                p = start(plan["cmd"], **({"stdin": subprocess.PIPE} if plan["pictures"] else {}))
                fed = []

                def feed():
                    try:
                        n = 0
                        for frame in run_chain(plan["pictures"], plan["frame_bytes"], start):
                            if len(frame) == plan["frame_bytes"]:
                                p.stdin.write(frame)
                                n += 1
                        fed.append(n)
                        p.stdin.close()
                    except (OSError, ValueError):   # the encoder stopped; its message says why
                        pass
                if p and plan["pictures"]:
                    threading.Thread(target=feed, daemon=True).start()
                for line in p.stdout if p else ():
                    if line.startswith(b"out_time_us="):
                        try:
                            done = int(line.split(b"=", 1)[1]) / 1e6 / plan["length"]
                            self.q.put(("progress", min(1.0, max(0.0, done))))
                        except ValueError:
                            pass
                ok = bool(p) and p.wait() == 0
                if ok and plan["pictures"] and fed != [plan["frames"]]:
                    ok = False   # a stretch failed: better no file than one with a hole
            err = log.read_text(encoding="utf-8", errors="replace").strip()[-700:]
        except OSError as e:
            ok, err = False, str(e)
        for f in (plan.get("mix"), log):
            try:
                if f:
                    os.remove(f)
            except OSError:
                pass
        self.q.put(("done", ok, err))

    def finish_export(self, ok, err):
        self.export_proc = None
        self.export_done = None
        self.export_btn.config(text="Export")
        keep_awake(False)
        out, settings, codec, kbps = self.export_args
        if ok and settings["mode"] == "size" and kbps > 100:   # some encoders overshoot by a lot
            target = float(settings["target"].replace(",", ".")) * 1048576
            size = os.path.getsize(self.export_part)
            if size > target * 1.005:
                self.start_export(out, settings, codec, max(100, int(kbps * target / size * 0.95)))
                self.status.config(text="A little too big, exporting once more...")
                return
        if ok:
            try:
                os.replace(self.export_part, self.export_out)
            except OSError:   # the old file is open somewhere, e.g. in a player
                keep = Path(self.export_out)
                n = 2
                while keep.with_name(f"{keep.stem} ({n}){keep.suffix}").exists():
                    n += 1
                keep = keep.with_name(f"{keep.stem} ({n}){keep.suffix}")
                try:
                    os.replace(self.export_part, keep)
                    self.export_out = str(keep)
                except OSError as e:
                    ok, err = False, f"The finished file could not be saved:\n{e}"
        if not ok:
            try:
                os.remove(self.export_part)
            except OSError:
                pass
        self.progress(None)
        if ok:
            size = os.path.getsize(self.export_out) / 1048576
            self.show_done(f"Done!  {Path(self.export_out).name}   ·   {size:.1f} MB   ·   took "
                           f"{fmt_time(time.monotonic() - self.export_t0)[:-3]}")
            self.root.bell()
            flash_window(self.root)
        elif self.cancelled:
            self.status.config(text="Export cancelled")
        else:
            self.status.config(text="Export failed")
            messagebox.showerror("Export failed", err or "Unknown FFmpeg error")

    # ---------- crash recovery ----------
    def on_error(self, *exc):
        """An unexpected error in a Tk callback: logged, and the work so far is put aside."""
        text = "".join(traceback.format_exception(*exc))
        log_error(text)
        if sys.stderr:
            sys.stderr.write(text)
        try:
            self.autosave()
            self.status.config(text=f"Something went wrong ({exc[0].__name__}). Your work is kept; "
                                    f"details are in {USER_DIR / 'errors.log'}")
        except Exception:
            pass

    def autosave(self):
        """Unsaved work goes to a recovery file every AUTOSAVE_SECS; the next start offers it if
        q-edit never got to close. The project file itself is only written by Save."""
        self.recovery_at = time.monotonic()
        key = self.state_key()
        if key == self.saved_key or not self.clips:
            self.clear_recovery()
            return
        if key == self.recovery_key:
            return
        data = self.project_data(Path(self.project_path).parent if self.project_path else None)
        data["recovery"] = {"path": self.project_path, "time": time.time()}
        try:
            RECOVERY_DIR.mkdir(parents=True, exist_ok=True)
            self.recovery_lock = self.recovery_lock or lock_file(self.recovery.with_suffix(".lock"))
            tmp = self.recovery.with_suffix(".tmp")
            tmp.write_text(json.dumps(data), encoding="utf-8")
            os.replace(tmp, self.recovery)
            self.recovery_key = key
        except OSError:
            pass   # a full disk must not get in the way of editing

    def clear_recovery(self):
        """The work is saved, or was thrown away on purpose."""
        if self.recovery_key is not None:
            self.recovery_key = None
            try:
                os.remove(self.recovery)
            except OSError:
                pass

    def startup(self, path=None):
        """First thing after the window is up: a file given on the command line, work that a
        crash left behind, or else the project window."""
        if path:
            self.open_any(path)
        elif not self.offer_recovery():
            self.new_project()

    def offer_recovery(self):
        """Asks about work left by a crash. True when it was restored."""
        for f, data in lost_projects():
            info = data["recovery"] if isinstance(data.get("recovery"), dict) else {}
            path = info.get("path")
            when = time.strftime("%H:%M on %d %B", time.localtime(info.get("time") or 0))
            if messagebox.askyesno(
                    "Restore your work", f"q-edit closed before {Path(path).name if path else 'a project'}"
                    f" was saved.\n\nRestore it as it was at {when}?\nNo deletes this copy."):
                self.load_project_data(data, Path(path).parent if path else f.parent)
                self.project_path = path
                self.saved_key = None   # still unsaved
                self.autosave()         # our own copy first, then the old one can go
                if self.recovery.exists():
                    forget_recovery(f)
                self.update_title()
                self.status.config(text="Restored. Save it to keep it  (Ctrl+S)")
                return True
            forget_recovery(f)
        return False

    # ---------- projects ----------
    def project_data(self, base=None):
        """Everything needed to reopen the edit. With base, each clip also stores its path
        relative to base, so a project folder can be moved or copied as a whole."""
        def rel(path):
            try:
                return os.path.relpath(path, base)
            except ValueError:   # on another drive
                return None
        return {"app": "q-edit", "format": 2, "frame": [self.vw, self.vh], "fps": self.pfps,
                "fps_fixed": self.fps_fixed,
                "crop": [round(float(v), 2) for v in self.crop], "ratio": self.ratio.get(),
                "outsize": self.outsize.get(), "vtracks": self.vtracks, "atracks": self.atracks,
                "clips": [dict(c, rel=rel(c["path"])) if base else dict(c) for c in self.clips],
                "marks": [self.mark_in, self.mark_out], "markers": self.markers}

    def state_key(self):
        return json.dumps(self.project_data(), sort_keys=True)

    def is_dirty(self):
        if not self.clips and not self.project_path:
            return False
        return self.state_key() != self.saved_key

    def update_title(self):
        self.show_format()
        name = Path(self.project_path).stem if self.project_path else "Untitled"
        title = f"{name}{' *' if self.is_dirty() else ''}  -  q-edit"
        if self.export_done is not None:   # readable in the taskbar while minimized
            title = f"{self.export_done:.0%}  {title}"
        if self.root.title() != title:
            self.root.title(title)

    def confirm_discard(self):
        """Asks to save unsaved changes. False = the user cancelled."""
        if not self.is_dirty():
            return True
        self.pause()
        name = Path(self.project_path).name if self.project_path else "this project"
        answer = messagebox.askyesnocancel("q-edit", f"Save changes to {name}?")
        if answer is None:
            return False
        return self.save_project() if answer else True

    def reset_project(self):
        self.pause()
        self.project_no += 1
        if self.cap_proc is not None:
            self.cancel_captions()
        self.src_cache.clear()
        self.clips, self.sel = [], set()
        self.vtracks, self.atracks = [{"hidden": False}], [{"muted": False}]
        self.vw = self.vh = 0
        self.pfps, self.fps_fixed = 30.0, False
        self.cur, self.mark_in, self.mark_out, self.markers = 0.0, None, None, []
        self.crop = [0.0, 0.0, 0.0, 0.0]
        self.ratio.set("Free")
        self.outsize.set("")
        self.size_before = None
        self.frame = None
        self.undo_stack.clear()
        self.redo_stack.clear()
        self.project_path = None
        self.after_edit()
        self.redraw()
        self.saved_key = self.state_key()
        self.clear_recovery()

    def save_project(self, as_new=False):
        """True when saved."""
        path = self.project_path
        if as_new or not path:
            first = self.first_file()
            path = filedialog.asksaveasfilename(
                title="Save project", defaultextension=PROJECT_EXT, filetypes=PROJECT_TYPES,
                initialdir=str(Path(path).parent) if path else (self.last_dir or None),
                initialfile=Path(path).name if path else (Path(first).stem if first else "Untitled")
                + PROJECT_EXT)
            if not path:
                return False
        data = self.project_data(Path(path).parent)
        try:
            tmp = path + ".tmp"   # write next to it first, so a failed save can't eat the old one
            Path(tmp).write_text(json.dumps(data, indent=1), encoding="utf-8")
            os.replace(tmp, path)
        except OSError as e:
            messagebox.showerror("Save project", f"Could not save the project:\n{e}")
            return False
        self.project_path = path
        self.saved_key = self.state_key()
        self.clear_recovery()
        self.add_recent(path)
        self.keep_picture(path)
        self.update_title()
        self.status.config(text=f"Saved {Path(path).name}")
        return True

    def keep_picture(self, path):
        """The frame in the preview becomes the project's picture in the Projects window."""
        if self.frame is None or not self.clips:
            return
        try:
            im = self.frame.convert("RGB")
            im.thumbnail((ProjectPicker.TW * 2, ProjectPicker.TH * 2))
            f = project_picture(Path(path).resolve())
            f.parent.mkdir(parents=True, exist_ok=True)
            im.save(f, "JPEG", quality=88)
        except OSError:
            pass

    def open_any(self, path=None):
        """Ctrl+O: a project opens as is, a media file starts a new project."""
        if path is None:
            exts = " ".join(f"*{e}" for e in sorted(MEDIA_EXT))
            path = filedialog.askopenfilename(
                initialdir=self.last_dir,
                filetypes=[("Projects and media", f"*{PROJECT_EXT} {exts}")] + PROJECT_TYPES +
                MEDIA_TYPES)
            if not path:
                return
        if Path(path).suffix.lower() == PROJECT_EXT:
            self.open_project(path)
        else:
            self.open_video(path)

    def open_project(self, path):
        def read():
            data = json.loads(Path(path).read_text(encoding="utf-8"))
            if not isinstance(data, dict) or data.get("app") != "q-edit":
                raise ValueError
            return data
        try:
            read()
            if not self.confirm_discard():
                return
            data = read()   # again: saving just now may have changed this very file
        except (OSError, ValueError):
            messagebox.showerror("Open project", f"{Path(path).name} is not a q-edit project, or it "
                                                 f"is damaged.")
            self.drop_recent(path)
            return
        self.load_project_data(data, Path(path).parent)
        self.project_path = str(path)
        self.saved_key = self.state_key()
        self.last_dir = str(Path(path).parent)
        self.add_recent(path)
        self.update_title()
        self.status.config(text=f"Opened {Path(path).name}   ·   {len(self.clips)} clips")

    def load_project_data(self, data, base):
        try:
            self.build_project(data, base)
        except (KeyError, TypeError, ValueError, AttributeError, IndexError):
            log_error(traceback.format_exc())
            self.reset_project()
            messagebox.showerror("Open project", "This project file is damaged and could not be opened.")

    def build_project(self, data, base):
        """Rebuilds the timeline from project / template data. Clips whose file is gone (and not
        found next to the project either) stay on the timeline, marked as missing."""
        self.reset_project()
        clips, missing = [], {}
        for c in clean_clips(data):
            rel = c.pop("rel", None)
            if "caption" in c:   # the picture is only a stand-in; it lives in the cache
                c["path"] = self.caption_media()
            if not os.path.exists(c["path"]) and rel and (base / rel).exists():
                c["path"] = str((base / rel).resolve())
            if c["path"] not in missing and not (os.path.exists(c["path"])
                                                 and self.load_media(c["path"], [])):
                missing[c["path"]] = self.media[c["path"]] = {
                    "offline": True, "dur": 0.0, "fps": 30.0, "audio": False, "astreams": 0,
                    "video": False, "image": False}
            if c["path"] in missing:
                m = missing[c["path"]]
                m["dur"] = max(m["dur"], c["inp"] + c["dur"] * spd(c))
            clips.append(c)
        self.vtracks = [dict({"hidden": False}, **t) for t in data.get("vtracks") or [{}]]
        self.atracks = [dict({"muted": False}, **t) for t in data.get("atracks") or [{}]]
        for c in clips:   # a damaged file shouldn't point at a track that isn't there
            tracks = self.tracks(c["kind"])
            while len(tracks) <= c["track"]:
                tracks.append({"hidden": False} if c["kind"] == "v" else {"muted": False})
        self.clips = clips
        self.vw, self.vh = (int(v) for v in data.get("frame") or (0, 0))
        self.pfps = min(max(float(data.get("fps") or 30.0), 1.0), 240.0)
        self.fps_fixed = bool(data.get("fps_fixed"))
        # projects saved by 1.8.0-1.14.0 stored 30 fps whatever the videos were
        first = min((c for c in clips if self.is_video(c) and not self.offline(c)),
                    key=lambda c: c["start"], default=None)
        if first and data.get("format", 1) < 2:
            self.pfps = self.media[first["path"]]["fps"]
        self.ratio.set(data.get("ratio", "Free"))
        self.outsize.set(data.get("outsize", ""))   # this resets the crop, so the crop comes after
        crop = data.get("crop")
        self.crop = [float(v) for v in crop] if crop and len(crop) == 4 and self.vw \
            else [0.0, 0.0, float(self.vw), float(self.vh)]
        self.mark_in, self.mark_out = (data.get("marks") or [None, None])[:2]
        self.markers = sorted([float(t), str(name)] for t, name in data.get("markers") or [])
        self.next_id = max([c["id"] for c in clips] + [c.get("link") or 0 for c in clips] + [0]) + 1
        self.undo_stack.clear()
        self.redo_stack.clear()
        self.after_edit()
        self.update_range()
        self.zoom_fit()
        self.redraw()
        if missing and messagebox.askyesno(
                "Missing files", "These files were moved, renamed or deleted:\n\n" +
                "\n".join(sorted({Path(p).name for p in missing})[:15]) +
                "\n\nTheir clips stay on the timeline in red. Look for the files in another folder "
                "now?\n(Later: File > Find missing files)"):
            self.find_missing()

    def add_recent(self, path):
        path = str(Path(path).resolve())
        recent = [p for p in self.settings.get("recent", []) if p != path]
        self.settings["recent"] = [path] + recent[:7]
        save_settings(self.settings)

    def drop_recent(self, path):
        path = str(Path(path).resolve())
        self.settings["recent"] = [p for p in self.settings.get("recent", []) if p != path]
        save_settings(self.settings)

    def fill_recent(self):
        m = self.recent_menu
        m.delete(0, "end")
        recent = self.settings.get("recent", [])
        for p in recent:
            m.add_command(label=f"{Path(p).stem}     {Path(p).parent}", command=lambda p=p: (
                self.open_project(p) if os.path.exists(p) else
                (messagebox.showerror("Open recent", f"{p} no longer exists."), self.drop_recent(p))))
        if not recent:
            m.add_command(label="No recent projects", state="disabled")

    # ---------- templates ----------
    def new_project(self):
        ProjectPicker(self)

    def start_project(self, template, size=None):
        """From the Projects window: None = blank, else a template folder; size = the project's
        resolution, which stays whatever is added (other sizes are fit into it)."""
        if not self.confirm_discard():
            return
        if template is None:
            self.reset_project()
            if size:
                self.set_frame(size)
                self.saved_key = self.state_key()
            self.status.config(text=f"New project   ·   {self.vw}x{self.vh}" if self.vw
                               else "New project")
            return
        try:
            data = json.loads((template / ("template" + PROJECT_EXT)).read_text(encoding="utf-8"))
            if not isinstance(data, dict):
                raise ValueError
            for c in data.get("clips") or []:   # the project gets files of its own
                f = template / str(c.get("rel") or "")
                if "caption" not in c and f.is_file():
                    c["path"] = keep_file(f)
        except (OSError, ValueError, AttributeError, TypeError):
            messagebox.showerror("New project", "That template could not be read.")
            return
        self.load_project_data(data, template)
        if size:
            self.set_frame(size)
            self.undo_stack.clear()
        if isinstance(data.get("export"), dict) and data["export"]:
            self.exp_settings = dict(data["export"])
        self.project_path = None
        self.saved_key = self.state_key()
        self.update_title()
        name = data.get("template", {}).get("name", template.name)
        self.status.config(text=f"Template {name}: drop or import your video")

    def save_as_template(self):
        if not self.clips:
            messagebox.showinfo("Save as template", "Put something on the timeline first, like a "
                                                    "logo on V2 placed and sized the way you want.")
            return
        TemplateSaveDialog(self)

    def save_template(self, dest, name, kept, stretch):
        """Writes a template folder: template.qedit, copies of the kept clips' media, and a
        preview picture. True when saved."""
        tmp = dest.with_name(dest.name + ".saving")
        shutil.rmtree(tmp, ignore_errors=True)
        try:
            tmp.mkdir(parents=True)
            copies = {}
            for c in kept:
                if c["path"] not in copies:
                    src = Path(c["path"])
                    target = src.name
                    n, used = 2, {t.lower() for t in copies.values()}   # a.png and A.png are one file
                    while target.lower() in used:
                        target, n = f"{src.stem} ({n}){src.suffix}", n + 1
                    shutil.copy2(src, tmp / target)
                    copies[c["path"]] = target
            data = self.project_data()
            data["clips"] = [dict({k: v for k, v in c.items() if k != "fill"},
                                  path=str(dest / copies[c["path"]]), rel=copies[c["path"]],
                                  **({"fill": True} if stretch else {})) for c in kept]
            data["marks"], data["markers"] = [None, None], []
            data["export"] = dict(self.exp_settings)
            data["template"] = {"name": name, "stretch": stretch,
                                "created": time.strftime("%Y-%m-%d %H:%M")}
            (tmp / ("template" + PROJECT_EXT)).write_text(json.dumps(data, indent=1),
                                                         encoding="utf-8")
            self.template_preview(kept, tmp / "preview.png")
            for attempt in range(10):   # a virus scanner may still be looking at the new files
                shutil.rmtree(dest, ignore_errors=True)
                try:
                    tmp.rename(dest)
                    break
                except PermissionError:
                    if attempt == 9:
                        raise
                    time.sleep(0.1)
        except OSError as e:
            shutil.rmtree(tmp, ignore_errors=True)
            messagebox.showerror("Save as template", f"Could not save the template:\n{e}")
            return False
        self.status.config(text=f"Saved template {name}   ·   File > New project to use it")
        return True

    def template_preview(self, kept, out):
        """A small picture of only the kept clips, for the New project picker."""
        if not self.vw or not any(c["kind"] == "v" for c in kept):
            return
        W = 320
        H = max(2, round(W * self.vh / self.vw) // 2 * 2)
        t = min(c["start"] for c in kept if c["kind"] == "v") + 0.05
        saved, self.clips = self.clips, kept
        try:
            inputs, parts, vout, _, _ = self.graph(t, t + 0.2, W, H, "30", audio=False)
        finally:
            self.clips = saved
        parts.append(f"{vout}format=rgb24[pv]")
        img = run_bmp(["ffmpeg", "-v", "error"] + inputs +
                      ["-filter_complex", ";".join(parts), "-map", "[pv]", "-frames:v", "1",
                       "-f", "image2pipe", "-c:v", "bmp", "-"])
        if img:
            img.save(out)

    def set_frame(self, size):
        """Sets the project's resolution. Clip positions and the crop box scale along, so a
        layout (like a template's logo in the corner) stays in place; zoom is relative to the
        frame already."""
        size = tuple(size)
        if not self.vw:
            self.vw, self.vh = size
            self.crop = [0.0, 0.0, float(self.vw), float(self.vh)]
            self.apply_ratio()
            return
        if size == (self.vw, self.vh):
            return
        sx, sy = size[0] / self.vw, size[1] / self.vh
        for c in self.clips:
            for key, f in (("pos_x", sx), ("pos_y", sy)):
                if cp(c, key):
                    c[key] = float(round(cp(c, key) * f))
        x, y, w, h = self.crop
        self.vw, self.vh = size
        full = (abs(x) < 1 and abs(y) < 1 and abs(w * sx - self.vw) < 2 and abs(h * sy - self.vh) < 2)
        self.crop = [x * sx, y * sy, w * sx, h * sy]
        if full:
            self.crop = [0.0, 0.0, float(self.vw), float(self.vh)]
        if self.get_ratio() and abs(sx - sy) > 1e-3:   # a new shape: re-fit the locked crop
            self.apply_ratio()
        self.frame = None
        self.src_cache.clear()
        self.redraw()

    def change_settings(self):
        """File > Project settings: resolution and frame rate."""
        got = ask_settings(self.root, (self.vw, self.vh) if self.vw else size_of(RESOLUTIONS[0]),
                           self.pfps if self.fps_fixed else None)
        if got:
            self.set_project(*got)

    def set_project(self, size, fps):
        before = self.snapshot()
        self.set_frame(size)
        self.fps_fixed = fps is not None
        first = min((c for c in self.clips if self.is_video(c)), key=lambda c: c["start"], default=None)
        self.pfps = fps or (self.media[first["path"]]["fps"] if first else 30.0)
        self.settings["frame"] = list(size)
        save_settings(self.settings)
        self.commit(before)
        self.status.config(text=f"Project   ·   {self.vw}x{self.vh}   ·   {self.pfps:.2f} fps")

    def apply_fills(self):
        """Template clips marked "fill" stretch to the end of everything else (an image to any
        length, a video or sound up to the end of its file)."""
        fills = [c for c in self.clips if c.get("fill")]
        end = max((c["start"] + c["dur"] for c in self.clips if not c.get("fill")), default=0.0)
        if not fills or end <= 0:
            return
        for c in fills:
            m = self.media[c["path"]]
            later = [o["start"] for o in self.clips if o is not c and o["start"] > c["start"] - 1e-6
                     and (o["kind"], o["track"]) == (c["kind"], c["track"])]
            dur = min([end] + later) - c["start"]   # not over the next clip on its track
            if not m["image"]:
                dur = min(dur, (m["dur"] - c["inp"]) / spd(c))
            if dur >= MIN_CLIP:
                c["dur"] = dur

    def on_close(self):
        self.pause()
        if not self.confirm_discard():
            return
        if self.export_proc:
            if not messagebox.askyesno("q-edit", "An export is running. Quit anyway?"):
                return
            self.export_proc.stop()
            try:
                for p in self.export_proc.procs:
                    p.wait(5)
                os.remove(self.export_part)   # half a video is no use to anyone
            except (OSError, subprocess.TimeoutExpired):
                pass
        if self.full:
            self.toggle_full()
            self.root.update()
        self.keep_window()
        self.cancel_captions()   # whisper would go on without a window
        self.clear_recovery()
        if self.recovery_lock:
            self.recovery_lock.close()
            forget_recovery(self.recovery)
        self.root.destroy()


def main():
    threading.Thread(target=clean_cache, daemon=True).start()
    if os.name == "nt":
        try:
            ctypes.windll.shcore.SetProcessDpiAwareness(1)
            # the taskbar groups the window with the q-edit shortcut, not with pythonw.exe
            ctypes.windll.shell32.SetCurrentProcessExplicitAppUserModelID("q-edit")
        except Exception:
            pass
    # the installer puts its own FFmpeg in an "ffmpeg" folder next to the app; prefer it
    bundled = APP_DIR / "ffmpeg"
    if (bundled / "ffmpeg.exe").exists():
        os.environ["PATH"] = str(bundled) + os.pathsep + os.environ.get("PATH", "")
    migrate_settings_dir()
    root = tk.Tk()
    if not (shutil.which("ffmpeg") and shutil.which("ffprobe")):
        root.withdraw()
        messagebox.showerror("q-edit", "FFmpeg, which q-edit needs for all video work, was not found."
                             "\n\n" + ("Please install q-edit again." if FROZEN else
                                       "Install it (winget install ffmpeg) and restart your terminal."))
        return
    app = App(root)
    given = next((a for a in sys.argv[1:] if os.path.isfile(a)), None)   # "Open with", or a drop
    root.after(200, lambda: app.startup(given and os.path.abspath(given)))
    root.mainloop()


if __name__ == "__main__":
    main()
