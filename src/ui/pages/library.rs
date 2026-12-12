use super::super::cards::{compact_video_row, playlist_card};
use super::super::state::{AppState, Modal};
use super::super::widgets::{accent_btn, empty_state, icon_btn, pill_btn};
use super::super::{Pal, Route, icon};
use crate::api::auth;
use crate::i18n::{t, tf};
use crate::store;
use rune::{Cursor, El, ScrollSpec, Tx, col, el, row, text, text_input};

pub fn view(s: &AppState, width: f32, height: f32, p: Pal) -> El {
    match s.tab().route() {
        Route::History => render_history(s, width, height, p),
        _ => render_library(s, width, height, p),
    }
}

pub fn render_history(s: &AppState, width: f32, height: f32, p: Pal) -> El {
    let settings = store::settings_snapshot();
    let filter = s.tab().library.filter.text.clone();
    let entries = store::history_list(&filter, 200);

    let header = row()
        .w_full()
        .gap(12.0)
        .center_y()
        .child(text(t("Watch history")).font(p.h1()).color(p.text))
        .child(el().grow(1.0))
        .child(
            text_input(&s.tab().library.filter, p.body())
                .key("hist-filter")
                .label(t("Search watch history"))
                .w(240.0)
                .h(34.0)
                .px(12.0)
                .radius(17.0)
                .fill(p.surface)
                .border(1.0, p.border)
                .color(p.text)
                .single_line()
                .placeholder(t("Search watch history"), p.text3)
                .on_edit(|s: &mut AppState| &mut s.tab_mut().library.filter),
        )
        .child(pill_btn(
            "hist-pause",
            if settings.history_enabled { t("Pause history") } else { t("Resume history") },
            Some(if settings.history_enabled { "pause" } else { "play" }),
            !settings.history_enabled,
            p,
            |s: &mut AppState, _| {
                store::update_settings(|st| st.history_enabled = !st.history_enabled);
                let on = store::settings_snapshot().history_enabled;
                s.push_toast(if on { t("Watch history resumed") } else { t("Watch history paused") });
            },
        ))
        .child(pill_btn(
            "hist-clear",
            t("Clear all"),
            Some("trash-2"),
            false,
            p,
            |s: &mut AppState, _| {
                s.modal = Some(Modal::ConfirmClearHistory);
            },
        ));

    let mut content = col()
        .key("history-scroll")
        .size(width, height)
        .padding(20.0)
        .gap(16.0)
        .scroll(ScrollSpec::default())
        .child(header);

    if entries.is_empty() {
        content = content.child(empty_state(
            t("No watch history"),
            t("Videos you watch will appear here."),
            p,
        ));
    } else {
        let mut list = col().w_full().gap(6.0);
        for (i, e) in entries.iter().enumerate() {
            let vid = e.video.id.clone();
            let active = s.player().video.as_ref().map(|cur| cur.id == vid).unwrap_or(false);
            list = list.child(
                row()
                    .key(format!("hist-row-{i}-{vid}"))
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(compact_video_row(format!("hist-v-{i}-{vid}"), &e.video, active, p).grow(1.0))
                    .child(icon_btn(
                        format!("hist-rm-{i}-{vid}"),
                        "x",
                        t("Remove from history"),
                        p,
                        move |s: &mut AppState, _| {
                            store::history_remove(&vid);
                            s.push_toast(t("Removed from history"));
                        },
                    )),
            );
        }
        content = content.child(list);
    }

    content
}

pub fn render_library(s: &AppState, width: f32, height: f32, p: Pal) -> El {
    let signed_in = auth::signed_in();
    let local_playlists = store::playlists();
    let saved_playlists = store::saved_playlists();
    let remote_playlists = &s.tab().library.remote_playlists;

    let mut content = col()
        .key("library-scroll")
        .size(width, height)
        .padding(20.0)
        .gap(20.0)
        .scroll(ScrollSpec::default());

    let header = row()
        .w_full()
        .gap(12.0)
        .center_y()
        .child(text(t("Library")).font(p.h1()).color(p.text))
        .child(el().grow(1.0))
        .child(accent_btn("lib-new-pl", t("New playlist"), p, |s: &mut AppState, _| {
            s.new_playlist_edit = rune::TextEdit::new("");
            s.modal = Some(Modal::CreatePlaylist);
        }));
    content = content.child(header);

    if signed_in {
        let quick = row()
            .w_full()
            .gap(12.0)
            .child(quick_tile("lib-wl", "clock", t("Watch later"), p, |s, tx| {
                s.navigate(Route::Playlist("WL".into()), tx);
            }))
            .child(quick_tile("lib-ll", "thumbs-up", t("Liked videos"), p, |s, tx| {
                s.navigate(Route::Playlist("LL".into()), tx);
            }))
            .child(quick_tile("lib-hist", "history", t("Watch history"), p, |s, tx| {
                s.navigate(Route::History, tx);
            }));
        content = content.child(quick);
    }

    content = content.child(text(t("Local playlists")).font(p.h2()).color(p.text));
    if local_playlists.is_empty() {
        content = content.child(
            text(t("Create local playlists to organize videos offline."))
                .font(p.body())
                .color(p.text2),
        );
    } else {
        let mut grid = col().w_full().gap(8.0);
        for pl in &local_playlists {
            let pid = pl.id;
            grid = grid.child(
                row()
                    .key(format!("local-pl-{pid}"))
                    .w_full()
                    .padding(14.0)
                    .gap(12.0)
                    .center_y()
                    .radius(12.0)
                    .fill(p.surface)
                    .hover(p.hover)
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut AppState, tx: &mut Tx| {
                        s.navigate(Route::LocalPlaylist(pid), tx);
                    })
                    .child(icon("list-video", 20.0, p.accent))
                    .child(
                        col()
                            .grow(1.0)
                            .gap(2.0)
                            .child(text(pl.name.as_str()).font(p.body_bold()).color(p.text))
                            .child(text(tf!("{0} videos", pl.count)).font(p.small()).color(p.text2)),
                    ),
            );
        }
        content = content.child(grid);
    }

    if !remote_playlists.is_empty() {
        content = content.child(text(t("YouTube playlists")).font(p.h2()).color(p.text));
        content = content.child(playlist_grid("yt-pl", remote_playlists, width, p));
    }

    if !saved_playlists.is_empty() {
        content = content.child(text(t("Saved playlists")).font(p.h2()).color(p.text));
        content = content.child(playlist_grid("saved-pl", &saved_playlists, width, p));
    }

    content
}

fn quick_tile(
    key: &str,
    ic: &str,
    label: &str,
    p: Pal,
    on_press: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    row()
        .key(key)
        .grow(1.0)
        .h(56.0)
        .px(16.0)
        .gap(12.0)
        .center_y()
        .radius(12.0)
        .fill(p.surface)
        .hover(p.hover)
        .cursor(Cursor::Pointer)
        .on_press(on_press)
        .child(icon(ic, 20.0, p.accent))
        .child(text(label).font(p.body_bold()).color(p.text))
}

fn playlist_grid(prefix: &str, items: &[crate::api::types::PlaylistItem], avail_w: f32, p: Pal) -> El {
    let cols = ((avail_w - 40.0) / 280.0).floor().clamp(1.0, 5.0) as usize;
    let gap = 16.0;
    let card_w = ((avail_w - 40.0 - gap * (cols.saturating_sub(1)) as f32) / cols as f32).max(200.0);
    let mut wrap = col().w_full().gap(16.0);
    let mut idx = 0;
    while idx < items.len() {
        let end = (idx + cols).min(items.len());
        let mut r = row().w_full().gap(gap);
        for (o, pl) in items[idx..end].iter().enumerate() {
            r = r.child(playlist_card(format!("{prefix}-{}", idx + o), pl, card_w, p));
        }
        wrap = wrap.child(r);
        idx = end;
    }
    wrap
}
