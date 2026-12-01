//! Shared native settings shell and controls, extracted from Dock settings.rs.
//! Values belong to callers. Changes are posted asynchronously to the owner.
//!
//! Module map:
//! - [`model`]: rows, choices and the changes posted back to the owner
//! - [`theme`]: design tokens (colours, alphas, radii, type sizes, metrics)
//! - [`layout`]: row geometry shared by painting, scrolling and hit-testing
//! - [`controls`]: drawing of every row kind and the window chrome
//! - [`nav`]: left navigation of paged windows ([`Host::set_pages`])
//! - `paint` / `input`: the frame pipeline and the window procedure
//! - [`header`]: the title bar drawn inside every widget window
//! - [`appearance`]: per-widget opacity / palette / template rows
mod appearance;
mod controls;
mod header;
mod input;
mod layout;
mod model;
mod nav;
mod paint;
mod preview;
mod theme;

pub(crate) use appearance::{apply_appearance, appearance_rows, WidgetTemplate};
pub use appearance::{palette_choices, palette_label};
pub use header::{
    draw_widget_header, retain_header_backing, widget_content_top, widget_header_hits,
    widget_title_visible, HeaderAction, WIDGET_HEADER_HEIGHT, WIDGET_HEADER_TOP,
};
pub use model::{Change, Choice, Page, PageIcon, Row, Value};

/// Top-left of a `w`×`h` window placed next to `owner` within `work`: to its
/// right, else to its left, else against the work-area edge with more room
/// (overlapping the owner as little as possible). Top edges are aligned.
#[allow(dead_code)]
fn beside(owner: RECT, w: i32, h: i32, work: RECT, gap: i32) -> (i32, i32) {
    let y = owner.top.clamp(work.top, (work.bottom - h).max(work.top));
    let right = owner.right + gap;
    if right + w <= work.right {
        return (right, y);
    }
    let left = owner.left - gap - w;
    if left >= work.left {
        return (left, y);
    }
    let x = if work.right - owner.right >= owner.left - work.left {
        work.right - w
    } else {
        work.left
    };
    (x.clamp(work.left, (work.right - w).max(work.left)), y)
}

/// Drops cached icon images (call when a renderer session ends).
pub fn clear_cache() {
    header::clear_cache();
    nav::clear_cache();
}

use crate::{
    compositor::{Buffer, WindowShadow},
    glass::Glass,
    model::wide,
};
use model::{Hit, Target};
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
    rc::Rc,
};
use theme::metrics;
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

/// Scrollbar track: starts this far below the window top and ends this far
/// above the bottom (relative to the full window height).
const SCROLL_TRACK_TOP: f32 = metrics::HEADER + 6.;
const SCROLL_TRACK_INSET: f32 = SCROLL_TRACK_TOP + 10.;
const SCROLL_TIMER: usize = 1;
const ANIM_TIMER: usize = 2;

struct Drag {
    edge: u32,
    start: POINT,
    bounds: RECT,
}
struct State {
    hwnd: HWND,
    owner: HWND,
    title: String,
    subtitle: String,
    #[allow(dead_code)]
    glass: Rc<RefCell<Glass>>,
    rows: Vec<Row>,
    message: u32,
    dpi: f32,
    scroll: f32,
    smooth_scroll: crate::motion::SmoothScroll,
    scroll_clock: Option<crate::motion::FrameClock>,
    frame_queued: bool,
    started: std::time::Instant,
    /// Hit regions of the last painted frame, in window DIPs.
    hits: Vec<Hit>,
    pressed: Option<Target>,
    bar_grab: f32,
    focus: Option<Target>,
    drag: Option<Drag>,
    changes: VecDeque<Change>,
    frame: Option<Buffer>,
    /// Window chrome without content, reused while only the content changes.
    backdrop: Option<Buffer>,
    /// All rows painted once at full height; scrolling only blits from it.
    content_cache: Option<Buffer>,
    content_key: String,
    /// Hit regions of `content_cache`, in content coordinates.
    content_hits: Vec<Hit>,
    /// Identity of `backdrop`; cleared to force a chrome repaint.
    key: String,
    shadow: Option<WindowShadow>,
    /// Colours following the Windows theme and accent.
    pal: theme::Palette,
    /// Control under the pointer (cleared while scrolling).
    hover: Option<Target>,
    /// Whether `TrackMouseEvent` is armed for `WM_MOUSELEAVE`.
    tracking: bool,
    /// Knob progress (0 off … 1 on) of toggles that were just flipped.
    toggles: HashMap<u32, crate::motion::Tween>,
    anim_clock: Option<crate::motion::FrameClock>,
    /// Switches left out of `content_cache` because they are animating.
    overlays: Vec<controls::SwitchOverlay>,
    /// Navigation pages; empty for a single-page window. `rows` always holds
    /// the active page's rows.
    pages: Vec<Page>,
    active_page: usize,
    placed_once: bool,
}
pub struct Host {
    state: Box<RefCell<State>>,
}
impl Host {
    pub unsafe fn create(
        owner: HWND,
        title: &str,
        subtitle: &str,
        glass: Rc<RefCell<Glass>>,
        mut rows: Vec<Row>,
        notify_message: u32,
    ) -> Result<Self, String> {
        let class = wide("LumenNativeWidgetSettings");
        let instance = GetModuleHandleW(null());
        let wc = WNDCLASSW {
            lpfnWndProc: Some(input::proc),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class.as_ptr(),
            ..zeroed()
        };
        if RegisterClassW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let dpi = if owner.is_null() {
            GetDpiForSystem()
        } else {
            GetDpiForWindow(owner)
        } as f32
            / 96.;
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(
            MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST),
            &mut info,
        );
        let mut r: RECT = zeroed();
        GetWindowRect(owner, &mut r);
        let w = (metrics::DEFAULT_WIDTH * dpi)
            .min((info.rcWork.right - info.rcWork.left) as f32)
            .max(metrics::MIN_WIDTH * dpi) as i32;
        let h = (metrics::DEFAULT_HEIGHT * dpi)
            .min((info.rcWork.bottom - info.rcWork.top) as f32)
            .max(metrics::MIN_HEIGHT * dpi) as i32;
        let x = (info.rcWork.left + ((info.rcWork.right - info.rcWork.left) - w) / 2).clamp(
            info.rcWork.left,
            (info.rcWork.right - w).max(info.rcWork.left),
        );
        let y = (info.rcWork.top + ((info.rcWork.bottom - info.rcWork.top) - h) / 2).clamp(
            info.rcWork.top,
            (info.rcWork.bottom - h).max(info.rcWork.top),
        );
        let mut state = Box::new(RefCell::new(State {
            hwnd: null_mut(),
            owner,
            title: title.into(),
            subtitle: subtitle.into(),
            glass,
            rows: {
                model::prune_empty_sections(&mut rows);
                rows
            },
            message: notify_message,
            dpi,
            scroll: 0.,
            smooth_scroll: Default::default(),
            scroll_clock: None,
            frame_queued: false,
            started: std::time::Instant::now(),
            hits: vec![],
            pressed: None,
            bar_grab: 0.,
            focus: None,
            drag: None,
            changes: VecDeque::new(),
            frame: None,
            backdrop: None,
            content_cache: None,
            content_key: String::new(),
            content_hits: vec![],
            key: String::new(),
            shadow: None,
            pal: theme::system_palette(),
            hover: None,
            tracking: false,
            toggles: HashMap::new(),
            anim_clock: None,
            overlays: vec![],
            pages: vec![],
            active_page: 0,
            placed_once: false,
        }));
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW,
            class.as_ptr(),
            wide(title).as_ptr(),
            WS_POPUP,
            x,
            y,
            w,
            h,
            owner,
            null_mut(),
            instance,
            &mut *state as *mut _ as _,
        );
        if hwnd.is_null() {
            return Err(std::io::Error::last_os_error().to_string());
        }
        SetWindowTextW(hwnd, wide(title).as_ptr());
        state.borrow_mut().hwnd = hwnd;
        state.borrow_mut().dpi = GetDpiForWindow(hwnd) as f32 / 96.;
        Ok(Self { state })
    }
    pub fn hwnd(&self) -> HWND {
        self.state.borrow().hwnd
    }
    pub fn is_visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd()) != 0 }
    }
    pub unsafe fn show(&mut self) {
        let hwnd = self.hwnd();
        let should_center = !self.state.borrow().placed_once;
        if should_center {
            self.place_centered_on_monitor();
            self.state.borrow_mut().placed_once = true;
        }
        {
            let mut s = self.state.borrow_mut();
            if s.shadow.is_none() {
                s.shadow = WindowShadow::new(hwnd);
            }
        }
        ShowWindow(hwnd, SW_SHOW);
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
        );
        SetForegroundWindow(hwnd);
        self.state.borrow_mut().paint();
    }
    /// Centers the settings window cleanly on the active monitor's work area on first open,
    /// while preserving any subsequent move/resize chosen by the user.
    unsafe fn place_centered_on_monitor(&self) {
        let (hwnd, owner) = {
            let s = self.state.borrow();
            (s.hwnd, s.owner)
        };
        let mon_target = if owner.is_null() { hwnd } else { owner };
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(MonitorFromWindow(mon_target, MONITOR_DEFAULTTONEAREST), &mut info) == 0 {
            return;
        }
        let mut own: RECT = zeroed();
        GetWindowRect(hwnd, &mut own);
        let w = (own.right - own.left).max(200);
        let h = (own.bottom - own.top).max(200);
        let x = (info.rcWork.left + ((info.rcWork.right - info.rcWork.left) - w) / 2)
            .clamp(info.rcWork.left, (info.rcWork.right - w).max(info.rcWork.left));
        let y = (info.rcWork.top + ((info.rcWork.bottom - info.rcWork.top) - h) / 2)
            .clamp(info.rcWork.top, (info.rcWork.bottom - h).max(info.rcWork.top));
        SetWindowPos(hwnd, null_mut(), x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
    pub unsafe fn hide(&mut self) {
        self.state.borrow_mut().hide();
    }
    pub fn set_titles(&mut self, title: &str, subtitle: &str) {
        let mut state = self.state.borrow_mut();
        if state.title != title || state.subtitle != subtitle {
            state.title = title.into();
            state.subtitle = subtitle.into();
            unsafe {
                SetWindowTextW(state.hwnd, wide(title).as_ptr());
                InvalidateRect(state.hwnd, null(), 0);
            }
        }
    }

    /// The window's state while no modal loop (colour picker) of its own holds
    /// it. Owners may refresh from timers or posted messages that a modal loop
    /// dispatches; such a refresh is skipped, and the owner's next one applies.
    fn state_mut(&self) -> Option<std::cell::RefMut<'_, State>> {
        self.state.try_borrow_mut().ok()
    }
    pub fn set_rows(&mut self, rows: Vec<Row>) {
        let Some(mut s) = self.state_mut() else {
            return;
        };
        let mut rows = rows;
        model::prune_empty_sections(&mut rows);
        s.rows = rows;
        s.drop_stale_animations();
        if !s.pages.is_empty() {
            s.pages.clear();
            s.key.clear();
        }
        s.content_cache = None;
        s.invalidate_if_visible();
    }
    /// Switches the window to paged mode with a left navigation. The active
    /// page is kept by key across calls; the first page is shown otherwise.
    /// The first call also widens the window to the paged default size.
    pub fn set_pages(&mut self, mut pages: Vec<Page>) {
        for page in &mut pages {
            model::prune_empty_sections(&mut page.rows);
        }
        let first = self.state.borrow().pages.is_empty() && !pages.is_empty();
        if first {
            unsafe { self.set_default_size(metrics::PAGED_WIDTH, metrics::PAGED_HEIGHT) };
        }
        let Some(mut s) = self.state_mut() else {
            return;
        };
        let current = s.pages.get(s.active_page).map(|p| p.key.clone());
        s.active_page = current
            .and_then(|key| pages.iter().position(|p| p.key == key))
            .unwrap_or(0);
        s.rows = pages.get(s.active_page).map(|p| p.rows.clone()).unwrap_or_default();
        s.drop_stale_animations();
        s.pages = pages;
        s.key.clear();
        s.content_cache = None;
        s.invalidate_if_visible();
    }
    /// Key of the page currently shown (paged windows only).
    pub fn active_page(&self) -> Option<String> {
        let s = self.state.borrow();
        s.pages.get(s.active_page).map(|p| p.key.clone())
    }
    /// Resizes to `w`×`h` DIPs (clamped to the work area), keeping the window
    /// centred where it was.
    pub unsafe fn set_default_size(&mut self, w: f32, h: f32) {
        let s = self.state.borrow();
        let hwnd = s.hwnd;
        let dpi = s.dpi;
        drop(s);
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info);
        let mut r: RECT = zeroed();
        GetWindowRect(hwnd, &mut r);
        let work = info.rcWork;
        let width = ((w * dpi) as i32).min(work.right - work.left);
        let height = ((h * dpi) as i32).min(work.bottom - work.top);
        let x = ((r.left + r.right - width) / 2).clamp(work.left, (work.right - width).max(work.left));
        let y = r.top.clamp(work.top, (work.bottom - height).max(work.top));
        SetWindowPos(hwnd, null_mut(), x, y, width, height, SWP_NOZORDER | SWP_NOACTIVATE);
    }
    /// Widgets pass their own surface tint. Settings windows follow the
    /// Windows light/dark theme and accent instead, so this only refreshes
    /// the palette from the system.
    pub fn set_surface(&mut self, _color: u32, _light: bool) {
        if let Some(mut s) = self.state_mut() {
            s.refresh_theme();
        }
    }
    /// Drains queued changes. While the window's own modal loop runs, the
    /// queue is left intact and the owner is notified again afterwards.
    pub fn take_changes(&mut self) -> Vec<Change> {
        match self.state_mut() {
            Some(mut s) => s.changes.drain(..).collect(),
            None => vec![],
        }
    }
    pub fn refresh(&mut self) {
        let Some(mut s) = self.state_mut() else {
            return;
        };
        s.key.clear();
        s.content_cache = None;
        s.invalidate_if_visible();
    }
    #[cfg(test)]
    pub unsafe fn render_for_test(&mut self) -> (u32, u32, Vec<u8>) {
        let mut s = self.state.borrow_mut();
        s.paint();
        let f = s.frame.as_ref().unwrap();
        (f.width as u32, f.height as u32, f.snapshot())
    }
}
impl Drop for Host {
    fn drop(&mut self) {
        unsafe {
            let hwnd = self.hwnd();
            if IsWindow(hwnd) != 0 {
                DestroyWindow(hwnd);
            }
        }
    }
}

impl State {
    fn now(&self) -> f64 {
        self.started.elapsed().as_secs_f64() * 1000.
    }
    /// Re-reads the Windows theme and accent; repaints when they changed.
    fn refresh_theme(&mut self) {
        let pal = theme::system_palette();
        if pal != self.pal {
            self.pal = pal;
            self.key.clear();
            self.content_cache = None;
            self.invalidate_if_visible();
        }
    }
    /// Starts the knob slide of toggle `id` towards `on`.
    unsafe fn animate_toggle(&mut self, id: u32, on: bool) {
        if crate::motion::low_power() {
            self.toggles.remove(&id);
            return;
        }
        let now = self.now();
        let to = if on { 1. } else { 0. };
        self.toggles
            .entry(id)
            .or_insert_with(|| crate::motion::Tween::fixed(1. - to))
            .target(to, now, theme::motion::TOGGLE_MS, theme::motion::TOGGLE_CURVE);
        if self.anim_clock.is_none() {
            self.anim_clock = Some(crate::motion::FrameClock::start());
            SetTimer(
                self.hwnd,
                ANIM_TIMER,
                crate::motion::frame_interval_ms().min(16),
                None,
            );
        }
        InvalidateRect(self.hwnd, null(), 0);
    }
    /// Toggle ids whose knob is still moving, in a stable order.
    fn animating(&self, now: f64) -> Vec<u32> {
        let mut ids: Vec<u32> = self
            .toggles
            .iter()
            .filter(|(_, t)| t.moving(now))
            .map(|(id, _)| *id)
            .collect();
        ids.sort_unstable();
        ids
    }
    /// Forgets knob animations whose target the owner just overruled (e.g. a
    /// toggle refused by licensing and reset), so the knob does not slide the
    /// wrong way.
    fn drop_stale_animations(&mut self) {
        let rows = &self.rows;
        self.toggles.retain(|id, tween| {
            let on = tween.target_value() > 0.5;
            rows.iter().any(|row| match row {
                Row::Toggle { id: key, value, .. } | Row::Widget { id: key, value, .. }
                    if key == id =>
                {
                    *value == on
                }
                Row::Widget { pin_id, pinned, .. } if pin_id == id => *pinned == on,
                _ => false,
            })
        });
    }
    unsafe fn stop_animation(&mut self) {
        if self.anim_clock.take().is_some() {
            KillTimer(self.hwnd, ANIM_TIMER);
        }
        self.toggles.clear();
    }
    /// Updates the hovered control; content repaints only when it changes.
    unsafe fn set_hover(&mut self, hover: Option<Target>) {
        if self.hover != hover {
            self.hover = hover;
            InvalidateRect(self.hwnd, null(), 0);
        }
    }
    fn invalidate_if_visible(&self) {
        unsafe {
            if IsWindowVisible(self.hwnd) != 0 {
                InvalidateRect(self.hwnd, null(), 0);
            }
        }
    }
    /// Client size in DIPs.
    unsafe fn size(&self) -> [f32; 2] {
        let mut r: RECT = zeroed();
        GetClientRect(self.hwnd, &mut r);
        [r.right as f32 / self.dpi, r.bottom as f32 / self.dpi]
    }
    /// The scrolling content column for a window `w` DIPs wide.
    fn area(&self, w: f32) -> layout::Area {
        if self.pages.is_empty() {
            layout::Area::full(w)
        } else {
            layout::Area {
                x0: nav::width(w),
                x1: w,
                top: metrics::PAGE_CONTENT_START,
            }
        }
    }
    fn content_height(&self, w: f32) -> f32 {
        layout::content_height(&self.rows, self.area(w))
    }
    /// Shows page `index`, keeping edits made on the page being left.
    unsafe fn open_page(&mut self, index: usize) {
        if index == self.active_page || index >= self.pages.len() {
            return;
        }
        let previous = self.active_page;
        self.pages[previous].rows = std::mem::take(&mut self.rows);
        self.active_page = index;
        self.rows = self.pages[index].rows.clone();
        self.stop_animation();
        self.scroll = 0.;
        self.smooth_scroll.snap(0.);
        if self.scroll_clock.take().is_some() {
            KillTimer(self.hwnd, SCROLL_TIMER);
        }
        self.key.clear();
        self.content_cache = None;
        InvalidateRect(self.hwnd, null(), 0);
    }
    /// Largest scroll offset for a client of `w`×`h` DIPs.
    fn max_scroll(&self, w: f32, h: f32) -> f32 {
        (self.content_height(w) - h + metrics::END_PADDING).max(0.)
    }
    /// Queues a change for the owner, coalescing repeated changes of one id.
    unsafe fn emit(&mut self, id: u32, value: Value) {
        let notify = self.changes.is_empty();
        self.changes.retain(|c| c.id != id);
        self.changes.push_back(Change { id, value });
        if notify {
            PostMessageW(self.owner, self.message, 0, 0);
        }
    }
    /// Hides the window and releases every per-show buffer.
    unsafe fn hide(&mut self) {
        self.pressed = None;
        self.drag = None;
        if GetCapture() == self.hwnd {
            ReleaseCapture();
        }
        ShowWindow(self.hwnd, SW_HIDE);
        KillTimer(self.hwnd, SCROLL_TIMER);
        self.scroll_clock = None;
        self.stop_animation();
        self.hover = None;
        self.frame_queued = false;
        self.frame = None;
        self.backdrop = None;
        self.content_cache = None;
        self.shadow = None;
        self.key.clear();
        self.content_key.clear();
    }
    /// Thumb rect and track length for the current scroll, when content overflows.
    fn scroll_thumb(&self, w: f32, h: f32) -> Option<(f32, f32, f32)> {
        let content = self.content_height(w);
        if content <= h {
            return None;
        }
        let track = h - SCROLL_TRACK_INSET;
        let thumb = (track * track / content).max(24.);
        let y = SCROLL_TRACK_TOP
            + (track - thumb) * self.scroll / (content - h + metrics::END_PADDING).max(1.);
        Some((y, thumb, track))
    }
    /// Scrollbar hit region (wider than the painted thumb).
    unsafe fn scrollbar(&self) -> Option<[f32; 4]> {
        let [w, h] = self.size();
        self.scroll_thumb(w, h)
            .map(|(y, thumb, _)| [w - 15., y, w - 3., y + thumb])
    }
    /// Scrolls so the dragged thumb follows the pointer at window y `y`.
    unsafe fn scroll_to(&mut self, y: f32) {
        let [w, h] = self.size();
        let content = self.content_height(w);
        let track = h - SCROLL_TRACK_INSET;
        let thumb = (track * track / content).max(24.);
        self.scroll = ((y - self.bar_grab - SCROLL_TRACK_TOP) / (track - thumb).max(1.)).clamp(0., 1.)
            * (content - h + metrics::END_PADDING).max(0.);
        self.smooth_scroll.snap(self.scroll);
        KillTimer(self.hwnd, SCROLL_TIMER);
        self.scroll_clock = None;
        InvalidateRect(self.hwnd, null(), 0);
    }
    /// Starts or extends an animated scroll by `delta` DIPs.
    unsafe fn scroll_by(&mut self, delta: f32) {
        let [w, h] = self.size();
        let now = self.now();
        let max = self.max_scroll(w, h);
        self.smooth_scroll.bounds(max, now);
        if self.scroll_clock.is_none() {
            let cur = self.scroll;
            self.smooth_scroll.snap(cur);
            self.scroll_clock = Some(crate::motion::FrameClock::start());
        }
        self.smooth_scroll.by(delta, now);
        self.scroll = self.smooth_scroll.value(now);
        SetTimer(
            self.hwnd,
            SCROLL_TIMER,
            crate::motion::frame_interval_ms().min(16),
            None,
        );
        InvalidateRect(self.hwnd, null(), 0);
    }
    /// Applies a click or Enter/Space on `target`.
    unsafe fn activate(&mut self, target: Target) {
        if let Target::Choice(id, index) = target {
            if self.pick_custom_color(id, index) {
                return;
            }
        }
        if target == Target::Close {
            self.hide();
            return;
        }
        if let Target::Page(index) = target {
            self.open_page(index);
            return;
        }
        let mut change = None;
        for row in &mut self.rows {
            match (target, row) {
                (
                    Target::Toggle(id),
                    Row::Toggle { id: key, value, .. } | Row::Widget { id: key, value, .. },
                ) if id == *key => {
                    *value = !*value;
                    change = Some((id, Value::Bool(*value)));
                }
                (Target::Toggle(id), Row::Widget { pin_id, pinned, .. })
                    if *pin_id != 0 && id == *pin_id =>
                {
                    *pinned = !*pinned;
                    change = Some((id, Value::Bool(*pinned)));
                }
                (
                    Target::Choice(id, index),
                    Row::Choices {
                        id: key,
                        selected,
                        options,
                        ..
                    },
                ) if id == *key => {
                    if let Some(choice) = options.get(index) {
                        *selected = choice.key.clone();
                        change = Some((id, Value::Choice(selected.clone())));
                    }
                }
                (Target::Button(id), Row::Button { id: key, .. }) if id == *key => {
                    change = Some((id, Value::Action))
                }
                (Target::Button(id), Row::Widget { settings_id, .. }) if id == *settings_id => {
                    change = Some((id, Value::Action))
                }
                _ => {}
            }
        }
        if let Some((id, value)) = change {
            if let (Target::Toggle(_), Value::Bool(on)) = (target, &value) {
                self.animate_toggle(id, *on);
            }
            self.emit(id, value);
            self.content_cache = None;
        }
        InvalidateRect(self.hwnd, null(), 0);
    }
    /// The "custom" swatch opens the colour picker. Returns whether `index`
    /// of choice row `id` was that swatch (the activation is then handled).
    unsafe fn pick_custom_color(&mut self, id: u32, index: usize) -> bool {
        let initial = self.rows.iter().find_map(|row| match row {
            Row::Choices {
                id: key,
                selected,
                options,
                ..
            } if *key == id && options.get(index).is_some_and(|o| o.key == "custom") => {
                Some(crate::surface::color(selected, self.pal.surface))
            }
            _ => None,
        });
        let Some(initial) = initial else {
            return false;
        };
        if let Some(color) = crate::color_picker::choose(self.hwnd, initial) {
            let key = crate::surface::custom_key(color);
            for row in &mut self.rows {
                if let Row::Choices {
                    id: rid, selected, ..
                } = row
                {
                    if *rid == id {
                        *selected = key.clone();
                    }
                }
            }
            self.emit(id, Value::Choice(key));
            self.content_cache = None;
        }
        // The picker's modal loop may have run the owner's handler while this
        // state was busy (it then drained nothing); notify again.
        if !self.changes.is_empty() {
            PostMessageW(self.owner, self.message, 0, 0);
        }
        InvalidateRect(self.hwnd, null(), 0);
        true
    }
    /// Sets slider `id` from pointer x (window DIPs).
    unsafe fn slide(&mut self, id: u32, x: f32) {
        let Some(rail) = self
            .hits
            .iter()
            .find(|h| h.target == Target::Slider(id))
            .map(|h| h.rect)
        else {
            return;
        };
        let pad = controls::SLIDER_HIT_PAD;
        let ratio = ((x - rail[0] - pad) / (rail[2] - rail[0] - pad * 2.).max(1.)).clamp(0., 1.);
        self.set_slider(id, |_, min, max| min + ratio * (max - min));
    }
    /// Nudges slider `id` by `step` (keyboard arrows).
    unsafe fn step_slider(&mut self, id: u32, step: f32) {
        let mut change = None;
        for row in &mut self.rows {
            if let Row::Slider {
                id: key,
                value,
                min,
                max,
                ..
            } = row
            {
                if *key == id {
                    *value = (*value + step).clamp(*min, *max);
                    change = Some(*value);
                }
            }
        }
        if let Some(v) = change {
            self.emit(id, Value::Number(v));
            self.content_cache = None;
        }
        InvalidateRect(self.hwnd, null(), 0);
    }
    /// Rounds `target(value, min, max)` into range and emits it when it changed.
    unsafe fn set_slider(&mut self, id: u32, target: impl Fn(f32, f32, f32) -> f32) {
        let mut change = None;
        for row in &mut self.rows {
            if let Row::Slider {
                id: key,
                value,
                min,
                max,
                ..
            } = row
            {
                if *key == id && min.is_finite() && max.is_finite() && *max > *min {
                    let next = target(*value, *min, *max).round().clamp(*min, *max);
                    if (*value - next).abs() > f32::EPSILON {
                        *value = next;
                        change = Some(next);
                    }
                }
            }
        }
        if let Some(value) = change {
            self.emit(id, Value::Number(value));
            self.content_cache = None;
            InvalidateRect(self.hwnd, null(), 0);
        }
    }
    unsafe fn hit(&self, p: POINT) -> Option<Target> {
        let p = [p.x as f32 / self.dpi, p.y as f32 / self.dpi];
        self.hits
            .iter()
            .find(|h| input::inside(h.rect, p))
            .map(|h| h.target)
    }
}

/// Pixel snapshot guard for refactors. Inactive unless `LUMEN_SETTINGS_SNAPSHOTS`
/// names a directory: missing snapshots are recorded, existing ones must match byte-for-byte
/// (a mismatch writes `<name>.new.raw` beside the baseline and fails).
#[cfg(test)]
pub(crate) fn snapshot_check(name: &str, width: u32, height: u32, pixels: &[u8]) {
    if let Some(dir) = std::env::var_os("LUMEN_SETTINGS_PNG") {
        // Premultiplied BGRA → straight RGBA for human review.
        let mut rgba = pixels.to_vec();
        for p in rgba.chunks_exact_mut(4) {
            p.swap(0, 2);
            if p[3] > 0 {
                for c in 0..3 {
                    p[c] = (p[c] as u32 * 255 / p[3] as u32).min(255) as u8;
                }
            }
        }
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        image::save_buffer(dir.join(format!("{name}.png")), &rgba, width, height, image::ColorType::Rgba8)
            .unwrap();
    }
    let Some(dir) = std::env::var_os("LUMEN_SETTINGS_SNAPSHOTS") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.raw"));
    let mut data = Vec::with_capacity(pixels.len() + 8);
    data.extend(width.to_le_bytes());
    data.extend(height.to_le_bytes());
    data.extend_from_slice(pixels);
    if path.exists() {
        if std::fs::read(&path).unwrap() != data {
            std::fs::write(dir.join(format!("{name}.new.raw")), &data).unwrap();
            panic!("settings snapshot `{name}` changed");
        }
    } else {
        std::fs::write(&path, &data).unwrap();
    }
}

#[cfg(test)]
mod tests;
