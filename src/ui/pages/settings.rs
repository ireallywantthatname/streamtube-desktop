use super::super::state::{AppState, Modal, SettingsSection};
use super::super::widgets::{accent_btn, pill_btn, toggle_switch};
use super::super::{Pal, icon};
use crate::api::{auth, services, streams, web};
use crate::downloads::{self, ToolFetch};
use crate::events::dispatch;
use crate::i18n::{AppLanguage, t, tf};
use crate::import;
use crate::lan_cast;
use crate::locale;
use crate::player::{aspect, mpv};
use crate::store;
use crate::updater;
use rune::{
    Color, Cursor, El, FileDialogOptions, ScrollSpec, TextEdit, Tx, col, el, row, text, text_input,
};
use std::sync::atomic::Ordering;

const ACCENTS: &[(u32, &str)] = &[
    (0xff0033, "Crimson"),
    (0x3ea6ff, "Sky"),
    (0x2ba640, "Emerald"),
    (0xa855f7, "Violet"),
    (0xf97316, "Amber"),
    (0xec4899, "Rose"),
    (0x14b8a6, "Teal"),
];

pub const CODEC_OPTIONS: &[(&str, &str)] = &[("av1", "AV1"), ("vp9", "VP9"), ("h264", "H.264")];

pub const STREAM_BACKEND_OPTIONS: &[(&str, &str)] = &[
    ("auto", "Auto"),
    ("tv", "TV"),
    ("visionos", "visionOS"),
    ("android_vr", "Android VR"),
    ("ytdlp", "yt-dlp"),
];

fn sync_setting_edits(s: &mut AppState) {
    let st = store::settings_snapshot();
    s.proxy_edit = TextEdit::new(&st.proxy);
    s.ytdlp_edit = TextEdit::new(&st.ytdlp_path);
    s.external_player_edit = TextEdit::new(&st.external_player);
    s.sb_server_edit = TextEdit::new(&st.sponsorblock_server);
    s.sb_id_edit = TextEdit::new(&st.sb_user_id);
    s.download_dir_edit = TextEdit::new(&st.download_dir);
    s.download_name_edit = TextEdit::new(&st.download_name);
}

fn apply_all_players(s: &mut AppState) {
    for p in s.all_players_mut() {
        p.apply_settings();
    }
}

pub fn view(s: &AppState, width: f32, height: f32, p: Pal) -> El {
    let sections = [
        (SettingsSection::General, "settings", t("General")),
        (SettingsSection::Appearance, "palette", t("Appearance")),
        (SettingsSection::Player, "play", t("Player")),
        (SettingsSection::SponsorBlock, "shield", t("SponsorBlock")),
        (SettingsSection::Filters, "filter", t("Content filters")),
        (SettingsSection::Account, "user", t("Account & Data")),
        (SettingsSection::Downloads, "download", t("Downloads")),
        (SettingsSection::Network, "globe", t("Network & Cast")),
        (SettingsSection::About, "info", t("About")),
    ];

    let mut nav = col()
        .size(210.0, height)
        .padding(14.0)
        .gap(4.0)
        .border_sides([0.0, 1.0, 0.0, 0.0], p.border);
    for (sec, ic, label) in sections {
        let active = s.settings_section == sec;
        nav = nav.child(
            row()
                .key(format!("set-nav-{sec:?}"))
                .w_full()
                .h(38.0)
                .px(12.0)
                .gap(10.0)
                .center_y()
                .radius(10.0)
                .fill(if active {
                    p.surface2
                } else {
                    Color::TRANSPARENT
                })
                .hover(p.hover)
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut AppState| {
                    s.settings_section = sec;
                })
                .child(icon(ic, 16.0, if active { p.accent } else { p.text2 }))
                .child(
                    text(label)
                        .font(if active { p.body_bold() } else { p.body() })
                        .color(p.text),
                ),
        );
    }

    let st = store::settings_snapshot();
    let body = match s.settings_section {
        SettingsSection::General => section_general(&st, p),
        SettingsSection::Appearance => section_appearance(&st, p),
        SettingsSection::Player => section_player(&st, p),
        SettingsSection::SponsorBlock => section_sponsorblock(s, &st, p),
        SettingsSection::Filters => section_filters(s, &st, p),
        SettingsSection::Account => section_account(s, p),
        SettingsSection::Downloads => section_downloads(s, &st, p),
        SettingsSection::Network => section_network(s, &st, p),
        SettingsSection::About => section_about(&st, p),
    };

    let pane_w = (width - 210.0).max(320.0);
    row().size(width, height).child(nav).child(
        body.key("settings-scroll")
            .size(pane_w, height)
            .padding(24.0)
            .gap(16.0)
            .scroll(ScrollSpec::default()),
    )
}

fn section_general(st: &store::Settings, p: Pal) -> El {
    let mut c = col()
        .gap(14.0)
        .child(text(t("General")).font(p.h1()).color(p.text));

    c = c.child(choice_row(
        "start-page",
        t("Start page"),
        &[
            ("home", t("Home")),
            ("subscriptions", t("Subscriptions")),
            ("history", t("History")),
            ("library", t("Library")),
        ],
        &st.start_page,
        p,
        |_, val| store::update_settings(|s| s.start_page = val.into()),
    ));

    let mut lang_chips = row().w_full().gap(6.0).flex_wrap();
    for (lang, label) in AppLanguage::OPTIONS {
        let active = st.app_language == *lang;
        let l = *lang;
        lang_chips = lang_chips.child(pill_btn(
            format!("lang-{l:?}"),
            *label,
            None,
            active,
            p,
            move |_, _| {
                store::update_settings(|s| s.app_language = l);
                crate::tray::refresh_menu();
            },
        ));
    }
    c = c.child(setting_block(
        &format!("{} ({})", t("Interface language"), st.app_language.code()),
        lang_chips,
        p,
    ));

    let mut reg_chips = row().w_full().gap(6.0).flex_wrap();
    for (code, name) in locale::REGIONS.iter().take(16) {
        let code_s = *code;
        reg_chips = reg_chips.child(pill_btn(
            format!("reg-{code_s}"),
            *name,
            None,
            st.region == code_s,
            p,
            move |s: &mut AppState, _| {
                store::update_settings(|st| st.region = code_s.into());
                s.after_account_change();
            },
        ));
    }
    c = c.child(setting_block(
        &format!("{}: {}", t("Content region"), locale::name(locale::REGIONS, &st.region)),
        reg_chips,
        p,
    ));

    let mut yt_lang_chips = row().w_full().gap(6.0).flex_wrap();
    for (code, name) in locale::LANGUAGES.iter().take(16) {
        let code_s = *code;
        yt_lang_chips = yt_lang_chips.child(pill_btn(
            format!("ytlang-{code_s}"),
            *name,
            None,
            st.language == code_s,
            p,
            move |s: &mut AppState, _| {
                store::update_settings(|st| st.language = code_s.into());
                s.after_account_change();
            },
        ));
    }
    c = c.child(setting_block(
        &format!(
            "{}: {}",
            t("YouTube language"),
            locale::name(locale::LANGUAGES, &st.language)
        ),
        yt_lang_chips,
        p,
    ));

    c = c
        .child(toggle_row(
            "gen-tray",
            t("Minimize to system tray on close"),
            st.minimize_to_tray,
            p,
            |_| {
                store::update_settings(|s| s.minimize_to_tray = !s.minimize_to_tray);
                crate::tray::sync_enabled();
            },
        ))
        .child(toggle_row(
            "gen-orig-titles",
            t("Keep original video titles"),
            st.original_video_titles,
            p,
            |_| {
                store::update_settings(|s| s.original_video_titles = !s.original_video_titles);
            },
        ))
        .child(toggle_row(
            "gen-tabs",
            t("Always show tab bar"),
            st.always_show_tab_bar,
            p,
            |_| {
                store::update_settings(|s| s.always_show_tab_bar = !s.always_show_tab_bar);
            },
        ))
        .child(toggle_row(
            "gen-indep-tabs",
            t("Independent playback per tab"),
            st.independent_tab_playback,
            p,
            |_| {
                store::update_settings(|s| s.independent_tab_playback = !s.independent_tab_playback);
            },
        ))
        .child(toggle_row(
            "gen-mini-leave",
            t("Keep playing in miniplayer when leaving Watch"),
            st.miniplayer_on_leave,
            p,
            |_| {
                store::update_settings(|s| s.miniplayer_on_leave = !s.miniplayer_on_leave);
            },
        ))
        .child(toggle_row(
            "gen-hover",
            t("Hover video preview on cards"),
            st.hover_preview,
            p,
            |_| {
                store::update_settings(|s| s.hover_preview = !s.hover_preview);
            },
        ))
        .child(toggle_row(
            "gen-hist",
            t("Record watch history"),
            st.history_enabled,
            p,
            |_| {
                store::update_settings(|s| s.history_enabled = !s.history_enabled);
            },
        ))
        .child(toggle_row(
            "gen-shist",
            t("Record search history"),
            st.search_history_enabled,
            p,
            |_| {
                store::update_settings(|s| s.search_history_enabled = !s.search_history_enabled);
            },
        ))
        .child(toggle_row(
            "gen-ryd",
            t("Return YouTube Dislike counts"),
            st.ryd,
            p,
            |_| {
                store::update_settings(|s| s.ryd = !s.ryd);
            },
        ))
        .child(toggle_row(
            "gen-dearrow-t",
            t("DeArrow titles"),
            st.dearrow_titles,
            p,
            |_| {
                store::update_settings(|s| s.dearrow_titles = !s.dearrow_titles);
            },
        ))
        .child(toggle_row(
            "gen-dearrow-th",
            t("DeArrow thumbnails"),
            st.dearrow_thumbnails,
            p,
            |_| {
                store::update_settings(|s| s.dearrow_thumbnails = !s.dearrow_thumbnails);
            },
        ))
        .child(toggle_row(
            "gen-updates",
            t("Check for updates at startup"),
            st.check_updates,
            p,
            |_| {
                store::update_settings(|s| s.check_updates = !s.check_updates);
            },
        ));

    c
}

fn section_appearance(st: &store::Settings, p: Pal) -> El {
    let mut c = col()
        .gap(14.0)
        .child(text(t("Appearance")).font(p.h1()).color(p.text));

    c = c.child(choice_row(
        "app-theme",
        t("Theme"),
        &[
            ("dark", t("Dark")),
            ("light", t("Light")),
            ("system", t("System")),
        ],
        &st.theme,
        p,
        |_, v| store::update_settings(|s| s.theme = v.into()),
    ));

    let mut swatches = row().gap(10.0).center_y();
    for (hex, name) in ACCENTS {
        let h = *hex;
        let active = st.accent == h;
        swatches = swatches.child(
            el().key(format!("accent-{h:x}"))
                .role("button")
                .label(*name)
                .size(28.0, 28.0)
                .radius(14.0)
                .fill(Color::srgb(h))
                .border(
                    if active { 2.5 } else { 1.0 },
                    if active { Color::WHITE } else { p.border },
                )
                .cursor(Cursor::Pointer)
                .on_press(move |_s: &mut AppState| {
                    store::update_settings(|s| s.accent = h);
                    super::super::app_icon::apply();
                }),
        );
    }
    c = c.child(setting_block(t("Accent color"), swatches, p));

    let scale_pct = (st.ui_scale * 100.0).round() as u32;
    let scale_ctrl = row()
        .gap(8.0)
        .center_y()
        .child(pill_btn("scale-down", "-", None, false, p, |_, _| {
            store::update_settings(|s| s.ui_scale = store::ui_scale_step(s.ui_scale, -1));
        }))
        .child(text(format!("{scale_pct}%")).font(p.body_bold()).color(p.text))
        .child(pill_btn("scale-up", "+", None, false, p, |_, _| {
            store::update_settings(|s| s.ui_scale = store::ui_scale_step(s.ui_scale, 1));
        }))
        .child(pill_btn("scale-reset", t("Reset"), None, false, p, |_, _| {
            store::update_settings(|s| s.ui_scale = store::UI_SCALE_DEFAULT);
        }));
    c = c.child(setting_block(t("Interface scale"), scale_ctrl, p));

    let mut cols_row = row().gap(6.0);
    for col_n in [0u32, 2, 3, 4, 5, 6] {
        let lbl = if col_n == 0 {
            t("Auto").to_string()
        } else {
            col_n.to_string()
        };
        cols_row = cols_row.child(pill_btn(
            format!("grid-col-{col_n}"),
            lbl,
            None,
            st.grid_columns == col_n,
            p,
            move |_, _| store::update_settings(|s| s.grid_columns = col_n),
        ));
    }
    c = c.child(setting_block(t("Grid columns"), cols_row, p));

    let mut rad_row = row().gap(6.0);
    for (r_val, lbl) in [(0.0f32, t("Sharp")), (6.0, t("Subtle")), (12.0, t("Rounded"))] {
        rad_row = rad_row.child(pill_btn(
            format!("thumb-rad-{}", r_val as u32),
            lbl,
            None,
            (st.thumb_radius - r_val).abs() < 1.0,
            p,
            move |_, _| store::update_settings(|s| s.thumb_radius = r_val),
        ));
    }
    c = c.child(setting_block(t("Thumbnail corners"), rad_row, p));

    let mut un_row = row().gap(6.0);
    for &(w_val, lbl) in store::UP_NEXT_THUMBNAIL_SIZES {
        un_row = un_row.child(pill_btn(
            format!("un-w-{w_val}"),
            t(lbl),
            None,
            st.up_next_thumbnail_width == w_val,
            p,
            move |_, _| store::update_settings(|s| s.up_next_thumbnail_width = w_val),
        ));
    }
    c = c.child(setting_block(t("Up Next thumbnail size"), un_row, p));

    c = c.child(toggle_row(
        "app-smooth",
        t("Smooth scrolling"),
        st.smooth_scrolling,
        p,
        |_| {
            store::update_settings(|s| s.smooth_scrolling = !s.smooth_scrolling);
        },
    ));

    c
}

fn section_player(st: &store::Settings, p: Pal) -> El {
    let mut c = col()
        .gap(14.0)
        .child(text(t("Player")).font(p.h1()).color(p.text));

    let mut q_row = row().w_full().gap(6.0).flex_wrap();
    for q in [2160u32, 1440, 1080, 720, 480, 360] {
        q_row = q_row.child(pill_btn(
            format!("def-q-{q}"),
            format!("{q}p"),
            None,
            st.default_quality == q,
            p,
            move |_, _| store::update_settings(|s| s.default_quality = q),
        ));
    }
    c = c.child(setting_block(t("Default quality"), q_row, p));

    let mut seek_row = row().w_full().gap(6.0).flex_wrap();
    for step in [5u32, 10, 15, 30] {
        seek_row = seek_row.child(pill_btn(
            format!("seek-step-{step}"),
            format!("{step}s"),
            None,
            (st.seek_step - step as f64).abs() < 0.5,
            p,
            move |_, _| store::update_settings(|s| s.seek_step = step as f64),
        ));
    }
    c = c.child(setting_block(t("Arrow key seek step"), seek_row, p));

    c = c
        .child(choice_row(
            "pl-codec",
            t("Preferred codec"),
            CODEC_OPTIONS,
            &st.codec_pref,
            p,
            |_, v| store::update_settings(|s| s.codec_pref = v.into()),
        ))
        .child(choice_row(
            "pl-eq",
            t("Audio equalizer"),
            &[
                ("flat", t("Flat")),
                ("bass", t("Bass")),
                ("voice", t("Voice")),
                ("treble", t("Treble")),
                ("warm", t("Warm")),
            ],
            &st.eq_preset,
            p,
            |s, v| {
                store::update_settings(|st| st.eq_preset = v.into());
                apply_all_players(s);
            },
        ));

    let mut asp_row = row().w_full().gap(6.0).flex_wrap();
    for (id, label) in aspect::MODES {
        let id_s = *id;
        asp_row = asp_row.child(pill_btn(
            format!("pl-asp-{id_s}"),
            *label,
            None,
            st.aspect_mode == id_s,
            p,
            move |s: &mut AppState, _| {
                store::update_settings(|st| st.aspect_mode = id_s.into());
                apply_all_players(s);
            },
        ));
    }
    c = c.child(setting_block(t("Aspect & zoom"), asp_row, p));

    let mut cap_lang = row().w_full().gap(6.0).flex_wrap();
    for (code, name) in locale::CAPTION_LANGUAGES.iter().take(14) {
        let cs = *code;
        cap_lang = cap_lang.child(pill_btn(
            format!("capl-{cs}"),
            *name,
            None,
            st.captions_lang == cs,
            p,
            move |_, _| store::update_settings(|st| st.captions_lang = cs.into()),
        ));
    }
    c = c.child(setting_block(t("Preferred caption language"), cap_lang, p));

    c = c
        .child(toggle_row(
            "pl-hwdec",
            t("Hardware video decoding (VA-API / Vulkan)"),
            st.hwdec,
            p,
            |s| {
                store::update_settings(|st| st.hwdec = !st.hwdec);
                apply_all_players(s);
            },
        ))
        .child(toggle_row(
            "pl-ambient",
            t("GPU ambient glow"),
            st.ambient_mode,
            p,
            |s| {
                store::update_settings(|st| st.ambient_mode = !st.ambient_mode);
                apply_all_players(s);
            },
        ))
        .child(toggle_row(
            "pl-norm",
            t("Normalize audio loudness"),
            st.normalize_volume,
            p,
            |s| {
                store::update_settings(|st| st.normalize_volume = !st.normalize_volume);
                apply_all_players(s);
            },
        ))
        .child(toggle_row(
            "pl-auto",
            t("Autoplay next video"),
            st.autoplay_next,
            p,
            |_| {
                store::update_settings(|st| st.autoplay_next = !st.autoplay_next);
            },
        ))
        .child(toggle_row(
            "pl-shorts-auto",
            t("Auto-advance Shorts"),
            st.shorts_autoadvance,
            p,
            |_| {
                store::update_settings(|st| st.shorts_autoadvance = !st.shorts_autoadvance);
            },
        ))
        .child(toggle_row(
            "pl-shorts-player",
            t("Open Shorts in regular player"),
            st.shorts_in_player,
            p,
            |_| {
                store::update_settings(|st| st.shorts_in_player = !st.shorts_in_player);
            },
        ))
        .child(toggle_row(
            "pl-exit-fs",
            t("Exit fullscreen when video ends"),
            st.exit_fullscreen_at_end,
            p,
            |_| {
                store::update_settings(|st| {
                    st.exit_fullscreen_at_end = !st.exit_fullscreen_at_end;
                });
            },
        ))
        .child(toggle_row(
            "pl-theater-full",
            t("Full-height theater mode"),
            st.theater_full_height,
            p,
            |_| {
                store::update_settings(|st| st.theater_full_height = !st.theater_full_height);
            },
        ))
        .child(toggle_row(
            "pl-resume",
            t("Resume playback where you left off"),
            st.resume_playback,
            p,
            |_| {
                store::update_settings(|st| st.resume_playback = !st.resume_playback);
            },
        ))
        .child(toggle_row(
            "pl-pip-top",
            t("Picture-in-Picture always on top"),
            st.pip_always_on_top,
            p,
            |_| {
                store::update_settings(|st| st.pip_always_on_top = !st.pip_always_on_top);
            },
        ))
        .child(toggle_row(
            "pl-ann",
            t("Show archived annotations"),
            st.annotations,
            p,
            |_| {
                store::update_settings(|st| st.annotations = !st.annotations);
            },
        ))
        .child(toggle_row(
            "pl-orig-aud",
            t("Prefer original audio track"),
            st.original_audio,
            p,
            |_| {
                store::update_settings(|st| st.original_audio = !st.original_audio);
            },
        ))
        .child(toggle_row(
            "pl-cap-bg",
            t("Caption background box"),
            st.caption_background,
            p,
            |s| {
                store::update_settings(|st| st.caption_background = !st.caption_background);
                apply_all_players(s);
            },
        ))
        .child(choice_row(
            "pl-cap-font",
            t("Caption font"),
            &[
                ("sans", "Sans"),
                ("serif", "Serif"),
                ("mono", "Mono"),
                ("casual", "Casual"),
            ],
            &st.caption_font,
            p,
            |s, v| {
                store::update_settings(|st| st.caption_font = v.into());
                apply_all_players(s);
            },
        ));

    c = c.child(
        el().w_full()
            .padding(16.0)
            .radius(12.0)
            .fill(Color::srgb(0x111111))
            .center()
            .child(
                el().px(12.0)
                    .py(6.0)
                    .radius(6.0)
                    .fill(if st.caption_background {
                        Color::srgb(st.caption_bg_color)
                            .alpha(st.caption_bg_opacity as f32 / 100.0)
                    } else {
                        Color::TRANSPARENT
                    })
                    .child(
                        text(t("Caption preview text"))
                            .font(p.font(st.caption_size.clamp(12, 34) as f32, 600.0))
                            .color(Color::srgb(st.caption_color)),
                    ),
            ),
    );

    c
}

fn section_sponsorblock(s: &AppState, st: &store::Settings, p: Pal) -> El {
    let mut c = col()
        .gap(14.0)
        .child(text("SponsorBlock").font(p.h1()).color(p.text))
        .child(toggle_row(
            "sb-on",
            t("Enable SponsorBlock"),
            st.sponsorblock,
            p,
            |s| {
                store::update_settings(|st| st.sponsorblock = !st.sponsorblock);
                apply_all_players(s);
            },
        ))
        .child(toggle_row(
            "sb-notify",
            t("Show toast when skipping segments"),
            st.sb_notify,
            p,
            |_| {
                store::update_settings(|st| st.sb_notify = !st.sb_notify);
            },
        ));

    for (cat, name, hex) in services::SB_CATEGORIES {
        let cur = st.sb_actions.get(*cat).map(String::as_str).unwrap_or("off");
        let cat_s = cat.to_string();
        let mut opts = row().gap(6.0);
        let choices: &[(&str, &str)] = if *cat == "poi_highlight" {
            &[("show", t("Show")), ("off", t("Off"))]
        } else {
            &[
                ("skip", t("Skip")),
                ("ask", t("Ask")),
                ("show", t("Show")),
                ("off", t("Off")),
            ]
        };
        for &(act, lbl) in choices {
            let cs = cat_s.clone();
            opts = opts.child(pill_btn(
                format!("sb-{cat}-{act}"),
                lbl,
                None,
                cur == act,
                p,
                move |_, _| {
                    let cs = cs.clone();
                    store::update_settings(|s| {
                        s.sb_actions.insert(cs, act.into());
                    });
                },
            ));
        }
        c = c.child(
            row()
                .w_full()
                .padding(10.0)
                .gap(10.0)
                .center_y()
                .radius(10.0)
                .fill(p.surface)
                .child(el().size(10.0, 10.0).radius(5.0).fill(Color::srgb(*hex)))
                .child(text(*name).font(p.body()).color(p.text).grow(1.0))
                .child(opts),
        );
    }

    c = c.child(
        row()
            .w_full()
            .gap(8.0)
            .center_y()
            .child(
                text_input(&s.sb_server_edit, p.body())
                    .key("sb-server")
                    .label(t("SponsorBlock server"))
                    .grow(1.0)
                    .h(36.0)
                    .px(12.0)
                    .radius(8.0)
                    .fill(p.surface)
                    .border(1.0, p.border)
                    .color(p.text)
                    .single_line()
                    .placeholder("https://sponsor.ajay.app", p.text3)
                    .on_edit(|s: &mut AppState| &mut s.sb_server_edit)
                    .on_submit(|s: &mut AppState, _| {
                        let v = s.sb_server_edit.text.trim().to_string();
                        store::update_settings(|st| st.sponsorblock_server = v);
                        s.push_toast(t("SponsorBlock server saved"));
                    }),
            )
            .child(pill_btn(
                "sb-server-save",
                t("Save"),
                None,
                false,
                p,
                |s: &mut AppState, _| {
                    let v = s.sb_server_edit.text.trim().to_string();
                    store::update_settings(|st| st.sponsorblock_server = v);
                    s.push_toast(t("SponsorBlock server saved"));
                },
            )),
    );

    c = c.child(
        row()
            .w_full()
            .gap(8.0)
            .center_y()
            .child(
                text_input(&s.sb_id_edit, p.body())
                    .key("sb-user-id")
                    .label(t("SponsorBlock private user ID"))
                    .grow(1.0)
                    .h(36.0)
                    .px(12.0)
                    .radius(8.0)
                    .fill(p.surface)
                    .border(1.0, p.border)
                    .color(p.text)
                    .single_line()
                    .placeholder(t("Private user ID (for voting)"), p.text3)
                    .on_edit(|s: &mut AppState| &mut s.sb_id_edit)
                    .on_submit(|s: &mut AppState, _| {
                        let v = s.sb_id_edit.text.trim().to_string();
                        store::update_settings(|st| st.sb_user_id = v);
                        s.push_toast(t("SponsorBlock user ID saved"));
                    }),
            )
            .child(pill_btn(
                "sb-id-gen",
                t("Generate"),
                None,
                false,
                p,
                |s: &mut AppState, _| {
                    let id = services::new_sb_user_id();
                    s.sb_id_edit = TextEdit::new(&id);
                    store::update_settings(|st| st.sb_user_id = id);
                    s.push_toast(t("Generated new SponsorBlock ID"));
                },
            ))
            .child(pill_btn(
                "sb-id-stats",
                t("Stats"),
                None,
                false,
                p,
                |s: &mut AppState, _| {
                    let st = store::settings_snapshot();
                    let server = st.sponsorblock_server.clone();
                    let uid = st.sb_user_id.clone();
                    if uid.is_empty() {
                        s.push_toast(t("Set or generate a SponsorBlock user ID first"));
                        return;
                    }
                    std::thread::spawn(move || {
                        let res = services::sponsor_user_info(&server, &uid);
                        dispatch(move |state, _| match res {
                            Ok(info) => {
                                let saved = services::format_saved_minutes(info.minutes_saved);
                                state.push_toast(format!(
                                    "{} segments · {} saved",
                                    info.segments, saved
                                ));
                                state.sb_user_info = Some(info);
                            }
                            Err(e) => state.push_toast(e.to_string()),
                        });
                    });
                },
            )),
    );

    if let Some(info) = &s.sb_user_info {
        let name = if info.user_name.is_empty() {
            t("Anonymous contributor").to_string()
        } else if info.vip {
            format!("{} (VIP)", info.user_name)
        } else {
            info.user_name.clone()
        };
        let saved = services::format_saved_minutes(info.minutes_saved);
        c = c.child(
            col()
                .w_full()
                .padding(12.0)
                .gap(4.0)
                .radius(10.0)
                .fill(p.surface)
                .child(text(name).font(p.body_bold()).color(p.text))
                .child(
                    text(format!(
                        "{} segments · {} views · {} saved · rep {:.1} · {} warnings",
                        info.segments, info.views, saved, info.reputation, info.warnings
                    ))
                    .font(p.small())
                    .color(p.text2)
                    .wrap(),
                ),
        );
    }

    c
}

fn section_filters(s: &AppState, st: &store::Settings, p: Pal) -> El {
    let mut c = col()
        .gap(12.0)
        .child(text(t("Content filters")).font(p.h1()).color(p.text))
        .child(toggle_row("f-shorts", t("Hide Shorts"), st.hide_shorts, p, |_| {
            store::update_settings(|s| s.hide_shorts = !s.hide_shorts);
        }))
        .child(toggle_row("f-explore", t("Hide Explore"), st.hide_explore, p, |_| {
            store::update_settings(|s| s.hide_explore = !s.hide_explore);
        }))
        .child(toggle_row("f-live", t("Hide livestreams"), st.hide_live, p, |_| {
            store::update_settings(|s| s.hide_live = !s.hide_live);
        }))
        .child(toggle_row(
            "f-upcoming",
            t("Hide upcoming premieres"),
            st.hide_upcoming,
            p,
            |_| {
                store::update_settings(|s| s.hide_upcoming = !s.hide_upcoming);
            },
        ))
        .child(toggle_row(
            "f-members",
            t("Hide members-only videos"),
            st.hide_members_only,
            p,
            |_| {
                store::update_settings(|s| s.hide_members_only = !s.hide_members_only);
            },
        ))
        .child(toggle_row(
            "f-watched",
            t("Hide watched videos in feed"),
            st.hide_watched_in_feed,
            p,
            |_| {
                store::update_settings(|s| s.hide_watched_in_feed = !s.hide_watched_in_feed);
            },
        ))
        .child(toggle_row("f-comments", t("Hide comments"), st.hide_comments, p, |_| {
            store::update_settings(|s| s.hide_comments = !s.hide_comments);
        }))
        .child(toggle_row(
            "f-related",
            t("Hide related videos"),
            st.hide_related,
            p,
            |_| {
                store::update_settings(|s| s.hide_related = !s.hide_related);
            },
        ))
        .child(toggle_row(
            "f-desc",
            t("Hide descriptions"),
            st.hide_description,
            p,
            |_| {
                store::update_settings(|s| s.hide_description = !s.hide_description);
            },
        ))
        .child(toggle_row(
            "f-chapters",
            t("Hide chapters"),
            st.hide_chapters,
            p,
            |_| {
                store::update_settings(|s| s.hide_chapters = !s.hide_chapters);
            },
        ))
        .child(toggle_row("f-views", t("Hide view counts"), st.hide_view_counts, p, |_| {
            store::update_settings(|s| s.hide_view_counts = !s.hide_view_counts);
        }))
        .child(toggle_row(
            "f-subs",
            t("Hide subscriber counts"),
            st.hide_subscriber_counts,
            p,
            |_| {
                store::update_settings(|s| s.hide_subscriber_counts = !s.hide_subscriber_counts);
            },
        ))
        .child(toggle_row(
            "f-avatars",
            t("Hide channel avatars"),
            st.hide_channel_avatars,
            p,
            |_| {
                store::update_settings(|s| s.hide_channel_avatars = !s.hide_channel_avatars);
            },
        ));

    c = c
        .child(text(t("Blocked keywords")).font(p.h2()).color(p.text))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(
                    text_input(&s.block_keyword_edit, p.body())
                        .key("block-kw-in")
                        .label(t("Blocked keyword"))
                        .grow(1.0)
                        .h(36.0)
                        .px(12.0)
                        .radius(8.0)
                        .fill(p.surface)
                        .border(1.0, p.border)
                        .color(p.text)
                        .single_line()
                        .placeholder(t("Keyword to hide from feeds"), p.text3)
                        .on_edit(|s: &mut AppState| &mut s.block_keyword_edit)
                        .on_submit(|s: &mut AppState, _| add_blocked_keyword(s)),
                )
                .child(accent_btn("block-kw-add", t("Add"), p, |s: &mut AppState, _| {
                    add_blocked_keyword(s);
                })),
        );

    if !st.blocked_keywords.is_empty() {
        let mut kw_row = row().w_full().gap(6.0).flex_wrap();
        for (i, kw) in st.blocked_keywords.iter().enumerate() {
            let k = kw.clone();
            kw_row = kw_row.child(pill_btn(
                format!("rm-kw-{i}"),
                format!("{kw} ×"),
                None,
                false,
                p,
                move |_, _| {
                    let k = k.clone();
                    store::update_settings(|st| st.blocked_keywords.retain(|x| x != &k));
                },
            ));
        }
        c = c.child(kw_row);
    }

    c = c
        .child(text(t("Blocked channels")).font(p.h2()).color(p.text))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(
                    text_input(&s.block_channel_edit, p.body())
                        .key("block-ch-in")
                        .label(t("Block channel ID or name"))
                        .grow(1.0)
                        .h(36.0)
                        .px(12.0)
                        .radius(8.0)
                        .fill(p.surface)
                        .border(1.0, p.border)
                        .color(p.text)
                        .single_line()
                        .placeholder(t("Channel ID or name"), p.text3)
                        .on_edit(|s: &mut AppState| &mut s.block_channel_edit)
                        .on_submit(|s: &mut AppState, _| add_blocked_channel(s)),
                )
                .child(accent_btn("block-ch-add", t("Add"), p, |s: &mut AppState, _| {
                    add_blocked_channel(s);
                }))
                .child(pill_btn(
                    "block-ch-ft",
                    t("Import FreeTube"),
                    Some("upload"),
                    false,
                    p,
                    |_, tx: &mut Tx| {
                        let opts = FileDialogOptions {
                            title: t("Import FreeTube settings").into(),
                            ..Default::default()
                        };
                        tx.open_file(opts, |_s: &mut AppState, res, _| {
                            if let Ok(Some(path)) = res {
                                std::thread::spawn(move || {
                                    let res = import::import_freetube_blocked_channels(&path);
                                    dispatch(move |state, _| match res {
                                        Ok(n) => {
                                            state.push_toast(tf!("Imported {0} blocked channels", n));
                                        }
                                        Err(e) => state.push_toast(e.to_string()),
                                    });
                                });
                            }
                        });
                    },
                )),
        );

    if !st.blocked_channels.is_empty() {
        let mut ch_row = row().w_full().gap(6.0).flex_wrap();
        for (i, (cid, name)) in st.blocked_channels.iter().enumerate() {
            let id = cid.clone();
            ch_row = ch_row.child(pill_btn(
                format!("rm-ch-{i}"),
                format!("{name} ×"),
                None,
                false,
                p,
                move |_, _| {
                    let id = id.clone();
                    store::update_settings(|st| st.blocked_channels.retain(|(c, _)| c != &id));
                },
            ));
        }
        c = c.child(ch_row);
    }

    c
}

fn add_blocked_keyword(s: &mut AppState) {
    let kw = s.block_keyword_edit.text.trim().to_string();
    if !kw.is_empty() {
        store::update_settings(|st| {
            if !st.blocked_keywords.iter().any(|k| k.eq_ignore_ascii_case(&kw)) {
                st.blocked_keywords.push(kw);
            }
        });
        s.block_keyword_edit = TextEdit::new("");
    }
}

fn add_blocked_channel(s: &mut AppState) {
    let ch = s.block_channel_edit.text.trim().to_string();
    if !ch.is_empty() {
        store::update_settings(|st| {
            if !st
                .blocked_channels
                .iter()
                .any(|(id, n)| id.eq_ignore_ascii_case(&ch) || n.eq_ignore_ascii_case(&ch))
            {
                st.blocked_channels.push((ch.clone(), ch));
            }
        });
        s.block_channel_edit = TextEdit::new("");
    }
}

fn section_account(s: &AppState, p: Pal) -> El {
    let mut c = col()
        .gap(16.0)
        .child(text(t("Account & Data")).font(p.h1()).color(p.text));

    let acc = auth::account();
    let other_accounts = auth::other_accounts();
    let web_connected = web::connected();
    let web_name = web::account_name();

    let mut auth_box = col()
        .w_full()
        .padding(16.0)
        .gap(10.0)
        .radius(12.0)
        .fill(p.surface);
    if let Some(a) = acc {
        let mut actions_row = row()
            .gap(8.0)
            .flex_wrap()
            .child(pill_btn(
                "acc-sync",
                t("Sync subscriptions"),
                Some("refresh-cw"),
                false,
                p,
                |s: &mut AppState, _| {
                    s.push_toast(t("Syncing subscriptions…"));
                    std::thread::spawn(|| {
                        let res = auth::sync_subscriptions();
                        dispatch(move |state, _| {
                            state.refresh_store_caches();
                            match res {
                                Ok((added, total)) => state
                                    .push_toast(tf!("Synced {0} new ({1} total)", added, total)),
                                Err(e) => state.push_toast(e.to_string()),
                            }
                        });
                    });
                },
            ))
            .child(pill_btn(
                "acc-add",
                t("Add account"),
                Some("user-plus"),
                false,
                p,
                |s: &mut AppState, _| s.start_device_sign_in(),
            ))
            .child(pill_btn(
                "acc-signout",
                t("Sign out"),
                Some("log-out"),
                false,
                p,
                |s: &mut AppState, _| {
                    auth::sign_out();
                    s.after_account_change();
                    s.push_toast(t("Signed out"));
                },
            ));
        for (i, other) in other_accounts.into_iter().enumerate() {
            let name = other.name.clone();
            actions_row = actions_row.child(pill_btn(
                format!("acc-sw-{i}"),
                tf!("Switch to {0}", name),
                Some("circle-user"),
                false,
                p,
                move |s: &mut AppState, _| {
                    if let Some(acc) = auth::switch_to(i) {
                        s.after_account_change();
                        s.push_toast(tf!("Switched to {0}", acc.name));
                    }
                },
            ));
        }
        auth_box = auth_box
            .child(text(tf!("Signed in as {0}", a.name)).font(p.body_bold()).color(p.text))
            .child(actions_row);
    } else {
        auth_box = auth_box
            .child(
                text(t(
                    "Sign in with Google TV device code for subscriptions, playlists, and likes.",
                ))
                .font(p.body())
                .color(p.text2)
                .wrap(),
            )
            .child(accent_btn(
                "acc-signin",
                t("Sign in with Google"),
                p,
                |s: &mut AppState, _| {
                    s.start_device_sign_in();
                },
            ));
    }
    c = c.child(auth_box);

    let mut web_box = col()
        .w_full()
        .padding(16.0)
        .gap(10.0)
        .radius(12.0)
        .fill(p.surface);
    if web_connected {
        web_box = web_box
            .child(
                text(tf!(
                    "Browser session connected ({0})",
                    web_name.as_deref().unwrap_or("YouTube")
                ))
                .font(p.body_bold())
                .color(p.text),
            )
            .child(pill_btn(
                "web-disc",
                t("Disconnect browser session"),
                None,
                false,
                p,
                |s: &mut AppState, _| {
                    web::disconnect();
                    s.after_account_change();
                    s.push_toast(t("Browser session disconnected"));
                },
            ));
    } else {
        let mut brow = row().gap(8.0).flex_wrap();
        if web::browser_name().is_some() {
            let busy = s.browser_signin_busy;
            if busy {
                brow = brow
                    .child(accent_btn(
                        "web-confirm",
                        t("I signed in"),
                        p,
                        |s: &mut AppState, _| {
                            s.browser_signin_confirm.store(true, Ordering::SeqCst);
                        },
                    ))
                    .child(pill_btn(
                        "web-cancel",
                        t("Cancel"),
                        Some("x"),
                        false,
                        p,
                        |s: &mut AppState, _| {
                            s.browser_signin_cancel.store(true, Ordering::SeqCst);
                            s.browser_signin_busy = false;
                        },
                    ));
            } else {
                brow = brow.child(pill_btn(
                    "web-signin",
                    t("Sign in via browser"),
                    Some("globe"),
                    false,
                    p,
                    |s: &mut AppState, _| {
                        if s.browser_signin_busy {
                            return;
                        }
                        s.browser_signin_busy = true;
                        s.browser_signin_cancel.store(false, Ordering::SeqCst);
                        s.browser_signin_ready.store(false, Ordering::SeqCst);
                        s.browser_signin_confirm.store(false, Ordering::SeqCst);
                        let c1 = s.browser_signin_cancel.clone();
                        let c2 = s.browser_signin_ready.clone();
                        let c3 = s.browser_signin_confirm.clone();
                        std::thread::spawn(move || {
                            let res = web::browser_sign_in(c1, c2, c3);
                            dispatch(move |state, _| {
                                state.browser_signin_busy = false;
                                match res {
                                    Ok(name) => {
                                        state.after_account_change();
                                        state.push_toast(tf!("Connected as {0}", name));
                                    }
                                    Err(e) => state.push_toast(e.to_string()),
                                }
                            });
                        });
                    },
                ));
            }
        }
        brow = brow.child(pill_btn(
            "web-cookies",
            t("Import cookies.txt"),
            None,
            false,
            p,
            |_, tx: &mut Tx| {
                let opts = FileDialogOptions {
                    title: t("Import cookies.txt").into(),
                    ..Default::default()
                }
                .filter("Cookies", &["txt"]);
                tx.open_file(opts, |_s: &mut AppState, res, _| {
                    if let Ok(Some(path)) = res {
                        std::thread::spawn(move || {
                            let res = web::import_cookies_txt(&path);
                            dispatch(move |state, _| match res {
                                Ok(name) => {
                                    state.after_account_change();
                                    state.push_toast(tf!("Imported cookies ({0})", name));
                                }
                                Err(e) => state.push_toast(e.to_string()),
                            });
                        });
                    }
                });
            },
        ));
        web_box = web_box
            .child(
                text(t(
                    "Optional browser session unlocks personalized Home feed and posting comments.",
                ))
                .font(p.body())
                .color(p.text2)
                .wrap(),
            )
            .child(brow);
    }
    c = c.child(web_box);

    let data_box = col()
        .w_full()
        .padding(16.0)
        .gap(10.0)
        .radius(12.0)
        .fill(p.surface)
        .child(text(t("Import & Export")).font(p.body_bold()).color(p.text))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .flex_wrap()
                .child(pill_btn(
                    "data-import",
                    t("Import Takeout / NewPipe / FreeTube / OPML"),
                    Some("upload"),
                    false,
                    p,
                    |_, tx: &mut Tx| {
                        let opts = FileDialogOptions {
                            title: t("Import data").into(),
                            ..Default::default()
                        };
                        tx.open_file(opts, |_s: &mut AppState, res, _| {
                            if let Ok(Some(path)) = res {
                                std::thread::spawn(move || {
                                    let res = import::import_file(&path);
                                    dispatch(move |state, _| match res {
                                        Ok(rep) => {
                                            sync_setting_edits(state);
                                            state.refresh_store_caches();
                                            state.push_toast(rep.to_string());
                                        }
                                        Err(e) => state.push_toast(e.to_string()),
                                    });
                                });
                            }
                        });
                    },
                ))
                .child(pill_btn(
                    "data-export",
                    t("Export backup JSON"),
                    Some("download"),
                    false,
                    p,
                    |_, tx: &mut Tx| {
                        let opts = FileDialogOptions {
                            title: t("Export backup").into(),
                            file_name: Some("streamtube-backup.json".into()),
                            ..Default::default()
                        };
                        tx.save_file(opts, |_s: &mut AppState, res, _| {
                            if let Ok(Some(path)) = res {
                                std::thread::spawn(move || {
                                    let res = import::export_backup(&path);
                                    dispatch(move |state, _| match res {
                                        Ok(()) => state.push_toast(t("Backup saved")),
                                        Err(e) => state.push_toast(e.to_string()),
                                    });
                                });
                            }
                        });
                    },
                ))
                .child(pill_btn(
                    "data-export-subs",
                    t("Export subscriptions CSV"),
                    Some("download"),
                    false,
                    p,
                    |_, tx: &mut Tx| {
                        let opts = FileDialogOptions {
                            title: t("Export subscriptions").into(),
                            file_name: Some("subscriptions.csv".into()),
                            ..Default::default()
                        };
                        tx.save_file(opts, |_s: &mut AppState, res, _| {
                            if let Ok(Some(path)) = res {
                                std::thread::spawn(move || {
                                    let res = import::export_subscriptions(&path);
                                    dispatch(move |state, _| match res {
                                        Ok(()) => state.push_toast(t("Subscriptions exported")),
                                        Err(e) => state.push_toast(e.to_string()),
                                    });
                                });
                            }
                        });
                    },
                )),
        );
    c = c.child(data_box);

    c
}

fn section_downloads(s: &AppState, st: &store::Settings, p: Pal) -> El {
    let mut c = col()
        .gap(14.0)
        .child(text(t("Downloads")).font(p.h1()).color(p.text));

    c = c.child(
        row()
            .w_full()
            .gap(8.0)
            .center_y()
            .child(
                text_input(&s.download_dir_edit, p.body())
                    .key("dl-dir-in")
                    .label(t("Download folder"))
                    .grow(1.0)
                    .h(36.0)
                    .px(12.0)
                    .radius(8.0)
                    .fill(p.surface)
                    .border(1.0, p.border)
                    .color(p.text)
                    .single_line()
                    .placeholder(t("Download folder"), p.text3)
                    .on_edit(|s: &mut AppState| &mut s.download_dir_edit)
                    .on_submit(|s: &mut AppState, _| {
                        let d = s.download_dir_edit.text.trim().to_string();
                        store::update_settings(|st| {
                            st.download_dir = d;
                            st.download_dir_chosen = true;
                        });
                        s.push_toast(t("Download folder saved"));
                    }),
            )
            .child(pill_btn(
                "dl-dir-pick",
                t("Browse"),
                Some("folder"),
                false,
                p,
                |_, tx: &mut Tx| {
                    let opts = FileDialogOptions {
                        title: t("Choose download folder").into(),
                        ..Default::default()
                    };
                    tx.open_folder(opts, |state: &mut AppState, res, _| {
                        if let Ok(Some(dir)) = res {
                            let d = dir.to_string_lossy().into_owned();
                            store::update_settings(|st| {
                                st.download_dir = d.clone();
                                st.download_dir_chosen = true;
                            });
                            state.download_dir_edit = TextEdit::new(&d);
                        }
                    });
                },
            ))
            .child(pill_btn(
                "dl-dir-save",
                t("Save"),
                None,
                false,
                p,
                |s: &mut AppState, _| {
                    let d = s.download_dir_edit.text.trim().to_string();
                    store::update_settings(|st| {
                        st.download_dir = d;
                        st.download_dir_chosen = true;
                    });
                    s.push_toast(t("Download folder saved"));
                },
            )),
    );

    let mut fmt_row = row().w_full().gap(6.0).flex_wrap();
    for (id, label, _) in downloads::FORMATS {
        let fid = id.to_string();
        fmt_row = fmt_row.child(pill_btn(
            format!("dl-fmt-{id}"),
            *label,
            None,
            st.download_format == *id,
            p,
            move |_, _| {
                let fid = fid.clone();
                store::update_settings(|s| s.download_format = fid);
            },
        ));
    }
    c = c.child(setting_block(t("Default download format"), fmt_row, p));

    c = c.child(
        row()
            .w_full()
            .gap(8.0)
            .center_y()
            .child(
                text_input(&s.download_name_edit, p.body())
                    .key("dl-name-in")
                    .label(t("Filename template"))
                    .grow(1.0)
                    .h(36.0)
                    .px(12.0)
                    .radius(8.0)
                    .fill(p.surface)
                    .border(1.0, p.border)
                    .color(p.text)
                    .single_line()
                    .placeholder("{title} [{id}]", p.text3)
                    .on_edit(|s: &mut AppState| &mut s.download_name_edit)
                    .on_submit(|s: &mut AppState, _| {
                        let v = s.download_name_edit.text.trim().to_string();
                        store::update_settings(|st| st.download_name = v);
                        s.push_toast(t("Filename template saved"));
                    }),
            )
            .child(pill_btn(
                "dl-name-save",
                t("Save template"),
                None,
                false,
                p,
                |s: &mut AppState, _| {
                    let v = s.download_name_edit.text.trim().to_string();
                    store::update_settings(|st| st.download_name = v);
                    s.push_toast(t("Filename template saved"));
                },
            )),
    );

    c = c
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    text_input(&s.ytdlp_edit, p.body())
                        .key("dl-ytdlp-path")
                        .label(t("Custom yt-dlp path"))
                        .grow(1.0)
                        .h(36.0)
                        .px(12.0)
                        .radius(8.0)
                        .fill(p.surface)
                        .border(1.0, p.border)
                        .color(p.text)
                        .single_line()
                        .placeholder(t("Custom yt-dlp binary path (optional)"), p.text3)
                        .on_edit(|s: &mut AppState| &mut s.ytdlp_edit)
                        .on_submit(|s: &mut AppState, _| {
                            let v = s.ytdlp_edit.text.trim().to_string();
                            store::update_settings(|st| st.ytdlp_path = v);
                            streams::reset_ytdlp_cache();
                            s.cached_tools_gen = u64::MAX;
                            s.refresh_tool_caches();
                            s.push_toast(t("yt-dlp path saved"));
                        }),
                )
                .child(pill_btn(
                    "dl-ytdlp-save",
                    t("Save"),
                    None,
                    false,
                    p,
                    |s: &mut AppState, _| {
                        let v = s.ytdlp_edit.text.trim().to_string();
                        store::update_settings(|st| st.ytdlp_path = v);
                        streams::reset_ytdlp_cache();
                        s.cached_tools_gen = u64::MAX;
                        s.refresh_tool_caches();
                        s.push_toast(t("yt-dlp path saved"));
                    },
                )),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    text_input(&s.external_player_edit, p.body())
                        .key("dl-ext-player")
                        .label(t("External player command"))
                        .grow(1.0)
                        .h(36.0)
                        .px(12.0)
                        .radius(8.0)
                        .fill(p.surface)
                        .border(1.0, p.border)
                        .color(p.text)
                        .single_line()
                        .placeholder(t("External player command (e.g. mpv, vlc)"), p.text3)
                        .on_edit(|s: &mut AppState| &mut s.external_player_edit)
                        .on_submit(|s: &mut AppState, _| {
                            let v = s.external_player_edit.text.trim().to_string();
                            store::update_settings(|st| st.external_player = v);
                            s.push_toast(t("External player saved"));
                        }),
                )
                .child(pill_btn(
                    "dl-ext-save",
                    t("Save"),
                    None,
                    false,
                    p,
                    |s: &mut AppState, _| {
                        let v = s.external_player_edit.text.trim().to_string();
                        store::update_settings(|st| st.external_player = v);
                        s.push_toast(t("External player saved"));
                    },
                )),
        );

    let ytdlp_installed = s.cached_ytdlp.is_some();
    let ffmpeg_installed = s.cached_ffmpeg.is_some();
    let ytdlp_fetch = downloads::ytdlp_fetch();
    let ffmpeg_fetch = downloads::ffmpeg_fetch();
    let ytdlp_ver = ytdlp_installed
        .then_some(s.cached_ytdlp_version.as_deref())
        .flatten();

    let ytdlp_label = match (ytdlp_installed, ytdlp_fetch) {
        (_, Some(ToolFetch::Downloading(pct))) => format!("yt-dlp {pct}%"),
        (_, Some(ToolFetch::Unpacking)) => t("Installing yt-dlp…").to_string(),
        (true, None) => match ytdlp_ver {
            Some(ver) => format!("yt-dlp {ver}"),
            None => t("yt-dlp installed").to_string(),
        },
        (false, None) => format!("{} ({})", t("Install yt-dlp"), downloads::YTDLP_SIZE),
    };
    let ffmpeg_label = match (ffmpeg_installed, ffmpeg_fetch) {
        (_, Some(ToolFetch::Downloading(pct))) => format!("FFmpeg {pct}%"),
        (_, Some(ToolFetch::Unpacking)) => t("Installing FFmpeg…").to_string(),
        (true, None) => t("FFmpeg installed").to_string(),
        (false, None) => format!("{} ({})", t("Install FFmpeg"), downloads::FFMPEG_SIZE),
    };

    let mut tools_row = row().w_full().gap(8.0).flex_wrap().center_y();
    tools_row = tools_row.child(pill_btn(
        "dl-ytdlp",
        ytdlp_label,
        Some("download"),
        ytdlp_installed,
        p,
        move |_, _| {
            if !ytdlp_installed {
                downloads::fetch_ytdlp();
            }
        },
    ));
    if ytdlp_installed {
        tools_row = tools_row.child(pill_btn(
            "dl-ytdlp-upd",
            t("Update yt-dlp"),
            Some("refresh-cw"),
            false,
            p,
            |_, _| downloads::update_ytdlp(),
        ));
    }
    tools_row = tools_row.child(pill_btn(
        "dl-ffmpeg",
        ffmpeg_label,
        Some("download"),
        ffmpeg_installed,
        p,
        move |_, _| {
            if !ffmpeg_installed {
                downloads::fetch_ffmpeg();
            }
        },
    ));
    c = c.child(tools_row);

    c
}

fn section_network(s: &AppState, st: &store::Settings, p: Pal) -> El {
    let mut c = col()
        .gap(14.0)
        .child(text(t("Network & Cast")).font(p.h1()).color(p.text));

    c = c
        .child(choice_row(
            "net-backend",
            t("Stream resolver"),
            STREAM_BACKEND_OPTIONS,
            &st.stream_backend,
            p,
            |_, v| {
                store::update_settings(|s| s.stream_backend = v.into());
                streams::clear_cache();
            },
        ))
        .child(choice_row(
            "net-display",
            t("Linux display server (restart to apply)"),
            &[("auto", t("Auto")), ("wayland", "Wayland"), ("x11", "X11")],
            &st.display_server,
            p,
            |_, v| store::update_settings(|s| s.display_server = v.into()),
        ))
        .child(toggle_row(
            "net-ipv4",
            t("Force IPv4 connections"),
            st.ipv4_only,
            p,
            |_| {
                store::update_settings(|s| s.ipv4_only = !s.ipv4_only);
            },
        ));

    c = c.child(
        row()
            .w_full()
            .gap(8.0)
            .child(
                text_input(&s.proxy_edit, p.body())
                    .key("net-proxy")
                    .label(t("Proxy URL"))
                    .grow(1.0)
                    .h(36.0)
                    .px(12.0)
                    .radius(8.0)
                    .fill(p.surface)
                    .border(1.0, p.border)
                    .color(p.text)
                    .single_line()
                    .placeholder("http://127.0.0.1:8080 or socks5://127.0.0.1:1080", p.text3)
                    .on_edit(|s: &mut AppState| &mut s.proxy_edit)
                    .on_submit(|s: &mut AppState, _| {
                        let v = s.proxy_edit.text.trim().to_string();
                        store::update_settings(|st| st.proxy = v);
                        s.push_toast(t("Proxy saved"));
                    }),
            )
            .child(pill_btn(
                "net-proxy-save",
                t("Save proxy"),
                None,
                false,
                p,
                |s: &mut AppState, _| {
                    let v = s.proxy_edit.text.trim().to_string();
                    store::update_settings(|st| st.proxy = v);
                    s.push_toast(t("Proxy saved"));
                },
            )),
    );

    let cast_url = lan_cast::url();
    let mut cast_box = col()
        .w_full()
        .padding(14.0)
        .gap(8.0)
        .radius(12.0)
        .fill(p.surface)
        .child(text(t("LAN Cast")).font(p.body_bold()).color(p.text));
    if let Some(u) = cast_url {
        let u2 = u.clone();
        cast_box = cast_box
            .child(text(u).font(p.small()).color(p.accent))
            .child(
                row()
                    .gap(8.0)
                    .child(pill_btn(
                        "cast-copy",
                        t("Copy URL"),
                        Some("copy"),
                        false,
                        p,
                        move |s: &mut AppState, tx: &mut Tx| {
                            tx.copy(u2.clone());
                            s.push_toast(t("LAN Cast URL copied"));
                        },
                    ))
                    .child(pill_btn(
                        "cast-stop",
                        t("Stop server"),
                        None,
                        false,
                        p,
                        |s: &mut AppState, _| {
                            lan_cast::stop();
                            s.push_toast(t("LAN Cast stopped"));
                        },
                    )),
            );
    } else {
        let addrs = lan_cast::addresses().unwrap_or_default();
        if addrs.is_empty() {
            cast_box = cast_box.child(
                text(t("No LAN IPv4 address found"))
                    .font(p.small())
                    .color(p.text2),
            );
        } else {
            let mut iface_row = row().w_full().gap(6.0).flex_wrap();
            for (i, ip) in addrs.into_iter().enumerate() {
                iface_row = iface_row.child(pill_btn(
                    format!("cast-ip-{i}"),
                    format!("{} ({ip})", t("Start LAN Cast")),
                    Some("cast"),
                    false,
                    p,
                    move |s: &mut AppState, _| match lan_cast::start(ip) {
                        Ok(()) => s.push_toast(t("LAN Cast server started")),
                        Err(e) => s.push_toast(e.to_string()),
                    },
                ));
            }
            cast_box = cast_box.child(iface_row);
        }
    }
    c = c.child(cast_box);

    c
}

fn section_about(_st: &store::Settings, p: Pal) -> El {
    let ver = updater::current_version();
    let status = updater::status();
    let has_update = matches!(status, updater::Status::Available(_));
    let status_text = match status {
        updater::Status::Idle => t("Up to date").to_string(),
        updater::Status::Checking => t("Checking for updates…").to_string(),
        updater::Status::UpToDate => t("You are running the latest version.").to_string(),
        updater::Status::Available(r) => tf!("Update available: {0}", r.tag),
        updater::Status::Error(e) => e,
    };
    let mpv_status = if mpv::available() {
        t("libmpv: available")
    } else {
        t("libmpv: not found")
    };

    let mut actions = row()
        .gap(8.0)
        .pt(6.0)
        .flex_wrap()
        .child(accent_btn(
            "about-check",
            t("Check for updates"),
            p,
            |_, _| {
                updater::check_now(true);
            },
        ))
        .child(pill_btn(
            "about-rel",
            t("Releases page"),
            Some("external-link"),
            false,
            p,
            |_, _| {
                updater::open_release();
            },
        ));
    if has_update {
        actions = actions.child(pill_btn(
            "about-view-upd",
            t("View update"),
            Some("download"),
            true,
            p,
            |s: &mut AppState, _| {
                s.modal = Some(Modal::Update);
            },
        ));
    }

    col()
        .gap(14.0)
        .child(text(t("About")).font(p.h1()).color(p.text))
        .child(
            col()
                .w_full()
                .padding(18.0)
                .gap(8.0)
                .radius(12.0)
                .fill(p.surface)
                .child(
                    text("Stream Tube Desktop · Linux GPU Edition")
                        .font(p.title())
                        .color(p.text),
                )
                .child(
                    text(format!("v{ver} · Rune Vulkan + {mpv_status}"))
                        .font(p.small())
                        .color(p.text2),
                )
                .child(text(status_text).font(p.body()).color(p.text2))
                .child(actions),
        )
}

fn toggle_row(
    key: &str,
    label: &str,
    on: bool,
    p: Pal,
    on_toggle: impl Fn(&mut AppState) + 'static,
) -> El {
    row()
        .key(key)
        .w_full()
        .padding(12.0)
        .gap(12.0)
        .center_y()
        .radius(10.0)
        .fill(p.surface)
        .child(text(label).font(p.body()).color(p.text).grow(1.0))
        .child(toggle_switch(format!("{key}-sw"), on, p, move |s, _| {
            on_toggle(s);
        }))
}

fn setting_block(label: &str, control: El, p: Pal) -> El {
    col()
        .w_full()
        .padding(12.0)
        .gap(8.0)
        .radius(10.0)
        .fill(p.surface)
        .child(text(label).font(p.body_bold()).color(p.text))
        .child(control)
}

fn choice_row(
    key: &str,
    label: &str,
    options: &[(&'static str, &str)],
    current: &str,
    p: Pal,
    on_pick: impl Fn(&mut AppState, &'static str) + Clone + 'static,
) -> El {
    let mut r = row().w_full().gap(6.0).flex_wrap();
    for (id, lbl) in options {
        let val = *id;
        let f = on_pick.clone();
        r = r.child(pill_btn(
            format!("{key}-{val}"),
            *lbl,
            None,
            current == val,
            p,
            move |s, _| f(s, val),
        ));
    }
    setting_block(label, r, p)
}

#[cfg(test)]
mod tests {
    use super::{CODEC_OPTIONS, STREAM_BACKEND_OPTIONS};

    #[test]
    fn codec_and_backend_options_match_stream_resolver() {
        assert!(CODEC_OPTIONS.iter().any(|(id, _)| *id == "h264"));
        assert!(!CODEC_OPTIONS.iter().any(|(id, _)| *id == "avc"));
        let backends: Vec<&str> = STREAM_BACKEND_OPTIONS.iter().map(|(id, _)| *id).collect();
        assert_eq!(backends, vec!["auto", "tv", "visionos", "android_vr", "ytdlp"]);
    }

    #[test]
    fn downloads_settings_renders_cached_ytdlp_version_without_blocking() {
        use crate::ui::state::{AppState, SettingsSection};
        use crate::ui::{Route, app::view};
        use rune::{Env, Runtime};

        let mut s = AppState::new();
        s.settings_section = SettingsSection::Downloads;
        s.cached_ytdlp = Some("/nonexistent/yt-dlp".into());
        s.cached_ytdlp_version = Some("2026.12.01".into());
        let mut rt = Runtime::new(s, view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.update(|state, tx| state.navigate(Route::Settings, tx));
        rt.frame(0.0);
        assert!(rt.find_by_role("button", "yt-dlp 2026.12.01").is_ok());
    }
}
