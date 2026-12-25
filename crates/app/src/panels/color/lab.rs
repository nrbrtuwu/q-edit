//! Small pictures drawn by the real renderer from still frames: for the looks, the clip strip, the comparison, the
//! scopes and the tiles of the effects library. One renderer and one thread that reads frames serve them all.
use crate::App;
use egui::{Context, Id, TextureId};
use parking_lot::Mutex;
use qedit_core::{Project, Time};
use qedit_media::{Frame, FrameSpec};
use qedit_render::{Gpu, Need, Renderer, Scene, Scope, Scopes, output};
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Height of the frames read for previews.
const HEIGHT: u32 = 360;
/// Frames and waiting requests that are kept.
const KEEP: usize = 48;

type Key = (std::path::PathBuf, i64);

#[derive(Default)]
struct Stills {
    done: HashMap<Key, Arc<Frame>>,
    order: VecDeque<Key>,
    /// Newest last, read first.
    queue: Vec<(Key, FrameSpec)>,
    failed: HashSet<Key>,
    running: bool,
    /// Counts the frames read.
    generation: u64,
}

struct Picture {
    texture: wgpu::Texture,
    id: TextureId,
    sig: u64,
}

/// The renderer and what it has drawn.
pub struct Lab {
    renderer: Renderer,
    scopes: Scopes,
    render: egui_wgpu::RenderState,
    stills: Arc<Mutex<Stills>>,
    pictures: HashMap<String, Picture>,
    /// Frame of the window in which the last tile was drawn: tiles come one after another.
    pub tile_frame: u64,
}

/// The one lab of the window; None without a graphics card (tests without one).
pub fn lab(app: &App) -> Option<Arc<Mutex<Lab>>> {
    let render = app.gpu.clone()?;
    let id = Id::unique("color lab");
    if let Some(l) = app.ctx.data(|d| d.get_temp::<Arc<Mutex<Lab>>>(id)) {
        return Some(l);
    }
    let gpu = Gpu::new(render.device.clone(), render.queue.clone());
    let lab = Arc::new(Mutex::new(Lab {
        renderer: Renderer::new(&gpu),
        scopes: Scopes::new(&gpu),
        render,
        stills: Default::default(),
        pictures: HashMap::new(),
        tile_frame: 0,
    }));
    app.ctx.data_mut(|d| d.insert_temp(id, lab.clone()));
    Some(lab)
}

/// A hash of anything, to tell whether a picture is still the right one.
pub fn sig(of: impl Hash) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    of.hash(&mut h);
    h.finish()
}

fn work(stills: Arc<Mutex<Stills>>, ctx: Context) {
    loop {
        let next = {
            let mut s = stills.lock();
            let next = s.queue.pop();
            s.running = next.is_some();
            next
        };
        let Some((key, spec)) = next else { return };
        let got = qedit_media::still(&spec);
        let mut s = stills.lock();
        match got {
            Ok(f) => {
                s.done.insert(key.clone(), Arc::new(f));
                s.order.push_back(key);
                if s.order.len() > KEEP
                    && let Some(old) = s.order.pop_front()
                {
                    s.done.remove(&old);
                }
            }
            Err(e) => {
                log::warn!("No still of {}: {e}", key.0.display());
                s.failed.insert(key);
            }
        }
        s.generation += 1;
        ctx.request_repaint();
    }
}

impl Lab {
    /// The frame for a need of a scene of `p`, or None while it is being read.
    pub fn frame(&self, ctx: &Context, p: &Project, need: &Need) -> Option<Arc<Frame>> {
        let media = p.media.iter().find(|m| m.id == need.media)?;
        let key = (media.path.clone(), need.source.0);
        let mut s = self.stills.lock();
        if let Some(f) = s.done.get(&key) {
            return Some(f.clone());
        }
        if s.failed.contains(&key) {
            return None;
        }
        let (w, h) = (media.info.width.max(2), media.info.height.max(2));
        let high = HEIGHT.min(h);
        let wide = ((w as u64 * high as u64 / h as u64) as u32).max(2);
        let spec = FrameSpec::of(media, true, need.source, p.seq().fps, (wide & !1, high & !1));
        s.queue.retain(|q| q.0 != key);
        s.queue.push((key, spec));
        if s.queue.len() > KEEP {
            s.queue.remove(0);
        }
        if !s.running {
            s.running = true;
            let (stills, ctx) = (self.stills.clone(), ctx.clone());
            std::thread::spawn(move || work(stills, ctx));
        }
        None
    }

    /// Counts the frames read so far: part of the signature of a picture that waits for one.
    pub fn generation(&self) -> u64 {
        self.stills.lock().generation
    }

    /// Makes the texture under `name` the right size and registered with egui; true if it is new or `sig` changed.
    fn slot(&mut self, name: &str, w: u32, h: u32, sig: u64) -> bool {
        let fits = |p: &Picture| (p.texture.width(), p.texture.height()) == (w, h);
        if let Some(p) = self.pictures.get_mut(name)
            && fits(p)
        {
            return std::mem::replace(&mut p.sig, sig) != sig;
        }
        let texture = output(self.renderer.gpu(), w, h);
        self.register(name, texture, sig);
        true
    }

    fn register(&mut self, name: &str, texture: wgpu::Texture, sig: u64) {
        let view = texture.create_view(&Default::default());
        let mut egui = self.render.renderer.write();
        let id = egui.register_native_texture(&self.render.device, &view, wgpu::FilterMode::Linear);
        if let Some(old) = self.pictures.insert(name.to_owned(), Picture { texture, id, sig }) {
            egui.free_texture(&old.id);
        }
    }

    /// The picture kept under `name`.
    pub fn get(&self, name: &str) -> Option<(TextureId, wgpu::Texture)> {
        self.pictures.get(name).map(|p| (p.id, p.texture.clone()))
    }

    /// Draws `scene` under `name`, unless it was drawn with the same `sig` before.
    pub fn draw(
        &mut self,
        name: &str,
        (w, h): (u32, u32),
        sig: u64,
        scene: &Scene,
        frames: &dyn Fn(&Lab, &Need) -> Option<Arc<Frame>>,
    ) -> TextureId {
        let had = self.pictures.get(name).is_some_and(|p| (p.texture.width(), p.texture.height()) == (w, h));
        if self.slot(name, w, h, sig) {
            let got: Vec<(Need, Option<Arc<Frame>>)> =
                scene.needs().iter().map(|n| (*n, frames(self, n))).collect();
            // the last picture stays until the frames for the new one are there; then the signature changes again
            if had && got.iter().any(|g| g.1.is_none()) && self.stills.lock().running {
                return self.pictures[name].id;
            }
            let find = |n: &Need| got.iter().find(|g| g.0.clip == n.clip).and_then(|g| g.1.clone());
            let view = self.pictures[name].texture.create_view(&Default::default());
            self.renderer.render_into(scene, &find, w, h, &view);
        }
        self.pictures[name].id
    }

    /// The picture under `name` if show() drew it with this `sig` and no frame has arrived since.
    pub fn fresh(&self, name: &str, sig: u64) -> Option<TextureId> {
        let sig = self::sig((sig, self.generation()));
        self.pictures.get(name).filter(|p| p.sig == sig).map(|p| p.id)
    }

    /// The scene of `p` at `t` from its still frames.
    pub fn show(&mut self, ctx: &Context, name: &str, p: &Project, t: Time, size: (u32, u32), sig: u64) -> TextureId {
        let scene = qedit_render::scene(p, p.active, t);
        let sig = self::sig((sig, self.generation()));
        self.draw(name, size, sig, &scene, &|lab, n| lab.frame(ctx, p, n))
    }

    /// Measures `picture` and draws a scope of it, w x h pixels.
    pub fn scope(&mut self, picture: &wgpu::Texture, what: Scope, w: u32, h: u32, scale: f32, sig: u64) -> TextureId {
        let name = format!("scope {what:?}");
        let old = self.pictures.get(&name);
        if let Some(p) = old
            && (p.texture.width(), p.texture.height(), p.sig) == (w, h, sig)
        {
            return p.id;
        }
        // the scope keeps its texture as long as the size stays
        let drawn = self.scopes.draw(picture, what, w, h, scale).clone();
        if let Some(p) = self.pictures.get_mut(&name)
            && p.texture == drawn
        {
            p.sig = sig;
            return p.id;
        }
        self.register(&name, drawn, sig);
        self.pictures[&name].id
    }

    /// The pixels of a picture, RGBA. Waits for the graphics card, so only for small ones on a click.
    pub fn pixels(&self, name: &str) -> Option<(Vec<u8>, [usize; 2])> {
        let t = &self.pictures.get(name)?.texture;
        let size = [t.width() as usize, t.height() as usize];
        Some((qedit_render::read_rgba(self.renderer.gpu(), t).ok()?, size))
    }
}
