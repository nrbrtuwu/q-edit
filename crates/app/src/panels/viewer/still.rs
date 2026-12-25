//! Pictures of single moments, made in a thread from single decoded frames: what the viewers show while nothing plays,
//! for the untouched side of a comparison, while cropping, and for saving a frame.
use eframe::egui_wgpu::RenderState;
use egui::{Context, Id, TextureId};
use parking_lot::{Condvar, Mutex};
use qedit_core::{Fps, Media, MediaKind, Project, Rect as Part, SeqId, Time};
use qedit_media::{Frame, FrameSpec, still};
use qedit_render::{Gpu, Need, Renderer, output, scene};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

/// What is to be seen.
#[derive(Clone)]
pub struct Ask {
    pub project: Arc<Project>,
    pub seq: SeqId,
    pub t: Time,
    /// The part of the frame, in its pixels.
    pub part: Part,
    /// How large that part is drawn, in pixels of the screen.
    pub size: (u32, u32),
    /// A frame that is already decoded; it stands for all the scene needs.
    pub frame: Option<Arc<Frame>>,
}

impl Ask {
    fn same(&self, o: &Ask) -> bool {
        let frame = |a: &Ask| a.frame.as_ref().map(|f| f.id);
        Arc::ptr_eq(&self.project, &o.project)
            && (self.seq, self.t, self.part, self.size, frame(self)) == (o.seq, o.t, o.part, o.size, frame(o))
    }
}

/// A finished picture.
pub struct Shot {
    pub part: Part,
    pub size: (u32, u32),
    pub seq: SeqId,
    pub texture: wgpu::Texture,
    view: wgpu::TextureView,
}

#[derive(Default)]
struct Shared {
    /// The newest wish, and whether to stop.
    ask: Mutex<(Option<Ask>, bool)>,
    wake: Condvar,
    /// The newest picture, and whether everything asked for so far is done.
    shot: Mutex<(Option<Arc<Shot>>, bool)>,
}

/// One place where such pictures are shown. Its thread starts with the first wish; only the newest one counts.
#[derive(Default)]
pub struct Stills {
    shared: Option<Arc<Shared>>,
    asked: Option<(Ask, Instant)>,
    shown: Option<Arc<Shot>>,
    texture: Option<(TextureId, bool)>,
}

impl Stills {
    /// Says what to show from now on; costs nothing when that hasn't changed.
    pub fn ask(&mut self, gpu: &RenderState, ctx: &Context, ask: Ask) {
        if self.asked.as_ref().is_some_and(|a| a.0.same(&ask)) {
            return;
        }
        let shared = self.shared.get_or_insert_with(|| {
            let shared = Arc::new(Shared::default());
            let (s, g, c) = (shared.clone(), card(ctx, gpu), ctx.clone());
            std::thread::Builder::new().name("stills".into()).spawn(move || work(&s, &g, &c)).expect("a thread");
            shared
        });
        self.asked = Some((ask.clone(), Instant::now()));
        shared.shot.lock().1 = false;
        shared.ask.lock().0 = Some(ask);
        shared.wake.notify_one();
    }
    /// The newest picture as a texture. `sharp`: pixels stay squares when it is drawn larger.
    pub fn texture(&mut self, gpu: &RenderState, sharp: bool) -> Option<(TextureId, Arc<Shot>)> {
        let new = self.shared.as_ref()?.shot.lock().0.clone()?;
        let old = self.shown.as_ref().is_some_and(|s| Arc::ptr_eq(s, &new));
        let filter = if sharp { wgpu::FilterMode::Nearest } else { wgpu::FilterMode::Linear };
        let id = match self.texture {
            Some((id, s)) if old && s == sharp => id,
            Some((id, _)) => {
                let mut r = gpu.renderer.write();
                r.update_egui_texture_from_wgpu_texture(&gpu.device, &new.view, filter, id);
                id
            }
            None => gpu.renderer.write().register_native_texture(&gpu.device, &new.view, filter),
        };
        self.texture = Some((id, sharp));
        self.shown = Some(new.clone());
        Some((id, new))
    }
    /// Seconds it has been working on the wish; None = all done.
    pub fn waiting(&self) -> Option<f32> {
        let s = self.shared.as_ref()?;
        let done = s.shot.lock().1;
        self.asked.as_ref().filter(|_| !done).map(|a| a.1.elapsed().as_secs_f32())
    }
}

impl Drop for Stills {
    fn drop(&mut self) {
        if let Some(s) = &self.shared {
            s.ask.lock().1 = true;
            s.wake.notify_one();
        }
    }
}

/// The graphics card with its compiled shaders, one for the whole window.
pub fn card(ctx: &Context, gpu: &RenderState) -> Gpu {
    let id = Id::unique("render card");
    if let Some(g) = ctx.data(|d| d.get_temp::<Gpu>(id)) {
        return g;
    }
    let g = Gpu::new(gpu.device.clone(), gpu.queue.clone());
    ctx.data_mut(|d| d.insert_temp(id, g.clone()));
    g
}

/// File, time and size of a frame.
type Key = (PathBuf, Time, (u32, u32));

/// Decoded frames, shared by all viewers.
#[derive(Default)]
struct Kept {
    frames: HashMap<Key, (Arc<Frame>, u64)>,
    broken: HashSet<PathBuf>,
    clock: u64,
}

static KEPT: Mutex<Option<Kept>> = Mutex::new(None);
const MOST: usize = 384 << 20;

fn kept<R>(f: impl FnOnce(&mut Kept) -> R) -> R {
    f(KEPT.lock().get_or_insert_default())
}

impl Kept {
    /// The frame at this size, else at the nearest larger one, else at any.
    fn get(&mut self, k: &Key) -> Option<Arc<Frame>> {
        self.clock += 1;
        let found = self.frames.contains_key(k).then(|| k.clone()).or_else(|| {
            let same = self.frames.keys().filter(|x| x.1 == k.1 && x.0 == k.0);
            same.min_by_key(|x| if x.2.0 >= k.2.0 { x.2.0 } else { u32::MAX - x.2.0 }).cloned()
        })?;
        let e = self.frames.get_mut(&found)?;
        e.1 = self.clock;
        Some(e.0.clone())
    }
    fn put(&mut self, k: Key, f: Frame) {
        self.clock += 1;
        self.frames.insert(k, (Arc::new(f), self.clock));
        let mut bytes: usize = self.frames.values().map(|f| f.0.data.len()).sum();
        while bytes > MOST && self.frames.len() > 1 {
            let Some(old) = self.frames.iter().min_by_key(|f| f.1.1).map(|f| f.0.clone()) else { break };
            bytes -= self.frames.remove(&old).map_or(0, |f| f.0.data.len());
        }
    }
}

/// The key of a need, with the file halved in size as often as it still has enough pixels for what is shown.
fn key(m: &Media, n: &Need, k: f64) -> Key {
    let (w, h) = (m.info.width.max(2) as f64, m.info.height.max(2) as f64);
    let part = (n.size.0.abs() * k / w).max(n.size.1.abs() * k / h) * 0.97;
    let half = [0.125, 0.25, 0.5].into_iter().find(|s| *s >= part).unwrap_or(1.0);
    // cards take no more than this
    let half = half.min(8192.0 / w.max(h));
    let even = |v: f64| ((v * half / 2.0).round() as u32).max(1) * 2;
    let size = if half == 1.0 { (m.info.width.max(1), m.info.height.max(1)) } else { (even(w), even(h)) };
    let t = if m.kind == MediaKind::Image { Time::ZERO } else { n.source };
    (m.path.clone(), t, size)
}

fn decode(m: &Media, k: &Key) {
    let fps = m.info.fps.unwrap_or(Fps::new(30, 1));
    match still(&FrameSpec::of(m, false, k.1, fps, k.2)) {
        Ok(f) => kept(|x| x.put(k.clone(), f)),
        Err(e) => {
            log::warn!("no picture from {}: {e:#}", m.path.display());
            kept(|x| x.broken.insert(k.0.clone()));
        }
    }
}

/// Everything a wish needs, decoded if it isn't there yet. `stop` is asked between two files.
fn fetch(a: &Ask, missing: &[(Media, Key)], stop: impl Fn() -> bool) {
    for some in missing.chunks(3) {
        std::thread::scope(|s| {
            for (m, k) in some {
                s.spawn(move || decode(m, k));
            }
        });
        if stop() {
            return;
        }
    }
    let _ = a;
}

fn needs(a: &Ask, scene: &qedit_render::Scene) -> Vec<(Media, Key)> {
    let k = a.size.0 as f64 / a.part.w.max(1.0);
    let mut all: Vec<(Media, Key)> = vec![];
    for n in scene.needs() {
        if let Some(m) = a.project.media(n.media) {
            let key = key(m, n, k);
            if !all.iter().any(|x| x.1 == key) {
                all.push((m.clone(), key));
            }
        }
    }
    all
}

fn work(shared: &Shared, gpu: &Gpu, ctx: &Context) {
    let mut renderer = Renderer::new(gpu);
    let mut pool: Vec<Arc<Shot>> = vec![];
    loop {
        let a = {
            let mut g = shared.ask.lock();
            loop {
                if g.1 {
                    return;
                }
                match g.0.take() {
                    Some(a) => break a,
                    None => shared.wake.wait(&mut g),
                }
            }
        };
        let newer = || {
            let g = shared.ask.lock();
            g.0.is_some() || g.1
        };
        let mut s = scene(&a.project, a.seq, a.t);
        s.view = a.part;
        let wanted = if a.frame.is_some() { vec![] } else { needs(&a, &s) };
        let (mut missing, mut nothing) = (vec![], false);
        for w in &wanted {
            let (there, any, broken) = kept(|k| {
                (k.frames.contains_key(&w.1), k.get(&w.1).is_some(), k.broken.contains(&w.1.0))
            });
            if !there && !broken {
                missing.push(w.clone());
                nothing |= !any;
            }
        }
        let k = a.size.0 as f64 / a.part.w.max(1.0);
        let find = |n: &Need| {
            if let Some(f) = &a.frame {
                return Some(f.clone());
            }
            let m = a.project.media(n.media)?;
            kept(|x| x.get(&key(m, n, k)))
        };
        let mut draw = |done: bool| {
            let i = pool.iter().position(|p| Arc::strong_count(p) == 1 && p.size == a.size).unwrap_or_else(|| {
                pool.retain(|p| Arc::strong_count(p) > 1);
                let texture = output(gpu, a.size.0, a.size.1);
                let view = texture.create_view(&Default::default());
                pool.push(Arc::new(Shot { part: a.part, size: a.size, seq: a.seq, texture, view }));
                pool.len() - 1
            });
            if let Some(p) = Arc::get_mut(&mut pool[i]) {
                (p.part, p.seq) = (a.part, a.seq);
                renderer.render_into(&s, &find, a.size.0, a.size.1, &p.view);
                *shared.shot.lock() = (Some(pool[i].clone()), done);
                ctx.request_repaint();
            }
        };
        // rather the last picture a moment longer than one with holes in it
        if missing.is_empty() || !nothing {
            draw(missing.is_empty() && !newer());
        }
        if !missing.is_empty() {
            fetch(&a, &missing, newer);
            draw(!newer());
        }
    }
}

/// The whole frame at a moment in full quality, as RGBA: for saving it. Takes a while, so call it in a thread.
pub fn full_frame(gpu: &Gpu, project: &Arc<Project>, seq: SeqId, t: Time) -> anyhow::Result<image::RgbaImage> {
    let q = project.sequence(seq).ok_or_else(|| anyhow::anyhow!("the timeline is gone"))?;
    let all = Part { x: 0.0, y: 0.0, w: q.width as f64, h: q.height as f64 };
    let part = q.crop.unwrap_or(all);
    let size = q.out_size.unwrap_or((part.w.round().max(1.0) as u32, part.h.round().max(1.0) as u32));
    let a = Ask { project: project.clone(), seq, t, part, size, frame: None };
    let mut s = scene(project, seq, t);
    s.view = part;
    fetch(&a, &needs(&a, &s), || false);
    let k = size.0 as f64 / part.w.max(1.0);
    let find = |n: &Need| kept(|x| x.get(&key(project.media(n.media)?, n, k)));
    let mut r = Renderer::new(gpu);
    let data = qedit_render::read_rgba(gpu, r.render(&s, &find, size.0, size.1))?;
    image::RgbaImage::from_raw(size.0, size.1, data).ok_or_else(|| anyhow::anyhow!("the picture is broken"))
}
