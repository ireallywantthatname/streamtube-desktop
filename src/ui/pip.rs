use super::image_cache::url_pixels;
use super::state::AppState;
use super::{Pal, Route, icon};
use crate::i18n::t;
use crate::store;
use rune::{
    Color, Cursor, Cx, El, Key, KeyEvent, ResizeEdges, SharedWindowSpec, SurfaceFit, Tx,
    WindowOptions, col, el, row, text,
};

pub fn toggle(s: &mut AppState, tx: &mut Tx) {
    if store::settings_snapshot().pip_always_on_top {
        if s.pip_open {
            close_floating(s, tx);
        } else {
            open_floating(s, tx);
        }
    } else {
        if !s.miniplayer_open && s.player().video.is_none() {
            return;
        }
        s.miniplayer_open = !s.miniplayer_open;
        if s.miniplayer_open && matches!(s.tab().route(), Route::Watch { .. }) {
            let can_go_back_non_video = s
                .tab()
                .history
                .peek_back()
                .is_some_and(|r| !matches!(r, Route::Watch { .. } | Route::Shorts(_)));
            if can_go_back_non_video {
                s.go_back(tx);
            } else {
                s.navigate(Route::Home, tx);
            }
        }
    }
}

pub fn open_floating(s: &mut AppState, tx: &mut Tx) {
    if s.pip_open || s.player().video.is_none() {
        return;
    }
    let owner_pid = s.player().id;
    let mut opts = WindowOptions::default().resize_edges(ResizeEdges::Always);
    opts.borderless = true;
    opts.always_on_top = true;
    let spec = SharedWindowSpec::new("pip", "Picture in Picture", (480.0, 270.0), pip_window_view)
        .min_size((280.0, 158.0))
        .aspect_ratio((16.0, 9.0))
        .on_key(pip_on_key)
        .on_close(|s: &mut AppState, _| {
            s.pip_open = false;
            s.pip_handle = None;
            s.pip_player_id = None;
            s.pip_hovered = false;
        })
        .options(opts);
    let handle = tx.open_shared_window(spec);
    s.pip_handle = Some(handle);
    s.pip_player_id = Some(owner_pid);
    s.pip_open = true;
    s.miniplayer_open = false;
}

pub fn close_floating(s: &mut AppState, _tx: &mut Tx) {
    if let Some(h) = s.pip_handle.take() {
        h.close();
    }
    s.pip_open = false;
    s.pip_player_id = None;
    s.pip_hovered = false;
}

fn pip_on_key(s: &mut AppState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match &ev.key {
        Key::Escape => {
            close_floating(s, tx);
            true
        }
        Key::Left => {
            let step = store::settings_snapshot().seek_step as f64;
            s.pip_player_mut().seek_by(-step);
            true
        }
        Key::Right => {
            let step = store::settings_snapshot().seek_step as f64;
            s.pip_player_mut().seek_by(step);
            true
        }
        Key::Text(k) if !ev.mods.ctrl && !ev.mods.alt => {
            match super::app::shortcut_key(k).to_ascii_lowercase().as_str() {
                " " | "k" => {
                    s.pip_player_mut().toggle_pause();
                    true
                }
                "m" => {
                    s.pip_player_mut().toggle_mute();
                    true
                }
                "i" => {
                    close_floating(s, tx);
                    true
                }
                _ => false,
            }
        }
        _ => false,
    }
}

fn pip_window_view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let p = Pal::from_settings(cx.system_dark());
    let (w, h) = (cx.window_width().max(280.0), cx.window_height().max(158.0));
    let pl = s.pip_player();
    if !pl.audio_only {
        pl.update_render_size(w, h, s.scale_factor);
    }
    let paused_or_eof = pl.paused || pl.eof;
    let show_bar = s.pip_hovered || paused_or_eof;

    let mut media = el().key("pip-surface").absolute(0.0, 0.0).size(w, h);
    if !pl.audio_only {
        media = media.native_surface(&pl.surface, SurfaceFit::Fit);
    } else if let Some(v) = &pl.video {
        if let Some(px) = url_pixels(&v.thumbnail) {
            media = media.pixels_fit(&px, SurfaceFit::Fill);
        }
    }

    let mut root = el()
        .key("pip-window")
        .size(w, h)
        .fill(Color::BLACK)
        .window_drag()
        .on_hover_change(|s: &mut AppState, inside, _| {
            s.pip_hovered = inside;
        })
        .child(media);

    if show_bar {
        root = root.child(
            row()
                .key("pip-bar")
                .absolute(0.0, h - 44.0)
                .size(w, 44.0)
                .px(10.0)
                .gap(6.0)
                .center_y()
                .justify_between()
                .fill(Color::BLACK.alpha(0.68))
                .child(
                    row()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(4.0)
                        .center_y()
                        .child(pip_btn(
                            "pip-play",
                            if paused_or_eof { "play-fill" } else { "pause-fill" },
                            if paused_or_eof { t("Play") } else { t("Pause") },
                            |s: &mut AppState, _| s.pip_player_mut().toggle_pause(),
                        ))
                        .child(pip_btn(
                            "pip-next",
                            "skip-forward",
                            t("Next"),
                            |s: &mut AppState, tx: &mut Tx| s.play_next(tx),
                        ))
                        .child(
                            text(pl.video.as_ref().map(|v| v.title.as_str()).unwrap_or(""))
                                .font(p.caption())
                                .color(Color::WHITE)
                                .truncate()
                                .shrink(),
                        ),
                )
                .child(pip_btn("pip-close", "x", t("Close"), |s: &mut AppState, tx: &mut Tx| {
                    close_floating(s, tx);
                })),
        );
    }

    root
}

pub fn in_app_miniplayer(s: &AppState, vw: f32, vh: f32, p: Pal) -> El {
    let pl = s.player();
    let Some(v) = &pl.video else {
        return el().size(0.0, 0.0);
    };
    let mw = 340.0;
    let mh = 191.0;
    if !pl.audio_only {
        pl.update_render_size(mw, mh, s.scale_factor);
    }
    let vid_id = v.id.clone();
    let paused_or_eof = pl.paused || pl.eof;
    let mut media = el().size(mw, mh);
    if !pl.audio_only {
        media = media.native_surface(&pl.surface, SurfaceFit::Fit);
    } else if let Some(px) = url_pixels(&v.thumbnail) {
        media = media.pixels_fit(&px, SurfaceFit::Fill);
    }
    col()
        .key("in-app-miniplayer")
        .absolute((vw - mw - 20.0).max(12.0), (vh - mh - 74.0).max(12.0))
        .w(mw)
        .radius(12.0)
        .clip_rounded(12.0)
        .fill(p.surface)
        .border(1.0, p.border)
        .shadow(8.0, 28.0, Color::BLACK.alpha(0.45))
        .child(
            el().size(mw, mh)
                .fill(Color::BLACK)
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut AppState, tx: &mut Tx| {
                    s.miniplayer_open = false;
                    s.navigate(
                        Route::Watch {
                            id: vid_id.clone(),
                            playlist: None,
                            start: None,
                        },
                        tx,
                    );
                })
                .child(media),
        )
        .child(
            row()
                .w(mw)
                .h(48.0)
                .px(10.0)
                .gap(6.0)
                .center_y()
                .justify_between()
                .child(
                    text(v.title.as_str())
                        .font(p.small())
                        .color(p.text)
                        .truncate()
                        .shrink(),
                )
                .child(
                    row()
                        .gap(4.0)
                        .child(mini_btn(
                            "mp-play",
                            if paused_or_eof { "play-fill" } else { "pause-fill" },
                            if paused_or_eof { t("Play") } else { t("Pause") },
                            p,
                            |s: &mut AppState, _| s.pip_player_mut().toggle_pause(),
                        ))
                        .child(mini_btn("mp-close", "x", t("Close"), p, |s: &mut AppState, _| {
                            s.miniplayer_open = false;
                            s.player_mut().stop();
                        })),
                ),
        )
}

fn pip_btn(
    key: &str,
    name: &str,
    label: &str,
    on_press: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    el().key(key)
        .role("button")
        .label(label)
        .size(28.0, 28.0)
        .radius(14.0)
        .center()
        .cursor(Cursor::Pointer)
        .hover(Color::WHITE.alpha(0.2))
        .on_press(on_press)
        .child(icon(name, 15.0, Color::WHITE))
}

fn mini_btn(
    key: &str,
    name: &str,
    label: &str,
    p: Pal,
    on_press: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    el().key(key)
        .role("button")
        .label(label)
        .size(28.0, 28.0)
        .radius(14.0)
        .center()
        .cursor(Cursor::Pointer)
        .hover(p.hover)
        .on_press(on_press)
        .child(icon(name, 15.0, p.text))
}
