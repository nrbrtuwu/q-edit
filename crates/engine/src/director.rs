//! The thread that decides what is decoded and draws the pictures.
use crate::engine::{Messages, Msg, Next, Options, Picture, Quality, Shared, Surface};
use crate::feed::{Feeder, Job, Tick, Use, Want};
use crossbeam_channel::{RecvTimeoutError, Sender};
use qedit_core::{ClipId, Fps, Project, Rect, SeqId, Time};
use qedit_render::{Gpu, Need, Renderer, output, scene};
use std::collections::{HashSet, VecDeque};
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// After so long the full quality gets another chance the next time something is played.
const AGAIN: Duration = Duration::from_secs(20);
/// Finished pictures that wait for their moment.
const AHEAD: usize = 3;
/// Seconds decoded ahead, and seconds in which decoders for coming clips are opened.
const NEAR: f64 = 0.7;
const FAR: f64 = 3.0;
/// Seconds before and after a standing playhead of which small pictures are made: at first, and when it stays there. As far
/// as the memory for them goes.
const AROUND: [i64; 2] = [3, 40];
/// How far away a picture may be that stands in for a missing one.
const INSTEAD: i64 = 12;

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// What it works with, as the clock had it when it was last looked at.
struct Now {
    project: Arc<Project>,
    seq: SeqId,
    fps: Fps,
    run: u64,
    playing: bool,
    at: i64,
    rate: f64,
    end: Time,
    looped: Option<(Time, Time)>,
    asked: Instant,
}

/// The standing picture.
struct Still {
    /// The frame it works on, which isn't always the last one asked for.
    tick: Tick,
    /// The moments around it, the first ones to be decoded first.
    around: Vec<Tick>,
    since: Instant,
    asked: Instant,
    /// What is shown of it.
    done: There,
    /// Something in it has changed.
    dirty: bool,
}

/// How much of a moment is decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum There {
    Nothing,
    /// Pictures from close by.
    Near,
    /// The right ones, but too small.
    Soft,
    All,
}

/// The small pictures around a standing playhead.
#[derive(Default)]
struct Rough {
    around: Option<i64>,
    /// Frames that are still to be looked at.
    left: Vec<Range<i64>>,
    /// What isn't decoded yet.
    ticks: Vec<Tick>,
}

pub(crate) struct Director {
    s: Arc<Shared>,
    rx: Messages,
    options: Options,
    view: ((u32, u32), Option<Rect>),
    gpu: Gpu,
    renderer: Renderer,
    feed: Feeder,
    now: Now,
    surfaces: Vec<Arc<Surface>>,
    /// Pictures the graphics card may still be working on.
    submitted: VecDeque<wgpu::SubmissionIndex>,
    count: u64,
    /// Clips the renderer has a last picture of.
    drawn: HashSet<ClipId>,
    // playing
    ticks: VecDeque<Tick>,
    /// What comes after `ticks`.
    next: Option<(u32, i64)>,
    /// Auto quality: how often the size is halved, and that only every n-th picture is shown.
    lowered: u8,
    thin: i64,
    late: VecDeque<Instant>,
    /// When `lowered` or `thin` was last changed because it was too slow.
    slowed: Option<Instant>,
    pushed: Instant,
    assigned: Instant,
    // standing
    still: Still,
    rough: Rough,
    /// The last time something was asked for or changed.
    stirred: Instant,
}

impl Director {
    pub fn new(gpu: &Gpu, s: Arc<Shared>, rx: Messages, tx: Sender<Msg>, options: Options) -> Director {
        let now = Director::look(&s);
        let feed = Feeder::new(options.cache, Arc::new(move || drop(tx.send(Msg::Frame))));
        let t = Instant::now();
        let tick = Tick { seg: 0, frame: i64::MIN / 2, wants: vec![] };
        let mut d = Director {
            s,
            rx,
            options,
            view: ((0, 0), None),
            gpu: gpu.clone(),
            renderer: Renderer::new(gpu),
            feed,
            now,
            surfaces: vec![],
            submitted: VecDeque::new(),
            count: 0,
            drawn: HashSet::new(),
            ticks: VecDeque::new(),
            next: None,
            lowered: 0,
            thin: 1,
            late: VecDeque::new(),
            slowed: None,
            pushed: t,
            assigned: t,
            still: Still { tick, around: vec![], since: t, asked: t, done: There::All, dirty: false },
            rough: Rough::default(),
            stirred: t,
        };
        d.set_options(options);
        d
    }

    fn look(s: &Shared) -> Now {
        let c = s.clock.lock();
        Now {
            project: c.project.clone(),
            seq: c.sequence().id,
            fps: c.fps(),
            run: c.run,
            playing: c.playing,
            at: c.fps().frame(c.at),
            rate: c.rate,
            end: c.end,
            looped: c.looped,
            asked: c.asked,
        }
    }

    fn set_options(&mut self, o: Options) {
        (self.feed.hardware, self.feed.proxies) = (o.hardware, o.proxies);
        let mut f = self.feed.frames.lock();
        if o.proxies != self.options.proxies {
            // which file a picture came from can't be seen any more
            f.limit = 0;
            f.trim();
        }
        f.limit = o.cache;
        f.trim();
        self.options = o;
    }

    pub fn run(mut self) {
        let mut wait = Some(Duration::ZERO);
        loop {
            let first = match wait {
                None => match self.rx.recv() {
                    Ok(m) => Some(m),
                    Err(_) => return,
                },
                Some(d) => match self.rx.recv_timeout(d) {
                    Ok(m) => Some(m),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                },
            };
            // of many movements of the playhead only the last one counts
            let all: Vec<Msg> = first.into_iter().chain(self.rx.try_iter()).collect();
            let (mut go, mut again) = (false, false);
            for m in all {
                match m {
                    Msg::Quit => return,
                    Msg::Frame => {}
                    Msg::Go => go = true,
                    Msg::Project { other } => {
                        again = true;
                        if other {
                            self.renderer.forget();
                            self.drawn.clear();
                            self.feed.close();
                            self.lowered = 0;
                            self.thin = 1;
                        }
                    }
                    Msg::View(size, part) => {
                        again |= self.view != (size, part);
                        self.view = (size, part);
                    }
                    Msg::Options(o) => {
                        if o != self.options {
                            again = true;
                            (self.lowered, self.thin) = (0, 1);
                            self.feed.close();
                            self.set_options(o);
                        }
                    }
                }
            }
            if go || again {
                self.turn(again);
            }
            wait = if self.now.playing {
                let drawn = self.play();
                Some(if drawn { Duration::ZERO } else { ms(12) })
            } else {
                self.stand()
            };
            self.tell();
        }
    }

    /// Takes over what was asked for.
    fn turn(&mut self, again: bool) {
        let old = std::mem::replace(&mut self.now, Director::look(&self.s));
        self.stirred = Instant::now();
        let n = &self.now;
        if n.playing {
            if n.run != old.run {
                // a pause at the same rate doesn't make the computer faster
                if self.slowed.is_some_and(|t| t.elapsed() > AGAIN) {
                    (self.lowered, self.thin, self.slowed) = (0, 1, None);
                }
                self.late.clear();
                self.next = Some((0, n.at));
                self.pushed = self.stirred;
                let mut s = self.s.stats.lock();
                (s.shown, s.dropped) = (0, 0);
            } else {
                // what is finished already is shown, from there on it is new
                let last = self.s.screen.lock().queue.back().map(|q| (q.seg, q.frame));
                let first = self.ticks.front().map(|t| (t.seg, t.frame));
                self.next = last.and_then(|(seg, f)| self.after(seg, f)).or(first).or(self.next);
            }
            self.ticks.clear();
            self.rough = Rough::default();
        } else if again {
            self.rough = Rough::default();
            self.still.dirty = true;
            self.set_still(n.at);
        }
    }

    /// Timeline frames from one picture to the next, negative when going backwards.
    fn step(&self) -> i64 {
        let n = (self.now.rate.abs().round() as i64).max(1) * self.thin;
        if self.now.rate < 0.0 { -n } else { n }
    }
    fn after(&self, seg: u32, frame: i64) -> Option<(u32, i64)> {
        let (n, f) = (&self.now, frame + self.step());
        if f < 0 {
            return None;
        }
        if n.fps.time(f) < n.end || n.rate < 0.0 {
            return Some((seg, f));
        }
        n.looped.map(|(from, _)| (seg + 1, n.fps.frame(from)))
    }

    /// Pixels drawn for a pixel of the sequence, the size of the picture, and the part of the frame it shows.
    fn scale(&self) -> (f64, (u32, u32), Rect) {
        let p = &self.now.project;
        let (w, h) = p.sequence(self.now.seq).map_or((1920, 1080), |s| (s.width.max(1), s.height.max(1)));
        let whole = Rect { x: 0.0, y: 0.0, w: w as f64, h: h as f64 };
        let part = self.view.1.filter(|r| r.w >= 1.0 && r.h >= 1.0).unwrap_or(whole);
        let shown = match self.view.0 {
            (0, _) | (_, 0) => 0.5,
            (w, h) => (w as f64 / part.w).min(h as f64 / part.h).min(1.0),
        };
        let k = match self.options.quality {
            Quality::Auto if self.now.playing => shown / f64::from(1 << self.lowered),
            Quality::Auto => shown,
            Quality::Full => 1.0,
            Quality::Half => 0.5,
            Quality::Quarter => 0.25,
        };
        let size = |v: f64| ((v * k).round() as u32).max(2);
        (k, (size(part.w), size(part.h)), part)
    }

    fn tick(&self, seg: u32, frame: i64, what: Use) -> Tick {
        let n = &self.now;
        let wants = self.feed.wants(&n.project, n.seq, n.fps.time(frame), self.scale().0, what);
        Tick { seg, frame, wants }
    }

    fn there(&self, t: &Tick) -> There {
        let f = self.feed.frames.lock();
        let one = |w: &Want| match () {
            _ if f.has(w.key, w.size) || f.broken(w.key.file) => There::All,
            _ if f.has_any(w.key) => There::Soft,
            _ if f.near(w.key, INSTEAD).is_some() => There::Near,
            _ => There::Nothing,
        };
        t.wants.iter().map(one).min().unwrap_or(There::All)
    }

    // playing

    /// Draws the next picture if it is needed yet, and returns whether it did. Only one at a time: on a slow computer
    /// there is always another one to draw, and what the user does in the meantime has to be heard.
    fn play(&mut self) -> bool {
        let step = self.step();
        let speed = self.now.fps.as_f64() * self.now.rate.abs() / step.abs() as f64;
        while self.ticks.len() < ((speed * FAR) as usize).clamp(8, 240)
            && let Some((seg, frame)) = self.next
        {
            self.next = self.after(seg, frame);
            self.ticks.push_back(self.tick(seg, frame, Use::Playing));
        }
        self.leave_out();
        if self.assigned.elapsed() > ms(6) || self.ticks.len() < 8 {
            self.assigned = Instant::now();
            let bytes = self.ticks.front().map_or(0, Feeder::bytes).max(1);
            let most = (self.options.cache / 3 / bytes).max(4);
            let near = ((speed * NEAR) as usize).clamp(4, most);
            let fps = self.now.fps;
            let fps = Fps::new(fps.num, fps.den * step.unsigned_abs() as u32);
            let job = Job { ticks: self.ticks.make_contiguous(), near, fps, what: Use::Playing };
            self.feed.assign(&self.now.project, &[job], ms(500));
        }
        let drawn = self.draw_next(speed);
        self.start();
        drawn
    }

    fn draw_next(&mut self, speed: f64) -> bool {
        let waiting = self.s.screen.lock().queue.iter().filter(|q| q.run == self.now.run).count();
        let Some(t) = self.ticks.front().filter(|_| waiting < AHEAD) else { return false };
        let there = self.there(t);
        if there < There::All {
            let due = {
                let c = self.s.clock.lock();
                let late = !c.sounding && c.asked.elapsed() > ms(100);
                if late { 0.0 } else { c.due_in(t.seg, t.frame, self.s.position(&c)) }
            };
            // better soft or a little late than nothing, but only if it has to be
            let blank = || t.wants.iter().any(|w| !self.drawn.contains(&w.clip));
            let stuck = self.pushed.elapsed();
            let now = there == There::Soft && due < 0.7 / speed || due <= 0.0 && stuck > ms(300);
            if !now || (there == There::Nothing && blank() && stuck < ms(1500)) {
                return false;
            }
        }
        let Some(t) = self.ticks.pop_front() else { return false };
        let picture = self.draw(t.frame, there == There::All);
        self.pushed = Instant::now();
        let next = Next { run: self.now.run, seg: t.seg, frame: t.frame, picture };
        self.s.screen.lock().queue.push_back(next);
        self.s.stats.lock().shown += 1;
        true
    }

    /// The sound starts when the first pictures are there, so that nothing is missing right at the start.
    fn start(&mut self) {
        let mut c = self.s.clock.lock();
        if c.run != self.now.run || !c.playing || c.sounding {
            return;
        }
        let ready = self.s.screen.lock().queue.iter().filter(|q| q.run == c.run).count();
        if ready >= AHEAD || self.ticks.is_empty() || c.asked.elapsed() > ms(700) {
            self.s.output.read().play(c.at, c.rate);
            c.sounding = true;
            self.s.stats.lock().start_ms = c.asked.elapsed().as_secs_f32() * 1e3;
            self.s.beat.notify_all();
        }
    }

    /// Drops what can't be shown in time any more, and makes the pictures smaller when that happens often.
    fn leave_out(&mut self) {
        let (mut missed, mut slow) = (0, 0);
        {
            let c = self.s.clock.lock();
            let pos = self.s.position(&c);
            while c.run == self.now.run
                && let Some(t) = self.ticks.get(1)
                && c.due_in(t.seg, t.frame, pos) <= 0.0
            {
                // a decoder that has just been opened isn't slow, and would only have to start again
                if let Some(t) = self.ticks.pop_front() {
                    slow += usize::from(
                        self.there(&t) == There::All || t.wants.iter().any(|w| self.feed.at_hand(w)),
                    );
                }
                missed += 1;
            }
        }
        if missed == 0 {
            return;
        }
        self.s.stats.lock().dropped += missed;
        let now = Instant::now();
        // decoders that have just begun get some time; backwards it costs more to begin anew than smaller pictures save
        if self.now.rate < 0.0 || now - self.now.asked < ms(1000) {
            return;
        }
        self.late.extend((0..slow).map(|_| now));
        while self.late.front().is_some_and(|t| t.elapsed() > ms(2000)) {
            self.late.pop_front();
        }
        if self.late.len() < 6 {
            return;
        }
        let fast = self.now.rate.abs() > 1.0 || self.now.fps.as_f64() > 45.0;
        if self.now.rate.abs() > 1.0 && self.thin < 4 {
            self.thin *= 2;
        } else if self.options.quality == Quality::Auto && self.lowered < 2 {
            self.lowered += 1;
        } else if fast && self.thin < 4 {
            self.thin *= 2;
        } else {
            return;
        }
        self.slowed = Some(now);
        log::info!("too slow: size / {}, every {}. picture", 1 << self.lowered, self.thin);
        self.late.clear();
        self.next = self.ticks.front().map(|t| (t.seg, t.frame)).or(self.next);
        self.ticks.clear();
    }

    // standing

    /// Works on this frame from now on.
    fn set_still(&mut self, frame: i64) {
        let way = frame - self.still.tick.frame;
        // going back, the frames before it are wanted next
        let back = way < 0 && self.now.fps.time(-way) < Time::from_secs(2.0);
        let few = ((self.now.fps.as_f64() * 0.25) as i64).clamp(4, 16);
        let around = if back { (frame - few).max(0)..=frame } else { frame..=frame + few };
        let around: Vec<Tick> = around.map(|f| self.tick(0, f, Use::Playing)).collect();
        if frame != self.still.tick.frame || self.still.dirty {
            (self.still.done, self.still.since) = (There::Nothing, Instant::now());
        }
        self.still.asked = self.now.asked;
        (self.still.tick, self.still.around) = (self.tick(0, frame, Use::Sharp), around);
    }

    /// Returns how long nothing is to be done.
    fn stand(&mut self) -> Option<Duration> {
        if self.now.at != self.still.tick.frame {
            // while the playhead is dragged quickly, every decoder would be stopped before its first picture came: what is
            // begun is finished, unless the new place is quicker to reach
            let busy = self.still.done < There::Soft && self.still.since.elapsed() < ms(300);
            let quick = || self.tick(0, self.now.at, Use::Playing).wants.iter().all(|w| self.feed.at_hand(w));
            if !busy || quick() {
                self.set_still(self.now.at);
            }
        }
        let mut there = self.there(&self.still.tick);
        if there == There::Nothing && self.still.since.elapsed() > ms(1200) {
            there = There::Near; // it doesn't come: the rest without it
        }
        if there > self.still.done || self.still.dirty && there > There::Nothing {
            let picture = self.draw(self.still.tick.frame, there == There::All);
            self.s.show(picture);
            let took = self.still.asked.elapsed().as_secs_f32() * 1e3;
            let mut s = self.s.stats.lock();
            if self.still.done == There::Nothing {
                s.rough_ms = took;
            }
            if there == There::All {
                s.seek_ms = took;
            }
            (self.still.done, self.still.dirty) = (there, false);
        }
        // small pictures are enough while it moves
        let quiet = self.stirred.elapsed();
        let near = self.still.done != There::Soft || quiet > ms(50);
        let building = self.still.done == There::All && quiet > ms(250) && self.look_around();
        let f = self.feed.frames.lock();
        self.rough.ticks.retain(|t| !t.wants.iter().all(|w| f.has_any(w.key)));
        drop(f);
        let one = Fps::new(self.now.fps.num, self.now.fps.den);
        let near = Job {
            ticks: if near { &self.still.around } else { &[] },
            near: 99,
            fps: one,
            what: Use::Playing,
        };
        // the original of a file with a small copy, when the playhead rests
        let own = if quiet > ms(150) { std::slice::from_ref(&self.still.tick) } else { &[] };
        let own = Job { ticks: own, near: 1, fps: one, what: Use::Sharp };
        let rough = Job { ticks: &self.rough.ticks, near: usize::MAX, fps: one, what: Use::Rough };
        self.feed.assign(&self.now.project, &[near, own, rough], ms(6000));
        match () {
            _ if building => Some(Duration::ZERO),
            _ if self.still.done < There::All || self.now.at != self.still.tick.frame => Some(ms(30)),
            _ if self.rough.around.is_none() => Some(ms(100)),
            _ if self.feed.lanes() > 0 => Some(ms(1000)),
            _ => None,
        }
    }

    /// Finds out what is seen before and after a playhead that stands, a little at a time, the closest first. True while
    /// there is more to do.
    fn look_around(&mut self) -> bool {
        let at = self.still.tick.frame;
        let second = self.now.fps.as_f64().round().max(1.0) as i64;
        if self.rough.around.is_none_or(|a| (a - at).abs() > second) {
            let one = Feeder::bytes(&self.tick(0, at, Use::Rough)).max(1);
            let most = (self.options.cache / 5 / one) as i64 / 2;
            let end = self.now.project.sequence(self.now.seq).map_or(Time::ZERO, |s| s.end());
            let end = self.now.fps.frame(end);
            let [a, b] = AROUND.map(|s| (s * second).min(most));
            // taken from the back
            let parts = [at - b..at - a, at + a..at + b, at - a..at + a];
            let left = parts.map(|r| r.start.clamp(0, end)..r.end.clamp(0, end)).into();
            self.rough = Rough { around: Some(at), left, ticks: vec![] };
        }
        for _ in 0..16 {
            while self.rough.left.last().is_some_and(|r| r.is_empty()) {
                self.rough.left.pop();
            }
            let Some(f) = self.rough.left.last_mut().and_then(|r| r.next()) else { return false };
            let tick = self.tick(0, f, Use::Rough);
            self.rough.ticks.push(tick);
        }
        true
    }

    // drawing

    fn draw(&mut self, frame: i64, exact: bool) -> Picture {
        let begin = Instant::now();
        let (k, size, part) = self.scale();
        let n = &self.now;
        let time = n.fps.time(frame);
        let mut scene = scene(&n.project, n.seq, time);
        scene.view = part;
        self.drawn.extend(scene.needs().iter().map(|n| n.clip));
        let (feed, project) = (&self.feed, &n.project);
        // nothing is made between a picture that is only a stand-in and the next one
        let instead = std::cell::Cell::new(false);
        let find = |need: &Need| {
            let w = feed.want(project, need, k, Use::Sharp)?;
            let mut f = feed.frames.lock();
            if need.extra && (instead.get() || !f.has_any(w.key)) {
                return None;
            }
            instead.set(!f.has_any(w.key));
            let near = || f.near(w.key, INSTEAD);
            let key = if f.has_any(w.key) { w.key } else { near()? };
            f.get(key, w.size).map(|(p, _)| p)
        };
        let surface = surface(&mut self.surfaces, &self.gpu, size);
        self.renderer.render_into(&scene, &find, size.0, size.1, &surface.view);
        // never more than a few pictures ahead of the graphics card
        self.submitted.push_back(self.gpu.queue.submit([]));
        if self.submitted.len() > AHEAD {
            let wait =
                wgpu::PollType::Wait { submission_index: self.submitted.pop_front(), timeout: Some(ms(500)) };
            if let Err(e) = self.gpu.device.poll(wait) {
                log::warn!("graphics card: {e}");
            }
        }
        self.count += 1;
        let took = begin.elapsed().as_secs_f32() * 1e3;
        let mut s = self.s.stats.lock();
        s.render_ms = if s.render_ms == 0.0 { took } else { s.render_ms * 0.95 + took * 0.05 };
        s.size = size;
        Picture { surface, time, part, exact, number: self.count }
    }

    fn tell(&self) {
        let cache = {
            let f = self.feed.frames.lock();
            (f.bytes(), f.limit)
        };
        let buffered = if self.now.playing {
            let f = self.feed.frames.lock();
            let ready = |t: &&Tick| t.wants.iter().all(|w| f.has_any(w.key));
            self.ticks.iter().take_while(ready).count() as i64 * self.step().abs()
        } else {
            0
        };
        let (open, next) = self.feed.times();
        let mut s = self.s.stats.lock();
        (s.open_ms, s.decode_ms, s.cache, s.decoders) = (open, next, cache, self.feed.lanes());
        (s.buffered, s.lowered) = ((buffered as f64 / self.now.fps.as_f64()) as f32, self.lowered);
    }
}

/// A texture of this size that nobody holds any more.
fn surface(all: &mut Vec<Arc<Surface>>, gpu: &Gpu, (w, h): (u32, u32)) -> Arc<Surface> {
    static ID: AtomicU64 = AtomicU64::new(1);
    all.retain(|s| (s.texture.width(), s.texture.height()) == (w, h));
    if let Some(s) = all.iter().find(|s| Arc::strong_count(s) == 1) {
        return s.clone();
    }
    let texture = output(gpu, w, h);
    let view = texture.create_view(&Default::default());
    all.push(Arc::new(Surface { id: ID.fetch_add(1, Relaxed), texture, view }));
    all[all.len() - 1].clone()
}
