use crate::events::{AppEvent, emit};
use crate::i18n::t;
use parking_lot::Mutex;
use rune::{Tray, TrayEvent, TrayIcon, TrayItem, TraySpec};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayCommand {
    Show(Option<String>),
    TogglePause,
    HostLost,
    Quit,
}

static TRAY: Mutex<Option<Tray>> = Mutex::new(None);

fn menu_items() -> Vec<TrayItem> {
    vec![
        TrayItem::Action {
            id: "show".into(),
            label: t("Open Stream Tube").into(),
            enabled: true,
        },
        TrayItem::Action {
            id: "play_pause".into(),
            label: t("Play / Pause").into(),
            enabled: true,
        },
        TrayItem::Separator,
        TrayItem::Action {
            id: "quit".into(),
            label: t("Quit").into(),
            enabled: true,
        },
    ]
}

fn icon_png(accent: u32) -> &'static [u8] {
    match crate::ui::app_icon::icon_accent(accent) {
        0xFF0033 => include_bytes!("../assets/accent/ff0033.png"),
        0xAB47BC => include_bytes!("../assets/accent/ab47bc.png"),
        0x3EA6FF => include_bytes!("../assets/accent/3ea6ff.png"),
        0x00BFA5 => include_bytes!("../assets/accent/00bfa5.png"),
        0x2BA640 => include_bytes!("../assets/accent/2ba640.png"),
        0xFFA000 => include_bytes!("../assets/accent/ffa000.png"),
        _ => include_bytes!("../assets/accent/f0307e.png"),
    }
}

pub fn sync_enabled() {
    let enabled = crate::store::settings_snapshot().minimize_to_tray;
    let mut slot = TRAY.lock();
    if !enabled {
        *slot = None;
        return;
    }
    if slot.is_some() {
        return;
    }
    let accent = crate::store::settings_snapshot().accent;
    let Ok(icon) = TrayIcon::from_png(icon_png(accent)) else {
        return;
    };
    let spec = TraySpec::new("streamtube", "Stream Tube", icon)
        .tooltip("Stream Tube")
        .menu(menu_items());
    match Tray::new(spec, |event| match event {
        TrayEvent::Activate { token } => emit(AppEvent::Tray(TrayCommand::Show(token))),
        TrayEvent::Menu(id) => match id.as_str() {
            "show" => emit(AppEvent::Tray(TrayCommand::Show(None))),
            "play_pause" => emit(AppEvent::Tray(TrayCommand::TogglePause)),
            "quit" => emit(AppEvent::Tray(TrayCommand::Quit)),
            _ => {}
        },
        TrayEvent::HostChanged(shown) => {
            if !shown {
                emit(AppEvent::Tray(TrayCommand::HostLost));
            }
        }
        _ => {}
    }) {
        Ok(tray) => *slot = Some(tray),
        Err(e) => eprintln!("[tray] unavailable: {e}"),
    }
}

pub fn is_host_shown() -> bool {
    TRAY
        .lock()
        .as_ref()
        .is_some_and(|t| t.host_shown() == Some(true))
}

pub fn update_icon(accent: u32) {
    if let Some(tray) = TRAY.lock().as_ref() {
        if let Ok(icon) = TrayIcon::from_png(icon_png(accent)) {
            let _ = tray.set_icon(icon);
        }
    }
}

pub fn refresh_menu() {
    if let Some(tray) = TRAY.lock().as_ref() {
        let _ = tray.set_menu(menu_items());
    }
}

pub fn remove() {
    *TRAY.lock() = None;
}
