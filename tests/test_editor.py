"""Tests for q-edit: they drive the real App (its window stays invisible) with small generated
videos, and compare what the preview shows with what FFmpeg renders.

Run:  python tests/test_editor.py            all tests
      python tests/test_editor.py -k split   only the ones with "split" in their name

Nothing of yours is touched: settings, templates, cache and recovery files go to a temp folder.
"""
import importlib.util
import os
import shutil
import subprocess
import sys
import tempfile
import time
import tkinter as tk
import unittest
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


def make_media():
    """Small test files: what each one is for is in its name."""
    def ff(out, *args):
        subprocess.run(["ffmpeg", "-y", "-v", "error", *args, str(TMP / out)], check=True)
    x264 = ["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p"]
    ff("wide60_two_sounds.mp4", "-f", "lavfi", "-i", "testsrc2=s=640x360:r=60:d=6",
       "-f", "lavfi", "-i", "sine=f=300:d=6", "-f", "lavfi", "-i", "sine=f=900:d=6",
       "-map", "0", "-map", "1", "-map", "2", *x264, "-c:a", "aac")
    ff("wide30.mp4", "-f", "lavfi", "-i", "smptebars=s=640x360:r=30:d=4",
       "-f", "lavfi", "-i", "sine=f=440:d=4", *x264, "-c:a", "aac")
    ff("tall30_silent.mp4", "-f", "lavfi", "-i", "testsrc=s=360x640:r=30:d=4", *x264)
    ff("music.wav", "-f", "lavfi", "-i", "sine=f=220:d=10")
    # sound for 1 s, nothing for 1 s, and so on (for finding the silent parts)
    ff("talk.wav", "-f", "lavfi", "-i", "aevalsrc='0.5*sin(2*PI*300*t)*lt(mod(t,2),1)':d=8:s=48000")
    Image.new("RGB", (400, 300), "#ff8800").save(TMP / "logo.png")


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

    def live_frame(self, t):
        """The frame at t as the live preview draws it."""
        self.app.cur = t
        self.app.live_wanted = False
        self.wait(self.app.live_preview)
        return self.app.frame

    def assertSamePicture(self, t, limit=6.0):
        """The live preview must show what FFmpeg renders (mean difference per channel, 0-255)."""
        a, b = self.ffmpeg_frame(t), self.live_frame(t)
        self.assertEqual(a.size, b.size)
        diff = max(ImageStat.Stat(ImageChops.difference(a, b)).mean)
        self.assertLess(diff, limit, f"preview and export differ by {diff:.1f}")

    def export(self, name="out.mp4", **settings):
        """Exports through the app and returns the file's probe."""
        out = TMP / name
        s = dict(preset="Custom", container="mp4", codec="libx264", speed=0, mode="quality",
                 quality=60, target="9.5", fps="Source", audio="AAC", abr="128")
        s.update(settings)
        codec = next(c for c in ce.CODECS if c[1] == s["codec"])
        self.app.start_export(str(out), s, codec, 0)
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


if __name__ == "__main__":
    make_media()
    try:
        unittest.main(verbosity=2, warnings="ignore")
    finally:
        shutil.rmtree(TMP, ignore_errors=True)
