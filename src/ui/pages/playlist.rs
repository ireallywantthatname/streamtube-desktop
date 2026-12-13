use super::super::cards::compact_video_row_with_press;
use super::super::state::{AppState, Modal};
use super::super::widgets::{accent_btn, empty_state, icon_btn, pill_btn};
use super::super::Pal;
use crate::api::{auth, innertube};
use crate::downloads;
use crate::events::dispatch;
use crate::i18n::{t, tf};
use crate::store;
use rune::{El, ScrollSpec, TextEdit, Tx, col, row, text, text_input};
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};

fn fisher_yates_shuffle<T>(items: &mut [T]) {
    if items.len() < 2 {
        return;
    }
    let mut state = RandomState::new().build_hasher();
    state.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(1),
    );
    for i in (1..items.len()).rev() {
        state.write_usize(i);
        let j = (state.finish() as usize) % (i + 1);
        items.swap(i, j);
    }
}

pub fn view(s: &AppState, width: f32, height: f32, p: Pal) -> El {
    let tab = s.tab();
    let tab_id = tab.id;
    let pl = &tab.playlist;
    let remote_pl_id = pl.key.strip_prefix("yt:").map(str::to_string);

    let mut content = col()
        .key("playlist-scroll")
        .size(width, height)
        .padding(20.0)
        .gap(16.0)
        .scroll(ScrollSpec::default());

    if pl.loading && pl.videos.is_empty() {
        return content.child(empty_state(t("Loading playlist…"), "", p));
    }

    if let Some(err) = &pl.error {
        let retry_id = remote_pl_id.clone();
        return content.child(
            col()
                .w_full()
                .py(40.0)
                .gap(12.0)
                .center()
                .child(text(t("Couldn't load playlist")).font(p.title()).color(p.text))
                .child(text(err.as_str()).font(p.body()).color(p.danger))
                .child(accent_btn("pl-retry", t("Retry"), p, move |s: &mut AppState, _| {
                    if let Some(id) = &retry_id {
                        s.load_remote_playlist(tab_id, id.clone());
                    }
                })),
        );
    }

    let mut meta = vec![tf!("{0} videos", pl.videos.len())];
    if let Some(a) = &pl.author {
        if !a.is_empty() {
            meta.push(a.clone());
        }
    }

    let local_id = pl.local_id;
    let is_protected = local_id.is_some_and(|lid| {
        s.cached_playlists
            .iter()
            .find(|lp| lp.id == lid)
            .is_some_and(|lp| lp.protected)
    });
    let pl_id_play = remote_pl_id.clone();
    let pl_id_shuf = remote_pl_id.clone();

    let mut actions = row().gap(8.0).flex_wrap().center_y();
    if !pl.videos.is_empty() {
        actions = actions
            .child(accent_btn(
                "pl-play-all",
                t("Play all"),
                p,
                move |s: &mut AppState, tx: &mut Tx| {
                    let videos = s.tab().playlist.videos.clone();
                    if let Some(first) = videos.first().cloned() {
                        s.player_mut().set_queue(videos, 0);
                        s.open_video(first, pl_id_play.clone(), None, tx);
                    }
                },
            ))
            .child(pill_btn(
                "pl-shuffle",
                t("Shuffle"),
                Some("shuffle"),
                false,
                p,
                move |s: &mut AppState, tx: &mut Tx| {
                    let mut list = s.tab().playlist.videos.clone();
                    if !list.is_empty() {
                        fisher_yates_shuffle(&mut list);
                        let first = list[0].clone();
                        s.player_mut().set_queue(list, 0);
                        s.open_video(first, pl_id_shuf.clone(), None, tx);
                    }
                },
            ))
            .child(pill_btn(
                "pl-dl-all",
                t("Download all"),
                Some("download"),
                false,
                p,
                move |s: &mut AppState, _| {
                    let videos = s.tab().playlist.videos.clone();
                    if !videos.is_empty() {
                        downloads::start_many(videos);
                    }
                },
            ));
    }

    if let Some(rpl_id) = &remote_pl_id {
        if rpl_id == "WL" && auth::signed_in() && !pl.videos.is_empty() {
            actions = actions.child(pill_btn(
                "pl-rm-watched",
                t("Remove watched"),
                Some("check"),
                false,
                p,
                move |s: &mut AppState, _| {
                    let watched = store::watched_ids();
                    let ids: Vec<String> = s
                        .tab()
                        .playlist
                        .videos
                        .iter()
                        .filter(|v| watched.contains(&v.id))
                        .map(|v| v.id.clone())
                        .collect();
                    if ids.is_empty() {
                        s.push_toast(t("No watched videos in Watch Later"));
                        return;
                    }
                    let count = ids.len();
                    std::thread::spawn(move || {
                        let res = auth::remove_many_from_playlist("WL", &ids);
                        dispatch(move |state, _| match res {
                            Ok(()) => {
                                state.push_toast(tf!("Removed {0} watched videos", count));
                                state.load_remote_playlist(tab_id, "WL".into());
                            }
                            Err(e) => state.push_toast(e.to_string()),
                        });
                    });
                },
            ));
        }
        if rpl_id != "WL" && rpl_id != "LL" {
            let saved = store::is_playlist_saved(rpl_id);
            let item = crate::api::types::PlaylistItem {
                id: rpl_id.clone(),
                title: pl.title.clone(),
                channel_name: pl.author.clone(),
                channel_id: None,
                video_count_text: Some(tf!("{0} videos", pl.videos.len())),
                thumbnail: pl.videos.first().map(|v| v.thumbnail.clone()),
                first_video_id: pl.videos.first().map(|v| v.id.clone()),
            };
            actions = actions.child(pill_btn(
                "pl-save-bm",
                if saved { t("Saved") } else { t("Save playlist") },
                Some("bookmark-plus"),
                saved,
                p,
                move |s: &mut AppState, _| {
                    let next = !store::is_playlist_saved(&item.id);
                    store::save_playlist(&item, next);
                    s.refresh_store_caches();
                    s.push_toast(if next {
                        t("Playlist saved")
                    } else {
                        t("Removed from saved playlists")
                    });
                },
            ));
        }
    }

    if let Some(lid) = local_id {
        if !is_protected {
            let del_name = pl.title.clone();
            actions = actions
                .child(pill_btn(
                    "pl-rename-toggle",
                    t("Rename"),
                    Some("edit-2"),
                    pl.renaming,
                    p,
                    |s: &mut AppState, _| {
                        let pld = &mut s.tab_mut().playlist;
                        pld.renaming = !pld.renaming;
                        if pld.renaming {
                            pld.rename_edit = TextEdit::new(&pld.title);
                        }
                    },
                ))
                .child(pill_btn(
                    "pl-delete-local",
                    t("Delete playlist"),
                    Some("trash-2"),
                    false,
                    p,
                    move |s: &mut AppState, _| {
                        s.modal = Some(Modal::ConfirmDeletePlaylist {
                            id: lid,
                            name: del_name.clone(),
                        });
                    },
                ));
        }
    }

    let mut header = col()
        .w_full()
        .padding(18.0)
        .gap(10.0)
        .radius(14.0)
        .fill(p.surface)
        .child(text(pl.title.as_str()).font(p.h1()).color(p.text))
        .child(text(meta.join(" · ")).font(p.small()).color(p.text2));

    if let Some(lid) = local_id {
        if pl.renaming && !is_protected {
            header = header.child(
                row()
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(
                        text_input(&pl.rename_edit, p.body())
                            .key("pl-rename-in")
                            .label(t("Playlist name"))
                            .grow(1.0)
                            .h(36.0)
                            .px(12.0)
                            .radius(8.0)
                            .fill(p.surface2)
                            .border(1.0, p.border)
                            .color(p.text)
                            .single_line()
                            .on_edit(|s: &mut AppState| &mut s.tab_mut().playlist.rename_edit)
                            .on_submit(move |s: &mut AppState, _| {
                                let name = s.tab().playlist.rename_edit.text.trim().to_string();
                                if !name.is_empty() {
                                    store::playlist_rename(lid, &name);
                                    s.refresh_store_caches();
                                    s.load_local_playlist(tab_id, lid);
                                    s.push_toast(t("Playlist renamed"));
                                }
                            }),
                    )
                    .child(accent_btn(
                        "pl-rename-save",
                        t("Save"),
                        p,
                        move |s: &mut AppState, _| {
                            let name = s.tab().playlist.rename_edit.text.trim().to_string();
                            if !name.is_empty() {
                                store::playlist_rename(lid, &name);
                                s.refresh_store_caches();
                                s.load_local_playlist(tab_id, lid);
                                s.push_toast(t("Playlist renamed"));
                            }
                        },
                    )),
            );
        }
    }

    if let Some(desc) = &pl.description {
        if !desc.is_empty() {
            header = header.child(text(desc.as_str()).font(p.body()).color(p.text2).wrap());
        }
    }
    header = header.child(actions);
    content = content.child(header);

    if pl.videos.is_empty() {
        content = content.child(empty_state(
            t("Empty playlist"),
            t("No videos in this playlist yet."),
            p,
        ));
    } else {
        let mut list = col().w_full().gap(6.0);
        let total = pl.videos.len();
        for (i, v) in pl.videos.iter().enumerate() {
            let rpl_click = remote_pl_id.clone();
            let active = s
                .player()
                .video
                .as_ref()
                .map(|cur| cur.id == v.id)
                .unwrap_or(false);
            let mut item_row = row()
                .key(format!("pl-row-{i}-{}", v.id))
                .w_full()
                .gap(10.0)
                .center_y()
                .child(text(format!("{}", i + 1)).font(p.small()).color(p.text2))
                .child(
                    compact_video_row_with_press(
                        format!("pl-v-{i}-{}", v.id),
                        v,
                        active,
                        p,
                        move |s: &mut AppState, tx: &mut Tx| {
                            let videos = s.tab().playlist.videos.clone();
                            if let Some(clicked) = videos.get(i).cloned() {
                                s.player_mut().set_queue(videos, i);
                                s.open_video(clicked, rpl_click.clone(), None, tx);
                            }
                        },
                    )
                    .grow(1.0),
                );
            if let Some(lid) = local_id {
                if i > 0 {
                    let vid_up = v.id.clone();
                    item_row = item_row.child(icon_btn(
                        format!("pl-up-{i}-{}", v.id),
                        "arrow-up",
                        t("Move up"),
                        p,
                        move |s: &mut AppState, _| {
                            store::playlist_move(lid, &vid_up, -1);
                            s.load_local_playlist(tab_id, lid);
                        },
                    ));
                }
                if i + 1 < total {
                    let vid_dn = v.id.clone();
                    item_row = item_row.child(icon_btn(
                        format!("pl-dn-{i}-{}", v.id),
                        "arrow-down",
                        t("Move down"),
                        p,
                        move |s: &mut AppState, _| {
                            store::playlist_move(lid, &vid_dn, 1);
                            s.load_local_playlist(tab_id, lid);
                        },
                    ));
                }
                let vid = v.id.clone();
                item_row = item_row.child(icon_btn(
                    format!("pl-rm-{i}-{}", v.id),
                    "x",
                    t("Remove"),
                    p,
                    move |s: &mut AppState, _| {
                        store::playlist_remove(lid, &vid);
                        s.refresh_store_caches();
                        s.load_local_playlist(tab_id, lid);
                    },
                ));
            }
            list = list.child(item_row);
        }
        content = content.child(list);
    }

    if pl
        .pager
        .as_ref()
        .and_then(innertube::PlaylistPager::next_token)
        .is_some()
    {
        let serial = pl.serial;
        let loading = pl.loading;
        let authed = pl.authed;
        content = content.child(
            row().w_full().center().py(10.0).child(pill_btn(
                "pl-more",
                if loading {
                    t("Loading…")
                } else {
                    t("Load more")
                },
                None,
                false,
                p,
                move |s: &mut AppState, _| {
                    if s.tab().playlist.loading {
                        return;
                    }
                    let Some(tok) = s
                        .tab_mut()
                        .playlist
                        .pager
                        .as_mut()
                        .and_then(innertube::PlaylistPager::take_next)
                    else {
                        return;
                    };
                    s.tab_mut().playlist.loading = true;
                    std::thread::spawn(move || {
                        let res = innertube::playlist_continue(&tok, authed);
                        dispatch(move |state, _| {
                            if let Some(tab) = state.tab_by_id_mut(tab_id) {
                                if tab.playlist.serial == serial {
                                    tab.playlist.loading = false;
                                    if let Ok((vids, next)) = res {
                                        innertube::append_unique_videos(
                                            &mut tab.playlist.videos,
                                            vids,
                                        );
                                        if let Some(pager) = &mut tab.playlist.pager {
                                            pager.advance(next);
                                        }
                                    }
                                }
                            }
                        });
                    });
                },
            )),
        );
    }

    content
}
