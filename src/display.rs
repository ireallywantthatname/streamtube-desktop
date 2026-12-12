use std::sync::atomic::{AtomicBool, Ordering};

static DRAWN: AtomicBool = AtomicBool::new(false);
const RELAUNCHED: &str = "STREAMTUBE_RELAUNCHED";
const GRACE: std::time::Duration = std::time::Duration::from_secs(12);

pub fn mark_drawn() {
    DRAWN.store(true, Ordering::Relaxed);
}

pub fn relaunched() -> bool {
    std::env::var_os(RELAUNCHED).is_some()
}

pub fn choose() {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
    let x11 = std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty());
    if !wayland || !x11 {
        return;
    }
    let forced = std::env::var("STREAMTUBE_BACKEND").unwrap_or_default().to_lowercase();
    let setting = crate::store::settings_snapshot().display_server.clone();
    let use_x11 = match forced.as_str() {
        "x11" => true,
        "wayland" => false,
        _ => setting == "x11" || (setting == "auto" && in_chromeos()),
    };
    if use_x11 {
        unsafe { std::env::remove_var("WAYLAND_DISPLAY") };
        return;
    }
    if forced == "wayland" || setting == "wayland" || relaunched() {
        return;
    }
    std::thread::spawn(|| {
        std::thread::sleep(GRACE);
        if DRAWN.load(Ordering::Relaxed) {
            return;
        }
        eprintln!("Stream Tube: the Wayland window didn't appear; restarting on X11 (Settings -> Backend & network -> Display server)");
        crate::store::update_settings(|s| s.display_server = "x11".into());
        let Ok(exe) = std::env::current_exe() else { return };
        let started = std::process::Command::new(exe)
            .args(std::env::args_os().skip(1))
            .env_remove("WAYLAND_DISPLAY")
            .env(RELAUNCHED, "1")
            .spawn();
        if started.is_ok() {
            std::process::exit(0);
        }
    });
}

fn in_chromeos() -> bool {
    std::path::Path::new("/opt/google/cros-containers").is_dir() || std::env::var_os("SOMMELIER_VERSION").is_some()
}
