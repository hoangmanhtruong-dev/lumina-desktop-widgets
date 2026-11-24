use serde::{Deserialize, Serialize};
use std::{fs, mem::zeroed, path::Path};
use windows_sys::Win32::{
    System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
    System::SystemInformation::GetTickCount64,
};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    pub version: u32,
    pub open: bool,
    pub floating: bool,
    pub position: Option<[i32; 2]>,
    pub size: [i32; 2],
    pub opacity: f32,
    pub template: crate::settings_ui::WidgetTemplate,
    pub tint: f32,
    pub frost_strength: f32,
    pub blur: f32,
    pub palette: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: 1,
            open: true,
            floating: false,
            position: None,
            size: [270, 180],
            opacity: 100.,
            template: Default::default(),
            tint: 40.,
            frost_strength: 100.,
            blur: 4.,
            palette: "gradient:ocean".into(),
        }
    }
}

impl Config {
    pub fn load(root: &Path) -> Result<Self, String> {
        let own = root.join("config/native-battery.json");
        if own.exists() {
            let data = fs::read(&own).map_err(|e| e.to_string())?;
            serde_json::from_slice(&data).map_err(|e| e.to_string())
        } else {
            Ok(Self::default())
        }
    }

    pub fn save(&self, root: &Path) -> Result<(), String> {
        let own = root.join("config/native-battery.json");
        std::fs::create_dir_all(own.parent().unwrap()).ok();
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(&own, bytes).map_err(|e| e.to_string())
    }
}

#[derive(Clone, Debug)]
pub struct PowerState {
    pub ac_online: bool,
    pub battery_present: bool,
    pub charging: bool,
    pub percent: u8,
    pub time_remaining_secs: Option<u32>,
    pub uptime_secs: u64,
}

impl Default for PowerState {
    fn default() -> Self {
        let mut s = Self {
            ac_online: true,
            battery_present: true,
            charging: false,
            percent: 100,
            time_remaining_secs: None,
            uptime_secs: 0,
        };
        s.sample();
        s
    }
}

impl PowerState {
    pub fn sample(&mut self) -> bool {
        let before = self.display_values();
        unsafe {
            let mut status: SYSTEM_POWER_STATUS = zeroed();
            if GetSystemPowerStatus(&mut status) != 0 {
                self.ac_online = status.ACLineStatus == 1;
                self.battery_present = (status.BatteryFlag & 128) == 0;
                self.charging = (status.BatteryFlag & 8) != 0;
                if status.BatteryLifePercent <= 100 {
                    self.percent = status.BatteryLifePercent;
                } else {
                    self.percent = 100;
                }
                if status.BatteryLifeTime != u32::MAX && status.BatteryLifeTime > 0 {
                    self.time_remaining_secs = Some(status.BatteryLifeTime);
                } else {
                    self.time_remaining_secs = None;
                }
            }
            self.uptime_secs = GetTickCount64() / 1000;
        }
        before != self.display_values()
    }

    fn display_values(&self) -> (bool, bool, bool, u8, Option<u32>, u64) {
        (
            self.ac_online,
            self.battery_present,
            self.charging,
            self.percent,
            self.time_remaining_secs.map(|seconds| seconds / 60),
            self.uptime_secs / 60,
        )
    }
}
