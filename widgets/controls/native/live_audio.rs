//! Event-driven master volume for Control Center.
//!
//! Lives on the controls COM worker thread and keeps one `IMMDeviceEnumerator`
//! and the default render device's `IAudioEndpointVolume` for the whole
//! session instead of re-creating them per command. Two small hand-written COM
//! objects deliver changes without polling:
//! - `IAudioEndpointVolumeCallback::OnNotify` publishes volume/mute changed
//!   outside the widget (keyboard keys, Windows flyout, other apps) into
//!   [`Live`] and posts [`VOLUME_CHANGED`] to the widget window;
//! - `IMMNotificationClient` wakes the worker when devices are added, removed
//!   or the default device changes, so it re-binds and re-lists devices.
//!
//! Writes carry [`OWN_CONTEXT`]; their echo notifications are ignored so a
//! fast drag never snaps back to an older value.
use super::backend::{create, hr, method, Com};
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering},
        Arc,
    },
};
use windows_sys::{
    core::GUID,
    Win32::{
        Foundation::HWND,
        System::Com::CLSCTX_ALL,
        UI::WindowsAndMessaging::{PostMessageW, WM_APP},
    },
};

/// Posted to the widget when [`Live`] holds a new master volume or mute state.
pub const VOLUME_CHANGED: u32 = WM_APP + 181;

const CLSID_ENUMERATOR: u128 = 0xbcde0395_e52f_467c_8e3d_c4579291692e;
const IID_ENUMERATOR: u128 = 0xa95664d2_9614_4f35_a746_de8db63617e6;
const IID_ENDPOINT_VOLUME: u128 = 0x5cdf2c82_841e_4546_9722_0cf74078229a;
const IID_UNKNOWN: u128 = 0x00000000_0000_0000_c000_000000000046;
const IID_VOLUME_CALLBACK: u128 = 0x657804fa_d6ad_4496_8a60_352752af4f89;
const IID_NOTIFICATION_CLIENT: u128 = 0x7991eec9_7e89_4d85_8390_6c703cec60c0;
/// Event context of the widget's own writes ("Lumen-AudioEcho").
const OWN_CONTEXT: GUID = GUID::from_u128(0x4c756d65_6e2d_4175_6469_6f4563686f00);
const S_OK: i32 = 0;
const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
const E_POINTER: i32 = 0x8000_4003_u32 as i32;
/// `EDataFlow::eRender`, `ERole::eMultimedia` (as the rest of Control Center uses).
const RENDER: i32 = 0;
const MULTIMEDIA: i32 = 1;

fn same(a: &GUID, b: &GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}

/// Latest master volume (0–100) and mute state, written by COM callbacks and
/// read by the widget thread.
#[derive(Default)]
pub struct Live {
    level: AtomicU32,
    muted: AtomicBool,
    known: AtomicBool,
}
impl Live {
    pub fn get(&self) -> Option<(f32, bool)> {
        self.known.load(Ordering::Acquire).then(|| {
            (
                f32::from_bits(self.level.load(Ordering::Acquire)),
                self.muted.load(Ordering::Acquire),
            )
        })
    }
    fn set(&self, level: f32, muted: bool) {
        self.level.store(level.to_bits(), Ordering::Release);
        self.muted.store(muted, Ordering::Release);
        self.known.store(true, Ordering::Release);
    }
}

unsafe fn notify(target: &AtomicIsize) {
    let hwnd = target.load(Ordering::Acquire) as HWND;
    if !hwnd.is_null() {
        PostMessageW(hwnd, VOLUME_CHANGED, 0, 0);
    }
}

// ---- IAudioEndpointVolumeCallback -------------------------------------------------

#[repr(C)]
struct NotificationData {
    context: GUID,
    muted: i32,
    master: f32,
    channels: u32,
}
#[repr(C)]
struct VolumeCallbackVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    on_notify: unsafe extern "system" fn(*mut c_void, *const NotificationData) -> i32,
}
#[repr(C)]
struct VolumeCallback {
    vtbl: &'static VolumeCallbackVtbl,
    refs: AtomicU32,
    live: Arc<Live>,
    target: Arc<AtomicIsize>,
}
static VOLUME_CALLBACK_VTBL: VolumeCallbackVtbl = VolumeCallbackVtbl {
    query_interface: volume_qi,
    add_ref: volume_add_ref,
    release: volume_release,
    on_notify: volume_on_notify,
};
unsafe extern "system" fn volume_qi(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> i32 {
    if out.is_null() || iid.is_null() {
        return E_POINTER;
    }
    let iid = &*iid;
    if same(iid, &GUID::from_u128(IID_UNKNOWN)) || same(iid, &GUID::from_u128(IID_VOLUME_CALLBACK)) {
        volume_add_ref(this);
        *out = this;
        S_OK
    } else {
        *out = null_mut();
        E_NOINTERFACE
    }
}
unsafe extern "system" fn volume_add_ref(this: *mut c_void) -> u32 {
    (*(this as *mut VolumeCallback)).refs.fetch_add(1, Ordering::AcqRel) + 1
}
unsafe extern "system" fn volume_release(this: *mut c_void) -> u32 {
    let left = (*(this as *mut VolumeCallback)).refs.fetch_sub(1, Ordering::AcqRel) - 1;
    if left == 0 {
        drop(Box::from_raw(this as *mut VolumeCallback));
    }
    left
}
unsafe extern "system" fn volume_on_notify(this: *mut c_void, data: *const NotificationData) -> i32 {
    if this.is_null() || data.is_null() {
        return S_OK;
    }
    let callback = &*(this as *const VolumeCallback);
    let data = &*data;
    if same(&data.context, &OWN_CONTEXT) {
        return S_OK;
    }
    callback.live.set((data.master * 100.).clamp(0., 100.), data.muted != 0);
    notify(&callback.target);
    S_OK
}

// ---- IMMNotificationClient --------------------------------------------------------

#[repr(C)]
struct PropertyKey {
    fmtid: GUID,
    pid: u32,
}
#[repr(C)]
struct ClientVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    on_device_state_changed: unsafe extern "system" fn(*mut c_void, *const u16, u32) -> i32,
    on_device_added: unsafe extern "system" fn(*mut c_void, *const u16) -> i32,
    on_device_removed: unsafe extern "system" fn(*mut c_void, *const u16) -> i32,
    on_default_device_changed: unsafe extern "system" fn(*mut c_void, i32, i32, *const u16) -> i32,
    on_property_value_changed: unsafe extern "system" fn(*mut c_void, *const u16, PropertyKey) -> i32,
}
#[repr(C)]
struct Client {
    vtbl: &'static ClientVtbl,
    refs: AtomicU32,
    /// Wakes the worker; must not block (Windows forbids blocking here).
    wake: Box<dyn Fn() + Send + Sync>,
}
static CLIENT_VTBL: ClientVtbl = ClientVtbl {
    query_interface: client_qi,
    add_ref: client_add_ref,
    release: client_release,
    on_device_state_changed: client_state_changed,
    on_device_added: client_device_changed,
    on_device_removed: client_device_changed,
    on_default_device_changed: client_default_changed,
    on_property_value_changed: client_property_changed,
};
unsafe extern "system" fn client_qi(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> i32 {
    if out.is_null() || iid.is_null() {
        return E_POINTER;
    }
    let iid = &*iid;
    if same(iid, &GUID::from_u128(IID_UNKNOWN)) || same(iid, &GUID::from_u128(IID_NOTIFICATION_CLIENT)) {
        client_add_ref(this);
        *out = this;
        S_OK
    } else {
        *out = null_mut();
        E_NOINTERFACE
    }
}
unsafe extern "system" fn client_add_ref(this: *mut c_void) -> u32 {
    (*(this as *mut Client)).refs.fetch_add(1, Ordering::AcqRel) + 1
}
unsafe extern "system" fn client_release(this: *mut c_void) -> u32 {
    let left = (*(this as *mut Client)).refs.fetch_sub(1, Ordering::AcqRel) - 1;
    if left == 0 {
        drop(Box::from_raw(this as *mut Client));
    }
    left
}
unsafe extern "system" fn client_state_changed(this: *mut c_void, _id: *const u16, _state: u32) -> i32 {
    ((*(this as *const Client)).wake)();
    S_OK
}
unsafe extern "system" fn client_device_changed(this: *mut c_void, _id: *const u16) -> i32 {
    ((*(this as *const Client)).wake)();
    S_OK
}
unsafe extern "system" fn client_default_changed(this: *mut c_void, _flow: i32, _role: i32, _id: *const u16) -> i32 {
    ((*(this as *const Client)).wake)();
    S_OK
}
unsafe extern "system" fn client_property_changed(_this: *mut c_void, _id: *const u16, _key: PropertyKey) -> i32 {
    // Fires for many unrelated properties; device names are refreshed on the
    // next add/remove/default change instead.
    S_OK
}

// ---- Endpoint ---------------------------------------------------------------------

/// The default render device's volume, kept alive on the worker thread.
pub struct Endpoint {
    enumerator: Com,
    client: *mut c_void,
    callback: *mut c_void,
    volume: Option<Com>,
    live: Arc<Live>,
    target: Arc<AtomicIsize>,
}
impl Endpoint {
    /// Registers for device notifications and binds the current default
    /// device. `wake` is called (from a Windows thread) when devices change.
    pub unsafe fn new(
        live: Arc<Live>,
        target: Arc<AtomicIsize>,
        wake: Box<dyn Fn() + Send + Sync>,
    ) -> Result<Self, String> {
        let enumerator = create(CLSID_ENUMERATOR, IID_ENUMERATOR)?;
        let client = Box::into_raw(Box::new(Client {
            vtbl: &CLIENT_VTBL,
            refs: AtomicU32::new(1),
            wake,
        })) as *mut c_void;
        let register: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32 =
            method(enumerator.0, 6);
        if let Err(error) = hr(register(enumerator.0, client)) {
            client_release(client);
            return Err(error);
        }
        let callback = Box::into_raw(Box::new(VolumeCallback {
            vtbl: &VOLUME_CALLBACK_VTBL,
            refs: AtomicU32::new(1),
            live: live.clone(),
            target: target.clone(),
        })) as *mut c_void;
        let mut endpoint = Self {
            enumerator,
            client,
            callback,
            volume: None,
            live,
            target,
        };
        // No output device yet is fine: a later device notification re-binds.
        let _ = endpoint.bind();
        Ok(endpoint)
    }

    /// (Re)binds to the current default render device and publishes its state.
    pub unsafe fn bind(&mut self) -> Result<(), String> {
        self.unbind();
        let mut device = Com(null_mut());
        let get_default: unsafe extern "system" fn(*mut c_void, i32, i32, *mut *mut c_void) -> i32 =
            method(self.enumerator.0, 4);
        hr(get_default(self.enumerator.0, RENDER, MULTIMEDIA, &mut device.0))?;
        if device.0.is_null() {
            return Err("No default audio device is available".into());
        }
        let mut volume = Com(null_mut());
        let activate: unsafe extern "system" fn(*mut c_void, *const GUID, u32, *mut c_void, *mut *mut c_void) -> i32 =
            method(device.0, 3);
        hr(activate(
            device.0,
            &GUID::from_u128(IID_ENDPOINT_VOLUME),
            CLSCTX_ALL,
            null_mut(),
            &mut volume.0,
        ))?;
        if volume.0.is_null() {
            return Err("Windows returned an empty audio interface".into());
        }
        let register: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32 = method(volume.0, 3);
        hr(register(volume.0, self.callback))?;
        self.volume = Some(volume);
        self.publish();
        Ok(())
    }

    /// Reads the bound device's level and mute into [`Live`] and tells the widget.
    unsafe fn publish(&self) {
        if let Some((level, muted)) = self.read() {
            self.live.set(level, muted);
            notify(&self.target);
        }
    }
    unsafe fn read(&self) -> Option<(f32, bool)> {
        let volume = self.volume.as_ref()?;
        let mut level = 0f32;
        let get: unsafe extern "system" fn(*mut c_void, *mut f32) -> i32 = method(volume.0, 9);
        hr(get(volume.0, &mut level)).ok()?;
        let mut muted = 0i32;
        let get: unsafe extern "system" fn(*mut c_void, *mut i32) -> i32 = method(volume.0, 15);
        hr(get(volume.0, &mut muted)).ok()?;
        Some(((level * 100.).clamp(0., 100.), muted != 0))
    }
    fn unbind(&mut self) {
        if let Some(volume) = self.volume.take() {
            unsafe {
                let unregister: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32 =
                    method(volume.0, 4);
                unregister(volume.0, self.callback);
            }
        }
    }

    /// Runs `write` against the bound endpoint, re-binding once if the device
    /// went away (unplugged headset, driver reset).
    unsafe fn with_volume(&mut self, write: impl Fn(*mut c_void) -> i32) -> Result<(), String> {
        if let Some(volume) = &self.volume {
            if hr(write(volume.0)).is_ok() {
                return Ok(());
            }
        }
        self.bind()?;
        let volume = self.volume.as_ref().ok_or("No default audio device is available")?;
        hr(write(volume.0))
    }
    /// Sets master volume (0–100) and returns what Windows applied.
    pub unsafe fn set_volume(&mut self, value: f32) -> Result<f32, String> {
        if !value.is_finite() || !(0.0..=100.0).contains(&value) {
            return Err("Invalid volume value".into());
        }
        self.with_volume(|volume| {
            let set: unsafe extern "system" fn(*mut c_void, f32, *const GUID) -> i32 = method(volume, 7);
            set(volume, value / 100., &OWN_CONTEXT)
        })?;
        let (level, muted) = self.read().unwrap_or((value, false));
        self.live.set(level, muted);
        Ok(level.round())
    }
    /// Sets mute and returns the resulting state.
    pub unsafe fn set_mute(&mut self, muted: bool) -> Result<bool, String> {
        self.with_volume(|volume| {
            let set: unsafe extern "system" fn(*mut c_void, i32, *const GUID) -> i32 = method(volume, 14);
            set(volume, muted as i32, &OWN_CONTEXT)
        })?;
        let (level, now_muted) = self.read().unwrap_or((0., muted));
        self.live.set(level, now_muted);
        Ok(now_muted)
    }
}
impl Drop for Endpoint {
    fn drop(&mut self) {
        self.unbind();
        unsafe {
            let unregister: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32 =
                method(self.enumerator.0, 7);
            unregister(self.enumerator.0, self.client);
            client_release(self.client);
            volume_release(self.callback);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn com_objects_answer_only_their_interfaces_and_free_on_last_release() {
        unsafe {
            let woke = Arc::new(AtomicU32::new(0));
            let counter = woke.clone();
            let client = Box::into_raw(Box::new(Client {
                vtbl: &CLIENT_VTBL,
                refs: AtomicU32::new(1),
                wake: Box::new(move || {
                    counter.fetch_add(1, Ordering::Relaxed);
                }),
            })) as *mut c_void;
            let mut out = null_mut();
            assert_eq!(client_qi(client, &GUID::from_u128(IID_NOTIFICATION_CLIENT), &mut out), S_OK);
            assert_eq!(out, client);
            assert_eq!(client_qi(client, &GUID::from_u128(IID_VOLUME_CALLBACK), &mut out), E_NOINTERFACE);
            assert!(out.is_null());
            client_default_changed(client, 0, 1, null());
            client_device_changed(client, null());
            assert_eq!(woke.load(Ordering::Relaxed), 2);
            assert_eq!(client_release(client), 1);
            assert_eq!(client_release(client), 0);

            let live = Arc::new(Live::default());
            let callback = Box::into_raw(Box::new(VolumeCallback {
                vtbl: &VOLUME_CALLBACK_VTBL,
                refs: AtomicU32::new(1),
                live: live.clone(),
                target: Arc::new(AtomicIsize::new(0)),
            })) as *mut c_void;
            let external = NotificationData {
                context: GUID::from_u128(0),
                muted: 0,
                master: 0.42,
                channels: 2,
            };
            volume_on_notify(callback, &external);
            let (level, muted) = live.get().unwrap();
            assert!((level - 42.).abs() < 0.01 && !muted);
            let echo = NotificationData {
                context: OWN_CONTEXT,
                muted: 1,
                master: 0.9,
                channels: 2,
            };
            volume_on_notify(callback, &echo);
            assert!((live.get().unwrap().0 - 42.).abs() < 0.01, "own writes must not echo back");
            assert_eq!(volume_release(callback), 0);
        }
    }
    /// Diagnostic: nudges the real master volume by 1% from a separate client
    /// (like a keyboard key), measures how fast `OnNotify` reports it, then
    /// restores the original level.
    #[test]
    #[ignore = "changes the system volume by 1% and restores it"]
    fn external_change_reaches_the_widget_quickly() {
        unsafe {
            use windows_sys::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
            let initialized = CoInitializeEx(null(), COINIT_MULTITHREADED as u32) >= 0;
            let live = Arc::new(Live::default());
            let endpoint = Endpoint::new(live.clone(), Arc::new(AtomicIsize::new(0)), Box::new(|| {})).unwrap();
            let (original, _) = live.get().expect("default output device");
            let mut latencies = vec![];
            for step in 0..10 {
                let target = if original >= 50. { original - 1. - (step % 2) as f32 } else { original + 1. + (step % 2) as f32 };
                let started = std::time::Instant::now();
                super::super::backend::set_volume_fast(0, target).unwrap();
                let written = started.elapsed().as_secs_f64() * 1000.;
                while (live.get().unwrap().0 - target).abs() > 0.6 {
                    assert!(started.elapsed() < std::time::Duration::from_millis(500), "no notification");
                    std::thread::sleep(std::time::Duration::from_micros(200));
                }
                let total = started.elapsed().as_secs_f64() * 1000.;
                eprintln!("step {step}: external write {written:.2} ms, reported after {total:.2} ms");
                // The first step also pays the external client's one-time COM start-up.
                if step > 0 {
                    latencies.push(total);
                }
            }
            super::super::backend::set_volume_fast(0, original).unwrap();
            drop(endpoint);
            latencies.sort_by(|a, b| a.partial_cmp(b).unwrap());
            eprintln!(
                "OnNotify latency ms: min {:.2}, median {:.2}, max {:.2} (includes the external write)",
                latencies[0],
                latencies[latencies.len() / 2],
                latencies[latencies.len() - 1]
            );
            assert!(latencies[latencies.len() - 1] < 50.);
            if initialized {
                CoUninitialize();
            }
        }
    }
    #[test]
    fn live_endpoint_binds_and_reports_without_opening_streams() {
        unsafe {
            use windows_sys::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
            let initialized = CoInitializeEx(null(), COINIT_MULTITHREADED as u32) >= 0;
            let live = Arc::new(Live::default());
            if let Ok(endpoint) = Endpoint::new(live.clone(), Arc::new(AtomicIsize::new(0)), Box::new(|| {})) {
                // Machines without an output device simply stay unknown.
                if endpoint.volume.is_some() {
                    let (level, _) = live.get().expect("bound endpoint publishes its state");
                    assert!((0. ..=100.).contains(&level));
                }
                drop(endpoint);
            }
            if initialized {
                CoUninitialize();
            }
        }
    }
}
