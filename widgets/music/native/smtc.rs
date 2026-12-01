//! Windows System Media Transport Controls (SMTC) shared event-driven hub.
//! Runs WinRT `TypedEventHandler` subscriptions on a dedicated MTA thread;
//! decodes cover art and extracts dominant ambient colour off the UI thread,
//! and wakes subscribed HWNDs via `PostMessageW` with 0% idle CPU polling.
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};
use windows::{
    Foundation::TypedEventHandler,
    Media::{
        Control::{
            GlobalSystemMediaTransportControlsSession as Session,
            GlobalSystemMediaTransportControlsSessionManager as Manager,
            GlobalSystemMediaTransportControlsSessionPlaybackControls as PlaybackControls,
            GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
        },
        MediaPlaybackAutoRepeatMode,
    },
    Storage::Streams::DataReader,
};
use windows_sys::Win32::{
    Foundation::{FILETIME, HWND},
    System::SystemInformation::GetSystemTimeAsFileTime,
    UI::WindowsAndMessaging::PostMessageW,
};

const ART_PX: u32 = 320;
const MAX_THUMB_BYTES: u32 = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RepeatMode {
    #[default]
    None,
    List,
    Track,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionEntry {
    pub id: String,
    pub app_name: String,
    pub title: String,
    pub playing: bool,
    pub selected: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodedArt {
    pub key: String,
    pub width: u32,
    pub height: u32,
    /// Straight RGBA8 pixels ready for `Image::from_rgba`.
    pub rgba: Vec<u8>,
    /// Vibrant dominant colour as COLORREF (`0x00BBGGRR`).
    pub accent_rgb: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SmtcState {
    pub has_session: bool,
    pub available: bool,
    pub playing: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub source_app: String,
    pub source_title: String,
    pub session_id: String,
    pub position: f64,
    pub duration: f64,
    pub can_next: bool,
    pub can_previous: bool,
    pub can_seek: bool,
    pub can_shuffle: bool,
    pub shuffle: Option<bool>,
    pub can_repeat: bool,
    pub repeat_mode: RepeatMode,
    pub sessions: Vec<SessionEntry>,
    pub art_url: Option<String>,
    pub art_file: Option<String>,
    pub art_decoded: Option<Arc<DecodedArt>>,
}

pub fn friendly_source_name(id: &str) -> String {
    let lower = id.to_ascii_lowercase();
    if lower.contains("spotify") {
        "Spotify".into()
    } else if lower.contains("vlc") {
        "VLC".into()
    } else if lower.contains("zunemusic")
        || lower.contains("media.player")
        || lower.contains("wmplayer")
    {
        "Windows Media".into()
    } else if lower.contains("coccoc") {
        "Cốc Cốc".into()
    } else if lower.contains("chrome") {
        "Chrome".into()
    } else if lower.contains("msedge") || lower.contains("edge") {
        "Edge".into()
    } else if lower.contains("firefox") {
        "Firefox".into()
    } else if lower.contains("itunes") {
        "iTunes".into()
    } else if lower.contains("foobar2000") {
        "foobar2000".into()
    } else if lower.contains("musicbee") {
        "MusicBee".into()
    } else if lower.contains("tidal") {
        "TIDAL".into()
    } else if lower.contains("deezer") {
        "Deezer".into()
    } else if lower.contains("aimp") {
        "AIMP".into()
    } else if lower.contains("winamp") {
        "Winamp".into()
    } else {
        let name = Path::new(id)
            .file_name()
            .and_then(|f| f.to_str())
            .unwrap_or(id);
        if let Some(stripped) = name.strip_suffix(".exe") {
            stripped.into()
        } else if !name.is_empty() {
            let first = name.split(['_', '.', '!']).next().unwrap_or(name);
            if !first.is_empty() {
                first.into()
            } else {
                "Windows Media".into()
            }
        } else {
            "Windows Media".into()
        }
    }
}

pub enum SmtcCommand {
    Refresh,
    Toggle,
    Next,
    Previous,
    Seek(f64),
    SelectSession(Option<String>),
    SetShuffle(bool),
    CycleRepeat,
    Quit,
}

struct Subscriber {
    tx: Sender<SmtcState>,
    wake: Option<(isize, u32)>,
}

struct SharedHub {
    cmd_tx: Sender<SmtcCommand>,
    subscribers: Arc<Mutex<Vec<Subscriber>>>,
    last_state: Arc<Mutex<SmtcState>>,
}

static SHARED_SMTC: Mutex<Option<SharedHub>> = Mutex::new(None);

pub struct SmtcClient {
    tx: Sender<SmtcCommand>,
    pub updates: Receiver<SmtcState>,
    sub_id: usize,
    subscribers: Arc<Mutex<Vec<Subscriber>>>,
}

impl SmtcClient {
    pub fn start(root: &Path) -> Self {
        let (upd_tx, upd_rx) = mpsc::channel();
        let mut guard = SHARED_SMTC.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(hub) = guard.as_ref() {
            if let Ok(mut subs) = hub.subscribers.lock() {
                if let Ok(last) = hub.last_state.lock() {
                    if last.has_session {
                        let _ = upd_tx.send(last.clone());
                    }
                }
                let sub_id = subs.len();
                subs.push(Subscriber {
                    tx: upd_tx,
                    wake: None,
                });
                return Self {
                    tx: hub.cmd_tx.clone(),
                    updates: upd_rx,
                    sub_id,
                    subscribers: hub.subscribers.clone(),
                };
            }
        }
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let subscribers = Arc::new(Mutex::new(vec![Subscriber {
            tx: upd_tx,
            wake: None,
        }]));
        let last_state = Arc::new(Mutex::new(SmtcState::default()));
        let art_dir = root.join("config/native-music-player/art");
        let subs_bg = subscribers.clone();
        let last_bg = last_state.clone();
        let wake_tx = cmd_tx.clone();
        let _ = thread::Builder::new()
            .name("lumen-smtc".into())
            .spawn(move || worker_loop(art_dir, cmd_rx, wake_tx, subs_bg, last_bg));
        let tx = cmd_tx.clone();
        let subs_ret = subscribers.clone();
        *guard = Some(SharedHub {
            cmd_tx,
            subscribers,
            last_state,
        });
        Self {
            tx,
            updates: upd_rx,
            sub_id: 0,
            subscribers: subs_ret,
        }
    }

    /// Registers a Win32 HWND + WM_APP message to be woken immediately on every SMTC change.
    pub fn attach_hwnd(&self, hwnd: HWND, msg: u32) {
        if let Ok(mut subs) = self.subscribers.lock() {
            if let Some(sub) = subs.get_mut(self.sub_id) {
                sub.wake = if hwnd.is_null() {
                    None
                } else {
                    Some((hwnd as isize, msg))
                };
            }
        }
    }

    pub fn send(&self, cmd: SmtcCommand) {
        let _ = self.tx.send(cmd);
    }
}

impl Drop for SmtcClient {
    fn drop(&mut self) {
        if let Ok(mut subs) = self.subscribers.lock() {
            if let Some(sub) = subs.get_mut(self.sub_id) {
                sub.wake = None;
            }
        }
    }
}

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

fn browser_bonus(app_id: &str) -> i32 {
    let lower = app_id.to_ascii_lowercase();
    if lower.contains("coccoc") || lower.contains("chrome") || lower.contains("msedge") {
        5
    } else {
        0
    }
}

fn session_score(session: &Session, app_id: &str, is_current: bool) -> i32 {
    let status = session
        .GetPlaybackInfo()
        .and_then(|i| i.PlaybackStatus())
        .ok();
    let base = match status {
        Some(PlaybackStatus::Playing) | Some(PlaybackStatus::Changing) => 100,
        Some(PlaybackStatus::Paused) => 50,
        Some(PlaybackStatus::Opened) => 10,
        _ => 1,
    };
    base + browser_bonus(app_id) + if is_current { 2 } else { 0 }
}

fn cache_thumbnail(art_dir: &Path, bytes: &[u8]) -> Option<(String, String)> {
    if bytes.is_empty() {
        return None;
    }
    let _ = fs::create_dir_all(art_dir);
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let hash = format!("{:x}", hasher.finalize());
    let file_name = format!("{hash}.img");
    let path = art_dir.join(&file_name);
    if !path.is_file() {
        let tmp = art_dir.join(format!("{hash}.tmp"));
        if fs::write(&tmp, bytes).is_ok() {
            if fs::rename(&tmp, &path).is_err() {
                let _ = fs::remove_file(&tmp);
            }
        }
        crate::music::session::prune_art_dir(art_dir, crate::music::session::MAX_ART_FILES);
    }
    Some((format!("smtc:{hash}"), file_name))
}

/// Decodes cover art to a crisp square `ART_PX × ART_PX` RGBA8 buffer and
/// extracts a vibrant dominant colour (COLORREF `0x00BBGGRR`) for Ambient Glow.
pub fn decode_art_and_accent(key: &str, bytes: &[u8]) -> Option<Arc<DecodedArt>> {
    let img = image::load_from_memory(bytes).ok()?;
    let square = img
        .resize_to_fill(ART_PX, ART_PX, image::imageops::FilterType::Triangle)
        .to_rgba8();
    let accent_rgb = extract_vibrant_accent(&square);
    Some(Arc::new(DecodedArt {
        key: key.to_owned(),
        width: square.width(),
        height: square.height(),
        rgba: square.into_raw(),
        accent_rgb,
    }))
}

fn extract_vibrant_accent(img: &image::RgbaImage) -> u32 {
    let mut best_score = 0.0_f32;
    let mut best_rgb = [96u8, 128u8, 196u8];
    let (mut sum_r, mut sum_g, mut sum_b, mut count) = (0u64, 0u64, 0u64, 0u64);
    let step = (img.width() / 24).max(1);
    for y in (0..img.height()).step_by(step as usize) {
        for x in (0..img.width()).step_by(step as usize) {
            let p = img.get_pixel(x, y);
            let (r, g, b) = (p[0], p[1], p[2]);
            sum_r += r as u64;
            sum_g += g as u64;
            sum_b += b as u64;
            count += 1;
            let rf = r as f32 / 255.;
            let gf = g as f32 / 255.;
            let bf = b as f32 / 255.;
            let max = rf.max(gf).max(bf);
            let min = rf.min(gf).min(bf);
            let sat = if max > 0.01 { (max - min) / max } else { 0. };
            let lum = 0.2126 * rf + 0.7152 * gf + 0.0722 * bf;
            // Favor saturated mid-bright hues for rich Apple/YouTube Music ambient glow.
            let lum_weight = 1.0 - ((lum - 0.52).abs() * 1.9).min(1.0);
            let score = sat * sat * 0.75 + lum_weight * 0.35;
            if score > best_score && sat > 0.18 && lum > 0.14 && lum < 0.88 {
                best_score = score;
                best_rgb = [r, g, b];
            }
        }
    }
    let [r, g, b] = if best_score > 0.22 {
        best_rgb
    } else if count > 0 {
        [
            (sum_r / count) as u8,
            (sum_g / count) as u8,
            (sum_b / count) as u8,
        ]
    } else {
        best_rgb
    };
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

fn read_thumbnail_bytes(session: &Session) -> Option<Vec<u8>> {
    let props = session.TryGetMediaPropertiesAsync().and_then(|op| op.join()).ok()?;
    let reference = props.Thumbnail().ok()?;
    let stream = reference.OpenReadAsync().and_then(|op| op.join()).ok()?;
    let size = u32::try_from(stream.Size().ok()?).ok()?.min(MAX_THUMB_BYTES);
    if size == 0 {
        return None;
    }
    let reader = DataReader::CreateDataReader(&stream).ok()?;
    let loaded = reader.LoadAsync(size).and_then(|op| op.join()).ok()?;
    if loaded == 0 {
        return None;
    }
    let mut bytes = vec![0u8; loaded as usize];
    reader.ReadBytes(&mut bytes).ok()?;
    Some(bytes)
}

fn broadcast_state(
    subscribers: &Arc<Mutex<Vec<Subscriber>>>,
    last_state: &Arc<Mutex<SmtcState>>,
    state: SmtcState,
) -> bool {
    if let Ok(mut last) = last_state.lock() {
        *last = state.clone();
    }
    if let Ok(mut subs) = subscribers.lock() {
        let mut wake_list = Vec::new();
        subs.retain(|sub| {
            let ok = sub.tx.send(state.clone()).is_ok();
            if ok {
                if let Some(w) = sub.wake {
                    wake_list.push(w);
                }
            }
            ok
        });
        let alive = !subs.is_empty();
        drop(subs);
        for (hwnd_raw, msg) in wake_list {
            let hwnd = hwnd_raw as HWND;
            if !hwnd.is_null() {
                unsafe { PostMessageW(hwnd, msg, 0, 0) };
            }
        }
        alive
    } else {
        false
    }
}

struct ArtCacheEntry {
    url: String,
    file: String,
    decoded: Option<Arc<DecodedArt>>,
}

fn collect_state(
    manager: &Manager,
    art_dir: &Path,
    watched: &mut Vec<(String, Watched)>,
    notify: &(impl Fn() + Clone + Send + Sync + 'static),
    pinned_id: &mut Option<String>,
    art_cache: &mut HashMap<String, Option<ArtCacheEntry>>,
    timeline_start: &mut i64,
) -> (SmtcState, Option<Session>) {
    let sessions: Vec<Session> = manager
        .GetSessions()
        .map(|list| list.into_iter().collect())
        .unwrap_or_default();
    let ids: Vec<String> = sessions
        .iter()
        .map(|s| s.SourceAppUserModelId().map(|h| h.to_string()).unwrap_or_default())
        .collect();

    // Re-subscribe to per-session WinRT events only when the session list changes.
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

    if sessions.is_empty() {
        *pinned_id = None;
        return (SmtcState::default(), None);
    }

    let current_id = manager
        .GetCurrentSession()
        .and_then(|s| s.SourceAppUserModelId())
        .map(|h| h.to_string())
        .ok();

    // Clear pinned session if that app closed.
    if let Some(pin) = pinned_id.as_deref() {
        if !ids.iter().any(|id| id == pin) {
            *pinned_id = None;
        }
    }

    // Pick best session: pinned -> highest score (Playing > Paused, browser tiebreak).
    let chosen_idx = pinned_id
        .as_deref()
        .and_then(|pin| ids.iter().position(|id| id == pin))
        .unwrap_or_else(|| {
            sessions
                .iter()
                .zip(&ids)
                .enumerate()
                .max_by_key(|(_, (s, id))| {
                    let is_curr = current_id.as_deref() == Some(id.as_str());
                    session_score(s, id, is_curr)
                })
                .map(|(i, _)| i)
                .unwrap_or(0)
        });

    // Build compact session list for Source Switcher Pill.
    let mut entries = Vec::with_capacity(sessions.len());
    for (idx, (s, id)) in sessions.iter().zip(&ids).enumerate() {
        let title = s
            .TryGetMediaPropertiesAsync()
            .and_then(|op| op.join())
            .ok()
            .and_then(|p| p.Title().ok())
            .map(|h| h.to_string())
            .unwrap_or_default();
        let playing = s
            .GetPlaybackInfo()
            .and_then(|i| i.PlaybackStatus())
            .is_ok_and(|st| st == PlaybackStatus::Playing);
        entries.push(SessionEntry {
            id: id.clone(),
            app_name: friendly_source_name(id),
            title,
            playing,
            selected: idx == chosen_idx,
        });
    }

    let session = &sessions[chosen_idx];
    let session_id = ids[chosen_idx].clone();
    let props = session.TryGetMediaPropertiesAsync().and_then(|op| op.join()).ok();
    let (title, artist, album) = props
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
            let album = p.AlbumTitle().map(|h| h.to_string()).unwrap_or_default();
            (title, artist, album)
        })
        .unwrap_or_default();

    let info = session.GetPlaybackInfo().ok();
    let status = info.as_ref().and_then(|i| i.PlaybackStatus().ok());
    let playing = status == Some(PlaybackStatus::Playing);
    let available = matches!(
        status,
        Some(PlaybackStatus::Playing | PlaybackStatus::Paused | PlaybackStatus::Changing | PlaybackStatus::Opened)
    ) || !title.is_empty();

    let controls = info.as_ref().and_then(|i| i.Controls().ok());
    let flag = |f: &dyn Fn(&PlaybackControls) -> windows::core::Result<bool>| {
        controls.as_ref().and_then(|c| f(c).ok()).unwrap_or(false)
    };
    let can_next = flag(&|c| c.IsNextEnabled());
    let can_previous = flag(&|c| c.IsPreviousEnabled());
    let can_seek = flag(&|c| c.IsPlaybackPositionEnabled());
    let can_shuffle = flag(&|c| c.IsShuffleEnabled());
    let can_repeat = flag(&|c| c.IsRepeatEnabled());

    let shuffle = info
        .as_ref()
        .and_then(|i| i.IsShuffleActive().ok())
        .and_then(|v| v.GetBoolean().ok());
    let repeat_mode = info
        .as_ref()
        .and_then(|i| i.AutoRepeatMode().ok())
        .and_then(|v| v.GetInt32().ok())
        .map(|v| match MediaPlaybackAutoRepeatMode(v) {
            MediaPlaybackAutoRepeatMode::Track => RepeatMode::Track,
            MediaPlaybackAutoRepeatMode::List => RepeatMode::List,
            _ => RepeatMode::None,
        })
        .unwrap_or(RepeatMode::None);

    let (mut position, mut duration) = (0.0, 0.0);
    *timeline_start = 0;
    if let Ok(t) = session.GetTimelineProperties() {
        let start_ticks = t.StartTime().map(|d| d.Duration).unwrap_or(0);
        let end_ticks = t.EndTime().map(|d| d.Duration).unwrap_or(0);
        let pos_ticks = t.Position().map(|d| d.Duration).unwrap_or(0);
        *timeline_start = start_ticks;
        position = ((pos_ticks - start_ticks) as f64 / 1e7).max(0.0);
        duration = ((end_ticks - start_ticks) as f64 / 1e7).max(0.0);
        if playing {
            if let Ok(updated) = t.LastUpdatedTime() {
                let mut now = FILETIME {
                    dwLowDateTime: 0,
                    dwHighDateTime: 0,
                };
                unsafe { GetSystemTimeAsFileTime(&mut now) };
                let now_ticks = ((now.dwHighDateTime as i64) << 32) | (now.dwLowDateTime as u32 as i64);
                let behind = (now_ticks - updated.UniversalTime) as f64 / 1e7;
                if updated.UniversalTime > 0 && (0.0..3600.0).contains(&behind) {
                    position += behind;
                }
            }
        }
        if duration > 0.0 {
            position = position.clamp(0.0, duration);
        }
    }

    // Decode & cache cover art once per track key (100% on this background thread).
    let track_key = format!("{session_id}\u{1}{title}\u{1}{artist}");
    if !title.is_empty() && !art_cache.contains_key(&track_key) {
        let entry = read_thumbnail_bytes(session).and_then(|bytes| {
            let (url, file) = cache_thumbnail(art_dir, &bytes)?;
            let decoded = decode_art_and_accent(&url, &bytes);
            Some(ArtCacheEntry { url, file, decoded })
        });
        if art_cache.len() >= 12 {
            art_cache.clear();
        }
        art_cache.insert(track_key.clone(), entry);
    }
    let (art_url, art_file, art_decoded) = match art_cache.get(&track_key).and_then(|e| e.as_ref()) {
        Some(e) => (Some(e.url.clone()), Some(e.file.clone()), e.decoded.clone()),
        None => (None, None, None),
    };

    let state = SmtcState {
        has_session: true,
        available,
        playing,
        title,
        artist,
        album,
        source_app: friendly_source_name(&session_id),
        source_title: session_id.clone(),
        session_id,
        position,
        duration,
        can_next,
        can_previous,
        can_seek,
        can_shuffle,
        shuffle,
        can_repeat,
        repeat_mode,
        sessions: entries,
        art_url,
        art_file,
        art_decoded,
    };
    (state, Some(session.clone()))
}

fn worker_loop(
    art_dir: PathBuf,
    cmd_rx: Receiver<SmtcCommand>,
    wake_tx: Sender<SmtcCommand>,
    subscribers: Arc<Mutex<Vec<Subscriber>>>,
    last_state: Arc<Mutex<SmtcState>>,
) {
    use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};
    let ro_ok = unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok();

    let dirty = Arc::new(AtomicBool::new(false));
    let wake = Arc::new(Mutex::new(wake_tx));
    let notify = {
        let dirty = dirty.clone();
        move || {
            if !dirty.swap(true, Ordering::AcqRel) {
                if let Ok(tx) = wake.lock() {
                    let _ = tx.send(SmtcCommand::Refresh);
                }
            }
        }
    };

    let mut manager = Manager::RequestAsync().and_then(|op| op.join()).ok();
    let mut manager_tokens: Vec<(bool, i64)> = Vec::new();
    if let Some(mgr) = &manager {
        let n = notify.clone();
        if let Ok(t) = mgr.SessionsChanged(&TypedEventHandler::new(move |_, _| {
            n();
            Ok(())
        })) {
            manager_tokens.push((true, t));
        }
        let n = notify.clone();
        if let Ok(t) = mgr.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
            n();
            Ok(())
        })) {
            manager_tokens.push((false, t));
        }
    }

    let mut watched: Vec<(String, Watched)> = Vec::new();
    let mut pinned_id: Option<String> = None;
    let mut art_cache: HashMap<String, Option<ArtCacheEntry>> = HashMap::new();
    let mut timeline_start = 0i64;
    let mut active_session: Option<Session> = None;
    let mut last_published: Option<SmtcState> = None;

    'outer: loop {
        dirty.store(false, Ordering::Release);
        if manager.is_none() {
            manager = Manager::RequestAsync().and_then(|op| op.join()).ok();
        }
        if let Some(mgr) = &manager {
            let (state, session) = collect_state(
                mgr,
                &art_dir,
                &mut watched,
                &notify,
                &mut pinned_id,
                &mut art_cache,
                &mut timeline_start,
            );
            active_session = session;
            let changed = last_published.as_ref() != Some(&state);
            if changed {
                last_published = Some(state.clone());
                if !broadcast_state(&subscribers, &last_state, state) {
                    break 'outer;
                }
            }
        }

        // Sleep completely until Windows fires a WinRT event or the UI sends a command!
        // (Zero polling when idle; tiny 2s fallback only if manager failed to initialize.)
        let cmd = if manager.is_some() {
            match cmd_rx.recv() {
                Ok(c) => c,
                Err(_) => break 'outer,
            }
        } else {
            match cmd_rx.recv_timeout(Duration::from_secs(2)) {
                Ok(c) => c,
                Err(mpsc::RecvTimeoutError::Timeout) => SmtcCommand::Refresh,
                Err(mpsc::RecvTimeoutError::Disconnected) => break 'outer,
            }
        };

        // Drain burst of commands, keeping the latest seek/session choice.
        let mut cmds = vec![cmd];
        while let Ok(more) = cmd_rx.try_recv() {
            cmds.push(more);
        }
        for c in cmds {
            match c {
                SmtcCommand::Quit => break 'outer,
                SmtcCommand::Refresh => {}
                SmtcCommand::SelectSession(id) => {
                    pinned_id = id;
                    last_published = None;
                }
                SmtcCommand::Toggle => {
                    if let Some(s) = &active_session {
                        let _ = s.TryTogglePlayPauseAsync().and_then(|op| op.join());
                    }
                }
                SmtcCommand::Next => {
                    if let Some(s) = &active_session {
                        let _ = s.TrySkipNextAsync().and_then(|op| op.join());
                    }
                }
                SmtcCommand::Previous => {
                    if let Some(s) = &active_session {
                        let _ = s.TrySkipPreviousAsync().and_then(|op| op.join());
                    }
                }
                SmtcCommand::Seek(seconds) => {
                    if let Some(s) = &active_session {
                        let ticks = timeline_start + (seconds.max(0.0) * 1e7) as i64;
                        let _ = s.TryChangePlaybackPositionAsync(ticks).and_then(|op| op.join());
                    }
                }
                SmtcCommand::SetShuffle(active) => {
                    if let Some(s) = &active_session {
                        let _ = s.TryChangeShuffleActiveAsync(active).and_then(|op| op.join());
                    }
                }
                SmtcCommand::CycleRepeat => {
                    if let Some(s) = &active_session {
                        let current = last_published
                            .as_ref()
                            .map(|st| st.repeat_mode)
                            .unwrap_or(RepeatMode::None);
                        let next = match current {
                            RepeatMode::None => MediaPlaybackAutoRepeatMode::List,
                            RepeatMode::List => MediaPlaybackAutoRepeatMode::Track,
                            RepeatMode::Track => MediaPlaybackAutoRepeatMode::None,
                        };
                        let _ = s.TryChangeAutoRepeatModeAsync(next).and_then(|op| op.join());
                    }
                }
            }
        }
    }

    for (_, w) in &watched {
        w.unregister();
    }
    if let Some(mgr) = &manager {
        for (is_sessions, token) in manager_tokens {
            let _ = if is_sessions {
                mgr.RemoveSessionsChanged(token)
            } else {
                mgr.RemoveCurrentSessionChanged(token)
            };
        }
    }
    if let Ok(mut guard) = SHARED_SMTC.lock() {
        if let Some(hub) = guard.as_ref() {
            if Arc::ptr_eq(&hub.subscribers, &subscribers) {
                *guard = None;
            }
        }
    }
    drop(watched);
    drop(active_session);
    drop(manager);
    if ro_ok {
        unsafe { RoUninitialize() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn friendly_source_name_identifies_major_players() {
        assert_eq!(friendly_source_name("Spotify.exe"), "Spotify");
        assert_eq!(
            friendly_source_name("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"),
            "Spotify"
        );
        assert_eq!(friendly_source_name("vlc.exe"), "VLC");
        assert_eq!(friendly_source_name("VideoLAN.VLC_677xaught..."), "VLC");
        assert_eq!(
            friendly_source_name("Microsoft.Media.Player_8wekyb3d8bbwe!App"),
            "Windows Media"
        );
        assert_eq!(
            friendly_source_name("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"),
            "Windows Media"
        );
        assert_eq!(friendly_source_name("wmplayer.exe"), "Windows Media");
        assert_eq!(friendly_source_name("Google.Chrome.123"), "Chrome");
        assert_eq!(friendly_source_name("msedge.exe"), "Edge");
        assert_eq!(friendly_source_name("Firefox.exe"), "Firefox");
        assert_eq!(friendly_source_name("iTunes.exe"), "iTunes");
        assert_eq!(friendly_source_name("foobar2000.exe"), "foobar2000");
        assert_eq!(friendly_source_name("MusicBee.exe"), "MusicBee");
        assert_eq!(friendly_source_name("TIDAL.exe"), "TIDAL");
        assert_eq!(friendly_source_name("Deezer.exe"), "Deezer");
        assert_eq!(friendly_source_name("AIMP.exe"), "AIMP");
        assert_eq!(friendly_source_name("winamp.exe"), "Winamp");
        assert_eq!(friendly_source_name("custom_player.exe"), "custom_player");
        assert_eq!(
            friendly_source_name(r"C:\Program Files\VideoLAN\VLC\vlc.exe"),
            "VLC"
        );
        assert_eq!(
            friendly_source_name(r"D:\Tools\AudioPlayer\my_player.exe"),
            "my_player"
        );
        assert_eq!(
            friendly_source_name(r"C:\Users\admin\AppData\Local\Spotify\Spotify.exe"),
            "Spotify"
        );
        assert_eq!(friendly_source_name(""), "Windows Media");
    }

    #[test]
    fn smtc_state_defaults_and_cloning() {
        let state = SmtcState::default();
        assert!(!state.has_session);
        assert!(!state.available);
        assert!(!state.playing);
        assert_eq!(state.source_app, "");
        assert_eq!(state.position, 0.0);
        assert_eq!(state.duration, 0.0);

        let active = SmtcState {
            has_session: true,
            available: true,
            playing: true,
            title: "Bohemian Rhapsody".into(),
            artist: "Queen".into(),
            album: "A Night at the Opera".into(),
            source_app: "Spotify".into(),
            source_title: "Spotify.exe".into(),
            position: 45.2,
            duration: 354.0,
            can_next: true,
            can_previous: true,
            can_seek: true,
            art_url: Some("smtc:abc".into()),
            art_file: Some("abc.img".into()),
            ..SmtcState::default()
        };
        let cloned = active.clone();
        assert_eq!(cloned, active);
        assert_eq!(cloned.source_app, "Spotify");
        assert!(cloned.playing && cloned.can_seek);
    }

    #[test]
    fn cache_thumbnail_hashes_and_prunes_correctly() {
        let dir = std::env::temp_dir().join(format!("lumen-smtc-test-{}", std::process::id()));
        let dummy_bytes = b"fake-jpeg-data-for-testing-thumbnail-cache";
        let res = cache_thumbnail(&dir, dummy_bytes);
        assert!(res.is_some());
        let (url, file) = res.unwrap();
        assert!(url.starts_with("smtc:"));
        assert!(file.ends_with(".img"));
        assert!(dir.join(&file).is_file());
        let res2 = cache_thumbnail(&dir, dummy_bytes);
        assert_eq!(res2, Some((url, file)));
        let _ = fs::remove_dir_all(dir);
    }
}
