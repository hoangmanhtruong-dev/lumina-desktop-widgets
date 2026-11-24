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
            WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_INFINITE,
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
        let _ = rows.Next(WBEM_INFINITE, &mut row, &mut returned);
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
