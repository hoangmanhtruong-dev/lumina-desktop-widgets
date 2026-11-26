#![windows_subsystem = "windows"]

mod accent;
mod catalog;
mod color_picker;
mod compositor;
mod contrast;
mod desktop_layer;
pub mod desktop_mode;
mod desktop_sync;
mod fusion;
mod general;
mod geometry;
mod glass;
mod gpu;
mod lenses;
pub mod license;
mod logger;
mod ui_diagnostics;
mod layouts;
mod monitor_layouts;
mod locale;
mod model;
mod motion;
include!(concat!(env!("OUT_DIR"), "/widget_modules.rs"));
mod render;
mod sampling;
mod settings_ui;
mod widget_templates;
mod startup;
mod store_pro;
mod surface;
mod symbols;
mod text_prompt;
mod tray;
#[cfg(not(feature = "store"))]
mod update;
#[cfg(feature = "store")]
#[path = "update_store.rs"]
mod update;
mod widget_header;
mod widget_interaction;
mod widget_packages;

// Win32 z-order/activation are process/desktop-wide, whereas production uses
// one UI thread. Keep native HWND tests from changing that state concurrently;
// pure geometry/model/pixel tests can still run in parallel.
#[cfg(test)]
pub(crate) fn native_ui_test_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn main() {
    if desktop_mode::taskbar::dispatch_guard() {
        return;
    }
    if update::dispatch() {
        return;
    }
    if startup::dispatch() {
        return;
    }
    logger::init(&model::root());
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        unsafe { desktop_mode::taskbar::restore_shell_and_workarea(&model::root()); }
        prev_hook(info);
    }));
    if let Err(error) = window::run() {
        logger::error("app", &error);
        eprintln!("{error}");
        if std::env::args().any(|arg| arg == "--smoke-test") {
            std::process::exit(1);
        }
        // Null owner is valid; the two UTF-16 buffers live until the dialog closes.
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(
                std::ptr::null_mut(),
                model::wide(&error).as_ptr(),
                model::wide("Lumina Desktop Widgets").as_ptr(),
                windows_sys::Win32::UI::WindowsAndMessaging::MB_OK
                    | windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONERROR,
            );
        }
        std::process::exit(1);
    }
}
