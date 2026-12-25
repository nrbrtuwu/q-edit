//! Progress on q-edit's button in Windows' task bar, and a notification when something is done while
//! another program is in front.
use crate::window::Hwnd;
use std::cell::Cell;
use std::ffi::c_void;
use std::ptr::null_mut;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_TIP, NIIF_NONE, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging as wm;
use windows_sys::core::GUID;

/// What the button shows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Shown {
    #[default]
    Nothing,
    /// Percent.
    Working(u32),
    Paused(u32),
    Failed,
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoCreateInstance(
        class: *const GUID,
        outer: *mut c_void,
        context: u32,
        id: *const GUID,
        out: *mut *mut c_void,
    ) -> i32;
}

/// The part of ITaskbarList3 that is used; the order of its functions is fixed.
#[repr(C)]
struct Functions {
    unused: [*const c_void; 3],
    init: unsafe extern "system" fn(*mut c_void) -> i32,
    tabs: [*const c_void; 5],
    value: unsafe extern "system" fn(*mut c_void, *mut c_void, u64, u64) -> i32,
    state: unsafe extern "system" fn(*mut c_void, *mut c_void, i32) -> i32,
}

/// Windows' object for this, made once and kept until the program ends.
fn list() -> Option<*mut c_void> {
    const CLASS: GUID = GUID::from_u128(0x56fdf344_fd6d_11d0_958a_006097c9a090);
    const LIST3: GUID = GUID::from_u128(0xea1afb91_9e28_4b86_90e9_9e9f8a5eefaf);
    thread_local!(static ONE: Cell<Option<Option<usize>>> = const { Cell::new(None) });
    let made = ONE.get().unwrap_or_else(|| {
        let mut p = null_mut();
        // SAFETY: the ids belong to an object with the functions above; the window library has set up
        // COM on this thread
        let ok = unsafe {
            CoCreateInstance(&CLASS, null_mut(), 1, &LIST3, &mut p) >= 0
                && !p.is_null()
                && ((**(p as *mut *const Functions)).init)(p) >= 0
        };
        ok.then_some(p as usize)
    });
    ONE.set(Some(made));
    made.map(|p| p as *mut c_void)
}

/// Call it on the interface thread, when something has changed.
pub(crate) fn show(window: Hwnd, what: Shown) {
    let Some(p) = list() else { return };
    let (state, value) = match what {
        Shown::Nothing => (0, None),
        Shown::Working(v) => (2, Some(v)),
        Shown::Failed => (4, Some(100)),
        Shown::Paused(v) => (8, Some(v)),
    };
    // SAFETY: a living object of the type above and the program's own window
    unsafe {
        let f = &**(p as *mut *const Functions);
        (f.state)(p, window.raw(), state);
        if let Some(v) = value {
            (f.value)(p, window.raw(), v.max(1) as u64, 100);
        }
    }
}

fn put(to: &mut [u16], text: &str) {
    let most = to.len() - 1;
    for (a, b) in to[..most].iter_mut().zip(text.encode_utf16()) {
        *a = b;
    }
}

/// One of Windows' notifications. It goes away with the next one, or when the program ends.
pub(crate) fn notify(window: Hwnd, title: &str, text: &str) {
    // SAFETY: a structure of numbers and texts, filled in completely; the icon belongs to the window
    unsafe {
        let mut n: NOTIFYICONDATAW = std::mem::zeroed();
        n.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        n.hWnd = window.raw();
        n.uID = 1;
        Shell_NotifyIconW(NIM_DELETE, &n);
        n.uFlags = NIF_ICON | NIF_INFO | NIF_TIP;
        n.hIcon = wm::SendMessageW(window.raw(), wm::WM_GETICON, wm::ICON_SMALL as usize, 0) as _;
        n.dwInfoFlags = NIIF_NONE;
        put(&mut n.szTip, "q-edit");
        put(&mut n.szInfoTitle, title);
        put(&mut n.szInfo, text);
        Shell_NotifyIconW(NIM_ADD, &n);
    }
}

/// Takes the notification's icon away again.
pub(crate) fn forget(window: Hwnd) {
    // SAFETY: as above
    unsafe {
        let mut n: NOTIFYICONDATAW = std::mem::zeroed();
        n.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        n.hWnd = window.raw();
        n.uID = 1;
        Shell_NotifyIconW(NIM_DELETE, &n);
    }
}
