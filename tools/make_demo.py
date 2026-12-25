"""Renders q-edit's demo footage: six illustrated landscape clips with ambient sound, a music track, a
spoken track and two pictures. Everything is generated here, so it can be used in screenshots and tests.

    py -3.14 tools/make_demo.py OUT_FOLDER            all files
    py -3.14 tools/make_demo.py OUT_FOLDER --stills   one frame per scene, to look at

Needs numpy, Pillow and FFmpeg; the spoken track uses the Windows speech voices.
"""
import os
import subprocess
import sys
import wave
from multiprocessing import Pool
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

FONT = Path(__file__).resolve().parent.parent / "fonts" / "Montserrat-SemiBold.ttf"
RATE = 48000


# ---------------------------------------------------------------- helpers

def rgb(h):
    """'#rrggbb' as a float32 colour."""
    return np.array([int(h[i:i + 2], 16) for i in (1, 3, 5)], np.float32)


def smooth(a, b, x):
    t = np.clip((x - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


def gradient(h, stops):
    """Vertical gradient as (h, 1, 3) from [(position 0..1, '#colour'), ...]."""
    y = np.linspace(0, 1, h)
    pos = [p for p, _ in stops]
    cols = np.stack([rgb(c) for _, c in stops])
    return np.stack([np.interp(y, pos, cols[:, i]) for i in range(3)], -1).astype(np.float32)[:, None, :]


def noise1(n, scale, seed):
    """Smooth 1D value noise, -1..1."""
    r = np.random.default_rng(seed).uniform(-1, 1, int(n / scale) + 3)
    x = np.arange(n) / scale
    i = x.astype(int)
    f = x - i
    f = f * f * (3 - 2 * f)
    return (r[i] * (1 - f) + r[i + 1] * f).astype(np.float32)


def fbm1(n, scale, seed, octaves=6, gain=0.5, ridged=False):
    out, amp, total = np.zeros(n, np.float32), 1.0, 0.0
    for o in range(octaves):
        v = noise1(n, max(scale / 2 ** o, 1.0), seed + o * 17)
        if ridged:
            v = 1 - 2 * np.abs(v)
        out += v * amp
        total += amp
        amp *= gain
    return out / total


def fbm2(size, seed, beta=2.2, stretch=1.0):
    """Tileable fractal noise (size x size), 0..1, made in the frequency domain."""
    r = np.random.default_rng(seed)
    fy = np.fft.fftfreq(size)[:, None]
    fx = np.fft.rfftfreq(size)[None, :]
    f = np.sqrt((fx * stretch) ** 2 + fy ** 2)
    f[0, 0] = 1
    spec = (r.normal(size=f.shape) + 1j * r.normal(size=f.shape)) / f ** (beta / 1.0)
    spec[0, 0] = 0
    a = np.fft.irfft2(spec, s=(size, size)).astype(np.float32)
    a -= a.min()
    return a / a.max()


def blend(dst, colour, alpha):
    """Paints colour over dst in place with per-pixel alpha."""
    dst += (colour - dst) * alpha[..., None]


def glow(w, h, cx, cy, radius):
    y, x = np.ogrid[0:h, 0:w]
    return np.exp(-(((x - cx) ** 2 + (y - cy) ** 2) ** 0.5 / radius)).astype(np.float32)


def disc(w, h, cx, cy, r):
    y, x = np.ogrid[0:h, 0:w]
    return np.clip(r - np.sqrt((x - cx) ** 2 + (y - cy) ** 2) + 0.5, 0, 1).astype(np.float32)


def stars(img, count, seed, bottom, strength=1.0):
    """Adds stars above row `bottom`; returns (rows, cols, phase) for twinkling."""
    h, w = img.shape[:2]
    r = np.random.default_rng(seed)
    x = r.integers(1, w - 2, count)
    y = (r.random(count) ** 1.4 * (bottom - 3)).astype(int) + 1
    b = r.random(count) ** 3 * 200 * strength * (1 - y / bottom * 0.7)
    for dx, dy, k in ((0, 0, 1), (1, 0, .45), (0, 1, .45), (-1, 0, .2), (0, -1, .2)):
        np.add.at(img, (y + dy, x + dx), (b * k)[:, None])
    return y, x, r.random(count) * 6.28


class Layer:
    """A picture wider (or taller) than the frame that slides by sub-pixel steps."""

    def __init__(self, colour, alpha, top=0):
        self.pre = (colour * alpha[..., None]).astype(np.float32)
        self.alpha = alpha.astype(np.float32)[..., None]
        self.top = top

    def draw(self, dst, x=0.0, y=0.0, light=1.0):
        H, W = dst.shape[:2]
        x = min(max(x, 0.0), self.alpha.shape[1] - W - 1.001)
        xi, fx = int(x), x - int(x)
        ty = self.top + y
        yi = int(np.floor(ty))
        fy = ty - yi
        h = self.alpha.shape[0]
        d0, d1 = max(yi, 0), min(yi + h + 1, H)
        if d1 <= d0:
            return

        def take(a):
            a = a[:, xi:xi + W + 1]
            a = a[:, :W] * (1 - fx) + a[:, 1:W + 1] * fx
            out = np.zeros((h + 1, W, a.shape[2]), np.float32)
            out[:h] += a * (1 - fy)
            out[1:] += a * fy
            return out[d0 - yi:d1 - yi]

        part = dst[d0:d1]
        part *= 1 - take(self.alpha)
        part += take(self.pre) * light


def ridge_layer(w, H, line, colour, haze, depth=260.0, hazing=0.85, texture=None):
    """A silhouette below `line` (row per column) that fades into haze towards its foot."""
    top = int(line.min()) - 2
    yy = np.arange(top, H, dtype=np.float32)[:, None]
    alpha = np.clip(yy - line[None, :] + 0.5, 0, 1)
    d = smooth(0, depth, yy - line[None, :]) * hazing
    col = colour[None, None, :] + (haze - colour)[None, None, :] * d[..., None]
    if texture is not None:
        col = col * (1 + (texture[:H - top, :w, None] - 0.5) * 0.16)
    return Layer(col, alpha, top)


def pine(draw, x, base, height, width, rng, fill=255):
    """A conifer as overlapping jagged tiers."""
    draw.rectangle([x - height * 0.012, base - height * 0.2, x + height * 0.012, base], fill=fill)
    tiers = 11
    for i in range(tiers):
        f = i / tiers
        y = base - height * (0.08 + 0.92 * f)
        half = width * (1 - f) ** 0.85 * rng.uniform(0.8, 1.15) + 1
        rise = height * 0.14 * (1 - f * 0.5)
        draw.polygon([(x, y - rise), (x + half, y + rise * 0.25), (x + half * 0.3, y),
                      (x - half * 0.3, y + rise * 0.1), (x - half, y + rise * 0.3)], fill=fill)


def mask_of(w, h, paint, ss=2):
    """An anti-aliased mask: paint(draw, scale) is drawn at ss times the size."""
    im = Image.new("L", (w * ss, h * ss), 0)
    paint(ImageDraw.Draw(im), ss)
    return np.asarray(im.resize((w, h), Image.LANCZOS), np.float32) / 255


# ---------------------------------------------------------------- scenes

class Mountains:
    """Layered ridges at dawn with a slow sideways camera."""
    W, H, fps, seconds, name = 1920, 1080, 30, 12, "dawn_mountains"

    def __init__(self):
        W, H = self.W, self.H
        sky = np.repeat(gradient(H, [(0, "#1d2352"), (.22, "#4a4a86"), (.40, "#b76e8f"),
                                     (.52, "#f2a27f"), (.62, "#ffd29a"), (1, "#ffe6bd")]), W, 1)
        stars(sky, 500, 3, 330, 0.8)
        sx, sy = 1330, 545
        blend(sky, rgb("#ffd9a0"), glow(W, H, sx, sy, 210) * 0.75)
        blend(sky, rgb("#fff3d6"), disc(W, H, sx, sy, 62))
        clouds = fbm2(2048, 5, 1.7, 7.0)[:H, :W]
        band = smooth(170, 430, np.arange(H)) * (1 - smooth(440, 570, np.arange(H)))
        blend(sky, rgb("#ffb99a"), smooth(.55, .85, clouds) * band[:, None].astype(np.float32) * 0.5)
        self.sky = sky
        wide = W + 400
        tex = np.tile(fbm2(2048, 9, 1.5, 1.0), (1, 2))
        haze = [rgb(c) for c in ("#f7b695", "#eca592", "#cf8d93", "#a8748d", "#7a5a82", "#4d3d68")]
        col = [rgb(c) for c in ("#b9829a", "#8e6590", "#6c5084", "#4a3a70", "#2e2854", "#171736")]
        base = [590, 650, 715, 790, 880, 985]
        amp = [130, 140, 130, 120, 100, 80]
        self.layers = []
        for i in range(6):
            line = base[i] - fbm1(wide, 620 - i * 45, 20 + i * 7, 7, 0.52, True) * amp[i]
            if i >= 4:
                rng = np.random.default_rng(i)
                trees = [(x, line[min(int(x), wide - 1)], rng.uniform(22, 55) * (i - 2.8))
                         for x in np.arange(0, wide, 13 if i == 5 else 9) if noise1(wide, 190, i)[int(x)] > -0.15]

                def paint(d, s, trees=trees, line=line, rng=rng):
                    d.polygon([(0, H * s)] + [(x * s, line[x] * s) for x in range(0, wide, 2)] + [(wide * s, H * s)], 255)
                    for x, b, h in trees:
                        pine(d, x * s, (b + 8) * s, h * s, h * 0.2 * s, rng)

                alpha = mask_of(wide, H, paint)
                d = smooth(0, 240, np.arange(H)[:, None] - line[None, :])[..., None] * 0.55
                colour = col[i] + (haze[i] - col[i]) * d
                top = int(line.min()) - 140
                self.layers.append(Layer(colour[top:], alpha[top:], top))
            else:
                self.layers.append(ridge_layer(wide, H, line, col[i], haze[i], 210, 0.9, tex))
        mist = np.tile(fbm2(2048, 31, 1.9, 4.0), (1, 2))
        band = np.exp(-((np.arange(260) - 130) / 62.0) ** 2)[:, None]
        self.mist = [Layer(np.full((260, W + 700, 3), rgb("#ffd4bd"), np.float32),
                           smooth(.35, .8, mist[k * 300:k * 300 + 260, :W + 700]) * band * 0.55, top)
                     for k, top in enumerate((610, 760))]
        r = np.random.default_rng(8)
        self.birds = r.random((9, 3))

    def frame(self, t):
        u = t / self.seconds
        img = self.sky.copy()
        d = ImageDraw.Draw(layer := Image.new("L", (self.W, self.H), 0))
        for i, (a, b, c) in enumerate(self.birds):
            x, y = 620 + a * 320 + t * 26, 290 + b * 130 + np.sin(t + c * 6) * 6
            flap = np.sin(t * 7 + c * 6) * 7
            d.line([(x - 13, y - flap), (x, y), (x + 13, y - flap)], fill=200, width=3, joint="curve")
        blend(img, rgb("#3a2b55"), np.asarray(layer.filter(ImageFilter.GaussianBlur(0.8)), np.float32) / 255)
        for i, lay in enumerate(self.layers):
            lay.draw(img, 20 + u * (18 + i * i * 13), (1 - u) * i * 5)
            if i == 1:
                self.mist[0].draw(img, 40 + t * 22)
            if i == 3:
                self.mist[1].draw(img, 600 - t * 30)
        return img


class Ocean:
    """Sunset over the sea with a glittering path of light."""
    W, H, fps, seconds, name = 1920, 1080, 60, 10, "sunset_ocean"
    HY = 610

    def __init__(self):
        W, H, hy = self.W, self.H, self.HY
        sky = np.repeat(gradient(hy, [(0, "#201a4a"), (.35, "#5b2d6e"), (.62, "#c24a6c"),
                                      (.82, "#f58058"), (1, "#ffc46b")]), W, 1)
        stars(sky, 220, 4, 240, 0.6)
        self.sx = 1150
        blend(sky, rgb("#ffb45e"), glow(W, hy, self.sx, hy - 70, 230) * 0.7)
        sun = disc(W, hy, self.sx, hy - 70, 112)
        yy = np.arange(hy)[:, None]
        slit = 1 - smooth(0.55, 0.8, np.sin((yy - hy) * 0.33)) * smooth(hy - 95, hy - 20, yy)
        sunc = gradient(hy, [(0, "#fff1b0"), (.68, "#fff1b0"), (1, "#ff7a4d")])
        sky += (sunc - sky) * (sun * slit.astype(np.float32))[..., None]
        self.sky = sky
        cl = np.tile(fbm2(2048, 12, 1.75, 6.0), (1, 2))
        y = np.arange(hy)
        band = (smooth(60, 210, y) * (1 - smooth(470, 590, y))).astype(np.float32)[:, None]
        a = smooth(.52, .82, cl[:hy, :W + 260]) * band
        under = smooth(.52, .82, np.roll(cl, -14, 0)[:hy, :W + 260])
        rim = np.clip(a - under, 0, 1)[..., None]
        colour = gradient(hy, [(0, "#2c1c50"), (.6, "#7d2f62"), (1, "#c05560")]) + rim * rgb("#ffab6a") * 0.9
        self.clouds = Layer(np.clip(colour, 0, 255), a * 0.88)
        isl = hy + 2 - np.maximum(0, fbm1(W + 260, 180, 41, 6) * 90 + 16 -
                                  ((np.arange(W + 260) - 330) / 300.0) ** 2 * 60)
        isl = np.where(np.abs(np.arange(W + 260) - 330) < 420, isl, hy + 4)
        yy = np.arange(hy - 110, hy + 3)[:, None]
        self.island = Layer(np.full((113, W + 260, 3), rgb("#3b1c48"), np.float32),
                            np.clip(yy - isl[None, :] + .5, 0, 1), hy - 110)
        h = H - hy
        rows = np.arange(h, dtype=np.float32) + 1
        self.z = 120000.0 / (rows + 14)
        xs = np.arange(W, dtype=np.float32) - W / 2
        self.wx = xs[None, :] * self.z[:, None] / 1200
        self.wz = np.repeat(self.z[:, None], W, 1)
        self.n1 = fbm2(1024, 50, 1.3, 3.0)
        self.n2 = fbm2(1024, 51, 1.2, 2.2)
        self.water = gradient(h, [(0, "#d96a62"), (.12, "#8c3f6c"), (.45, "#3c2458"), (1, "#140f30")])
        spread = 40 + rows * 0.75
        self.path = np.exp(-(((xs + W / 2 - self.sx)[None, :]) / spread[:, None]) ** 2).astype(np.float32)
        self.fade = smooth(0, 26, rows)[:, None].astype(np.float32)

    def waves(self, tex, sx, sz, k):
        ix = (self.wx * k + sx).astype(np.int32) & 1023
        iz = (self.wz * k + sz).astype(np.int32) & 1023
        return tex[iz, ix]

    def frame(self, t):
        hy = self.HY
        img = np.empty((self.H, self.W, 3), np.float32)
        img[:hy] = self.sky
        sky = img[:hy]
        self.clouds.draw(sky, 10 + t * 14)
        self.island.draw(img, 40 + t * 8)
        a = self.waves(self.n1, t * 9, t * 22, 1.6)
        b = self.waves(self.n2, -t * 14, t * 12, 3.7)
        w = (a - 0.5) * 2.6 + (b - 0.5) * 1.7
        sea = self.water + (w * 85 * self.fade)[..., None] * rgb("#c6608a") / 255
        rows = np.arange(self.H - hy)
        ref = np.clip(hy - 1 - (rows[:, None] * 0.9 + w * 46 * self.fade).astype(np.int32), 0, hy - 1)
        cols = np.arange(self.W)
        mirror = sky[ref, cols]
        k = (0.55 * np.exp(-rows / 210.0)).astype(np.float32)[:, None, None]
        sea += (mirror - sea) * k
        spark = smooth(0.25, 0.75, w) * self.path
        blend(sea, rgb("#ffcf7a"), np.clip(spark * 1.2 + self.path * (0.14 + w * 0.34) * self.fade, 0, 1))
        blend(sea, rgb("#fff6d0"), smooth(0.52, 0.8, w) * self.path)
        img[hy:] = sea
        line = np.exp(-((np.arange(-6, 7)) / 2.4) ** 2).astype(np.float32)[:, None, None]
        img[hy - 6:hy + 7] += (rgb("#ffb877") - img[hy - 6:hy + 7]) * line * 0.55
        return img


class Forest:
    """Pine forest in morning fog, upright, the camera slowly rising."""
    W, H, fps, seconds, name = 1080, 1920, 30, 10, "forest_fog"

    def __init__(self):
        W, H = self.W, self.H
        sky = np.repeat(gradient(H, [(0, "#6f9d9b"), (.3, "#c3dbc8"), (.45, "#f2ecd0"), (.7, "#a9c6b6"),
                                     (1, "#5d877f")]), W, 1)
        blend(sky, rgb("#fff6d8"), glow(W, H, 720, 560, 240) * 0.9)
        blend(sky, rgb("#fffbea"), disc(W, H, 720, 560, 74) * 0.95)
        self.sky = sky
        cols = ["#8fb3a7", "#6b978d", "#4a7a74", "#2f5d5c", "#1b4146", "#0b242b"]
        fog = ["#dbe7d4", "#c4d9c9", "#a3c4b8", "#7ca69d", "#4f7d79", "#24494a"]
        base = [860, 1010, 1180, 1370, 1610, 1900]
        tall = [120, 180, 260, 370, 520, 800]
        self.layers, extra = [], 320
        for i in range(6):
            rng = np.random.default_rng(70 + i)
            full = H + extra
            line = base[i] + fbm1(W, 300, 60 + i, 4) * (40 + i * 8)

            def paint(d, s, i=i, rng=rng, line=line):
                d.polygon([(0, full * s)] + [(x * s, line[x] * s) for x in range(0, W, 3)] +
                          [(W * s, line[-1] * s), (W * s, full * s)], 255)
                x = -40.0
                while x < W + 40:
                    h = tall[i] * rng.uniform(0.55, 1.25)
                    near_edge = abs(x - W / 2) / (W / 2)
                    if i == 5:
                        h *= 0.25 + 1.1 * near_edge ** 2
                    y = line[int(np.clip(x, 0, W - 1))] + 30
                    pine(d, x * s, y * s, h * s, h * 0.17 * s, rng)
                    x += tall[i] * rng.uniform(0.12, 0.3)

            alpha = mask_of(W + 1, full, lambda d, s: paint(d, s))
            top = max(int(line.min() - tall[i] * 1.5), 0)
            yy = np.arange(full, dtype=np.float32)[:, None]
            d = smooth(-tall[i] * 0.5, tall[i] * 0.75 + 130, yy - line.mean())[..., None]
            c = rgb(cols[i]) + (rgb(fog[i]) - rgb(cols[i])) * d * (0.95 if i < 5 else 0.5)
            colour = np.repeat(c.astype(np.float32), W + 1, 1)
            self.layers.append(Layer(colour[top:], alpha[top:], top))
        n = fbm2(2048, 81, 2.0, 3.0)
        band = np.exp(-((np.arange(420) - 210) / 105.0) ** 2)[:, None]
        self.mist = [Layer(np.full((420, W + 600, 3), rgb("#e4eedc"), np.float32),
                           smooth(.3, .78, n[k * 500:k * 500 + 420, :W + 600]) * band * a, top)
                     for k, (top, a) in enumerate(((760, .8), (1090, .7), (1430, .55)))]
        y, x = np.mgrid[0:H, 0:W].astype(np.float32)
        ang = np.arctan2(y - 560, x - 720)
        rays = noise1(4000, 90, 5)[((ang + 3.2) * 620).astype(int)]
        dist = np.hypot(x - 720, y - 560)
        self.rays = (smooth(0.05, 0.8, rays) * np.exp(-dist / 900) * smooth(60, 260, dist) * smooth(-0.1, 0.5, ang)
                     ).astype(np.float32)
        r = np.random.default_rng(2)
        self.motes = r.random((70, 4))

    def frame(self, t):
        u = t / self.seconds
        e = u * u * (3 - 2 * u) * 0.5 + u * 0.5
        img = self.sky.copy()
        for i, lay in enumerate(self.layers):
            lay.draw(img, 0, -e * (20 + i * i * 9.5) + i * 6)
            if i in (1, 2, 3):
                self.mist[i - 1].draw(img, 300 + (t * (18 + i * 6) if i != 2 else -t * 26), -e * (25 + i * i * 8))
        blend(img, rgb("#fff3cc"), self.rays * (0.26 + 0.05 * np.sin(t * 1.3)))
        for a, b, c, d in self.motes:
            x = a * self.W + np.sin(t * 0.7 + d * 6) * 30
            y = (b * self.H * 0.8 + 260 - t * (14 + c * 26)) % self.H
            r = 2 + c * 4
            x0, y0 = int(x) - 8, int(y) - 8
            if 0 <= x0 < self.W - 17 and 0 <= y0 < self.H - 17:
                g = disc(17, 17, 8 + x % 1, 8 + y % 1, r)
                k = 0.3 + 0.4 * (0.5 + 0.5 * np.sin(t * 2 + d * 20))
                blend(img[y0:y0 + 17, x0:x0 + 17], rgb("#fff4c4"), g * k)
        return img


class City:
    """A skyline at night over water, with lit windows and drifting lights."""
    W, H, fps, seconds, name = 1920, 1080, 30, 9, "city_night"
    WATER = 790

    def __init__(self):
        W, wl = self.W, self.WATER
        sky = np.repeat(gradient(wl, [(0, "#070a22"), (.45, "#171a4a"), (.75, "#4a2b6e"), (.9, "#a03f7a"),
                                      (1, "#e8707a")]), W, 1)
        self.tw = stars(sky, 700, 14, 470)
        blend(sky, rgb("#c9d4ff"), glow(W, wl, 420, 190, 80) * 0.45)
        moon = disc(W, wl, 420, 190, 54) * (1 - disc(W, wl, 444, 174, 50))
        blend(sky, rgb("#f4f1ff"), moon)
        self.sky = sky
        r = np.random.default_rng(6)
        wide = W + 300
        self.layers, self.blink = [], []
        specs = [("#3b2a68", "#5b3b7c", 120, 330, 0.30, 0), ("#221c4d", "#3c2a62", 170, 450, 0.42, 1),
                 ("#0d0f2c", "#181741", 110, 330, 0.34, 2)]
        for col, foot, lo, hi, lit, k in specs:
            top = wl - 560
            h = 560
            colour = np.repeat(gradient(h, [(0, col), (.6, col), (1, foot)]), wide, 1)
            alpha = np.zeros((h, wide), np.float32)
            x = -20
            while x < wide:
                bw = int(r.integers(60, 150))
                centre = np.exp(-((x - wide * 0.6) / 520.0) ** 2)
                bh = int(r.uniform(lo, lo + (hi - lo) * (0.35 + 0.65 * centre)))
                y0 = h - bh
                alpha[y0:, max(x, 0):x + bw] = 1
                if r.random() < 0.4:
                    alpha[y0 - 26:y0, max(x + bw // 4, 0):x + 3 * bw // 4] = 1
                if r.random() < 0.3:
                    cx = x + bw // 2
                    alpha[y0 - 75:y0, max(cx - 1, 0):cx + 2] = 1
                    if 0 < cx < wide:
                        self.blink.append((k, cx, top + y0 - 76))
                sx, sy = (13, 17) if k < 2 else (19, 24)
                tint = rgb(["#ffd58a", "#ffe9bd", "#9fe4ff", "#ffb56b"][int(r.integers(0, 4))])
                for yy in range(y0 + 10, h - 12, sy):
                    row = r.random() < 0.12
                    for xx in range(x + 8, x + bw - 10, sx):
                        if 0 <= xx < wide - 8 and (r.random() < lit or (row and r.random() < .8)):
                            v = r.uniform(0.55, 1.0) * (0.75 if k == 0 else 1)
                            colour[yy:yy + sy // 2, xx:xx + sx // 2] = colour[yy, xx] * (1 - v) + tint * v
                x += bw + int(r.integers(-8, 26))
            self.layers.append(Layer(colour, alpha, top))
        self.bokeh = r.random((46, 5))
        y = np.arange(self.H - wl, dtype=np.float32)
        self.ry = np.clip(wl - 1 - y * 1.7, 0, wl - 1).astype(np.int32)
        self.n = fbm2(1024, 90, 1.5, 0.25)
        self.dim = (0.62 - 0.4 * y / len(y))[:, None, None]

    def frame(self, t):
        W, H, wl = self.W, self.H, self.WATER
        u = t / self.seconds
        img = np.empty((H, W, 3), np.float32)
        img[:wl] = self.sky
        top = img[:wl]
        ys, xs, ph = self.tw
        top[ys[::4], xs[::4]] += (np.sin(t * 3 + ph[::4]) * 40)[:, None]
        offs = [20 + u * 40, 30 + u * 90, 40 + u * 170]
        for lay, x in zip(self.layers, offs):
            lay.draw(top, x)
        for k, x, y in self.blink:
            sx = int(x - offs[k])
            if 6 <= sx < W - 6 and int(t * 1.4 + x * 0.13) % 2 == 0:
                blend(top[y - 6:y + 7, sx - 6:sx + 7], rgb("#ff4a5e"), disc(13, 13, 6, 6, 4))
        rows = H - wl
        yy = np.arange(rows)
        iy = (yy[:, None] * 3 + int(t * 46)) & 1023
        ix = (np.arange(W)[None, :] // 2 + int(t * 9)) & 1023
        wob = (self.n[iy, ix] - 0.5) * (10 + yy[:, None] * 0.5)
        sx = np.clip(np.arange(W)[None, :] + wob.astype(np.int32), 0, W - 1)
        sy = np.clip(self.ry[:, None] + (wob * 0.7).astype(np.int32), 0, wl - 1)
        img[wl:] = top[sy, sx] * self.dim + rgb("#06081e") * (1 - self.dim)
        img[wl:wl + 3] *= 0.5
        for i, (a, b, c, d, e) in enumerate(self.bokeh):
            r = 4 + c ** 3 * 34
            x = (a * (W + 200) + t * (12 + d * 46)) % (W + 200) - 100
            y = 620 + b * 450 - t * (6 + e * 14) + np.sin(t + e * 6) * 8
            n = int(r * 2 + 6)
            x0, y0 = int(x) - n // 2, int(y) - n // 2
            if 0 <= x0 < W - n and 0 <= y0 < H - n:
                g = disc(n, n, x - x0, y - y0, r)
                col = rgb(["#ffd27a", "#ff7aa8", "#7ad4ff", "#ffffff"][i % 4])
                img[y0:y0 + n, x0:x0 + n] += g[..., None] * col * (0.5 - 0.34 * c)
        return img


class Aurora:
    """Northern lights over a still lake."""
    W, H, fps, seconds, name = 1920, 1080, 30, 11, "northern_lights"
    WATER = 735

    def __init__(self):
        W, wl = self.W, self.WATER
        sky = np.repeat(gradient(wl, [(0, "#040817"), (.55, "#0a1c3a"), (.85, "#12405a"), (1, "#2a6a78")]), W, 1)
        self.tw = stars(sky, 1400, 21, wl - 90)
        self.sky = sky
        wide = W + 300
        self.ridges = []
        for base, amp, col, hz, seed in ((650, 170, "#143049", "#2b5d70", 23), (718, 120, "#061322", "#0d2838", 27)):
            x = np.arange(wide)
            dip = 0.35 + 0.65 * smooth(0, 700, np.abs(x - 1100))
            line = base - (fbm1(wide, 560, seed, 7, 0.55, True) * 0.5 + 0.5) * amp * dip
            if seed == 27:
                rng = np.random.default_rng(4)

                def paint(d, s, line=line, rng=rng):
                    d.polygon([(0, wl * s)] + [(i * s, line[i] * s) for i in range(0, wide, 2)] + [(wide * s, wl * s)], 255)
                    for i in range(0, wide, 11):
                        h = rng.uniform(16, 58) * (0.4 + dip[i])
                        pine(d, i * s, (line[i] + 6) * s, h * s, h * 0.2 * s, rng)

                alpha = mask_of(wide, wl, paint)
                top = int(line.min()) - 90
                self.ridges.append(Layer(np.full((wl - top, wide, 3), rgb(col), np.float32), alpha[top:], top))
            else:
                lay = ridge_layer(wide, wl, line, rgb(col), rgb(hz), 130, 0.8)
                snow = smooth(0, 3, np.arange(lay.top, wl)[:, None] - line[None, :]) * (
                    1 - smooth(14, 90, np.arange(lay.top, wl)[:, None] - line[None, :]
                               + fbm2(1024, 33, 1.3, 2.5)[:wl - lay.top, np.arange(wide) % 1024] * 90 - 40))
                high = smooth(0, 60, (base - 60) - line)[None, :]
                lay.pre += (rgb("#7fb6c4") - rgb(col)) * (snow * high * lay.alpha[..., 0])[..., None] * 0.8
                self.ridges.append(lay)
        self.rays = [noise1(8192, s, 100 + i) for i, s in enumerate((9, 31, 17))]
        r = np.random.default_rng(3)
        self.n = fbm2(1024, 95, 1.6, 0.2)
        self.shore = r.random(1)

    def curtain(self, t, base, amp, wave, height, colour, high, speed, k, strength):
        W, wl = self.W, self.WATER
        x = np.arange(W, dtype=np.float32)
        line = base + np.sin(x / wave + t * speed) * amp + np.sin(x / (wave * 0.37) - t * speed * 1.7) * amp * 0.35
        i = (x + np.sin(x / 140 + t * 0.6) * 28 + t * 26 * speed).astype(int)
        ray = 0.7 + 0.3 * self.rays[k][i % 8192] + 0.16 * self.rays[1][(i * 2 + int(t * 40)) % 8192]
        swell = np.clip(0.55 + 0.6 * np.sin(x / (wave * 0.8) + k * 2 + t * 0.35), 0.05, 1)
        d = line[None, :] - np.arange(wl, dtype=np.float32)[:, None]
        a = smooth(-26, 14, d) * np.exp(-np.maximum(d, 0) / (height * (0.6 + 0.5 * ray[None, :])))
        a = a * (ray * swell)[None, :].astype(np.float32) * strength
        mix = smooth(20, height * 1.5, d)[..., None]
        return a.astype(np.float32)[..., None] * (rgb(colour) + (rgb(high) - rgb(colour)) * mix)

    def frame(self, t):
        W, H, wl = self.W, self.H, self.WATER
        img = np.empty((H, W, 3), np.float32)
        top = img[:wl]
        top[:] = self.sky
        ys, xs, ph = self.tw
        top[ys[::3], xs[::3]] += (np.sin(t * 2.5 + ph[::3]) * 35)[:, None]
        light = (self.curtain(t, 430, 80, 260, 170, "#35f0a0", "#7b45d8", 0.5, 0, 0.85)
                 + self.curtain(t, 300, 60, 190, 130, "#2fd6c0", "#a04fd0", -0.35, 2, 0.55)
                 + self.curtain(t, 540, 40, 330, 90, "#6bffb0", "#2a8fb0", 0.3, 1, 0.45))
        top += light * (1 - np.clip(top / 600, 0, 1))
        u = t / self.seconds
        for i, lay in enumerate(self.ridges):
            lay.draw(top, 30 + u * (30 + i * 60))
        rows = H - wl
        yy = np.arange(rows)
        iy = (yy[:, None] * 4 - int(t * 30)) & 1023
        ix = (np.arange(W)[None, :] // 3 + int(t * 6)) & 1023
        wob = (self.n[iy, ix] - 0.5) * (4 + yy[:, None] * 0.16)
        sx = np.clip(np.arange(W)[None, :] + wob.astype(np.int32), 0, W - 1)
        sy = np.clip(wl - 1 - (yy[:, None] * 1.5 + wob * 2).astype(np.int32), 0, wl - 1)
        dim = (0.72 - 0.42 * yy / rows)[:, None, None]
        img[wl:] = top[sy, sx] * dim + rgb("#03101e") * (1 - dim)
        img[wl:wl + 2] = img[wl:wl + 2] * 0.4
        return img


class Clouds:
    """Flying above a sea of clouds."""
    W, H, fps, seconds, name = 1920, 1080, 30, 8, "above_clouds"
    HY = 450

    def __init__(self):
        W, H, hy = self.W, self.H, self.HY
        sky = np.repeat(gradient(hy, [(0, "#123a86"), (.45, "#3f7cc4"), (.8, "#a8cbe8"), (1, "#ffe2c4")]), W, 1)
        blend(sky, rgb("#ffe6bb"), glow(W, hy, 520, 310, 190) * 0.8)
        blend(sky, rgb("#fffaf0"), disc(W, hy, 520, 310, 46))
        wisp = fbm2(2048, 61, 1.7, 9.0)
        y = np.arange(hy)
        band = (smooth(20, 90, y) * (1 - smooth(150, 260, y))).astype(np.float32)[:, None]
        blend(sky, rgb("#ffffff"), smooth(.55, .9, wisp[:hy, :W]) * band * 0.5)
        self.sky = sky
        self.tex = fbm2(1024, 62, 1.9)
        self.fine = fbm2(1024, 63, 1.4)
        rows = np.arange(H - hy, dtype=np.float32) + 1
        self.z = 504000.0 / (rows + 34)
        self.wx = (np.arange(W, dtype=np.float32) - W / 2)[None, :] * self.z[:, None] / 1200
        self.wz = np.repeat(self.z[:, None], W, 1)
        self.haze = np.exp(-rows / 110.0).astype(np.float32)[:, None, None]

    def sample(self, tex, x, z):
        xi = np.floor(x).astype(np.int32)
        zi = np.floor(z).astype(np.int32)
        fx, fz = (x - xi).astype(np.float32), (z - zi).astype(np.float32)
        x0, x1, z0, z1 = xi & 1023, (xi + 1) & 1023, zi & 1023, (zi + 1) & 1023
        a = tex[z0, x0] * (1 - fx) + tex[z0, x1] * fx
        b = tex[z1, x0] * (1 - fx) + tex[z1, x1] * fx
        return a * (1 - fz) + b * fz

    def frame(self, t):
        hy = self.HY
        img = np.empty((self.H, self.W, 3), np.float32)
        img[:hy] = self.sky
        x = self.wx + 300 + t * 6
        z = self.wz + t * 46

        def density(dx, dz):
            a = self.sample(self.tex, (x + dx) * 0.8, (z + dz) * 0.8)
            b = self.sample(self.fine, (x + dx) * 2.9, (z + dz) * 2.9)
            return a + (b - 0.5) * 0.14

        d = density(0, 0)
        toward = density(-9, 14)
        cover = smooth(0.34, 0.66, d)
        lit = np.clip(0.5 + (d - toward) * 4.2, 0, 1)[..., None]
        deep = gradient(self.H - hy, [(0, "#b9a9c6"), (.4, "#6f86b8"), (1, "#3c5690")])
        white = rgb("#8fa3cc") + (rgb("#fff1e2") - rgb("#8fa3cc")) * lit
        white += (smooth(0.55, 0.85, d)[..., None] * lit) * 14
        sea = deep + (white - deep) * cover[..., None]
        sea += (rgb("#ffe0c6") - sea) * self.haze
        img[hy:] = sea
        return img


SCENES = [Mountains, Ocean, Forest, City, Aurora, Clouds]


# ---------------------------------------------------------------- sound

def write_wav(path, a):
    a = np.clip(a, -1, 1)
    if a.ndim == 1:
        a = np.stack([a, a], 1)
    with wave.open(str(path), "wb") as f:
        f.setnchannels(2)
        f.setsampwidth(2)
        f.setframerate(RATE)
        f.writeframes((a * 32767).astype("<i2").tobytes())


def coloured(n, seed, lo, hi, tilt=0.5):
    """Noise limited to lo..hi Hz, with a 1/f**tilt slope; peak 1."""
    r = np.random.default_rng(seed)
    spec = np.fft.rfft(r.normal(size=n))
    f = np.fft.rfftfreq(n, 1 / RATE) + 1e-6
    spec *= smooth(lo * 0.6, lo, f) * (1 - smooth(hi, hi * 1.6, f)) / (f / lo) ** tilt
    a = np.fft.irfft(spec, n)
    return a / np.abs(a).max()


def ambient(name, seconds):
    n = int(seconds * RATE)
    t = np.arange(n) / RATE
    out = []
    for ch in (0, 1):
        r = np.random.default_rng(5 + ch)
        if name == "sunset_ocean":
            swell = 0.3 + 0.7 * np.maximum(0, np.sin(t * 2 * np.pi / 4.6 + ch * 0.3)) ** 2
            a = coloured(n, 1 + ch, 70, 1400, 0.6) * swell + coloured(n, 3 + ch, 1500, 7000) * swell ** 3 * 0.35
        elif name == "city_night":
            a = coloured(n, 1 + ch, 40, 500, 0.9) + coloured(n, 3 + ch, 500, 2500) * 0.12
            a += np.sin(2 * np.pi * 110 * t) * 0.04
        else:
            gust = 0.6 + 0.4 * np.sin(t * 0.9 + ch) * np.sin(t * 0.37 + 1)
            a = coloured(n, 1 + ch, 60, 800, 0.8) * gust
            if name == "forest_fog":
                a *= 0.55
                for start in r.uniform(0.3, seconds - 1, int(seconds)):
                    k = int(start * RATE)
                    m = int(r.uniform(0.07, 0.16) * RATE)
                    s = np.arange(m) / RATE
                    f0 = r.uniform(2600, 4600)
                    chirp = np.sin(2 * np.pi * (f0 * s + r.uniform(-6000, 9000) * s * s)) * np.hanning(m)
                    a[k:k + m] += chirp * r.uniform(0.08, 0.3)
            if name == "northern_lights":
                for f in (146.8, 220.0, 293.7):
                    a += np.sin(2 * np.pi * (f + ch * 0.4) * t) * 0.07 * (1 + np.sin(t * 0.5 + f))
        out.append(a * smooth(0, 0.8, t) * smooth(0, 0.8, seconds - t) * 0.22)
    return np.stack(out, 1)


def music(path, seconds=30):
    """Four chords over a light beat at 96 bpm."""
    n = int(seconds * RATE)
    out = np.zeros((n + RATE * 3, 2))
    beat = 60 / 96
    r = np.random.default_rng(12)

    def add(at, sig, pan=0.0, gain=1.0):
        k = int(at * RATE)
        if k < n:
            m = min(len(sig), len(out) - k)
            out[k:k + m, 0] += sig[:m] * gain * (1 - max(pan, 0))
            out[k:k + m, 1] += sig[:m] * gain * (1 + min(pan, 0))

    def tone(midi, dur, attack, decay, harm=(1, .35, .12)):
        s = np.arange(int(dur * RATE)) / RATE
        f = 440 * 2 ** ((midi - 69) / 12)
        a = sum(h * np.sin(2 * np.pi * f * (i + 1) * s) for i, h in enumerate(harm))
        return a * np.minimum(s / attack, 1) * np.exp(-s / decay) * np.minimum((dur - s) / 0.05, 1)

    chords = [(48, [60, 64, 67, 71]), (45, [57, 60, 64, 67]), (41, [57, 60, 65, 69]), (43, [59, 62, 67, 69])]
    bar = beat * 4
    s = np.arange(int(0.35 * RATE)) / RATE
    kick = np.sin(2 * np.pi * (48 * s + 55 * 0.04 * (1 - np.exp(-s / 0.04)))) * np.exp(-s / 0.13)
    snare = coloured(len(s), 7, 900, 6000, 0.1) * np.exp(-s / 0.07)
    hat = coloured(int(0.08 * RATE), 8, 7000, 15000, 0.0) * np.exp(-s[:int(0.08 * RATE)] / 0.018)
    for b in range(int(seconds / bar) + 1):
        at = b * bar
        root, notes = chords[b % 4]
        for i, m in enumerate(notes):
            for det, pan in ((-0.07, -0.5), (0.07, 0.5)):
                add(at, tone(m + det, bar + 0.4, 0.45, 3.5), pan, 0.045)
        for k in range(8):
            add(at + k * beat / 2, tone(notes[[0, 1, 2, 3, 2, 1, 2, 3][k]] + 12, 0.6, 0.005, 0.16),
                0.35 * np.sin(k + b), 0.09 if b else 0.05)
            if b:
                add(at + k * beat / 2, hat, 0.3, 0.07 if k % 2 else 0.035)
        for k in (0, 1.5, 2, 3.5):
            add(at + k * beat, tone(root - 12, beat * 0.9, 0.01, 0.5, (1, .2)), 0, 0.17)
        if b:
            for k in (0, 2, 2.75 if b % 2 else 2):
                add(at + k * beat, kick, 0, 0.34)
            for k in (1, 3):
                add(at + k * beat, snare, 0.1, 0.13)
    t = np.arange(n) / RATE
    out = out[:n] * (smooth(0, 1.0, t) * smooth(0, 2.5, seconds - t))[:, None]
    write_wav(path, out / np.abs(out).max() * 0.8)


VOICE_TEXT = ("Every journey starts with a little curiosity. We woke before sunrise and watched the mountains "
              "turn gold. Later the road led us down to the sea, through quiet forests, and into a city "
              "that never seemed to sleep. Pack light, stay curious, and take your time. The best views are "
              "the ones you did not plan.")


def voice(out):
    """Speaks VOICE_TEXT into a file with a Windows voice; nothing is played."""
    tmp = out / "voice_raw.wav"
    script = ("Add-Type -AssemblyName System.Speech; $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; "
              "try { $s.SelectVoice('Microsoft Zira Desktop') } catch {}; $s.Rate = 0; "
              "$s.SetOutputToWaveFile($env:DEMO_WAV); $s.Speak($env:DEMO_TEXT); $s.Dispose()")
    subprocess.run(["powershell", "-NoProfile", "-Command", script], check=True,
                   env=dict(os.environ, DEMO_WAV=str(tmp), DEMO_TEXT=VOICE_TEXT))
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", str(tmp), "-af",
                    "adelay=300,apad=pad_dur=0.5,loudnorm=I=-18:TP=-2", "-ar", str(RATE), "-ac", "1",
                    str(out / "voice_travel.wav")], check=True)
    tmp.unlink()


# ---------------------------------------------------------------- pictures

def logo(path):
    """A round sticker with transparency."""
    s = 3
    n = 800 * s
    im = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)

    def circle(r, fill):
        d.ellipse([n / 2 - r * s, n / 2 - r * s, n / 2 + r * s, n / 2 + r * s], fill=fill)

    circle(390, "#ffffff")
    circle(366, "#20244f")
    inner = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    a = ImageDraw.Draw(inner)
    a.rectangle([0, 0, n, n], fill="#f58a6b")
    a.ellipse([430 * s, 170 * s, 570 * s, 310 * s], fill="#ffe3a3")
    a.polygon([(40 * s, 520 * s), (290 * s, 220 * s), (540 * s, 520 * s)], fill="#6c5084")
    a.polygon([(248 * s, 270 * s), (290 * s, 220 * s), (334 * s, 273 * s), (306 * s, 262 * s),
               (288 * s, 286 * s), (270 * s, 262 * s)], fill="#fff1e2")
    a.polygon([(260 * s, 520 * s), (520 * s, 300 * s), (800 * s, 520 * s)], fill="#3c3170")
    a.rectangle([0, 470 * s, n, n], fill="#20244f")
    m = Image.new("L", (n, n), 0)
    ImageDraw.Draw(m).ellipse([n / 2 - 330 * s, n / 2 - 330 * s, n / 2 + 330 * s, n / 2 + 330 * s], fill=255)
    im.paste(inner, (0, 0), m)
    d = ImageDraw.Draw(im)
    big = ImageFont.truetype(str(FONT), 100 * s)
    small = ImageFont.truetype(str(FONT), 36 * s)
    d.text((n / 2, 560 * s), "WANDER", font=big, fill="#ffffff", anchor="mm")
    d.text((n / 2, 646 * s), "TRAVEL DIARY", font=small, fill="#ffd29a", anchor="mm")
    im.resize((800, 800), Image.LANCZOS).save(path, optimize=True)


def dunes(path):
    """A photo-like still: sand dunes in the evening."""
    W, H = 1920, 1280
    img = np.repeat(gradient(H, [(0, "#2b3a74"), (.28, "#8a6c9c"), (.45, "#f0a27c"), (.55, "#ffd9a2"),
                                 (1, "#ffd9a2")]), W, 1)
    stars(img, 200, 40, 300, 0.5)
    blend(img, rgb("#ffe4b0"), glow(W, H, 480, 560, 170) * 0.8)
    blend(img, rgb("#fff4d8"), disc(W, H, 480, 560, 60))
    grain = np.random.default_rng(9).normal(0, 1, (H, W)).astype(np.float32)
    y = np.arange(H, dtype=np.float32)[:, None]
    x = np.arange(W)
    r = np.random.default_rng(11)
    specs = [(690, 60, "#c9877c", "#9c6172"), (790, 110, "#d98d68", "#8a4a5e"), (930, 170, "#e89a60", "#6e3450"),
             (1150, 220, "#c9713f", "#421f3c")]
    for i, (base, amp, sun, shade) in enumerate(specs):
        knots, at, dunes_at = [], -200.0 - i * 90, []
        while at < W + 400:
            low = (at, base + r.uniform(-15, 15))
            top = (at + r.uniform(260, 420) + i * 50, base - amp * r.uniform(0.6, 1.1))
            knots += [low, top]
            dunes_at.append(len(knots) - 1)
            at = top[0] + r.uniform(200, 340) + i * 40
        knots.append((at, base))
        crest = np.zeros(W, np.float32)
        for (x0, y0), (x1, y1) in zip(knots, knots[1:]):
            m = (x >= x0) & (x < x1)
            u = (x[m] - x0) / (x1 - x0)
            crest[m] = y0 + (y1 - y0) * u ** 1.7 if y1 < y0 else y1 + (y0 - y1) * (1 - u) ** 1.7

        def paint(d, k, knots=knots, dunes_at=dunes_at, amp=amp, crest=crest):
            for n in dunes_at:
                (px, py), (tx, _) = knots[n], knots[n + 1]
                ridge = [(c, crest[c]) for c in range(max(int(px), 0), min(int(tx), W), 3)]
                if len(ridge) < 2 or px < 0 or px >= W:
                    continue
                deep = amp * 2.4
                spine = [(px + (tx - px) * (0.12 * q - 0.2 * np.sin(q * np.pi * 1.7)), py + deep * q)
                         for q in np.linspace(0, 1, 40)]
                end, ty = spine[-1], ridge[-1][1]
                back = [(tx + (end[0] - tx) * q ** 1.6, ty + (end[1] - ty) * q ** 0.7) for q in np.linspace(0, 1, 30)]
                d.polygon([(a * k, b * k) for a, b in ridge + back + spine[::-1]], 255)

        shadow = mask_of(W, H, paint)
        alpha = np.clip(y - crest[None, :] + 0.5, 0, 1)
        deep = smooth(0, amp * 2.4, y - crest[None, :])
        col = rgb(sun) + (rgb(shade) - rgb(sun)) * (deep * 0.35)[..., None]
        col += (rgb(shade) - col) * (shadow * (1 - 0.55 * deep))[..., None]
        col += (np.sin((y - crest[None, :] * 0.6) * 0.2 + fbm1(W, 140, 7 + i)[None, :] * 6) * 1.3 * i
                * smooth(8, 60, y - crest[None, :]))[..., None]
        col += (grain * (1.5 + i * 1.2))[..., None]
        blend(img, col, alpha.astype(np.float32))
    Image.fromarray(np.clip(img, 0, 255).astype(np.uint8)).save(path, optimize=True)


# ---------------------------------------------------------------- main

def to8(img, seed):
    """Float picture to bytes with a little dither, so gradients do not band."""
    r = np.random.default_rng(seed).random(img.shape[:2], np.float32)
    return np.clip(img + r[..., None], 0, 255).astype(np.uint8)


def render(job):
    out, index = job
    scene = SCENES[index]()
    wav = out / f"{scene.name}.wav"
    write_wav(wav, ambient(scene.name, scene.seconds))
    part = out / f"{scene.name}.part.mp4"
    p = subprocess.Popen(
        ["ffmpeg", "-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", f"{scene.W}x{scene.H}",
         "-r", str(scene.fps), "-i", "-", "-i", str(wav), "-vf",
         "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p,noise=c0s=3:c0f=t+u",
         "-c:v", "libx264", "-preset", "medium", "-crf", "16", "-maxrate", "16M", "-bufsize", "32M",
         "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709",
         "-c:a", "aac", "-b:a", "160k", "-shortest", "-movflags", "+faststart", str(part)],
        stdin=subprocess.PIPE)
    for i in range(int(scene.seconds * scene.fps)):
        p.stdin.write(to8(scene.frame(i / scene.fps), i).tobytes())
    p.stdin.close()
    if p.wait():
        raise RuntimeError(f"FFmpeg failed for {scene.name}")
    part.replace(out / f"{scene.name}.mp4")
    wav.unlink()
    return scene.name


def readme(out):
    info = {s.name + ".mp4": f"{s.W}x{s.H}, {s.fps} fps, {s.seconds} s, H.264 + AAC ambient sound. {s.__doc__}"
            for s in SCENES}
    info.update({"music.wav": "30 s of synthesised music (96 bpm), stereo WAV.",
                 "voice_travel.wav": "About 20 s of a Windows voice reading a text about travelling, mono WAV.",
                 "logo.png": "800x800 round sticker 'WANDER' with transparency.",
                 "dunes.png": "1920x1280 still of sand dunes."})
    lines = ["Generated demo footage (tools/make_demo.py). No third-party material.", ""]
    lines += [f"{k:24} {(out / k).stat().st_size / 1e6:6.1f} MB  {v}" for k, v in info.items()]
    lines += ["", f"Total {sum((out / k).stat().st_size for k in info) / 1e6:.0f} MB", "",
              "Text spoken in voice_travel.wav:", VOICE_TEXT]
    (out / "README.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")


def main():
    out = Path(sys.argv[1]).resolve()
    out.mkdir(parents=True, exist_ok=True)
    if "--stills" in sys.argv:
        only = [a for a in sys.argv[3:]]
        for cls in SCENES:
            if only and cls.name not in only:
                continue
            s = cls()
            Image.fromarray(to8(s.frame(s.seconds * 0.45), 0)).save(out / f"still_{s.name}.png")
        if not only or "dunes" in only:
            dunes(out / "dunes.png")
            logo(out / "logo.png")
        return
    logo(out / "logo.png")
    dunes(out / "dunes.png")
    music(out / "music.wav")
    voice(out)
    with Pool(min(4, os.cpu_count() or 1)) as pool:
        for name in pool.imap_unordered(render, [(out, i) for i in range(len(SCENES))]):
            print("rendered", name, flush=True)
    readme(out)


if __name__ == "__main__":
    main()
