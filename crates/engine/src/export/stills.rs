//! Single pictures of a timeline, exactly as an export would show them.
use super::control::Picture;
use super::frames;
use super::options::Frame;
use anyhow::{Context, Result, bail};
use parking_lot::{Condvar, Mutex};
use qedit_core::{Project, SeqId, Time};
use qedit_render::{Gpu, Renderer, read_rgba, scene};
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::thread;

/// The graphics card for everything that happens without a window, so that exports and playing don't
/// wait for each other.
pub(super) fn gpu() -> Result<Gpu> {
    static ONE: OnceLock<Gpu> = OnceLock::new();
    if let Some(g) = ONE.get() {
        return Ok(g.clone());
    }
    let made = Gpu::headless(None)?;
    Ok(ONE.get_or_init(|| made).clone())
}

/// The part `frame.view` of a sequence at t, in the size the frame says.
pub fn still(
    project: &Project,
    sequence: SeqId,
    t: Time,
    frame: &Frame,
    transparent: bool,
) -> Result<Picture> {
    draw(&mut Renderer::new(&gpu()?), project, sequence, t, frame, transparent)
}

fn draw(
    r: &mut Renderer,
    project: &Project,
    sequence: SeqId,
    t: Time,
    frame: &Frame,
    transparent: bool,
) -> Result<Picture> {
    let mut s = scene(project, sequence, t);
    s.view = frame.view;
    if transparent {
        s.background = None;
    }
    let (width, height) = (frame.width, frame.height);
    let all = frames::stills(project, &s, (width, height))?;
    let gpu = r.gpu().clone();
    let mut rgba = read_rgba(&gpu, r.render(&s, &|n| frames::find(&all, n), width, height))?;
    if transparent {
        for p in rgba.as_chunks_mut::<4>().0 {
            if (1..255).contains(&p[3]) {
                let a = p[3] as u32;
                for v in &mut p[..3] {
                    *v = ((*v as u32 * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
    }
    Ok(Picture { width, height, rgba })
}

/// Writes a picture as PNG or JPEG, depending on the name.
pub fn save_picture(p: Picture, path: &Path) -> Result<()> {
    let ext = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    let (w, h) = (p.width, p.height);
    let mut data = std::io::Cursor::new(vec![]);
    let image = image::RgbaImage::from_raw(w, h, p.rgba).context("empty picture")?;
    match ext.as_str() {
        "png" => image.write_to(&mut data, image::ImageFormat::Png)?,
        "jpg" | "jpeg" => {
            let rgb = image::DynamicImage::ImageRgba8(image).to_rgb8();
            rgb.write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(&mut data, 94))?;
        }
        _ => bail!("Pictures are saved as .png or .jpg."),
    }
    qedit_core::paths::write_file(path, data.get_ref())
        .with_context(|| format!("{} can't be written.", path.display()))
}

/// What [`Stills`] is asked for.
#[derive(Clone)]
pub struct Ask {
    /// Told back with the picture; a new question with the same number replaces one that waits.
    pub id: u64,
    pub project: Arc<Project>,
    pub sequence: SeqId,
    pub t: Time,
    pub frame: Frame,
}

/// Makes pictures in the background, for looking through a timeline. Questions that were overtaken
/// by a newer one with the same number are left out.
pub struct Stills(Arc<Desk>);

struct Desk {
    asked: Mutex<(Vec<Ask>, bool)>,
    more: Condvar,
    made: Mutex<Vec<(u64, Time, Result<Picture>)>>,
    tell: Box<dyn Fn() + Send + Sync>,
}

impl Stills {
    /// `tell` is called from the thread whenever a picture is ready.
    pub fn new(tell: impl Fn() + Send + Sync + 'static) -> Stills {
        let desk = Arc::new(Desk {
            asked: Mutex::default(),
            more: Condvar::new(),
            made: Mutex::default(),
            tell: Box::new(tell),
        });
        let d = desk.clone();
        let run = thread::Builder::new().name("stills".into()).spawn(move || d.work());
        if let Err(e) = run {
            log::error!("stills: {e}");
        }
        Stills(desk)
    }
    pub fn ask(&self, ask: Ask) {
        let mut a = self.0.asked.lock();
        a.0.retain(|x| x.id != ask.id);
        a.0.push(ask);
        self.0.more.notify_all();
    }
    /// The pictures made since the last call: (id, time, picture).
    pub fn take(&self) -> Vec<(u64, Time, Result<Picture>)> {
        std::mem::take(&mut self.0.made.lock())
    }
}

impl Drop for Stills {
    fn drop(&mut self) {
        self.0.asked.lock().1 = true;
        self.0.more.notify_all();
    }
}

impl Desk {
    fn work(&self) {
        let mut renderer: Option<Renderer> = None;
        loop {
            let ask = {
                let mut a = self.asked.lock();
                while a.0.is_empty() && !a.1 {
                    self.more.wait(&mut a);
                }
                if a.1 {
                    return;
                }
                a.0.remove(0)
            };
            let made = (|| {
                let r = match &mut renderer {
                    Some(r) => r,
                    none => none.insert(Renderer::new(&gpu()?)),
                };
                draw(r, &ask.project, ask.sequence, ask.t, &ask.frame, false)
            })();
            self.made.lock().push((ask.id, ask.t, made));
            (self.tell)();
        }
    }
}
