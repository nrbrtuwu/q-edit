//! The pictures of a file, one after the other, exactly as the file shows them at any time, speed
//! and direction.
use crate::{Cancel, Frame, FrameSpec, Layout, Program, alpha_decoder, buffer, ffmpeg, recycle};
use anyhow::{Context, Result, anyhow, bail};
use crossbeam_channel::{Receiver, bounded};
use qedit_core::{MediaInfo, MediaKind, Piece, TICKS, Time, Warp};
use std::process::Command;
use std::sync::Arc;
use std::thread;

/// Decodes in order through a pipe, a little ahead of the reader. Dropping it ends FFmpeg at once.
pub struct FrameStream {
    spec: FrameSpec,
    cancel: Cancel,
    feed: Feed,
    /// Number of the picture next() gives out.
    n: i64,
    last: Option<Arc<Frame>>,
    error: Option<String>,
}

enum Feed {
    Forward(Box<Forward>),
    Backward(Receiver<Arc<Frame>>),
    /// The last picture stays.
    Ended,
}

impl FrameStream {
    pub fn open(spec: &FrameSpec) -> Result<FrameStream> {
        if spec.kind == MediaKind::Audio {
            bail!("A sound has no pictures");
        }
        let mut spec = spec.clone();
        spec.speed = spec.speed.max(1e-4);
        let (cancel, feed) = (Cancel::new(), Feed::Ended);
        let mut s = FrameStream { spec, cancel, feed, n: 0, last: None, error: None };
        s.start(0)?;
        Ok(s)
    }

    fn start(&mut self, n: i64) -> Result<()> {
        (self.n, self.last) = (n, None);
        let spec = FrameSpec { start: self.spec.time(n), ..self.spec.clone() };
        self.feed = match (spec.kind, spec.reversed) {
            (MediaKind::Image, _) => Feed::Ended,
            (_, true) => Feed::Backward(backward(spec, self.cancel.clone())),
            _ => Feed::Forward(Forward::open(spec, Pick::Rate, &self.cancel)?.into()),
        };
        Ok(())
    }

    /// The next picture; waits for it. After the end of the file its last picture stays (before the
    /// beginning, when reversed, the first). A picture that is shown again is the same `Arc`, also in
    /// slow motion. None if the file can't be decoded (see `error`) or the stream was stopped.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Option<Arc<Frame>> {
        let got = match &mut self.feed {
            Feed::Forward(f) => f.next(self.last.as_ref()),
            Feed::Backward(rx) => rx.recv().ok(),
            Feed::Ended => None,
        };
        if self.cancel.cancelled() {
            return None;
        }
        match got {
            Some(f) => self.last = Some(f),
            None => {
                self.feed = Feed::Ended;
                if self.last.is_none() && self.error.is_none() {
                    let spec = FrameSpec { start: self.spec.time(self.n), ..self.spec.clone() };
                    match one(spec, &self.cancel) {
                        Ok(f) => self.last = Some(f),
                        Err(e) => self.error = Some(format!("{e:#}")),
                    }
                }
            }
        }
        self.n += 1;
        self.last.clone()
    }

    /// Leaves out n pictures. Far jumps start again at the new place, which is quicker than decoding
    /// everything in between.
    pub fn skip(&mut self, n: i64) -> Result<()> {
        if matches!(self.feed, Feed::Ended) && self.last.is_some() {
            self.n += n;
        } else if n > 100 {
            self.start(self.n + n)?;
        } else {
            for _ in 0..n {
                self.next();
            }
        }
        Ok(())
    }

    /// Why there are no pictures, if there are none.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Stops the stream from another thread, also while next() is waiting there.
    pub fn stopper(&self) -> Cancel {
        self.cancel.clone()
    }
}

impl Drop for FrameStream {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

/// The one picture the file shows at `spec.start`.
pub fn still(spec: &FrameSpec) -> Result<Frame> {
    let f = one(spec.clone(), &Cancel::new())?;
    Ok(Arc::try_unwrap(f).unwrap_or_else(|f| (*f).clone()))
}

pub(crate) fn one(spec: FrameSpec, cancel: &Cancel) -> Result<Arc<Frame>> {
    if spec.keys
        && let Some(p) = Forward::open(spec.clone(), Pick::Key, cancel)?.next(None)
    {
        return Ok(p);
    }
    let spec = FrameSpec { keys: false, ..spec };
    let mut f = Forward::open(spec.clone(), Pick::First, cancel)?;
    if let Some(p) = f.next(None) {
        return Ok(p);
    }
    let why = f.program.messages();
    if spec.kind != MediaKind::Image {
        // nothing new comes after this time: what is shown is the last picture of the file
        let start = spec.start.min(spec.info.dur);
        let (mut f, mut last) = (Forward::open(FrameSpec { start, ..spec }, Pick::All, cancel)?, None);
        while let Some(p) = f.next(None) {
            last = Some(p);
        }
        if let Some(p) = last {
            return Ok(p);
        }
    }
    cancel.check()?;
    log::warn!("no picture: {why}");
    Err(anyhow!("The picture can't be decoded")).context(why)
}

/// Goes backwards: decodes stretches forwards and hands them out from their ends. Each has to begin at a key picture that may
/// be long before it, so several are decoded side by side. The first ones are short: the first picture comes soon.
fn backward(spec: FrameSpec, cancel: Cancel) -> Receiver<Arc<Frame>> {
    let bytes = Frame::bytes(spec.width, spec.height, layout(&spec.info));
    let most = ((128 << 20) / bytes.max(1)).clamp(8, 240) as i64;
    // rounded times must not cost the picture that starts exactly at the file's beginning
    let total = (spec.number(Time::ZERO) + 1e-3).max(0.0) as i64 + 1;
    let (tx, rx) = bounded(4);
    let (plan, parts) = bounded::<Receiver<Vec<Arc<Frame>>>>(2);
    let run = |f: Box<dyn FnOnce() + Send>| {
        if let Err(e) = thread::Builder::new().name("backwards".into()).spawn(f) {
            log::error!("{e}");
        }
    };
    run(Box::new(move || {
        let (mut done, mut stretch) = (0, 8);
        while done < total && !cancel.cancelled() {
            let count = most.min(stretch).min(total - done);
            let start = spec.time(done + count - 1).max(Time::ZERO);
            let part = FrameSpec { start, reversed: false, ..spec.clone() };
            let (give, get) = bounded(1);
            let cancel = cancel.clone();
            run(Box::new(move || {
                let Ok(mut f) = FrameStream::open(&part) else { return };
                cancel.also(&f.stopper());
                let _ = give.send((0..count).map_while(|_| f.next()).collect());
            }));
            if plan.send(get).is_err() {
                return;
            }
            done += count;
            stretch *= 3;
        }
    }));
    run(Box::new(move || {
        // a stretch that failed ends it all: what comes after would be shown at the wrong time
        for frames in parts.iter().map_while(|p| p.recv().ok()) {
            for f in frames.into_iter().rev() {
                if tx.send(f).is_err() {
                    return;
                }
            }
        }
    }));
    rx
}

#[derive(Clone, Copy, PartialEq)]
enum Pick {
    /// What is shown at every step of the frame rate.
    Rate,
    /// Only what is shown at the start.
    First,
    /// Every picture from the last key picture before the start on.
    All,
    /// Just that key picture.
    Key,
}

/// One run of FFmpeg.
struct Forward {
    spec: FrameSpec,
    pick: Pick,
    cancel: Cancel,
    program: Program,
    /// How much earlier than wanted reading starts.
    lead: Time,
    sought: bool,
    vague: bool,
    first: bool,
    repeats: bool,
}

impl Forward {
    fn open(spec: FrameSpec, pick: Pick, cancel: &Cancel) -> Result<Forward> {
        let ext = spec.path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        // these have no list of key pictures: a jump may land behind the one that is needed
        let vague = ["ts", "mts", "m2ts", "mpg", "mpeg", "vob", "m2v"].contains(&ext.as_str());
        let lead = Time::from_secs(if vague { 1.5 } else { 0.0 });
        let own = spec.info.fps.map_or(0.0, |f| f.as_f64());
        let slower = own * 1.02 < spec.fps.as_f64() / spec.speed;
        let repeats = spec.info.vfr || spec.warp.is_some() || slower;
        let (cmd, sought) = decode(&spec, pick, lead)?;
        let program = Program::start(cmd, cancel)?;
        Ok(Forward { spec, pick, cancel: cancel.clone(), program, lead, sought, vague, first: true, repeats })
    }

    fn again(&mut self) -> bool {
        let run = decode(&self.spec, self.pick, self.lead)
            .and_then(|(cmd, sought)| Ok((Program::start(cmd, &self.cancel)?, sought)));
        match run {
            Ok((program, sought)) => (self.program, self.sought) = (program, sought),
            Err(e) => log::warn!("decoding: {e:#}"),
        }
        self.cancel.check().is_ok()
    }

    /// `last` is the picture before this one, to notice when nothing has changed.
    fn next(&mut self, last: Option<&Arc<Frame>>) -> Option<Arc<Frame>> {
        let s = &self.spec;
        let (w, h, layout) = (s.width, s.height, layout(&s.info));
        let mut data = buffer(Frame::bytes(w, h, layout));
        loop {
            let whole = self.program.fill(&mut data) == data.len();
            if self.first && !whole && self.spec.hw && !self.cancel.cancelled() {
                self.spec.hw = false; // the graphics card can't do it after all
                if self.again() {
                    continue;
                }
            }
            // a file without a list of its key pictures: maybe none came after the place we jumped to
            let missed = self.first && self.sought && !whole && self.vague;
            if !whole && !missed {
                recycle(data);
                return None;
            }
            let late = || {
                matches!(self.pick, Pick::Rate | Pick::First)
                    && self.program.printed().is_some_and(|t| t > 0.0)
            };
            if missed || (self.first && self.sought && late()) {
                // landed behind the wanted picture: begin earlier
                self.lead = Time((self.lead.0 * 4).max(TICKS * 4));
                if self.again() {
                    continue;
                }
                return None;
            }
            self.first = false;
            if let Some(l) = last.filter(|l| self.repeats && l.data == data) {
                recycle(data);
                return Some(l.clone());
            }
            return Some(Arc::new(Frame::new(w, h, layout, data)));
        }
    }
}

/// Time stamps are rounded (to milliseconds in MKV) and shaky in phone videos: a picture counts as
/// shown from this much before its own time on.
pub(crate) fn early(i: &MediaInfo) -> Time {
    let frame = i.fps.unwrap_or_default().frame_dur();
    if i.vfr { frame.scale(0.4) } else { Time((frame.0 / 4).min(TICKS / 1000)) }
}

pub(crate) fn layout(i: &MediaInfo) -> Layout {
    if i.alpha { Layout::Rgba } else { Layout::Yuv420 }
}

/// Filmed in HDR (phones do that), so it is converted.
pub fn is_hdr(i: &MediaInfo) -> bool {
    matches!(i.transfer.as_str(), "smpte2084" | "arib-std-b67")
}

/// The command, and whether it jumps into the file.
fn decode(spec: &FrameSpec, pick: Pick, lead: Time) -> Result<(Command, bool)> {
    let (s, i) = (spec, &spec.info);
    let mut c = ffmpeg(s.background)?;
    let big = i.width as u64 * i.height as u64 >= 2560 * 1440;
    if s.hw && big && ["h264", "hevc", "av1", "vp9"].contains(&i.codec.as_str()) && !i.alpha {
        c.args(["-hwaccel", "d3d11va", "-threads", "6"]);
    } else {
        // more threads need longer to give out the first picture and don't make small ones quicker
        let cores = thread::available_parallelism().map_or(4, |n| n.get());
        let most = if s.background {
            (cores / 2).clamp(2, 8)
        } else if big {
            16
        } else {
            8
        };
        c.args(["-threads", &cores.min(most).to_string()]);
    }
    if let Some(d) = alpha_decoder(&i.codec).filter(|_| i.alpha) {
        c.args(["-c:v", d]);
    }
    let zero = i.start + s.start + early(i);
    let sought = s.kind != MediaKind::Image && s.start > lead;
    if s.kind != MediaKind::Image {
        c.arg("-copyts");
        if s.keys {
            c.args(["-skip_frame", "nokey"]);
        }
    }
    if sought {
        let at = (zero - lead).secs() - early(i).secs() / 2.0;
        c.args(["-noaccurate_seek", "-seek_timestamp", "1", "-ss", &format!("{at:.6}")]);
    }
    c.arg("-i").arg(&s.path).args(["-map", "0:V:0"]);
    let mut f = vec![];
    if i.interlaced {
        f.push("bwdif=mode=send_frame:deint=interlaced".to_string());
    }
    if s.kind != MediaKind::Image && matches!(pick, Pick::Rate | Pick::First) {
        // Stamps next to a whole frame are only rounded (MKV has milliseconds, phones 1/600 s): without
        // this, 29.97 on a timeline of 30 stutters for a second every half minute.
        let own = i.fps.unwrap_or_default();
        let grid = format!(
            "round(ld(0)*{}/{})*{}/{}",
            own.num,
            own.den as i64 * TICKS,
            own.den as i64 * TICKS,
            own.num
        );
        let t = format!(
            "st(1,{grid});if(lt(abs(ld(1)-ld(0)),{}),ld(1),ld(0))",
            if i.vfr { 0 } else { TICKS / 900 }
        );
        let way = match &s.warp {
            None => format!("ld(2)/{}", s.speed),
            Some(w) => curve(w, s.start),
        };
        f.push(format!(
            "settb=1/{TICKS},setpts='st(0,PTS-{});st(2,({t})-{});st(3,{way});if(eq(N,0),print(ld(3),16),ld(3))'",
            i.start.0,
            (zero - i.start).0,
        ));
        // the last picture is there for one step longer, however far the steps are
        let more = (own.as_f64() / s.fps.as_f64()).ceil() as u32 + 1;
        f.push(format!(
            "tpad=stop_mode=clone:stop={more},fps={}/{}:start_time=0:round=up",
            s.fps.num, s.fps.den
        ));
    }
    f.push(look(i, s.kind, s.width, s.height));
    c.args(["-vf", &f.join(",")]);
    if pick != Pick::Rate && pick != Pick::All || s.kind == MediaKind::Image {
        c.args(["-frames:v", "1"]);
    }
    c.args(["-fps_mode", "passthrough", "-f", "rawvideo", "pipe:1"]);
    Ok((c, sought))
}

/// Longer curves don't fit into a command of Windows (32767 letters).
pub const MOST_PIECES: usize = 250;

/// Warp::timeline as FFmpeg writes it, for ld(2) ticks after `start`. The choice between the pieces is a tree: FFmpeg can't
/// read what is nested too deeply.
fn curve(w: &Warp, start: Time) -> String {
    fn pick(p: &[Piece], from: f64) -> String {
        let (left, right) = p.split_at(p.len() / 2);
        let [p] = p else {
            return format!("if(lt(ld(2),{}),{},{})", right[0].s - from, pick(left, from), pick(right, from));
        };
        let (s, v) = (p.s - from, p.v);
        if p.a == 0.0 {
            return format!("{:.2}+(ld(2)-({s:.2}))/{v:.12}", p.t);
        }
        format!(
            "{:.2}+2*(ld(2)-({s:.2}))/({v:.12}+sqrt({:.15e}+{:.15e}*(ld(2)-({s:.2}))))",
            p.t,
            v * v,
            2.0 * p.a
        )
    }
    let from = start.0 as f64;
    // what is over before the start is left out; a little may come before it
    let first = w.pieces().partition_point(|p| p.s <= from).saturating_sub(1);
    format!("{}-({:.2})", pick(&w.pieces()[first.saturating_sub(1)..], from), w.timeline(from))
}

/// Filters for size and colours: BT.709, limited range, or RGBA for what is see-through.
pub(crate) fn look(i: &MediaInfo, kind: MediaKind, w: u32, h: u32) -> String {
    let rgb = ["rgb", "bgr", "gbr", "argb", "abgr", "0rgb", "0bgr", "pal8"]
        .iter()
        .any(|p| i.pix_fmt.starts_with(p));
    let matrix = match () {
        _ if rgb || !i.matrix.is_empty() => "auto",
        // not noted: what players assume
        _ if kind != MediaKind::Image && (i.width >= 1280 || i.height > 576) => "bt709",
        _ => "smpte170m",
    };
    let flags = if kind == MediaKind::Image { "lanczos+accurate_rnd+full_chroma_int" } else { "bicubic" };
    if i.alpha {
        let to_rgb = format!("scale=in_color_matrix={matrix}:flags=full_chroma_int+accurate_rnd");
        if (w, h) == (i.width, i.height) {
            return format!("{to_rgb},format=rgba");
        }
        // the colour of invisible parts must not leak into the edges
        return format!(
            "{to_rgb},format=gbrap,premultiply=inplace=1,scale={w}:{h}:flags={flags},unpremultiply=inplace=1,\
             format=rgba"
        );
    }
    let or = |v: &str, other: &str| if v.is_empty() { other.to_string() } else { v.to_string() };
    let range = or(&i.range, "tv");
    let wide = ["bt2020", "smpte432", "smpte431"].contains(&i.primaries.as_str());
    if is_hdr(i) || wide {
        let (tone, transfer) = if is_hdr(i) {
            (":npl=203,format=gbrpf32le,zscale=p=bt709,tonemap=mobius:desat=0", i.transfer.as_str())
        } else {
            (",format=gbrpf32le,zscale=p=bt709", "bt709")
        };
        let (m, p) = (or(&i.matrix, "bt2020nc"), or(&i.primaries, "bt2020"));
        // made small first: the conversion is the slow part
        return format!(
            "scale={w}:{h}:flags={flags},zscale=tin={transfer}:min={m}:pin={p}:rin={range}:t=linear{tone},\
             zscale=t=bt709:m=bt709:r=tv,format=yuv420p"
        );
    }
    format!(
        "scale={w}:{h}:flags={flags}:in_color_matrix={matrix}:out_color_matrix=bt709:out_range=tv,format=yuv420p"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probe;
    use crate::testing::*;
    use qedit_core::{Fps, Glide, SpeedPoint};
    use std::path::Path;
    use std::time::{Duration, Instant};

    fn spec(path: &Path, start: f64, speed: f64, fps: Fps) -> FrameSpec {
        let (kind, info) = probe(path).unwrap();
        let (width, height) = (info.width, info.height);
        let start = Time::from_secs(start);
        FrameSpec {
            path: path.into(),
            kind,
            info,
            start,
            speed,
            warp: None,
            reversed: false,
            fps,
            width,
            height,
            hw: false,
            background: false,
            keys: false,
        }
    }
    fn numbers(s: &FrameSpec, count: usize) -> Vec<i64> {
        let mut f = FrameStream::open(s).unwrap();
        (0..count).map(|_| f.next().map_or(-1, |p| number(&p.data, p.width, p.height))).collect()
    }
    /// The numbers of the pictures that should be seen, given when each starts.
    fn wanted(s: &FrameSpec, count: usize, starts: &[(f64, i64)]) -> Vec<i64> {
        (0..count)
            .map(|n| {
                let way = n as f64 / s.fps.as_f64() * s.speed;
                let t = match s.warp {
                    None => s.start.secs() + if s.reversed { -way } else { way },
                    Some(_) => s.time(n as i64).secs(),
                } + early(&s.info).secs();
                starts.iter().rev().find(|(at, _)| *at <= t).unwrap_or(&starts[0]).1
            })
            .collect()
    }
    fn check(s: &FrameSpec, count: usize, starts: &[(f64, i64)]) {
        assert_eq!(numbers(s, count), wanted(s, count, starts), "{:?} {:?} x{}", s.path, s.start, s.speed);
    }

    #[test]
    fn every_picture_is_the_right_one() {
        let dir = tempfile::tempdir().unwrap();
        let job = |(name, rate, num, den): (&str, &str, u32, u32)| {
            let file = dir.path().join(name);
            // long distances between key pictures, with B pictures
            let v = "-c:v libx264 -preset ultrafast -bf 3 -g 250 -crf 18";
            ff(&format!("-f lavfi -i {} {v} {}", q(Path::new(&numbered(rate, 400, 96, 64))), q(&file)));
            let own = Fps::new(num, den);
            let starts: Vec<(f64, i64)> = (0..400).map(|n| (own.time(n).secs(), n)).collect();
            assert_eq!(probe(&file).unwrap().1.dur, own.time(400), "{name}");
            check(&spec(&file, 0.0, 1.0, own), 400, &starts);
            check(&spec(&file, own.time(301).secs(), 1.0, own), 110, &starts);
            check(&spec(&file, 1.2345, 1.0, Fps::new(30, 1)), 40, &starts);
            check(&spec(&file, 1.5, 2.7, Fps::new(24000, 1001)), 30, &starts);
            check(&spec(&file, 2.0, 0.3, Fps::new(60, 1)), 60, &starts);
            let s = spec(&file, own.time(395).secs(), 1.0, own);
            assert_eq!(number(&still(&s).unwrap().data, 96, 64), 395);
            check(&FrameSpec { reversed: true, ..s }, 100, &starts);
        };
        thread::scope(|s| {
            for f in [
                ("a.mp4", "24000/1001", 24000, 1001),
                ("b.mkv", "30000/1001", 30000, 1001),
                ("c.mkv", "60", 60, 1),
                ("d.mp4", "144", 144, 1),
                ("e.ts", "50", 50, 1),
            ] {
                s.spawn(move || job(f));
            }
        });
    }

    #[test]
    fn varying_frame_rates_and_the_ends_of_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("vfr.mp4");
        // a screen recording: pictures only when something moves, and a long still end with sound
        let keep = |n: i64| n % 7 != 3 && n % 5 != 1 && !(100..190).contains(&n) && n < 280;
        let v = numbered("60", 300, 96, 64);
        let v = format!("{v},select='(mod(n,7)-3)*(mod(n,5)-1)*not(between(n,100,189))*lt(n,280)'");
        ff(&format!(
            "-f lavfi -i {} -f lavfi -i sine=d=6 -fps_mode passthrough -c:v libx264 -preset ultrafast -bf 2 {}",
            q(Path::new(&v)),
            q(&file)
        ));
        let starts: Vec<(f64, i64)> = (0..300).filter(|n| keep(*n)).map(|n| (n as f64 / 60.0, n)).collect();
        let s = spec(&file, 0.0, 1.0, Fps::new(60, 1));
        assert!(s.info.vfr && s.info.fps == Some(Fps::new(60, 1)) && (s.info.dur.secs() - 6.0).abs() < 0.05);
        check(&s, 330, &starts);
        for (t, speed) in [(2.5, 1.0), (3.1, 0.5), (1.0, 3.0), (5.5, 1.0), (9.0, 1.0)] {
            check(&spec(&file, t, speed, Fps::new(30, 1)), 30, &starts);
        }
        check(&FrameSpec { reversed: true, ..spec(&file, 5.0, 1.0, Fps::new(30, 1)) }, 160, &starts);
        // what doesn't change is the same picture, not a copy
        let mut f = FrameStream::open(&spec(&file, 2.0, 1.0, Fps::new(60, 1))).unwrap();
        let (a, b) = (f.next().unwrap(), f.next().unwrap());
        assert_eq!(a.id, b.id);
        f.skip(100).unwrap();
        assert_eq!(number(&f.next().unwrap().data, 96, 64), 222);
        f.skip(150).unwrap();
        assert_eq!(number(&f.next().unwrap().data, 96, 64), 279);
        // a picture file goes on forever
        let png = dir.path().join("p.png");
        ff(&format!("-f lavfi -i color=red:s=64x64 -frames:v 1 {}", q(&png)));
        let mut f = FrameStream::open(&spec(&png, 5.0, 1.0, Fps::new(30, 1))).unwrap();
        assert_eq!(f.next().unwrap().id, f.next().unwrap().id);
    }

    #[test]
    fn a_changing_speed_shows_the_right_pictures() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("n.mp4");
        ff(&format!(
            "-f lavfi -i {} -c:v libx264 -preset ultrafast -g 30 {}",
            numbered("30000/1001", 300, 96, 64),
            q(&file)
        ));
        let starts: Vec<(f64, i64)> = (0..300).map(|n| (n as f64 * 1001.0 / 30000.0, n)).collect();
        let point = |at: f64, speed: f64, to| SpeedPoint { at: Time::from_secs(at), speed, to };
        use Glide::*;
        let all = [
            vec![
                point(1.0, 1.0, Smooth),
                point(3.0, 0.2, Smooth),
                point(5.0, 6.0, Smooth),
                point(8.0, 1.0, Smooth),
            ],
            vec![
                point(0.0, 4.0, Linear),
                point(4.0, 0.5, Hold),
                point(6.0, 2.0, Linear),
                point(9.0, 0.3, Linear),
            ],
            // so many that FFmpeg would give up if they were nested
            (0..25).map(|n| point(n as f64 * 0.4, [0.5, 3.0][n % 2], Smooth)).collect(),
        ];
        for ramp in all {
            let warp = Some(Arc::new(Warp::new(&ramp, 1.0)));
            for (start, reversed) in [(0.0, false), (2.2, false), (9.5, true)] {
                let s =
                    FrameSpec { warp: warp.clone(), reversed, ..spec(&file, start, 1.0, Fps::new(60, 1)) };
                assert!((s.number(s.time(77)) - 77.0).abs() < 1e-3);
                check(&s, 400, &starts);
            }
        }
    }

    #[test]
    fn stopping_never_waits() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.mp4");
        ff(&format!("-f lavfi -i testsrc2=s=1280x720:r=60:d=3 -c:v libx264 -preset ultrafast {}", q(&file)));
        let mut f = FrameStream::open(&spec(&file, 0.0, 1.0, Fps::new(60, 1))).unwrap();
        assert!(f.next().is_some());
        let stop = f.stopper();
        let t = thread::spawn(move || while f.next().is_some() {});
        thread::sleep(Duration::from_millis(30));
        stop.cancel();
        t.join().unwrap();
        // the best of a few: a busy computer may take a break in the middle of one, but waiting would slow down all
        let backwards = FrameSpec { reversed: true, ..spec(&file, 2.9, 1.0, Fps::new(60, 1)) };
        let took = [(); 5].map(|()| {
            let mut f = FrameStream::open(&backwards).unwrap();
            assert!(f.next().is_some());
            let t = Instant::now();
            drop(f);
            t.elapsed()
        });
        assert!(took.iter().min().unwrap() < &Duration::from_millis(50), "{took:?}");
    }

    #[test]
    fn colours_come_out_as_bt709() {
        let dir = tempfile::tempdir().unwrap();
        let p = |n: &str| dir.path().join(n);
        let middle = |f: &Frame| {
            let (w, h) = (f.width as usize, f.height as usize);
            let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
            let at = w * h + ch / 2 * cw + cw / 2;
            [f.data[h / 2 * w + w / 2], f.data[at], f.data[at + cw * ch]].map(i32::from)
        };
        let near = |got: [i32; 3], want: [i32; 3], by: i32| {
            assert!(got.iter().zip(want).all(|(a, b)| (a - b).abs() <= by), "{got:?} instead of {want:?}");
        };
        // orange (230, 120, 40): as BT.601 in a small file that doesn't say so, as full range, from RGB
        let orange = [134, 82, 180]; // BT.709, limited
        let to = |m: &str, r: &str, f: &str| {
            format!(
                "color=0xE67828:s=320x240:d=0.2,format=gbrp,scale=out_color_matrix={m}:out_range={r},format={f}"
            )
        };
        ff(&format!("-f lavfi -i {} -c:v ffv1 {}", to("smpte170m", "tv", "yuv420p"), q(&p("sd.mkv"))));
        ff(&format!(
            "-f lavfi -i {} -c:v libx264 -qp 1 -color_range pc -colorspace bt709 {}",
            to("bt709", "pc", "yuv420p"),
            q(&p("full.mp4"))
        ));
        ff(&format!("-f lavfi -i {},format=bgr0 -c:v ffv1 {}", to("bt709", "tv", "gbrp"), q(&p("rgb.mkv"))));
        ff(&format!(
            "-f lavfi -i {} -frames:v 1 -q:v 1 {}",
            to("smpte170m", "pc", "yuvj444p"),
            q(&p("photo.jpg"))
        ));
        for f in ["sd.mkv", "full.mp4", "rgb.mkv", "photo.jpg"] {
            let mut s = spec(&p(f), 0.0, 1.0, Fps::new(25, 1));
            near(middle(&still(&s).unwrap()), orange, 2);
            (s.width, s.height) = (160, 91);
            near(middle(&still(&s).unwrap()), orange, 2);
        }
        // HDR white for normal pictures (203 nits) stays white, and not grey or orange
        ff(&format!(
            "-f lavfi -i color=white:s=320x240:d=0.2,format=gbrpf32le,zscale=tin=linear:pin=bt709:t=smpte2084:p=bt2020:\
             m=bt2020nc:r=tv:npl=203,format=yuv420p10le -c:v libx265 -x265-params log-level=none -color_trc smpte2084 \
             -color_primaries bt2020 -colorspace bt2020nc {}",
            q(&p("hdr.mp4"))
        ));
        let s = spec(&p("hdr.mp4"), 0.0, 1.0, Fps::new(25, 1));
        assert!(is_hdr(&s.info));
        let [y, u, v] = middle(&still(&s).unwrap());
        assert!((190..=236).contains(&y) && (u - 128).abs() < 3 && (v - 128).abs() < 3, "{y} {u} {v}");
        // half a red square on nothing: edges stay red when it is made smaller
        ff(&format!(
            "-f lavfi -i color=black@0:s=200x200,format=rgba,drawbox=0:0:101:200:red@1:fill:replace=1 -frames:v 1 {}",
            q(&p("a.png"))
        ));
        let mut s = spec(&p("a.png"), 0.0, 1.0, Fps::new(25, 1));
        (s.width, s.height) = (50, 50);
        let f = still(&s).unwrap();
        assert_eq!(f.layout, Layout::Rgba);
        let row: Vec<&[u8]> = f.data[25 * 200..26 * 200].chunks(4).collect();
        assert!(row[3][0] > 252 && row[3][1..] == [0, 0, 255] && row[45][3] == 0, "{row:?}");
        assert!(
            row.iter().any(|p| (30..225).contains(&p[3])) && row.iter().all(|p| p[3] < 9 || p[0] > 235),
            "{row:?}"
        );
    }
}
