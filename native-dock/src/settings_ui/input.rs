//! Window procedure: pointer, keyboard, move/resize and DPI handling.
use super::{theme::metrics, Drag, State, Target, ANIM_TIMER, SCROLL_TIMER};
use std::{
    cell::RefCell,
    mem::zeroed,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::{InvalidateRect, ScreenToClient},
    UI::Controls::WM_MOUSELEAVE,
    UI::{
        Input::KeyboardAndMouse::{
            GetKeyState, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
        },
        WindowsAndMessaging::*,
    },
};

const VK_TAB: usize = 0x09;
const VK_RETURN: usize = 0x0D;
const VK_SHIFT: i32 = 0x10;
const VK_ESCAPE: usize = 0x1B;
const VK_SPACE: usize = 0x20;
const VK_PRIOR: usize = 0x21;
const VK_NEXT: usize = 0x22;
const VK_LEFT: usize = 0x25;
const VK_RIGHT: usize = 0x27;

pub(super) fn point(lp: LPARAM) -> POINT {
    POINT {
        x: lp as i16 as i32,
        y: (lp >> 16) as i16 as i32,
    }
}
pub(super) fn inside(r: [f32; 4], p: [f32; 2]) -> bool {
    p[0] >= r[0] && p[0] < r[2] && p[1] >= r[1] && p[1] < r[3]
}
fn min_track(dpi: f32) -> [i32; 2] {
    [
        (metrics::MIN_WIDTH * dpi) as i32,
        (metrics::MIN_HEIGHT * dpi) as i32,
    ]
}
unsafe fn begin_drag(edge: u32, hwnd: HWND) -> Drag {
    let mut bounds = zeroed();
    GetWindowRect(hwnd, &mut bounds);
    let mut start = zeroed();
    GetCursorPos(&mut start);
    Drag {
        edge,
        start,
        bounds,
    }
}

pub(super) unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        let c = &*(lp as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, c.lpCreateParams as isize);
        return 1;
    }

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<State>;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    let Ok(mut s) = (*ptr).try_borrow_mut() else {
        return DefWindowProcW(hwnd, msg, wp, lp);
    };
    match msg {
        WM_PAINT => {
            s.paint();
            0
        }
        WM_ERASEBKGND => 1,
        WM_CLOSE => {
            s.hide();
            0
        }
        WM_GETMINMAXINFO => {
            let p = &mut *(lp as *mut MINMAXINFO);
            let [x, y] = min_track(s.dpi);
            p.ptMinTrackSize = POINT { x, y };
            0
        }
        WM_NCHITTEST => {
            let mut p = point(lp);
            ScreenToClient(hwnd, &mut p);
            let [w, h] = s.size();
            crate::geometry::edge(
                (p.x as f32 / s.dpi) as i32,
                (p.y as f32 / s.dpi) as i32,
                w as i32,
                h as i32,
                metrics::RESIZE_BORDER,
                metrics::CAPTION,
            ) as isize
        }
        WM_SETCURSOR => {
            let ht = (lp & 0xffff) as u32;
            let cursor = match ht {
                HTLEFT | HTRIGHT => Some(IDC_SIZEWE),
                HTTOP | HTBOTTOM => Some(IDC_SIZENS),
                HTTOPLEFT | HTBOTTOMRIGHT => Some(IDC_SIZENWSE),
                HTTOPRIGHT | HTBOTTOMLEFT => Some(IDC_SIZENESW),
                _ => None,
            };
            if let Some(cur) = cursor {
                SetCursor(LoadCursorW(null_mut(), cur));
                return 1;
            }
            drop(s);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_NCLBUTTONDOWN if wp as u32 == HTCAPTION || (HTLEFT..=HTBOTTOMRIGHT).contains(&(wp as u32)) => {
            s.drag = Some(begin_drag(wp as u32, hwnd));
            drop(s);
            SetCapture(hwnd);
            0
        }
        WM_LBUTTONDOWN => {
            let p = point(lp);
            s.pressed = s.hit(p);
            s.focus = s.pressed;
            if let Some(Target::Slider(id)) = s.pressed {
                let x = p.x as f32 / s.dpi;
                s.slide(id, x);
            } else if s.pressed == Some(Target::Scroll) {
                if let Some(bar) = s.scrollbar() {
                    s.bar_grab = p.y as f32 / s.dpi - bar[1];
                }
            } else if s.pressed.is_none() && p.y as f32 / s.dpi < metrics::HEADER {
                s.drag = Some(begin_drag(HTCAPTION, hwnd));
            }
            drop(s);
            SetCapture(hwnd);
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_MOUSEMOVE => {
            if let Some(d) = &s.drag {
                let mut p = zeroed();
                GetCursorPos(&mut p);
                let dx = p.x - d.start.x;
                let dy = p.y - d.start.y;
                let r = if d.edge == HTCAPTION {
                    RECT {
                        left: d.bounds.left + dx,
                        top: d.bounds.top + dy,
                        right: d.bounds.right + dx,
                        bottom: d.bounds.bottom + dy,
                    }
                } else {
                    crate::geometry::resized(d.bounds, d.edge, dx, dy, min_track(s.dpi))
                };
                drop(s);
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            } else if let Some(Target::Slider(id)) = s.pressed {
                let x = point(lp).x as f32 / s.dpi;
                s.slide(id, x);
            } else if s.pressed == Some(Target::Scroll) {
                let y = point(lp).y as f32 / s.dpi;
                s.scroll_to(y);
            } else if s.pressed.is_none() {
                if !s.tracking {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    s.tracking = TrackMouseEvent(&mut track) != 0;
                }
                // Hover follows the pointer, but not while content slides under it.
                let hover = if s.scroll_clock.is_some() {
                    None
                } else {
                    s.hit(point(lp)).filter(|t| *t != Target::Scroll)
                };
                s.set_hover(hover);
            }
            0
        }
        WM_MOUSELEAVE => {
            s.tracking = false;
            s.set_hover(None);
            0
        }
        WM_SETTINGCHANGE | WM_THEMECHANGED | WM_DWMCOLORIZATIONCOLORCHANGED => {
            s.refresh_theme();
            drop(s);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_TIMER if wp == ANIM_TIMER => {
            if !s.frame_queued {
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_LBUTTONUP => {
            let pressed = s.pressed.take();
            let moved = s.drag.take().is_some();
            if moved {
                s.key.clear();
            }
            let hit = s.hit(point(lp));
            drop(s);
            ReleaseCapture();
            if !moved {
                if let Some(target) = pressed {
                    if Some(target) == hit && !matches!(target, Target::Slider(_)) {
                        if let Ok(mut s) = (*ptr).try_borrow_mut() {
                            s.activate(target);
                        }
                    }
                }
            }
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_CAPTURECHANGED | WM_CANCELMODE => {
            if s.drag.take().is_some() {
                s.key.clear();
            }
            s.pressed = None;
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_MOUSEWHEEL => {
            s.set_hover(None);
            s.scroll_by(-((wp >> 16) as i16 as f32 / 120. * metrics::WHEEL_STEP));
            0
        }
        WM_TIMER if wp == SCROLL_TIMER => {
            let now = s.now();
            s.scroll = s.smooth_scroll.value(now);
            if !s.frame_queued {
                InvalidateRect(hwnd, null(), 0);
            }
            if !s.smooth_scroll.moving(now) {
                KillTimer(hwnd, SCROLL_TIMER);
                s.scroll_clock = None;
            }
            0
        }
        m if m == crate::motion::VSYNC_FRAME => {
            s.frame_queued = false;
            let now = s.now();
            s.scroll = s.smooth_scroll.value(now);
            if !s.smooth_scroll.moving(now) {
                KillTimer(hwnd, SCROLL_TIMER);
                s.scroll_clock = None;
            }
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_KEYDOWN if wp == VK_ESCAPE => {
            s.hide();
            drop(s);
            ReleaseCapture();
            0
        }
        WM_KEYDOWN if wp == VK_TAB => {
            let mut list: Vec<_> = s.hits.iter().map(|h| h.target).collect();
            list.dedup();
            if !list.is_empty() {
                let reverse = GetKeyState(VK_SHIFT) < 0;
                let i = s.focus.and_then(|f| list.iter().position(|t| *t == f));
                let n = match i {
                    Some(i) if reverse => (i + list.len() - 1) % list.len(),
                    Some(i) => (i + 1) % list.len(),
                    None => 0,
                };
                s.focus = Some(list[n]);
            }
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_KEYDOWN if wp == VK_RETURN || wp == VK_SPACE => {
            if let Some(f) = s.focus {
                s.activate(f);
            }
            0
        }
        WM_KEYDOWN if wp == VK_LEFT || wp == VK_RIGHT => {
            if let Some(Target::Slider(id)) = s.focus {
                s.step_slider(id, if wp == VK_LEFT { -1. } else { 1. });
            }
            0
        }
        WM_KEYDOWN if wp == VK_PRIOR || wp == VK_NEXT => {
            s.scroll_by(if wp == VK_PRIOR {
                -metrics::PAGE_STEP
            } else {
                metrics::PAGE_STEP
            });
            0
        }
        WM_SIZE => {
            s.key.clear();
            s.content_cache = None;
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_DPICHANGED => {
            s.dpi = wp as u16 as f32 / 96.;
            s.key.clear();
            s.content_cache = None;
            let r = *(lp as *const RECT);
            drop(s);
            SetWindowPos(
                hwnd,
                null_mut(),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            0
        }
        WM_WINDOWPOSCHANGED => {
            let dpi = s.dpi;
            if let Some(shadow) = &mut s.shadow {
                shadow.follow_position(&*(lp as *const WINDOWPOS), dpi);
            }
            drop(s);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_NCDESTROY => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(s);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        _ => {
            drop(s);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
    }
}
