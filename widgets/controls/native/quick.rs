//! Quick toggles: Wi‑Fi and Bluetooth radios (Windows.Devices.Radios, the
//! same switches as the Windows quick settings) and the app dark mode
//! (Personalize registry values + the ImmersiveColorSet broadcast Windows
//! Settings sends). Runs on its own thread; polls only while shown.
use std::{
    sync::{
        atomic::{AtomicIsize, Ordering},
        mpsc, Arc,
    },
    time::Duration,
};
use windows_sys::Win32::{Foundation::HWND, UI::WindowsAndMessaging::{PostMessageW, WM_APP}};

pub const QUICK_CHANGED: u32 = WM_APP + 184;
const POLL: Duration = Duration::from_millis(2000);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    Wifi,
    Bluetooth,
    Dark,
}
pub const SWITCHES: [Switch; 3] = [Switch::Wifi, Switch::Bluetooth, Switch::Dark];
impl Switch {
    pub fn label(self) -> &'static str {
        match self {
            Self::Wifi => "Wi‑Fi",
            Self::Bluetooth => "Bluetooth",
            Self::Dark => crate::locale::tr("Dark mode", "Chế độ tối"),
        }
    }
}

/// `None`: not present on this PC (no adapter) or not readable.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub wifi: Option<bool>,
    pub bluetooth: Option<bool>,
    pub dark: Option<bool>,
}
impl State {
    pub fn get(&self, s: Switch) -> Option<bool> {
        match s {
            Switch::Wifi => self.wifi,
            Switch::Bluetooth => self.bluetooth,
            Switch::Dark => self.dark,
        }
    }
    pub fn set(&mut self, s: Switch, on: bool) {
        let slot = match s {
            Switch::Wifi => &mut self.wifi,
            Switch::Bluetooth => &mut self.bluetooth,
            Switch::Dark => &mut self.dark,
        };
        if slot.is_some() {
            *slot = Some(on);
        }
    }
}

enum Request {
    Active(bool),
    Set(Switch, bool),
    Quit,
}

pub struct Client {
    tx: mpsc::Sender<Request>,
    pub rx: mpsc::Receiver<Result<State, String>>,
    target: Arc<AtomicIsize>,
}
impl Client {
    pub fn start() -> Self {
        let (tx, requests) = mpsc::channel();
        let (results, rx) = mpsc::channel();
        let target = Arc::new(AtomicIsize::new(0));
        let worker_target = target.clone();
        let _ = std::thread::Builder::new()
            .name("lumen-quick-toggles".into())
            .spawn(move || run(requests, results, worker_target));
        Self { tx, rx, target }
    }
    pub fn attach(&self, hwnd: HWND) {
        self.target.store(hwnd as isize, Ordering::Release);
    }
    pub fn set_active(&self, active: bool) {
        let _ = self.tx.send(Request::Active(active));
    }
    pub fn set(&self, switch: Switch, on: bool) {
        let _ = self.tx.send(Request::Set(switch, on));
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        self.target.store(0, Ordering::Release);
        let _ = self.tx.send(Request::Quit);
    }
}

fn run(requests: mpsc::Receiver<Request>, results: mpsc::Sender<Result<State, String>>, target: Arc<AtomicIsize>) {
    use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};
    let initialized = unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok();
    let mut active = false;
    let mut last: Option<State> = None;
    loop {
        let request = if active {
            match requests.recv_timeout(POLL) {
                Ok(r) => Some(r),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        } else {
            match requests.recv() {
                Ok(r) => Some(r),
                Err(_) => break,
            }
        };
        let mut error = None;
        let mut quit = false;
        for r in request.into_iter().chain(requests.try_iter()) {
            match r {
                Request::Active(a) => active = a,
                Request::Set(switch, on) => {
                    if let Err(e) = apply(switch, on) {
                        error = Some(e);
                    }
                    last = None; // publish the confirmed state
                }
                Request::Quit => quit = true,
            }
        }
        if quit {
            break;
        }
        if !active && error.is_none() {
            last = None;
            continue;
        }
        let state = read();
        let changed = last != Some(state);
        last = Some(state);
        let message = match error {
            Some(e) => Some(Err(e)),
            None if changed => Some(Ok(state)),
            None => None,
        };
        if let Some(message) = message {
            if error_or_state_send(&results, message).is_err() {
                break;
            }
            let hwnd = target.load(Ordering::Acquire) as HWND;
            if !hwnd.is_null() {
                unsafe { PostMessageW(hwnd, QUICK_CHANGED, 0, 0) };
            }
        }
    }
    if initialized {
        unsafe { RoUninitialize() };
    }
}
fn error_or_state_send(tx: &mpsc::Sender<Result<State, String>>, m: Result<State, String>) -> Result<(), ()> {
    tx.send(m).map_err(|_| ())
}

fn read() -> State {
    let mut state = State { dark: dark_mode(), ..State::default() };
    for (kind, on) in radios() {
        match kind {
            Switch::Wifi => state.wifi = Some(state.wifi.unwrap_or(false) || on),
            Switch::Bluetooth => state.bluetooth = Some(state.bluetooth.unwrap_or(false) || on),
            Switch::Dark => {}
        }
    }
    state
}

fn radio_list() -> Vec<windows::Devices::Radios::Radio> {
    use windows::Devices::Radios::Radio;
    Radio::GetRadiosAsync()
        .and_then(|op| op.join())
        .map(|list| list.into_iter().collect())
        .unwrap_or_default()
}
fn radio_switch(r: &windows::Devices::Radios::Radio) -> Option<Switch> {
    use windows::Devices::Radios::RadioKind;
    match r.Kind().ok()? {
        RadioKind::WiFi => Some(Switch::Wifi),
        RadioKind::Bluetooth => Some(Switch::Bluetooth),
        _ => None,
    }
}
fn radios() -> Vec<(Switch, bool)> {
    use windows::Devices::Radios::RadioState;
    radio_list()
        .iter()
        .filter_map(|r| Some((radio_switch(r)?, r.State().ok()? == RadioState::On)))
        .collect()
}

fn apply(switch: Switch, on: bool) -> Result<(), String> {
    use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioState};
    match switch {
        Switch::Dark => set_dark_mode(on),
        _ => {
            let _ = Radio::RequestAccessAsync().and_then(|op| op.join());
            let target = if on { RadioState::On } else { RadioState::Off };
            let mut any = false;
            for r in radio_list().iter().filter(|r| radio_switch(r) == Some(switch)) {
                any = true;
                match r.SetStateAsync(target).and_then(|op| op.join()) {
                    Ok(RadioAccessStatus::Allowed) => {}
                    Ok(RadioAccessStatus::DeniedByUser) | Ok(RadioAccessStatus::DeniedBySystem) => {
                        return Err(crate::locale::tr(
                            "Windows blocked this switch (check Privacy > Radios)",
                            "Windows chặn công tắc này (xem Quyền riêng tư > Radio)",
                        )
                        .into())
                    }
                    Ok(_) | Err(_) => {
                        return Err(crate::locale::tr("Could not change the radio", "Không đổi được trạng thái").into())
                    }
                }
            }
            if any {
                Ok(())
            } else {
                Err(crate::locale::tr("No adapter found", "Không tìm thấy bộ thu").into())
            }
        }
    }
}

const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
fn dark_mode() -> Option<bool> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let mut value: u32 = 1;
    let mut size = 4u32;
    let ok = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(PERSONALIZE).as_ptr(),
            wide("AppsUseLightTheme").as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            &mut value as *mut u32 as *mut _,
            &mut size,
        )
    } == 0;
    // A missing value means the default light theme.
    Some(if ok { value == 0 } else { false })
}
fn set_dark_mode(dark: bool) -> Result<(), String> {
    use windows_sys::Win32::{
        System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_DWORD},
        UI::WindowsAndMessaging::{SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE},
    };
    let light: u32 = if dark { 0 } else { 1 };
    for name in ["AppsUseLightTheme", "SystemUsesLightTheme"] {
        let status = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                wide(PERSONALIZE).as_ptr(),
                wide(name).as_ptr(),
                REG_DWORD,
                &light as *const u32 as *const _,
                4,
            )
        };
        if status != 0 {
            return Err(crate::locale::tr("Could not change the theme", "Không đổi được giao diện").into());
        }
    }
    // Tell open apps and the taskbar, as Windows Settings does.
    let topic = wide("ImmersiveColorSet");
    let mut result = 0usize;
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            topic.as_ptr() as isize,
            SMTO_ABORTIFHUNG,
            300,
            &mut result,
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn state_updates_only_present_switches() {
        let mut s = State { wifi: Some(true), bluetooth: None, dark: Some(false) };
        s.set(Switch::Wifi, false);
        s.set(Switch::Bluetooth, true);
        s.set(Switch::Dark, true);
        assert_eq!(s, State { wifi: Some(false), bluetooth: None, dark: Some(true) });
    }
    #[test]
    #[ignore = "reads this machine's radios and theme"]
    fn reads_this_machine() {
        use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};
        let initialized = unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok();
        let started = std::time::Instant::now();
        let state = read();
        eprintln!("{state:?} in {:.0} ms", started.elapsed().as_secs_f64() * 1000.);
        if initialized {
            unsafe { RoUninitialize() };
        }
    }
}
