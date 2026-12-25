//! The frames an export needs, each exactly the one the scene names, decoded ahead of time.
use super::options::Frame as Out;
use anyhow::{Context, Result, anyhow, bail};
use crossbeam_channel::{Receiver, bounded};
use qedit_core::{Fps, MediaId, MediaKind, Project, SeqId, TICKS, Time};
use qedit_media::{Cancel, Frame, FrameSpec, FrameStream};
use qedit_render::{Need, Scene, scene};
use std::collections::VecDeque;
use std::sync::Arc;
use std::thread;

/// Pictures the plan is ahead of the renderer: decoders for what comes after a cut are open by then.
const AHEAD: i64 = 45;
/// Decoded pictures waiting for a stream's turn, in bytes.
const WAITING: usize = 64 << 20;
/// Pictures that are rather decoded and dropped than jumped over with a new decoder.
const SKIP: i64 = 30;
/// Two times this close are the same picture.
const NEAR: i64 = TICKS / 20_000;

/// The scenes of an export in order, with their frames.
pub(super) struct Feeder {
    pub project: Arc<Project>,
    pub sequence: SeqId,
    pub from: Time,
    pub fps: Fps,
    pub total: i64,
    pub out: Out,
    pub transparent: bool,
    /// Lower priority for the decoders.
    pub background: bool,
    pub cancel: Cancel,
    streams: Vec<Stream>,
    plan: VecDeque<(Scene, Vec<Ticket>)>,
    planned: i64,
    done: i64,
    next_id: u64,
}

/// Which picture of which stream a need is.
struct Ticket {
    need: Need,
    stream: u64,
    index: i64,
}

/// One decoder. Its picture i is what the file shows at start + i * step.
struct Stream {
    id: u64,
    media: MediaId,
    size: (u32, u32),
    /// Decoded in the file's own size, so there is nothing better.
    full: bool,
    start: Time,
    step: i64,
    /// Last picture that was promised, and for which picture of the export.
    index: i64,
    used: i64,
    /// Number of the picture in `now`.
    at: i64,
    now: Option<Arc<Frame>>,
    pictures: Receiver<Result<Arc<Frame>>>,
    cancel: Cancel,
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl Stream {
    fn time(&self, i: i64) -> i64 {
        self.start.0 + i * self.step
    }

    /// How many pictures further this need is; None if it isn't one of the next ones.
    fn way_to(&self, need: &Need, size: (f64, f64)) -> Option<i64> {
        let small = self.size.0 as f64 * 1.1 < size.0 || self.size.1 as f64 * 1.1 < size.1;
        if self.media != need.media || small && !self.full {
            return None;
        }
        let k = ((need.source.0 - self.time(self.index)) as f64 / self.step as f64).round() as i64;
        let near = (self.time(self.index + k) - need.source.0).abs() <= NEAR;
        ((0..=SKIP).contains(&k) && near).then_some(k)
    }

    fn get(&mut self, index: i64) -> Result<Arc<Frame>> {
        while self.at < index {
            self.now = Some(self.pictures.recv().map_err(|_| anyhow!("The decoder stopped."))??);
            self.at += 1;
        }
        self.now.clone().context("The decoder stopped.")
    }
}

impl Feeder {
    pub fn new(
        project: &Arc<Project>,
        sequence: SeqId,
        from: Time,
        fps: Fps,
        total: i64,
        out: Out,
    ) -> Feeder {
        Feeder {
            project: project.clone(),
            sequence,
            from,
            fps,
            total,
            out,
            transparent: false,
            background: false,
            cancel: Cancel::new(),
            streams: vec![],
            plan: VecDeque::new(),
            planned: 0,
            done: 0,
            next_id: 0,
        }
    }

    fn scene(&self, n: i64) -> Scene {
        let mut s = scene(&self.project, self.sequence, self.from + self.fps.time(n));
        s.view = self.out.view;
        if self.transparent {
            s.background = None;
        }
        s
    }

    /// The next moment and all its frames, waiting for them. None after the last one.
    #[allow(clippy::type_complexity)]
    pub fn next(&mut self) -> Result<Option<(Scene, Vec<(Need, Arc<Frame>)>)>> {
        while self.planned < self.total && self.planned < self.done + AHEAD {
            let s = self.scene(self.planned);
            let mut tickets = vec![];
            for need in s.needs() {
                tickets.push(self.ticket(*need)?);
            }
            self.plan.push_back((s, tickets));
            self.planned += 1;
        }
        let Some((scene, tickets)) = self.plan.pop_front() else { return Ok(None) };
        let mut frames = Vec::with_capacity(tickets.len());
        for t in tickets {
            let s = self.streams.iter_mut().find(|s| s.id == t.stream).context("no decoder")?;
            let f = s.get(t.index);
            self.cancel.check()?;
            let f = f.with_context(|| {
                let m = self.project.media(t.need.media);
                let name = m.map_or_else(String::new, |m| m.name.clone());
                let at = qedit_core::clock(t.need.source);
                format!("{name} can't be read at {at}. Replace the file or take it out of the timeline.")
            })?;
            frames.push((t.need, f));
        }
        self.streams.retain(|s| s.used > self.done);
        self.done += 1;
        Ok(Some((scene, frames)))
    }

    /// Finds the stream that has this need next, or opens one.
    fn ticket(&mut self, need: Need) -> Result<Ticket> {
        let k = (self.out.width as f64 / self.out.view.w).max(self.out.height as f64 / self.out.view.h);
        let size = (need.size.0.abs() * k, need.size.1.abs() * k);
        let best =
            self.streams.iter_mut().filter_map(|s| Some((s.way_to(&need, size)?, s))).min_by_key(|s| s.0);
        let s = match best {
            Some((way, s)) => {
                s.index += way;
                s
            }
            None => {
                let s = self.open(&need, k)?;
                self.streams.push(s);
                self.streams.last_mut().unwrap()
            }
        };
        s.used = self.planned;
        Ok(Ticket { need, stream: s.id, index: s.index })
    }

    fn open(&mut self, need: &Need, k: f64) -> Result<Stream> {
        let media = self.project.media(need.media).context("The file isn't in the project.")?;
        let info = &media.info;
        // The largest it gets while it is seen: another size in the middle would be visible.
        let mut size = need.size;
        for ahead in [1, 15, 60, 240, 900] {
            let s = self.scene((self.planned + ahead).min(self.total - 1));
            let Some(n) = s.needs().iter().find(|n| n.clip == need.clip) else { break };
            size = (size.0.abs().max(n.size.0.abs()), size.1.abs().max(n.size.1.abs()));
        }
        let own = (info.width.max(1), info.height.max(1));
        let part = (size.0.abs() * k / own.0 as f64).max(size.1.abs() * k / own.1 as f64);
        let full = part > 0.67;
        let even = |v: u32| ((v as f64 * part / 2.0).ceil() as u32 * 2).clamp(2, v.max(2));
        let size = if full { own } else { (even(own.0), even(own.1)) };

        let frame = self.fps.frame_dur().0;
        let step = if media.kind == MediaKind::Image { frame } else { self.step(need).unwrap_or(frame) };
        let spec = FrameSpec {
            speed: step.abs() as f64 / frame as f64,
            reversed: step < 0,
            hw: true,
            background: self.background,
            ..FrameSpec::of(media, false, need.source, self.fps, size)
        };
        let bytes = Frame::bytes(size.0, size.1, qedit_media::Layout::Rgba) / 2;
        let (tx, pictures) = bounded((WAITING / bytes).clamp(2, 16));
        let cancel = Cancel::new();
        self.cancel.also(&cancel);
        let stop = cancel.clone();
        thread::Builder::new().name("export decoder".into()).spawn(move || {
            let mut stream = match FrameStream::open(&spec) {
                Ok(s) => s,
                Err(e) => return drop(tx.send(Err(e))),
            };
            stop.also(&stream.stopper());
            loop {
                let f = stream.next().ok_or_else(|| anyhow!("{}", stream.error().unwrap_or_default()));
                let failed = f.is_err();
                if tx.send(f).is_err() || failed {
                    return;
                }
            }
        })?;
        self.next_id += 1;
        Ok(Stream {
            id: self.next_id,
            media: need.media,
            size,
            full,
            start: need.source,
            step,
            index: 0,
            used: self.planned,
            at: -1,
            now: None,
            pictures,
            cancel,
        })
    }

    /// Source time from one picture to the next. Inside a nested sequence it may stand still or jump
    /// by several frames, so the smallest way is what counts.
    fn step(&self, need: &Need) -> Option<i64> {
        let (mut last, mut best) = (need.source.0, None::<i64>);
        for n in self.planned + 1..(self.planned + 13).min(self.total) {
            let s = self.scene(n);
            let Some(next) = s.needs().iter().find(|x| (x.clip, x.media) == (need.clip, need.media)) else {
                break;
            };
            let way = next.source.0 - last;
            last = next.source.0;
            if way.abs() > NEAR && best.is_none_or(|b| way.abs() < b.abs()) {
                best = Some(way);
            }
        }
        let best = best?;
        // the clip knows its speed better than two rounded times do
        let clip = self.project.sequence(self.sequence)?.clip(need.clip);
        let exact = clip.map(|c| self.fps.frame_dur().scale(c.speed).0 * if c.reversed { -1 } else { 1 });
        Some(exact.filter(|e| (e - best).abs() <= 2).unwrap_or(best))
    }
}

/// The frame for a need of the scene it came with.
pub(super) fn find(frames: &[(Need, Arc<Frame>)], need: &Need) -> Option<Arc<Frame>> {
    let same = |n: &Need| (n.clip, n.media, n.source) == (need.clip, need.media, need.source);
    frames.iter().find(|(n, _)| same(n)).map(|(_, f)| f.clone())
}

/// All frames of one scene, each decoded for itself; `fill` is the size of the output.
pub(super) fn stills(p: &Project, s: &Scene, fill: (u32, u32)) -> Result<Vec<(Need, Arc<Frame>)>> {
    let k = (fill.0 as f64 / s.view.w).max(fill.1 as f64 / s.view.h);
    let mut all = vec![];
    for need in s.needs() {
        let Some(m) = p.media(need.media) else { bail!("The file isn't in the project.") };
        let own = (m.info.width.max(1), m.info.height.max(1));
        let part = (need.size.0.abs() * k / own.0 as f64).max(need.size.1.abs() * k / own.1 as f64);
        let even = |v: u32| ((v as f64 * part / 2.0).ceil() as u32 * 2).clamp(2, v.max(2));
        let size = if part > 0.67 { own } else { (even(own.0), even(own.1)) };
        let spec = FrameSpec { hw: true, ..FrameSpec::of(m, false, need.source, Fps::new(30, 1), size) };
        let f = qedit_media::still(&spec).with_context(|| format!("{} can't be read.", m.name))?;
        all.push((*need, Arc::new(f)));
    }
    Ok(all)
}
