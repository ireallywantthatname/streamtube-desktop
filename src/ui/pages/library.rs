use super::super::cards::{compact_video_row, playlist_card};
use super::super::state::{AppState, Modal};
use super::super::widgets::{accent_btn, empty_state, icon_btn, pill_btn};
use super::super::{Pal, Route, icon};
use crate::api::auth;
use crate::api::history::Account as HistoryAccount;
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
    if crate::incognito::active() {
        return col()
            .key("history-scroll")
            .size(width, height)
            .padding(20.0)
            .child(empty_state(
                t("Incognito mode"),
                t("Watch and search history are hidden while Incognito is active."),
                p,
            ));
    }

    let tab_id = s.tab().id;
    let settings = store::settings_snapshot();
    let lib = &s.tab().library;
    let filter = lib.filter.text.clone();
    let limit = lib.history_limit.max(50);
    let hist_tab = lib.history_tab;
    let has_remote_hist = HistoryAccount::current().is_some();

    let header = row()
        .w_full()
        .gap(10.0)
        .flex_wrap()
        .center_y()
        .child(text(t("Watch history")).font(p.h1()).color(p.text))
        .child(el().grow(1.0))
        .child(
            text_input(&lib.filter, p.body())
                .key("hist-filter")
                .label(t("Search watch history"))
                .w(220.0)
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
            if settings.history_enabled {
                t("Pause history")
            } else {
                t("Resume history")
            },
            Some(if settings.history_enabled {
                "pause"
            } else {
                "play"
            }),
            !settings.history_enabled,
            p,
            |s: &mut AppState, _| {
                store::update_settings(|st| st.history_enabled = !st.history_enabled);
                let on = store::settings_snapshot().history_enabled;
                s.push_toast(if on {
                    t("Watch history resumed")
                } else {
                    t("Watch history paused")
                });
            },
        ))
        .child(pill_btn(
            "hist-clear",
            t("Clear all"),
            Some("trash-2"),
            false,
            p,
            |s: &mut AppState, _| {
                if s.tab().library.history_tab == 1 {
                    store::search_history_clear();
                    s.push_toast(t("Search history cleared"));
                } else {
                    s.modal = Some(Modal::ConfirmClearHistory);
                }
            },
        ));

    let mut tabs_bar = row()
        .w_full()
        .gap(8.0)
        .child(pill_btn(
            "htab-watch",
            t("Watch history"),
            None,
            hist_tab == 0,
            p,
            |s: &mut AppState, _| s.tab_mut().library.history_tab = 0,
        ))
        .child(pill_btn(
            "htab-searches",
            t("Searches"),
            None,
            hist_tab == 1,
            p,
            |s: &mut AppState, _| s.tab_mut().library.history_tab = 1,
        ));
    if has_remote_hist {
        tabs_bar = tabs_bar
            .child(pill_btn(
                "htab-yt",
                t("YouTube history"),
                None,
                hist_tab == 2,
                p,
                move |s: &mut AppState, _| {
                    s.tab_mut().library.history_tab = 2;
                    if s.tab().library.remote_history.is_empty() {
                        s.load_remote_history(tab_id, false);
                    }
                },
            ))
            .child(pill_btn(
                "htab-sync",
                if s.history_sync_in_flight {
                    t("Syncing…")
                } else {
                    t("Sync now")
                },
                Some("refresh-cw"),
                false,
                p,
                |s: &mut AppState, _| s.sync_account_history(true),
            ));
    }

    let mut content = col()
        .key("history-scroll")
        .size(width, height)
        .padding(20.0)
        .gap(16.0)
        .scroll(ScrollSpec::default())
        .child(header)
        .child(tabs_bar);

    if hist_tab == 2 && has_remote_hist {
        if let Some(err) = &lib.remote_history_error {
            return content.child(
                col()
                    .w_full()
                    .py(24.0)
                    .gap(10.0)
                    .center()
                    .child(text(err.as_str()).font(p.body()).color(p.danger))
                    .child(accent_btn(
                        "yt-hist-retry",
                        t("Retry"),
                        p,
                        move |s: &mut AppState, _| s.load_remote_history(tab_id, false),
                    )),
            );
        }
        if lib.remote_history_loading && lib.remote_history.is_empty() {
            return content.child(empty_state(t("Loading YouTube history…"), "", p));
        }
        if lib.remote_history.is_empty() {
            return content.child(empty_state(
                t("No YouTube history"),
                t("Videos watched on your YouTube account will appear here."),
                p,
            ));
        }
        let mut list = col().w_full().gap(6.0);
        for (i, entry) in lib.remote_history.iter().enumerate() {
            let vid = entry.video.id.clone();
            let active = s
                .player()
                .video
                .as_ref()
                .map(|cur| cur.id == vid)
                .unwrap_or(false);
            let mut r = row()
                .key(format!("ythist-row-{i}-{vid}"))
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    compact_video_row(format!("ythist-v-{i}-{vid}"), &entry.video, active, p)
                        .grow(1.0),
                );
            if let Some(tok) = entry.removal_token.clone() {
                r = r.child(icon_btn(
                    format!("ythist-rm-{i}-{vid}"),
                    "x",
                    t("Remove from YouTube history"),
                    p,
                    move |s: &mut AppState, _| {
                        s.remove_remote_history(tab_id, vid.clone(), tok.clone());
                    },
                ));
            }
            list = list.child(r);
        }
        content = content.child(list);
        if lib.remote_history_cont.is_some() {
            content = content.child(row().w_full().center().py(8.0).child(pill_btn(
                "ythist-more",
                if lib.remote_history_loading {
                    t("Loading…")
                } else {
                    t("Load more")
                },
                None,
                false,
                p,
                move |s: &mut AppState, _| s.load_remote_history(tab_id, true),
            )));
        }
        return content;
    }

    if hist_tab == 1 {
        let searches = store::search_history(&filter, 100);
        if searches.is_empty() {
            return content.child(empty_state(
                t("No search history"),
                t("Recent searches will appear here."),
                p,
            ));
        }
        let mut list = col().w_full().gap(6.0);
        for (i, q) in searches.into_iter().enumerate() {
            let q_open = q.clone();
            let q_rm = q.clone();
            list = list.child(
                row()
                    .key(format!("shist-{i}-{q}"))
                    .w_full()
                    .padding(10.0)
                    .gap(10.0)
                    .center_y()
                    .radius(10.0)
                    .fill(p.surface)
                    .hover(p.hover)
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut AppState, tx: &mut Tx| {
                        s.navigate(Route::Search(q_open.clone()), tx);
                    })
                    .child(icon("search", 16.0, p.text2))
                    .child(text(q).font(p.body()).color(p.text).grow(1.0).truncate())
                    .child(icon_btn(
                        format!("shist-rm-{i}"),
                        "x",
                        t("Remove"),
                        p,
                        move |s: &mut AppState, _| {
                            store::search_history_remove(&q_rm);
                            s.push_toast(t("Removed from search history"));
                        },
                    )),
            );
        }
        return content.child(list);
    }

    let entries = store::history_list(&filter, limit + 1);
    let has_more = entries.len() > limit;
    let shown = &entries[..entries.len().min(limit)];

    if shown.is_empty() {
        content = content.child(empty_state(
            t("No watch history"),
            t("Videos you watch will appear here."),
            p,
        ));
    } else {
        let mut list = col().w_full().gap(6.0);
        for (i, e) in shown.iter().enumerate() {
            let vid = e.video.id.clone();
            let active = s
                .player()
                .video
                .as_ref()
                .map(|cur| cur.id == vid)
                .unwrap_or(false);
            list = list.child(
                row()
                    .key(format!("hist-row-{i}-{vid}"))
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(
                        compact_video_row(format!("hist-v-{i}-{vid}"), &e.video, active, p)
                            .grow(1.0),
                    )
                    .child(icon_btn(
                        format!("hist-rm-{i}-{vid}"),
                        "x",
                        t("Remove from history"),
                        p,
                        move |s: &mut AppState, _| {
                            store::history_remove(&vid);
                            s.refresh_store_caches();
                            s.push_toast(t("Removed from history"));
                        },
                    )),
            );
        }
        content = content.child(list);
        if has_more {
            content = content.child(row().w_full().center().py(8.0).child(pill_btn(
                "hist-more",
                t("Load more"),
                None,
                false,
                p,
                |s: &mut AppState, _| {
                    s.tab_mut().library.history_limit += 50;
                },
            )));
        }
    }

    content
}

pub fn render_library(s: &AppState, width: f32, height: f32, p: Pal) -> El {
    if crate::incognito::active() {
        return col()
            .key("library-scroll")
            .size(width, height)
            .padding(20.0)
            .child(empty_state(
                t("Incognito mode"),
                t("Library and playlists are hidden while Incognito is active."),
                p,
            ));
    }

    let tab_id = s.tab().id;
    let signed_in = auth::signed_in();
    let local_playlists = &s.cached_playlists;
    let saved_playlists = store::saved_playlists();
    let lib = &s.tab().library;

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
        .child(accent_btn(
            "lib-new-pl",
            t("New playlist"),
            p,
            |s: &mut AppState, _| {
                s.new_playlist_edit = rune::TextEdit::new("");
                s.modal = Some(Modal::CreatePlaylist);
            },
        ));
    content = content.child(header);

    if signed_in {
        let quick = row()
            .w_full()
            .gap(12.0)
            .child(quick_tile(
                "lib-wl",
                "clock",
                t("Watch later"),
                p,
                |s, tx| {
                    s.navigate(Route::Playlist("WL".into()), tx);
                },
            ))
            .child(quick_tile(
                "lib-ll",
                "thumbs-up",
                t("Liked videos"),
                p,
                |s, tx| {
                    s.navigate(Route::Playlist("LL".into()), tx);
                },
            ))
            .child(quick_tile(
                "lib-hist",
                "history",
                t("Watch history"),
                p,
                |s, tx| {
                    s.navigate(Route::History, tx);
                },
            ));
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
        for pl in local_playlists {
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
                            .child(
                                text(tf!("{0} videos", pl.count))
                                    .font(p.small())
                                    .color(p.text2),
                            ),
                    ),
            );
        }
        content = content.child(grid);
    }

    if signed_in {
        content = content.child(text(t("YouTube playlists")).font(p.h2()).color(p.text));
        if lib.remote_loading {
            content = content.child(
                text(t("Loading YouTube playlists…"))
                    .font(p.body())
                    .color(p.text2),
            );
        } else if let Some(err) = &lib.remote_error {
            content = content.child(
                row()
                    .gap(10.0)
                    .center_y()
                    .child(text(err.as_str()).font(p.small()).color(p.danger))
                    .child(pill_btn(
                        "lib-yt-retry",
                        t("Retry"),
                        None,
                        false,
                        p,
                        move |s: &mut AppState, _| s.load_library_remote(tab_id),
                    )),
            );
        } else if !lib.remote_playlists.is_empty() {
            content = content.child(playlist_grid("yt-pl", &lib.remote_playlists, width, p));
        }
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

fn playlist_grid(
    prefix: &str,
    items: &[crate::api::types::PlaylistItem],
    avail_w: f32,
    p: Pal,
) -> El {
    let cols = ((avail_w - 40.0) / 280.0).floor().clamp(1.0, 5.0) as usize;
    let gap = 16.0;
    let card_w =
        ((avail_w - 40.0 - gap * (cols.saturating_sub(1)) as f32) / cols as f32).max(200.0);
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
