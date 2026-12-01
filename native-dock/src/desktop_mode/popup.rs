//! Custom frosted-glass dropdown popup menu for Lumina Desktop Mode (Pro).
//! Replaces stock Win32 gray `CreatePopupMenu` with a sleek rounded dark/light glass menu.
use super::rgb;
use crate::{
    compositor::Buffer,
    model::wide,
    render::{self, Canvas},
};
use std::{
    cell::{Cell, RefCell},
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        HiDpi::GetDpiForWindow,
        Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture},
        WindowsAndMessaging::*,
    },
};

const ROW_H: f32 = 30.0;
const SEP_H: f32 = 9.0;
const PAD_Y: f32 = 6.0;
const PAD_X: f32 = 6.0;
const RADIUS: f32 = 12.0;
const VK_ESCAPE_KEY: usize = 0x1B;

/// Posted asynchronously to `owner` when a user clicks an item in `open_glass_menu`:
/// - `wparam`: selected `PopupItem.id as usize`
/// - `lparam`: caller-supplied `context as isize`
pub const POPUP_RESULT_MSG: u32 = WM_APP + 254;

/// Posted to `owner` when the pointer moves over `owner` while a popup is open,
/// enabling instant macOS-style menu switching across Menu Bar headers:
/// - `wparam`: current popup `context as usize`
/// - `lparam`: packed screen coords `((sy & 0xffff) << 16) | (sx & 0xffff)`
pub const POPUP_HOVER_OWNER_MSG: u32 = WM_APP + 258;

thread_local! {
    static ACTIVE_POPUP: Cell<(HWND, isize)> = const { Cell::new((null_mut(), 0)) };
}

/// Closes any currently open glass popup and returns its `context` if one was active.
pub unsafe fn close_active_popup() -> Option<isize> {
    ACTIVE_POPUP.with(|cell| {
        let (prev, ctx) = cell.replace((null_mut(), 0));
        if !prev.is_null() && IsWindow(prev) != 0 {
            if GetCapture() == prev {
                let _ = ReleaseCapture();
            }
            DestroyWindow(prev);
            Some(ctx)
        } else {
            None
        }
    })
}

#[derive(Clone)]
pub struct PopupItem {
    pub id: u32,
    pub label: String,
    pub separator: bool,
}

impl PopupItem {
    pub fn item(id: u32, label: impl Into<String>) -> Self {
        Self {
            id,
            label: label.into(),
            separator: false,
        }
    }
    pub fn sep() -> Self {
        Self {
            id: 0,
            label: String::new(),
            separator: true,
        }
    }
    pub fn disabled(label: impl Into<String>) -> Self {
        Self {
            id: 0,
            label: label.into(),
            separator: false,
        }
    }
}

struct PopupState {
    hwnd: HWND,
    owner: HWND,
    context: isize,
    opened_at: Instant,
    dpi: f32,
    light: bool,
    items: Vec<PopupItem>,
    rects: Vec<[f32; 4]>,
    hover: Option<usize>,
    frame: Option<Buffer>,
}

/// Opens a **non-blocking** frosted-glass popup menu at physical screen coordinates `(x, y)`.
/// Never stalls the UI message loop (0ms dispatch block). When the user selects an item,
/// `PostMessageW(owner, POPUP_RESULT_MSG, item.id as usize, context)` is delivered to `owner`.
pub unsafe fn open_glass_menu(
    owner: HWND,
    context: isize,
    x: i32,
    y: i32,
    light: bool,
    items: Vec<PopupItem>,
) {
    // Dismiss any previously open glass popup first.
    let _ = close_active_popup();
    if items.is_empty() {
        return;
    }
    let class = wide("LumenDesktopModeGlassPopup");
    let instance = GetModuleHandleW(null());
    let wc = WNDCLASSW {
        lpfnWndProc: Some(popup_proc),
        hInstance: instance,
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        lpszClassName: class.as_ptr(),
        ..zeroed()
    };
    RegisterClassW(&wc);

    let dpi = {
        let d = GetDpiForWindow(owner);
        if d > 0 { d as f32 / 96.0 } else { 1.0 }
    };

    // Compute layout in DIPs
    let max_chars = items
        .iter()
        .map(|i| i.label.chars().count())
        .max()
        .unwrap_or(12);
    let w_dip = (max_chars as f32 * 7.2 + 38.0).clamp(186.0, 320.0);
    let mut rects = Vec::with_capacity(items.len());
    let mut cy = PAD_Y;
    for item in &items {
        if item.separator {
            rects.push([PAD_X + 8.0, cy, w_dip - PAD_X - 8.0, cy + SEP_H]);
            cy += SEP_H;
        } else {
            rects.push([PAD_X, cy, w_dip - PAD_X, cy + ROW_H]);
            cy += ROW_H;
        }
    }
    let h_dip = cy + PAD_Y;

    let w_px = (w_dip * dpi).round() as i32;
    let h_px = (h_dip * dpi).round() as i32;

    // Clamp onto monitor so popup never goes off-screen
    let pt = POINT { x, y };
    let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
    let mut mi: MONITORINFO = zeroed();
    mi.cbSize = size_of::<MONITORINFO>() as u32;
    GetMonitorInfoW(mon, &mut mi);
    let px = x.clamp(mi.rcMonitor.left + 4, (mi.rcMonitor.right - w_px - 4).max(mi.rcMonitor.left));
    let py = if y + h_px > mi.rcMonitor.bottom - 4 {
        (y - h_px).max(mi.rcMonitor.top + 4)
    } else {
        y.max(mi.rcMonitor.top + 4)
    };

    let state_ptr = Box::into_raw(Box::new(RefCell::new(PopupState {
        hwnd: null_mut(),
        owner,
        context,
        opened_at: Instant::now(),
        dpi,
        light,
        items,
        rects,
        hover: None,
        frame: None,
    })));

    // WS_EX_NOACTIVATE keeps the user's target window active while SetCapture(hwnd)
    // guarantees 100% reliable click-outside dismissal and macOS hover-to-switch!
    let ex = crate::gpu::window_ex_style() | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE;
    let hwnd = CreateWindowExW(
        ex,
        class.as_ptr(),
        wide("Lumina Menu").as_ptr(),
        WS_POPUP,
        px,
        py,
        w_px,
        h_px,
        owner,
        null_mut(),
        instance,
        state_ptr as _,
    );
    if hwnd.is_null() {
        drop(Box::from_raw(state_ptr));
        return;
    }
    (*state_ptr).borrow_mut().hwnd = hwnd;
    ACTIVE_POPUP.with(|cell| cell.set((hwnd, context)));
    ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    InvalidateRect(hwnd, null(), 0);
    UpdateWindow(hwnd);
    SetCapture(hwnd);
}

impl PopupState {
    unsafe fn paint(&mut self) {
        let mut r: RECT = zeroed();
        GetClientRect(self.hwnd, &mut r);
        if r.right <= 0 || r.bottom <= 0 {
            return;
        }
        let w = r.right as f32 / self.dpi;
        let h = r.bottom as f32 / self.dpi;

        let Some(mut frame) = self
            .frame
            .take()
            .filter(|b| b.matches_geometry(r.right, r.bottom, self.dpi, RADIUS))
            .or_else(|| Buffer::new(r.right, r.bottom, self.dpi, RADIUS))
        else {
            return;
        };

        let bg = if self.light {
            rgb(244, 246, 250)
        } else {
            rgb(24, 28, 38)
        };
        let brush = CreateSolidBrush(bg);
        FillRect(frame.dc, &r, brush);
        DeleteObject(brush);

        let _batch = render::AlphaBatch::new(frame.dc, self.dpi);
        frame.background_alpha_for(self.hwnd, if self.light { 242 } else { 236 });

        let c = Canvas::new(frame.dc, self.dpi);
        let pane = [0.5, 0.5, w - 0.5, h - 0.5];
        c.round(pane, RADIUS, bg, if self.light { 240 } else { 235 }, false, false);
        c.stroke(
            pane,
            RADIUS,
            if self.light { rgb(0, 0, 0) } else { rgb(255, 255, 255) },
            if self.light { 36 } else { 48 },
            1.0,
        );

        let ink = if self.light {
            rgb(20, 24, 32)
        } else {
            rgb(242, 245, 252)
        };
        let accent = rgb(78, 124, 246);

        for (i, item) in self.items.iter().enumerate() {
            let rect = self.rects[i];
            if item.separator {
                let mid = (rect[1] + rect[3]) * 0.5;
                c.line(
                    &[(rect[0], mid), (rect[2], mid)],
                    if self.light { rgb(0, 0, 0) } else { rgb(255, 255, 255) },
                    30,
                    1.0,
                );
                continue;
            }
            if item.id == 0 {
                c.text_weighted(
                    &item.label,
                    [rect[0] + 10.0, rect[1], rect[2] - 10.0, rect[3]],
                    11.0,
                    600,
                    if self.light { rgb(110, 118, 134) } else { rgb(148, 158, 178) },
                    0,
                );
                continue;
            }
            let hovered = self.hover == Some(i);
            if hovered {
                c.round(rect, 7.0, accent, 235, false, false);
            }
            c.text_weighted(
                &item.label,
                [rect[0] + 10.0, rect[1], rect[2] - 10.0, rect[3]],
                12.0,
                if hovered { 600 } else { 400 },
                if hovered { rgb(255, 255, 255) } else { ink },
                0,
            );
        }

        drop(c);
        frame.present(self.hwnd);
        self.frame = Some(frame);
    }

    fn hit_test(&self, px: i32, py: i32) -> Option<usize> {
        let x = px as f32 / self.dpi;
        let y = py as f32 / self.dpi;
        for (i, item) in self.items.iter().enumerate() {
            if item.separator || item.id == 0 {
                continue;
            }
            let r = self.rects[i];
            if x >= r[0] && x <= r[2] && y >= r[1] && y <= r[3] {
                return Some(i);
            }
        }
        None
    }
}

unsafe extern "system" fn popup_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = &*(lparam as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return 1;
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<PopupState>;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let cell = &*ptr;
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = zeroed();
            BeginPaint(hwnd, &mut ps);
            if let Ok(mut s) = cell.try_borrow_mut() {
                s.paint();
            }
            EndPaint(hwnd, &ps);
            0
        }
        WM_MOUSEMOVE => {
            let px = (lparam & 0xffff) as i16 as i32;
            let py = ((lparam >> 16) & 0xffff) as i16 as i32;
            let mut r: RECT = zeroed();
            GetClientRect(hwnd, &mut r);
            let inside = px >= 0 && py >= 0 && px <= r.right && py <= r.bottom;
            let mut owner_notify = None;
            if let Ok(mut s) = cell.try_borrow_mut() {
                let next = if inside { s.hit_test(px, py) } else { None };
                if next != s.hover {
                    s.hover = next;
                    InvalidateRect(hwnd, null(), 0);
                }
                if !inside && !s.owner.is_null() {
                    let mut sp = POINT { x: px, y: py };
                    ClientToScreen(hwnd, &mut sp);
                    let mut orc: RECT = zeroed();
                    if GetWindowRect(s.owner, &mut orc) != 0
                        && sp.x >= orc.left
                        && sp.x <= orc.right
                        && sp.y >= orc.top
                        && sp.y <= orc.bottom
                    {
                        owner_notify = Some((s.owner, s.context, sp.x, sp.y));
                    }
                }
            }
            if let Some((owner, ctx, sx, sy)) = owner_notify {
                let lp = (((sy as u32 & 0xffff) << 16) | (sx as u32 & 0xffff)) as isize;
                PostMessageW(owner, POPUP_HOVER_OWNER_MSG, ctx as usize, lp);
            }
            0
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
            let px = (lparam & 0xffff) as i16 as i32;
            let py = ((lparam >> 16) & 0xffff) as i16 as i32;
            let mut r: RECT = zeroed();
            GetClientRect(hwnd, &mut r);
            let inside = px >= 0 && py >= 0 && px <= r.right && py <= r.bottom;
            if !inside {
                // If this popup JUST opened via macOS hover-switch (<180ms ago) and the click
                // is on the owner Menu Bar header, keep it open instead of immediately toggling closed!
                let ignore = cell.try_borrow().ok().is_some_and(|s| {
                    if s.opened_at.elapsed() >= Duration::from_millis(180) || s.owner.is_null() {
                        return false;
                    }
                    let mut sp = POINT { x: px, y: py };
                    ClientToScreen(hwnd, &mut sp);
                    let mut orc: RECT = zeroed();
                    GetWindowRect(s.owner, &mut orc) != 0
                        && sp.x >= orc.left
                        && sp.x <= orc.right
                        && sp.y >= orc.top
                        && sp.y <= orc.bottom
                });
                if !ignore {
                    if GetCapture() == hwnd {
                        let _ = ReleaseCapture();
                    }
                    DestroyWindow(hwnd);
                }
            }
            0
        }
        WM_LBUTTONUP => {
            let px = (lparam & 0xffff) as i16 as i32;
            let py = ((lparam >> 16) & 0xffff) as i16 as i32;
            let picked = cell.try_borrow().ok().and_then(|s| {
                s.hit_test(px, py)
                    .map(|idx| (s.owner, s.items[idx].id, s.context))
            });
            if let Some((owner, id, ctx)) = picked {
                if GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
                DestroyWindow(hwnd);
                if !owner.is_null() && IsWindow(owner) != 0 {
                    PostMessageW(owner, POPUP_RESULT_MSG, id as usize, ctx);
                }
            }
            0
        }
        WM_CAPTURECHANGED => {
            if GetCapture() != hwnd && IsWindow(hwnd) != 0 {
                DestroyWindow(hwnd);
            }
            0
        }
        WM_KEYDOWN if wparam == VK_ESCAPE_KEY => {
            if GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
            DestroyWindow(hwnd);
            0
        }
        WM_NCDESTROY => {
            crate::gpu::remove_surface(hwnd);
            ACTIVE_POPUP.with(|c| {
                if c.get().0 == hwnd {
                    c.set((null_mut(), 0));
                }
            });
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(Box::from_raw(ptr as *mut RefCell<PopupState>));
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
