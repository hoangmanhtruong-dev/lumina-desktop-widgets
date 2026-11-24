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
    pub icon: WeatherIcon,
    pub humidity: u32,
    pub wind_kmh: f32,
    pub forecast: Vec<DayForecast>,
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
    pub template: crate::settings_ui::WidgetTemplate,
    pub tint: f32,
    pub frost_strength: f32,
    pub blur: f32,
    pub palette: String,
    pub use_fahrenheit: bool,
    pub city: String,
    pub language: String,
    /// Name the user gave their "Use my location" position; empty = automatic.
    pub place_name: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: 1,
            open: false,
            floating: false,
            position: None,
            size: [280, 210],
            opacity: 100.,
            template: Default::default(),
            tint: 40.,
            frost_strength: 100.,
            blur: 4.,
            palette: "gradient:ocean".into(),
            use_fahrenheit: false,
            city: String::new(),
            language: "auto".into(),
            place_name: String::new(),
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
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        crate::model::write_config(&own, &bytes).map_err(|e| e.to_string())
    }
}
