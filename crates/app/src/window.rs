//! The window itself: starting it on the right graphics card, its place on the screen, what Windows wants to know.
use crate::App;
use crate::drag::Drag;
use crate::settings::{self, Backend, Memory, Place, Settings, StartWith};
use crate::theme::{self, Theme};
use eframe::egui_wgpu::{SurfaceConfig, WgpuConfiguration, WgpuSetup, WgpuSetupCreateNew};
use egui::{
    Color32, Context, DragAndDrop, Event, IconData, PointerButton, Pos2, RawInput, ViewportBuilder,
    ViewportCommand, pos2,
};
use std::ffi::c_void;
use std::num::NonZeroIsize;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use wgpu::rwh;
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Graphics::Dwm;
use windows_sys::Win32::UI::Shell::{SetCurrentProcessExplicitAppUserModelID, ShellExecuteW};
use windows_sys::Win32::UI::WindowsAndMessaging as wm;
use windows_sys::core::w;

pub const HOME_PAGE: &str = "https://github.com/nrbrtuwu/q-edit";

/// The window as Windows knows it.
#[derive(Clone, Copy, Debug)]
pub struct Hwnd(NonZeroIsize);

impl rwh::HasWindowHandle for Hwnd {
    fn window_handle(&self) -> Result<rwh::WindowHandle<'_>, rwh::HandleError> {
        let raw = rwh::RawWindowHandle::Win32(rwh::Win32WindowHandle::new(self.0));
        // SAFETY: the main window lives as long as the program
        Ok(unsafe { rwh::WindowHandle::borrow_raw(raw) })
    }
}

impl rwh::HasDisplayHandle for Hwnd {
    fn display_handle(&self) -> Result<rwh::DisplayHandle<'_>, rwh::HandleError> {
        Ok(rwh::DisplayHandle::windows())
    }
}

impl Hwnd {
    fn of(w: &impl rwh::HasWindowHandle) -> Option<Hwnd> {
        match w.window_handle().ok()?.as_raw() {
            rwh::RawWindowHandle::Win32(h) => Some(Hwnd(h.hwnd)),
            _ => None,
        }
    }
    pub(crate) fn raw(self) -> *mut c_void {
        self.0.get() as *mut c_void
    }
    /// The title bar gets the colour of the bar below it.
    pub(crate) fn color_title_bar(self, t: &Theme) {
        let rgb = |c: Color32| u32::from_le_bytes([c.r(), c.g(), c.b(), 0]);
        let dark = 1u32;
        for (what, value) in [
            (Dwm::DWMWA_USE_IMMERSIVE_DARK_MODE, dark),
            (Dwm::DWMWA_CAPTION_COLOR, rgb(t.window)),
            (Dwm::DWMWA_TEXT_COLOR, rgb(t.dim)),
            (Dwm::DWMWA_BORDER_COLOR, rgb(t.line)),
        ] {
            // SAFETY: a value of four bytes, as these attributes want it; older Windows just says no
            unsafe { Dwm::DwmSetWindowAttribute(self.raw(), what as u32, (&raw const value).cast(), 4) };
        }
    }
    /// Gives the window the icons of the exe (build.rs) in the very sizes Windows shows, so that they are sharp.
    fn set_icons(self, ppp: f32) {
        // SAFETY: plain calls for the program's own window and exe. The two icons are never freed, since nothing tells
        // when Windows stops using them; it takes a new screen to load others.
        unsafe {
            let exe = wm::GetWindowLongPtrW(self.raw(), wm::GWLP_HINSTANCE) as *mut c_void;
            for (kind, points) in [(wm::ICON_SMALL, 16.0), (wm::ICON_BIG, 32.0)] {
                let px = (points * ppp).round() as i32;
                let icon = wm::LoadImageW(
                    exe,
                    std::ptr::without_provenance(1),
                    wm::IMAGE_ICON,
                    px,
                    px,
                    wm::LR_DEFAULTCOLOR,
                );
                if !icon.is_null() {
                    wm::SendMessageW(self.raw(), wm::WM_SETICON, kind as usize, icon as isize);
                }
            }
        }
    }
    fn placement(self) -> Option<wm::WINDOWPLACEMENT> {
        // SAFETY: plain data, filled in by Windows
        unsafe {
            let mut p: wm::WINDOWPLACEMENT = std::mem::zeroed();
            p.length = size_of::<wm::WINDOWPLACEMENT>() as u32;
            (wm::GetWindowPlacement(self.raw(), &mut p) != 0).then_some(p)
        }
    }
    /// Where the window is; its normal place also while it is maximised.
    fn place(self) -> Option<Place> {
        let p = self.placement()?;
        let r = p.rcNormalPosition;
        let maximized = p.showCmd == wm::SW_SHOWMAXIMIZED as u32;
        Some(Place { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top, maximized })
    }
    /// Puts the still hidden window where it was. Windows brings it back into view if that screen is gone.
    fn set_place(self, to: Place) {
        if let Some(mut p) = self.placement() {
            let r = &mut p.rcNormalPosition;
            (r.left, r.top, r.right, r.bottom) = (to.x, to.y, to.x + to.w, to.y + to.h);
            p.showCmd = wm::SW_HIDE as u32;
            // SAFETY: as Windows gave it, with another rectangle
            unsafe { wm::SetWindowPlacement(self.raw(), &p) };
        }
    }
    /// The mouse within the window, in points; also while something from another program is dragged over it.
    fn mouse(self, ctx: &Context) -> Option<Pos2> {
        // SAFETY: plain data, filled in by Windows
        let (mouse, inner) = unsafe {
            let (mut mouse, mut info): (POINT, wm::WINDOWINFO) = std::mem::zeroed();
            info.cbSize = size_of::<wm::WINDOWINFO>() as u32;
            let ok = wm::GetCursorPos(&mut mouse) != 0 && wm::GetWindowInfo(self.raw(), &mut info) != 0;
            (ok.then_some(mouse)?, info.rcClient)
        };
        let ppp = ctx.pixels_per_point();
        Some(pos2((mouse.x - inner.left) as f32 / ppp, (mouse.y - inner.top) as f32 / ppp))
    }
}

struct Window {
    app: App,
    title: String,
    /// Files from Explorer are over the window.
    files: bool,
    /// Pixels per point of the screen the icons were made for.
    icons: f32,
}

/// The window showed something: from then on another backend is no help.
static SHOWN: AtomicBool = AtomicBool::new(false);

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let ppp = ui.ctx().native_pixels_per_point().unwrap_or(1.0);
        if let Some(h) = self.app.hwnd.filter(|_| self.icons != ppp) {
            h.set_icons(ppp);
            self.icons = ppp;
        }
        let ctx = ui.ctx().clone();
        SHOWN.store(true, Relaxed);
        if ctx.input(|i| i.viewport().close_requested())
            && !self.app.quitting
            && (self.app.asks_before_leaving()
                || self.app.settings.general.confirm_quit_jobs && !self.app.jobs.list().is_empty())
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            if !self.app.dialogs.any() {
                self.app.run("quit");
            }
        }
        self.app.frame(ui);
        let star = if self.app.ed.dirty() { "*" } else { "" };
        let title = match self.app.start {
            Some(_) => "q-edit".to_owned(),
            None => format!("{}{star} - q-edit", self.app.name()),
        };
        if title != self.title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.title = title;
        }
        if ctx.input(|i| i.pointer.any_released() || i.viewport().focused == Some(false)) {
            self.app.memory.window = self.app.hwnd.and_then(Hwnd::place).or(self.app.memory.window);
        }
    }
    /// Files dragged in from Explorer come without a position, and the mouse is silent meanwhile. Here they become an
    /// ordinary drag, so that panels needn't know the difference.
    fn raw_input_hook(&mut self, ctx: &Context, raw: &mut RawInput) {
        let dropped: Vec<PathBuf> = raw.dropped_files.drain(..).map(|f| f.path().to_owned()).collect();
        let over: Vec<PathBuf> = raw.hovered_files.iter().filter_map(|f| f.path.clone()).collect();
        if dropped.is_empty() && raw.hovered_files.is_empty() {
            if std::mem::take(&mut self.files) {
                DragAndDrop::clear_payload(ctx);
            }
            return;
        }
        let done = !dropped.is_empty();
        if !self.files || done {
            DragAndDrop::set_payload(ctx, Drag::Files(if done { dropped } else { over }));
        }
        self.files = !done;
        if let Some(pos) = self.app.hwnd.and_then(|h| h.mouse(ctx)) {
            raw.events.push(Event::PointerMoved(pos));
            if done {
                let modifiers = ctx.input(|i| i.modifiers);
                raw.events.push(Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers,
                });
            }
        }
        ctx.request_repaint();
    }
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        theme::of(&self.app.ctx).window.to_normalized_gamma_f32()
    }
    fn on_exit(&mut self) {
        self.app.jobs.cancel_all();
        self.app.playback.engine = None; // silent at once, and no decoder stays
        self.app.memory.window = self.app.hwnd.and_then(Hwnd::place).or(self.app.memory.window);
        self.app.save_all();
    }
}

fn backends(wanted: Backend) -> Vec<wgpu::Backends> {
    use wgpu::Backends as B;
    let env = std::env::var("QEDIT_BACKEND").unwrap_or_default().to_lowercase();
    let first = match (env.as_str(), wanted) {
        ("vulkan", _) => B::VULKAN,
        ("dx12", _) => B::DX12,
        ("gl", _) => B::GL,
        (_, Backend::Dx12) => B::DX12,
        (_, Backend::Gl) => B::GL,
        _ => B::VULKAN,
    };
    let mut all = vec![first];
    all.extend([B::VULKAN, B::DX12, B::GL].into_iter().filter(|b| *b != first));
    all
}

/// The card people chose, else the fastest that can show the window.
fn pick_card(
    cards: &[wgpu::Adapter],
    surface: Option<&wgpu::Surface<'_>>,
    name: &str,
) -> Result<wgpu::Adapter, String> {
    log::debug!("{} graphics cards found", cards.len());
    let speed = |a: &wgpu::Adapter| match a.get_info().device_type {
        wgpu::DeviceType::DiscreteGpu => 0,
        wgpu::DeviceType::IntegratedGpu => 1,
        wgpu::DeviceType::VirtualGpu => 2,
        wgpu::DeviceType::Other => 3,
        wgpu::DeviceType::Cpu => 4,
    };
    let usable = cards.iter().filter(|a| surface.is_none_or(|s| a.is_surface_supported(s)));
    let best = usable.min_by_key(|a| (a.get_info().name != name, speed(a)));
    best.cloned().ok_or_else(|| "no graphics card that can show the window".into())
}

/// The window's device is also the one that renders the picture, so it gets everything useful the card can do.
pub(crate) fn device(card: &wgpu::Adapter) -> wgpu::DeviceDescriptor<'static> {
    log::debug!("opening {}", card.get_info().name);
    use wgpu::Features as F;
    let useful = F::TEXTURE_FORMAT_16BIT_NORM
        | F::TEXTURE_FORMAT_NV12
        | F::TEXTURE_FORMAT_P010
        | F::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES
        | F::FLOAT32_FILTERABLE
        | F::TIMESTAMP_QUERY
        | F::SUBGROUP
        | F::SHADER_F16;
    wgpu::DeviceDescriptor {
        label: Some("q-edit"),
        required_features: card.features() & useful,
        required_limits: card.limits(),
        ..Default::default()
    }
}

fn open(backend: wgpu::Backends, settings: Settings, memory: Memory, files: Vec<PathBuf>) -> eframe::Result {
    let viewport = ViewportBuilder::default()
        .with_title("q-edit")
        .with_app_id("q-edit")
        .with_inner_size([1600.0, 950.0])
        .with_min_inner_size([1024.0, 640.0])
        // Hwnd::set_icons does it better
        .with_icon(IconData::default());
    let mut setup = WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backends = backend;
    let card = settings.playback.card.clone();
    setup.native_adapter_selector = Some(Arc::new(move |cards, surface| pick_card(cards, surface, &card)));
    setup.device_descriptor = Arc::new(device);
    let options = eframe::NativeOptions {
        viewport,
        persist_window: false,
        system_font_fallback: false,
        wgpu_options: WgpuConfiguration {
            // AMD's driver 26.12 keeps a thread of its own busy while a window that shows nothing new is visible. That is so
            // for every program with a swap chain, on Vulkan and Direct3D 12, whatever is set here.
            surface: SurfaceConfig::LOW_LATENCY,
            wgpu_setup: WgpuSetup::CreateNew(setup),
            ..Default::default()
        },
        ..Default::default()
    };
    let start = move |cc: &eframe::CreationContext<'_>| {
        log::debug!("the window is there");
        theme::apply(&cc.egui_ctx, &settings.look);
        let mut app = App::new(&cc.egui_ctx, settings, memory, true);
        app.gpu = cc.wgpu_render_state.clone();
        if let Some(g) = &app.gpu {
            let info = g.adapter.get_info();
            log::info!("{} ({:?}, {} {})", info.name, info.backend, info.driver, info.driver_info);
            app.status.card = info.name;
            app.status.backend = match info.backend {
                wgpu::Backend::Dx12 => "Direct3D 12".into(),
                wgpu::Backend::Gl => "OpenGL".into(),
                b => format!("{b:?}"),
            };
        }
        if let Some(window) = cc.winit_window() {
            app.hwnd = Hwnd::of(window);
            if let (Some(h), Some(place)) = (app.hwnd, app.memory.window) {
                h.set_place(place);
                if place.maximized {
                    window.set_maximized(true);
                }
            }
            if let Some(h) = app.hwnd {
                h.color_title_bar(&theme::of(&cc.egui_ctx));
            }
        }
        if !files.is_empty() {
            app.open_files(files);
        } else {
            match app.settings.general.start {
                StartWith::Screen => {}
                StartWith::Last => {
                    if let Some(r) = app.memory.recent.first().cloned() {
                        app.open_project(&r.path);
                    }
                }
                StartWith::Empty => {
                    if let Some(s) = app.start.take() {
                        app.set_project(s.form.project(), None);
                    }
                }
            }
        }
        log::debug!("ready");
        Ok(Box::new(Window { app, title: String::new(), files: false, icons: 0.0 }) as Box<dyn eframe::App>)
    };
    eframe::run_native("q-edit", options, Box::new(start))
}

/// Keeps the overlays and recorders of other programs out of q-edit. They sit between it and the driver, where they have
/// caused crashes, and one was seen to delay every start by five seconds. What belongs to the drivers stays, and who sets
/// these variables gets what they say.
pub(crate) fn without_foreign_layers() {
    let drivers = "VK_LAYER_AMD_*,VK_LAYER_NV_*,VK_LAYER_INTEL_*";
    for (name, value) in [("VK_LOADER_LAYERS_DISABLE", "~implicit~"), ("VK_LOADER_LAYERS_ALLOW", drivers)] {
        if std::env::var_os(name).is_none() {
            // SAFETY: always safe on Windows
            unsafe { std::env::set_var(name, value) };
        }
    }
}

/// Starts q-edit with the files given on the command line; returns when the window is closed.
pub fn run() -> ExitCode {
    crate::logfile::start();
    let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    if args.first().is_some_and(|a| a == "render") {
        crate::cli::use_console();
        return crate::cli::render(&args[1..]).into();
    }
    if let Some(text) = args.first().and_then(|a| crate::cli::about(a)) {
        crate::cli::use_console();
        println!("{text}");
        return ExitCode::SUCCESS;
    }
    without_foreign_layers();
    // SAFETY: a constant text; it groups the window with its shortcut in the task bar
    unsafe { SetCurrentProcessExplicitAppUserModelID(w!("q-edit")) };
    let files: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).filter(|f| f.exists()).collect();
    let (settings, memory) = settings::load();
    for backend in backends(settings.playback.backend) {
        match open(backend, settings.clone(), memory.clone(), files.clone()) {
            Ok(()) => return ExitCode::SUCCESS,
            Err(e) => log::error!("{backend:?}: {e}"),
        }
        if SHOWN.load(Relaxed) {
            break;
        }
    }
    let text = w!(
        "q-edit couldn't start on this graphics card. An update of its driver usually helps.\n\nThe log in %APPDATA%\\q-edit\\logs has the details."
    );
    // SAFETY: constant texts
    unsafe { wm::MessageBoxW(std::ptr::null_mut(), text, w!("q-edit"), wm::MB_ICONERROR) };
    ExitCode::FAILURE
}

fn shell(verb: &str, file: &str, args: &str) {
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (verb, file, args) = (wide(verb), wide(file), wide(args));
    let none = std::ptr::null();
    // SAFETY: texts that end with 0 and live until the call returns
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            args.as_ptr(),
            none,
            wm::SW_SHOWNORMAL,
        )
    };
}

/// Opens a web page in the browser.
pub fn open_link(url: &str) {
    shell("open", url, "");
}
/// Opens a file with the program for it, like a double-click in Explorer.
pub fn open_file(f: &Path) {
    shell("open", &f.to_string_lossy(), "");
}
/// Opens a folder in Explorer.
pub fn open_folder(dir: &Path) {
    shell("open", &dir.to_string_lossy(), "");
}
/// Opens the folder of a file in Explorer, with the file selected.
pub fn show_in_folder(f: &Path) {
    shell("open", "explorer.exe", &format!("/select,\"{}\"", f.display()));
}
pub(crate) fn log_folder() -> PathBuf {
    crate::logfile::folder()
}
