pub const ACCENTS: [u32; 7] = [0xFF0033, 0xF0307E, 0xAB47BC, 0x3EA6FF, 0x00BFA5, 0x2BA640, 0xFFA000];
pub const BRAND: u32 = 0xF0307E;

pub fn icon_accent(accent: u32) -> u32 {
    if ACCENTS.contains(&accent) {
        return accent;
    }
    let d = |a: u32, b: u32| {
        let c = |s: u32| ((a >> s) & 255) as i32 - ((b >> s) & 255) as i32;
        c(16).pow(2) + c(8).pow(2) + c(0).pow(2)
    };
    *ACCENTS.iter().min_by_key(|a| d(**a, accent)).unwrap_or(&BRAND)
}

pub fn apply() {
    let accent = icon_accent(crate::store::settings_snapshot().accent);
    crate::tray::update_icon(accent);
    std::thread::spawn(move || update_menu_icon(accent));
}

fn update_menu_icon(accent: u32) {
    let png: &[u8] = match accent {
        0xFF0033 => include_bytes!("../../assets/accent/ff0033.png"),
        0xAB47BC => include_bytes!("../../assets/accent/ab47bc.png"),
        0x3EA6FF => include_bytes!("../../assets/accent/3ea6ff.png"),
        0x00BFA5 => include_bytes!("../../assets/accent/00bfa5.png"),
        0x2BA640 => include_bytes!("../../assets/accent/2ba640.png"),
        0xFFA000 => include_bytes!("../../assets/accent/ffa000.png"),
        _ => include_bytes!("../../assets/accent/f0307e.png"),
    };
    let Some(base) = dirs::data_dir() else { return };
    let dir = base.join("icons/hicolor/256x256/apps");
    let path = dir.join("streamtube.png");
    if std::fs::read(&path).map(|b| b == png).unwrap_or(false) {
        return;
    }
    let _ = std::fs::create_dir_all(&dir);
    if std::fs::write(&path, png).is_ok() {
        let _ = std::process::Command::new("touch").arg(base.join("icons/hicolor")).status();
        let _ = std::process::Command::new("gtk-update-icon-cache")
            .args(["-q", "-t", "-f"])
            .arg(base.join("icons/hicolor"))
            .status();
    }
}
