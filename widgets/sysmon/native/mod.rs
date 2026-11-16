pub(crate) mod model;
pub(crate) mod package;

use crate::{
    compositor::{Buffer, WindowShadow},
    glass::Glass,
    model::wide,
    render::{self, Canvas},
};
use model::{Config, Metrics};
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

const TIMER_METRICS: usize = 1;
const WALLPAPER_READY: u32 = WM_APP + 65;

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
    smoke: bool,
    moving: bool,
    resizing: bool,
    frame: Option<Buffer>,
    background: Option<Buffer>,
    key: String,
    shadow: Option<WindowShadow>,
    ink: u32,
    muted: u32,
    metrics: Metrics,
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
        let class = wide("LumenNativeSysmonWindow");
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
        let pos = config.position.unwrap_or([work.right - size[0] - 32, work.top + 72]);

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
            smoke,
            moving: false,
            resizing: false,
            frame: None,
            background: None,
            key: String::new(),
            shadow: None,
            ink: 0xffffff,
            muted: 0xa0a0a0,
            metrics: Metrics::default(),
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
            wide("LuminaDock · System Monitor").as_ptr(),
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

        SetWindowTextW(hwnd, wide("LuminaDock · System Monitor").as_ptr());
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
        SetTimer(hwnd, TIMER_METRICS, 1000, None);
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
        KillTimer(hwnd, TIMER_METRICS);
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

    pub unsafe fn tick(&mut self) {
        let mut s = self.state.borrow_mut();
        s.metrics.sample();
        if IsWindowVisible(s.hwnd) != 0 {
            InvalidateRect(s.hwnd, null(), 0);
        }
    }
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

        // Draw Content
        {
            let c = Canvas::new(frame.dc, self.dpi);
            self.paint_content(&c, w, h);
            crate::settings_ui::draw_widget_header(
                frame.dc,
                self.hwnd,
                self.dpi,
                w,
                "System Monitor",
                self.ink,
                None,
                self.pressed_header,
            );
        }

        frame.present(self.hwnd);
        self.frame = Some(frame);
    }

    fn paint_content(&self, c: &Canvas, w: f32, _h: f32) {
        let left = 18.;
        let right = w - 18.;
        let mut y = 46.;

        // Title and Status
        c.text("System Monitor", [left, y, right, y + 16.], 13., true, self.ink, 0);
        c.round([right - 8., y + 4., right, y + 12.], 4., 0x22c55e, 220, false, false);
        y += 24.;

        // 1. CPU Section
        let cpu_card = [left, y, right, y + 36.];
        c.round(cpu_card, 10., 0x000000, 35, false, false);
        c.text("CPU", [left + 10., y + 4., left + 80., y + 18.], 11., true, self.ink, 0);
        let cpu_str = format!("{:.0}%", self.metrics.cpu_percent);
        c.text(&cpu_str, [right - 70., y + 4., right - 10., y + 18.], 12., true, 0x06b6d4, 2);

        // CPU Sparkline
        if self.metrics.cpu_history.len() > 1 {
            let spark_x = left + 75.;
            let spark_w = (right - 80. - spark_x).max(20.);
            let spark_h = 14.;
            let spark_base_y = y + 18.;
            let step = spark_w / (self.metrics.cpu_history.len() - 1) as f32;
            let mut points = Vec::with_capacity(self.metrics.cpu_history.len());
            for (idx, &val) in self.metrics.cpu_history.iter().enumerate() {
                let px = spark_x + idx as f32 * step;
                let py = spark_base_y - (val / 100. * spark_h).clamp(0., spark_h);
                points.push((px, py));
            }
            c.line(&points, 0x06b6d4, 160, 1.4);
        }

        // CPU progress bar
        let bar_r = [left + 10., y + 23., right - 10., y + 28.];
        c.round(bar_r, 2.5, 0xffffff, 30, false, false);
        let fill_w = (bar_r[2] - bar_r[0]) * (self.metrics.cpu_percent / 100.).clamp(0., 1.);
        if fill_w > 2. {
            c.round([bar_r[0], bar_r[1], bar_r[0] + fill_w, bar_r[3]], 2.5, 0x06b6d4, 230, false, false);
        }
        y += 42.;

        // 2. RAM Section
        let ram_card = [left, y, right, y + 36.];
        c.round(ram_card, 10., 0x000000, 35, false, false);
        c.text("RAM", [left + 10., y + 4., left + 80., y + 18.], 11., true, self.ink, 0);
        let ram_str = format!("{:.1} / {:.1} GB", self.metrics.ram_used_gb, self.metrics.ram_total_gb);
        c.text(&ram_str, [right - 140., y + 4., right - 10., y + 18.], 11., false, self.muted, 2);

        let ram_bar = [left + 10., y + 23., right - 10., y + 28.];
        c.round(ram_bar, 2.5, 0xffffff, 30, false, false);
        let ram_fill = (ram_bar[2] - ram_bar[0]) * (self.metrics.ram_percent / 100.).clamp(0., 1.);
        if ram_fill > 2. {
            c.round([ram_bar[0], ram_bar[1], ram_bar[0] + ram_fill, ram_bar[3]], 2.5, 0x8b5cf6, 230, false, false);
        }
        y += 42.;

        // 3. Storage Section
        let disk_card = [left, y, right, y + 36.];
        c.round(disk_card, 10., 0x000000, 35, false, false);
        c.text("Disk C:", [left + 10., y + 4., left + 80., y + 18.], 11., true, self.ink, 0);
        let disk_str = format!("{:.0} GB free", self.metrics.disk_free_gb);
        c.text(&disk_str, [right - 140., y + 4., right - 10., y + 18.], 11., false, self.muted, 2);

        let disk_bar = [left + 10., y + 23., right - 10., y + 28.];
        c.round(disk_bar, 2.5, 0xffffff, 30, false, false);
        let disk_fill = (disk_bar[2] - disk_bar[0]) * (self.metrics.disk_percent / 100.).clamp(0., 1.);
        if disk_fill > 2. {
            c.round([disk_bar[0], disk_bar[1], disk_bar[0] + disk_fill, disk_bar[3]], 2.5, 0x10b981, 230, false, false);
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
        WM_TIMER if wp == TIMER_METRICS => {
            s.metrics.sample();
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
