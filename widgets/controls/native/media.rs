//! "Now Playing" for Control Center: Windows media sessions (SMTC) on a
//! private WinRT thread, fully event-driven.
//!
//! The worker blocks on its request channel. Windows wakes it through
//! `SessionsChanged`, `CurrentSessionChanged` and, per session,
//! `MediaPropertiesChanged`, `PlaybackInfoChanged` and
//! `TimelinePropertiesChanged`; the handlers only send `Refresh` (Windows asks
//! handlers not to block). Each refresh publishes a [`Snapshot`] and posts
//! [`MEDIA_CHANGED`] to the widget. Thumbnails are decoded, cropped, rounded
//! and averaged here, once per track.
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, AtomicIsize, Ordering},
        mpsc, Arc, Mutex,
    },
    time::Instant,
};
use windows::{
    Foundation::TypedEventHandler,
    Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
    },
    Storage::Streams::DataReader,
};
use windows_sys::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{PostMessageW, WM_APP},
};

/// Posted to the widget when a new [`Snapshot`] is waiting.
pub const MEDIA_CHANGED: u32 = WM_APP + 182;
/// Edge of the square thumbnail handed to the widget, in pixels.
pub const THUMB_PX: u32 = 112;
const THUMB_RADIUS: f32 = 16.;
const MAX_THUMB_BYTES: u32 = 4 * 1024 * 1024;

enum Request {
    Refresh,
    Toggle,
    Next,
    Previous,
    /// Show the next session (when several apps play media).
    Switch,
    /// Jump to this many seconds into the shown track.
    Seek(f64),
    Quit,
}

/// Cover art: square, rounded, premultiplied RGBA, plus its average colour.
#[derive(Clone, Debug)]
pub struct Thumb {
    pub key: String,
    pub rgba: Arc<Vec<u8>>,
    /// Average colour as a COLORREF (`0x00BBGGRR`).
    pub average: u32,
}
#[derive(Clone, Debug)]
pub struct MediaSession {
    /// Windows app id of the session (raw), used to address it.
    id: String,
    /// Friendly source name (Chrome, Spotify…).
    pub app: String,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub can_toggle: bool,
    pub can_next: bool,
    pub can_previous: bool,
    pub can_seek: bool,
    /// Timeline start (seconds); Windows positions are absolute.
    start: f64,
    /// Seconds into the track when captured; see [`MediaSession::position`].
    position: f64,
    pub duration: f64,
    captured: Instant,
    pub thumb: Option<Thumb>,
}
impl MediaSession {
    /// Identity of the shown track (changes trigger the cross-fade).
    pub fn track_key(&self) -> String {
        format!("{}\u{1}{}\u{1}{}", self.app, self.title, self.artist)
    }
    /// Raw Windows app id (AUMID or executable) of the session.
    pub fn app_id(&self) -> &str {
        &self.id
    }
    /// Optimistic play/pause before Windows confirms it.
    pub fn set_playing(&mut self, playing: bool) {
        self.position = self.position();
        self.captured = Instant::now();
        self.playing = playing;
    }
    /// Optimistic seek before Windows confirms it.
    pub fn set_position(&mut self, seconds: f64) {
        self.position = seconds;
        self.captured = Instant::now();
    }
    /// Playback position now, advancing while playing.
    pub fn position(&self) -> f64 {
        let moved = if self.playing { self.captured.elapsed().as_secs_f64() } else { 0. };
        let p = self.position + moved;
        if self.duration > 0. {
            p.clamp(0., self.duration)
        } else {
            p.max(0.)
        }
    }
    #[cfg(test)]
    pub fn sample(app: &str, title: &str, playing: bool) -> Self {
        Self {
            id: app.into(),
            app: app.into(),
            title: title.into(),
            artist: "Artist".into(),
            playing,
            can_toggle: true,
            can_next: true,
            can_previous: true,
            can_seek: true,
            start: 0.,
            position: 42.,
            duration: 200.,
            captured: Instant::now(),
            thumb: None,
        }
    }
}
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub sessions: Vec<MediaSession>,
    pub active: usize,
}
impl Snapshot {
    pub fn current(&self) -> Option<&MediaSession> {
        self.sessions.get(self.active)
    }
}

pub struct Client {
    tx: mpsc::Sender<Request>,
    pub rx: mpsc::Receiver<Snapshot>,
    target: Arc<AtomicIsize>,
}
impl Client {
    pub fn start() -> Self {
        let (tx, requests) = mpsc::channel();
        let (results, rx) = mpsc::channel();
        let target = Arc::new(AtomicIsize::new(0));
        let worker_target = target.clone();
        let wake = tx.clone();
        let _ = std::thread::Builder::new()
            .name("lumen-now-playing".into())
            .spawn(move || run(requests, wake, results, worker_target));
        Self { tx, rx, target }
    }
    pub fn attach(&self, hwnd: HWND) {
        self.target.store(hwnd as isize, Ordering::Release);
    }
    pub fn toggle(&self) {
        let _ = self.tx.send(Request::Toggle);
    }
    pub fn next(&self) {
        let _ = self.tx.send(Request::Next);
    }
    pub fn previous(&self) {
        let _ = self.tx.send(Request::Previous);
    }
    pub fn switch(&self) {
        let _ = self.tx.send(Request::Switch);
    }
    pub fn seek(&self, seconds: f64) {
        if seconds.is_finite() && seconds >= 0. {
            let _ = self.tx.send(Request::Seek(seconds));
        }
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        self.target.store(0, Ordering::Release);
        let _ = self.tx.send(Request::Quit);
    }
}

/// Session event registrations, removed before the worker exits.
struct Watched {
    session: Session,
    tokens: [i64; 3],
}
impl Watched {
    fn unregister(&self) {
        let _ = self.session.RemoveMediaPropertiesChanged(self.tokens[0]);
        let _ = self.session.RemovePlaybackInfoChanged(self.tokens[1]);
        let _ = self.session.RemoveTimelinePropertiesChanged(self.tokens[2]);
    }
}

fn run(
    requests: mpsc::Receiver<Request>,
    wake: mpsc::Sender<Request>,
    results: mpsc::Sender<Snapshot>,
    target: Arc<AtomicIsize>,
) {
    use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};
    let initialized = unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok();
    let publish = |snapshot: Snapshot| {
        if results.send(snapshot).is_err() {
            return false;
        }
        let hwnd = target.load(Ordering::Acquire) as HWND;
        if !hwnd.is_null() {
            unsafe { PostMessageW(hwnd, MEDIA_CHANGED, 0, 0) };
        }
        true
    };
    // Coalesce event bursts (one track change fires several events).
    let dirty = Arc::new(AtomicBool::new(false));
    let wake = Arc::new(Mutex::new(wake));
    let notify = {
        let dirty = dirty.clone();
        move || {
            if !dirty.swap(true, Ordering::AcqRel) {
                if let Ok(tx) = wake.lock() {
                    let _ = tx.send(Request::Refresh);
                }
            }
        }
    };
    let manager = Manager::RequestAsync().and_then(|op| op.join()).ok();
    let mut manager_tokens = vec![];
    if let Some(manager) = &manager {
        let n = notify.clone();
        if let Ok(t) = manager.SessionsChanged(&TypedEventHandler::new(move |_, _| {
            n();
            Ok(())
        })) {
            manager_tokens.push((true, t));
        }
        let n = notify.clone();
        if let Ok(t) = manager.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
            n();
            Ok(())
        })) {
            manager_tokens.push((false, t));
        }
    }
    let mut watched: Vec<(String, Watched)> = vec![];
    let mut pinned: Option<String> = None;
    let mut thumbs: HashMap<String, Option<Thumb>> = HashMap::new();
    let mut last: Option<Snapshot>;
    // Publish, then sleep until Windows or the widget asks for something.
    loop {
        dirty.store(false, Ordering::Release);
        let snapshot = match &manager {
            Some(manager) => collect(manager, &mut watched, &notify, &pinned, &mut thumbs),
            None => Snapshot::default(),
        };
        last = Some(snapshot.clone());
        if !publish(snapshot) {
            break;
        }
        let request = match requests.recv() {
            Ok(Request::Quit) | Err(_) => break,
            Ok(request) => request,
        };
        let active = last.as_ref().and_then(|s| {
            let key = s.current().map(|c| c.id.clone())?;
            watched.iter().find(|(k, _)| *k == key).map(|(_, w)| w.session.clone())
        });
        match request {
            Request::Toggle | Request::Next | Request::Previous => {
                if let Some(session) = active {
                    let op = match request {
                        Request::Toggle => session.TryTogglePlayPauseAsync(),
                        Request::Next => session.TrySkipNextAsync(),
                        _ => session.TrySkipPreviousAsync(),
                    };
                    let _ = op.and_then(|op| op.join());
                }
            }
            Request::Seek(seconds) => {
                let start = last.as_ref().and_then(|s| s.current()).map_or(0., |c| c.start);
                if let Some(session) = active {
                    let ticks = ((start + seconds) * 1e7) as i64;
                    let _ = session.TryChangePlaybackPositionAsync(ticks).and_then(|op| op.join());
                }
            }
            Request::Switch => {
                if let Some(s) = &last {
                    if s.sessions.len() > 1 {
                        pinned = Some(s.sessions[(s.active + 1) % s.sessions.len()].id.clone());
                    }
                }
            }
            _ => {}
        }
    }
    for (_, w) in &watched {
        w.unregister();
    }
    if let Some(manager) = &manager {
        for (sessions, token) in manager_tokens {
            let _ = if sessions {
                manager.RemoveSessionsChanged(token)
            } else {
                manager.RemoveCurrentSessionChanged(token)
            };
        }
    }
    drop(watched);
    drop(manager);
    if initialized {
        unsafe { RoUninitialize() };
    }
}

/// Reads every session, (re)subscribes to their events and picks the one to show.
fn collect(
    manager: &Manager,
    watched: &mut Vec<(String, Watched)>,
    notify: &(impl Fn() + Clone + Send + Sync + 'static),
    pinned: &Option<String>,
    thumbs: &mut HashMap<String, Option<Thumb>>,
) -> Snapshot {
    let sessions: Vec<Session> = manager
        .GetSessions()
        .map(|list| list.into_iter().collect())
        .unwrap_or_default();
    let ids: Vec<String> = sessions
        .iter()
        .map(|s| s.SourceAppUserModelId().map(|h| h.to_string()).unwrap_or_default())
        .collect();
    // Re-subscribe only when the set of sessions changed.
    if watched.len() != ids.len() || watched.iter().zip(&ids).any(|((k, _), id)| k != id) {
        for (_, w) in watched.iter() {
            w.unregister();
        }
        watched.clear();
        for (session, id) in sessions.iter().zip(&ids) {
            let (a, b, c) = (notify.clone(), notify.clone(), notify.clone());
            let tokens = [
                session
                    .MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
                        a();
                        Ok(())
                    }))
                    .unwrap_or_default(),
                session
                    .PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
                        b();
                        Ok(())
                    }))
                    .unwrap_or_default(),
                session
                    .TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| {
                        c();
                        Ok(())
                    }))
                    .unwrap_or_default(),
            ];
            watched.push((
                id.clone(),
                Watched {
                    session: session.clone(),
                    tokens,
                },
            ));
        }
    }
    let current_id = manager
        .GetCurrentSession()
        .and_then(|s| s.SourceAppUserModelId())
        .map(|h| h.to_string())
        .ok();
    let mut out: Vec<MediaSession> = sessions
        .iter()
        .zip(&ids)
        .filter_map(|(s, id)| read_session(s, id))
        .collect();
    out.retain(|s| !s.title.is_empty() || s.playing);
    let pick = |pred: &dyn Fn(&MediaSession) -> bool| out.iter().position(|s| pred(s));
    let active = pinned
        .as_ref()
        .and_then(|p| pick(&|s| &s.id == p))
        .or_else(|| pick(&|s| s.playing))
        .or_else(|| {
            current_id
                .as_ref()
                .and_then(|id| pick(&|s| &s.id == id))
        })
        .unwrap_or(0);
    // Cover art for the shown session only, once per track.
    if let Some(shown) = out.get(active).cloned() {
        let key = shown.track_key();
        if !thumbs.contains_key(&key) {
            let thumb = sessions
                .iter()
                .zip(&ids)
                .find(|(_, id)| **id == shown.id)
                .and_then(|(s, _)| read_thumb(s, &key));
            if thumbs.len() >= 8 {
                thumbs.clear();
            }
            thumbs.insert(key.clone(), thumb);
        }
        out[active].thumb = thumbs.get(&key).cloned().flatten();
    }
    // Show friendly app names once matching (by id) is done.
    for s in &mut out {
        s.app = crate::music::smtc::friendly_source_name(&s.app);
    }
    Snapshot { sessions: out, active }
}
fn read_session(session: &Session, id: &str) -> Option<MediaSession> {
    let props = session.TryGetMediaPropertiesAsync().and_then(|op| op.join()).ok();
    let (title, artist) = props
        .as_ref()
        .map(|p| {
            let title = p.Title().map(|h| h.to_string()).unwrap_or_default();
            let artist = p
                .Artist()
                .map(|h| h.to_string())
                .ok()
                .filter(|a| !a.is_empty())
                .or_else(|| p.AlbumArtist().map(|h| h.to_string()).ok())
                .unwrap_or_default();
            (title, artist)
        })
        .unwrap_or_default();
    let info = session.GetPlaybackInfo().ok();
    let playing = info
        .as_ref()
        .and_then(|i| i.PlaybackStatus().ok())
        .is_some_and(|s| s == PlaybackStatus::Playing);
    let controls = info.as_ref().and_then(|i| i.Controls().ok());
    let flag = |f: &dyn Fn(&windows::Media::Control::GlobalSystemMediaTransportControlsSessionPlaybackControls) -> windows::core::Result<bool>| {
        controls.as_ref().and_then(|c| f(c).ok()).unwrap_or(false)
    };
    let (mut position, mut duration, mut start) = (0., 0., 0.);
    if let Ok(t) = session.GetTimelineProperties() {
        let seconds = |d: windows::Foundation::TimeSpan| d.Duration as f64 / 1e7;
        start = t.StartTime().map(seconds).unwrap_or(0.);
        let end = t.EndTime().map(seconds).unwrap_or(0.);
        position = t.Position().map(seconds).unwrap_or(0.) - start;
        duration = (end - start).max(0.);
        if playing {
            // Windows reports the position as of LastUpdatedTime.
            if let Ok(updated) = t.LastUpdatedTime() {
                let mut now = windows_sys::Win32::Foundation::FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
                unsafe { windows_sys::Win32::System::SystemInformation::GetSystemTimeAsFileTime(&mut now) };
                let now = ((now.dwHighDateTime as i64) << 32) | now.dwLowDateTime as i64;
                let behind = (now - updated.UniversalTime) as f64 / 1e7;
                if updated.UniversalTime > 0 && (0. ..3600.).contains(&behind) {
                    position += behind;
                }
            }
        }
    }
    Some(MediaSession {
        id: id.to_owned(),
        app: id.to_owned(),
        title,
        artist,
        playing,
        can_toggle: flag(&|c| c.IsPlayPauseToggleEnabled()),
        can_next: flag(&|c| c.IsNextEnabled()),
        can_previous: flag(&|c| c.IsPreviousEnabled()),
        can_seek: flag(&|c| c.IsPlaybackPositionEnabled()),
        start,
        position,
        duration,
        captured: Instant::now(),
        thumb: None,
    })
}

fn read_thumb(session: &Session, key: &str) -> Option<Thumb> {
    let props = session.TryGetMediaPropertiesAsync().and_then(|op| op.join()).ok()?;
    let reference = props.Thumbnail().ok()?;
    let stream = reference.OpenReadAsync().and_then(|op| op.join()).ok()?;
    let size = u32::try_from(stream.Size().ok()?).ok()?.min(MAX_THUMB_BYTES);
    if size == 0 {
        return None;
    }
    let reader = DataReader::CreateDataReader(&stream).ok()?;
    let loaded = reader.LoadAsync(size).and_then(|op| op.join()).ok()?;
    let mut bytes = vec![0u8; loaded as usize];
    reader.ReadBytes(&mut bytes).ok()?;
    let (rgba, average) = prepare_thumb(&bytes)?;
    Some(Thumb {
        key: key.to_owned(),
        rgba: Arc::new(rgba),
        average,
    })
}

/// Decodes cover art, crops it to a centred square, rounds its corners and
/// returns premultiplied RGBA with the average colour (COLORREF).
pub fn prepare_thumb(bytes: &[u8]) -> Option<(Vec<u8>, u32)> {
    let image = image::load_from_memory(bytes).ok()?;
    let square = image
        .resize_to_fill(THUMB_PX, THUMB_PX, image::imageops::FilterType::Triangle)
        .to_rgba8();
    let (mut sum, mut count) = ([0u64; 3], 0u64);
    for p in square.pixels() {
        for c in 0..3 {
            sum[c] += p[c] as u64;
        }
        count += 1;
    }
    let avg = |c: usize| (sum[c] / count.max(1)) as u32;
    let average = avg(0) | (avg(1) << 8) | (avg(2) << 16);
    let n = THUMB_PX as f32;
    let mut out = square.into_raw();
    for y in 0..THUMB_PX {
        for x in 0..THUMB_PX {
            // Distance outside the rounded rectangle → coverage.
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let cx = px.clamp(THUMB_RADIUS, n - THUMB_RADIUS);
            let cy = py.clamp(THUMB_RADIUS, n - THUMB_RADIUS);
            let d = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt() - THUMB_RADIUS;
            let coverage = (0.5 - d).clamp(0., 1.);
            let i = ((y * THUMB_PX + x) * 4) as usize;
            let a = (out[i + 3] as f32 * coverage).round();
            for c in 0..3 {
                out[i + c] = (out[i + c] as f32 * a / 255.).round() as u8;
            }
            out[i + 3] = a as u8;
        }
    }
    Some((out, average))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cover_art_is_square_rounded_premultiplied_and_averaged() {
        let mut img = image::RgbaImage::new(160, 90);
        for (x, _, p) in img.enumerate_pixels_mut() {
            *p = if x < 80 { image::Rgba([200, 40, 40, 255]) } else { image::Rgba([40, 40, 200, 255]) };
        }
        let mut png = vec![];
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let (rgba, average) = prepare_thumb(&png).unwrap();
        assert_eq!(rgba.len(), (THUMB_PX * THUMB_PX * 4) as usize);
        assert_eq!(rgba[3], 0, "corner is cut away");
        let mid = ((THUMB_PX / 2 * THUMB_PX + THUMB_PX / 2) * 4) as usize;
        assert_eq!(rgba[mid + 3], 255, "centre is opaque");
        assert!(rgba.chunks_exact(4).all(|p| p[0] <= p[3] && p[2] <= p[3]), "premultiplied");
        let (r, b) = (average & 255, (average >> 16) & 255);
        assert!((100..140).contains(&r) && (100..140).contains(&b), "{average:06x}");
        assert!(prepare_thumb(b"not an image").is_none());
    }
    /// Read-only diagnostic against the real Windows session manager.
    #[test]
    #[ignore = "reads this machine's media sessions"]
    fn live_sessions_arrive_without_polling() {
        let started = Instant::now();
        let client = Client::start();
        let first = client.rx.recv_timeout(std::time::Duration::from_secs(5)).expect("first snapshot");
        eprintln!("first snapshot after {:.0} ms", started.elapsed().as_secs_f64() * 1000.);
        for (i, s) in first.sessions.iter().enumerate() {
            eprintln!(
                "{} {} | {} | {} | playing={} duration={:.0}s thumb={}",
                if i == first.active { "*" } else { " " },
                s.app,
                s.title,
                s.artist,
                s.playing,
                s.duration,
                s.thumb.is_some()
            );
        }
        // No events → no further snapshots (the worker sleeps instead of polling).
        let quiet = client.rx.recv_timeout(std::time::Duration::from_millis(1500));
        eprintln!("extra snapshots while idle: {}", quiet.is_ok() as u32 + client.rx.try_iter().count() as u32);
        drop(client);
    }
    #[test]
    fn position_advances_only_while_playing_and_stays_in_the_track() {
        let mut s = MediaSession::sample("Spotify", "Song", true);
        s.captured = Instant::now() - std::time::Duration::from_secs(10);
        assert!((s.position() - 52.).abs() < 0.5);
        s.playing = false;
        assert!((s.position() - 42.).abs() < 0.01);
        s.playing = true;
        s.captured = Instant::now() - std::time::Duration::from_secs(1000);
        assert_eq!(s.position(), 200.);
        assert_ne!(
            MediaSession::sample("Chrome", "A", true).track_key(),
            MediaSession::sample("Chrome", "B", true).track_key()
        );
    }
}
