use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum WeatherIcon {
    Sun,
    SunCloud,
    Cloud,
    Rain,
    Thunder,
    Snow,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct DayForecast {
    pub day_name: String,
    pub icon: WeatherIcon,
    pub temp_high: i32,
    pub temp_low: i32,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct WeatherReport {
    pub temp_c: f32,
    pub condition: String,
    pub icon: WeatherIcon,
    pub humidity: u32,
    pub wind_kmh: f32,
    pub location: String,
    pub forecast: Vec<DayForecast>,
}

impl Default for WeatherReport {
    fn default() -> Self {
        Self {
            temp_c: 27.0,
            condition: "Partly Cloudy".into(),
            icon: WeatherIcon::SunCloud,
            humidity: 68,
            wind_kmh: 12.5,
            location: "Auto-Detect".into(),
            forecast: vec![
                DayForecast {
                    day_name: "Today".into(),
                    icon: WeatherIcon::SunCloud,
                    temp_high: 29,
                    temp_low: 22,
                },
                DayForecast {
                    day_name: "Tue".into(),
                    icon: WeatherIcon::Rain,
                    temp_high: 26,
                    temp_low: 21,
                },
                DayForecast {
                    day_name: "Wed".into(),
                    icon: WeatherIcon::Sun,
                    temp_high: 31,
                    temp_low: 23,
                },
            ],
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    pub version: u32,
    pub open: bool,
    pub floating: bool,
    pub position: Option<[i32; 2]>,
    pub size: [i32; 2],
    pub opacity: f32,
    pub tint: f32,
    pub frost_strength: f32,
    pub blur: f32,
    pub palette: String,
    pub use_fahrenheit: bool,
    pub location_name: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: 1,
            open: true,
            floating: false,
            position: None,
            size: [280, 210],
            opacity: 100.,
            tint: 40.,
            frost_strength: 100.,
            blur: 4.,
            palette: "gradient:ocean".into(),
            use_fahrenheit: false,
            location_name: "Local Area".into(),
        }
    }
}

impl Config {
    pub fn load(root: &Path) -> Result<Self, String> {
        let own = root.join("config/native-weather.json");
        if own.exists() {
            let data = fs::read(&own).map_err(|e| e.to_string())?;
            serde_json::from_slice(&data).map_err(|e| e.to_string())
        } else {
            Ok(Self::default())
        }
    }

    pub fn save(&self, root: &Path) -> Result<(), String> {
        let own = root.join("config/native-weather.json");
        std::fs::create_dir_all(own.parent().unwrap()).ok();
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(&own, bytes).map_err(|e| e.to_string())
    }
}
