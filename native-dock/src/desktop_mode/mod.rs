//! Lumina Desktop Mode (Pro): native Rust macOS-inspired desktop shell
//! combining Menu Bar, Dynamic Island, single-row Glass Dock, optional safe
//! Windows Taskbar hiding, and a 2×2 square desktop widget cluster.
pub mod config;
pub mod dock;
pub mod icons;
pub mod island;
pub mod menubar;
pub mod notifications;
pub mod popup;
pub mod taskbar;
pub mod widgets;

use crate::glass::Glass;
use config::{Config, ThemeMode};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{HWND, POINT},
    UI::WindowsAndMessaging::GetCursorPos,
};

#[inline]
pub const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DesktopAction {
    OpenSettings,
    OpenSearch,
    ToggleControlCenter,
    ToggleCalendar,
    ToggleBattery,
    ToggleNotificationCenter,
    OpenNotificationCenterLeft,
    ToggleLuminaWidget(String),
    ToggleIsland,
    ToggleDock,
    ToggleWidgets,
    CycleTheme,
    RestoreTaskbar,
    PeekTaskbar,
    ToggleDesktopIcons,
    TestNotification,
    DisableDesktopMode,
    QuitApp,
}

pub struct DesktopModeHost {
    owner: HWND,
    root: PathBuf,
    glass: Rc<RefCell<Glass>>,
    pub config: Config,
    taskbar: taskbar::TaskbarController,
    shell_hook: Option<taskbar::ShellEventHook>,
    menubar: Option<menubar::MenuBar>,
    island: Option<island::DynamicIsland>,
    dock: Option<dock::GlassDock>,
    widgets: Option<widgets::WidgetCluster>,
    notifications: notifications::NotificationManager,
    fullscreen_hidden: bool,
    peek_started: Option<Instant>,
    corner_dwell_start: Option<Instant>,
    smoke: bool,
}

impl DesktopModeHost {
    pub fn new(
        owner: HWND,
        root: &Path,
        glass: Rc<RefCell<Glass>>,
        smoke: bool,
    ) -> Self {
        let mut config = Config::load(root).unwrap_or_default();
        if !config::has_pro_access() {
            config.enabled = false;
        }
        let notifications = notifications::NotificationManager::new(&config);
        Self {
            owner,
            root: root.to_path_buf(),
            glass,
            config,
            taskbar: taskbar::TaskbarController::new(root),
            shell_hook: None,
            menubar: None,
            island: None,
            dock: None,
            widgets: None,
            notifications,
            fullscreen_hidden: false,
            peek_started: None,
            corner_dwell_start: None,
            smoke,
        }
    }

    pub fn is_active(&self) -> bool {
        self.config.enabled && config::has_pro_access()
    }

    pub unsafe fn sync_windows(&mut self) -> Result<(), String> {
        let active = self.is_active();

        if !active {
            self.shell_hook = None;
            if let Some(m) = &mut self.menubar {
                m.hide();
            }
            if let Some(i) = &mut self.island {
                i.hide();
            }
            if let Some(d) = &mut self.dock {
                d.hide();
            }
            if let Some(w) = &mut self.widgets {
                w.hide_all();
            }
            self.notifications.stop();
            self.taskbar.restore();
            self.fullscreen_hidden = false;
            return Ok(());
        }

        // Menu Bar
        if self.config.menu_bar {
            if self.menubar.is_none() {
                self.menubar = Some(menubar::MenuBar::create(
                    self.owner,
                    &self.root,
                    self.glass.clone(),
                    &self.config,
                )?);
            }
            if let Some(m) = &mut self.menubar {
                m.update_config(&self.config);
                m.show();
            }
        } else if let Some(m) = &mut self.menubar {
            m.hide();
        }

        // Dynamic Island
        if self.config.dynamic_island {
            if self.island.is_none() {
                self.island = Some(island::DynamicIsland::create(self.owner, &self.root)?);
            }
            if let Some(i) = &mut self.island {
                i.set_menu_bar_visible(self.config.menu_bar);
                i.show();
                windows_sys::Win32::UI::WindowsAndMessaging::SetWindowPos(
                    i.hwnd(),
                    windows_sys::Win32::UI::WindowsAndMessaging::HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    windows_sys::Win32::UI::WindowsAndMessaging::SWP_NOMOVE
                        | windows_sys::Win32::UI::WindowsAndMessaging::SWP_NOSIZE
                        | windows_sys::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE,
                );
            }
        } else if let Some(i) = &mut self.island {
            i.hide();
        }

        // Single-row Glass Dock
        if self.config.glass_dock {
            if self.dock.is_none() {
                self.dock = Some(dock::GlassDock::create(
                    self.owner,
                    &self.root,
                    self.glass.clone(),
                    &self.config,
                )?);
            }
            if let Some(d) = &mut self.dock {
                d.update_config(&self.config);
                d.show();
            }
        } else if let Some(d) = &mut self.dock {
            d.hide();
        }

        // 4-Card Square Desktop Widget Cluster
        if self.config.widgets_enabled {
            if self.widgets.is_none() {
                self.widgets = Some(widgets::WidgetCluster::create(
                    &self.root,
                    self.glass.clone(),
                    &self.config,
                )?);
            }
            if let Some(w) = &mut self.widgets {
                w.sync(&self.config);
            }
        } else if let Some(w) = &mut self.widgets {
            w.hide_all();
        }

        // Windows Taskbar & Desktop Icons Hide (guarded by --taskbar-guard)
        if !self.smoke {
            if self.shell_hook.is_none() && !self.owner.is_null() {
                self.shell_hook = Some(taskbar::ShellEventHook::start(self.owner));
            }
            self.taskbar
                .set_hidden(self.config.hide_taskbar, self.config.dock_reserve_space);
            self.taskbar
                .set_desktop_icons_hidden(self.config.hide_desktop_icons);
            self.notifications.start(&self.config);
        }

        Ok(())
    }

    pub unsafe fn apply_config(&mut self, next: Config) -> Result<(), String> {
        let mut cfg = next;
        if !config::has_pro_access() {
            cfg.enabled = false;
        }
        self.config = cfg;
        if !self.smoke {
            self.config.save_async(&self.root);
        }
        self.sync_windows()
    }

    pub unsafe fn restore_taskbar(&mut self) {
        self.config.hide_taskbar = false;
        self.config.hide_desktop_icons = false;
        self.taskbar.restore();
        if !self.smoke {
            self.config.save_async(&self.root);
        }
    }

    pub unsafe fn cycle_theme(&mut self) {
        self.config.theme = match self.config.theme {
            ThemeMode::Dark => ThemeMode::Light,
            ThemeMode::Light => ThemeMode::Dark,
            ThemeMode::Auto => ThemeMode::Dark,
        };
        if !self.smoke {
            self.config.save_async(&self.root);
        }
        let _ = self.sync_windows();
    }

    pub unsafe fn on_display_change(&mut self) {
        if !self.is_active() {
            return;
        }
        if let Some(m) = &mut self.menubar {
            m.on_display_change();
        }
        if let Some(i) = &mut self.island {
            i.on_display_change();
        }
        if let Some(d) = &mut self.dock {
            d.on_display_change();
        }
        if let Some(w) = &mut self.widgets {
            w.on_display_change(&self.config);
        }
    }

    pub unsafe fn on_taskbar_created(&mut self) {
        if !self.is_active() || self.smoke {
            return;
        }
        self.peek_started = None;
        self.taskbar.reapply_after_explorer_restart(
            self.config.hide_taskbar,
            self.config.dock_reserve_space,
            self.config.hide_desktop_icons,
        );
        self.on_display_change();
    }

    /// Restores Z-order (`HWND_TOPMOST`), resets stuck hover/animation states, and rebinds
    /// COM Audio callbacks after Sleep / Hibernate (`WM_POWERBROADCAST`) or Unlock (`Win + L`).
    pub unsafe fn on_session_resume(&mut self) {
        if !self.is_active() || self.smoke {
            return;
        }
        self.fullscreen_hidden = false;
        self.peek_started = None;
        self.corner_dwell_start = None;
        if let Some(m) = &mut self.menubar {
            m.on_resume();
        }
        if let Some(i) = &mut self.island {
            i.on_resume();
        }
        if let Some(d) = &mut self.dock {
            d.on_resume();
        }
        if let Some(w) = &mut self.widgets {
            w.on_display_change(&self.config);
        }
        self.taskbar
            .set_hidden(self.config.hide_taskbar, self.config.dock_reserve_space);
        self.taskbar
            .set_desktop_icons_hidden(self.config.hide_desktop_icons);
    }

    /// Invoked immediately by `SetWinEventHook` (`EVENT_SYSTEM_FOREGROUND` / `MOVESIZEEND`)
    /// for instant fullscreen auto-hide, overlay whitelist yielding, and Alt+Tab MRU sync.
    pub unsafe fn on_shell_event(&mut self, event: u32, fg_hwnd: HWND) {
        if !self.is_active() {
            return;
        }
        if event == 0x0003 /* EVENT_SYSTEM_FOREGROUND */ && !fg_hwnd.is_null() {
            if let Some(d) = &mut self.dock {
                d.record_foreground(fg_hwnd as isize);
            }
            if let Some(w) = &self.widgets {
                w.pin_to_desktop();
            }
        }
        self.tick_fullscreen();
    }

    pub unsafe fn send_test_notification(&mut self) {
        self.notifications.push_test_notification();
    }

    pub unsafe fn pin_app_to_dock(&mut self, pin: config::DockPin) {
        if !self.config.pinned_apps.iter().any(|p| p.target.eq_ignore_ascii_case(&pin.target) && p.args == pin.args) {
            self.config.pinned_apps.push(pin.clone());
            self.config.save_async(&self.root);
        }
        if let Some(d) = &mut self.dock {
            d.add_or_update_pin(pin);
        }
    }

    pub unsafe fn toggle_taskbar_peek(&mut self) {
        if !self.is_active() || self.smoke || !self.taskbar.is_taskbar_hidden() {
            return;
        }
        let next = !self.taskbar.is_peeking();
        self.taskbar.set_peek(next);
        self.peek_started = if next { Some(Instant::now()) } else { None };
        if let Some(d) = &mut self.dock {
            d.set_shell_yield(next);
        }
    }

    pub unsafe fn tick_fullscreen(&mut self) {
        if !self.is_active() {
            return;
        }
        let mut own = vec![self.owner];
        if let Some(m) = &self.menubar {
            own.push(m.hwnd());
        }
        if let Some(i) = &self.island {
            own.push(i.hwnd());
        }
        if let Some(d) = &self.dock {
            own.push(d.hwnd());
        }
        if let Some(w) = &self.widgets {
            own.extend(w.hwnds());
        }
        let fs = taskbar::is_primary_fullscreen(&own);
        if fs != self.fullscreen_hidden {
            self.fullscreen_hidden = fs;
            if let Some(m) = &mut self.menubar {
                m.set_fullscreen_hidden(fs);
            }
            if let Some(i) = &mut self.island {
                i.set_fullscreen_hidden(fs);
            }
            if let Some(d) = &mut self.dock {
                d.set_fullscreen_hidden(fs);
            }
        }

        // Windows Shell mutual exclusion & bottom-right hot-corner Taskbar Peek (Unikey/EVKey/Zalo/Win key)
        if !fs && !self.smoke && self.taskbar.is_taskbar_hidden() {
            let (mon, dpi) = taskbar::primary_monitor_rect();
            let mut pt = POINT { x: 0, y: 0 };
            GetCursorPos(&mut pt);
            let in_br_corner = pt.x >= mon.right - (18.0 * dpi).round() as i32
                && pt.y >= mon.bottom - (18.0 * dpi).round() as i32
                && pt.x <= mon.right
                && pt.y <= mon.bottom;
            let in_taskbar_strip = pt.y >= mon.bottom - (56.0 * dpi).round() as i32
                && pt.x >= mon.left
                && pt.x <= mon.right;

            if !self.taskbar.is_peeking() {
                if in_br_corner {
                    let start = *self.corner_dwell_start.get_or_insert_with(Instant::now);
                    if start.elapsed() >= Duration::from_millis(600) {
                        self.corner_dwell_start = None;
                        self.taskbar.set_peek(true);
                        self.peek_started = Some(Instant::now());
                    }
                } else {
                    self.corner_dwell_start = None;
                }
            } else {
                self.corner_dwell_start = None;
            }

            let win_shell_fg = taskbar::is_windows_shell_foreground();
            if self.taskbar.is_peeking() {
                let grace_over = self
                    .peek_started
                    .is_some_and(|t| t.elapsed() >= Duration::from_millis(1200));
                if grace_over && !win_shell_fg && !in_taskbar_strip {
                    self.taskbar.set_peek(false);
                    self.peek_started = None;
                }
            }
            let should_yield = self.taskbar.is_peeking() || win_shell_fg;
            if let Some(d) = &mut self.dock {
                d.set_shell_yield(should_yield);
            }
        } else if !fs {
            let win_shell_fg = taskbar::is_windows_shell_foreground();
            if let Some(d) = &mut self.dock {
                d.set_shell_yield(win_shell_fg);
            }
        }

        // Poll WinRT notifications and route Island alerts + Menu Bar Bell dot
        let (island_notifs, unread_changed) = self.notifications.poll();
        if unread_changed {
            let unread = self.notifications.unread_count();
            if let Some(m) = &mut self.menubar {
                m.set_unread_notifs(unread);
            }
        }
        if let Some(i) = &mut self.island {
            for item in island_notifs {
                i.show_notification(item.app_name, item.title, item.body);
            }
        }
    }

    pub unsafe fn toggle_notification_center(&mut self) {
        self.toggle_notification_center_at(false);
    }

    pub unsafe fn toggle_notification_center_at(&mut self, anchor_left: bool) {
        self.notifications.toggle_center_at(anchor_left);
        let unread = self.notifications.unread_count();
        if let Some(m) = &mut self.menubar {
            m.set_unread_notifs(unread);
        }
    }

    pub fn request_notification_access(&self) {
        self.notifications.request_access();
    }

    pub fn take_actions(&mut self) -> Vec<DesktopAction> {
        let mut out = Vec::new();
        if let Some(m) = &mut self.menubar {
            out.extend(m.take_actions());
        }
        if let Some(i) = &mut self.island {
            out.extend(i.take_actions());
        }
        if let Some(d) = &mut self.dock {
            out.extend(d.take_actions());
        }
        out
    }

    pub unsafe fn shutdown(&mut self) {
        self.shell_hook = None;
        // Visually hide every Desktop Mode surface first (<3ms) so exiting feels instant.
        if let Some(m) = &mut self.menubar {
            m.hide();
        }
        if let Some(i) = &mut self.island {
            i.hide();
        }
        if let Some(d) = &mut self.dock {
            d.hide();
        }
        if let Some(w) = &mut self.widgets {
            w.hide_all();
        }
        self.notifications.stop();
        self.taskbar.restore();
        self.menubar = None;
        self.island = None;
        self.dock = None;
        self.widgets = None;
    }
}

impl Drop for DesktopModeHost {
    fn drop(&mut self) {
        unsafe {
            self.shutdown();
        }
    }
}
