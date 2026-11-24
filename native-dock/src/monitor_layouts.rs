use std::{
    path::Path,
    sync::{
        atomic::{AtomicU8, Ordering::Relaxed},
        mpsc::{self, Sender},
        Arc,
    },
    time::Duration,
};

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub struct Rules {
    pub connected: Option<Target>,
    pub disconnected: Option<Target>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum Target {
    Preset(crate::layouts::Layout),
    Personal(String),
}

impl Target {
    pub fn key(&self) -> String {
        match self {
            Self::Preset(layout) => format!("preset:{}", layout.key()),
            Self::Personal(name) => format!("layout:{name}"),
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        if let Some(preset) = key.strip_prefix("preset:") {
            crate::layouts::Layout::ALL
                .into_iter()
                .find(|layout| layout.key() == preset)
                .map(Self::Preset)
        } else {
            key.strip_prefix("layout:")
                .map(|name| Self::Personal(name.into()))
        }
    }
}

impl Rules {
    pub fn load(root: &Path) -> Result<Self, String> {
        match std::fs::read(root.join("config/monitor-layouts.json")) {
            Ok(data) => serde_json::from_slice(&data)
                .map_err(|error| format!("Cannot read monitor layout rules: {error}")),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error.to_string()),
        }
    }

    pub fn save(&self, root: &Path) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(self).map_err(|error| error.to_string())?;
        crate::model::write_config(&root.join("config/monitor-layouts.json"), &bytes)
            .map_err(|error| error.to_string())
    }

    pub fn enabled(&self) -> bool {
        self.connected.is_some() || self.disconnected.is_some()
    }

    pub fn layout(&self, external: bool) -> Option<&Target> {
        if external {
            self.connected.as_ref()
        } else {
            self.disconnected.as_ref()
        }
    }
}

#[derive(Default)]
struct Stability {
    candidate: Option<bool>,
}

impl Stability {
    fn sample(&mut self, current: Option<bool>) -> Option<bool> {
        let stable = current.filter(|_| self.candidate == current);
        self.candidate = current;
        stable
    }
}

pub struct Watcher {
    current: Arc<AtomicU8>,
    last: Option<bool>,
    // Dropping the sender wakes the worker even if its sample interval has not elapsed.
    _stop: Sender<()>,
}

impl Watcher {
    pub fn start() -> std::io::Result<Self> {
        let current = Arc::new(AtomicU8::new(0));
        let published = Arc::clone(&current);
        let (stop, wait) = mpsc::channel();
        std::thread::Builder::new()
            .name("lumina-monitor-layouts".into())
            .spawn(move || {
                let mut stability = Stability::default();
                loop {
                    if let Some(connected) =
                        stability.sample(crate::controls::external_monitor_active().ok())
                    {
                        published.store(if connected { 2 } else { 1 }, Relaxed);
                    }
                    if !matches!(
                        wait.recv_timeout(Duration::from_secs(1)),
                        Err(mpsc::RecvTimeoutError::Timeout)
                    ) {
                        break;
                    }
                }
            })?;
        Ok(Self {
            current,
            last: None,
            _stop: stop,
        })
    }

    pub fn transition(&mut self) -> Option<bool> {
        let value = match self.current.load(Relaxed) {
            1 => false,
            2 => true,
            _ => return None,
        };
        let old = self.last.replace(value)?;
        (old != value).then_some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monitor_switch_ignores_initial_state_duplicates_and_transient_samples() {
        let (stop, _wait) = mpsc::channel();
        let mut watcher = Watcher {
            current: Arc::new(AtomicU8::new(0)),
            last: None,
            _stop: stop,
        };
        let mut stability = Stability::default();
        let samples = [
            Some(false),
            Some(false),
            Some(true),
            None,
            Some(false),
            Some(false),
            Some(true),
            Some(true),
            Some(true),
            Some(false),
            Some(false),
        ];
        let mut transitions = vec![];
        for sample in samples {
            if let Some(value) = stability.sample(sample) {
                watcher.current.store(if value { 2 } else { 1 }, Relaxed);
            }
            transitions.extend(watcher.transition());
        }
        assert_eq!(transitions, [true, false]);
    }

    #[test]
    fn monitor_rules_round_trip_with_either_direction_disabled() {
        let folder =
            std::env::temp_dir().join(format!("lumina-monitor-rules-{}", std::process::id()));
        let rules = Rules {
            connected: Some(Target::Personal("Công việc".into())),
            disconnected: None,
        };
        rules.save(&folder).unwrap();
        let loaded = Rules::load(&folder).unwrap();
        assert_eq!(loaded, rules);
        assert_eq!(
            loaded.layout(true),
            Some(&Target::Personal("Công việc".into()))
        );
        assert_eq!(
            Target::from_key("preset:work"),
            Some(Target::Preset(crate::layouts::Layout::Work))
        );
        assert_eq!(loaded.layout(false), None);
        std::fs::remove_file(folder.join("config/monitor-layouts.json")).unwrap();
        std::fs::remove_dir(folder.join("config")).unwrap();
        std::fs::remove_dir(folder).unwrap();
    }
}
