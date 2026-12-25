//! Keeps the title bars in the colour of the program, where winit 0.30.13 and egui 0.38.1 get them wrong:
//!
//! - After every WM_SETTINGCHANGE they look like the system: winit's `Window::set_theme` does not remember the choice.
//! - Windows opened later show before egui sends the choice, and Windows may then keep them half dark.
//!
//! This module can go when `set_theme` of winit for Windows writes `preferred_theme`, and egui applies the theme before
//! it shows a window (<https://github.com/emilk/egui/pull/8883> for the first one).
use eframe::egui::{Context, ThemePreference};
use std::cell::RefCell;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CWPRETSTRUCT, CallNextHookEx, GetClassNameW, HHOOK, SetWindowsHookExW, UnhookWindowsHookEx, WH_CALLWNDPROCRET,
    WM_SETTINGCHANGE, WM_SHOWWINDOW,
};
use windows_sys::core::BOOL;

thread_local! {
    static PROGRAM: RefCell<Option<Context>> = const { RefCell::new(None) };
}

/// Works for all windows of this thread, also for later ones, until it is dropped.
pub struct Keeper(HHOOK);

impl Keeper {
    pub fn new(ctx: &Context) -> Self {
        PROGRAM.set(Some(ctx.clone()));
        // SAFETY: `after_message` has the signature of this hook, and hears only of this thread
        Self(unsafe {
            SetWindowsHookExW(WH_CALLWNDPROCRET, Some(after_message), std::ptr::null_mut(), GetCurrentThreadId())
        })
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        // SAFETY: the handle comes from `new`; Windows refuses the empty one of a failed call
        unsafe { UnhookWindowsHookEx(self.0) };
        PROGRAM.take();
    }
}

/// Windows calls this after a window has handled a message that was sent. That is before the window shows, and after
/// winit gave it the colour of the system, so that one is never seen.
///
/// It also comes in the middle of a frame, when the program opens a window there. `colour` may read the context then:
/// egui locks it only inside `ctx.input(|input| …)` and the like, where nobody opens a window.
unsafe extern "system" fn after_message(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        // SAFETY: this is what `lparam` points to for WH_CALLWNDPROCRET, as long as the call lasts
        let sent = unsafe { &*(lparam as *const CWPRETSTRUCT) };
        if matches!(sent.message, WM_SETTINGCHANGE | WM_SHOWWINDOW) && is_from_winit(sent.hwnd) {
            colour(sent.hwnd);
        }
    }
    // SAFETY: handed on as it came
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

/// Dialogs of Windows run in this thread too and have colours of their own.
fn is_from_winit(window: HWND) -> bool {
    let mut name = [0; 16];
    // SAFETY: Windows writes at most as many characters as `name` has
    let length = unsafe { GetClassNameW(window, name.as_mut_ptr(), name.len() as i32) };
    name[..length as usize].iter().copied().eq("Window Class".encode_utf16())
}

fn colour(window: HWND) {
    let choice = PROGRAM.with_borrow(|ctx| ctx.as_ref().map(|ctx| ctx.options(|o| o.theme_preference)));
    let dark: BOOL = match choice {
        Some(ThemePreference::Dark) => 1,
        Some(ThemePreference::Light) => 0,
        // winit follows the system by itself
        Some(ThemePreference::System) | None => return,
    };
    // SAFETY: this attribute is a BOOL, which Windows only reads during the call
    unsafe {
        DwmSetWindowAttribute(
            window,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&raw const dark).cast(),
            size_of::<BOOL>() as u32,
        )
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Graphics::Dwm::DwmGetWindowAttribute;
    use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;
    use winit::platform::windows::{EventLoopBuilderExtWindows, WindowAttributesExtWindows};
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use winit::window::{Theme, Window};

    fn handle_of(window: &Window) -> HWND {
        match window.window_handle().unwrap().as_raw() {
            RawWindowHandle::Win32(handle) => handle.hwnd.get() as HWND,
            other => panic!("{other:?}"),
        }
    }

    fn is_dark(window: HWND) -> bool {
        let mut dark: BOOL = 0;
        // SAFETY: this attribute is a BOOL, and `dark` has room for it
        let result =
            unsafe { DwmGetWindowAttribute(window, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, (&raw mut dark).cast(), 4) };
        assert_eq!(result, 0);
        dark != 0
    }

    fn send(window: HWND, message: u32) {
        // SAFETY: both messages allow empty parameters, and the window belongs to this thread
        unsafe { SendMessageW(window, message, 0, 0) };
    }

    /// Windows of winit that never show. Not two tests: winit allows only one event loop.
    #[test]
    #[expect(deprecated, reason = "a window without running the event loop")]
    fn title_bars_keep_the_choice() {
        let events = winit::event_loop::EventLoop::builder().with_any_thread(true).build().unwrap();
        let hidden = Window::default_attributes().with_visible(false);
        let dialog = events.create_window(hidden.clone().with_class_name("Dialog")).unwrap();
        let window = events.create_window(hidden).unwrap();
        let handle = handle_of(&window);
        let system = is_dark(handle);

        let ctx = Context::default();
        let keeper = Keeper::new(&ctx);
        for (choice, dark) in
            [(ThemePreference::Light, false), (ThemePreference::Dark, true), (ThemePreference::System, system)]
        {
            ctx.set_theme(choice);
            window.set_theme(Some(if dark { Theme::Light } else { Theme::Dark }));
            send(handle, WM_SETTINGCHANGE);
            assert_eq!(is_dark(handle), dark, "{choice:?} after the settings changed");
            // a lock that is held during a frame would hang here
            ctx.run_ui(Default::default(), |_| send(handle, WM_SHOWWINDOW)).textures_delta.clear();
        }
        for (choice, dark) in [(ThemePreference::Light, false), (ThemePreference::Dark, true)] {
            ctx.set_theme(choice);
            window.set_theme(None);
            send(handle, WM_SHOWWINDOW);
            assert_eq!(is_dark(handle), dark, "{choice:?} before it shows");
        }

        dialog.set_theme(Some(Theme::Light));
        send(handle_of(&dialog), WM_SHOWWINDOW);
        assert!(!is_dark(handle_of(&dialog)), "a window that is not egui's");

        drop(keeper);
        assert!(PROGRAM.with_borrow(Option::is_none));
    }
}
