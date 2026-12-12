pub mod ambient;
pub mod app;
pub mod app_icon;
pub mod cards;
pub mod history;
pub mod image_cache;
pub mod music;
pub mod pages;
pub mod pip;
pub mod state;
pub mod transcript_menu;
pub mod widgets;

use crate::i18n::t;
use rune::tok::TextStyle;
use rune::{Color, El, SurfaceFit, el, text};

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Route {
    Home,
    Explore(usize),
    Shorts(Option<String>),
    Subscriptions,
    Channels,
    History,
    Library,
    LocalPlaylist(i64),
    Playlist(String),
    Search(String),
    Channel(String),
    Watch {
        id: String,
        playlist: Option<String>,
        start: Option<f64>,
    },
    Settings,
    Downloads,
}

impl Route {
    pub fn title(&self) -> String {
        match self {
            Route::Home => t("Home").into(),
            Route::Explore(i) => crate::api::innertube::EXPLORE
                .get(*i)
                .map(|e| t(e.0).to_string())
                .unwrap_or_default(),
            Route::Shorts(_) => "Shorts".into(),
            Route::Subscriptions => t("Subscriptions").into(),
            Route::Channels => t("Channels").into(),
            Route::History => t("History").into(),
            Route::Library => t("Playlists").into(),
            Route::LocalPlaylist(_) | Route::Playlist(_) => t("Playlist").into(),
            Route::Search(q) => q.clone(),
            Route::Channel(_) => t("Channel").into(),
            Route::Watch { .. } => t("Watch").into(),
            Route::Settings => t("Settings").into(),
            Route::Downloads => t("Downloads").into(),
        }
    }
}

#[derive(Clone, Copy)]
pub struct Pal {
    pub dark: bool,
    pub bg: Color,
    pub surface: Color,
    pub surface2: Color,
    pub hover: Color,
    pub pressed: Color,
    pub border: Color,
    pub text: Color,
    pub text2: Color,
    pub text3: Color,
    pub accent: Color,
    pub link: Color,
    pub chip: Color,
    pub chip_active_bg: Color,
    pub chip_active_fg: Color,
    pub members: Color,
    pub success: Color,
    pub danger: Color,
    pub scale: f32,
}

impl Pal {
    pub fn from_settings(system_dark: bool) -> Self {
        let s = crate::store::settings_snapshot();
        let dark = match s.theme.as_str() {
            "light" => false,
            "system" => system_dark,
            _ => true,
        };
        let scale = s
            .ui_scale
            .clamp(crate::store::UI_SCALE_MIN, crate::store::UI_SCALE_MAX);
        Self::new(dark, s.accent, scale)
    }

    pub fn new(dark: bool, accent: u32, scale: f32) -> Self {
        if dark {
            Self {
                dark,
                bg: Color::srgb(0x0f0f0f),
                surface: Color::srgb(0x212121),
                surface2: Color::srgb(0x282828),
                hover: Color::srgb(0x3a3a3a),
                pressed: Color::srgb(0x4a4a4a),
                border: Color::srgb(0x303030),
                text: Color::srgb(0xf1f1f1),
                text2: Color::srgb(0xaaaaaa),
                text3: Color::srgb(0x717171),
                accent: Color::srgb(accent),
                link: Color::srgb(0x3ea6ff),
                chip: Color::srgb(0x272727),
                chip_active_bg: Color::srgb(0xf1f1f1),
                chip_active_fg: Color::srgb(0x0f0f0f),
                members: Color::srgb(0x2ba640),
                success: Color::srgb(0x2ba640),
                danger: Color::srgb(0xff4e45),
                scale,
            }
        } else {
            Self {
                dark,
                bg: Color::srgb(0xffffff),
                surface: Color::srgb(0xf2f2f2),
                surface2: Color::srgb(0xeaeaea),
                hover: Color::srgb(0xe5e5e5),
                pressed: Color::srgb(0xd4d4d4),
                border: Color::srgb(0xe0e0e0),
                text: Color::srgb(0x0f0f0f),
                text2: Color::srgb(0x606060),
                text3: Color::srgb(0x909090),
                accent: Color::srgb(accent),
                link: Color::srgb(0x065fd4),
                chip: Color::srgb(0xf2f2f2),
                chip_active_bg: Color::srgb(0x0f0f0f),
                chip_active_fg: Color::srgb(0xffffff),
                members: Color::srgb(0x2ba640),
                success: Color::srgb(0x2ba640),
                danger: Color::srgb(0xcc0000),
                scale,
            }
        }
    }

    pub fn font(&self, size: f32, weight: f32) -> TextStyle {
        TextStyle::new((size * self.scale).clamp(9.0, 42.0), weight)
    }

    pub fn body(&self) -> TextStyle {
        self.font(13.5, 400.0)
    }

    pub fn body_bold(&self) -> TextStyle {
        self.font(13.5, 600.0)
    }

    pub fn small(&self) -> TextStyle {
        self.font(12.0, 400.0)
    }

    pub fn caption(&self) -> TextStyle {
        self.font(11.0, 500.0)
    }

    pub fn heading(&self) -> TextStyle {
        self.font(19.0, 700.0)
    }

    pub fn h1(&self) -> TextStyle {
        self.font(20.0, 700.0)
    }

    pub fn h2(&self) -> TextStyle {
        self.font(16.0, 600.0)
    }

    pub fn title(&self) -> TextStyle {
        self.font(15.5, 600.0)
    }
}

pub fn icon(name: &str, size: f32, color: Color) -> El {
    if let Some(px) = image_cache::icon_pixels(name) {
        el().size(size, size)
            .pixels_fit(&px, SurfaceFit::Fit)
            .pixels_tint(color)
            .a11y_hidden()
    } else {
        text(name).font(TextStyle::new(size * 0.7, 500.0)).color(color)
    }
}

pub fn is_web_url(url: &str) -> bool {
    let u = url.trim().to_ascii_lowercase();
    (u.starts_with("https://") || u.starts_with("http://")) && !u.contains(char::is_whitespace)
}

pub fn open_web(url: &str) {
    if is_web_url(url) {
        let _ = open::that(url.trim());
    }
}

pub fn friendly_error(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("dns") || lower.contains("failed to lookup") || lower.contains("network is unreachable") {
        return t("Couldn't reach YouTube. Check your internet connection.").into();
    }
    if lower.contains("timed out") || lower.contains("timeout") {
        return t("The request timed out. Try again.").into();
    }
    raw.to_string()
}
