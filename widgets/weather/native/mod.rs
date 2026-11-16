pub(crate) mod model;
pub(crate) mod package;

use crate::{
    compositor::{Buffer, WindowShadow},
    glass::Glass,
    model::wide,
    render::{self, Canvas},
};
use model::{Config, WeatherIcon, WeatherReport};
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

const TIMER_REFRESH: usize = 1;
const WALLPAPER_READY: u32 = WM_APP + 66;

pub struct Host {
    state: Box<RefCell<State>>,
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
    report: WeatherReport,
    pressed_header: Option<crate::settings_ui::HeaderAction>,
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
        let class = wide("LumenNativeWeatherWindow");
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
        let size = config.size.map(|v| (v as f32 * dpi).round() as i32);
        let mut work: RECT = zeroed();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut work as *mut _ as _, 0);
        let pos = config.position.unwrap_or([work.right - size[0] - 32, work.top + 300]);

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
            report: WeatherReport::default(),
            pressed_header: None,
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
            wide("LuminaDock · Weather").as_ptr(),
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

        SetWindowTextW(hwnd, wide("LuminaDock · Weather").as_ptr());
        {
            let mut s = state.borrow_mut();
            s.hwnd = hwnd;
            s.dpi = GetDpiForWindow(hwnd) as f32 / 96.;
            if !smoke {
                s.glass.borrow_mut().refresh_async(hwnd, WALLPAPER_READY);
            }
        }

        Ok(Self { state })
    }

    pub unsafe fn show(&mut self) {
        let hwnd = self.state.borrow().hwnd;
        {
            let mut s = self.state.borrow_mut();
            s.config.open = true;
            if s.shadow.is_none() {
                s.shadow = WindowShadow::new(hwnd);
            }
            s.save();
        }
        // Update weather periodically (10 minutes)
        SetTimer(hwnd, TIMER_REFRESH, 600_000, None);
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
        let hwnd = self.state.borrow().hwnd;
        KillTimer(hwnd, TIMER_REFRESH);
        ShowWindow(hwnd, SW_HIDE);
        let mut s = self.state.borrow_mut();
        s.config.open = false;
        s.shadow = None;
        s.save();
    }

    pub unsafe fn is_visible(&self) -> bool {
        IsWindowVisible(self.state.borrow().hwnd) != 0
    }

    pub fn hwnd(&self) -> HWND {
        self.state.borrow().hwnd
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

    pub unsafe fn tick(&mut self) {}
}

impl State {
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
            let c = Canvas::new(frame.dc, self.dpi);
            self.paint_content(&c, w, h);
            crate::settings_ui::draw_widget_header(
                frame.dc,
                self.hwnd,
                self.dpi,
                w,
                "Weather",
                self.ink,
                None,
                self.pressed_header,
            );
        }

        frame.present(self.hwnd);
        self.frame = Some(frame);
    }

    fn paint_content(&self, c: &Canvas, w: f32, _h: f32) {
        let left = 20.;
        let right = w - 20.;

        // 1. Current Weather Header
        let icon_x = left;
        let icon_y = 48.;
        self.draw_weather_icon(c, self.report.icon, icon_x, icon_y, 36.);

        let temp_disp = if self.config.use_fahrenheit {
            format!("{:.0}°F", self.report.temp_c * 1.8 + 32.)
        } else {
            format!("{:.0}°C", self.report.temp_c)
        };
        c.text(&temp_disp, [left + 46., icon_y - 2., left + 130., icon_y + 36.], 26., true, self.ink, 0);

        let loc_cond = format!("{} · {}", self.report.location, self.report.condition);
        c.text(&loc_cond, [left, icon_y + 40., right, icon_y + 56.], 12., true, self.ink, 0);

        // Stats pill
        let stat_str = format!("Humidity: {}%   Wind: {:.0} km/h", self.report.humidity, self.report.wind_kmh);
        c.text(&stat_str, [left, icon_y + 58., right, icon_y + 74.], 10., false, self.muted, 0);

        // 2. 3-Day Forecast Cards
        let forecast_y = icon_y + 82.;
        let card_w = (right - left - 12.) / 3.0;
        for (i, day) in self.report.forecast.iter().enumerate() {
            let cx = left + i as f32 * (card_w + 6.);
            let card_rect = [cx, forecast_y, cx + card_w, forecast_y + 60.];
            c.round(card_rect, 10., 0x000000, 30, false, false);

            // Day label
            c.text(&day.day_name, [cx, forecast_y + 4., cx + card_w, forecast_y + 18.], 10., true, self.ink, 1);

            // Mini weather icon
            self.draw_weather_icon(c, day.icon, cx + card_w * 0.5 - 9., forecast_y + 20., 18.);

            // High / Low temp
            let temp_str = format!("{}° / {}°", day.temp_high, day.temp_low);
            c.text(&temp_str, [cx, forecast_y + 42., cx + card_w, forecast_y + 56.], 10., false, self.muted, 1);
        }
    }

    fn draw_weather_icon(&self, c: &Canvas, icon: WeatherIcon, x: f32, y: f32, size: f32) {
        match icon {
            WeatherIcon::Sun => {
                c.round([x, y, x + size, y + size], size * 0.5, 0xfbbf24, 255, false, false);
            }
            WeatherIcon::SunCloud => {
                // Sun behind
                let sun_size = size * 0.65;
                c.round([x + size * 0.35, y, x + size * 0.35 + sun_size, y + sun_size], sun_size * 0.5, 0xfbbf24, 240, false, false);
                // Cloud in front
                let cy = y + size * 0.35;
                let ch = size * 0.65;
                c.round([x, cy, x + size * 0.85, cy + ch], ch * 0.45, 0xf1f5f9, 230, false, false);
            }
            WeatherIcon::Cloud => {
                c.round([x, y + size * 0.2, x + size, y + size * 0.9], size * 0.35, 0x94a3b8, 220, false, false);
            }
            WeatherIcon::Rain => {
                c.round([x, y + size * 0.1, x + size, y + size * 0.7], size * 0.3, 0x64748b, 220, false, false);
                let drop_pts1 = [(x + size * 0.3, y + size * 0.75), (x + size * 0.25, y + size * 0.95)];
                let drop_pts2 = [(x + size * 0.65, y + size * 0.75), (x + size * 0.6, y + size * 0.95)];
                c.line(&drop_pts1, 0x38bdf8, 200, 1.5);
                c.line(&drop_pts2, 0x38bdf8, 200, 1.5);
            }
            WeatherIcon::Thunder => {
                c.round([x, y + size * 0.1, x + size, y + size * 0.7], size * 0.3, 0x475569, 230, false, false);
                let bolt = [(x + size * 0.55, y + size * 0.65), (x + size * 0.4, y + size * 0.82), (x + size * 0.48, y + size * 0.98)];
                c.line(&bolt, 0xfacc15, 255, 2.0);
            }
            WeatherIcon::Snow => {
                c.round([x, y + size * 0.1, x + size, y + size * 0.7], size * 0.3, 0x94a3b8, 210, false, false);
                c.round([x + size * 0.3, y + size * 0.8, x + size * 0.4, y + size * 0.9], size * 0.05, 0xe2e8f0, 240, false, false);
                c.round([x + size * 0.6, y + size * 0.8, x + size * 0.7, y + size * 0.9], size * 0.05, 0xe2e8f0, 240, false, false);
            }
        }
    }

    fn save(&self) {
        self.config.save(&self.root).ok();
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
        WM_TIMER if wp == TIMER_REFRESH => {
            if IsWindowVisible(hwnd) != 0 {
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
            if s.hit_header(cx, cy).is_some() {
                return HTCLIENT as isize;
            }
            // Check unit toggle click zone (left + 46 .. left + 130, 48 .. 84)
            if cx >= 60. && cx <= 150. && cy >= 46. && cy <= 84. {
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
            } else if x >= 60. && x <= 150. && y >= 46. && y <= 84. {
                // Toggle Celsius / Fahrenheit
                s.config.use_fahrenheit = !s.config.use_fahrenheit;
                s.save();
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
                    if action == crate::settings_ui::HeaderAction::Hide {
                        ShowWindow(hwnd, SW_HIDE);
                        s.config.open = false;
                        s.save();
                    }
                }
            }
            0
        }
        WM_ENTERSIZEMOVE => {
            crate::widget_interaction::enter_size_move(&mut s.moving);
            0
        }
        WM_EXITSIZEMOVE => {
            crate::widget_interaction::exit_size_move(hwnd, &mut s.moving, &mut s.resizing);
            let mut r = zeroed();
            GetWindowRect(hwnd, &mut r);
            s.config.position = Some([r.left, r.top]);
            s.save();
            s.key.clear();
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_WINDOWPOSCHANGING | WM_WINDOWPOSCHANGED => {
            crate::widget_interaction::on_window_pos_changed(
                &*(lp as *const WINDOWPOS),
                s.resizing,
                &mut s.shadow,
                GetDpiForWindow(hwnd) as f32 / 96.,
            );
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_DPICHANGED => {
            s.dpi = GetDpiForWindow(hwnd) as f32 / 96.;
            s.key.clear();
            InvalidateRect(hwnd, null(), 0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
