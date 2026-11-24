use serde::{Deserialize, Serialize};
use std::{fs, mem::size_of, mem::zeroed, path::Path};
use windows_sys::Win32::{
    Foundation::FILETIME,
    Storage::FileSystem::GetDiskFreeSpaceExW,
    System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
    System::Threading::GetSystemTimes,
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
            size: [280, 200],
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
        let own = root.join("config/native-sysmon.json");
        if own.exists() {
            let data = fs::read(&own).map_err(|e| e.to_string())?;
            serde_json::from_slice(&data).map_err(|e| e.to_string())
        } else {
            Ok(Self::default())
        }
    }

    pub fn save(&self, root: &Path) -> Result<(), String> {
        let own = root.join("config/native-sysmon.json");
        std::fs::create_dir_all(own.parent().unwrap()).ok();
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(&own, bytes).map_err(|e| e.to_string())
    }
}

pub struct Metrics {
    pub cpu_percent: f32,
    pub ram_percent: f32,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub disk_free_gb: f32,
    pub disk_total_gb: f32,
    pub disk_percent: f32,
    pub cpu_history: Vec<f32>,
    prev_idle: u64,
    prev_kernel: u64,
    prev_user: u64,
}

fn filetime_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

impl Default for Metrics {
    fn default() -> Self {
        let mut m = Self {
            cpu_percent: 0.,
            ram_percent: 0.,
            ram_used_gb: 0.,
            ram_total_gb: 0.,
            disk_free_gb: 0.,
            disk_total_gb: 0.,
            disk_percent: 0.,
            cpu_history: vec![0.; 24],
            prev_idle: 0,
            prev_kernel: 0,
            prev_user: 0,
        };
        m.sample();
        m
    }
}

impl Metrics {
    pub fn sample(&mut self) {
        unsafe {
            // 1. CPU Usage
            let mut idle: FILETIME = zeroed();
            let mut kernel: FILETIME = zeroed();
            let mut user: FILETIME = zeroed();
            if GetSystemTimes(&mut idle, &mut kernel, &mut user) != 0 {
                let cur_idle = filetime_to_u64(idle);
                let cur_kernel = filetime_to_u64(kernel);
                let cur_user = filetime_to_u64(user);

                if self.prev_kernel > 0 || self.prev_user > 0 {
                    let total = (cur_kernel.wrapping_sub(self.prev_kernel))
                        + (cur_user.wrapping_sub(self.prev_user));
                    let idle_delta = cur_idle.wrapping_sub(self.prev_idle);
                    if total > 0 && total >= idle_delta {
                        let pct = (1.0 - (idle_delta as f32 / total as f32)) * 100.0;
                        self.cpu_percent = pct.clamp(0., 100.);
                    }
                }
                self.prev_idle = cur_idle;
                self.prev_kernel = cur_kernel;
                self.prev_user = cur_user;

                self.cpu_history.push(self.cpu_percent);
                if self.cpu_history.len() > 24 {
                    self.cpu_history.remove(0);
                }
            }

            // 2. RAM Usage
            let mut mem: MEMORYSTATUSEX = zeroed();
            mem.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
            if GlobalMemoryStatusEx(&mut mem) != 0 {
                self.ram_percent = mem.dwMemoryLoad as f32;
                let total = mem.ullTotalPhys as f32 / (1024.0 * 1024.0 * 1024.0);
                let avail = mem.ullAvailPhys as f32 / (1024.0 * 1024.0 * 1024.0);
                self.ram_total_gb = total;
                self.ram_used_gb = (total - avail).max(0.);
            }

            // 3. Disk Usage (C:\)
            let mut free_bytes_avail: u64 = 0;
            let mut total_bytes: u64 = 0;
            let mut total_free: u64 = 0;
            let path: Vec<u16> = "C:\\\0".encode_utf16().collect();
            if GetDiskFreeSpaceExW(
                path.as_ptr(),
                &mut free_bytes_avail,
                &mut total_bytes,
                &mut total_free,
            ) != 0
            {
                let total = total_bytes as f32 / (1024.0 * 1024.0 * 1024.0);
                let free = free_bytes_avail as f32 / (1024.0 * 1024.0 * 1024.0);
                self.disk_total_gb = total;
                self.disk_free_gb = free;
                if total > 0. {
                    self.disk_percent = ((total - free) / total * 100.).clamp(0., 100.);
                }
            }
        }
    }
}
