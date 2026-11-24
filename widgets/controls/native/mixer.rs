//! Per-app volume: the default output's Core Audio sessions, grouped by app
//! (Chrome's many tabs are one row). Runs on its own MTA thread and polls
//! only while the card is on screen; changes apply to every session of the app.
use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicIsize, Ordering},
        mpsc, Arc,
    },
    time::Duration,
};
use windows::{
    core::{Interface, PWSTR},
    Win32::{
        Foundation::CloseHandle,
        Media::Audio::{
            eConsole, eRender, AudioSessionStateActive, AudioSessionStateExpired, IAudioSessionControl2,
            IAudioSessionManager2, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator,
        },
        System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED},
    },
};
use windows_sys::Win32::{Foundation::HWND, UI::WindowsAndMessaging::{PostMessageW, WM_APP}};

pub const APPS_CHANGED: u32 = WM_APP + 183;
/// Rows shown at most.
pub const MAX_APPS: usize = 5;
const POLL: Duration = Duration::from_millis(1500);

#[derive(Clone, Debug, PartialEq)]
pub struct AppAudio {
    /// Grouping key: lower-cased executable path, or "system".
    pub key: String,
    pub name: String,
    /// 0–100.
    pub volume: f32,
    pub muted: bool,
    /// Producing sound right now.
    pub active: bool,
}

enum Request {
    Active(bool),
    Volume(String, f32),
    Mute(String, bool),
    Quit,
}

pub struct Client {
    tx: mpsc::Sender<Request>,
    pub rx: mpsc::Receiver<Vec<AppAudio>>,
    target: Arc<AtomicIsize>,
}
impl Client {
    pub fn start() -> Self {
        let (tx, requests) = mpsc::channel();
        let (results, rx) = mpsc::channel();
        let target = Arc::new(AtomicIsize::new(0));
        let worker_target = target.clone();
        let _ = std::thread::Builder::new()
            .name("lumen-app-volume".into())
            .spawn(move || unsafe { run(requests, results, worker_target) });
        Self { tx, rx, target }
    }
    pub fn attach(&self, hwnd: HWND) {
        self.target.store(hwnd as isize, Ordering::Release);
    }
    /// Poll while the card is visible; idle otherwise.
    pub fn set_active(&self, active: bool) {
        let _ = self.tx.send(Request::Active(active));
    }
    pub fn set_volume(&self, key: &str, volume: f32) {
        if volume.is_finite() {
            let _ = self.tx.send(Request::Volume(key.into(), volume.clamp(0., 100.)));
        }
    }
    pub fn set_mute(&self, key: &str, muted: bool) {
        let _ = self.tx.send(Request::Mute(key.into(), muted));
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        self.target.store(0, Ordering::Release);
        let _ = self.tx.send(Request::Quit);
    }
}

unsafe fn run(requests: mpsc::Receiver<Request>, results: mpsc::Sender<Vec<AppAudio>>, target: Arc<AtomicIsize>) {
    let initialized = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
    let devices: Option<IMMDeviceEnumerator> = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok();
    let mut active = false;
    let mut last: Option<Vec<AppAudio>> = None;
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
        // Dragging sends many values: keep only the newest per app.
        let mut volumes: BTreeMap<String, f32> = BTreeMap::new();
        let mut mutes: BTreeMap<String, bool> = BTreeMap::new();
        let mut quit = false;
        for r in request.into_iter().chain(requests.try_iter()) {
            match r {
                Request::Active(a) => active = a,
                Request::Volume(k, v) => {
                    volumes.insert(k, v);
                }
                Request::Mute(k, m) => {
                    mutes.insert(k, m);
                }
                Request::Quit => quit = true,
            }
        }
        if quit {
            break;
        }
        let Some(devices) = &devices else { continue };
        if !active && volumes.is_empty() && mutes.is_empty() {
            last = None;
            continue;
        }
        let sessions = sessions(devices);
        for (key, value) in &volumes {
            for s in sessions.iter().filter(|s| &s.key == key) {
                let _ = s.volume.SetMasterVolume(value / 100., std::ptr::null());
            }
        }
        for (key, muted) in &mutes {
            for s in sessions.iter().filter(|s| &s.key == key) {
                let _ = s.volume.SetMute(*muted, std::ptr::null());
            }
        }
        let apps = group(&sessions);
        if last.as_ref() != Some(&apps) {
            last = Some(apps.clone());
            if results.send(apps).is_err() {
                break;
            }
            let hwnd = target.load(Ordering::Acquire) as HWND;
            if !hwnd.is_null() {
                PostMessageW(hwnd, APPS_CHANGED, 0, 0);
            }
        }
    }
    drop(devices);
    if initialized {
        CoUninitialize();
    }
}

struct Session {
    key: String,
    name: String,
    active: bool,
    volume: ISimpleAudioVolume,
}

unsafe fn take_string(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    let s = p.to_string().unwrap_or_default();
    CoTaskMemFree(Some(p.0 as *const _));
    s
}

unsafe fn sessions(devices: &IMMDeviceEnumerator) -> Vec<Session> {
    let Ok(device) = devices.GetDefaultAudioEndpoint(eRender, eConsole) else {
        return vec![];
    };
    let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
        return vec![];
    };
    let Ok(list) = manager.GetSessionEnumerator() else {
        return vec![];
    };
    let count = list.GetCount().unwrap_or(0);
    let mut out = vec![];
    for i in 0..count {
        let Ok(control) = list.GetSession(i) else { continue };
        let Ok(control) = control.cast::<IAudioSessionControl2>() else { continue };
        let state = control.GetState().unwrap_or(AudioSessionStateExpired);
        if state == AudioSessionStateExpired {
            continue;
        }
        let Ok(volume) = control.cast::<ISimpleAudioVolume>() else { continue };
        let system = control.IsSystemSoundsSession().0 == 0;
        let (key, name) = if system {
            ("system".to_string(), crate::locale::tr("System sounds", "Âm thanh hệ thống").to_string())
        } else {
            let pid = control.GetProcessId().unwrap_or(0);
            let Some(path) = process_path(pid) else { continue };
            let display = take_string(control.GetDisplayName().unwrap_or(PWSTR::null()));
            let name = if !display.is_empty() && !display.starts_with('@') {
                display
            } else {
                app_name(&path)
            };
            (path.to_lowercase(), name)
        };
        out.push(Session { key, name, active: state == AudioSessionStateActive, volume });
    }
    out
}

/// Executable path of a process, if it is still running.
fn process_path(pid: u32) -> Option<String> {
    use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};
    if pid == 0 {
        return None;
    }
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len) != 0;
        let _ = CloseHandle(windows::Win32::Foundation::HANDLE(handle));
        ok.then(|| String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// Friendly app name from its executable path.
pub fn app_name(path: &str) -> String {
    let lower = path.to_lowercase();
    let stem = std::path::Path::new(path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();
    let known = [
        ("coccoc", "Cốc Cốc"),
        ("chrome.exe", "Chrome"),
        ("msedge.exe", "Edge"),
        ("firefox.exe", "Firefox"),
        ("brave.exe", "Brave"),
        ("spotify.exe", "Spotify"),
        ("zalo", "Zalo"),
        ("discord", "Discord"),
        ("vlc.exe", "VLC"),
        ("ms-teams", "Teams"),
        ("teams.exe", "Teams"),
        ("telegram", "Telegram"),
        ("messenger", "Messenger"),
        ("lumen.exe", "Lumina"),
    ];
    if let Some((_, name)) = known.iter().find(|(k, _)| lower.contains(k)) {
        return (*name).to_string();
    }
    let mut chars = stem.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => crate::locale::tr("Unknown app", "Ứng dụng khác").to_string(),
    }
}

/// One row per app: loudest volume, muted only when every session is,
/// playing apps first, system sounds last.
fn group(sessions: &[Session]) -> Vec<AppAudio> {
    let mut apps: Vec<AppAudio> = vec![];
    for s in sessions {
        let volume = unsafe { s.volume.GetMasterVolume().unwrap_or(1.) } * 100.;
        let muted = unsafe { s.volume.GetMute().map(|b| b.as_bool()).unwrap_or(false) };
        match apps.iter_mut().find(|a| a.key == s.key) {
            Some(a) => {
                a.volume = a.volume.max(volume);
                a.muted &= muted;
                a.active |= s.active;
            }
            None => apps.push(AppAudio {
                key: s.key.clone(),
                name: s.name.clone(),
                volume,
                muted,
                active: s.active,
            }),
        }
    }
    sort(&mut apps);
    apps.truncate(MAX_APPS);
    for a in &mut apps {
        a.volume = a.volume.round().clamp(0., 100.);
    }
    apps
}
fn sort(apps: &mut [AppAudio]) {
    apps.sort_by(|a, b| {
        (a.key == "system")
            .cmp(&(b.key == "system"))
            .then(b.active.cmp(&a.active))
            .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn app_names_and_order() {
        assert_eq!(app_name(r"C:\Program Files\CocCoc\Browser\Application\browser.exe"), "Cốc Cốc");
        assert_eq!(app_name(r"C:\Program Files\Google\Chrome\Application\chrome.exe"), "Chrome");
        assert_eq!(app_name(r"C:\Users\a\AppData\Local\Programs\Zalo\Zalo.exe"), "Zalo");
        assert_eq!(app_name(r"C:\Tools\foobar2000.exe"), "Foobar2000");
        let app = |key: &str, name: &str, active| AppAudio { key: key.into(), name: name.into(), volume: 50., muted: false, active };
        let mut apps = vec![app("system", "System", true), app("z", "Zalo", false), app("c", "Chrome", true), app("a", "Alpha", false)];
        sort(&mut apps);
        let names: Vec<_> = apps.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Chrome", "Alpha", "Zalo", "System"], "playing first, system last");
    }
    #[test]
    #[ignore = "reads this machine's audio sessions"]
    fn lists_this_machines_apps() {
        unsafe {
            let initialized = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).unwrap();
            let started = std::time::Instant::now();
            let apps = group(&sessions(&devices));
            eprintln!("{} apps in {:.1} ms", apps.len(), started.elapsed().as_secs_f64() * 1000.);
            for a in &apps {
                eprintln!("  {:<20} {:>3}% muted={} active={}", a.name, a.volume, a.muted, a.active);
            }
            drop(devices);
            if initialized {
                CoUninitialize();
            }
        }
    }
}
