pub(crate) mod model;
pub(crate) mod package;

use crate::{
    compositor::{Buffer, WindowShadow},
    glass::Glass,
    model::wide,
    render::{self, Canvas},
};
use model::{Config, PowerState};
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
const WALLPAPER_READY: u32 = WM_APP + 68;
const CONTENT_WIDTH: f32 = 255.;
const CONTENT_BOTTOM: f32 = 132.;
const TIMER_SAVE_SETTINGS: usize = 99;
const SETTINGS_CHANGED: u32 = WM_APP + 69;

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
    power: PowerState,
    settings: Option<crate::settings_ui::Host>,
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
        let class = wide("LumenNativeBatteryWindow");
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
        let pos = config.position.unwrap_or([work.right - size[0] - 32, work.top + 760]);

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
            power: PowerState::default(),
            settings: None,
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
            wide("Lumina Desktop Widgets · Battery & Power").as_ptr(),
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

        SetWindowTextW(hwnd, wide("Lumina Desktop Widgets · Battery & Power").as_ptr());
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
        SetTimer(hwnd, TIMER_REFRESH, 2000, None);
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
        KillTimer(hwnd, TIMER_REFRESH);
        ShowWindow(hwnd, SW_HIDE);
        let mut s = self.state.borrow_mut();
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
            crate::widget_templates::Preview::Power,
            crate::locale::tr("Battery dial", "Mặt đồng hồ pin"),
        );
        if let Some(settings) = &mut self.settings {
            settings.set_rows(rows);
            settings.show();
            return;
        }
        match crate::settings_ui::Host::create(
            self.hwnd,
            crate::locale::tr("Power Status settings", "Cài đặt Pin & Nguồn điện"),
            crate::locale::tr("Appearance", "Giao diện"),
            self.glass.clone(),
            rows,
            SETTINGS_CHANGED,
        ) {
            Ok(mut settings) => {
                settings.show();
                self.settings = Some(settings);
            }
            Err(error) => crate::logger::error("battery", error),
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
                "Battery & Power",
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
        let left = 20.;
        let right = w - 20.;
        let mut y = crate::geometry::WIDGET_CONTENT_TOP;

        // Title and Status
        c.text("Power Status", [left, y, right, y + 16.], 12., true, self.ink, 0);
        let status_color = if self.power.charging {
            0x06b6d4
        } else if self.power.percent > 20 {
            0x10b981
        } else {
            0xef4444
        };
        c.round([right - 8., y + 4., right, y + 12.], 4., status_color, 240, false, false);
        y += 24.;

        // Battery Capsule & Percentage
        if self.power.battery_present {
            let cap_w = 66.;
            let cap_h = 32.;
            let cap_rect = [left, y, left + cap_w, y + cap_h];

            let fill_pct = (self.power.percent as f32 / 100.).clamp(0., 1.);
            let fill_col = if self.power.charging {
                0x06b6d4
            } else if self.power.percent > 20 {
                0x10b981
            } else {
                0xef4444
            };
            if self.config.template == crate::settings_ui::WidgetTemplate::Dashboard {
                let (cx, cy, radius) = (left + 27., y + 17., 20.);
                c.round([cx - radius, cy - radius, cx + radius, cy + radius], radius, 0xffffff, 60, true, false);
                let steps = (fill_pct * 36.).round() as usize;
                let arc: Vec<_> = (0..=steps).map(|i| {
                    let angle = i as f32 * std::f32::consts::TAU / 36.;
                    (cx + angle.sin() * radius, cy - angle.cos() * radius)
                }).collect();
                c.line(&arc, fill_col, 255, 3.);
                c.text("⚡", [cx - 13., cy - 13., cx + 13., cy + 13.], 13., true, self.ink, 1);
            } else {
                c.round(cap_rect, 6., 0xffffff, 40, false, false);
                c.round(cap_rect, 6., 0xffffff, 80, true, false);
                c.round([left + cap_w, y + 9., left + cap_w + 4., y + cap_h - 9.], 2., 0xffffff, 100, false, false);
                let fill_w = ((cap_w - 6.) * fill_pct).max(2.);
                c.round([left + 3., y + 3., left + 3. + fill_w, y + cap_h - 3.], 4., fill_col, 230, false, false);
            }

            // Big Percentage Text & Status label
            let text_x = left + cap_w + 16.;
            let pct_str = format!("{}%", self.power.percent);
            c.text(&pct_str, [text_x, y - 2., right, y + 20.], 20., true, self.ink, 0);

            let status_sub = if self.power.charging {
                "⚡ Charging".into()
            } else if self.power.ac_online {
                "Plugged in (Full)".into()
            } else if let Some(secs) = self.power.time_remaining_secs {
                format!("{}h {}m remaining", secs / 3600, (secs % 3600) / 60)
            } else {
                "On Battery Power".into()
            };
            c.text(&status_sub, [text_x, y + 18., right, y + 34.], 11., false, self.muted, 0);
        } else {
            // Desktop AC Power
            c.text("Desktop AC Power", [left, y, right, y + 24.], 18., true, self.ink, 0);
            c.text("Continuous Wall Power", [left, y + 22., right, y + 36.], 11., false, self.muted, 0);
        }

        y += 48.;

        // Bottom Info Card (Uptime & Source)
        let info_rect = [left, y, right, y + 38.];
        c.round(info_rect, 10., 0x000000, 35, false, false);

        let src_label = if self.power.ac_online { "AC Line: Connected" } else { "Power: Battery" };
        c.text(src_label, [left + 10., y + 4., left + 130., y + 18.], 10., false, self.ink, 0);

        let uptime_h = self.power.uptime_secs / 3600;
        let uptime_m = (self.power.uptime_secs % 3600) / 60;
        let up_str = format!("Uptime: {}h {}m", uptime_h, uptime_m);
        c.text(&up_str, [right - 120., y + 4., right - 10., y + 18.], 10., false, self.muted, 2);

        // Subtext / Health
        let mode_str = if self.power.charging {
            "Status: Fast Charging Active"
        } else if self.power.ac_online {
            "Power Mode: High Performance"
        } else {
            "Power Mode: Balanced (Battery Saver)"
        };
        c.text(mode_str, [left + 10., y + 20., right - 10., y + 34.], 10., false, self.muted, 0);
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
        WM_TIMER if wp == TIMER_SAVE_SETTINGS => {
            KillTimer(hwnd, TIMER_SAVE_SETTINGS);
            s.save();
            0
        }
        SETTINGS_CHANGED => {
            s.apply_settings();
            0
        }
        WM_TIMER if wp == TIMER_REFRESH && IsWindowVisible(hwnd) != 0 => {
            if s.power.sample() {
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
            // Decode the new wallpaper off the UI thread (WALLPAPER_READY finishes it).
            s.glass.borrow_mut().refresh_async(hwnd, WALLPAPER_READY);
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
                            KillTimer(hwnd, TIMER_REFRESH);
                            ShowWindow(hwnd, SW_HIDE);
                            s.config.open = false;
                            s.shadow = None;
                            s.save();
                        }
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
