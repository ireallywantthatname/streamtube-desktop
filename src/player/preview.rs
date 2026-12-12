use super::mpv::{Mpv, MpvEvent, PropValue};
use super::proxy;
use crate::api::streams;
use crate::events::{AppEvent, dispatch, emit};
use crate::store;
use rune::{NativeSurface, Waker};
use std::sync::Arc;
use std::time::Duration;

const DELAY: Duration = Duration::from_millis(650);

pub struct Preview {
    mpv: Option<Arc<Mpv>>,
    pub surface: NativeSurface,
    pub id: Option<String>,
    pub pos: f64,
    pub dur: f64,
    pub ready: bool,
    serial: u64,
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
            serial: 0,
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
        self.serial += 1;
        let serial = self.serial;
        self.id = Some(id.to_string());
        self.ready = false;
        self.pos = 0.0;
        self.dur = 0.0;
        let vid = id.to_string();
        std::thread::spawn(move || {
            std::thread::sleep(DELAY);
            let info = streams::get_streams(&vid).ok();
            dispatch(move |state, _| {
                if state.preview.serial != serial {
                    return;
                }
                if let Some(info) = info {
                    state.preview.start(&info);
                }
            });
        });
    }

    pub fn stop(&mut self) {
        self.serial += 1;
        self.id = None;
        self.ready = false;
        self.pos = 0.0;
        self.dur = 0.0;
        if let Some(m) = &self.mpv {
            let _ = m.command(&["stop"]);
        }
    }

    fn start(&mut self, info: &crate::api::types::StreamInfo) {
        let url = info
            .video
            .iter()
            .filter(|v| v.height <= 480)
            .max_by_key(|v| v.height)
            .or_else(|| info.muxed.first())
            .map(|f| proxy::local_url(&f.url, f.content_length, &f.mime));
        let Some(url) = url else { return };
        if self.mpv.is_none() {
            let opts = [
                ("vo", "libmpv"),
                ("hwdec", "auto-safe"),
                ("aid", "no"),
                ("mute", "yes"),
                ("loop-file", "inf"),
                ("ytdl", "no"),
                ("osc", "no"),
                ("osd-level", "0"),
                ("sub", "no"),
            ];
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
            let _ = m.command(&["seek", &format!("{target:.2}"), "absolute"]);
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
