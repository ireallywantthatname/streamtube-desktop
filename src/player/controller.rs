use super::aspect;
use super::mpv::{FrameSample, Mpv, MpvEvent, PropValue};
use super::proxy;
use super::shorts_preload;
use crate::api::annotations::{self, Annotation};
use crate::api::services::{self, Segment};
use crate::api::streams::{self, PlaybackStream};
use crate::api::types::*;
use crate::events::{AppEvent, dispatch, emit};
use crate::i18n::{t as translate, tf};
use crate::store;
use rune::{Live, NativeSurface, Waker};
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

pub const CAPTION_MARGIN: u32 = 40;
const PLAYED_BEFORE_LIMIT: usize = 50;

static NEXT_PLAYER_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum KeyboardFeedback {
    Volume(f64),
    Seek(f64),
    Speed(f64),
    Play,
    Pause,
    Mute(bool),
}

pub const EQ_PRESETS: &[(&str, &str, &str)] = &[
    ("flat", "Off", ""),
    (
        "bass",
        "Bass boost",
        "equalizer=f=60:width_type=o:w=1.5:g=6,equalizer=f=150:width_type=o:w=1.5:g=4",
    ),
    (
        "voice",
        "Voice",
        "equalizer=f=300:width_type=o:w=1.5:g=-3,equalizer=f=1500:width_type=o:w=2:g=4,equalizer=f=3500:width_type=o:w=1.5:g=3",
    ),
    (
        "treble",
        "Treble boost",
        "equalizer=f=4000:width_type=o:w=1.5:g=4,equalizer=f=10000:width_type=o:w=1.5:g=6",
    ),
    (
        "warm",
        "Warm",
        "equalizer=f=100:width_type=o:w=1.5:g=3,equalizer=f=8000:width_type=o:w=1.5:g=-3",
    ),
];

pub fn eq_label(id: &str) -> &'static str {
    EQ_PRESETS
        .iter()
        .find(|&&(k, _, _)| k == id)
        .map(|&(_, l, _)| l)
        .unwrap_or("Off")
}

fn eq_filter(id: &str) -> &'static str {
    EQ_PRESETS
        .iter()
        .find(|&&(k, _, _)| k == id)
        .map(|&(_, _, f)| f)
        .unwrap_or("")
}

fn loudness_gain_db(loudness_db: Option<f64>) -> Option<f64> {
    loudness_db
        .filter(|db| db.is_finite() && *db > 0.0)
        .map(|db| -db.min(24.0))
}

fn audio_filter(eq: &str, normalize: bool, loudness_db: Option<f64>) -> String {
    let eq = eq_filter(eq);
    let volume = normalize
        .then(|| loudness_gain_db(loudness_db))
        .flatten()
        .map(|db| format!("volume={db:.2}dB"));
    match (eq.is_empty(), volume) {
        (true, None) => String::new(),
        (false, None) => eq.to_string(),
        (true, Some(v)) => v,
        (false, Some(v)) => format!("{eq},{v}"),
    }
}

pub fn caption_font(key: &str) -> &'static str {
    match key {
        "serif" => "DejaVu Serif",
        "mono" => "DejaVu Sans Mono",
        "casual" => "Comic Sans MS",
        _ => "Inter",
    }
}

pub fn mpv_color(rgb: u32, opacity: u32) -> String {
    let a = ((opacity.min(100) * 255) / 100) as u8;
    let r = ((rgb >> 16) & 255) as u8;
    let g = ((rgb >> 8) & 255) as u8;
    let b = (rgb & 255) as u8;
    format!("#{a:02X}{r:02X}{g:02X}{b:02X}")
}

pub fn pick_caption(info: &StreamInfo, pref: &str) -> Option<usize> {
    if pref.is_empty() || info.captions.is_empty() {
        return None;
    }
    if pref == crate::locale::ORIGINAL_CAPTION_LANG {
        return info
            .captions
            .iter()
            .position(|c| !c.auto)
            .or_else(|| (!info.captions.is_empty()).then_some(0));
    }
    let pref = pref.to_ascii_lowercase();
    info.captions
        .iter()
        .position(|c| !c.auto && c.lang.eq_ignore_ascii_case(&pref))
        .or_else(|| info.captions.iter().position(|c| c.lang.eq_ignore_ascii_case(&pref)))
        .or_else(|| {
            info.captions
                .iter()
                .position(|c| !c.auto && c.lang.to_ascii_lowercase().starts_with(&pref))
        })
        .or_else(|| {
            info.captions
                .iter()
                .position(|c| c.lang.to_ascii_lowercase().starts_with(&pref))
        })
}

pub struct Player {
    pub id: u64,
    pub surface: NativeSurface,
    pub ambient_live: Live<[f32; 4]>,
    mpv: Option<Arc<Mpv>>,
    pub init_error: Option<String>,
    pub video: Option<VideoItem>,
    pub streams: Option<Arc<StreamInfo>>,
    pub loading: bool,
    pub playback_ready: bool,
    pub error: Option<String>,
    pub quality: u32,
    pub audio_only: bool,
    pub time: f64,
    pub duration: f64,
    pub paused: bool,
    pub buffering: bool,
    pub seeking: bool,
    pub cache_time: f64,
    pub cache_ranges: Option<Vec<(f64, f64)>>,
    pub volume: f64,
    pub muted: bool,
    pub speed: f64,
    pub boost: Option<f64>,
    speed_user_set: bool,
    pub fps: f64,
    pub eof: bool,
    pub video_size: (f64, f64),
    pub segments: Vec<Segment>,
    skipped: HashSet<String>,
    pub sb_prompt: Option<Segment>,
    pub last_sb_skip: Option<(Segment, f64, Instant)>,
    muted_by_sb: bool,
    pub caption: Option<usize>,
    pub caption_margin: u32,
    pub queue: Vec<VideoItem>,
    pub queue_pos: Option<usize>,
    pub autoplay_next: Option<VideoItem>,
    played_before: Vec<VideoItem>,
    going_back: Option<String>,
    pub queue_shuffle: bool,
    pub loop_queue: bool,
    pub chapters: Vec<Chapter>,
    pub heatmap: Vec<(f64, f64, f32)>,
    pub annotations: Arc<Vec<Annotation>>,
    pub endscreen: Arc<Vec<EndScreenElement>>,
    pub ambient: Option<[f32; 3]>,
    pub auto_crop: aspect::AutoCrop,
    pub loop_video: bool,
    pub ab_a: Option<f64>,
    pub ab_b: Option<f64>,
    load_serial: u64,
    last_progress_save: f64,
    history_report: Option<crate::api::web::PlaybackReport>,
    pub storyboard: Option<Storyboard>,
    pub channel_id: Option<String>,
    pub audio_track: Option<String>,
    pub show_stats: bool,
    pub cached_stats: Vec<(&'static str, String)>,
    stats_updated: Instant,
    stats_in_flight: bool,
    pub feedback: Option<(KeyboardFeedback, Instant, u64)>,
    feedback_serial: u64,
    live_rejoins: u32,
    stale_retries: u32,
    pending_seek: Option<f64>,
    pub ended_event: bool,
    pub scrub_hover: Option<f32>,
    last_scrub_seek: Instant,
    video_visible: bool,
    render_frame_size: std::cell::Cell<(u32, u32)>,
}

impl Drop for Player {
    fn drop(&mut self) {
        self.surface.clear();
        if let Some(m) = self.mpv.take() {
            std::thread::spawn(move || drop(m));
        }
    }
}

impl Player {
    pub fn new() -> Self {
        let s = store::settings_snapshot();
        Self {
            id: NEXT_PLAYER_ID.fetch_add(1, Ordering::Relaxed),
            surface: NativeSurface::new(),
            ambient_live: Live::new([0.08, 0.08, 0.10, 0.0]),
            mpv: None,
            init_error: None,
            video: None,
            streams: None,
            loading: false,
            playback_ready: false,
            error: None,
            quality: s.default_quality,
            audio_only: s.audio_only,
            time: 0.0,
            duration: 0.0,
            paused: false,
            buffering: false,
            seeking: false,
            cache_time: 0.0,
            cache_ranges: None,
            volume: s.volume,
            muted: false,
            speed: s.default_speed,
            boost: None,
            speed_user_set: false,
            fps: 0.0,
            eof: false,
            video_size: (1280.0, 720.0),
            segments: Vec::new(),
            skipped: HashSet::new(),
            sb_prompt: None,
            last_sb_skip: None,
            muted_by_sb: false,
            caption: None,
            caption_margin: CAPTION_MARGIN,
            queue: Vec::new(),
            queue_pos: None,
            autoplay_next: None,
            played_before: Vec::new(),
            going_back: None,
            queue_shuffle: false,
            loop_queue: false,
            chapters: Vec::new(),
            heatmap: Vec::new(),
            annotations: Arc::new(Vec::new()),
            endscreen: Arc::new(Vec::new()),
            ambient: None,
            auto_crop: aspect::AutoCrop::default(),
            loop_video: s.loop_video,
            ab_a: None,
            ab_b: None,
            load_serial: 0,
            last_progress_save: 0.0,
            history_report: None,
            storyboard: None,
            channel_id: None,
            audio_track: None,
            show_stats: false,
            cached_stats: Vec::new(),
            stats_updated: Instant::now() - Duration::from_secs(10),
            stats_in_flight: false,
            feedback: None,
            feedback_serial: 0,
            live_rejoins: 0,
            stale_retries: 0,
            pending_seek: None,
            ended_event: false,
            scrub_hover: None,
            last_scrub_seek: Instant::now() - Duration::from_secs(10),
            video_visible: true,
            render_frame_size: std::cell::Cell::new((640, 360)),
        }
    }

    pub fn set_waker(&self, waker: Waker) {
        self.surface.set_waker(waker);
    }

    pub fn ensure_engine(&mut self) -> Option<Arc<Mpv>> {
        if let Some(m) = &self.mpv {
            return Some(m.clone());
        }
        let s = store::settings_snapshot();
        let hwdec = if s.hwdec { "auto-safe" } else { "no" };
        let proxy_opt = store::proxy_setting().filter(|p| store::mpv_http_proxy(p));
        let mut opts: Vec<(&str, &str)> = vec![
            ("vo", "libmpv"),
            ("hwdec", hwdec),
            ("keep-open", "yes"),
            ("cache", "yes"),
            ("demuxer-max-bytes", "64MiB"),
            ("demuxer-max-back-bytes", "12MiB"),
            ("demuxer-readahead-secs", "30"),
            ("network-timeout", "20"),
            ("hr-seek", "yes"),
            ("force-seekable", "yes"),
            ("framedrop", "vo"),
            ("volume-max", "150"),
            ("sws-allow-zimg", "no"),
            ("sws-fast", "yes"),
            ("zimg-fast", "yes"),
            ("user-agent", crate::api::http::BROWSER_UA),
            ("ytdl", "no"),
            ("osc", "no"),
            ("osd-level", "0"),
            ("audio-client-name", "Stream Tube"),
            ("sub-auto", "no"),
            ("sub-use-margins", "no"),
        ];
        if let Some(p) = proxy_opt.as_deref() {
            opts.push(("http-proxy", p));
        }
        let pid = self.id;
        match Mpv::new(&opts, self.surface.clone(), move |ev| {
            emit(AppEvent::Mpv { player_id: pid, event: ev });
        }) {
            Ok(m) => {
                m.set_f64("volume", self.volume);
                m.set_flag("mute", self.muted);
                m.set_f64("speed", self.speed);
                m.set_sample_enabled(s.ambient_mode || s.aspect_mode == "auto");
                let (rw, rh) = self.render_frame_size.get();
                m.set_render_size(rw, rh);
                self.init_error = None;
                self.mpv = Some(m.clone());
                self.restyle_captions();
                Some(m)
            }
            Err(e) => {
                self.init_error = Some(e.to_string());
                self.error = Some(e.to_string());
                None
            }
        }
    }

    pub fn is_actively_playing_video(&self) -> bool {
        self.video.is_some() && !self.paused && !self.eof && !self.audio_only && self.error.is_none()
    }

    pub fn is_live(&self) -> bool {
        self.video.as_ref().is_some_and(|v| v.is_live)
            || self.streams.as_ref().is_some_and(|s| s.is_live)
    }

    pub fn update_render_size(&self, logical_w: f32, logical_h: f32, scale: f32) {
        let s = store::settings_snapshot();
        let mut pw = (logical_w * scale).round().clamp(16.0, 3840.0) as u32;
        let mut ph = (logical_h * scale).round().clamp(16.0, 2160.0) as u32;
        if s.full_resolution && self.video_size.0 >= 16.0 && self.video_size.1 >= 16.0 {
            pw = pw.max((self.video_size.0 as u32).min(3840));
            ph = ph.max((self.video_size.1 as u32).min(2160));
        }
        let rounded_w = ((pw.max(16) + 15) / 16) * 16;
        let clamped_h = ph.max(16);
        if self.render_frame_size.get() != (rounded_w, clamped_h) {
            self.render_frame_size.set((rounded_w, clamped_h));
            if let Some(m) = &self.mpv {
                m.set_render_size(rounded_w, clamped_h);
            }
        }
    }

    pub fn render_frame_size(&self) -> (f32, f32) {
        let (w, h) = self.render_frame_size.get();
        (w as f32, h as f32)
    }

    pub fn set_video_visible(&mut self, visible: bool) {
        if self.video_visible == visible {
            return;
        }
        self.video_visible = visible;
        if let Some(m) = &self.mpv {
            let show = visible && !self.audio_only;
            m.set("vid", if show { "auto" } else { "no" });
            if show {
                m.redraw();
            }
        }
    }

    pub fn play(&mut self, video: VideoItem, start: Option<f64>) {
        self.save_progress(true);
        self.finish_playback_history();
        if let Some(m) = &self.mpv {
            let _ = m.command(&["stop"]);
        }
        self.surface.clear();
        if !video.is_short {
            shorts_preload::suspend();
        }
        if let Some(prev) = self.video.clone() {
            if prev.id != video.id && self.going_back.as_deref() != Some(video.id.as_str()) {
                self.played_before.push(prev);
                if self.played_before.len() > PLAYED_BEFORE_LIMIT {
                    self.played_before.remove(0);
                }
            }
        }
        self.going_back = None;
        self.load_serial += 1;
        let serial = self.load_serial;
        let pid = self.id;
        let video_id = video.id.clone();
        self.channel_id = video.channel_id.clone();
        self.video = Some(video.clone());
        self.streams = None;
        self.loading = true;
        self.playback_ready = false;
        self.error = None;
        self.time = start.unwrap_or(0.0);
        self.duration = video.duration_secs.unwrap_or(0) as f64;
        self.paused = false;
        self.buffering = true;
        self.seeking = false;
        self.eof = false;
        self.ended_event = false;
        self.segments.clear();
        self.skipped.clear();
        self.sb_prompt = None;
        self.last_sb_skip = None;
        self.muted_by_sb = false;
        self.caption = None;
        self.chapters.clear();
        self.heatmap.clear();
        self.annotations = Arc::new(Vec::new());
        self.endscreen = Arc::new(Vec::new());
        self.auto_crop = aspect::AutoCrop::default();
        self.ab_clear();
        self.live_rejoins = 0;
        self.stale_retries = 0;
        self.last_progress_save = 0.0;
        self.storyboard = None;
        self.audio_track = None;
        self.scrub_hover = None;
        self.speed_user_set = false;

        let resume = start.or_else(|| {
            let s = store::settings_snapshot();
            if s.resume_playback {
                store::resume_position(&video_id)
            } else {
                None
            }
        });
        self.pending_seek = resume;

        let s = store::settings_snapshot();
        if s.remember_speed_per_channel {
            if let Some(ch) = self.channel_id.as_deref() {
                self.speed = store::channel_speed(ch).unwrap_or(s.default_speed);
            } else {
                self.speed = s.default_speed;
            }
        } else if s.remember_speed {
            self.speed = s.last_speed.unwrap_or(s.default_speed);
        } else {
            self.speed = s.default_speed;
        }
        if !s.remember_quality {
            self.quality = s.default_quality;
        }
        self.loop_video = if video.is_short {
            !s.shorts_autoadvance
        } else {
            s.loop_video
        };

        store::history_add(&video);

        let vid_streams = video_id.clone();
        std::thread::spawn(move || {
            let res = streams::get_streams(&vid_streams).map(Arc::new).map_err(|e| e.to_string());
            dispatch(move |state, _| {
                if let Some(p) = state.player_by_id_mut(pid) {
                    p.on_streams_resolved(serial, res);
                }
            });
        });

        if s.sponsorblock {
            let cats: Vec<String> = s
                .sb_actions
                .iter()
                .filter(|(_, action)| action.as_str() != "off")
                .map(|(k, _)| k.clone())
                .collect();
            if !cats.is_empty() {
                let server = s.sponsorblock_server.clone();
                let vid_sb = video_id.clone();
                std::thread::spawn(move || {
                    if let Ok(segs) = services::sponsor_segments(&vid_sb, &server, &cats) {
                        dispatch(move |state, _| {
                            if let Some(p) = state.player_by_id_mut(pid) {
                                if p.load_serial == serial {
                                    p.segments = segs;
                                }
                            }
                        });
                    }
                });
            }
        }

        if s.annotations {
            let vid_ann = video_id.clone();
            std::thread::spawn(move || {
                if let Ok(ann) = annotations::fetch(&vid_ann) {
                    let ann = Arc::new(ann);
                    dispatch(move |state, _| {
                        if let Some(p) = state.player_by_id_mut(pid) {
                            if p.load_serial == serial {
                                p.annotations = ann;
                            }
                        }
                    });
                }
            });
        }

        let vid_end = video_id;
        std::thread::spawn(move || {
            let cards = Arc::new(streams::fetch_endscreen(&vid_end));
            dispatch(move |state, _| {
                if let Some(p) = state.player_by_id_mut(pid) {
                    if p.load_serial == serial {
                        p.endscreen = cards;
                    }
                }
            });
        });
    }

    fn on_streams_resolved(&mut self, serial: u64, result: Result<Arc<StreamInfo>, String>) {
        if self.load_serial != serial {
            return;
        }
        match result {
            Ok(info) => {
                if let Some(v) = &mut self.video {
                    if v.title.is_empty() && !info.title.is_empty() {
                        v.title = info.title.clone();
                    }
                    if v.channel_name.is_empty() && !info.author.is_empty() {
                        v.channel_name = info.author.clone();
                    }
                    if v.channel_id.is_none() && !info.channel_id.is_empty() {
                        v.channel_id = Some(info.channel_id.clone());
                    }
                    v.is_live = info.is_live;
                }
                self.apply_channel_id((!info.channel_id.is_empty()).then(|| info.channel_id.clone()));
                if info.length_secs > 0 {
                    self.duration = info.length_secs as f64;
                }
                self.storyboard = info.storyboard.clone();
                if let Some(vid) = self.video.as_ref().map(|v| v.id.clone()) {
                    if let Some(mut rep) = crate::api::web::PlaybackReport::new(vid, serial) {
                        if self.time > 0.0 {
                            rep.start(self.time, self.duration);
                        }
                        self.history_report = Some(rep);
                    }
                }
                self.streams = Some(info.clone());
                let s = store::settings_snapshot();
                if s.captions_enabled {
                    self.caption = pick_caption(&info, &s.captions_lang);
                }
                self.load_selected_stream();
            }
            Err(err) => {
                self.loading = false;
                self.buffering = false;
                self.error = Some(err);
            }
        }
    }

    pub fn load_selected_stream(&mut self) {
        let Some(info) = self.streams.clone() else { return };
        let Some(mpv) = self.ensure_engine() else { return };
        let s = store::settings_snapshot();
        let seek_pos = self.pending_seek.take().unwrap_or(self.time);

        let af = audio_filter(&s.eq_preset, s.normalize_volume, info.loudness_db);
        mpv.set("af", &af);
        mpv.set_f64("speed", self.speed);
        mpv.set_f64("volume", self.volume);
        mpv.set_flag("mute", self.muted);
        mpv.set_flag("loop-file", self.loop_video);
        mpv.set("vid", if self.audio_only || !self.video_visible { "no" } else { "auto" });

        let live = info.is_live || (info.video.is_empty() && info.muxed.is_empty());
        let chosen_audio = self.audio_track.as_deref();
        let prefer_avc = s.codec_pref == "h264";

        let source_url = match streams::playback_stream(
            &info,
            self.quality,
            &s.codec_pref,
            chosen_audio,
            self.audio_only,
            prefer_avc,
        ) {
            Some(PlaybackStream::Hls(u)) => {
                let hls_audio = streams::hls_audio_choice(&info, chosen_audio);
                let target_q = if self.audio_only { 360 } else { self.quality };
                if !live {
                    let _ = shorts_preload::hls_opening_seconds(u, target_q, hls_audio.as_deref());
                    let served = self.video.as_ref().map(|v| shorts_preload::served_bytes(&v.id)).unwrap_or(0);
                    if served == 0 {
                        proxy::prefetch_opening(u, target_q, hls_audio.as_deref(), prefer_avc, seek_pos);
                    }
                }
                Some(proxy::local_hls(u, target_q, hls_audio.as_deref()))
            }
            Some(PlaybackStream::Muxed(m)) => Some(proxy::local_url(&m.url, m.content_length, &m.mime)),
            Some(PlaybackStream::Adaptive(v, a)) => streams::mpv_source(v, a, info.length_secs),
            None => None,
        };

        let Some(url) = source_url else {
            self.loading = false;
            self.buffering = false;
            self.error = Some("No playable stream found".into());
            return;
        };

        mpv.set("audio-files", "");
        if !live && seek_pos > 1.0 && (self.duration <= 0.0 || seek_pos + 5.0 < self.duration) {
            mpv.set("start", &format!("+{seek_pos:.2}"));
        } else {
            mpv.set("start", "none");
        }
        self.loading = true;
        let _ = mpv.command(&["loadfile", &url, "replace"]);
        mpv.set_flag("pause", self.paused);
    }

    fn recover_stale_streams(&mut self) -> bool {
        if self.stale_retries >= 1 {
            return false;
        }
        let Some(v) = self.video.clone() else { return false };
        self.stale_retries += 1;
        streams::invalidate(&v.id);
        let serial = self.load_serial;
        let pid = self.id;
        let vid = v.id.clone();
        self.pending_seek = Some(self.time);
        self.loading = true;
        self.buffering = true;
        std::thread::spawn(move || {
            let res = streams::get_streams(&vid)
                .or_else(|_| streams::ytdlp_streams(&vid))
                .map(Arc::new)
                .map_err(|e| e.to_string());
            dispatch(move |state, _| {
                if let Some(p) = state.player_by_id_mut(pid) {
                    p.on_streams_resolved(serial, res);
                }
            });
        });
        true
    }

    fn rejoin_live(&mut self) -> bool {
        if !self.is_live() || self.live_rejoins >= 3 {
            return false;
        }
        let Some(v) = self.video.clone() else {
            return false;
        };
        self.live_rejoins += 1;
        streams::invalidate(&v.id);
        if let Some(m) = &self.mpv {
            let _ = m.command(&["stop"]);
        }
        self.load_serial += 1;
        let serial = self.load_serial;
        let pid = self.id;
        let vid = v.id;
        self.streams = None;
        self.loading = true;
        self.buffering = true;
        self.playback_ready = false;
        self.error = None;
        self.eof = false;
        self.ended_event = false;
        self.pending_seek = None;
        std::thread::spawn(move || {
            let res = streams::get_streams(&vid)
                .map(Arc::new)
                .map_err(|e| e.to_string());
            dispatch(move |state, _| {
                if let Some(p) = state.player_by_id_mut(pid) {
                    p.on_streams_resolved(serial, res);
                }
            });
        });
        true
    }

    fn on_ended(&mut self) -> bool {
        if self.loading || self.error.is_some() {
            return false;
        }
        if self.is_live() {
            if self.rejoin_live() {
                return true;
            }
            self.eof = true;
            self.paused = true;
            self.loading = false;
            self.buffering = false;
            return true;
        }
        if self.duration > 15.0 && self.time < self.duration - 5.0 && self.recover_stale_streams() {
            return true;
        }
        if self.eof && self.ended_event {
            return false;
        }
        self.eof = true;
        self.paused = true;
        self.ended_event = true;
        self.save_progress(true);
        self.finish_playback_history();
        true
    }

    pub fn on_mpv_event(&mut self, ev: MpvEvent) -> bool {
        match ev {
            MpvEvent::FileLoaded => {
                self.loading = false;
                self.buffering = false;
                self.playback_ready = true;
                self.error = None;
                if let Some(idx) = self.caption {
                    self.apply_caption_track(idx);
                }
                true
            }
            MpvEvent::PlaybackRestart => {
                self.buffering = false;
                self.seeking = false;
                true
            }
            MpvEvent::EndFile { eof, error } => {
                if let Some(err) = error {
                    if self.video.is_none() || self.streams.is_none() {
                        return false;
                    }
                    if self.rejoin_live() {
                        return true;
                    }
                    if !self.is_live() && self.recover_stale_streams() {
                        return true;
                    }
                    self.error = Some(err);
                    self.buffering = false;
                    self.loading = false;
                    return true;
                }
                if self.loading {
                    return false;
                }
                if eof {
                    return self.on_ended();
                }
                false
            }
            MpvEvent::Prop(name, val) => self.on_prop(name, val),
            MpvEvent::Frame { sample } => {
                if let Some(sample) = sample {
                    return self.apply_sample(sample);
                }
                false
            }
            MpvEvent::Shutdown => false,
        }
    }

    fn apply_sample(&mut self, sample: FrameSample) -> bool {
        let s = store::settings_snapshot();
        let mut changed = false;
        if s.ambient_mode {
            let next = match self.ambient {
                Some(prev) => [
                    prev[0] * 0.72 + sample.ambient[0] * 0.28,
                    prev[1] * 0.72 + sample.ambient[1] * 0.28,
                    prev[2] * 0.72 + sample.ambient[2] * 0.28,
                ],
                None => sample.ambient,
            };
            self.ambient = Some(next);
            self.ambient_live.set([next[0], next[1], next[2], 0.55]);
            changed = true;
        }
        if s.aspect_mode == "auto" {
            let bars = aspect::detect_bars(&sample.rgba, sample.width, sample.height);
            if self.auto_crop.feed(bars) {
                changed = true;
            }
        }
        changed
    }

    fn on_prop(&mut self, name: &str, val: PropValue) -> bool {
        match (name, val) {
            ("time-pos", PropValue::Double(t)) if t.is_finite() => {
                if self.loading {
                    return false;
                }
                let prev = self.time;
                self.time = t.max(0.0);
                if (self.time - self.last_progress_save).abs() >= 5.0 {
                    self.save_progress(false);
                }
                if let Some(rep) = &mut self.history_report {
                    let active = !self.paused && !self.buffering && !self.eof;
                    if active && self.time > 0.0 {
                        rep.start(self.time, self.duration);
                    }
                    rep.progress(self.time, active, false);
                }
                self.check_sponsorblock();
                (self.time - prev).abs() >= 0.25
            }
            ("duration", PropValue::Double(d)) if d.is_finite() && d > 0.0 => {
                if self.loading {
                    return false;
                }
                let changed = (self.duration - d).abs() > 0.5;
                self.duration = d;
                changed
            }
            ("pause", PropValue::Flag(p)) => {
                if self.loading {
                    return false;
                }
                let changed = self.paused != p;
                self.paused = p;
                if let Some(rep) = &self.history_report {
                    rep.progress(self.time, !self.paused && !self.buffering, false);
                }
                changed
            }
            ("eof-reached", PropValue::Flag(e)) => {
                if self.loading {
                    return false;
                }
                if e {
                    return self.on_ended();
                }
                let changed = self.eof;
                self.eof = false;
                changed
            }
            ("paused-for-cache", PropValue::Flag(b)) => {
                let changed = self.buffering != b;
                self.buffering = b;
                changed
            }
            ("seeking", PropValue::Flag(s)) => {
                let changed = self.seeking != s;
                self.seeking = s;
                changed
            }
            ("demuxer-cache-time", PropValue::Double(t)) if t.is_finite() => {
                let changed = (self.cache_time - t).abs() > 0.5;
                self.cache_time = t;
                changed
            }
            ("demuxer-cache-state", PropValue::Cache { ranges }) => {
                self.cache_ranges = Some(ranges);
                false
            }
            ("speed", PropValue::Double(sp)) if sp.is_finite() => {
                if self.boost.is_some() {
                    return false;
                }
                let changed = (self.speed - sp).abs() > 0.01;
                self.speed = sp;
                changed
            }
            ("volume", PropValue::Double(v)) if v.is_finite() => {
                let changed = (self.volume - v).abs() > 0.5;
                self.volume = v;
                changed
            }
            ("mute", PropValue::Flag(m)) => {
                if self.muted_by_sb {
                    return false;
                }
                let changed = self.muted != m;
                self.muted = m;
                changed
            }
            ("dwidth", PropValue::Double(w)) if w > 0.0 => {
                let changed = (self.video_size.0 - w).abs() > 1.0;
                self.video_size.0 = w;
                changed
            }
            ("dheight", PropValue::Double(h)) if h > 0.0 => {
                let changed = (self.video_size.1 - h).abs() > 1.0;
                self.video_size.1 = h;
                changed
            }
            ("container-fps", PropValue::Double(f)) if f.is_finite() => {
                self.fps = f;
                false
            }
            _ => false,
        }
    }

    fn check_sponsorblock(&mut self) {
        let s = store::settings_snapshot();
        if !s.sponsorblock || self.segments.is_empty() {
            self.sb_prompt = None;
            if self.muted_by_sb {
                self.muted_by_sb = false;
                if let Some(m) = &self.mpv {
                    m.set_flag("mute", self.muted);
                }
            }
            return;
        }
        let t = self.time;
        let mut should_mute = false;
        let mut next_prompt: Option<Segment> = None;
        let segs = self.segments.clone();
        for seg in segs {
            if seg.action == "poi" || seg.action == "full" {
                continue;
            }
            if t < seg.start || t >= seg.end - 0.3 {
                continue;
            }
            if seg.end - seg.start < s.sb_min_duration {
                continue;
            }
            let mode = s
                .sb_actions
                .get(&seg.category)
                .map(String::as_str)
                .unwrap_or("off");
            if mode == "off" || mode == "show" {
                continue;
            }
            if seg.action == "mute" {
                should_mute = true;
                continue;
            }
            match mode {
                "skip" => {
                    if self.skipped.insert(seg.uuid.clone()) {
                        let from = self.time;
                        let target = seg.end;
                        let cat_name = services::sponsor_category_name(&seg.category);
                        self.seek_to(target);
                        self.last_sb_skip = Some((seg.clone(), from, Instant::now() + Duration::from_secs(7)));
                        if s.sb_notify {
                            crate::events::toast(tf!("Skipped {0}", translate(cat_name)));
                        }
                        let server = s.sponsorblock_server.clone();
                        let uuid = seg.uuid.clone();
                        std::thread::spawn(move || services::sponsor_viewed(&server, &uuid));
                    }
                    next_prompt = None;
                    break;
                }
                "ask" => {
                    if !self.skipped.contains(&seg.uuid) && next_prompt.is_none() {
                        next_prompt = Some(seg);
                    }
                }
                _ => {}
            }
        }
        self.sb_prompt = next_prompt;
        if should_mute {
            if !self.muted_by_sb {
                self.muted_by_sb = true;
                if let Some(m) = &self.mpv {
                    m.set_flag("mute", true);
                }
            }
        } else if self.muted_by_sb {
            self.muted_by_sb = false;
            if let Some(m) = &self.mpv {
                m.set_flag("mute", self.muted);
            }
        }
    }

    pub fn active_sb_unskip(&self) -> Option<&(Segment, f64, Instant)> {
        self.last_sb_skip.as_ref().filter(|(_, _, until)| Instant::now() < *until)
    }

    pub fn unskip_sb(&mut self) {
        if let Some((_, from, _)) = self.last_sb_skip.take() {
            self.seek_to(from);
        }
    }

    pub fn vote_sb(&self, uuid: String, up: bool) {
        let s = store::settings_snapshot();
        let server = s.sponsorblock_server.clone();
        let uid = if s.sb_user_id.trim().is_empty() {
            let generated = services::new_sb_user_id();
            store::update_settings(|st| st.sb_user_id = generated.clone());
            generated
        } else {
            s.sb_user_id.clone()
        };
        std::thread::spawn(move || match services::sponsor_vote(&server, &uuid, &uid, up) {
            Ok(()) => crate::events::toast(translate("Vote submitted")),
            Err(e) => crate::events::toast(tf!("Vote failed: {0}", e)),
        });
    }

    pub fn skip_sb_prompt(&mut self) {
        if let Some(seg) = self.sb_prompt.take() {
            let from = self.time;
            self.skipped.insert(seg.uuid.clone());
            self.seek_to(seg.end);
            self.last_sb_skip = Some((seg.clone(), from, Instant::now() + Duration::from_secs(7)));
            let server = store::settings_snapshot().sponsorblock_server.clone();
            let uuid = seg.uuid;
            std::thread::spawn(move || services::sponsor_viewed(&server, &uuid));
        }
    }

    pub fn dismiss_sb_prompt(&mut self) {
        if let Some(seg) = self.sb_prompt.take() {
            self.skipped.insert(seg.uuid);
        }
    }

    pub fn buffered_ranges(&self) -> Vec<(f64, f64)> {
        if let Some(r) = &self.cache_ranges {
            return r.clone();
        }
        if self.cache_time > self.time {
            return vec![(self.time, self.cache_time)];
        }
        Vec::new()
    }

    pub fn save_progress(&mut self, force: bool) {
        let Some(v) = &self.video else { return };
        if self.is_live() || self.duration <= 0.0 {
            return;
        }
        self.last_progress_save = self.time;
        store::history_progress_queued(&v.id, self.time, self.duration, force);
    }

    pub fn finish_playback_history(&mut self) {
        if let Some(rep) = self.history_report.take() {
            rep.finish(self.time);
        }
    }

    pub fn abandon_playback_history(&mut self) {
        if let Some(rep) = self.history_report.take() {
            rep.abandon();
        }
    }

    pub fn toggle_pause(&mut self) {
        if self.eof {
            self.eof = false;
            self.seek_to(0.0);
            self.set_paused(false);
        } else {
            self.set_paused(!self.paused);
        }
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
        if let Some(m) = &self.mpv {
            m.set_flag("pause", paused);
        }
    }

    pub fn seek_to(&mut self, target: f64) {
        self.seek_to_mode(target, true);
    }

    pub fn seek_to_mode(&mut self, target: f64, exact: bool) {
        let clamped = if self.duration > 0.0 {
            target.clamp(0.0, self.duration)
        } else {
            target.max(0.0)
        };
        if !exact && self.last_scrub_seek.elapsed() < Duration::from_millis(60) {
            self.time = clamped;
            return;
        }
        self.last_scrub_seek = Instant::now();
        self.time = clamped;
        self.eof = false;
        if let Some(rep) = &self.history_report {
            rep.seek(clamped);
        }
        if let Some(m) = &self.mpv {
            let mode = if exact { "absolute+exact" } else { "absolute+keyframes" };
            let _ = m.command(&["seek", &format!("{clamped:.2}"), mode]);
        }
    }

    pub fn seek_by(&mut self, delta: f64) {
        self.seek_to(self.time + delta);
    }

    pub fn set_volume_live(&mut self, v: f64) {
        let clamped = v.clamp(0.0, 100.0);
        self.volume = clamped;
        if clamped > 0.0 && self.muted {
            self.muted = false;
            if let Some(m) = &self.mpv {
                m.set_flag("mute", false);
            }
        }
        if let Some(m) = &self.mpv {
            m.set_f64("volume", clamped);
        }
    }

    pub fn set_volume(&mut self, v: f64) {
        self.set_volume_live(v);
        let vol = self.volume;
        store::update_settings(|s| s.volume = vol);
    }

    pub fn toggle_mute(&mut self) {
        self.muted = !self.muted;
        if let Some(m) = &self.mpv {
            m.set_flag("mute", self.muted);
        }
    }

    pub fn set_speed(&mut self, speed: f64) {
        let clamped = (speed * 100.0).round() / 100.0;
        let clamped = clamped.clamp(0.25, 4.0);
        self.speed = clamped;
        self.speed_user_set = true;
        if let Some(m) = &self.mpv {
            m.set_f64("speed", clamped);
        }
        let s = store::settings_snapshot();
        if s.remember_speed_per_channel {
            if let Some(ch) = self.channel_id.as_deref() {
                store::set_channel_speed(ch, clamped);
            }
        } else if s.remember_speed {
            store::update_settings(|st| st.last_speed = Some(clamped));
        }
    }

    pub fn apply_channel_id(&mut self, channel_id: Option<String>) {
        let Some(ch) = channel_id.filter(|id| !id.is_empty()) else {
            return;
        };
        if let Some(v) = &mut self.video {
            if v.channel_id.is_none() {
                v.channel_id = Some(ch.clone());
            }
        }
        if self.channel_id.as_deref() == Some(ch.as_str()) {
            return;
        }
        self.channel_id = Some(ch.clone());
        let s = store::settings_snapshot();
        if s.remember_speed_per_channel && !self.speed_user_set {
            let next = store::channel_speed(&ch).unwrap_or(s.default_speed);
            self.speed = next;
            if self.boost.is_some() {
                self.boost = Some(next);
            } else if let Some(m) = &self.mpv {
                m.set_f64("speed", next);
            }
        }
    }

    pub fn step_speed(&mut self, increase: bool) {
        let snapped = (self.speed * 4.0).round() / 4.0;
        let delta = if increase { 0.25 } else { -0.25 };
        self.set_speed(snapped + delta);
    }

    pub fn start_boost(&mut self) {
        if self.boost.is_none() && self.video.is_some() {
            self.boost = Some(self.speed);
            if let Some(m) = &self.mpv {
                m.set_f64("speed", 2.0);
            }
            self.show_feedback(KeyboardFeedback::Speed(2.0));
        }
    }

    pub fn end_boost(&mut self) {
        if let Some(prev) = self.boost.take() {
            if let Some(m) = &self.mpv {
                m.set_f64("speed", prev);
            }
        }
    }

    pub fn show_feedback(&mut self, fb: KeyboardFeedback) {
        self.feedback_serial += 1;
        self.feedback = Some((fb, Instant::now() + Duration::from_millis(750), self.feedback_serial));
    }

    pub fn active_feedback(&self) -> Option<KeyboardFeedback> {
        self.feedback
            .and_then(|(fb, until, _)| (Instant::now() < until).then_some(fb))
    }

    pub fn set_quality(&mut self, q: u32) {
        if self.quality == q {
            return;
        }
        self.quality = q;
        if store::settings_snapshot().remember_quality {
            store::update_settings(|s| s.default_quality = q);
        }
        self.pending_seek = Some(self.time);
        self.load_selected_stream();
    }

    pub fn set_audio_only(&mut self, on: bool) {
        if self.audio_only == on {
            return;
        }
        self.audio_only = on;
        if on {
            self.surface.clear();
        }
        self.pending_seek = Some(self.time);
        self.load_selected_stream();
    }

    pub fn set_audio_track(&mut self, track: Option<String>) {
        self.audio_track = track;
        self.pending_seek = Some(self.time);
        self.load_selected_stream();
    }

    pub fn available_qualities(&self) -> Vec<u32> {
        let Some(info) = &self.streams else { return Vec::new() };
        let mut qs: Vec<u32> = info
            .video
            .iter()
            .chain(info.muxed.iter())
            .map(streams::fmt_class)
            .filter(|q| *q > 0)
            .collect();
        qs.sort_unstable();
        qs.dedup();
        qs.reverse();
        qs
    }

    pub fn audio_tracks(&self) -> Vec<String> {
        let Some(info) = &self.streams else { return Vec::new() };
        let mut out: Vec<String> = info
            .audio
            .iter()
            .filter_map(|a| a.audio_language.clone())
            .filter(|n| !n.is_empty())
            .collect();
        out.sort();
        out.dedup();
        out
    }

    pub fn set_caption(&mut self, idx: Option<usize>) {
        self.caption = idx;
        if let Some(i) = idx {
            if let Some(lang) = self
                .streams
                .as_ref()
                .and_then(|s| s.captions.get(i))
                .map(|c| c.lang.clone())
            {
                store::update_settings(|s| {
                    s.captions_enabled = true;
                    s.captions_lang = lang;
                });
            }
            self.apply_caption_track(i);
        } else {
            store::update_settings(|s| s.captions_enabled = false);
            if let Some(m) = &self.mpv {
                let _ = m.command(&["sub-remove"]);
                m.set("sid", "no");
            }
        }
    }

    fn apply_caption_track(&self, idx: usize) {
        let Some(info) = &self.streams else { return };
        let Some(track) = info.captions.get(idx) else { return };
        let Some(m) = &self.mpv else { return };
        let _ = m.command(&["sub-remove"]);
        let url = if self.is_live() {
            proxy::local_pass(&track.url)
        } else {
            proxy::local_caption(&track.url)
        };
        let _ = m.command(&["sub-add", &url, "select", &track.name, &track.lang]);
        self.restyle_captions();
    }

    pub fn toggle_captions(&mut self) {
        if self.caption.is_some() {
            self.set_caption(None);
        } else if let Some(info) = &self.streams {
            let lang = store::settings_snapshot().captions_lang.clone();
            let idx = pick_caption(info, &lang).or_else(|| (!info.captions.is_empty()).then_some(0));
            self.set_caption(idx);
        }
    }

    pub fn restyle_captions(&self) {
        let Some(m) = &self.mpv else { return };
        let s = store::settings_snapshot();
        m.set("sub-font", caption_font(&s.caption_font));
        m.set_f64("sub-font-size", s.caption_size as f64);
        m.set("sub-color", &mpv_color(s.caption_color, s.caption_opacity));
        m.set("sub-back-color", &mpv_color(s.caption_bg_color, s.caption_bg_opacity));
        m.set(
            "sub-border-style",
            if s.caption_background {
                "background-box"
            } else {
                "outline-and-shadow"
            },
        );
        m.set("sub-margin-y", &self.caption_margin.to_string());
        match s.caption_edge.as_str() {
            "none" => {
                m.set_f64("sub-border-size", 0.0);
                m.set_f64("sub-shadow-offset", 0.0);
            }
            "outline" => {
                m.set_f64("sub-border-size", 2.4);
                m.set_f64("sub-shadow-offset", 0.0);
            }
            _ => {
                m.set_f64("sub-border-size", 1.2);
                m.set_f64("sub-shadow-offset", 2.0);
            }
        }
    }

    pub fn set_caption_margin(&mut self, margin: u32) {
        if self.caption_margin != margin {
            self.caption_margin = margin;
            if let Some(m) = &self.mpv {
                m.set("sub-margin-y", &margin.to_string());
            }
        }
    }

    pub fn apply_settings(&mut self) {
        let s = store::settings_snapshot();
        if !s.ambient_mode {
            self.ambient = None;
            self.ambient_live.set([0.08, 0.08, 0.10, 0.0]);
        }
        if let Some(m) = &self.mpv {
            m.set("hwdec", if s.hwdec { "auto-safe" } else { "no" });
            m.set_sample_enabled(s.ambient_mode || s.aspect_mode == "auto");
            let af = audio_filter(
                &s.eq_preset,
                s.normalize_volume,
                self.streams.as_ref().and_then(|st| st.loudness_db),
            );
            m.set("af", &af);
        }
        if self.video.as_ref().is_some_and(|v| v.is_short) {
            self.set_loop(!s.shorts_autoadvance);
        } else if self.loop_video != s.loop_video {
            self.set_loop(s.loop_video);
        }
        if self.audio_only != s.audio_only && self.video.is_some() {
            self.set_audio_only(s.audio_only);
        }
        self.restyle_captions();
    }

    pub fn set_eq_preset(&mut self, preset: &str) {
        store::update_settings(|s| s.eq_preset = preset.to_string());
        self.apply_settings();
    }

    pub fn set_loop(&mut self, on: bool) {
        self.loop_video = on;
        if let Some(m) = &self.mpv {
            m.set_flag("loop-file", on);
        }
    }

    pub fn ab_mark_a(&mut self) {
        self.ab_a = Some(self.time);
        if self.ab_b.is_some_and(|b| b <= self.time) {
            self.ab_b = None;
        }
        if let Some(m) = &self.mpv {
            m.set_f64("ab-loop-a", self.time);
            if self.ab_b.is_none() {
                m.set("ab-loop-b", "no");
            }
        }
    }

    pub fn ab_mark_b(&mut self) {
        if let Some(a) = self.ab_a {
            if self.time > a + 0.25 {
                self.ab_b = Some(self.time);
                if let Some(m) = &self.mpv {
                    m.set_f64("ab-loop-b", self.time);
                }
            }
        }
    }

    pub fn ab_clear(&mut self) {
        self.ab_a = None;
        self.ab_b = None;
        if let Some(m) = &self.mpv {
            m.set("ab-loop-a", "no");
            m.set("ab-loop-b", "no");
        }
    }

    pub fn frame_step(&mut self, forward: bool) {
        if let Some(m) = &self.mpv {
            self.paused = true;
            let _ = m.command(&[if forward { "frame-step" } else { "frame-back-step" }]);
        }
    }

    pub fn screenshot(&mut self) {
        let Some(m) = &self.mpv else { return };
        let dir = dirs::picture_dir()
            .or_else(dirs::download_dir)
            .unwrap_or_else(store::data_dir);
        let _ = std::fs::create_dir_all(&dir);
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
        let vid = self
            .video
            .as_ref()
            .map(|v| v.id.as_str())
            .unwrap_or("frame");
        let path = dir.join(format!("streamtube-{vid}-{stamp}.png"));
        let path_str = path.to_string_lossy().into_owned();
        if m.command(&["screenshot-to-file", &path_str, "video"]).is_ok() {
            crate::events::toast(tf!("Screenshot saved to {0}", path_str));
        }
    }

    pub fn set_queue(&mut self, videos: Vec<VideoItem>, start_index: usize) {
        self.queue = videos;
        self.queue_pos = (!self.queue.is_empty()).then_some(start_index.min(self.queue.len().saturating_sub(1)));
    }

    pub fn merge_playlist_window(&mut self, items: Vec<VideoItem>, cur_id: &str) {
        if self.queue.len() > items.len() && self.queue.iter().any(|v| v.id == cur_id) {
            for item in items {
                if !self.queue.iter().any(|existing| existing.id == item.id) {
                    self.queue.push(item);
                }
            }
            self.queue_pos = self.queue.iter().position(|v| v.id == cur_id);
        } else {
            let idx = items.iter().position(|v| v.id == cur_id).unwrap_or(0);
            self.set_playlist_queue(items, idx);
        }
    }

    pub fn stop(&mut self) {
        self.save_progress(true);
        if self.error.is_some() || self.time < 5.0 {
            self.abandon_playback_history();
        } else {
            self.finish_playback_history();
        }
        self.load_serial += 1;
        if let Some(m) = &self.mpv {
            let _ = m.command(&["stop"]);
        }
        self.surface.clear();
        self.video = None;
        self.streams = None;
        self.loading = false;
        self.buffering = false;
        self.playback_ready = false;
        self.error = None;
        self.time = 0.0;
        self.duration = 0.0;
        self.paused = true;
        self.eof = false;
        self.ended_event = false;
        self.segments.clear();
        self.sb_prompt = None;
        self.last_sb_skip = None;
        self.ab_clear();
        self.ambient = None;
        self.ambient_live.set([0.08, 0.08, 0.10, 0.0]);
    }

    pub fn current_chapter(&self) -> Option<&Chapter> {
        self.chapters.iter().rfind(|c| self.time >= c.start)
    }

    pub fn seek_chapter(&mut self, dir: i32) -> bool {
        if self.chapters.is_empty() {
            return false;
        }
        let cur = self
            .chapters
            .iter()
            .rposition(|c| self.time >= c.start)
            .unwrap_or(0);
        let next = if dir < 0 {
            if self.time - self.chapters[cur].start > 3.0 {
                cur
            } else {
                cur.saturating_sub(1)
            }
        } else {
            (cur + 1).min(self.chapters.len() - 1)
        };
        self.seek_to(self.chapters[next].start);
        true
    }

    pub fn jump_ahead_target(&self) -> Option<f64> {
        if !store::settings_snapshot().jump_ahead || self.heatmap.is_empty() || self.duration <= 0.0 {
            return None;
        }
        self.heatmap
            .iter()
            .filter(|(start, _, score)| *start > self.time + 5.0 && *score >= 0.75)
            .max_by(|a, b| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(start, _, _)| *start)
    }

    pub fn enqueue(&mut self, v: VideoItem) {
        if self.video.is_none() {
            self.queue.push(v.clone());
            self.queue_pos = Some(self.queue.len() - 1);
            self.play(v, None);
        } else {
            if self.queue.is_empty() {
                if let Some(cur) = self.video.clone() {
                    self.queue.push(cur);
                    self.queue_pos = Some(0);
                }
            }
            self.queue.push(v);
        }
    }

    pub fn set_playlist_queue(&mut self, items: Vec<VideoItem>, start_idx: usize) {
        self.queue = items;
        self.queue_pos = (!self.queue.is_empty()).then_some(start_idx.min(self.queue.len().saturating_sub(1)));
    }

    pub fn has_next_in_queue(&self) -> bool {
        if let Some(pos) = self.queue_pos {
            if pos + 1 < self.queue.len() || (self.loop_queue && !self.queue.is_empty()) {
                return true;
            }
        }
        false
    }

    pub fn next_video(&mut self) -> Option<VideoItem> {
        if let Some(pos) = self.queue_pos {
            if pos + 1 < self.queue.len() {
                let next_pos = pos + 1;
                self.queue_pos = Some(next_pos);
                return self.queue.get(next_pos).cloned();
            }
            if self.loop_queue && !self.queue.is_empty() {
                self.queue_pos = Some(0);
                return self.queue.first().cloned();
            }
        }
        self.autoplay_next.clone()
    }

    pub fn prev_video(&mut self) -> Option<VideoItem> {
        if self.time > 5.0 {
            self.seek_to(0.0);
            return None;
        }
        if let Some(pos) = self.queue_pos {
            if pos > 0 {
                let prev_pos = pos - 1;
                self.queue_pos = Some(prev_pos);
                return self.queue.get(prev_pos).cloned();
            }
        }
        if let Some(prev) = self.played_before.pop() {
            self.going_back = Some(prev.id.clone());
            return Some(prev);
        }
        self.seek_to(0.0);
        None
    }

    pub fn shuffle_queue(&mut self) {
        use rand::seq::SliceRandom;
        if self.queue.len() < 2 {
            return;
        }
        let cur = self.queue_pos.and_then(|i| self.queue.get(i).cloned());
        if let Some(i) = self.queue_pos {
            if i < self.queue.len() {
                self.queue.remove(i);
            }
        }
        let mut rng = rand::rng();
        self.queue.shuffle(&mut rng);
        if let Some(c) = cur {
            self.queue.insert(0, c);
            self.queue_pos = Some(0);
        }
        self.queue_shuffle = !self.queue_shuffle;
    }

    pub fn clear_queue(&mut self) {
        self.queue.clear();
        self.queue_pos = None;
    }

    pub fn remove_watched(&mut self, watched: &HashSet<String>) -> usize {
        let cur_id = self.video.as_ref().map(|v| v.id.clone());
        let before = self.queue.len();
        self.queue
            .retain(|v| Some(&v.id) == cur_id.as_ref() || !watched.contains(&v.id));
        self.queue_pos = cur_id
            .as_deref()
            .and_then(|id| self.queue.iter().position(|v| v.id == id));
        before - self.queue.len()
    }

    pub fn refresh_stats_async(&mut self) {
        if !self.show_stats || self.stats_in_flight || self.stats_updated.elapsed() < Duration::from_secs(1) {
            return;
        }
        let Some(m) = self.mpv.clone() else { return };
        self.stats_in_flight = true;
        self.stats_updated = Instant::now();
        let pid = self.id;
        let vid = self.video.as_ref().map(|v| v.id.clone());
        let video_size = self.video_size;
        let fps = self.fps;
        let buf_health = (self.cache_time - self.time).max(0.0);
        std::thread::spawn(move || {
            let mut rows = Vec::new();
            if let Some(id) = vid {
                rows.push(("Video ID", id));
            }
            rows.push((
                "Viewport / Frames",
                format!("{}x{} @ {:.1} fps", video_size.0 as u32, video_size.1 as u32, fps),
            ));
            rows.push(("GPU Pipeline", m.backend_label()));
            if let Some(hw) = m.get_string("hwdec-current") {
                rows.push(("Hardware Decode", if hw.is_empty() { "Software".into() } else { hw }));
            }
            if let Some(vc) = m.get_string("video-codec") {
                rows.push(("Video Codec", vc));
            }
            if let Some(ac) = m.get_string("audio-codec-name") {
                rows.push(("Audio Codec", ac));
            }
            if let Some(vb) = m.get_f64("video-bitrate") {
                rows.push(("Video Bitrate", format!("{:.0} kbps", vb / 1000.0)));
            }
            if let Some(ab) = m.get_f64("audio-bitrate") {
                rows.push(("Audio Bitrate", format!("{:.0} kbps", ab / 1000.0)));
            }
            if let Some(dropped) = m.get_f64("decoder-frame-drop-count") {
                rows.push(("Dropped Frames", format!("{}", dropped as u64)));
            }
            rows.push(("Buffer Health", format!("{buf_health:.1} s")));
            rows.push(("Presented Frames", m.presented_frames().to_string()));
            dispatch(move |state, _| {
                if let Some(p) = state.player_by_id_mut(pid) {
                    p.cached_stats = rows;
                    p.stats_in_flight = false;
                }
            });
        });
    }

    pub fn stats(&self) -> Vec<(&'static str, String)> {
        if !self.cached_stats.is_empty() {
            return self.cached_stats.clone();
        }
        let mut rows = Vec::new();
        if let Some(v) = &self.video {
            rows.push(("Video ID", v.id.clone()));
        }
        rows.push((
            "Viewport / Frames",
            format!("{}x{} @ {:.1} fps", self.video_size.0 as u32, self.video_size.1 as u32, self.fps),
        ));
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eof_reached_is_ignored_while_loading_and_fires_once_ready() {
        let mut p = Player::new();
        p.video = Some(VideoItem {
            id: "test-eof".into(),
            ..Default::default()
        });
        p.loading = true;
        assert!(!p.on_mpv_event(MpvEvent::Prop("eof-reached", PropValue::Flag(true))));
        assert!(!p.eof);
        assert!(!p.ended_event);

        p.loading = false;
        assert!(p.on_mpv_event(MpvEvent::Prop("eof-reached", PropValue::Flag(true))));
        assert!(p.eof);
        assert!(p.ended_event);
    }

    #[test]
    fn stop_clears_sb_mute_and_playback_state() {
        let mut p = Player::new();
        p.video = Some(VideoItem {
            id: "test-stop".into(),
            ..Default::default()
        });
        p.muted_by_sb = true;
        p.paused = false;
        p.eof = true;
        p.stop();
        assert!(p.video.is_none());
        assert!(p.paused);
        assert!(!p.eof);
        assert!(!p.ended_event);
        assert!(p.last_sb_skip.is_none());
    }

    fn test_stream_info(id: &str, is_live: bool) -> Arc<StreamInfo> {
        Arc::new(StreamInfo {
            id: id.into(),
            title: "Test".into(),
            author: "Channel".into(),
            channel_id: String::new(),
            length_secs: 120,
            view_count: None,
            description: String::new(),
            is_live,
            hls_url: None,
            video: Vec::new(),
            audio: Vec::new(),
            muxed: Vec::new(),
            captions: Vec::new(),
            original_language: None,
            default_caption_index: None,
            storyboard: None,
            loudness_db: None,
            source: "test",
            hls_only: false,
            endscreen: Vec::new(),
        })
    }

    #[test]
    fn load_time_endfile_errors_recover_and_surface_while_loading() {
        let mut p = Player::new();
        p.video = Some(VideoItem {
            id: "test-load-err".into(),
            ..Default::default()
        });
        p.loading = true;
        p.buffering = true;

        assert!(!p.on_mpv_event(MpvEvent::EndFile {
            eof: false,
            error: Some("early stop".into()),
        }));
        assert!(p.loading);
        assert!(p.error.is_none());

        p.streams = Some(test_stream_info("test-load-err", false));
        assert!(!p.on_mpv_event(MpvEvent::EndFile {
            eof: false,
            error: None,
        }));
        assert!(p.loading);

        assert!(p.on_mpv_event(MpvEvent::EndFile {
            eof: false,
            error: Some("http 403".into()),
        }));
        assert_eq!(p.stale_retries, 1);
        assert!(p.loading);
        assert!(p.error.is_none());

        assert!(p.on_mpv_event(MpvEvent::EndFile {
            eof: false,
            error: Some("http 403 again".into()),
        }));
        assert!(!p.loading);
        assert!(!p.buffering);
        assert_eq!(p.error.as_deref(), Some("http 403 again"));
    }

    #[test]
    fn live_rejoin_stops_after_three_attempts() {
        let mut p = Player::new();
        p.video = Some(VideoItem {
            id: "test-live-rejoin".into(),
            is_live: true,
            ..Default::default()
        });

        for expected in 1..=3 {
            p.streams = Some(test_stream_info("test-live-rejoin", true));
            p.loading = false;
            assert!(p.on_mpv_event(MpvEvent::EndFile {
                eof: false,
                error: Some("stream dropped".into()),
            }));
            assert_eq!(p.live_rejoins, expected);
            assert!(p.loading);
            assert!(p.error.is_none());
            assert!(p.streams.is_none());
        }

        p.streams = Some(test_stream_info("test-live-rejoin", true));
        p.loading = false;
        assert!(p.on_mpv_event(MpvEvent::EndFile {
            eof: false,
            error: Some("stream failed permanently".into()),
        }));
        assert_eq!(p.live_rejoins, 3);
        assert!(!p.loading);
        assert!(!p.buffering);
        assert_eq!(p.error.as_deref(), Some("stream failed permanently"));
    }

    struct ChannelSpeedGuard {
        channel_id: String,
        prev_remember_per_channel: bool,
        prev_default_speed: f64,
    }

    impl ChannelSpeedGuard {
        fn new(channel_id: &str, remember_per_channel: bool, default_speed: f64) -> Self {
            let snap = store::settings_snapshot();
            let guard = Self {
                channel_id: channel_id.to_string(),
                prev_remember_per_channel: snap.remember_speed_per_channel,
                prev_default_speed: snap.default_speed,
            };
            store::update_settings(|st| {
                st.remember_speed_per_channel = remember_per_channel;
                st.default_speed = default_speed;
            });
            guard
        }
    }

    impl Drop for ChannelSpeedGuard {
        fn drop(&mut self) {
            store::clear_channel_speed(&self.channel_id);
            store::update_settings(|st| {
                st.remember_speed_per_channel = self.prev_remember_per_channel;
                st.default_speed = self.prev_default_speed;
            });
        }
    }

    #[test]
    fn channel_speed_applies_when_channel_id_resolves_after_play() {
        let _lock = store::HISTORY_TEST_LOCK.lock();
        let ch_id = "UCchannelSpeedResolveTest";
        let _guard = ChannelSpeedGuard::new(ch_id, true, 1.0);
        store::set_channel_speed(ch_id, 1.75);

        let mut p = Player::new();
        p.play(
            VideoItem {
                id: "vid-ch-speed-1".into(),
                ..Default::default()
            },
            None,
        );
        assert_eq!(p.speed, 1.0);

        p.apply_channel_id(Some(ch_id.into()));
        assert_eq!(p.speed, 1.75);
        assert_eq!(p.channel_id.as_deref(), Some(ch_id));
    }

    #[test]
    fn resolved_channel_id_does_not_overwrite_manual_speed() {
        let _lock = store::HISTORY_TEST_LOCK.lock();
        let ch_id = "UCchannelSpeedManualTest";
        let _guard = ChannelSpeedGuard::new(ch_id, true, 1.0);
        store::set_channel_speed(ch_id, 1.75);

        let mut p = Player::new();
        p.play(
            VideoItem {
                id: "vid-ch-speed-2".into(),
                ..Default::default()
            },
            None,
        );
        p.set_speed(1.25);
        p.apply_channel_id(Some(ch_id.into()));
        assert_eq!(p.speed, 1.25);
    }
}
