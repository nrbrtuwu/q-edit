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
    # every frame is one grey that tells its number: 20 + 4 * (frame % 50); a sine goes along
    ff("numbered.mp4", "-f", "lavfi", "-i", "nullsrc=s=320x180:r=30:d=20,format=yuv420p,"
       "geq=lum='20+4*mod(N,50)':cb=128:cr=128", "-f", "lavfi", "-i", "sine=f=250:d=20:r=48000",
       "-c:v", "libx264", "-crf", "8", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac",
       "-b:a", "192k")
    ff("white.mp4", "-f", "lavfi", "-i", "color=c=white:s=320x180:r=30:d=6", *x264)
    Image.new("RGB", (400, 300), "#ff8800").save(TMP / "logo.png")
    Image.new("RGB", (64, 64), "red").save(TMP / "cover.png")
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

    def key(self, name, state=0):
        """A key press as Tk reports it (state: 1 Shift, 2 Caps Lock, 4 Ctrl, 0x20000 Alt)."""
        e = tk.Event()
        e.keysym, e.state, e.widget = name, state, self.root
        return self.app.on_key(e)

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
        self.app.add_captions({"path": media("wide30.mp4")}, [
            (0.2, 0.8, "gone", [(0.2, 0.8, "gone")]), (1.5, 2.0, "stays", [(1.5, 2.0, "stays")]),
            (5.0, 6.0, "later", [(5.0, 6.0, "later")])])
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
        self.cuts([(i * 0.4, 0.2) for i in range(30)])
        self.assertGreater(len(self.app.windows(0, 6, "30", "v")), 1)
        self.app.mute.set(True)
        self.app.play()
        self.wait(lambda: self.app.cur > 3.5)
        self.assertLess(time.perf_counter() - self.app.t0, 4.2)   # no pause between the windows
        self.app.pause()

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


if __name__ == "__main__":
    make_media()
    try:
        unittest.main(verbosity=2, warnings="ignore")
    finally:
        shutil.rmtree(TMP, ignore_errors=True)
