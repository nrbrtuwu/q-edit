"""Tests for q-edit: they drive the real App (its window stays invisible) with small generated
videos, and compare what the preview shows with what FFmpeg renders.

Run:  python tests/test_editor.py            all tests, several at a time
      python tests/test_editor.py -k split   only the ones with "split" in their name, one by one

Nothing of yours is touched: settings, templates, cache and recovery files go to a temp folder.
"""
import importlib.util
import os
import random
import re
import shutil
import subprocess
import sys
import tempfile
import time
import tkinter as tk
import unittest
import wave
from array import array
from pathlib import Path

from PIL import Image, ImageChops, ImageStat

ROOT = Path(__file__).resolve().parent.parent
sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location("clip_editor", ROOT / "clip_editor.py")
ce = importlib.util.module_from_spec(spec)
sys.modules["clip_editor"] = ce
spec.loader.exec_module(ce)

TMP = Path(tempfile.mkdtemp(prefix="q-edit-tests-"))
ce.SETTINGS_FILE = TMP / "settings.json"
ce.USER_DIR = TMP
ce.CACHE_DIR = TMP / "cache"
ce.TEMPLATES_DIR = TMP / "templates"
ce.MODELS_DIR = TMP / "models"
ce.RECOVERY_DIR = TMP / "recovery"


REAL_DETECT = ce.detect_encoders   # test-encodes with every GPU encoder: once is enough
ce.detect_encoders = lambda: ([c for c in ce.CODECS if c[1] in ("libx264", "libx265")], "libopus")


def make_media():
    """Small test files: what each one is for is in its name."""
    jobs = []

    def ff(out, *args):
        jobs.append(subprocess.Popen(["ffmpeg", "-y", "-v", "error", *args, str(TMP / out)]))
    x264 = ["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p"]
    ff("wide60_two_sounds.mp4", "-f", "lavfi", "-i", "testsrc2=s=640x360:r=60:d=6",
       "-f", "lavfi", "-i", "sine=f=300:d=6", "-f", "lavfi", "-i", "sine=f=900:d=6",
       "-map", "0", "-map", "1", "-map", "2", *x264, "-c:a", "aac")
    ff("wide30.mp4", "-f", "lavfi", "-i", "smptebars=s=640x360:r=30:d=4",
       "-f", "lavfi", "-i", "sine=f=440:d=4", *x264, "-c:a", "aac")
    ff("tall30_silent.mp4", "-f", "lavfi", "-i", "testsrc=s=360x640:r=30:d=4", *x264)
    ff("music.wav", "-f", "lavfi", "-i", "sine=f=220:d=10")
    # sound for 1 s, nothing for 1 s, and so on (for finding the silent parts)
    ff("tone.wav", "-f", "lavfi", "-i", "aevalsrc='0.5*sin(2*PI*1000*t)':d=6:s=48000")
    ff("pauses.mp4", "-f", "lavfi", "-i", "testsrc2=s=320x180:r=30:d=6", "-f", "lavfi", "-i",
       "aevalsrc='0.5*sin(2*PI*300*t)*(lt(t,1)+between(t,2.5,3.5)+gt(t,4.5))':d=6:s=48000", *x264)
    ff("talk.wav", "-f", "lavfi", "-i", "aevalsrc='0.5*sin(2*PI*300*t)*lt(mod(t,2),1)':d=8:s=48000")
    # every frame is one grey that tells its number: 20 + 4 * (frame % 50); a sine goes along
    ff("numbered.mp4", "-f", "lavfi", "-i", "nullsrc=s=320x180:r=30:d=20,format=yuv420p,"
       "geq=lum='20+4*mod(N,50)':cb=128:cr=128", "-f", "lavfi", "-i", "sine=f=250:d=20:r=48000",
       "-c:v", "libx264", "-crf", "8", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac",
       "-b:a", "192k")
    ff("white.mp4", "-f", "lavfi", "-i", "color=c=white:s=320x180:r=30:d=6", *x264)
    # white flash and beep at 3.0 s. "screen": no new frames from 0.5 to 3 s (a still screen);
    # "late": the sound only starts at 0.5 s
    flash = "color=black:s=320x180:r=30:d=5,drawbox=c=white:t=fill:enable='between(t,2.99,3.3)'"
    beep = "aevalsrc='0.6*sin(2*PI*1000*t)*between(t,{0},{0}+0.3)':d={1}:s=48000"
    ff("screen.mp4", "-f", "lavfi", "-i", flash + ",select='lt(t,0.5)+gte(t,2.99)'", "-f", "lavfi",
       "-i", beep.format(3, 5), "-fps_mode", "vfr", *x264, "-c:a", "aac")
    ff("late.mp4", "-f", "lavfi", "-i", flash, "-itsoffset", "0.5", "-f", "lavfi",
       "-i", beep.format(2.5, 4.5), *x264, "-c:a", "aac")
    Image.new("RGB", (400, 300), "#ff8800").save(TMP / "logo.png")
    Image.new("RGB", (64, 64), "red").save(TMP / "cover.png")
    if any(p.wait() for p in jobs):
        raise RuntimeError("FFmpeg could not make the test files")
    ff("song with cover.mp3", "-i", media("music.wav"), "-i", media("cover.png"), "-map", "0", "-map",
       "1", "-c:v", "mjpeg", "-disposition:v", "attached_pic")
    photo = Image.new("RGB", (300, 200), "blue")   # taken with the phone upright: EXIF rotation 6
    photo.paste("yellow", (0, 0, 60, 200))
    exif = photo.getexif()
    exif[0x0112] = 6
    photo.save(TMP / "phone.jpg", exif=exif, quality=95)
    clear = Image.new("RGBA", (200, 200), (0, 0, 0, 0))
    clear.paste((255, 0, 0, 255), (0, 0, 100, 200))
    clear.save(TMP / "half clear.png")
    if any(p.wait() for p in jobs):
        raise RuntimeError("FFmpeg could not make the test files")


def cp_pos(app):
    return [(ce.cp(c, "pos_x"), ce.cp(c, "pos_y")) for c in app.clips if c["kind"] == "v"]


def media(name):
    return str(TMP / name)


class Case(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.root = tk.Tk()
        cls.root.attributes("-alpha", 0.0)
        cls.app = ce.App(cls.root)
        cls.root.geometry("1200x900")
        cls.pump(0.4)

    @classmethod
    def tearDownClass(cls):
        cls.app.pause()
        for job in cls.root.tk.splitlist(cls.root.tk.call("after", "info")):
            cls.root.after_cancel(job)
        cls.root.destroy()

    def setUp(self):
        self.boxes = []   # message boxes the app wanted to show
        for name, answer in (("showinfo", None), ("showerror", None), ("showwarning", None),
                             ("askyesno", True), ("askyesnocancel", False)):
            setattr(ce.messagebox, name, lambda *a, _n=name, _r=answer, **k:
                    (self.boxes.append((_n, a)), _r)[1])
        self.app.reset_project()
        self.app.clipboard = []
        self.app.start_project(None, (640, 360))

    @classmethod
    def pump(cls, secs=0.1):
        end = time.perf_counter() + secs
        while time.perf_counter() < end:
            cls.root.update()
            time.sleep(0.005)

    def wait(self, ready, secs=20):
        end = time.perf_counter() + secs
        while not ready():
            self.assertLess(time.perf_counter(), end, "timed out")
            self.root.update()
            time.sleep(0.01)

    def add(self, *names, **kw):
        """Imports media; returns the new clips."""
        old = {c["id"] for c in self.app.clips}
        self.app.add_media([media(n) for n in names], **kw)
        return [c for c in self.app.clips if c["id"] not in old]

    def track(self, kind, i):
        """[(start, end)] of the clips on a track, rounded."""
        return [(round(c["start"], 2), round(c["start"] + c["dur"], 2)) for c in sorted(
            (c for c in self.app.clips if (c["kind"], c["track"]) == (kind, i)),
            key=lambda c: c["start"])]

    def key(self, name, state=0, widget=None):
        """A key press as Tk reports it (state: 1 Shift, 2 Caps Lock, 4 Ctrl, 0x20000 Alt)."""
        e = tk.Event()
        e.keysym, e.state, e.widget = name, state, widget or self.root
        return self.app.on_key(e)

    @staticmethod
    def mouse(x, y, state=0):
        e = tk.Event()
        e.x, e.y, e.x_root, e.y_root, e.state = int(x), int(y), int(x), int(y), state
        return e

    def click(self, canvas, x, y, to=None, state=0):
        """Presses at (x, y), drags to `to` and lets go, on the timeline or the preview."""
        a = self.app
        press, drag, release = ((a.on_tl_press, a.on_tl_drag, a.on_tl_release) if canvas is a.tl
                                else (a.on_press, a.on_drag, a.on_release))
        press(self.mouse(x, y, state))
        if to:
            drag(self.mouse((x + to[0]) // 2, (y + to[1]) // 2, state))
            drag(self.mouse(*to, state))
        release(self.mouse(*(to or (x, y)), state))

    def pick(self, *clips):
        self.app.select({c["id"] for c in clips})
        self.app.insp_focus, self.app.insp_kind = clips[0]["id"], self.app.ikind(clips[0])

    def ffmpeg_frame(self, t):
        """The frame at t as the export renders it, at the preview's size."""
        a = self.app
        a.cur = t
        W, H = a.preview_size()
        inputs, parts, vout, _, _ = a.graph(t, t + 0.2, W, H, a.fps_str(a.pfps), audio=False)
        parts.append(f"{vout}format=rgb24[pv]")
        img = ce.run_bmp(["ffmpeg", "-v", "error"] + inputs +
                         ["-filter_complex", ";".join(parts), "-map", "[pv]", "-frames:v", "1",
                          "-f", "image2pipe", "-c:v", "bmp", "-"])
        self.assertIsNotNone(img, "FFmpeg rendered nothing")
        return img

    def cuts(self, pieces, name="numbered.mp4"):
        """Puts pieces [(file from, seconds)] one after another; returns the total length."""
        first = self.add(name)
        t, self.app.clips = 0.0, []
        for i, (inp, dur) in enumerate(pieces):
            for c in first:
                self.app.clips.append(dict(c, id=self.app.new_id(), start=t, inp=inp, dur=dur,
                                           link=1000 + i))
            t += dur
        self.app.after_edit()
        return t

    @staticmethod
    def greys(path):
        """The stored brightness (luma) of each frame of a file."""
        raw = subprocess.run(["ffmpeg", "-v", "error", "-i", str(path), "-vf",
                              "crop=iw/2:ih/2,scale=2:2:flags=area,format=yuv420p", "-f", "rawvideo", "-"],
                             capture_output=True).stdout
        return list(raw[::6])   # 4 luma + 2 colour bytes per frame

    def live_frame(self, t):
        """The frame at t as the live preview draws it."""
        self.app.cur = t
        self.app.live_wanted = False
        self.wait(self.app.live_preview)
        return self.app.frame

    def assertSamePicture(self, t, limit=6.0):
        """The live preview must show what FFmpeg renders (mean difference per channel, 0-255)."""
        diff = self.difference(t)
        self.assertLess(diff, limit, f"preview and export differ by {diff:.1f}")

    def difference(self, t, box=None):
        a, b = self.ffmpeg_frame(t), self.live_frame(t)
        self.assertEqual(a.size, b.size)
        return max(ImageStat.Stat(ImageChops.difference(a, b).crop(box)).mean)

    def export(self, name="out.mp4", kbps=0, **settings):
        """Exports through the app and returns the file's probe."""
        out = TMP / name
        s = dict(preset="Custom", container="mp4", codec="libx264", speed=0, mode="quality",
                 quality=60, target="9.5", fps="Source", audio="AAC", abr="128")
        s.update(settings)
        codec = next(c for c in ce.CODECS if c[1] == s["codec"])
        self.app.start_export(str(out), s, codec, kbps)
        self.wait(lambda: self.app.export_proc is None, 60)
        self.assertEqual([b for b in self.boxes if b[0] == "showerror"], [])
        return ce.probe(str(out))


class Editing(Case):
    def test_import_places_linked_clips(self):
        new = self.add("wide60_two_sounds.mp4")
        self.assertEqual([(c["kind"], c["track"], c.get("stream", 0)) for c in new],
                         [("v", 0, 0), ("a", 0, 0), ("a", 1, 1)])
        self.assertEqual(len({c["link"] for c in new}), 1)
        self.assertAlmostEqual(self.app.pfps, 60, places=1)

    def test_split_and_undo(self):
        self.add("wide30.mp4")
        self.app.cur = 1.5
        self.app.split()
        self.assertEqual(self.track("v", 0), [(0, 1.5), (1.5, 4)])
        self.assertEqual(self.track("a", 0), [(0, 1.5), (1.5, 4)])
        self.app.undo()
        self.assertEqual(self.track("v", 0), [(0, 4)])
        self.app.redo()
        self.assertEqual(self.track("v", 0), [(0, 1.5), (1.5, 4)])

    def test_ripple_delete_closes_the_gap(self):
        self.add("wide30.mp4", "wide30.mp4", "wide30.mp4")
        middle = [c for c in self.app.clips if c["start"] == 4]
        self.pick(*middle)
        self.app.delete_sel(True)
        self.assertEqual(self.track("v", 0), [(0, 4), (4, 8)])
        self.assertEqual(self.track("a", 0), [(0, 4), (4, 8)])

    def test_drop_overwrites(self):
        self.add("wide60_two_sounds.mp4")
        self.add("logo.png", drop=(0.5, 0))
        self.assertEqual(self.track("v", 0), [(0, 0.5), (0.5, 5.5), (5.5, 6)])

    def test_copy_paste_relinks(self):
        first = self.add("wide30.mp4")
        self.pick(*first)
        self.app.copy_sel()
        self.app.cur = 4.0
        self.app.paste()
        new = [c for c in self.app.clips if c["start"] == 4]
        self.assertEqual(len(new), 2)
        self.assertEqual(len({c["link"] for c in new}), 1)
        self.assertNotEqual(new[0]["link"], first[0]["link"])

    def test_speed_keeps_the_same_part(self):
        first = self.add("wide30.mp4", "wide30.mp4")
        self.pick(first[0], first[1])
        self.app.insp_set("v", "speed", 200)
        self.app.insp_end()
        self.assertEqual(self.track("v", 0), [(0, 2), (2, 6)])
        self.assertEqual(self.track("a", 0), [(0, 2), (2, 6)])

    def test_caps_lock_does_not_change_shortcuts(self):
        self.add("wide30.mp4")
        self.app.cur = 1.0
        self.key("B", 2 | 4)
        self.assertEqual(self.track("v", 0), [(0, 1), (1, 4)])
        self.key("Z", 2 | 4)          # Ctrl+Z with Caps Lock: still undo
        self.assertEqual(self.track("v", 0), [(0, 4)])
        self.key("Z", 1 | 4)          # Ctrl+Shift+Z: redo
        self.assertEqual(self.track("v", 0), [(0, 1), (1, 4)])
        self.assertIsNone(self.key("q", 4))   # Ctrl+Q is not Q

    def test_every_shortcut_is_unique(self):
        names = [k for _, rows in self.app.shortcuts() for names, _, fn in rows if fn
                 for k in names.split(" / ")]
        self.assertEqual(len(names), len(set(names)))

    def test_trim_to_playhead_takes_captions_along(self):
        self.add("wide30.mp4", "wide30.mp4")
        self.app.add_captions([(None, [
            (0.2, 0.8, "gone", [(0.2, 0.8, "gone")]), (1.5, 2.0, "stays", [(1.5, 2.0, "stays")]),
            (5.0, 6.0, "later", [(5.0, 6.0, "later")])])])
        self.app.sel = set()
        self.app.cur = 1.0
        self.key("q")
        self.assertEqual(self.track("v", 0), [(0, 3), (3, 7)])
        self.assertEqual(self.track("a", 0), [(0, 3), (3, 7)])
        self.assertEqual(self.track("v", 1), [(0.5, 1), (4, 5)])
        self.assertEqual(self.app.cur, 0)
        self.app.cur = 2.0
        self.key("w")
        self.assertEqual(self.track("v", 0), [(0, 2), (2, 6)])
        self.assertEqual(self.track("v", 1), [(0.5, 1), (3, 4)])

    def test_ripple_leaves_music_unless_asked(self):
        self.add("wide30.mp4", "wide30.mp4")
        self.add("music.wav", drop=(0, 1))
        first = [c for c in self.app.clips if c["start"] == 0 and c["link"]]
        self.pick(*first)
        self.app.delete_sel(True)
        self.assertEqual(self.track("a", 1), [(0, 10)])
        self.app.undo()
        self.app.ripple_all.set(True)
        self.pick(*[c for c in self.app.clips if c["start"] == 0 and c["link"]])
        self.app.delete_sel(True)
        self.app.ripple_all.set(False)
        self.assertEqual(self.track("a", 1), [(0, 6)])

    def test_nudge_stops_at_neighbours(self):
        self.add("wide30.mp4", "logo.png")
        logo = self.app.clips[-1]
        self.pick(logo)
        steps = len(self.app.undo_stack)
        self.key("Left", 0x20000)
        self.assertEqual(logo["start"], 4)
        for _ in range(3):
            self.key("Right", 0x20000)
        self.assertAlmostEqual(logo["start"], 4.1, places=3)
        self.assertEqual(len(self.app.undo_stack), steps + 1)
        self.app.undo()
        self.assertEqual(self.track("v", 0), [(0, 4), (4, 9)])

    def test_duplicate_makes_room(self):
        first = self.add("wide30.mp4", "logo.png")
        self.pick(first[0], first[1])
        self.key("d", 4)
        self.assertEqual(self.track("v", 0), [(0, 4), (4, 8), (8, 13)])
        self.assertEqual(self.track("a", 0), [(0, 4), (4, 8)])

    def test_close_gap(self):
        self.add("wide30.mp4")
        self.add("wide30.mp4", drop=(6, 0))
        self.assertIsNone(self.app.gap_at("v", 0, 11))
        self.app.close_gap("v", 0, 5)
        self.assertEqual(self.track("v", 0), [(0, 4), (4, 8)])
        self.assertEqual(self.track("a", 0), [(0, 4), (4, 8)])

    def test_playhead_keys(self):
        self.add("wide30.mp4", "wide30.mp4")
        self.app.cur = 0.0
        self.key("period")
        self.assertAlmostEqual(self.app.cur, 1 / 30)
        self.key("Down")
        self.assertEqual(self.app.cur, 4)
        self.key("Up")
        self.assertEqual(self.app.cur, 0)
        self.assertEqual([ce.parse_time(x, 10) for x in ("1:23.5", "83", "+5", "-20", "1:00:01", "x")],
                         [83.5, 83, 15, 0, 3601, None])

    def test_song_with_a_cover_is_sound(self):
        self.assertEqual([c["kind"] for c in self.add("song with cover.mp3")], ["a"])

    def test_overwriting_the_middle_keeps_links(self):
        self.add("wide60_two_sounds.mp4")
        self.add("wide30.mp4", drop=(1, 0))
        right = [c for c in self.app.clips if c["start"] == 5]
        self.assertEqual([c["kind"] for c in right], ["v", "a"])
        self.assertEqual(right[0]["link"], right[1]["link"])
        self.assertIsNotNone(right[0]["link"])

    def in_sync(self):
        """Every linked pair must start together (they were imported that way)."""
        groups = {}
        for c in self.app.clips:
            groups.setdefault(c["link"] or c["id"], []).append(c["start"] - c["inp"] / ce.spd(c))
        return all(max(g) - min(g) < 1e-6 for g in groups.values())

    def no_overlap(self):
        for kind, tracks in (("v", self.app.vtracks), ("a", self.app.atracks)):
            for i in range(len(tracks)):
                t = self.track(kind, i)
                if any(a[1] > b[0] + 0.011 for a, b in zip(t, t[1:])):
                    return False
        return True

    def test_ripple_keeps_later_clips_in_sync(self):
        self.add("wide30.mp4")
        self.add("wide60_two_sounds.mp4")       # its second sound is on A2
        first = [c for c in self.app.clips if c["start"] == 0]
        first[1].update(start=1.0, inp=1.0, dur=3.0)   # its sound starts later than its picture
        self.app.select({c["id"] for c in first})
        self.app.delete_sel(ripple=True)
        self.assertTrue(self.in_sync() and self.no_overlap())
        self.assertEqual(self.track("a", 1), [(1, 7)])

    def test_ripple_of_only_the_picture(self):
        self.add("wide30.mp4", "wide30.mp4")
        video = next(c for c in self.app.clips if c["kind"] == "v")
        self.app.select({video["id"]})   # its sound stays, so the next clip can't move up
        self.app.delete_sel(ripple=True)
        self.assertEqual(self.track("v", 0), [(4, 8)])
        self.assertTrue(self.in_sync() and self.no_overlap())
        self.assertIn("gap stays", self.app.status.cget("text"))

    def test_speed_moves_all_linked_tracks(self):
        self.add("wide30.mp4", "wide60_two_sounds.mp4", "wide30.mp4")
        a = [c for c in self.app.clips if c["start"] == 0]
        for pct, end in ((50, 8), (200, 2)):
            self.pick(*a)
            self.app.insp_set("v", "speed", pct)
            self.app.insp_end()
            self.assertEqual(self.track("v", 0), [(0, end), (end, end + 6), (end + 6, end + 10)])
            self.assertEqual(self.track("a", 1), [(end, end + 6)])
            self.assertTrue(self.in_sync() and self.no_overlap())

    def test_random_edits_keep_sync(self):
        """Many ripples, trims, splits and speeds in a row: never out of sync, never overlapping."""
        rnd = random.Random(7)
        self.add("wide30.mp4", "wide60_two_sounds.mp4", "tall30_silent.mp4", "wide60_two_sounds.mp4")
        for step in range(60):
            if not self.app.clips:
                break
            self.app.cur = rnd.uniform(0, self.app.tl_end())
            c = rnd.choice(self.app.clips)
            self.app.sel = self.app.linked(c) if rnd.random() < 0.8 else {c["id"]}
            what = rnd.choice(["split", "ripple", "q", "w", "dup", "speed", "gap"])
            if what == "split":
                self.app.sel = set()
                self.app.split()
            elif what == "ripple" and len(self.app.clips) > 6:
                self.app.delete_sel(True)
            elif what in "qw":
                self.app.sel = set()
                self.app.trim_to_playhead("left" if what == "q" else "right")
            elif what == "dup" and len(self.app.clips) < 60:
                self.app.duplicate()
            elif what == "speed":
                before = self.app.snapshot()
                group = [o for o in self.app.clips if o["id"] in self.app.linked(c)]
                self.app.set_speed(group, rnd.choice([50, 100, 150]))
                self.app.commit(before)
            elif what == "gap":
                self.app.close_gap(c["kind"], c["track"], max(0, c["start"] - 0.05))
            self.assertTrue(self.in_sync(), f"out of sync after step {step}: {what}")
            self.assertTrue(self.no_overlap(), f"overlap after step {step}: {what}")

    def test_click_in_a_selection_picks_one(self):
        a, b = self.add("wide30.mp4"), self.add("tall30_silent.mp4")
        self.app.select({c["id"] for c in a + b})
        y = self.app.row_of("v", 0)[2] + 10
        self.click(self.app.tl, self.app.t2x(2), y)
        self.assertEqual(self.app.sel, {c["id"] for c in a})
        self.click(self.app.tl, self.app.t2x(2), y, state=0x20000)   # Alt: without its sound
        self.assertEqual(self.app.sel, {a[0]["id"]})

    def test_trim_into_a_selected_neighbour(self):
        self.add("wide30.mp4", "wide30.mp4")
        self.app.pps = 100.0
        self.app.view_t = 0.0
        self.app.select({c["id"] for c in self.app.clips})
        y = self.app.row_of("v", 0)[2] + 10
        self.click(self.app.tl, self.app.t2x(4) - 2, y, to=(self.app.t2x(2) - 2, y))
        self.assertEqual(self.track("v", 0), [(0, 2), (4, 8)])
        self.app.snap.set(False)
        self.click(self.app.tl, self.app.t2x(2) - 2, y, to=(self.app.t2x(3.5) - 2, y))
        self.app.snap.set(True)
        self.assertEqual(self.track("v", 0), [(0, 3.5), (4, 8)])
        self.assertTrue(self.no_overlap())

    def test_cuts_land_on_frames(self):
        self.add("wide30.mp4")
        self.click(self.app.tl, self.app.t2x(1.2345), 5)
        self.assertAlmostEqual(self.app.cur * 30, round(self.app.cur * 30), places=6)

    def test_long_timeline_fits(self):
        self.add("logo.png")
        self.app.clips[0]["dur"] = 7200
        self.app.zoom_fit()
        self.assertLess(self.app.t2x(7200), self.app.tl.winfo_width())

    def test_import_ignores_a_selected_caption(self):
        self.app.add_text()
        self.assertEqual(self.app.clips[0]["track"], 0)
        self.app.clips[0]["track"] = 1
        self.app.vtracks.append({"hidden": False})
        self.assertEqual(self.add("wide30.mp4")[0]["track"], 0)

    def test_times(self):
        self.assertEqual([ce.fmt_time(t) for t in (0, 59.996, 61.5, 3599.999)],
                         ["0:00.00", "1:00.00", "1:01.50", "1:00:00.00"])

    def test_markers(self):
        self.add("wide30.mp4", "wide30.mp4")
        names = iter(["Intro", "The end"])
        ce.simpledialog.askstring = lambda *a, **k: next(names)
        for t in (1.0, 6.0):
            self.app.cur = t
            self.key("m")
            self.key("m")
        self.assertEqual(self.app.markers, [[1.0, "Intro"], [6.0, "The end"]])
        self.assertEqual(self.app.chapters(), "0:00 Start\n0:01 Intro\n0:06 The end")
        self.app.select({c["id"] for c in self.app.clips if c["start"] == 0})
        self.app.delete_sel(True)   # 4 s gone: the marker in them stays at the cut
        self.assertEqual([m[0] for m in self.app.markers], [0.0, 2.0])
        self.app.undo()
        self.assertEqual([m[0] for m in self.app.markers], [1.0, 6.0])
        self.app.cur = 6.0
        self.app.goto_cut(1)
        self.assertEqual(self.app.cur, 8.0)
        self.app.goto_cut(-1)
        self.assertEqual(self.app.cur, 6.0)
        self.app.drop_markers()
        self.app.undo()
        self.assertEqual(len(self.app.markers), 2)

    def test_locked_track(self):
        self.add("wide30.mp4")
        self.add("music.wav", drop=(0, 1))
        before = [dict(c) for c in self.app.clips if c["track"] == 1]
        self.app.set_track("a", 1, "lock", True)
        self.app.select(c["id"] for c in self.app.clips)
        self.assertEqual(len(self.app.sel), 2)
        self.app.cur = 2.0
        self.app.select(set())
        self.app.split()
        self.app.mark_in, self.app.mark_out = 0.5, 1.0
        self.app.cut_marked()
        self.app.copy_sel()
        self.add("music.wav", drop=(3, 1))
        self.assertIn("A2 is locked", self.app.status.cget("text"))
        self.assertEqual([dict(c) for c in self.app.clips if c["track"] == 1], before)
        y = self.app.row_of("a", 1)[2] + 10
        self.assertEqual(self.app.clip_at(self.app.t2x(1.0), y), (None, None))

    def test_paste_and_make_room(self):
        self.add("wide30.mp4")
        self.app.add_captions([(None, [(3.0, 3.5, "later", [])])])
        self.app.select({c["id"] for c in self.app.clips if "caption" not in c})
        self.app.copy_sel()
        self.app.cur = 2.0
        self.key("v", 0x5)
        self.assertEqual(self.track("v", 0), [(0.0, 2.0), (2.0, 6.0), (6.0, 8.0)])
        self.assertEqual(self.track("a", 0), self.track("v", 0))
        self.assertEqual(self.app.caption_list()[0]["start"], 7.0)
        links = {}
        for c in self.app.clips:
            if "caption" not in c:
                links.setdefault(c["link"], []).append(c["start"])
        self.assertEqual(sorted(links.values()), [[0.0, 0.0], [2.0, 2.0], [6.0, 6.0]])

    def test_paste_settings(self):
        self.add("wide30.mp4", "wide30.mp4")
        a, b = (c for c in self.app.clips if c["kind"] == "v")
        a.update(zoom=2.0, bright=20.0, trans=1.0)
        self.app.select({a["id"]})
        self.app.copy_sel()
        self.app.select({b["id"]})
        self.app.paste_settings()
        b = self.app.by_id(b["id"])
        self.assertEqual((b["zoom"], b["bright"], b.get("trans"), b["start"]), (2.0, 20.0, None, 4.0))

    def test_freeze_frame(self):
        self.add("numbered.mp4")
        self.app.clips[0]["zoom"] = 0.5
        self.app.cur = 1.0
        self.app.freeze_frame()
        self.assertEqual(self.track("v", 0), [(0.0, 1.0), (1.0, 3.0), (3.0, 22.0)])
        self.assertEqual(self.track("a", 0), [(0.0, 1.0), (3.0, 22.0)])
        self.assertEqual(self.app.clips[-1]["zoom"], 0.5)
        im = self.ffmpeg_frame(2.0)
        r, g, b = im.getpixel((im.width // 2, im.height // 2))[:3]
        self.assertAlmostEqual(g, (20 + 4 * 30 - 16) * 255 / 219, delta=6)

    def test_box_select(self):
        self.add("wide30.mp4", "wide30.mp4")
        self.app.zoom_fit()
        self.app.pps /= 2
        self.app.draw_timeline()
        y0, y1 = self.app.row_of("v", 0)[2:]
        x = self.app.t2x(9.0)
        self.click(self.app.tl, x, y0 + 5, (self.app.t2x(6.0), y1 - 5), 0x1)
        self.assertEqual({c["start"] for c in self.app.clips if c["id"] in self.app.sel}, {4.0})
        self.assertEqual(len(self.app.sel), 2)

    def test_ripple_trim_with_the_mouse(self):
        self.add("wide30.mp4", "wide30.mp4")
        self.app.snap.set(False)
        self.app.zoom_fit()
        y = self.app.row_of("v", 0)[2] + 10
        x = lambda t: self.app.t2x(t)
        self.click(self.app.tl, x(4.0) - 2, y, (x(3.0) - 2, y), 0x4)
        near = lambda: [(round(s, 1), round(e, 1)) for s, e in self.track("v", 0)]
        self.assertEqual(near(), [(0.0, 3.0), (3.0, 7.0)])
        self.assertEqual(self.track("a", 0), self.track("v", 0))
        self.click(self.app.tl, x(3.0) - 2, y, (x(3.5) - 2, y), 0x4)   # and longer again
        self.assertEqual(near(), [(0.0, 3.5), (3.5, 7.5)])
        self.click(self.app.tl, x(3.5) + 3, y, (x(4.5) + 3, y), 0x4)   # the start of the second one
        self.assertEqual(near(), [(0.0, 3.5), (3.5, 6.5)])
        self.assertEqual([round(c["inp"], 1) for c in self.app.clips], [0.0, 0.0, 1.0, 1.0])
        self.app.snap.set(True)


class Projects(Case):
    def test_save_and_open(self):
        self.add("wide30.mp4", "logo.png")
        self.app.clips[0]["zoom"] = 1.5
        self.app.add_text(1.0)
        self.pump(0.05)
        want = sorted((c["kind"], c["track"], round(c["start"], 3), c.get("caption"), c.get("zoom"))
                      for c in self.app.clips)
        self.app.project_path = str(TMP / "p.qedit")
        self.assertTrue(self.app.save_project())
        self.assertFalse(self.app.is_dirty())
        self.app.reset_project()
        self.app.open_project(str(TMP / "p.qedit"))
        got = sorted((c["kind"], c["track"], round(c["start"], 3), c.get("caption"), c.get("zoom"))
                     for c in self.app.clips)
        self.assertEqual(got, want)
        self.assertFalse(self.app.is_dirty())

    def test_template_stretches_to_the_video(self):
        self.add("logo.png", drop=(0, 1))
        self.assertTrue(self.app.save_template(ce.TEMPLATES_DIR / "t", "t", list(self.app.clips), True))
        self.app.start_project(ce.TEMPLATES_DIR / "t", (640, 360))
        self.add("wide60_two_sounds.mp4")
        self.assertEqual(self.track("v", 1), [(0, 6)])

    def test_recovery_after_a_crash(self):
        self.add("wide30.mp4")
        self.app.autosave()
        self.assertTrue(self.app.recovery.exists())
        self.assertEqual(ce.lost_projects(), [])   # this window is alive: nothing is lost
        left = ce.RECOVERY_DIR / "999-1.qedit"     # what a crashed window leaves behind
        shutil.copy(self.app.recovery, left)
        self.app.reset_project()
        self.assertFalse(self.app.recovery.exists())
        self.assertTrue(self.app.offer_recovery())
        self.assertEqual(self.track("v", 0), [(0, 4)])
        self.assertTrue(self.app.is_dirty())
        self.assertFalse(left.exists())
        self.app.project_path = str(TMP / "saved.qedit")
        self.app.save_project()
        self.assertFalse(self.app.recovery.exists())

    def saved(self, name="p.qedit"):
        self.app.project_path = str(TMP / name)
        self.assertTrue(self.app.save_project())
        return self.app.project_path

    def test_missing_file_stays_and_is_found_again(self):
        moved = TMP / "gone here.mp4"
        shutil.copy2(media("wide30.mp4"), moved)
        clips = self.add("gone here.mp4", "logo.png")
        clips[0]["zoom"] = 1.3
        path = self.saved()
        (TMP / "elsewhere" / "deep").mkdir(parents=True)
        self.app.reset_project()
        self.app.media.pop(str(moved))
        os.replace(moved, TMP / "elsewhere" / "deep" / "Gone Here.mp4")
        ce.filedialog.askdirectory = lambda **k: ""   # not now
        self.app.open_project(path)
        self.assertEqual(len(self.app.clips), 3)
        self.assertTrue(self.app.offline(self.app.clips[0]))
        self.ffmpeg_frame(1.0)                          # black, but it renders
        self.saved()                                    # saving keeps them too
        ce.filedialog.askdirectory = lambda **k: str(TMP / "elsewhere")
        self.app.open_project(path)
        self.assertFalse(any(self.app.offline(c) for c in self.app.clips))
        self.assertEqual((self.app.clips[0]["zoom"], self.app.clips[0]["dur"]), (1.3, 4.0))

    def test_replace_file_keeps_cuts(self):
        self.add("wide60_two_sounds.mp4")
        self.app.cur = 5.0
        self.app.split()
        self.app.replace_files({media("wide60_two_sounds.mp4"): media("wide30.mp4")})   # only 4 s
        self.assertEqual(self.track("v", 0), [(0, 4), (5, 5.05)])
        self.app.undo()
        self.assertEqual(self.track("v", 0), [(0, 5), (5, 6)])

    def test_project_survives_deleting_its_template(self):
        self.add("logo.png")
        self.assertTrue(self.app.save_template(ce.TEMPLATES_DIR / "Gone", "Gone", self.app.clips, True))
        self.app.start_project(ce.TEMPLATES_DIR / "Gone", (640, 360))
        path = self.saved()
        shutil.rmtree(ce.TEMPLATES_DIR / "Gone")
        self.app.open_project(path)
        self.assertEqual([b for b in self.boxes if "Missing" in b[1][0]], [])
        self.assertTrue(os.path.exists(self.app.clips[0]["path"]))

    def test_template_without_stretch_and_same_names(self):
        (TMP / "other").mkdir(exist_ok=True)
        for name in ("logo.png", "Logo.png", "x/logo.png"):
            f = TMP / "other" / name.replace("/", "_") if "/" in name else TMP / "other" / name
            f.parent.mkdir(exist_ok=True)
            shutil.copy2(media("logo.png"), f)
        (TMP / "third").mkdir(exist_ok=True)
        shutil.copy2(media("logo.png"), TMP / "third" / "LOGO.png")
        self.add("logo.png", "other/logo.png", "third/LOGO.png")
        self.app.clips[0]["fill"] = True
        self.assertTrue(self.app.save_template(ce.TEMPLATES_DIR / "T", "T", self.app.clips, False))
        d = ce.json.loads((ce.TEMPLATES_DIR / "T" / "template.qedit").read_text(encoding="utf-8"))
        self.assertEqual(len({c["rel"].lower() for c in d["clips"]}), 3)
        self.assertFalse(any("fill" in c for c in d["clips"]))

    def test_template_dialog_stays_small(self):
        self.add("wide30.mp4")
        for i in range(120):
            self.app.clips.append({"id": self.app.new_id(), "kind": "v", "track": 0, "start": 10 + i,
                                   "inp": 0.0, "dur": 1.0, "link": None, "caption": f"line {i}",
                                   "path": self.app.caption_media()})
        d = ce.TemplateSaveDialog(self.app)
        d.update()
        self.assertLess(d.winfo_height(), 600)
        d.destroy()

    def test_damaged_files(self):
        bad = TMP / "bad.qedit"
        for text in ("[]", "{", '{"app": "q-edit", "clips": 5}', '{"app": "q-edit", "frame": "x"}',
                     '{"app": "q-edit", "clips": [{"id": 1}, 7, {"id": 1, "kind": "v", "track": 0, '
                     '"path": "nope.mp4", "start": 0, "inp": 0, "dur": "NaN"}], "frame": [640, 360]}'):
            bad.write_text(text, encoding="utf-8")
            self.app.open_project(str(bad))
            self.pump(0.02)
            self.assertEqual(self.app.clips, [], text)
        (ce.TEMPLATES_DIR / "Broken").mkdir(parents=True, exist_ok=True)
        (ce.TEMPLATES_DIR / "Broken" / "template.qedit").write_text('{"template": 3}', encoding="utf-8")
        ce.list_templates()

    def test_reopening_the_open_project_after_saving(self):
        self.add("wide30.mp4")
        path = self.saved()
        self.add("logo.png")
        ce.messagebox.askyesnocancel = lambda *a, **k: True   # "Save changes?" yes
        self.app.open_project(path)
        self.assertEqual(len(self.app.clips), 3)

    def test_frame_rate_of_a_project(self):
        self.add("wide60_two_sounds.mp4")
        self.app.set_project((640, 360), 24.0)
        self.app.open_project(self.saved())
        self.assertEqual((self.app.pfps, self.app.fps_fixed), (24.0, True))
        self.app.set_project((640, 360), None)
        self.assertEqual(self.app.pfps, 60)
        data = self.app.project_data()          # as 1.14 saved it: 30 fps whatever the video is
        data.update(format=1, fps=30.0)
        self.app.load_project_data(data, TMP)
        self.assertEqual(self.app.pfps, 60)

    def test_one_message_for_bad_files(self):
        for n in "ab":
            (TMP / f"bad_{n}.mp4").write_bytes(b"not a video")
        self.assertEqual(len(self.add("bad_a.mp4", "wide30.mp4", "bad_b.mp4")), 2)
        self.assertEqual(len(self.boxes), 1)

    def test_markers_and_tracks_are_saved(self):
        self.add("wide30.mp4")
        self.app.markers = [[1.0, "One"], [2.0, ""]]
        self.app.set_track("a", 0, "vol", -6)
        self.app.set_track("a", 0, "name", "Voice")
        path = str(TMP / "markers.qedit")
        self.app.project_path = path
        self.app.save_project()
        self.app.start_project(None, (640, 360))
        self.assertEqual(self.app.markers, [])
        self.app.open_project(path)
        self.assertEqual(self.app.markers, [[1.0, "One"], [2.0, ""]])
        self.assertEqual(self.app.atracks, [{"muted": False, "vol": -6, "name": "Voice"}])

    def test_filmstrip_and_waveform_are_kept(self):
        path = str(TMP / "kept.mp4")
        shutil.copy2(media("wide60_two_sounds.mp4"), path)
        m = dict(ce.probe(path), image=False)
        step, new = ce.saved_thumbs(path, m)
        waves = [ce.saved_peaks(path, k) for k in (0, 1)]
        self.assertNotEqual(*waves)
        real, ce.subprocess.run = ce.subprocess.run, None   # nothing may start FFmpeg now
        try:
            again = ce.saved_thumbs(path, m)
            self.assertEqual([ce.saved_peaks(path, k) for k in (0, 1)], waves)
        finally:
            ce.subprocess.run = real
        self.assertEqual((again[0], len(again[1]), again[1][0].size), (step, len(new), new[0].size))
        diff = ImageStat.Stat(ImageChops.difference(new[5], again[1][5])).mean
        self.assertLess(max(diff), 8)
        os.utime(path, (1, 1))   # changed: read again
        self.assertFalse(list(ce.strip_file(path, "thumbs2").parent.glob(
            ce.strip_file(path, "thumbs2").name + "*")))

    def test_projects_window(self):
        a = self.app
        self.add("wide30.mp4")
        a.frame = Image.new("RGB", (320, 180), "red")
        a.project_path = str(TMP / "with picture.qedit")
        a.save_project()
        self.assertTrue(ce.project_picture(Path(a.project_path).resolve()).exists())
        self.assertTrue(a.save_template(ce.TEMPLATES_DIR / "tall", "tall one", list(a.clips), False))
        a.settings["frame"] = [3840, 2160]

        def window():
            a.new_project()
            self.root.update()
            return next(w for w in self.root.winfo_children() if isinstance(w, ce.ProjectPicker))
        w = window()
        self.assertEqual(w.choice, ("size", (1920, 1080)))   # 4K is wide
        w.click(("size", (1080, 1920)))
        self.assertEqual(ce.size_of(w.res.get()), (1080, 1920))
        w.res.set("1000x1000")
        self.assertEqual(w.choice, ("size", (1080, 1080)))
        w.res.set("1000x700")
        self.assertIsNone(w.choice)
        w.click(("template", ce.TEMPLATES_DIR / "tall"))
        self.assertEqual((ce.size_of(w.res.get()), w.del_btn.winfo_manager()), ((640, 360), "pack"))
        w.click(("size", (1080, 1350)))
        w.create()
        self.assertEqual(((a.vw, a.vh), a.clips), ((1080, 1350), []))
        path = a.settings["recent"][0]
        w = window()
        w.click(("recent", path))
        self.assertEqual((len(a.clips), a.project_path), (2, path))
        old, ce.filedialog.askopenfilename = ce.filedialog.askopenfilename, lambda **k: media("tall30_silent.mp4")
        try:
            window().click(("video", None))
        finally:
            ce.filedialog.askopenfilename = old
        self.assertEqual((a.vw, a.vh), ce.probe(media("tall30_silent.mp4"))["size"])
        self.assertIsNone(a.project_path)
        shutil.rmtree(ce.TEMPLATES_DIR / "tall")

    def test_ago(self):
        now = time.time()
        for secs, text in ((5, "just now"), (90, "1 minute ago"), (7300, "2 hours ago"), (90000, "1 day ago")):
            self.assertEqual(ce.ago(now - secs), text)
        self.assertRegex(ce.ago(now - 86400 * 100), r"\d\d \w+ \d{4}")


class Picture(Case):
    def test_preview_matches_export(self):
        v = self.add("wide30.mp4")[0]
        logo = self.add("logo.png", drop=(0, 1))[0]
        self.assertSamePicture(1.0)
        v.update(zoom=1.3, pos_x=40.0, pos_y=-20.0, crop_l=10.0, flip_h=True)
        logo.update(zoom=0.4, rotation=20.0, opacity=60.0, pos_x=-120.0, fade_in=2.0)
        self.assertSamePicture(1.0)

    def test_text_matches_export(self):
        self.add("wide30.mp4")
        self.app.add_text(0.0)
        self.pump(0.05)
        self.app.clips[-1].update(caption="Hello there", zoom=1.5)
        self.assertSamePicture(1.0)

    def test_playback_reads_frames(self):
        self.add("wide30.mp4")
        self.app.mute.set(True)
        self.app.play()
        self.wait(lambda: self.app.cur > 0.3)
        self.app.pause()
        self.assertIsNone(self.app.player)

    def test_scrubbing_updates_the_picture(self):
        self.add("wide60_two_sounds.mp4")
        self.wait(lambda: self.app.frame is not None and not self.app.still_busy)
        self.app.tdrag = {"mode": "scrub"}
        seen = []
        end = time.perf_counter() + 1.5
        t = 0.0
        while time.perf_counter() < end:   # the mouse never rests
            t += 0.02
            self.app.seek(t)
            self.root.update()
            if not seen or self.app.frame is not seen[-1]:
                seen.append(self.app.frame)
            time.sleep(0.01)
        self.app.tdrag = None
        self.assertGreater(len(seen), 3)

    def test_no_black_flash_between_clips(self):
        first = self.add("white.mp4")[0]
        self.app.clips = [dict(first, id=self.app.new_id(), start=i * 0.337, inp=i * 0.29, dur=0.337)
                          for i in range(8)]
        self.app.clips[3]["zoom"] = 1.2   # not joined with its neighbours
        self.export("flash.mp4")
        self.assertGreater(min(self.greys(TMP / "flash.mp4")), 200)

    def test_split_of_a_faded_clip(self):
        clips = self.add("wide30.mp4")
        for c in clips:
            c.update(fade_in=1.0, fade_out=2.0)
        self.app.cur = 3.0
        self.app.split()
        left, right = sorted((c for c in self.app.clips if c["kind"] == "v"), key=lambda c: c["start"])
        self.assertEqual((left.get("fade_in"), left.get("fade_out")), (1.0, None))
        self.assertEqual((right.get("fade_in"), right.get("fade_out")), (None, 1.0))   # clip is 1 s
        self.assertSamePicture(3.5)
        self.export()

    def test_phone_photo_is_upright(self):
        photo = self.add("phone.jpg")[0]
        self.assertEqual(self.app.media[photo["path"]]["size"], (200, 300))
        self.assertSamePicture(1.0)

    def test_transparent_picture(self):
        self.add("wide30.mp4")
        self.add("half clear.png", drop=(0, 1))
        self.assertSamePicture(1.0)

    def test_playback_goes_on_over_many_cuts(self):
        self.cuts([(i * 0.4, 0.1) for i in range(30)])
        self.assertGreater(len(self.app.windows(0, 3, "30", "v")), 1)
        self.app.mute.set(True)
        took = []
        while len(took) < 3 and min(took, default=9) >= 2.7:   # again if the PC was busy just then
            self.app.cur = 0.0
            self.app.play()
            self.wait(lambda: self.app.cur > 2.3)
            took.append(time.perf_counter() - self.app.t0)
            self.app.pause()
        self.assertLess(min(took), 2.7)   # no pause between the windows

    def test_failed_playback_stops(self):
        self.add("wide30.mp4")
        self.app.clips[0]["path"] = media("gone.mp4")
        self.app.media[media("gone.mp4")] = self.app.media[media("wide30.mp4")]
        self.app.clips = self.app.clips[:1]
        self.app.play()
        self.wait(lambda: self.app.player is None)
        self.pump(0.2)
        self.assertIsNone(self.app.player)
        self.assertRegex(self.app.status.cget("text"), "could not be (played|read)")

    def test_an_error_does_not_stop_the_messages(self):
        self.app.q.put(("peaks",))   # broken on purpose
        self.app.on_error, shown = lambda *exc: seen.append(exc[0]), self.app.on_error
        seen = []
        self.pump(0.2)
        self.app.on_error = shown
        self.assertEqual(seen, [IndexError])
        self.add("wide30.mp4")
        self.app.frame = None
        self.app.fetch_frame()
        self.wait(lambda: self.app.frame is not None)

    def test_big_text_and_backslashes(self):
        self.add("white.mp4")
        self.app.add_text()
        self.app.clips[-1].update(caption="D:\\new", zoom=2.5)
        self.assertSamePicture(1.0, limit=4.0)

    def test_colours_and_filters_match_the_export(self):
        self.add("wide30.mp4")
        c = self.app.clips[0]
        # (far beyond this, colours too bright to show are clipped a little differently)
        for look in [*ce.FILTERS.values(), {"bright": 30.0, "contrast": 30.0, "satur": 40.0, "temp": -40.0},
                     {"temp": 100.0, "opacity": 60.0, "rotation": 15.0}]:
            for k in (*ce.COLOURS, "opacity", "rotation"):
                c.pop(k, None)
            c.update(look)
            with self.subTest(look):
                self.assertSamePicture(1.0, limit=5.0)
        c.update(satur=-100.0, temp=0.0)
        r, g, b = self.ffmpeg_frame(1.0).resize((1, 1)).getpixel((0, 0))
        self.assertLess(max(r, g, b) - min(r, g, b), 4)

    def test_blurred_background_matches_the_export(self):
        self.app.start_project(None, (360, 640))
        for look in ({}, {"rotation": 20.0, "pos_y": 100.0}, {"opacity": 50.0, "temp": 30.0},
                     {"fade_in": 2.0, "slow_zoom": 30.0}, {"crop_l": 30.0, "flip_h": True}):
            self.app.clips = []
            self.add("wide30.mp4")
            self.app.clips[0].update(look, blur_bg=True)
            with self.subTest(look):
                self.assertSamePicture(1.0, limit=6.0)   # hard edges of strong colours
        top = self.ffmpeg_frame(3.0).crop((0, 0, 360, 100))
        self.assertGreater(ImageStat.Stat(top.convert("L")).mean[0], 15)   # not a black bar

    def test_blurred_background_of_a_picture(self):
        self.app.start_project(None, (360, 640))
        for name in ("logo.png", "half clear.png"):
            for zoom in (0.0, 40.0, -40.0):
                self.app.clips = []
                self.add(name)
                self.app.clips[0].update(blur_bg=True, slow_zoom=zoom)
                with self.subTest(name, zoom=zoom):
                    self.assertSamePicture(1.0, limit=3.0)

    def test_slow_zoom_matches_the_export(self):
        self.add("wide30.mp4")
        c = self.app.clips[0]
        c.update(slow_zoom=50.0, zoom=0.7)
        for t in (0.0, 2.0, 3.9):
            with self.subTest(t):
                self.assertSamePicture(t, limit=4.0)
        self.app.cur = 2.0
        self.app.split()
        self.export("zoom.mp4")
        self.assertEqual(ce.probe(str(TMP / "zoom.mp4"))["size"], (640, 360))

    def test_fit_and_fill(self):
        self.app.start_project(None, (360, 640))
        self.add("wide30.mp4")
        c = self.app.clips[0]
        self.assertIn("another shape", self.app.status.cget("text"))
        self.app.select({c["id"]})
        self.app.fit_frame(True)
        c = self.app.clips[0]
        x, y, w, h, _ = self.app.clip_geom(c)
        self.assertEqual((x, y, round(h)), (180, 320, 640))
        self.assertGreater(w, 1000)
        self.app.fit_frame(False)
        self.assertNotIn("zoom", self.app.clips[0])

    def test_blur_box_matches_the_export(self):
        self.add("wide60_two_sounds.mp4")
        self.app.cur = 0.5
        self.app.add_blur()
        c = self.app.clips[-1]
        self.assertEqual((c["track"], round(c["dur"], 2)), (1, 5.5))
        c["pos_x"] = -9000.0   # outside: how much the two differ without a box
        W, H = self.app.preview_size()
        self.assertIsNone(ce.hidden_spot(c, 640, 360, W, H))
        plain = self.difference(1.0)
        for look in ({}, {"strength": 100.0, "pos_x": 100.0, "pos_y": 60.0}, {"hide": "Squares"},
                     {"hide": "Squares", "strength": 0.0, "zoom": 2.0}, {"pos_x": -300.0}):
            for k in ("strength", "pos_x", "pos_y", "hide", "zoom"):
                c.pop(k, None)
            c.update(look)
            with self.subTest(look):
                self.assertLess(self.difference(1.0), plain + 0.6)
                x, y, w, h, _ = ce.hidden_spot(c, 640, 360, W, H)
                self.assertLess(self.difference(1.0, (x, y, x + w, y + h)), 6 + plain / 2)
        c.pop("pos_x")
        c.update(box_w=100.0, box_h=100.0, strength=100.0)

        def detail(t):
            im = self.ffmpeg_frame(t).convert("L")
            return ImageStat.Stat(ImageChops.difference(im, ImageChops.offset(im, 1, 0))).mean[0]
        self.assertGreater(detail(0.4), 1.5 * detail(1.0))   # only while the box is there
        self.assertEqual(self.app.caption_list(), [])

    def test_blur_box_in_the_inspector(self):
        self.add("wide30.mp4")
        self.key("b")
        self.assertEqual(self.app.insp_kind, "b")
        self.app.insp_set("b", "box_w", 50)
        self.app.insp_end()
        self.assertEqual(self.app.clip_geom(self.app.clips[-1]), (320, 180, 320, 72, 0.0))
        p = self.export("blurred.mp4")
        self.assertAlmostEqual(p["dur"], 4.0, delta=0.05)


class Export(Case):
    def test_export(self):
        self.add("wide30.mp4", "logo.png")
        info = self.export()
        self.assertEqual(info["size"], (640, 360))
        self.assertAlmostEqual(info["dur"], 9.0, delta=0.15)
        self.assertTrue(info["audio"])

    def test_export_range_and_size(self):
        self.add("wide60_two_sounds.mp4")
        self.app.mark_in, self.app.mark_out = 1.0, 3.0
        self.app.outsize.set("360x640")
        info = self.export()
        self.app.outsize.set("")
        self.assertEqual(info["size"], (360, 640))
        self.assertAlmostEqual(info["dur"], 2.0, delta=0.1)
        self.assertAlmostEqual(info["fps"], 60, places=0)

    def test_cancel_keeps_the_old_file(self):
        self.add("wide60_two_sounds.mp4")
        out = TMP / "keep.mp4"
        out.write_bytes(b"the old export")
        s = dict(container="mp4", codec="libx264", speed=2, mode="quality", quality=100,
                 fps="Source", audio="AAC", abr="128")
        self.app.start_export(str(out), s, ce.CODECS[0], 0)
        self.app.export()   # the button is "Cancel export" now
        self.wait(lambda: self.app.export_proc is None)
        self.assertEqual(out.read_bytes(), b"the old export")
        self.assertEqual(list(TMP.glob("*.exporting*")), [])

    def test_never_exports_over_a_source(self):
        self.add("wide30.mp4")
        self.assertTrue(self.app.uses_file(media("wide30.mp4").upper()))
        self.assertFalse(self.app.uses_file(media("new.mp4")))

    def check_numbered(self, pieces, total):
        """The exported frames must be exactly the ones the cuts ask for."""
        got = self.greys(TMP / "out.mp4")
        want = [20 + 4 * (round(inp * 30 + k) % 50) for inp, dur in pieces
                for k in range(round(dur * 30))]
        self.assertEqual(len(got), round(total * 30))
        off = [i for i, (a, b) in enumerate(zip(got, want)) if abs(a - b) > 2]
        self.assertEqual(off, [], f"{len(off)} of {len(got)} frames are not the right one")

    def test_cuts_are_frame_exact(self):
        pieces = [(i * 37 % 500 / 30, (3 + i * 7 % 11) / 30) for i in range(12)]
        total = self.cuts(pieces)
        self.export(quality=95)
        self.check_numbered(pieces, total)

    def test_hundred_cuts(self):
        """Far more files than a Windows command line holds; rendered in windows."""
        pieces = [(i * 53 % 550 / 30, (4 + i * 5 % 9) / 30) for i in range(100)]
        total = self.cuts(pieces)
        plan = self.app.export_plan("x.mp4", dict(container="mp4", audio="AAC", fps="Source", speed=0,
                                                 mode="quality", quality=90, abr="128"), ce.CODECS[0], 0)
        self.assertGreater(len(plan["pictures"]), 1)
        info = self.export(quality=95)
        self.check_numbered(pieces, total)
        self.assertTrue(info["audio"])
        self.assertAlmostEqual(info["dur"], total, delta=0.05)

    def test_sound_has_no_clicks_at_cuts(self):
        """A sine cut at whole periods must go on as if it were never cut."""
        self.cuts([(1.0, 0.4), (3.0, 0.4), (2.0, 0.4), (5.0, 0.4)])
        cmds = self.app.sound_cmds(0, 1.6)
        self.assertEqual(len(cmds), 1)
        raw = subprocess.run(cmds[0], capture_output=True).stdout
        a = ce.array("h", raw)[::2]
        self.assertEqual(len(a), 76800)
        steps = [abs(a[i + 1] - a[i]) for i in range(2000, len(a) - 2000)]
        self.assertLess(max(steps), 1.6 * sorted(steps)[len(steps) * 95 // 100])

    def test_very_long_command(self):
        cmd, cwd = ce.long_cmd(["ffmpeg"] + ["-i", media("wide30.mp4")] * 900 +
                               ["-filter_complex", "x" * 40000, "out"])
        self.assertLess(len(subprocess.list2cmdline(cmd)), 30000)
        self.assertEqual(os.path.normcase(cwd), os.path.normcase(str(TMP)))

    def flash_and_beep(self, path):
        """When the picture turns white and when the beep starts, in seconds."""
        greys = self.greys(path)
        raw = subprocess.run(["ffmpeg", "-v", "error", "-i", str(path), "-ac", "1", "-af",
                              "aresample=48000:async=1:first_pts=0", "-f", "s16le", "-"],
                             capture_output=True).stdout
        a = ce.array("h", raw)
        return (next(i for i, g in enumerate(greys) if g > 128) / 30,
                next(i for i, v in enumerate(a) if abs(v) > 3000) / 48000)

    def test_picture_and_sound_stay_in_sync(self):
        for name in ("screen.mp4", "late.mp4"):
            for inp in (0.0, 1.5):
                self.app.reset_project()
                self.app.start_project(None, (320, 180))
                for c in self.add(name):
                    c.update(inp=inp, dur=c["dur"] - inp)
                self.app.pfps = 30.0
                self.export("sync.mp4")
                flash, beep = self.flash_and_beep(TMP / "sync.mp4")
                self.assertAlmostEqual(flash, 3.0 - inp, delta=0.05, msg=f"{name} from {inp}")
                self.assertAlmostEqual(beep, 3.0 - inp, delta=0.05, msg=f"{name} from {inp}")

    def test_waveform_of_late_sound(self):
        peaks = ce.extract_peaks(media("late.mp4"))
        self.assertAlmostEqual(next(i for i, v in enumerate(peaks) if v > 60) / ce.PEAKS_PER_SEC, 3.0,
                               delta=0.05)

    def test_colours(self):
        """A picture and a normal video keep their colour, and the file says how to read it."""
        color = (200, 60, 40)
        Image.new("RGB", (1280, 720), color).save(TMP / "flat.png")
        self.app.set_frame((1280, 720))
        self.add("flat.png")
        self.app.clips[0]["dur"] = 0.5
        for opacity in (100, 99.9):   # 99.9: the way through RGBA
            self.app.clips[0]["opacity"] = opacity
            self.export("flat.mp4", quality=95)
            tags = subprocess.run(["ffprobe", "-v", "error", "-show_entries", "stream=color_space,"
                                   "color_transfer,color_primaries,color_range", "-of", "csv=p=0",
                                   str(TMP / "flat.mp4")], capture_output=True, text=True).stdout
            self.assertEqual(tags.strip(), "tv,bt709,bt709,bt709")
            got = ce.grab_frame(str(TMP / "flat.mp4"), 0.2).getpixel((640, 360))
            self.assertLess(max(abs(a - b) for a, b in zip(got, color)), 5, got)

    def test_too_big_for_the_target_is_done_again(self):
        self.add("wide60_two_sounds.mp4")
        real, sizes = os.path.getsize, []

        def getsize(p):   # the first try comes out twice as big as asked for
            if "exporting" in str(p):
                sizes.append(1)
                return 2 * 1048576 if len(sizes) == 1 else real(p)
            return real(p)
        ce.os.path.getsize = getsize
        try:
            self.export("small.mp4", mode="size", target="1", kbps=900)
        finally:
            ce.os.path.getsize = real
        self.assertEqual(len(sizes), 2)
        self.assertLess(self.app.export_args[3], 500)

    def test_encoders_are_found(self):
        codecs, _ = REAL_DETECT()
        self.assertIn("libx264", [c[1] for c in codecs])

    def dialog(self):
        d = ce.ExportDialog(self.app)
        d.update()
        return d

    def test_every_preset_exports(self):
        self.add("wide60_two_sounds.mp4")
        self.app.mark_out = 0.5
        d = self.dialog()
        done = []
        ce.filedialog.asksaveasfilename = lambda **k: str(TMP / f"p{len(done)}.{k['defaultextension'][1:]}")
        names = list(d.presets())
        d.destroy()
        for name in names:
            with self.subTest(name):
                d = self.dialog()
                d.v["preset"].set(name)
                d.go()
                self.wait(lambda: self.app.export_proc is None, 60)
                p = ce.probe(self.app.export_out)
                self.assertAlmostEqual(p["dur"], 0.5, delta=0.1)
                self.assertEqual((p["video"], p["audio"]), (name != "Sound only", name != "GIF"))
                done.append(name)
        self.assertEqual(self.boxes, [])
        self.assertEqual(len(done), len(names))

    def test_sound_and_gif_with_many_cuts(self):
        self.cuts([(i * 0.3, 0.1) for i in range(40)])
        for ext, codec in (("wav", None), ("m4a", None), ("gif", None)):
            p = self.export(f"many.{ext}", container=ext)
            self.assertAlmostEqual(p["dur"], 4.0, delta=0.1, msg=ext)

    def test_own_preset(self):
        self.add("wide30.mp4")
        d = self.dialog()
        ce.simpledialog.askstring = lambda *a, **k: "Mine"
        d.v["container"].set("mkv")
        d.v["quality"].set(33)
        self.assertEqual(d.v["preset"].get(), "Custom")
        d.save_preset()
        d.v["preset"].set("Balanced")
        d.v["preset"].set("Mine")
        self.assertEqual((d.v["container"].get(), d.v["quality"].get()), ("mkv", 33))
        d.delete_preset("Mine")
        self.assertNotIn("Mine", d.presets())
        d.destroy()

    def test_dialog_warns(self):
        self.add("wide30.mp4")
        self.add("music.wav", drop=(0, 1))
        self.app.mark_in = 1.0
        d = self.dialog()
        self.assertIn("no picture after 0:04.00", d.warn.cget("text"))
        self.assertIn("0:01.00 – 0:10.00", d.warn.cget("text"))
        d.v["preset"].set("TikTok, Reels, Shorts")
        self.assertIn("not vertical", d.warn.cget("text"))
        d.destroy()

    def test_save_frame(self):
        self.add("numbered.mp4")
        self.app.cur = 10 / 30
        self.app.outsize.set("200x100")
        self.assertTrue(self.app.save_frame(str(TMP / "frame.png")))
        with Image.open(TMP / "frame.png") as im:
            self.assertEqual(im.size, (200, 100))
            self.assertAlmostEqual(im.convert("L").getpixel((100, 50)), (20 + 40 - 16) * 255 / 219, delta=4)


class Inspector(Case):
    def caption(self, text="Hello"):
        self.app.add_text()
        c = self.app.clips[-1]
        c["caption"] = text
        self.app.refresh_inspector(force=True)
        self.pump(0.05)
        return c

    def test_undo_while_a_slider_step_is_open(self):
        a = self.add("wide30.mp4")
        self.pick(*a)
        self.app.insp_set("v", "zoom", 2.0)
        self.app.undo()          # only the zoom, not the import
        self.assertEqual(len(self.app.clips), 2)
        self.assertNotIn("zoom", self.app.clips[0])
        self.app.redo()
        self.pump(0.6)           # the slider's own timer must not clear the redo list
        self.assertEqual(self.app.clips[0]["zoom"], 2.0)
        self.app.undo()
        self.assertEqual(len(self.app.redo_stack), 1)

    def test_an_edit_right_after_a_slider_is_its_own_step(self):
        a = self.add("wide30.mp4")
        self.pick(*a)
        self.app.insp_set("v", "zoom", 2.0)
        self.app.cur = 1.0
        self.app.split()
        self.app.undo()
        self.assertEqual((len(self.app.clips), self.app.clips[0]["zoom"]), (2, 2.0))
        self.app.undo()
        self.assertNotIn("zoom", self.app.clips[0])

    def test_nothing_changed_is_no_undo_step(self):
        a = self.add("wide30.mp4")
        self.pick(*a)
        n = len(self.app.undo_stack)
        self.app.insp_set("v", "zoom", 1.0)
        self.app.insp_end()
        self.assertEqual(len(self.app.undo_stack), n)

    def test_typed_value_goes_to_the_clip_it_was_typed_for(self):
        a, b = self.add("wide30.mp4"), self.add("tall30_silent.mp4")
        self.pick(*a)
        self.app.refresh_inspector(force=True)
        f = self.app.fields[("v", "zoom")]
        f.edit()
        f.editor.delete(0, "end")
        f.editor.insert(0, "1.5")
        self.app.select({b[0]["id"]})
        self.pump(0.05)
        self.assertEqual(ce.cp(self.app.by_id(a[0]["id"]), "zoom"), 1.5)
        self.assertEqual(ce.cp(self.app.by_id(b[0]["id"]), "zoom"), 1.0)

    def test_wheel_run_is_one_step(self):
        a = self.add("wide30.mp4")
        self.pick(*a)
        self.app.refresh_inspector(force=True)
        n, e = len(self.app.undo_stack), tk.Event()
        e.state, e.delta = 0, 120
        for _ in range(4):
            self.app.fields[("v", "opacity")].set(90)
            self.app.fields[("v", "opacity")].wheel(e)
        self.pump(0.7)
        self.assertEqual(len(self.app.undo_stack), n + 1)

    @staticmethod
    def swipe(widget, up=0, left=0, state=0, x=400, y=60):
        """An event like Tk 9 sends for a touchpad."""
        e = tk.Event()
        e.widget, e.state, e.x, e.y = widget, state, x, y
        packed = (left << 16) + (up & 0xFFFF)
        e.delta = packed if packed < 1 << 31 else packed - (1 << 32)
        return e

    def test_touchpad_movements_are_unpacked_and_collected(self):
        got = []
        f = ce.touchpad(lambda e: got.append(("up", e.delta)), 12, lambda e: got.append(("left", e.delta)))
        for up, left in ((5, 0), (5, 0), (5, 0), (-3, 0), (-30, 0), (0, -25), (0, 13), (-14, 24), (0, 0)):
            f(self.swipe(None, up, left))
        self.assertEqual(got, [("up", 12), ("up", -24), ("left", -24), ("left", 12), ("up", -12), ("left", 24)])
        for total in (1200, -1200):   # tiny steps add up to exactly the same way in both directions
            got.clear()
            f = ce.touchpad(lambda e: got.append(e.delta))
            for _ in range(400):
                f(self.swipe(None, total // 400))
            self.assertEqual(got, [total // 10] * 10)
        got.clear()
        f(self.swipe(None, 100))
        f(self.swipe(None, 100, 700))   # nobody asked for sideways
        self.assertEqual(got, [120])

    def test_touchpad_on_the_timeline(self):
        a = self.app
        self.add("wide30.mp4", "wide30.mp4")
        a.pps, a.view_t = 200.0, 2.0
        f = ce.touchpad(a.on_tl_wheel, 6, a.on_tl_sideways)
        for _ in range(24):
            f(self.swipe(a.tl, left=-5))
        self.assertAlmostEqual(a.view_t, 2.0 + 60 / 200, places=6)     # as far as one notch
        for _ in range(24):
            f(self.swipe(a.tl, up=5))
        self.assertAlmostEqual(a.view_t, 2.0, places=6)
        at = a.x2t(400)
        for _ in range(24):
            f(self.swipe(a.tl, up=5, state=4))    # two fingers apart: Windows sends Ctrl + wheel
        self.assertAlmostEqual(a.pps, 250.0, places=6)
        self.assertAlmostEqual(a.x2t(400), at, places=6)

    def test_touchpad_in_the_inspector(self):
        a = self.app
        self.pick(*self.add("wide30.mp4"))
        a.refresh_inspector(force=True)
        field = a.fields[("v", "zoom")]
        old = field.value
        f = ce.touchpad(field.wheel, 30)
        for _ in range(24):
            f(self.swipe(field.box, up=5))
        self.assertAlmostEqual(field.value, old + 4 * field.step, places=6)
        self.pump(0.1)
        cv = tk.Canvas(self.root, width=100, height=200, scrollregion=(0, 0, 0, 1000))
        cv.place(x=0, y=0)
        self.pump(0.1)
        f = ce.touchpad(lambda e: ce.scroll_list(cv, e), 12)
        for _ in range(48):
            f(self.swipe(cv, up=-5))
        two = cv.yview()[0]
        cv.yview_moveto(0)
        e = tk.Event()
        e.delta = -240
        ce.scroll_list(cv, e)
        self.assertGreater(two, 0.0)
        self.assertAlmostEqual(two, cv.yview()[0], delta=0.01)   # the same way as two notches
        cv.destroy()

    def test_every_wheel_also_listens_to_touchpads(self):
        source = (ce.APP_DIR / "clip_editor.py").read_text(encoding="utf-8")
        self.assertEqual(re.findall(r'\w*bind\w*\("<MouseWheel>"', source), ['bind("<MouseWheel>"'])
        bound = []

        class Widget:
            def bind(self, event, fn):
                bound.append(event)

            def bind_all(self, event, fn, add):
                bound.append((event, add))
        old = tk.TkVersion
        try:
            for tk.TkVersion in (8.6, 9.0):
                ce.on_wheel(Widget(), print)
                ce.on_wheel(Widget(), print, everywhere=True)
        finally:
            tk.TkVersion = old
        self.assertEqual(bound, ["<MouseWheel>", ("<MouseWheel>", "+"), "<MouseWheel>", "<TouchpadScroll>",
                                 ("<MouseWheel>", "+"), ("<TouchpadScroll>", "+")])

    def test_caption_box_follows_the_selection(self):
        one, two = self.caption("one"), self.caption("two")
        self.app.cap_text.focus_force()
        self.pump(0.05)
        self.app.insp_focus = one["id"]
        self.app.select({one["id"]})
        self.pump(0.05)
        self.assertEqual(self.app.cap_text.get("1.0", "end-1c"), "one")
        self.app.cap_text.insert("end", " more")
        self.app.cap_typed()
        self.assertEqual([c["caption"] for c in self.app.clips], ["one more", "two"])
        self.app.undo()
        self.pump(0.05)
        self.assertEqual(self.app.cap_text.get("1.0", "end-1c"), "one")

    def test_crop_can_be_undone(self):
        self.add("wide30.mp4")
        full = list(self.app.crop)
        self.app.ratio.set("1:1")
        self.app.pick_ratio()
        self.assertEqual(self.app.crop, [140.0, 0.0, 360.0, 360.0])
        self.app.undo()
        self.assertEqual((self.app.crop, self.app.ratio.get()), (full, "Free"))
        self.app.redo()
        self.assertEqual((self.app.crop[2], self.app.ratio.get()), (360.0, "1:1"))

    def test_crop_never_gets_empty(self):
        self.add("wide30.mp4")
        for anchor in ((0, 0), (640, 0), (0, 360), (640, 360), (320, 180)):
            for to in ((-50, -50), (700, -50), (-50, 400), (700, 400), (320, 180)):
                self.app.resize_crop(anchor, *to)
                x, y, w, h = self.app.crop
                self.assertGreaterEqual(min(w, h), 2)
                self.assertTrue(x >= 0 and y >= 0 and x + w <= 640 and y + h <= 360)

    def test_mute_and_track_height_can_be_undone(self):
        self.add("wide30.mp4")
        r = next(r for r in self.app.rows() if r[0] == "a")
        x0, y0, x1, y1 = self.app.pill_box(r[2], r[3])
        self.click(self.app.tl, (x0 + x1) // 2, (y0 + y1) // 2)
        self.assertTrue(self.app.atracks[0]["muted"])
        self.app.undo()
        self.assertFalse(self.app.atracks[0]["muted"])
        self.click(self.app.tl, 20, r[3], to=(20, r[3] + 30))
        self.assertEqual(self.app.atracks[0]["h"], r[3] - r[2] + 30)
        self.app.undo()
        self.assertNotIn("h", self.app.atracks[0])

    def test_keys_during_a_drag(self):
        self.add("wide30.mp4")
        y = self.app.row_of("v", 0)[2] + 10
        x = self.app.t2x(1.0)
        self.app.on_tl_press(self.mouse(x, y))
        self.app.on_tl_drag(self.mouse(x + 90, y))
        self.key("Delete")       # waits: the clip is in the mouse's hand
        self.assertEqual(len(self.app.clips), 2)
        self.key("Escape")       # puts it back
        self.app.on_tl_release(self.mouse(x + 90, y))
        self.assertEqual(self.track("v", 0), [(0, 4)])

    def test_save_works_while_typing(self):
        self.caption()
        saved, self.app.save_project = [], self.app.save_project
        fn = self.app.keys["Ctrl+S"]
        self.app.keys["Ctrl+S"] = lambda: saved.append(1)
        self.app.keys_typing.add(self.app.keys["Ctrl+S"])
        self.key("s", 4, self.app.cap_text)
        self.key("BackSpace", 0, self.app.cap_text)   # edits the text, not the timeline
        self.app.keys["Ctrl+S"] = fn
        self.assertEqual((saved, len(self.app.clips)), ([1], 1))

    def test_frame_rate_comes_back_with_undo(self):
        self.add("wide60_two_sounds.mp4")
        self.assertEqual(self.app.pfps, 60)
        self.app.undo()
        self.assertEqual(self.app.pfps, 30)
        self.app.redo()
        self.assertEqual(self.app.pfps, 60)

    def test_crop_box_only_moves_while_cropping(self):
        self.add("wide30.mp4")
        a = self.app
        a.select(set())
        self.pump(0.3)
        corner = [int(v) for v in a.to_cv(0, 0)]
        inside = [int(v) for v in a.to_cv(160, 90)]
        self.click(a.cv, *corner, inside)
        self.assertEqual(a.crop, [0, 0, 640, 360])
        a.undo()
        self.key("c")
        self.root.update()
        corner, inside = ([int(v) for v in a.to_cv(*p)] for p in ((0, 0), (160, 90)))
        self.click(a.cv, *corner, inside)
        self.assertAlmostEqual(a.crop[2], 480, delta=4)
        self.assertTrue(a.cropped())
        middle = [int(v) for v in a.to_cv(400, 225)]
        self.click(a.cv, *middle, (middle[0] - 40, middle[1]))
        self.assertLess(a.crop[0], 150)
        self.assertEqual(cp_pos(a), [(0, 0)])   # the clip under the box stayed where it was
        a.uncrop()
        self.assertFalse(a.cropped())
        self.key("Escape")
        self.assertFalse(a.crop_on)

    def test_empty_preview_opens_files(self):
        a, asked = self.app, []
        old, ce.filedialog.askopenfilenames = ce.filedialog.askopenfilenames, lambda **k: (
            asked.append(1), [media("wide30.mp4")])[1]
        try:
            self.click(a.cv, 200, 100)
        finally:
            ce.filedialog.askopenfilenames = old
        self.assertEqual((len(asked), len(a.clips)), (1, 2))

    def test_toolbar_fits_small_windows(self):
        a = self.app
        try:
            for width in (820, 1100, 1700, 900):
                self.root.geometry(f"{width}x700")
                self.pump(0.3)
                tb = a.marks_box.master
                need = sum(w.winfo_reqwidth() for w in tb.winfo_children() if w.winfo_manager())
                self.assertLessEqual(need, tb.winfo_width(), width)
            self.assertEqual(str(a.labelled[0][0].cget("compound")), "image")
        finally:
            self.root.geometry("1200x900")
            self.pump(0.3)

    def test_window_is_remembered(self):
        a = self.app
        self.pump(0.2)
        a.keep_window()
        saved = ce.load_settings()["window"]
        self.assertEqual(saved["place"][:2], [self.root.winfo_width(), self.root.winfo_height()])
        self.assertTrue(0.2 < saved["split"] < 0.9 and 0.3 < saved["side"] < 0.9, saved)
        for bad in ({"place": [1, 2]}, {"place": "x", "split": "y"}, 5, {"place": [1000, 700, 99999, 0]}):
            a.settings["window"] = bad
            a.open_window()
            self.pump(0.1)
            self.assertLess(self.root.winfo_x(), self.root.winfo_screenwidth())
        self.root.geometry("1200x900")

    def test_fullscreen_preview(self):
        self.add("wide30.mp4")
        a = self.app
        self.pump(0.2)
        before = a.cv.winfo_width(), a.cv.winfo_height(), a.paned.sash_coord(0), a.hpane.sash_coord(0)
        self.key("F11")
        self.pump(0.4)
        self.assertEqual((a.cv.winfo_width(), a.cv.winfo_height()),
                         (self.root.winfo_width() - 12, self.root.winfo_height()))
        self.assertEqual(self.root.winfo_width(), self.root.winfo_screenwidth())
        a.select({a.clips[0]["id"]})
        self.assertEqual(a.hit(a.cv.winfo_width() // 2, a.cv.winfo_height() // 2), (None, None))
        self.key("Escape")
        self.pump(0.5)
        after = a.cv.winfo_width(), a.cv.winfo_height(), a.paned.sash_coord(0), a.hpane.sash_coord(0)
        self.assertEqual(after, before)
        self.assertTrue(a.sel)   # Esc only left the fullscreen

    def test_guides(self):
        self.add("wide30.mp4")
        a = self.app
        for name, n in (("Safe area", 8), ("Thirds", 8), ("None", 0)):
            a.guides.set(name)
            a.pick_guides()
            self.assertEqual(len(a.cv.find_withtag("guide")), n)


class Transitions(Case):
    def two(self, kind="Dissolve", secs=1.0):
        """A white clip, then a video, that comes in at 2.0 s."""
        self.add("white.mp4", "wide30.mp4")
        a, b = sorted((c for c in self.app.clips if c["kind"] == "v"), key=lambda c: c["start"])
        a["dur"] = b["start"] = 2.0
        for c in self.app.clips:
            if c["link"] == b["link"]:
                c.update(start=2.0, trans=secs, trans_kind=kind)
        return a, b

    def test_transitions_match_the_export(self):
        a, b = self.two()
        for kind in ce.TRANSITIONS:
            b["trans_kind"] = kind
            for t in (2.0, 2.3, 2.7, 3.1):
                with self.subTest(kind, t=t):
                    self.assertSamePicture(t, limit=5.0)

    def test_dissolve_is_even_and_has_the_right_length(self):
        self.add("white.mp4", "numbered.mp4")
        a, b = sorted((c for c in self.app.clips if c["kind"] == "v"), key=lambda c: c["start"])
        a["dur"] = 2.0
        self.app.clips = [a, b]
        b.update(start=2.0, dur=2.0, inp=10.0, trans=1.0)   # greys 20, 24, 28, ... from its start
        self.export("dissolve.mp4")
        g = self.greys(media("dissolve.mp4"))
        self.assertEqual(len(g), 120)
        self.assertGreater(min(g[:60]), 230)
        for n in (6, 15, 24):   # 235 (white) goes over into the grey of that frame
            grey = 20 + 4 * n
            self.assertAlmostEqual(g[60 + n], 235 + (grey - 235) * n / 30, delta=9)
        self.assertAlmostEqual(g[95], 20 + 4 * 35, delta=4)

    def test_long_edit_with_transitions(self):
        self.cuts([(i * 0.4, 0.3) for i in range(30)])
        self.app.select({c["id"] for c in self.app.clips})
        self.app.add_transition(seconds=0.1)
        self.assertEqual(sum(1 for c in self.app.clips if c["kind"] == "v" and c.get("trans")), 29)
        p = self.export("many dissolves.mp4")
        self.assertAlmostEqual(p["dur"], 9.0, delta=0.05)

    def test_sound_fades_over(self):
        self.add("tone.wav", drop=(0, 0))
        self.add("music.wav", drop=(2, 0))
        self.app.clips[1].update(trans=1.0)
        self.export("mix.wav", container="wav")
        with wave.open(media("mix.wav")) as w:
            a = array("h")
            a.frombytes(w.readframes(w.getnframes()))

        def level(t):
            return max(map(abs, a[int(t * 48000) * 2:int((t + 0.02) * 48000) * 2])) / 32768
        old, new = level(1.9), level(3.1)
        self.assertGreater(old, 3 * new)
        self.assertAlmostEqual(level(2.5), (old + new) / 2, delta=0.02)

    def test_add_and_remove(self):
        self.add("wide30.mp4", "wide30.mp4")
        self.app.cur = 3.5
        self.app.add_transition()
        self.assertEqual([c.get("trans") for c in self.app.clips], [None, None, 0.5, 0.5])
        self.app.cur = 5.0
        self.app.split()   # the piece on the right doesn't dissolve again
        self.assertEqual(sum(1 for c in self.app.clips if c.get("trans")), 2)
        self.app.cur = 4.0
        self.app.add_transition()
        self.assertFalse(any(c.get("trans") for c in self.app.clips))
        self.app.undo()
        self.assertEqual(sum(1 for c in self.app.clips if c.get("trans")), 2)
        self.app.select({self.app.clips[0]["id"]})
        self.app.add_transition()
        self.assertIn("two clips that touch", self.app.status.cget("text"))


class Sound(Case):
    def level(self, t0, t1, path=None):
        """Loudest sample (0-1) of an exported sound between two times."""
        with wave.open(str(path or TMP / "mix.wav")) as w:
            a = array("h")
            a.frombytes(w.readframes(w.getnframes()))
        return max(map(abs, a[int(t0 * 48000) * 2:int(t1 * 48000) * 2])) / 32768

    def mix(self):
        self.export("mix.wav", container="wav")

    def test_loud_mix_is_limited(self):
        for i in range(3):
            self.add("music.wav", drop=(0, i))
        for c in self.app.clips:
            c["volume"] = 12.0
        self.mix()
        self.assertAlmostEqual(self.level(0, 5), 0.95, delta=0.01)

    def test_track_volume_solo_and_mute(self):
        self.add("music.wav", drop=(0, 0))
        self.add("music.wav", drop=(5, 1))
        self.app.clips[0]["dur"] = 5.0
        self.mix()
        full = self.level(1, 4)
        self.app.set_track("a", 0, "vol", -6)
        self.mix()
        self.assertAlmostEqual(self.level(1, 4) / full, 0.501, delta=0.01)
        self.app.set_track("a", 0, "solo", True)
        self.mix()
        self.assertGreater(self.level(1, 4), 0.01)
        self.assertEqual(self.level(5.1, 9), 0)
        self.app.undo()
        self.app.undo()
        self.assertEqual(self.app.atracks, [{"muted": False}] * 2)

    def test_music_gets_quieter_under_a_voice(self):
        self.app.start_project(None, (640, 360))
        self.add("music.wav", drop=(0, 0))
        self.add("tone.wav", drop=(4, 1))
        self.app.atracks[1]["vol"] = -10
        self.mix()
        both = self.level(4.5, 5.5)
        self.app.atracks[0]["duck"] = True
        self.mix()
        self.assertLess(self.level(4.5, 5.5), both * 0.8)
        alone = self.level(1, 3)
        self.app.atracks[0]["duck"] = False
        self.mix()
        self.assertAlmostEqual(self.level(1, 3), alone, delta=0.005)

    def test_ducking_goes_on_across_stretches(self):
        self.add("music.wav", drop=(0, 0))
        self.add("tone.wav", drop=(0, 1))
        self.app.atracks[0]["duck"] = True
        whole = self.sound(0.0, 2.0)
        parts = self.sound(0.0, 1.0) + self.sound(1.0, 2.0)
        self.assertEqual(len(whole), len(parts))
        self.assertLess(max(abs(a - b) for a, b in zip(whole, parts)), 700)

    def sound(self, a, b):
        out = array("h")
        for cmd in self.app.sound_cmds(a, b):
            out.frombytes(subprocess.run(cmd, capture_output=True).stdout)
        return out

    def test_clean_voice_stays_in_time(self):
        self.add("talk.wav")
        plain = self.sound(0.0, 3.0)
        self.app.clips[0]["clean"] = True
        clean = self.sound(0.0, 3.0)
        self.assertEqual(len(plain), len(clean))

        def onset(a):
            top = max(a)
            return next(i for i, v in enumerate(a) if abs(v) > top * 0.2) / 96000
        self.assertAlmostEqual(onset(plain), onset(clean), delta=0.02)

    def test_auto_volume(self):
        self.add("tone.wav")
        self.app.clips[0]["volume"] = -30.0
        self.app.select({self.app.clips[0]["id"]})
        self.app.auto_volume()
        self.wait(lambda: self.app.clips[0].get("volume") != -30.0)
        self.mix()
        r = subprocess.run(["ffmpeg", "-hide_banner", "-i", str(TMP / "mix.wav"), "-af", "ebur128", "-f",
                            "null", "-"], capture_output=True, text=True)
        self.assertAlmostEqual(float(re.findall(r"I:\s+(-?[\d.]+) LUFS", r.stderr)[-1]), -16.0, delta=0.6)
        self.app.undo()
        self.assertEqual(self.app.clips[0]["volume"], -30.0)

    def test_quiet_parts(self):
        level = bytes([0] * 50 + [90] * 100 + [2] * 100 + [90] * 50 + [1] * 30 + [90] * 20)
        self.assertEqual(ce.quiet_parts(level, 5, 0.4, 0.1), [(0.0, 0.4), (1.6, 2.4)])
        self.assertEqual(ce.quiet_parts(level, 5, 0.2, 0.0), [(0.0, 0.5), (1.5, 2.5), (3.0, 3.3)])

    def test_cut_out_pauses(self):
        clips = self.add("pauses.mp4")
        self.wait(lambda: self.app.peaks.get((media("pauses.mp4"), 0)))
        self.app.add_captions([(None, [(4.0, 4.5, "later", [])])])
        self.app.select({clips[0]["id"]})
        before = self.app.snapshot()
        self.app.cut_pauses()
        d = next(w for w in self.app.root.winfo_children() if isinstance(w, ce.PausesDialog))
        self.assertEqual(len(d.spans), 2)   # sound at 0-1, 2.5-3.5 and 4.5-6 s
        cut = sum(b - a for a, b in d.spans)
        self.assertAlmostEqual(cut, 1.5 + 1.0 - 4 * 0.12, delta=0.1)
        d.go()
        self.assertEqual(self.app.cut_preview, [])
        pics = sorted((c for c in self.app.clips if c["kind"] == "v" and "caption" not in c),
                      key=lambda c: c["start"])
        sounds = sorted((c for c in self.app.clips if c["kind"] == "a"), key=lambda c: c["start"])
        self.assertEqual([(round(c["start"], 3), round(c["inp"], 3), round(c["dur"], 3), c["link"]) for c in pics],
                         [(round(c["start"], 3), round(c["inp"], 3), round(c["dur"], 3), c["link"]) for c in sounds])
        self.assertEqual(len({c["link"] for c in pics}), 3)
        self.assertAlmostEqual(self.app.tl_end(), 6 - cut, delta=0.001)
        self.app.undo()
        self.assertEqual(self.app.snapshot()[0], before[0])

    def test_cut_out_and_keep_the_marked_part(self):
        self.add("wide60_two_sounds.mp4")
        self.add("music.wav", drop=(1, 2))
        self.app.mark_in, self.app.mark_out = 2.0, 3.0
        self.app.cut_marked()
        self.assertEqual((self.app.mark_in, self.app.cur), (None, 2.0))
        self.assertAlmostEqual(self.app.tl_end(), 10.0)
        self.app.undo()
        self.app.mark_in, self.app.mark_out = 2.0, 3.0
        self.app.cut_marked(True)
        self.assertEqual({(c["start"], round(c["dur"], 3)) for c in self.app.clips}, {(0.0, 1.0)})

    def test_music_goes_under_the_video(self):
        self.add("wide30.mp4")
        self.app.cur = 1.0
        self.add("music.wav")
        c = self.app.clips[-1]
        self.assertEqual((c["track"], c["start"], c["dur"], c["fade_out"]), (1, 1.0, 3.0, 0.75))
        self.add("music.wav", drop=(5, 0))
        self.assertEqual((self.app.clips[-1]["start"], self.app.clips[-1]["dur"]), (5, 10.0))

    def test_fast_playback(self):
        self.add("wide30.mp4")
        a = self.app
        a.mute.set(False)
        for rate in (0.5, 2.0, 4.0):
            a.rate = rate
            data = b"".join(ce.run_chain(a.sound_cmds(0.0, 4.0), 1 << 16, ce.Runs().start))
            self.assertAlmostEqual(len(data) / 4 / 48000, 4 / rate, delta=0.001)
        a.mute.set(True)
        a.loop.set(False)
        while a.tl_end() < 20:   # long enough not to end before a busy computer gets to measure
            self.add("wide30.mp4")
        a.cur = 0.0
        self.key("l")
        self.key("l")
        self.key("l")
        self.assertEqual(a.rate, 2.0)
        self.wait(lambda: a.cur > 0.3)
        t, at = time.perf_counter(), a.cur
        self.pump(1.0)
        self.assertAlmostEqual((a.cur - at) / (time.perf_counter() - t), 2.0, delta=0.5)
        self.assertIsNotNone(a.player)
        self.key("k")
        self.assertIsNone(a.player)
        a.loop.set(True)
        a.mute.set(False)

    LIST = """[in#0 @ 1] "OBS Virtual Camera" (video)
[in#0 @ 1]   Alternative name "@device_pnp_1"
[in#0 @ 1] "Mikrofon (\u0170rhang)" (audio)
[in#0 @ 1]   Alternative name "@device_cm_2"
[in#0 @ 1] "Webcam" (audio, video)
Error opening input file dummy.
"""

    def test_microphone_list(self):
        for text in (self.LIST, self.LIST.replace("\n", "\r\n")):
            self.assertEqual(ce.microphones(text), [("Mikrofon (\u0170rhang)", "@device_cm_2"),
                                                    ("Webcam", "Webcam")])

    def record(self, source, use):
        """Runs the dialog with a made-up microphone."""
        old = ce.microphones, ce.mic_input
        ce.microphones, ce.mic_input = lambda: [("Test", "x")], lambda device: source
        try:
            d = ce.VoiceDialog(self.app)
            self.wait(lambda: d.mics)
            d.toggle()
            return use(d)
        finally:
            ce.microphones, ce.mic_input = old

    def test_record_voice(self):
        self.add("wide30.mp4")
        a = self.app
        a.loop.set(True)
        a.cur = 1.0

        def use(d):
            self.wait(lambda: d.rec and d.player and a.cur > 1.6)
            self.assertTrue(a.mute.get() and not a.loop.get())
            d.toggle()
        # beeps every second of real time, so their place shows whether it is in step
        self.record(["-re", "-f", "lavfi", "-i", "sine=f=700:r=48000,volume='lt(mod(t,1),0.1)':eval=frame"], use)
        c = a.clips[-1]
        self.assertEqual((c["kind"], c["track"], c["start"], a.atracks[1].get("name")), ("a", 1, 1.0, "Voice"))
        self.assertGreater(c["inp"], 0.0)
        self.assertGreater(c["dur"], 0.4)
        self.assertTrue(a.loop.get() and not a.mute.get() and a.player is None)
        with wave.open(c["path"]) as w:
            self.assertAlmostEqual(w.getnframes() / 48000, c["inp"] + c["dur"], delta=0.05)
        a.undo()
        self.assertEqual((len(a.clips), len(a.atracks)), (2, 1))

    def test_cancelled_and_broken_recordings(self):
        self.add("wide30.mp4")
        a, files = self.app, ce.USER_DIR / "recordings"

        def cancel(d):
            self.wait(lambda: d.rec and d.rec.samples > 1000)
            path = d.rec.path
            d.destroy()
            self.assertFalse(path.exists())
        self.record(["-re", "-f", "lavfi", "-i", "sine"], cancel)
        self.assertEqual((len(a.clips), self.boxes), (2, []))
        self.record(["-i", "no such device"], lambda d: self.wait(lambda: self.boxes))
        self.assertEqual((len(a.clips), self.boxes[0][0]), (2, "showerror"))


class Captions(Case):
    SRT = ("\ufeff1\r\n00:00:00,500 --> 00:00:01,500\r\nHello <i>there</i>\r\nyou\r\n\r\n"
           "2\r\n00:00:01,500 --> 00:00:03,000\r\n{\\an8}\u0150rült &amp; j\u00f3\r\n")

    def captions(self, n=3):
        self.app.add_captions([(None, [(i, i + 0.9, f"line {i}", [(i, i + 0.4, "line"),
                                                                  (i + 0.4, i + 0.9, str(i))])
                                       for i in range(n)])])
        return self.app.caption_list()

    def test_every_look_matches_the_export(self):
        self.add("white.mp4")
        self.app.add_text()
        c = self.app.clips[-1]
        c["words"] = []
        for name, look in ce.TEXT_STYLES.items():
            for k in ce.TEXT_LOOK:
                c.pop(k, None)
            c.update(look, caption="Some words\nhere", rotation=10.0, opacity=80.0, fade_in=2.0)
            with self.subTest(name):
                self.assertSamePicture(1.0, limit=5.0)

    def test_subtitle_files(self):
        srt = TMP / "t.srt"
        srt.write_bytes(self.SRT.encode("utf-8"))
        self.add("wide30.mp4", "t.srt")
        caps = self.app.caption_list()
        self.assertEqual([(round(c["start"], 2), round(c["dur"], 2), c["caption"]) for c in caps],
                         [(0.5, 1.0, "Hello there\nyou"), (1.5, 1.5, "\u0150rült & jó")])
        self.app.mark_in = 1.0
        self.assertTrue(self.app.export_subtitles(str(TMP / "o.srt")))
        self.assertEqual(ce.parse_subtitles(TMP / "o.srt"),
                         [(0.0, 0.5, "Hello there\nyou"), (0.5, 2.0, "\u0150rült & jó")])
        srt.write_bytes("WEBVTT\n\n01:02.500 --> 01:04.000 align:start\nÁrvíztűrő".encode("cp1250"))
        self.assertEqual(ce.parse_subtitles(srt)[0][:2], (62.5, 64.0))

    def test_captions_follow_a_clip_that_was_edited_meanwhile(self):
        clips = self.add("wide60_two_sounds.mp4")
        job = dict(clips[0])
        self.app.cur = 2.0
        self.app.split()
        right = next(c for c in self.app.clips if c["start"] == 2.0)
        for c in self.app.clips:
            if c["link"] == right["link"]:
                c["start"] = 10.0
        for c in [c for c in self.app.clips if c["id"] == job["id"]]:   # the first second is cut off
            c.update(inp=1.0, dur=1.0, start=0.0)
        self.app.add_captions([(job, [(0.5, 0.9, "gone", []), (1.5, 1.9, "one", []), (3.0, 3.5, "two", [])])])
        self.assertEqual([(round(c["start"], 2), c["caption"]) for c in self.app.caption_list()],
                         [(0.5, "one"), (11.0, "two")])
        n = len(self.app.clips)
        self.app.undo()
        self.assertEqual(len(self.app.clips), n - 2)

    def test_failed_captions_can_be_tried_again(self):
        self.add("wide30.mp4")
        ce.MODELS_DIR.mkdir(exist_ok=True)
        (ce.MODELS_DIR / "m.bin").write_bytes(b"x")
        self.app.start_captions([dict(self.app.clips[0], path=str(TMP / "\u0150 not there.mp4"))], "en",
                                "m.bin", 20)
        self.wait(lambda: self.app.cap_proc is None)
        self.assertEqual([b[0] for b in self.boxes], ["showerror"])
        self.assertIn("not there", self.boxes[0][1][1])

    def test_captions_stay_with_their_project(self):
        self.add("wide30.mp4")
        job = dict(self.app.clips[0])
        self.app.cap_proc, self.app.cap_project = False, self.app.project_no
        self.app.cap_found = [(job, [(0.5, 1.0, "late", [])])]
        self.app.start_project(None, (640, 360))
        self.add("wide30.mp4")
        self.app.finish_captions(True, "")
        self.assertEqual(self.app.caption_list(), [])

    def test_edit_all_captions(self):
        self.captions()
        w = ce.CaptionsWindow(self.app)
        w.old.set("LINE")
        w.new.set("row")
        w.replace()
        w.text.delete("2.0", "3.0")
        w.text.insert("1.end", " / more")
        w.save()
        self.assertEqual([c["caption"] for c in self.app.caption_list()], ["row 0\nmore", "row 2"])
        self.app.undo()
        self.assertEqual(len(self.app.caption_list()), 3)

    def test_one_look_for_all(self):
        caps = self.captions()
        self.app.insp_focus = caps[1]["id"]
        self.app.select({caps[1]["id"]})
        self.app.style_var.set("Loud")
        self.app.pick_style()
        self.app.place_text(0.0)
        self.app.same_look()
        self.app.settings.pop("caption_look_unused", None)
        self.assertEqual({(c.get("upper"), c.get("pos_y")) for c in self.app.caption_list()},
                         {(True, None)})
        self.app.add_captions([(None, [(8, 9, "new", [])])])
        self.assertTrue(self.app.clips[-1]["upper"])
        self.app.settings.pop("caption_look")

    def test_caption_overlaps_go_on_two_tracks(self):
        self.app.add_captions([(None, [(0, 2, "a", []), (1, 3, "b", []), (2, 4, "c", [])])])
        self.assertEqual([c["track"] for c in self.app.caption_list()], [1, 2, 1])

    def test_text_animations_match_the_export(self):
        self.app.set_frame((640, 360))
        self.app.start_project(None, (640, 360))
        self.app.add_captions([(None, [(1.0, 3.0, "one two three four", [
            [1.0, 1.4, "one"], [1.5, 1.9, "two"], [2.0, 2.4, "three"], [2.5, 2.9, "four"]])])])
        c = self.app.clips[-1]
        c.update(zoom=2.0, box=60.0)

        def ink(im):
            """Left, top, right and bottom of what is drawn."""
            return im.convert("L").point(lambda v: 255 * (v > 40)).getbbox()
        for anim, times in (("Pop", (1.0, 1.07, 1.14, 1.4)), ("Slide up", (1.05, 1.1, 1.5)),
                            ("Word by word", (1.1, 1.6, 2.1, 2.8))):
            for lit in (False, True):
                c.update(anim=anim, highlight=lit)
                for t in times:
                    with self.subTest(anim=anim, lit=lit, t=t):
                        a, b = self.ffmpeg_frame(t), self.live_frame(t)
                        self.assertLess(max(ImageStat.Stat(ImageChops.difference(a, b)).mean), 5)
                        for p, q in zip(ink(a), ink(b)):
                            self.assertAlmostEqual(p, q, delta=5)
        c.update(anim="Word by word", highlight=False, box=0.0)
        widths = [ink(self.ffmpeg_frame(t)) for t in (1.1, 1.6, 2.1, 2.8)]
        widths = [r - l for l, _, r, _ in widths]
        self.assertEqual(widths, sorted(set(widths)))   # each time one word more


def run_all(parts=11):
    """Runs all tests spread over several processes, which share the generated media."""
    slow = {"Picture", "Export", "Sound", "Transitions"}   # these render: about three times as long as the others
    names = [(f"{case.__name__}.{n}", 3 if case.__name__ in slow else 1)
             for case in Case.__subclasses__() for n in unittest.TestLoader().getTestCaseNames(case)]
    # neighbours together, as each class starts the app once per process
    share, done, groups = sum(w for _, w in names) / parts, 0, [[] for _ in range(parts)]
    for name, w in names:
        groups[min(int(done / share), parts - 1)].append(name)
        done += w
    env = dict(os.environ, QEDIT_TEST_MEDIA=str(TMP), PYTHONIOENCODING="utf-8")
    t0 = time.perf_counter()
    procs = [subprocess.Popen([sys.executable, __file__, *g], env=env, text=True, encoding="utf-8",
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT) for g in groups if g]
    bad = 0
    for p in procs:
        out = p.communicate()[0]
        if p.returncode:
            bad += 1
            print("\n".join(x for x in out.splitlines() if not x.endswith("... ok")))
    print(f"{len(names)} tests in {time.perf_counter() - t0:.0f} s: "
          f"{'all passed' if not bad else 'SOME FAILED'}")
    return bad


if __name__ == "__main__":
    ready = os.environ.get("QEDIT_TEST_MEDIA")
    if ready:
        for f in Path(ready).iterdir():
            if f.is_file():
                shutil.copy2(f, TMP)
    else:
        make_media()
    try:
        if len(sys.argv) == 1:
            sys.exit(1 if run_all() else 0)
        unittest.main(verbosity=2, warnings="ignore")
    finally:
        shutil.rmtree(TMP, ignore_errors=True)
