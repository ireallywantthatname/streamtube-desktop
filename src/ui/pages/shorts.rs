use crate::api::{auth, innertube};
use crate::events::dispatch;
use crate::i18n::t;
use crate::store;
use crate::ui::state::{AppState, Modal};
use crate::ui::{Pal, Route, widgets};
use rune::{Color, El, ScrollSpec, SurfaceFit, Tx, col, el, row, text};
use std::time::{Duration, Instant};

pub fn step(s: &mut AppState, delta: i32) {
    let tab_id = s.tab().id;
    let (next_video, need_more_at_end) = {
        let sh = &mut s.tab_mut().shorts;
        if sh.items.is_empty() {
            return;
        }
        let next_idx = if delta > 0 {
            (sh.index + 1).min(sh.items.len() - 1)
        } else {
            sh.index.saturating_sub(1)
        };
        if next_idx == sh.index {
            let need = delta > 0 && sh.token.is_some() && !sh.loading;
            (None, need)
        } else {
            sh.index = next_idx;
            sh.comments_open = false;
            sh.comments.clear();
            sh.comments_token = None;
            (sh.items.get(next_idx).cloned(), false)
        }
    };
    if need_more_at_end {
        s.load_shorts(tab_id, None);
        return;
    }
    if let Some(v) = next_video {
        let pid = s
            .tab()
            .player
            .as_ref()
            .map(|p| p.id)
            .unwrap_or(s.shared_player.id);
        if let Some(p) = s.player_by_id_mut(pid) {
            p.play(v, None);
        }
        s.enrich_short(tab_id);
    }
    let near_end = s.tab().shorts.index + 3 >= s.tab().shorts.items.len();
    if near_end && s.tab().shorts.token.is_some() && !s.tab().shorts.loading {
        s.load_shorts(tab_id, None);
    }
}

pub fn view(s: &AppState, width: f32, height: f32, p: Pal) -> El {
    let tab_id = s.tab().id;
    let sh = &s.tab().shorts;
    if sh.loading && sh.items.is_empty() {
        return widgets::empty_state(t("Loading Shorts…"), "", p);
    }
    if let Some(err) = &sh.error {
        let seed = sh.seed.clone();
        return col()
            .w_full()
            .py(48.0)
            .gap(12.0)
            .center()
            .child(text(t("Could not load Shorts")).font(p.title()).color(p.text))
            .child(text(err.as_str()).font(p.body()).color(p.danger))
            .child(widgets::accent_btn(
                "sh-retry",
                t("Retry"),
                p,
                move |s: &mut AppState, _| s.load_shorts(tab_id, seed.clone()),
            ));
    }
    let Some(cur) = sh.items.get(sh.index) else {
        return widgets::empty_state(t("No Shorts available"), "", p);
    };

    let card_h = (height - 48.0).clamp(420.0, 820.0);
    let card_w = (card_h * 9.0 / 16.0).clamp(240.0, 460.0);
    let pl = s.player();
    if !s.is_pip_player(pl.id) {
        pl.update_render_size(card_w, card_h, s.scale_factor);
    }
    let paused_or_eof = pl.paused || pl.eof;
    let v_dl = cur.clone();
    let v_watch = cur.clone();
    let vid_like = cur.id.clone();
    let vid_dis = cur.id.clone();
    let share_id = cur.id.clone();
    let share_title = cur.title.clone();
    let ch_id = cur.channel_id.clone();
    let ch_sub_id = cur.channel_id.clone();
    let ch_sub_name = cur.channel_name.clone();
    let ch_sub_av = cur.channel_avatar.clone();
    let subscribed = ch_id
        .as_deref()
        .is_some_and(|id| s.cached_sub_ids.contains(id));

    let stage = el()
        .key("shorts-stage")
        .size(card_w, card_h)
        .radius(16.0)
        .clip_rounded(16.0)
        .fill(Color::BLACK)
        .on_press(|s: &mut AppState| s.player_mut().toggle_pause())
        .on_wheel(|s: &mut AppState, w, _| {
            let now = Instant::now();
            let dir = {
                let sh = &mut s.tab_mut().shorts;
                if sh
                    .last_wheel
                    .is_some_and(|t| now.duration_since(t) > Duration::from_millis(260))
                {
                    sh.wheel_acc = 0.0;
                    sh.wheel_used = false;
                }
                sh.last_wheel = Some(now);
                if sh.wheel_used {
                    return true;
                }
                sh.wheel_acc += w.dy;
                if sh.wheel_acc >= 36.0 {
                    sh.wheel_acc = 0.0;
                    sh.wheel_used = true;
                    1
                } else if sh.wheel_acc <= -36.0 {
                    sh.wheel_acc = 0.0;
                    sh.wheel_used = true;
                    -1
                } else {
                    0
                }
            };
            if dir != 0 {
                step(s, dir);
            }
            true
        })
        .child(
            el().absolute(0.0, 0.0)
                .size(card_w, card_h)
                .native_surface(&pl.surface, SurfaceFit::Fill),
        )
        .child(
            col()
                .absolute(12.0, (card_h - 118.0).max(12.0))
                .w((card_w - 24.0).max(100.0))
                .max_h(106.0)
                .gap(4.0)
                .padding(10.0)
                .radius(10.0)
                .clip_rounded(10.0)
                .fill(Color::BLACK.alpha(0.56))
                .child(
                    text(cur.title.as_str())
                        .font(p.body_bold())
                        .color(Color::WHITE)
                        .wrap(),
                )
                .child(
                    text(cur.channel_name.as_str())
                        .font(p.small())
                        .color(Color::WHITE.alpha(0.85))
                        .truncate(),
                ),
        );

    let mut controls = col()
        .gap(10.0)
        .center()
        .child(widgets::icon_btn(
            "sh-prev",
            "arrow-up",
            t("Previous Short"),
            p,
            |s: &mut AppState, _| step(s, -1),
        ))
        .child(widgets::icon_btn(
            "sh-next",
            "arrow-down",
            t("Next Short"),
            p,
            |s: &mut AppState, _| step(s, 1),
        ))
        .child(widgets::icon_btn(
            "sh-play",
            if paused_or_eof {
                "play-fill"
            } else {
                "pause-fill"
            },
            t("Play / Pause"),
            p,
            |s: &mut AppState, _| s.player_mut().toggle_pause(),
        ))
        .child(widgets::icon_btn(
            "sh-like",
            if sh.liked == 1 {
                "thumbs-up-fill"
            } else {
                "thumbs-up"
            },
            t("Like"),
            p,
            move |s: &mut AppState, _| {
                if crate::incognito::active() {
                    s.push_toast(t("Ratings are paused in Incognito"));
                    return;
                }
                let next: i8 = if s.tab().shorts.liked == 1 { 0 } else { 1 };
                s.tab_mut().shorts.liked = next as i32;
                store::set_rating(&vid_like, next);
                if auth::signed_in() {
                    let id = vid_like.clone();
                    let kind = if next == 1 { "like" } else { "removelike" };
                    std::thread::spawn(move || {
                        let _ = auth::like(&id, kind);
                    });
                }
            },
        ))
        .child(widgets::icon_btn(
            "sh-dislike",
            if sh.liked == -1 {
                "thumbs-down-fill"
            } else {
                "thumbs-down"
            },
            t("Dislike"),
            p,
            move |s: &mut AppState, _| {
                if crate::incognito::active() {
                    s.push_toast(t("Ratings are paused in Incognito"));
                    return;
                }
                let next: i8 = if s.tab().shorts.liked == -1 { 0 } else { -1 };
                s.tab_mut().shorts.liked = next as i32;
                store::set_rating(&vid_dis, next);
                if auth::signed_in() {
                    let id = vid_dis.clone();
                    let kind = if next == -1 { "dislike" } else { "removelike" };
                    std::thread::spawn(move || {
                        let _ = auth::like(&id, kind);
                    });
                }
            },
        ))
        .child(widgets::icon_btn(
            "sh-comments",
            "message-square",
            t("Comments"),
            p,
            move |s: &mut AppState, _| {
                let open = !s.tab().shorts.comments_open;
                s.tab_mut().shorts.comments_open = open;
                if open && s.tab().shorts.comments.is_empty() {
                    if let Some(tok) = s.tab().shorts.comments_token.clone() {
                        let serial = s.tab().shorts.serial;
                        std::thread::spawn(move || {
                            if let Ok(page) = innertube::comments(&tok) {
                                dispatch(move |state, _| {
                                    if let Some(tab) = state.tab_by_id_mut(tab_id) {
                                        if tab.shorts.serial == serial {
                                            tab.shorts.comments = page.comments;
                                        }
                                    }
                                });
                            }
                        });
                    }
                }
            },
        ))
        .child(widgets::icon_btn(
            "sh-share",
            "share-2",
            t("Share"),
            p,
            move |s: &mut AppState, _| {
                s.modal = Some(Modal::Share {
                    id: share_id.clone(),
                    title: share_title.clone(),
                    time: 0.0,
                });
            },
        ))
        .child(widgets::icon_btn(
            "sh-dl",
            "download",
            t("Download"),
            p,
            move |s: &mut AppState, _| crate::ui::cards::open_download_modal(s, v_dl.clone()),
        ))
        .child(widgets::icon_btn(
            "sh-watch",
            "external-link",
            t("Open in regular player"),
            p,
            move |s: &mut AppState, tx: &mut Tx| {
                s.navigate(
                    Route::Watch {
                        id: v_watch.id.clone(),
                        playlist: None,
                        start: Some(s.player().time),
                    },
                    tx,
                );
            },
        ));

    if let Some(cid) = ch_sub_id {
        let cid_nav = cid.clone();
        controls = controls
            .child(widgets::icon_btn(
                "sh-sub",
                if subscribed { "bell" } else { "user-plus" },
                if subscribed {
                    t("Subscribed")
                } else {
                    t("Subscribe")
                },
                p,
                move |s: &mut AppState, _| {
                    if crate::incognito::active() {
                        s.push_toast(t("Subscriptions are paused in Incognito"));
                        return;
                    }
                    let on = !store::is_subscribed(&cid);
                    if on {
                        store::subscribe(&cid, &ch_sub_name, ch_sub_av.as_deref());
                        s.push_toast(t("Subscribed"));
                    } else {
                        store::unsubscribe(&cid);
                        s.push_toast(t("Unsubscribed"));
                    }
                    s.refresh_store_caches();
                    if auth::signed_in() {
                        let id = cid.clone();
                        std::thread::spawn(move || {
                            let _ = auth::subscribe(&id, on);
                        });
                    }
                },
            ))
            .child(widgets::icon_btn(
                "sh-chan",
                "circle-user",
                t("Channel"),
                p,
                move |s: &mut AppState, tx: &mut Tx| {
                    s.navigate(Route::Channel(cid_nav.clone()), tx);
                },
            ));
    }

    let mut page = row()
        .key("shorts-page")
        .size(width, height)
        .center()
        .gap(20.0)
        .child(stage)
        .child(controls);

    if sh.comments_open && width >= 760.0 {
        let mut drawer = col()
            .key("sh-comments-drawer")
            .size(320.0, card_h)
            .padding(14.0)
            .gap(10.0)
            .radius(14.0)
            .fill(p.surface)
            .border(1.0, p.border)
            .scroll(ScrollSpec::default())
            .child(text(t("Comments")).font(p.title()).color(p.text));
        if sh.comments.is_empty() {
            drawer = drawer.child(
                text(t("No comments loaded."))
                    .font(p.small())
                    .color(p.text2),
            );
        } else {
            for (i, cm) in sh.comments.iter().enumerate() {
                drawer = drawer.child(
                    col()
                        .key(format!("sh-cm-{i}-{}", cm.id))
                        .w_full()
                        .gap(3.0)
                        .child(
                            text(cm.author.as_str())
                                .font(p.font(12.0, 600.0))
                                .color(p.text2),
                        )
                        .child(text(cm.text.as_str()).font(p.small()).color(p.text).wrap()),
                );
            }
        }
        page = page.child(drawer);
    }

    page
}
