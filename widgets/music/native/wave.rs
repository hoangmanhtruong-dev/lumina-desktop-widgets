//! Sound wave under the Coverflow cards, driven by the real output level.
//!
//! [`Meter`] reads the default playback device's peak meter
//! (`IAudioMeterInformation`) on a worker thread, only while the wave is on
//! screen. It reads a level number; it never captures or records audio.
//! [`Wave`] keeps a short level history that ripples outward from the centre.
use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Arc,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// Widget timer id driving the wave.
pub(super) const TIMER: usize = 95;
/// How often the wave advances (and the meter is read) while playing.
pub(super) const TICK_MS: u32 = 33;
/// Levels kept: one per bar from the centre to an edge.
const HISTORY: usize = 32;
const BAR: f32 = 3.;
const GAP: f32 = 3.;

#[derive(Default)]
struct Shared {
    level: AtomicU32,
    wanted: AtomicBool,
    quit: AtomicBool,
}

pub(super) struct Meter {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}
impl Meter {
    pub fn start() -> Self {
        let shared = Arc::new(Shared::default());
        let worker = shared.clone();
        let thread = std::thread::Builder::new()
            .name("lumen-music-meter".into())
            .spawn(move || unsafe { run(&worker) })
            .ok();
        Self { shared, thread }
    }
    /// Reads the meter only while active; the device is released when idle.
    pub fn set_active(&self, active: bool) {
        if self.shared.wanted.swap(active, Ordering::AcqRel) != active && active {
            if let Some(t) = &self.thread {
                t.thread().unpark();
            }
        }
    }
    /// Latest peak, 0–1.
    pub fn level(&self) -> f32 {
        f32::from_bits(self.shared.level.load(Ordering::Acquire))
    }
}
impl Drop for Meter {
    fn drop(&mut self) {
        self.shared.quit.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
            let _ = t.join();
        }
    }
}

unsafe fn run(shared: &Shared) {
    use windows::Win32::{
        Media::Audio::{eConsole, eRender, Endpoints::IAudioMeterInformation, IMMDeviceEnumerator, MMDeviceEnumerator},
        System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED},
    };
    let initialized = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
    let acquire = || -> Option<IAudioMeterInformation> {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = devices.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        device.Activate(CLSCTX_ALL, None).ok()
    };
    let mut meter: Option<IAudioMeterInformation> = None;
    let mut acquired = Instant::now();
    while !shared.quit.load(Ordering::Acquire) {
        if !shared.wanted.load(Ordering::Acquire) {
            meter = None;
            shared.level.store(0f32.to_bits(), Ordering::Release);
            std::thread::park_timeout(Duration::from_secs(5));
            continue;
        }
        // Follow default-device changes without a notification client.
        if meter.is_none() || acquired.elapsed() > Duration::from_secs(3) {
            meter = acquire();
            acquired = Instant::now();
        }
        let peak = match meter.as_ref().map(|m| m.GetPeakValue()) {
            Some(Ok(p)) if p.is_finite() => p.clamp(0., 1.),
            Some(Err(_)) => {
                meter = None;
                0.
            }
            _ => 0.,
        };
        shared.level.store(peak.to_bits(), Ordering::Release);
        std::thread::sleep(Duration::from_millis(TICK_MS as u64));
    }
    drop(meter);
    if initialized {
        CoUninitialize();
    }
}

#[derive(Default)]
pub(super) struct Wave {
    history: VecDeque<f32>,
    level: f32,
}
impl Wave {
    /// Advances one tick with the latest peak (0 while paused).
    pub fn push(&mut self, peak: f32) {
        // Perceptual curve; quick attack, slower release so beats read clearly.
        let target = peak.clamp(0., 1.).powf(0.55);
        let rate = if target > self.level { 0.65 } else { 0.2 };
        self.level += (target - self.level) * rate;
        if self.level < 0.002 {
            self.level = 0.;
        }
        self.history.push_front(self.level);
        self.history.truncate(HISTORY);
    }
    /// Nothing left to animate.
    pub fn quiet(&self) -> bool {
        self.history.iter().all(|v| *v < 0.01)
    }
    pub fn clear(&mut self) {
        self.history.clear();
        self.level = 0.;
    }
    /// Bars mirrored around the centre: the newest level in the middle,
    /// older levels rippling out to the edges. Flat dots when silent.
    pub fn bars(&self, r: [f32; 4]) -> Vec<([f32; 4], f32)> {
        let width = r[2] - r[0];
        let height = r[3] - r[1];
        if width < 40. || height < 8. {
            return vec![];
        }
        let mut count = ((width + GAP) / (BAR + GAP)).floor() as usize;
        if count % 2 == 0 {
            count -= 1;
        }
        let half = (count / 2) as f32;
        let total = count as f32 * (BAR + GAP) - GAP;
        let x0 = r[0] + (width - total) / 2.;
        let mid = (r[1] + r[3]) / 2.;
        (0..count)
            .map(|i| {
                let d = (i as f32 - half).abs();
                let level = self.history.get(d as usize).copied().unwrap_or(0.);
                // Fixed per-bar texture and a soft taper toward the edges.
                let texture = 0.62 + 0.38 * (((d as usize * 7919) % 13) as f32 / 12.);
                let taper = 1. - (d / (half + 1.)).powi(2) * 0.55;
                let h = (height * level * texture * taper).max(BAR);
                let x = x0 + i as f32 * (BAR + GAP);
                let fade = 1. - d / (half + 1.) * 0.6;
                ([x, mid - h / 2., x + BAR, mid + h / 2.], fade)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wave_ripples_out_from_the_centre_and_settles_when_silent() {
        let mut wave = Wave::default();
        let r = [0., 0., 120., 30.];
        assert!(wave.quiet());
        let flat = wave.bars(r);
        assert!(flat.len() % 2 == 1 && flat.len() > 10);
        assert!(flat.iter().all(|(b, _)| (b[3] - b[1] - BAR).abs() < 0.01), "dots while silent");
        wave.push(1.);
        let bars = wave.bars(r);
        let centre = bars.len() / 2;
        let height = |b: &([f32; 4], f32)| b.0[3] - b.0[1];
        assert!(height(&bars[centre]) > 10., "newest level in the middle");
        assert!(height(&bars[0]) <= BAR + 0.01, "not yet at the edges");
        for _ in 0..4 {
            wave.push(1.);
        }
        assert!(height(&wave.bars(r)[centre - 3]) > 10., "ripples outward");
        // Symmetric.
        let bars = wave.bars(r);
        for i in 0..centre {
            assert!((height(&bars[i]) - height(&bars[bars.len() - 1 - i])).abs() < 0.01);
        }
        for b in &bars {
            assert!(b.0[0] >= 0. && b.0[2] <= 120. && b.0[1] >= 0. && b.0[3] <= 30.);
        }
        for _ in 0..200 {
            wave.push(0.);
        }
        assert!(wave.quiet());
    }
    #[test]
    #[ignore = "reads this machine's playback meter"]
    fn meter_reads_the_default_output() {
        let meter = Meter::start();
        meter.set_active(true);
        let mut max = 0f32;
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(50));
            max = max.max(meter.level());
        }
        eprintln!("peak over 2 s: {max:.3}");
        assert!((0. ..=1.).contains(&max));
    }
}
