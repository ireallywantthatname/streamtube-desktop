use crate::media_session::Command as MediaCommand;
use crate::player::mpv::MpvEvent;
use crate::tray::TrayCommand;
use crate::ui::state::AppState;
use parking_lot::{Mutex, RwLock};
use rune::{Tx, Waker};
use std::sync::{OnceLock, mpsc};

pub type StateTask = Box<dyn FnOnce(&mut AppState, &mut Tx) + Send>;

pub enum AppEvent {
    Mpv { player_id: u64, event: MpvEvent },
    PreviewMpv(MpvEvent),
    Media(MediaCommand),
    Tray(TrayCommand),
    OpenLink(String),
    Refresh,
    Toast(String),
    Task(StateTask),
}

struct EventBus {
    tx: mpsc::Sender<AppEvent>,
    rx: Mutex<mpsc::Receiver<AppEvent>>,
    waker: RwLock<Option<Waker>>,
}

static BUS: OnceLock<EventBus> = OnceLock::new();

fn bus() -> &'static EventBus {
    BUS.get_or_init(|| {
        let (tx, rx) = mpsc::channel();
        EventBus {
            tx,
            rx: Mutex::new(rx),
            waker: RwLock::new(None),
        }
    })
}

pub fn set_waker(waker: Waker) {
    *bus().waker.write() = Some(waker);
}

pub fn wake() {
    if let Some(w) = bus().waker.read().as_ref() {
        w();
    }
}

pub fn emit(event: AppEvent) {
    let _ = bus().tx.send(event);
    wake();
}

pub fn dispatch(task: impl FnOnce(&mut AppState, &mut Tx) + Send + 'static) {
    emit(AppEvent::Task(Box::new(task)));
}

pub fn toast(message: impl Into<String>) {
    emit(AppEvent::Toast(message.into()));
}

pub fn refresh() {
    emit(AppEvent::Refresh);
}

pub fn drain() -> Vec<AppEvent> {
    let rx = bus().rx.lock();
    let mut out = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        out.push(ev);
    }
    out
}
