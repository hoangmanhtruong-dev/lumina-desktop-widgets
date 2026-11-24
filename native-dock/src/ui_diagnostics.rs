use std::{
    sync::{
        atomic::{AtomicU32, AtomicU64, Ordering::Relaxed},
        mpsc::{sync_channel, RecvTimeoutError, SyncSender},
        OnceLock,
    },
    thread::{self, ThreadId},
    time::{Duration, Instant},
};

#[derive(Clone, Copy)]
pub enum Operation {
    Dispatch = 1,
    DwmFlush,
    SaveConfig,
    ChangeLayout,
    Startup,
}

fn name(code: u32) -> &'static str {
    match code >> 24 {
        1 => "dispatch",
        2 => "dwm-flush",
        3 => "save-config",
        4 => "change-layout",
        5 => "startup",
        _ => "unknown",
    }
}

struct Monitor {
    ui_thread: ThreadId,
    active: AtomicU64,
    serial: AtomicU32,
    slow: SyncSender<(u32, Duration)>,
}

static MONITOR: OnceLock<Monitor> = OnceLock::new();
const POLL: Duration = Duration::from_millis(250);
const SLOW: Duration = Duration::from_millis(150);
const STALL: Duration = Duration::from_secs(2);

pub fn start() {
    if MONITOR.get().is_some() {
        return;
    }
    let (slow, rx) = sync_channel(16);
    let _ = MONITOR.set(Monitor {
        ui_thread: thread::current().id(),
        active: AtomicU64::new(0),
        serial: AtomicU32::new(0),
        slow,
    });
    let _ = thread::Builder::new()
        .name("lumen-ui-monitor".into())
        .spawn(move || {
            let monitor = MONITOR.get().unwrap();
            let mut observed = 0;
            let mut since = Instant::now();
            let mut reported = false;
            loop {
                match rx.recv_timeout(POLL) {
                    Ok((code, elapsed)) => report("slow UI operation", code, elapsed),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
                let active = monitor.active.load(Relaxed);
                if active != observed {
                    observed = active;
                    since = Instant::now();
                    reported = false;
                } else if active != 0 && !reported && since.elapsed() >= STALL {
                    report(
                        "UI operation still in progress",
                        active as u32,
                        since.elapsed(),
                    );
                    reported = true;
                }
            }
        });
}

fn report(reason: &str, code: u32, duration: Duration) {
    crate::logger::warn(
        "ui-health",
        format!(
            "{reason}: {} detail=0x{:04x} duration_ms={}",
            name(code),
            code & 0x00ff_ffff,
            duration.as_millis()
        ),
    );
}

pub struct Span {
    monitor: &'static Monitor,
    previous: u64,
    code: u32,
    started: Instant,
}

pub fn span(operation: Operation, detail: u32) -> Option<Span> {
    let monitor = MONITOR.get()?;
    if thread::current().id() != monitor.ui_thread {
        return None;
    }
    let code = ((operation as u32) << 24) | (detail & 0x00ff_ffff);
    let serial = monitor.serial.fetch_add(1, Relaxed);
    let previous = monitor
        .active
        .swap((u64::from(serial) << 32) | u64::from(code), Relaxed);
    Some(Span {
        monitor,
        previous,
        code,
        started: Instant::now(),
    })
}

impl Drop for Span {
    fn drop(&mut self) {
        self.monitor.active.store(self.previous, Relaxed);
        let elapsed = self.started.elapsed();
        if elapsed >= SLOW {
            let _ = self.monitor.slow.try_send((self.code, elapsed));
        }
    }
}
