use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum TimerMode {
    Focus,
    ShortBreak,
    LongBreak,
}

impl TimerMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Focus => "Focus",
            Self::ShortBreak => "Short Break",
            Self::LongBreak => "Long Break",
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
    pub template: crate::settings_ui::WidgetTemplate,
    pub tint: f32,
    pub frost_strength: f32,
    pub blur: f32,
    pub palette: String,
    pub focus_duration_mins: u32,
    pub short_break_mins: u32,
    pub long_break_mins: u32,
    pub completed_sessions: u32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: 1,
            open: true,
            floating: false,
            position: None,
            size: [270, 220],
            opacity: 100.,
            template: Default::default(),
            tint: 40.,
            frost_strength: 100.,
            blur: 4.,
            palette: "gradient:sunset".into(),
            focus_duration_mins: 25,
            short_break_mins: 5,
            long_break_mins: 15,
            completed_sessions: 3,
        }
    }
}

impl Config {
    pub fn load(root: &Path) -> Result<Self, String> {
        let own = root.join("config/native-pomodoro.json");
        if own.exists() {
            let data = fs::read(&own).map_err(|e| e.to_string())?;
            serde_json::from_slice(&data).map_err(|e| e.to_string())
        } else {
            Ok(Self::default())
        }
    }

    pub fn save(&self, root: &Path) -> Result<(), String> {
        let own = root.join("config/native-pomodoro.json");
        std::fs::create_dir_all(own.parent().unwrap()).ok();
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(&own, bytes).map_err(|e| e.to_string())
    }
}
