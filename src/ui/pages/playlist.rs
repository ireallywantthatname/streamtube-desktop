use super::super::cards::compact_video_row;
use super::super::state::AppState;
use super::super::widgets::{accent_btn, empty_state, icon_btn, pill_btn};
use super::super::{Pal, Route};
use crate::api::innertube;
use crate::downloads;
use crate::events::dispatch;
use crate::i18n::{t, tf};
use crate::store;
use rune::{El, ScrollSpec, Tx, col, row, text};

pub fn view(s: &AppState, width: f32, height: f32, p: Pal) -> El {
    let tab = s.tab();
    let tab_id = tab.id;
    let pl = &tab.playlist;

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
        return content.child(empty_state(t("Couldn't load playlist"), err, p));
    }

    let mut meta = vec![tf!("{0} videos", pl.videos.len())];
    if let Some(a) = &pl.author {
        if !a.is_empty() {
            meta.push(a.clone());
        }
    }

    let videos_all = pl.videos.clone();
    let videos_shuf = pl.videos.clone();
    let videos_dl = pl.videos.clone();
    let local_id = pl.local_id;

    let mut actions = row().gap(8.0).center_y();
    if !pl.videos.is_empty() {
        actions = actions
            .child(accent_btn("pl-play-all", t("Play all"), p, move |s: &mut AppState, tx: &mut Tx| {
                if let Some(first) = videos_all.first().cloned() {
                    s.player_mut().set_queue(videos_all.clone(), 0);
                    s.open_video(first, None, None, tx);
                }
            }))
            .child(pill_btn("pl-shuffle", t("Shuffle"), Some("shuffle"), false, p, move |s: &mut AppState, tx: &mut Tx| {
                if !videos_shuf.is_empty() {
                    let mut list = videos_shuf.clone();
                    let seed = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.subsec_nanos() as usize)
                        .unwrap_or(1);
                    let first_idx = seed % list.len();
                    list.swap(0, first_idx);
                    let first = list[0].clone();
                    s.player_mut().set_queue(list, 0);
                    s.open_video(first, None, None, tx);
                }
            }))
            .child(pill_btn("pl-dl-all", t("Download all"), Some("download"), false, p, move |_, _| {
                downloads::start_many(videos_dl.clone());
            }));
    }

    if let Some(lid) = local_id {
        actions = actions.child(pill_btn(
            "pl-delete-local",
            t("Delete playlist"),
            Some("trash-2"),
            false,
            p,
            move |s: &mut AppState, tx: &mut Tx| {
                store::playlist_delete(lid);
                s.push_toast(t("Playlist deleted"));
                s.navigate(Route::Library, tx);
            },
        ));
    }

    let mut header = col()
        .w_full()
        .padding(18.0)
        .gap(10.0)
        .radius(14.0)
        .fill(p.surface)
        .child(text(pl.title.as_str()).font(p.h1()).color(p.text))
        .child(text(meta.join(" · ")).font(p.small()).color(p.text2));

    if let Some(desc) = &pl.description {
        if !desc.is_empty() {
            header = header.child(text(desc.as_str()).font(p.body()).color(p.text2).wrap());
        }
    }
    header = header.child(actions);
    content = content.child(header);

    if pl.videos.is_empty() {
        content = content.child(empty_state(t("Empty playlist"), t("No videos in this playlist yet."), p));
    } else {
        let mut list = col().w_full().gap(6.0);
        for (i, v) in pl.videos.iter().enumerate() {
            let vid = v.id.clone();
            let active = s.player().video.as_ref().map(|cur| cur.id == v.id).unwrap_or(false);
            let mut item_row = row()
                .key(format!("pl-row-{i}-{}", v.id))
                .w_full()
                .gap(10.0)
                .center_y()
                .child(
                    text(format!("{}", i + 1))
                        .font(p.small())
                        .color(p.text2),
                )
                .child(compact_video_row(format!("pl-v-{i}-{}", v.id), v, active, p).grow(1.0));
            if let Some(lid) = local_id {
                item_row = item_row.child(icon_btn(
                    format!("pl-rm-{i}-{}", v.id),
                    "x",
                    t("Remove"),
                    p,
                    move |s: &mut AppState, _| {
                        store::playlist_remove(lid, &vid);
                        s.load_local_playlist(tab_id, lid);
                    },
                ));
            }
            list = list.child(item_row);
        }
        content = content.child(list);
    }

    if let Some(cont) = pl.continuation.clone() {
        let serial = pl.serial;
        let loading = pl.loading;
        content = content.child(
            row().w_full().center().py(10.0).child(pill_btn(
                "pl-more",
                if loading { t("Loading…") } else { t("Load more") },
                None,
                false,
                p,
                move |s: &mut AppState, _| {
                    if s.tab().playlist.loading {
                        return;
                    }
                    s.tab_mut().playlist.loading = true;
                    let tok = cont.clone();
                    std::thread::spawn(move || {
                        let res = innertube::browse_continue(&tok);
                        dispatch(move |state, _| {
                            if let Some(tab) = state.tab_by_id_mut(tab_id) {
                                if tab.playlist.serial == serial {
                                    tab.playlist.loading = false;
                                    if let Ok(np) = res {
                                        for item in np.items {
                                            if let crate::api::types::Item::Video(v) = item {
                                                tab.playlist.videos.push(v);
                                            }
                                        }
                                        tab.playlist.continuation = np.continuation;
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
