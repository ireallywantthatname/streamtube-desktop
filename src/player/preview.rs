use super::mpv::{Mpv, MpvEvent, PropValue};
use super::proxy;
use crate::api::streams;
use crate::events::{AppEvent, dispatch, emit};
use crate::store;
use rune::{NativeSurface, Waker};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

const DELAY: Duration = Duration::from_millis(650);
const IDLE_SHUTDOWN: Duration = Duration::from_secs(20);

pub struct Preview {
    mpv: Option<Arc<Mpv>>,
    pub surface: NativeSurface,
    pub id: Option<String>,
    pub pos: f64,
    pub dur: f64,
    pub ready: bool,
    serial: Arc<AtomicU64>,
    idle_since: Option<Instant>,
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.surface.clear();
        if let Some(m) = self.mpv.take() {
            std::thread::spawn(move || drop(m));
        }
    }
}

impl Preview {
    pub fn new() -> Self {
        Self {
            mpv: None,
            surface: NativeSurface::new(),
            id: None,
            pos: 0.0,
            dur: 0.0,
            ready: false,
            serial: Arc::new(AtomicU64::new(0)),
            idle_since: None,
        }
    }

    pub fn set_waker(&self, waker: Waker) {
        self.surface.set_waker(waker);
    }

    pub fn showing(&self) -> Option<&str> {
        self.ready.then_some(self.id.as_deref()).flatten()
    }

    pub fn hover(&mut self, id: &str, hovered: bool, main_playing: bool) {
        if !hovered {
            if self.id.as_deref() == Some(id) {
                self.stop();
            }
            return;
        }
        if !store::settings_snapshot().hover_preview || main_playing {
            return;
        }
        if self.id.as_deref() == Some(id) {
            return;
        }
        let serial = self.serial.fetch_add(1, Ordering::AcqRel) + 1;
        let serial_ref = self.serial.clone();
        self.id = Some(id.to_string());
        self.ready = false;
        self.pos = 0.0;
        self.dur = 0.0;
        self.idle_since = None;
        let vid = id.to_string();
        std::thread::spawn(move || {
            std::thread::sleep(DELAY);
            if serial_ref.load(Ordering::Acquire) != serial {
                return;
            }
            let info = streams::get_streams(&vid).ok();
            if serial_ref.load(Ordering::Acquire) != serial {
                return;
            }
            dispatch(move |state, _| {
                if state.preview.serial.load(Ordering::Acquire) != serial {
                    return;
                }
                if let Some(info) = info {
                    state.preview.start(&info);
                }
            });
        });
    }

    pub fn stop(&mut self) {
        self.serial.fetch_add(1, Ordering::AcqRel);
        self.id = None;
        self.ready = false;
        self.pos = 0.0;
        self.dur = 0.0;
        self.surface.clear();
        if let Some(m) = &self.mpv {
            let _ = m.command(&["stop"]);
            self.idle_since = Some(Instant::now());
        }
    }

    pub fn tick_idle(&mut self) {
        if self.id.is_none() {
            if let Some(since) = self.idle_since {
                if since.elapsed() >= IDLE_SHUTDOWN {
                    self.idle_since = None;
                    if let Some(m) = self.mpv.take() {
                        std::thread::spawn(move || drop(m));
                    }
                }
            }
        }
    }

    fn start(&mut self, info: &crate::api::types::StreamInfo) {
        let url = if info.hls_only || info.is_live {
            info.hls_url.as_deref().map(|u| proxy::local_hls(u, 360, None))
        } else {
            info.video
                .iter()
                .filter(|v| v.height <= 480)
                .max_by_key(|v| v.height)
                .or_else(|| info.muxed.first())
                .map(|f| proxy::local_url(&f.url, f.content_length, &f.mime))
                .or_else(|| info.hls_url.as_deref().map(|u| proxy::local_hls(u, 360, None)))
        };
        let Some(url) = url else { return };
        if self.mpv.is_none() {
            let proxy_opt = store::proxy_setting().filter(|p| store::mpv_http_proxy(p));
            let mut opts = vec![
                ("vo", "libmpv"),
                ("hwdec", "no"),
                ("aid", "no"),
                ("mute", "yes"),
                ("loop-file", "inf"),
                ("demuxer-max-bytes", "12MiB"),
                ("framedrop", "vo"),
                ("user-agent", crate::api::http::BROWSER_UA),
                ("ytdl", "no"),
                ("osc", "no"),
                ("osd-level", "0"),
                ("sub", "no"),
            ];
            if let Some(p) = proxy_opt.as_deref() {
                opts.push(("http-proxy", p));
            }
            if let Ok(m) = Mpv::new(&opts, self.surface.clone(), |ev| {
                emit(AppEvent::PreviewMpv(ev));
            }) {
                m.set_render_size(480, 270);
                m.set_sample_enabled(false);
                self.mpv = Some(m);
            }
        }
        if let Some(m) = &self.mpv {
            self.dur = info.length_secs as f64;
            let _ = m.command(&["loadfile", &url, "replace"]);
            m.set_flag("pause", false);
        }
    }

    pub fn seek_fraction(&mut self, frac: f64) {
        if self.dur <= 0.0 {
            return;
        }
        let target = (frac.clamp(0.0, 1.0) * self.dur).max(0.0);
        self.pos = target;
        if let Some(m) = &self.mpv {
            let _ = m.command(&["seek", &format!("{target:.2}"), "absolute+keyframes"]);
        }
    }

    pub fn on_event(&mut self, ev: MpvEvent) -> bool {
        match ev {
            MpvEvent::FileLoaded => {
                if self.id.is_some() {
                    self.ready = true;
                    return true;
                }
                false
            }
            MpvEvent::Prop("time-pos", PropValue::Double(t)) if t.is_finite() => {
                let changed = (self.pos - t).abs() > 0.5;
                self.pos = t;
                changed
            }
            MpvEvent::Prop("duration", PropValue::Double(d)) if d.is_finite() && d > 0.0 => {
                self.dur = d;
                false
            }
            _ => false,
        }
    }
}
