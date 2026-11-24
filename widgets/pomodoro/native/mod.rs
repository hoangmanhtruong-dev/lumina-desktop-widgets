pub(crate) mod model;
pub(crate) mod package;

use crate::{
    compositor::{Buffer, WindowShadow},
    glass::Glass,
    model::wide,
    render::{self, Canvas},
};
use model::{Config, TimerMode};
use std::{
    cell::RefCell,
    mem::{size_of, zeroed},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    rc::Rc,
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        HiDpi::*,
        Input::KeyboardAndMouse::{ReleaseCapture, SetCapture},
        WindowsAndMessaging::*,
    },
};

extern "system" {
    fn MessageBeep(utype: u32) -> BOOL;
}

const TIMER_TICK: usize = 1;
const WALLPAPER_READY: u32 = WM_APP + 67;
const CONTENT_WIDTH: f32 = 245.;
const CONTENT_BOTTOM: f32 = 192.;
const TIMER_SAVE_SETTINGS: usize = 99;
const SETTINGS_CHANGED: u32 = WM_APP + 69;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Mode(TimerMode),
    ToggleRunning,
    Reset,
    Skip,
}

pub struct Host {
    state: Box<RefCell<State>>,
    /// Window handle, readable while State is borrowed: the dock may ask for it
    /// from a message that arrives during this widget's own paint/show.
    hwnd: HWND,
}

struct State {
    hwnd: HWND,
    root: PathBuf,
    config: Config,
    glass: Rc<RefCell<Glass>>,
    dpi: f32,
    inspect: bool,
    moving: bool,
    resizing: bool,
    frame: Option<Buffer>,
    background: Option<Buffer>,
    key: String,
    shadow: Option<WindowShadow>,
    ink: u32,
    muted: u32,
    mode: TimerMode,
    running: bool,
    time_left_secs: u32,
    total_secs: u32,
    settings: Option<crate::settings_ui::Host>,
    pressed_header: Option<crate::settings_ui::HeaderAction>,
    pressed_action: Option<Action>,
}

pub fn should_open(root: &Path) -> bool {
    Config::load(root).map(|c| c.open).unwrap_or(false)
}

impl Host {
    pub unsafe fn create(
        root: &Path,
        glass: Rc<RefCell<Glass>>,
        inspect: bool,
        smoke: bool,
    ) -> Result<Self, String> {
        let config = Config::load(root)?;
        let class = wide("LumenNativePomodoroWindow");
        let instance = GetModuleHandleW(null());
        let wc = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class.as_ptr(),
            ..zeroed()
        };
        if RegisterClassW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            return Err(std::io::Error::last_os_error().to_string());
        }

        let dpi = GetDpiForSystem() as f32 / 96.;
        let size = std::array::from_fn::<_, 2, _>(|i| {
            (config.size[i].max(crate::geometry::WIDGET_MIN[i]) as f32 * dpi).round() as i32
        });
        let mut work: RECT = zeroed();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut work as *mut _ as _, 0);
        let pos = config.position.unwrap_or([work.right - size[0] - 32, work.top + 530]);

        let bounds = RECT {
            left: pos[0],
            top: pos[1],
            right: pos[0] + size[0],
            bottom: pos[1] + size[1],
        };
        let monitor = MonitorFromRect(&bounds, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(monitor, &mut info);
        let x = bounds.left.clamp(info.rcWork.left, (info.rcWork.right - size[0]).max(info.rcWork.left));
        let y = bounds.top.clamp(info.rcWork.top, (info.rcWork.bottom - size[1]).max(info.rcWork.top));

        let initial_secs = config.focus_duration_mins * 60;
        let mut state = Box::new(RefCell::new(State {
            hwnd: null_mut(),
            root: root.to_path_buf(),
            config,
            glass: glass.clone(),
            dpi,
            inspect,
            moving: false,
            resizing: false,
            frame: None,
            background: None,
            key: String::new(),
            shadow: None,
            ink: 0xffffff,
            muted: 0xa0a0a0,
            mode: TimerMode::Focus,
            running: false,
            time_left_secs: initial_secs,
            total_secs: initial_secs,
            settings: None,
            pressed_header: None,
            pressed_action: None,
        }));

        let ex_style = crate::gpu::window_ex_style()
            | if inspect {
                WS_EX_APPWINDOW
            } else {
                WS_EX_TOOLWINDOW
            };

        let hwnd = CreateWindowExW(
            ex_style,
            class.as_ptr(),
            wide("Lumina Desktop Widgets · Focus").as_ptr(),
            WS_POPUP,
            x,
            y,
            size[0],
            size[1],
            null_mut(),
            null_mut(),
            instance,
            &mut *state as *mut _ as _,
        );

        if hwnd.is_null() {
            return Err(std::io::Error::last_os_error().to_string());
        }

        SetWindowTextW(hwnd, wide("Lumina Desktop Widgets · Focus").as_ptr());
        {
            let mut s = state.borrow_mut();
            s.hwnd = hwnd;
            s.dpi = GetDpiForWindow(hwnd) as f32 / 96.;
            if !smoke {
                s.glass.borrow_mut().refresh_async(hwnd, WALLPAPER_READY);
            }
        }

        let hwnd = state.borrow().hwnd;
        Ok(Self { state, hwnd })
    }

    pub unsafe fn show(&mut self) {
        let hwnd = self.hwnd;
        {
            let mut s = self.state.borrow_mut();
            s.config.open = true;
            if s.shadow.is_none() {
                s.shadow = WindowShadow::new(hwnd);
            }
            s.save();
        }
        ShowWindow(
            hwnd,
            if self.state.borrow().inspect {
                SW_SHOW
            } else {
                SW_SHOWNOACTIVATE
            },
        );
        InvalidateRect(hwnd, null(), 0);
    }

    pub unsafe fn hide(&mut self) {
        let hwnd = self.hwnd;
        KillTimer(hwnd, TIMER_TICK);
        ShowWindow(hwnd, SW_HIDE);
        let mut s = self.state.borrow_mut();
        s.running = false;
        s.config.open = false;
        s.shadow = None;
        s.save();
    }

    pub unsafe fn is_visible(&self) -> bool {
        IsWindowVisible(self.hwnd) != 0
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub unsafe fn apply_common(&mut self, opacity: Option<f32>, floating: Option<bool>) {
        let mut s = self.state.borrow_mut();
        if let Some(op) = opacity {
            s.config.opacity = op;
        }
        if let Some(fl) = floating {
            s.config.floating = fl;
        }
        s.save();
        InvalidateRect(s.hwnd, null(), 0);
    }

    pub unsafe fn refresh(&mut self) {
        let mut s = self.state.borrow_mut();
        s.glass.borrow_mut().refresh();
        s.key.clear();
        if IsWindowVisible(s.hwnd) != 0 {
            InvalidateRect(s.hwnd, null(), 0);
        }
    }

    pub unsafe fn show_settings(&mut self) {
        self.state.borrow_mut().open_settings();
    }
}

impl State {
    unsafe fn open_settings(&mut self) {
        let rows = crate::settings_ui::appearance_rows(
            self.config.opacity,
            &self.config.palette,
            self.config.template,
            crate::widget_templates::Preview::Timer,
            crate::locale::tr("Split display", "Hiển thị tách đôi"),
        );
        if let Some(settings) = &mut self.settings {
            settings.set_rows(rows);
            settings.show();
            return;
        }
        match crate::settings_ui::Host::create(
            self.hwnd,
            crate::locale::tr("Pomodoro settings", "Cài đặt Pomodoro"),
            crate::locale::tr("Appearance", "Giao diện"),
            self.glass.clone(),
            rows,
            SETTINGS_CHANGED,
        ) {
            Ok(mut settings) => {
                settings.show();
                self.settings = Some(settings);
            }
            Err(error) => crate::logger::error("pomodoro", error),
        }
    }

    unsafe fn apply_settings(&mut self) {
        let Some(settings) = &mut self.settings else {
            return;
        };
        let changes = settings.take_changes();
        if changes.is_empty() {
            return;
        }
        let mut backdrop_changed = false;
        for change in changes {
            backdrop_changed |= crate::settings_ui::apply_appearance(
                change,
                &mut self.config.opacity,
                &mut self.config.palette,
                &mut self.config.template,
            );
        }
        if backdrop_changed {
            self.key.clear();
        }
        SetTimer(self.hwnd, TIMER_SAVE_SETTINGS, 180, None);
        InvalidateRect(self.hwnd, null(), 0);
    }

    fn dimensions(&self) -> (f32, f32) {
        unsafe {
            let mut r = zeroed();
            GetClientRect(self.hwnd, &mut r);
            (r.right as f32 / self.dpi, r.bottom as f32 / self.dpi)
        }
    }

    fn surface_color(&self) -> u32 {
        crate::surface::color(&self.config.palette, self.glass.borrow().wallpaper_accent())
    }

    unsafe fn draw_frost(&self, dc: HDC, width: i32, height: i32) {
        self.glass.borrow().draw_blended(
            dc,
            self.hwnd,
            width,
            height,
            (self.config.frost_strength * 2.55).round() as u8,
        );
    }

    fn background_key(&self) -> String {
        let (w, h) = self.dimensions();
        format!(
            "{}:{}:{}:{}:{:.1}:{:.1}",
            self.config.palette,
            w as i32,
            h as i32,
            crate::glass::frosted_glass(),
            self.config.blur,
            self.config.tint
        )
    }

    unsafe fn paint(&mut self) {
        let mut r = zeroed();
        GetClientRect(self.hwnd, &mut r);
        if r.right <= 0 || r.bottom <= 0 {
            return;
        }
        crate::fusion::prepare(self.hwnd, 28.);
        let Some(mut frame) = self
            .frame
            .take()
            .filter(|b| b.matches_geometry(r.right, r.bottom, self.dpi, 28.))
            .or_else(|| Buffer::new(r.right, r.bottom, self.dpi, 28.))
        else {
            return;
        };

        let (w, h) = self.dimensions();
        let fused = crate::fusion::fused(self.hwnd);
        let pane = if fused { [0., 0., w, h] } else { [4., 4., w - 4., h - 4.] };
        let radius = if fused { 0. } else { 28. };
        let key = self.background_key();
        let reusable = self
            .background
            .as_ref()
            .is_some_and(|b| b.width == r.right && b.height == r.bottom && b.dpi == self.dpi);

        if !reusable || key != self.key {
            let brush = CreateSolidBrush(self.surface_color());
            FillRect(frame.dc, &r, brush);
            DeleteObject(brush);

            if crate::glass::frosted_glass() && self.glass.borrow().available() {
                self.draw_frost(frame.dc, r.right, r.bottom);
            }

            let light = crate::accent::light(self.surface_color());
            let tint = self.config.tint;
            {
                let c = Canvas::new(frame.dc, self.dpi);
                if !crate::surface::managed(&self.config.palette) {
                    c.round(
                        pane,
                        radius,
                        self.surface_color(),
                        (tint * 2.55).round() as u8,
                        false,
                        false,
                    );
                }
                crate::surface::paint(&c, pane, &self.config.palette, tint / 100.);
                c.coating(pane, radius);
                c.draw_pane_overlay(
                    [r.right as u32, r.bottom as u32],
                    self.dpi,
                    tint / 100.,
                    light,
                    [0., 0., w, h],
                );
                c.widget_corner_reflection_for(self.hwnd, pane, radius, light);
            }
            frame.bevel_for(self.hwnd);
            let l = crate::contrast::sample(frame.dc, self.dpi, [20., 20., w - 20., h - 20.]);
            (self.ink, self.muted) = crate::contrast::inks(l, None);

            let Some(bg) = self
                .background
                .take()
                .filter(|b| b.width == r.right && b.height == r.bottom && b.dpi == self.dpi)
                .or_else(|| Buffer::plain(r.right, r.bottom, self.dpi))
            else {
                return;
            };
            bg.copy_from(frame.dc);
            self.background = Some(bg);
            self.key = key;
        } else {
            frame.copy_from(self.background.as_ref().unwrap().dc);
        }

        let _batch = render::AlphaBatch::new(frame.dc, self.dpi);
        frame.background_alpha_for(self.hwnd, (self.config.opacity * 2.55).round() as u8);

        // Content
        {
            let scale = self.content_scale(w, h);
            let c = Canvas::new(frame.dc, self.dpi);
            if scale < 1. {
                c.transform_about([0., crate::geometry::WIDGET_CONTENT_TOP], scale, 0.);
            }
            self.paint_content(&c, w / scale);
        }
        {
            crate::settings_ui::draw_widget_header(
                frame.dc,
                self.hwnd,
                self.dpi,
                w,
                "Focus & Pomodoro",
                self.ink,
                None,
                self.pressed_header,
            );
        }

        frame.present(self.hwnd);
        self.frame = Some(frame);
    }

    fn content_scale(&self, w: f32, h: f32) -> f32 {
        self.config
            .template
            .scale(crate::geometry::widget_content_scale(w, h, CONTENT_WIDTH, CONTENT_BOTTOM))
    }

    fn paint_content(&self, c: &Canvas, w: f32) {
        let left = 16.;
        let right = w - 16.;
        let mut y = crate::geometry::WIDGET_CONTENT_TOP;

        // 1. Mode Switcher Bar
        let bar_w = right - left;
        let pill_w = (bar_w - 8.) / 3.0;
        let modes = [TimerMode::Focus, TimerMode::ShortBreak, TimerMode::LongBreak];
        for (i, &m) in modes.iter().enumerate() {
            let px = left + i as f32 * (pill_w + 4.);
            let r = [px, y, px + pill_w, y + 24.];
            let active = self.mode == m;
            let bg_color = if active { 0xef4444 } else { 0x000000 };
            let bg_alpha = if active { 220 } else { 35 };
            c.round(r, 12., bg_color, bg_alpha, false, false);
            let text_color = if active { 0xffffff } else { self.muted };
            c.text(m.label(), [r[0], r[1] + 3., r[2], r[3]], 10., active, text_color, 1);
        }
        y += 34.;

        // 2. Large Digital Timer
        let mins = self.time_left_secs / 60;
        let secs = self.time_left_secs % 60;
        let time_str = format!("{:02}:{:02}", mins, secs);
        if self.config.template == crate::settings_ui::WidgetTemplate::Dashboard {
            crate::widget_templates::clock_face(c, [left, y, right, y + 42.], "flip-light", mins as u16, secs as u16, None);
        } else {
            c.text(&time_str, [left, y, right, y + 42.], 34., true, self.ink, 1);
        }
        y += 44.;

        // 3. Progress bar
        let pb = [left + 20., y, right - 20., y + 6.];
        c.round(pb, 3., 0xffffff, 30, false, false);
        let progress = if self.total_secs > 0 {
            (self.total_secs - self.time_left_secs) as f32 / self.total_secs as f32
        } else {
            0.
        };
        let fill_w = (pb[2] - pb[0]) * progress.clamp(0., 1.);
        if fill_w > 2. {
            let accent_col = match self.mode {
                TimerMode::Focus => 0xef4444,
                TimerMode::ShortBreak => 0x10b981,
                TimerMode::LongBreak => 0x06b6d4,
            };
            c.round([pb[0], pb[1], pb[0] + fill_w, pb[3]], 3., accent_col, 240, false, false);
        }
        y += 18.;

        // 4. Interactive Control Buttons
        let cx = w * 0.5;

        // Reset Button (Left)
        let reset_rect = [cx - 65., y, cx - 35., y + 30.];
        c.round(reset_rect, 15., 0x000000, 40, false, false);
        c.text("↺", [reset_rect[0], reset_rect[1] + 4., reset_rect[2], reset_rect[3]], 15., true, self.ink, 1);

        // Play/Pause Button (Center)
        let play_rect = [cx - 22., y - 2., cx + 22., y + 32.];
        let play_col = if self.running { 0xef4444 } else { 0x22c55e };
        c.round(play_rect, 17., play_col, 220, false, false);
        let play_icon = if self.running { "❚❚" } else { "▶" };
        c.text(play_icon, [play_rect[0], play_rect[1] + 6., play_rect[2], play_rect[3]], 13., true, 0xffffff, 1);

        // Skip Button (Right)
        let skip_rect = [cx + 35., y, cx + 65., y + 30.];
        c.round(skip_rect, 15., 0x000000, 40, false, false);
        c.text("⏭", [skip_rect[0], skip_rect[1] + 4., skip_rect[2], skip_rect[3]], 13., true, self.ink, 1);

        y += 38.;

        // 5. Session badge
        let badge_str = format!("🔥 {} sessions focused today", self.config.completed_sessions);
        c.text(&badge_str, [left, y, right, y + 16.], 10., false, self.muted, 1);
    }

    fn set_mode(&mut self, m: TimerMode) {
        self.mode = m;
        self.running = false;
        let mins = match m {
            TimerMode::Focus => self.config.focus_duration_mins,
            TimerMode::ShortBreak => self.config.short_break_mins,
            TimerMode::LongBreak => self.config.long_break_mins,
        };
        self.total_secs = mins * 60;
        self.time_left_secs = self.total_secs;
        unsafe {
            KillTimer(self.hwnd, TIMER_TICK);
            InvalidateRect(self.hwnd, null(), 0);
        }
    }

    fn toggle_running(&mut self) {
        self.running = !self.running;
        unsafe {
            if self.running {
                SetTimer(self.hwnd, TIMER_TICK, 1000, None);
            } else {
                KillTimer(self.hwnd, TIMER_TICK);
            }
            InvalidateRect(self.hwnd, null(), 0);
        }
    }

    fn skip(&mut self) {
        match self.mode {
            TimerMode::Focus => self.set_mode(TimerMode::ShortBreak),
            TimerMode::ShortBreak => self.set_mode(TimerMode::Focus),
            TimerMode::LongBreak => self.set_mode(TimerMode::Focus),
        }
    }

    fn save(&self) {
        self.config.save(&self.root).ok();
    }

    fn hit_action(&self, x: f32, y: f32) -> Option<Action> {
        let (w, h) = self.dimensions();
        let scale = self.content_scale(w, h);
        let top = crate::geometry::WIDGET_CONTENT_TOP;
        let (x, y, w) = (x / scale, top + (y - top) / scale, w / scale);
        let left = 16.;
        let right = w - 16.;

        // Mode switch pills (y: 46 .. 70)
        if y >= 46. && y <= 70. {
            let bar_w = right - left;
            let pill_w = (bar_w - 8.) / 3.0;
            if x >= left && x <= left + pill_w {
                return Some(Action::Mode(TimerMode::Focus));
            } else if x >= left + pill_w + 4. && x <= left + 2. * pill_w + 4. {
                return Some(Action::Mode(TimerMode::ShortBreak));
            } else if x >= left + (pill_w + 4.) * 2. && x <= right {
                return Some(Action::Mode(TimerMode::LongBreak));
            }
        }

        // Control buttons (y: 138 .. 172)
        let cx = w * 0.5;
        let btn_y = 142.;
        if y >= btn_y - 4. && y <= btn_y + 36. {
            if x >= cx - 65. && x <= cx - 35. {
                return Some(Action::Reset);
            } else if x >= cx - 24. && x <= cx + 24. {
                return Some(Action::ToggleRunning);
            } else if x >= cx + 35. && x <= cx + 65. {
                return Some(Action::Skip);
            }
        }

        None
    }

    fn hit_header(&self, x: f32, y: f32) -> Option<crate::settings_ui::HeaderAction> {
        let (w, _) = self.dimensions();
        for (action, r) in crate::settings_ui::widget_header_hits(w) {
            if x >= r[0] && x <= r[2] && y >= r[1] && y <= r[3] {
                return Some(action);
            }
        }
        None
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = &*(lp as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return 1;
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut RefCell<State>;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    let Ok(mut s_guard) = (*ptr).try_borrow_mut() else {
        return DefWindowProcW(hwnd, msg, wp, lp);
    };
    let s = &mut *s_guard;

    match msg {
        WM_NCDESTROY => {
            drop(s_guard);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_PAINT => {
            let mut ps = zeroed();
            BeginPaint(hwnd, &mut ps);
            if IsWindowVisible(hwnd) != 0 {
                s.paint();
            }
            EndPaint(hwnd, &ps);
            0
        }
        WM_ERASEBKGND => 1,
        WM_TIMER if wp == TIMER_SAVE_SETTINGS => {
            KillTimer(hwnd, TIMER_SAVE_SETTINGS);
            s.save();
            0
        }
        SETTINGS_CHANGED => {
            s.apply_settings();
            0
        }
        WM_TIMER if wp == TIMER_TICK => {
            if s.running && s.time_left_secs > 0 {
                s.time_left_secs -= 1;
                if s.time_left_secs == 0 {
                    s.running = false;
                    KillTimer(hwnd, TIMER_TICK);
                    MessageBeep(MB_ICONASTERISK);
                    if s.mode == TimerMode::Focus {
                        s.config.completed_sessions += 1;
                        s.save();
                        s.set_mode(TimerMode::ShortBreak);
                    } else {
                        s.set_mode(TimerMode::Focus);
                    }
                }
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        m if m == WALLPAPER_READY => {
            if s.glass.borrow_mut().finish_async() {
                s.key.clear();
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_DISPLAYCHANGE | WM_SETTINGCHANGE => {
            s.key.clear();
            s.glass.borrow_mut().refresh();
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_NCHITTEST => {
            let p = POINT {
                x: (lp as i32) & 0xffff,
                y: ((lp as i32) >> 16) & 0xffff,
            };
            let mut client_pt = p;
            ScreenToClient(hwnd, &mut client_pt);
            let (w, h) = s.dimensions();
            let cx = client_pt.x as f32 / s.dpi;
            let cy = client_pt.y as f32 / s.dpi;

            if crate::compositor::distance(cx, cy, w, h, 28., 4.) > 0. {
                return HTTRANSPARENT as isize;
            }
            if s.hit_header(cx, cy).is_some() || s.hit_action(cx, cy).is_some() {
                return HTCLIENT as isize;
            }
            let edge = crate::geometry::widget_edge(cx, cy, w, h);
            if edge != HTCLIENT {
                edge as isize
            } else {
                HTCAPTION as isize
            }
        }
        WM_LBUTTONDOWN => {
            let x = ((lp as i32) & 0xffff) as f32 / s.dpi;
            let y = (((lp as i32) >> 16) & 0xffff) as f32 / s.dpi;
            if let Some(action) = s.hit_header(x, y) {
                s.pressed_header = Some(action);
                SetCapture(hwnd);
                InvalidateRect(hwnd, null(), 0);
            } else if let Some(act) = s.hit_action(x, y) {
                s.pressed_action = Some(act);
                SetCapture(hwnd);
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_LBUTTONUP => {
            if let Some(action) = s.pressed_header.take() {
                ReleaseCapture();
                InvalidateRect(hwnd, null(), 0);
                let x = ((lp as i32) & 0xffff) as f32 / s.dpi;
                let y = (((lp as i32) >> 16) & 0xffff) as f32 / s.dpi;
                if s.hit_header(x, y) == Some(action) {
                    match action {
                        crate::settings_ui::HeaderAction::Settings => s.open_settings(),
                        crate::settings_ui::HeaderAction::Hide => {
                            ShowWindow(hwnd, SW_HIDE);
                            s.config.open = false;
                            s.shadow = None;
                            s.save();
                        }
                    }
                }
            } else if let Some(act) = s.pressed_action.take() {
                ReleaseCapture();
                let x = ((lp as i32) & 0xffff) as f32 / s.dpi;
                let y = (((lp as i32) >> 16) & 0xffff) as f32 / s.dpi;
                if s.hit_action(x, y) == Some(act) {
                    match act {
                        Action::Mode(m) => s.set_mode(m),
                        Action::ToggleRunning => s.toggle_running(),
                        Action::Reset => {
                            let m = s.mode;
                            s.set_mode(m);
                        }
                        Action::Skip => s.skip(),
                    }
                }
            }
            0
        }
        WM_GETMINMAXINFO => {
            let limits = &mut *(lp as *mut MINMAXINFO);
            limits.ptMinTrackSize = POINT {
                x: (crate::geometry::WIDGET_MIN[0] as f32 * s.dpi).ceil() as i32,
                y: (crate::geometry::WIDGET_MIN[1] as f32 * s.dpi).ceil() as i32,
            };
            0
        }
        WM_SIZE => {
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_ENTERSIZEMOVE => {
            crate::widget_interaction::enter_size_move(&mut s.moving);
            0
        }
        WM_EXITSIZEMOVE | crate::layouts::SAVE_POSITION => {
            if msg == WM_EXITSIZEMOVE {
                crate::widget_interaction::exit_size_move(hwnd, &mut s.moving, &mut s.resizing);
            }
            let mut r = zeroed();
            GetWindowRect(hwnd, &mut r);
            s.config.position = Some([r.left, r.top]);
            let (w, h) = s.dimensions();
            s.config.size = [w.round() as i32, h.round() as i32];
            s.save();
            s.key.clear();
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_WINDOWPOSCHANGED => {
            crate::widget_interaction::on_window_pos_changed(
                &*(lp as *const WINDOWPOS),
                s.resizing,
                &mut s.shadow,
                GetDpiForWindow(hwnd) as f32 / 96.,
            );
            drop(s_guard);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_DPICHANGED => {
            s.dpi = GetDpiForWindow(hwnd) as f32 / 96.;
            s.key.clear();
            InvalidateRect(hwnd, null(), 0);
            0
        }
        _ => {
            // Default caption handling runs a nested move/resize message loop.
            drop(s_guard);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
    }
}
