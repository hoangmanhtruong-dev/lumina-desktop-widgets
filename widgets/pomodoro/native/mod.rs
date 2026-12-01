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
        use crate::locale::tr;
        use crate::settings_ui::{Choice, Row};
        let rows = vec![
            Row::slider(1, tr("Opacity", "Độ đậm nền"), self.config.opacity, 0., 100., "%"),
            Row::choices(2, tr("Palette", "Bảng màu"), &self.config.palette, crate::settings_ui::palette_choices()),
            Row::templates(
                3,
                tr("Pomodoro style", "Mẫu Pomodoro"),
                &self.config.design,
                vec![
                    Choice::new("standard", tr("Standard", "Tiêu chuẩn"), None),
                    Choice::new("compact", tr("Compact", "Thu gọn"), None),
                    Choice::new("chrono-ring", tr("Chrono Ring", "Vòng cung Focus"), None),
                    Choice::new("flip-studio", tr("Flip Studio", "Thẻ lật 3D"), None),
                    Choice::new("minimal-zen", tr("Minimal Zen", "Thiền tối giản"), None),
                    Choice::new("bento-stats", tr("Productivity Bento", "Bảng năng suất"), None),
                ],
                crate::widget_templates::Preview::Timer,
            ),
        ];
        if let Some(settings) = &mut self.settings {
            settings.set_rows(rows);
            settings.show();
            return;
        }
        match crate::settings_ui::Host::create(
            self.hwnd,
            tr("Pomodoro settings", "Cài đặt Pomodoro"),
            tr("Appearance", "Giao diện"),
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
            match (change.id, change.value) {
                (1, crate::settings_ui::Value::Number(v)) => {
                    self.config.opacity = v.clamp(0., 100.);
                }
                (2, crate::settings_ui::Value::Choice(v)) => {
                    self.config.palette = v;
                    backdrop_changed = true;
                }
                (3, crate::settings_ui::Value::Choice(v))
                    if model::DESIGNS.contains(&v.as_str()) =>
                {
                    if crate::store_pro::template_available(
                        crate::widget_templates::Preview::Timer,
                        &v,
                    ) {
                        self.config.design = v;
                    }
                }
                _ => {}
            }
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

        let batch = render::AlphaBatch::new(frame.dc, self.dpi);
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
        drop(batch);

        frame.present(self.hwnd);
        self.frame = Some(frame);
    }

    fn content_scale(&self, w: f32, h: f32) -> f32 {
        let fit = crate::geometry::widget_content_scale(w, h, CONTENT_WIDTH, CONTENT_BOTTOM);
        if self.config.design == "compact" {
            fit.min(0.86)
        } else {
            fit
        }
    }

    fn mode_accent(&self) -> u32 {
        match self.mode {
            TimerMode::Focus => 0x4444ef,      // BGR Coral Red
            TimerMode::ShortBreak => 0x81b910, // BGR Emerald
            TimerMode::LongBreak => 0xd4b606,  // BGR Cyan
        }
    }

    fn paint_content(&self, c: &Canvas, w: f32) {
        let left = 16.;
        let right = w - 16.;
        let y0 = crate::geometry::WIDGET_CONTENT_TOP;
        let mins = self.time_left_secs / 60;
        let secs = self.time_left_secs % 60;
        let time_str = format!("{:02}:{:02}", mins, secs);
        let progress = if self.total_secs > 0 {
            ((self.total_secs - self.time_left_secs) as f32 / self.total_secs as f32).clamp(0., 1.)
        } else {
            0.
        };
        let accent_col = self.mode_accent();

        // 1. Mode Switcher Bar (shared hit targets across all styles)
        let bar_w = right - left;
        let pill_w = (bar_w - 8.) / 3.0;
        let modes = [TimerMode::Focus, TimerMode::ShortBreak, TimerMode::LongBreak];
        for (i, &m) in modes.iter().enumerate() {
            let px = left + i as f32 * (pill_w + 4.);
            let r = [px, y0, px + pill_w, y0 + 24.];
            let active = self.mode == m;
            c.round(r, 12., if active { accent_col } else { self.ink }, if active { 225 } else { 24 }, false, false);
            c.text(m.label(), [r[0], r[1] + 3., r[2], r[3]], 10., active, if active { 0xffffff } else { self.muted }, 1);
        }

        // 2. Style-specific Hero Body (y = 80 .. 138)
        let y = y0 + 34.;
        match self.config.design.as_str() {
            "chrono-ring" => {
                // Pro Style 1: Chrono Ring · Pro (Apple Watch / iOS Focus glowing arc + session dots)
                let cx = w * 0.5;
                let cy = y + 26.;
                let rad = 32.;
                c.round([cx - rad, cy - rad, cx + rad, cy + rad], rad, self.ink, 28, true, false);
                // Segmented glowing progress ring
                let segs = 36;
                let lit = ((progress * segs as f32).round() as usize).max(if self.running { 2 } else { 0 });
                for i in 0..lit.min(segs) {
                    let a0 = -std::f32::consts::FRAC_PI_2 + i as f32 / segs as f32 * std::f32::consts::TAU;
                    let a1 = -std::f32::consts::FRAC_PI_2 + (i + 1) as f32 / segs as f32 * std::f32::consts::TAU;
                    c.line(
                        &[
                            (cx + a0.cos() * rad, cy + a0.sin() * rad),
                            (cx + a1.cos() * rad, cy + a1.sin() * rad),
                        ],
                        accent_col,
                        245,
                        3.4,
                    );
                }
                c.text_weighted(&time_str, [cx - 38., cy - 12., cx + 38., cy + 12.], 19., 700, self.ink, 1);
                // 4 session beads on left/right
                for d in 0..4u32 {
                    let bx = cx - 64. + (if d < 2 { d as f32 * 11. } else { 112. + (d - 2) as f32 * 11. });
                    let done = d < (self.config.completed_sessions % 4).max(if self.config.completed_sessions > 0 { 1 } else { 0 });
                    c.round([bx, cy - 3.5, bx + 7., cy + 3.5], 3.5, if done { accent_col } else { self.ink }, if done { 235 } else { 38 }, false, false);
                }
            }
            "flip-studio" => {
                // Pro Style 2: Flip Studio · Pro (3D mechanical split-flap cards)
                crate::widget_templates::clock_face(c, [left + 12., y + 2., right - 12., y + 48.], "ocean", mins as u16, secs as u16, None);
                let pb = [left + 20., y + 52., right - 20., y + 57.];
                c.round(pb, 2.5, self.ink, 32, false, false);
                let fw = (pb[2] - pb[0]) * progress;
                if fw > 2. {
                    c.round([pb[0], pb[1], pb[0] + fw, pb[3]], 2.5, accent_col, 240, false, false);
                }
            }
            "minimal-zen" => {
                // Pro Style 3: Minimal Zen · Pro (Ultra-clean aesthetic giant numerals + breathing halo bar)
                c.text_monospace(&time_str, [left, y, right, y + 44.], 36., false, self.ink, 1);
                let bar_w = (right - left) * 0.72;
                let bx0 = (w - bar_w) * 0.5;
                c.round([bx0, y + 48., bx0 + bar_w, y + 51.], 1.5, self.ink, 30, false, false);
                let fw = bar_w * progress.max(0.06);
                c.round([bx0, y + 47.5, bx0 + fw, y + 51.5], 2.0, accent_col, 245, false, false);
            }
            "bento-stats" => {
                // Pro Style 4: Productivity Bento · Pro (Timer card + Daily focus stats tile)
                let mid = left + (right - left) * 0.62;
                c.round([left, y, mid - 4., y + 54.], 12., self.ink, 22, false, false);
                c.text_weighted(&time_str, [left + 4., y + 8., mid - 8., y + 36.], 24., 700, self.ink, 1);
                let pb = [left + 10., y + 42., mid - 14., y + 47.];
                c.round(pb, 2.5, self.ink, 34, false, false);
                let fw = (pb[2] - pb[0]) * progress;
                if fw > 2. {
                    c.round([pb[0], pb[1], pb[0] + fw, pb[3]], 2.5, accent_col, 240, false, false);
                }
                c.round([mid + 4., y, right, y + 54.], 12., accent_col, 42, false, false);
                let mins_today = self.config.completed_sessions * self.config.focus_duration_mins;
                c.text_weighted(&format!("{}m", mins_today), [mid + 6., y + 8., right - 2., y + 30.], 16., 700, self.ink, 1);
                c.text(
                    &format!("{} {}", self.config.completed_sessions, crate::locale::tr("sessions", "phiên")),
                    [mid + 6., y + 32., right - 2., y + 48.],
                    9.5,
                    false,
                    self.muted,
                    1,
                );
            }
            _ => {
                // Free Styles: Standard & Compact
                c.text(&time_str, [left, y, right, y + 42.], 34., true, self.ink, 1);
                let pb = [left + 20., y + 44., right - 20., y + 50.];
                c.round(pb, 3., 0xffffff, 30, false, false);
                let fill_w = (pb[2] - pb[0]) * progress;
                if fill_w > 2. {
                    c.round([pb[0], pb[1], pb[0] + fill_w, pb[3]], 3., accent_col, 240, false, false);
                }
            }
        }

        // 3. Interactive Control Buttons (y = 142 .. 172)
        let btn_y = y0 + 96.;
        let cx = w * 0.5;
        let reset_rect = [cx - 65., btn_y, cx - 35., btn_y + 30.];
        c.round(reset_rect, 15., self.ink, 32, false, false);
        c.text("↺", [reset_rect[0], reset_rect[1] + 4., reset_rect[2], reset_rect[3]], 15., true, self.ink, 1);

        let play_rect = [cx - 22., btn_y - 2., cx + 22., btn_y + 32.];
        let play_col = if self.running { 0x4444ef } else { 0x5ec522 };
        c.round(play_rect, 17., play_col, 232, false, false);
        let play_icon = if self.running { "❚❚" } else { "▶" };
        c.text(play_icon, [play_rect[0], play_rect[1] + 6., play_rect[2], play_rect[3]], 13., true, 0xffffff, 1);

        let skip_rect = [cx + 35., btn_y, cx + 65., btn_y + 30.];
        c.round(skip_rect, 15., self.ink, 32, false, false);
        c.text("⏭", [skip_rect[0], skip_rect[1] + 4., skip_rect[2], skip_rect[3]], 13., true, self.ink, 1);

        // 4. Session badge
        let badge_str = format!(
            "🔥 {} {}",
            self.config.completed_sessions,
            crate::locale::tr("sessions focused today", "phiên tập trung hôm nay")
        );
        c.text(&badge_str, [left, btn_y + 36., right, btn_y + 52.], 10., false, self.muted, 1);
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
        WM_DISPLAYCHANGE => {
            s.key.clear();
            s.glass.borrow_mut().refresh_async(hwnd, WALLPAPER_READY);
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_SETTINGCHANGE => {
            // Ignore SPI_SETWORKAREA (0x002F) broadcasts when toggling Windows Taskbar!
            if wp != SPI_SETWORKAREA as usize {
                s.key.clear();
                s.glass.borrow_mut().refresh_async(hwnd, WALLPAPER_READY);
                InvalidateRect(hwnd, null(), 0);
            }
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
