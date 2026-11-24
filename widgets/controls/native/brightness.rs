//! Built-in display brightness through WMI (`root\WMI`):
//! `WmiMonitorBrightness.CurrentBrightness` to read and
//! `WmiMonitorBrightnessMethods.WmiSetBrightness` to write. Only panels that
//! expose these classes (laptop screens) are supported; external monitors
//! usually do not, and the card stays hidden.
//!
//! Lives on the controls COM worker thread. Changes made with the Fn keys or
//! Windows reach the widget through `GUID_VIDEO_CURRENT_MONITOR_BRIGHTNESS`
//! power-setting notifications (see the widget), not polling.
use windows::{
    core::BSTR,
    Win32::System::{
        Variant::{VariantClear, VARIANT, VT_BSTR, VT_I4, VT_UI1, VT_UI4},
        Com::{CoCreateInstance, CoSetProxyBlanket, CLSCTX_INPROC_SERVER, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE},
        Wmi::{
            IWbemClassObject, IWbemLocator, IWbemServices, WbemLocator, WBEM_FLAG_FORWARD_ONLY,
            WBEM_FLAG_RETURN_IMMEDIATELY,
        },
    },
};

/// `GUID_VIDEO_CURRENT_MONITOR_BRIGHTNESS`: the power-setting notification Windows
/// sends (DWORD percent) when the built-in panel's brightness changes.
pub const BRIGHTNESS_SETTING: u128 = 0x8ffee2c6_2d01_46be_adb9_398addc5b4ff;

/// Owned VARIANT, cleared on drop.
struct Var(VARIANT);
impl Var {
    fn empty() -> Self {
        Self(VARIANT::default())
    }
    /// A WMI integer argument. WMI wants CIM `uint8` as `VT_UI1` and CIM
    /// `uint32` as `VT_I4`; `VT_UI4` fails with WBEM_E_TYPE_MISMATCH.
    fn uint(value: u32, one_byte: bool) -> Self {
        let mut v = VARIANT::default();
        unsafe {
            let inner = &mut *v.Anonymous.Anonymous;
            if one_byte {
                inner.vt = VT_UI1;
                inner.Anonymous.bVal = value as u8;
            } else {
                inner.vt = VT_I4;
                inner.Anonymous.lVal = value as i32;
            }
        }
        Self(v)
    }
    fn number(&self) -> Option<f32> {
        unsafe {
            let inner = &*self.0.Anonymous.Anonymous;
            match inner.vt {
                VT_UI1 => Some(inner.Anonymous.bVal as f32),
                VT_UI4 => Some(inner.Anonymous.ulVal as f32),
                VT_I4 => Some(inner.Anonymous.lVal as f32),
                _ => None,
            }
        }
    }
    fn string(&self) -> Option<BSTR> {
        unsafe {
            let inner = &*self.0.Anonymous.Anonymous;
            (inner.vt == VT_BSTR).then(|| (*inner.Anonymous.bstrVal).clone())
        }
    }
}
impl Drop for Var {
    fn drop(&mut self) {
        unsafe {
            let _ = VariantClear(&mut self.0);
        }
    }
}

pub struct Brightness {
    services: IWbemServices,
}
impl Brightness {
    /// Connects to `root\WMI`; `None` when WMI is unavailable.
    pub unsafe fn connect() -> Option<Self> {
        let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).ok()?;
        let services = locator
            .ConnectServer(&BSTR::from("ROOT\\WMI"), &BSTR::new(), &BSTR::new(), &BSTR::new(), 0, &BSTR::new(), None)
            .ok()?;
        // RPC_C_AUTHN_WINNT = 10, RPC_C_AUTHZ_NONE = 0.
        CoSetProxyBlanket(&services, 10, 0, None, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE).ok()?;
        Some(Self { services })
    }
    unsafe fn first(&self, query: &str) -> Option<IWbemClassObject> {
        let rows = self
            .services
            .ExecQuery(
                &BSTR::from("WQL"),
                &BSTR::from(query),
                WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
            )
            .ok()?;
        let mut row = [None];
        let mut returned = 0;
        // Bounded wait: a stuck WMI service must not freeze the controls worker.
        let _ = rows.Next(2000, &mut row, &mut returned);
        if returned == 0 {
            return None;
        }
        row[0].take()
    }
    /// Current brightness (0–100) of the built-in panel; `None` when unsupported.
    pub unsafe fn read(&self) -> Option<f32> {
        let row = self.first("SELECT CurrentBrightness FROM WmiMonitorBrightness WHERE Active = TRUE")?;
        let mut value = Var::empty();
        row.Get(windows::core::w!("CurrentBrightness"), 0, &mut value.0, None, None).ok()?;
        let level = value.number()?;
        Some(level.clamp(0., 100.))
    }
    /// Sets brightness (0–100) and returns what the panel reports afterwards.
    pub unsafe fn set(&self, value: f32) -> Result<f32, String> {
        if !value.is_finite() || !(0.0..=100.0).contains(&value) {
            return Err("Invalid brightness value".into());
        }
        let failed = |e: windows::core::Error| format!("Windows brightness API failed ({})", e.code());
        let instance = self
            .first("SELECT * FROM WmiMonitorBrightnessMethods WHERE Active = TRUE")
            .ok_or("This display does not support brightness control")?;
        let mut path = Var::empty();
        instance.Get(windows::core::w!("__PATH"), 0, &mut path.0, None, None).map_err(failed)?;
        let path = path.string().ok_or("Brightness method path unavailable")?;
        let mut class = None;
        self.services
            .GetObject(&BSTR::from("WmiMonitorBrightnessMethods"), Default::default(), None, Some(&mut class), None)
            .map_err(failed)?;
        let class = class.ok_or("Brightness methods unavailable")?;
        let mut inputs = None;
        class
            .GetMethod(windows::core::w!("WmiSetBrightness"), 0, &mut inputs, std::ptr::null_mut())
            .map_err(failed)?;
        let inputs = inputs.ok_or("Brightness method has no parameters")?.SpawnInstance(0).map_err(failed)?;
        inputs.Put(windows::core::w!("Timeout"), 0, &Var::uint(0, false).0, 0).map_err(failed)?;
        inputs
            .Put(windows::core::w!("Brightness"), 0, &Var::uint(value.round() as u32, true).0, 0)
            .map_err(failed)?;
        self.services
            .ExecMethod(&path, &BSTR::from("WmiSetBrightness"), Default::default(), None, &inputs, None, None)
            .map_err(failed)?;
        Ok(self.read().unwrap_or(value.round()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Fn keys/Windows Settings path: a window registered like the widget gets
    /// GUID_VIDEO_CURRENT_MONITOR_BRIGHTNESS when the level changes. Dips the
    /// panel by 1 % for well under a second and restores it.
    #[test]
    #[ignore = "briefly changes this machine's display brightness by 1 %"]
    fn brightness_changes_reach_a_registered_window() {
        use std::sync::atomic::{AtomicI32, Ordering};
        use windows_sys::Win32::{
            Foundation::{HWND, LPARAM, LRESULT, WPARAM},
            System::Power::{RegisterPowerSettingNotification, UnregisterPowerSettingNotification, POWERBROADCAST_SETTING},
            UI::WindowsAndMessaging::*,
        };
        static LAST: AtomicI32 = AtomicI32::new(-1);
        unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
            if msg == WM_POWERBROADCAST && wp as u32 == PBT_POWERSETTINGCHANGE && lp != 0 {
                let s = &*(lp as *const POWERBROADCAST_SETTING);
                if s.PowerSetting.data1 == 0x8ffee2c6 && s.DataLength >= 4 {
                    LAST.store(std::ptr::read_unaligned(s.Data.as_ptr() as *const u32) as i32, Ordering::SeqCst);
                }
                return 1;
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        unsafe fn wait_for(level: i32) -> bool {
            let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
            let mut msg = std::mem::zeroed();
            while std::time::Instant::now() < until {
                while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                if LAST.load(Ordering::SeqCst) == level {
                    return true;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            false
        }
        unsafe {
            use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
            let initialized = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let Some(b) = Brightness::connect() else { return };
            let Some(start) = b.read() else { return };
            let class: Vec<u16> = "LumenBrightnessProbe\0".encode_utf16().collect();
            let wc = WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), WS_POPUP, 0, 0, 1, 1, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null());
            let note = RegisterPowerSettingNotification(hwnd, &windows_sys::core::GUID::from_u128(BRIGHTNESS_SETTING), 0);
            assert!(note != 0);
            let start = start as i32;
            let initial = wait_for(start);
            let dip = if start > 0 { start - 1 } else { 1 };
            let started = std::time::Instant::now();
            b.set(dip as f32).unwrap();
            let changed = wait_for(dip);
            let latency = started.elapsed().as_secs_f64() * 1000.;
            b.set(start as f32).unwrap();
            let restored = wait_for(start);
            UnregisterPowerSettingNotification(note);
            DestroyWindow(hwnd);
            eprintln!("initial {initial}, change to {dip}: {changed} after {latency:.0} ms, restored to {start}: {restored}");
            assert!(changed && restored);
            drop(b);
            if initialized {
                CoUninitialize();
            }
        }
    }
    /// Write diagnostic that leaves the screen unchanged: sets the current level again.
    #[test]
    #[ignore = "writes this machine's display brightness (same value)"]
    fn built_in_panel_brightness_writes_the_current_level_back() {
        unsafe {
            use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
            let initialized = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            if let Some(b) = Brightness::connect() {
                if let Some(level) = b.read() {
                    let started = std::time::Instant::now();
                    let result = b.set(level);
                    eprintln!(
                        "WMI set {level} -> {result:?} in {:.0} ms",
                        started.elapsed().as_secs_f64() * 1000.
                    );
                    assert_eq!(result, Ok(level));
                    assert!(b.set(f32::NAN).is_err() && b.set(101.).is_err());
                }
            }
            if initialized {
                CoUninitialize();
            }
        }
    }
    /// Read-only diagnostic: reports whether this machine's panel is supported.
    #[test]
    #[ignore = "queries this machine's display through WMI"]
    fn built_in_panel_brightness_reads_through_wmi() {
        unsafe {
            use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
            let initialized = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let started = std::time::Instant::now();
            let level = Brightness::connect().and_then(|b| b.read());
            eprintln!(
                "WMI brightness: {:?} (read in {:.0} ms)",
                level,
                started.elapsed().as_secs_f64() * 1000.
            );
            if let Some(level) = level {
                assert!((0. ..=100.).contains(&level));
            }
            if initialized {
                CoUninitialize();
            }
        }
    }
}
