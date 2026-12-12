use crate::player::controller::Player;
use std::time::Instant;

const DRIFT: f64 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Play,
    Pause,
    Toggle,
    Stop,
    Next,
    Previous,
    Seek(f64),
    SeekBy(f64),
    Raise,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Playing,
    Paused,
    Stopped,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub id: String,
    pub title: String,
    pub channel: String,
    pub duration: f64,
    pub rate: f64,
    pub speed: f64,
    pub state: State,
    pub live: bool,
    pub can_next: bool,
    pub can_previous: bool,
}

impl Snapshot {
    pub fn of(p: &Player) -> Option<Snapshot> {
        let video = p.video.as_ref()?;
        let state = if p.eof {
            State::Stopped
        } else if p.paused || p.error.is_some() {
            State::Paused
        } else {
            State::Playing
        };
        let moving = state == State::Playing && !p.loading && !p.buffering && !p.seeking;
        let live = video.is_live || p.streams.as_ref().is_some_and(|s| s.is_live);
        Some(Snapshot {
            id: video.id.clone(),
            title: video.title.clone(),
            channel: video.channel_name.clone(),
            duration: if live { 0.0 } else { p.duration.max(0.0).round() },
            rate: if moving { p.speed } else { 0.0 },
            speed: p.speed,
            state,
            live,
            can_next: p.queue_pos.is_some_and(|i| i + 1 < p.queue.len()) || p.autoplay_next.is_some(),
            can_previous: true,
        })
    }

    pub fn can_seek(&self) -> bool {
        !self.live && self.duration > 0.0
    }
}

pub fn thumbnail_url(id: &str) -> String {
    format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg")
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Clock {
    anchor: Option<(f64, Instant)>,
}

impl Clock {
    pub fn set(&mut self, time: f64) {
        self.anchor = Some((time, Instant::now()));
    }

    pub fn position(&self, rate: f64) -> f64 {
        self.anchor.map_or(0.0, |(at, when)| at + when.elapsed().as_secs_f64() * rate)
    }

    pub fn drifted(&self, rate: f64, time: f64) -> bool {
        self.anchor.is_none() || (self.position(rate) - time).abs() > DRIFT
    }
}
