use crate::api::{auth, innertube, web};
use crate::api::json::{compact_number, format_duration, parse_count};
use crate::api::services::compact_count;
use crate::api::types::{ChatRole, Comment, Item};
use crate::events::dispatch;
use crate::i18n::{t, tf};
use crate::player::view::player_view;
use crate::store;
use crate::ui::cards::{
    compact_video_row, compact_video_row_with_press, open_download_modal, playlist_card,
};
use crate::ui::image_cache::url_pixels;
use crate::ui::state::{AppState, CommentSort, Modal, WatchSidePanel};
use crate::ui::{Pal, Route, icon, transcript_menu, widgets};
use rune::{Color, Cursor, El, ScrollSpec, SurfaceFit, TextEdit, Tx, col, el, row, text, text_input};
use std::time::Instant;

pub fn view(s: &AppState, width: f32, height: f32, p: Pal) -> El {
    let tab = s.tab();
    let tab_id = tab.id;
    let settings = store::settings_snapshot();

    let side_w = if width >= 1060.0 { 390.0 } else { 0.0 };
    let pad = 20.0;
    let main_w = if s.theater || side_w == 0.0 {
        (width - pad * 2.0).max(360.0)
    } else {
        (width - side_w - pad * 3.0).max(480.0)
    };
    let player_w = if s.theater { width } else { main_w };
    let player_h = if s.theater {
        if settings.theater_full_height {
            (height * 0.82).clamp(320.0, 900.0)
        } else {
            (width * 9.0 / 16.0).clamp(320.0, height * 0.75)
        }
    } else {
        (player_w * 9.0 / 16.0).clamp(240.0, height * 0.72)
    };

    let player_el = player_view(s, player_w, player_h, p, false);

    let details = details_section(s, tab_id, main_w, p);
    let side = side_panel_view(s, tab_id, if side_w > 0.0 { side_w } else { main_w }, p);

    let mut page = col()
        .key("watch-page")
        .size(width, height)
        .scroll(ScrollSpec::default());

    if s.theater {
        page = page.child(player_el);
        if side_w > 0.0 {
            let below_main_w = (width - side_w - pad * 3.0).max(400.0);
            page = page.child(
                row()
                    .w(width)
                    .padding(pad)
                    .gap(pad)
                    .child(details_section(s, tab_id, below_main_w, p))
                    .child(side),
            );
        } else {
            page = page.child(
                col()
                    .w(width)
                    .padding(pad)
                    .gap(16.0)
                    .child(details)
                    .child(side),
            );
        }
    } else if side_w > 0.0 {
        page = page.child(
            row()
                .w(width)
                .padding(pad)
                .gap(pad)
                .child(col().w(main_w).gap(14.0).child(player_el).child(details))
                .child(side),
        );
    } else {
        page = page.child(
            col()
                .w(width)
                .padding(pad)
                .gap(14.0)
                .child(player_el)
                .child(details)
                .child(side),
        );
    }

    page
}

fn details_section(s: &AppState, tab_id: u64, width: f32, p: Pal) -> El {
    let watch = &s.tab().watch;
    let pl = s.player();
    let settings = store::settings_snapshot();
    let pl_matches = pl.video.as_ref().is_some_and(|v| v.id == watch.video_id);
    let matching_video = pl.video.as_ref().filter(|v| v.id == watch.video_id);

    if let Some(err) = &watch.error {
        if watch.info.is_none() {
            let vid = watch.video_id.clone();
            return col()
                .w(width)
                .py(24.0)
                .gap(10.0)
                .center()
                .child(text(t("Couldn't load video details")).font(p.title()).color(p.text))
                .child(text(err.as_str()).font(p.small()).color(p.danger))
                .child(widgets::accent_btn(
                    "w-retry",
                    t("Retry"),
                    p,
                    move |s: &mut AppState, _| {
                        s.load_watch(tab_id, vid.clone(), None, None);
                    },
                ));
        }
    }

    let title = watch
        .info
        .as_ref()
        .map(|i| i.title.as_str())
        .or_else(|| matching_video.map(|v| v.title.as_str()))
        .unwrap_or(if watch.loading { t("Loading…") } else { "" });
    let channel_name = watch
        .info
        .as_ref()
        .map(|i| i.channel.name.as_str())
        .or_else(|| matching_video.map(|v| v.channel_name.as_str()))
        .unwrap_or("");
    let channel_id = watch
        .info
        .as_ref()
        .map(|i| i.channel.id.clone())
        .or_else(|| pl_matches.then(|| pl.channel_id.clone()).flatten())
        .unwrap_or_default();
    let channel_avatar = watch
        .info
        .as_ref()
        .and_then(|i| i.channel.avatar.clone())
        .or_else(|| matching_video.and_then(|v| v.channel_avatar.clone()));
    let subs_text = if settings.hide_subscriber_counts {
        ""
    } else {
        watch
            .info
            .as_ref()
            .and_then(|i| i.channel.subscribers_text.as_deref())
            .unwrap_or("")
    };

    let mut av = el()
        .size(40.0, 40.0)
        .radius(20.0)
        .clip_rounded(20.0)
        .fill(p.surface2);
    if let Some(url) = &channel_avatar {
        if let Some(px) = url_pixels(url) {
            av = av.pixels_fit(&px, SurfaceFit::Fill);
        }
    }

    let ch_nav = channel_id.clone();
    let ch_sub_id = channel_id.clone();
    let ch_sub_name = channel_name.to_string();
    let ch_sub_av = channel_avatar.clone();
    let subscribed = !channel_id.is_empty() && s.cached_sub_ids.contains(&channel_id);

    let like_label = watch
        .info
        .as_ref()
        .and_then(|i| i.likes_text.clone())
        .or_else(|| watch.votes.as_ref().map(|v| compact_count(v.likes)))
        .unwrap_or_else(|| t("Like").into());
    let dislike_label = watch
        .votes
        .as_ref()
        .map(|v| compact_count(v.dislikes))
        .unwrap_or_else(|| t("Dislike").into());

    let vid_id = watch.video_id.clone();
    let vid_like = vid_id.clone();
    let vid_dis = vid_id.clone();
    let cur_video = matching_video
        .cloned()
        .unwrap_or_else(|| crate::api::types::VideoItem {
            id: vid_id.clone(),
            title: title.to_string(),
            channel_name: channel_name.to_string(),
            channel_id: (!channel_id.is_empty()).then_some(channel_id.clone()),
            channel_avatar: channel_avatar.clone(),
            thumbnail: innertube::default_thumb(&vid_id),
            ..Default::default()
        });
    let v_save = cur_video.clone();
    let v_dl = cur_video.clone();
    let v_tr = cur_video.clone();
    let tr_tracks = if pl_matches {
        pl.streams
            .as_ref()
            .map(|st| st.captions.clone())
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let share_id = vid_id.clone();
    let share_title = title.to_string();
    let share_time = if pl_matches { pl.time } else { 0.0 };

    let actions = row()
        .gap(8.0)
        .flex_wrap()
        .center_y()
        .child(widgets::pill_btn(
            "w-like",
            like_label,
            Some(if watch.liked == 1 {
                "thumbs-up-fill"
            } else {
                "thumbs-up"
            }),
            watch.liked == 1,
            p,
            move |s: &mut AppState, _| {
                if crate::incognito::active() {
                    s.push_toast(t("Ratings are paused in Incognito"));
                    return;
                }
                let next: i8 = if s.tab().watch.liked == 1 { 0 } else { 1 };
                s.tab_mut().watch.liked = next as i32;
                store::set_rating(&vid_like, next);
                if auth::signed_in() {
                    let id = vid_like.clone();
                    let kind = if next == 1 { "like" } else { "removelike" };
                    std::thread::spawn(move || {
                        if let Err(e) = auth::like(&id, kind) {
                            let msg = e.to_string();
                            dispatch(move |state, _| state.push_toast(msg));
                        }
                    });
                }
            },
        ))
        .child(widgets::pill_btn(
            "w-dislike",
            dislike_label,
            Some(if watch.liked == -1 {
                "thumbs-down-fill"
            } else {
                "thumbs-down"
            }),
            watch.liked == -1,
            p,
            move |s: &mut AppState, _| {
                if crate::incognito::active() {
                    s.push_toast(t("Ratings are paused in Incognito"));
                    return;
                }
                let next: i8 = if s.tab().watch.liked == -1 { 0 } else { -1 };
                s.tab_mut().watch.liked = next as i32;
                store::set_rating(&vid_dis, next);
                if auth::signed_in() {
                    let id = vid_dis.clone();
                    let kind = if next == -1 { "dislike" } else { "removelike" };
                    std::thread::spawn(move || {
                        if let Err(e) = auth::like(&id, kind) {
                            let msg = e.to_string();
                            dispatch(move |state, _| state.push_toast(msg));
                        }
                    });
                }
            },
        ))
        .child(widgets::pill_btn(
            "w-share",
            t("Share"),
            Some("share-2"),
            false,
            p,
            move |s: &mut AppState, _| {
                s.modal = Some(Modal::Share {
                    id: share_id.clone(),
                    title: share_title.clone(),
                    time: share_time,
                });
            },
        ))
        .child(widgets::pill_btn(
            "w-dl",
            t("Download"),
            Some("download"),
            false,
            p,
            move |s: &mut AppState, _| {
                open_download_modal(s, v_dl.clone());
            },
        ))
        .child(widgets::pill_btn(
            "w-tr",
            t("Transcript"),
            Some("captions"),
            false,
            p,
            move |s: &mut AppState, _| {
                if tr_tracks.iter().any(|c| c.json3_url.is_some()) {
                    transcript_menu::open_picker(s, v_tr.clone(), tr_tracks.clone());
                } else {
                    transcript_menu::open_for_video(s, v_tr.clone(), None);
                }
            },
        ))
        .child(widgets::pill_btn(
            "w-save",
            t("Save"),
            Some("bookmark-plus"),
            false,
            p,
            move |s: &mut AppState, _| {
                s.open_save_to_playlist(v_save.clone());
            },
        ));

    let channel_bar = row()
        .w_full()
        .flex_wrap()
        .justify_between()
        .center_y()
        .gap(12.0)
        .child(
            row()
                .gap(12.0)
                .center_y()
                .child(
                    row()
                        .gap(10.0)
                        .center_y()
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut AppState, tx: &mut Tx| {
                            if !ch_nav.is_empty() {
                                s.navigate(Route::Channel(ch_nav.clone()), tx);
                            }
                        })
                        .child(av)
                        .child(
                            col()
                                .gap(2.0)
                                .child(text(channel_name).font(p.body_bold()).color(p.text))
                                .child(text(subs_text).font(p.caption()).color(p.text2)),
                        ),
                )
                .child(widgets::pill_btn(
                    "w-sub",
                    if subscribed {
                        t("Subscribed")
                    } else {
                        t("Subscribe")
                    },
                    Some(if subscribed { "bell" } else { "user-plus" }),
                    !subscribed,
                    p,
                    move |s: &mut AppState, _| {
                        if ch_sub_id.is_empty() {
                            return;
                        }
                        if crate::incognito::active() {
                            s.push_toast(t("Subscriptions are paused in Incognito"));
                            return;
                        }
                        let on = !store::is_subscribed(&ch_sub_id);
                        if on {
                            store::subscribe(&ch_sub_id, &ch_sub_name, ch_sub_av.as_deref());
                        } else {
                            store::unsubscribe(&ch_sub_id);
                        }
                        s.tab_mut().watch.subscribed = on;
                        s.refresh_store_caches();
                        if auth::signed_in() {
                            let id = ch_sub_id.clone();
                            std::thread::spawn(move || {
                                let _ = auth::subscribe(&id, on);
                            });
                        }
                    },
                )),
        )
        .child(actions);

    let mut sec = col()
        .w(width)
        .gap(12.0)
        .child(text(title).font(p.heading()).color(p.text).wrap())
        .child(channel_bar);

    if !settings.hide_description {
        if let Some(info) = &watch.info {
            let mut meta_parts = Vec::new();
            if !settings.hide_view_counts && !info.views_text.is_empty() {
                meta_parts.push(info.views_text.as_str());
            }
            if !info.date_text.is_empty() {
                meta_parts.push(info.date_text.as_str());
            }
            let meta = meta_parts.join("  ·  ");
            let desc_text = if watch.desc_expanded || info.description.len() <= 240 {
                info.description.clone()
            } else {
                let mut end = 240;
                while !info.description.is_char_boundary(end) && end > 0 {
                    end -= 1;
                }
                format!("{}…", &info.description[..end])
            };
            let mut desc_box = col()
                .key("w-desc")
                .w_full()
                .padding(14.0)
                .gap(8.0)
                .radius(12.0)
                .fill(p.surface)
                .child(text(meta).font(p.body_bold()).color(p.text))
                .child(text(desc_text).font(p.body()).color(p.text).wrap());
            if watch.desc_expanded && !info.description_links.is_empty() {
                let mut links_row = row().w_full().gap(6.0).flex_wrap();
                for (li, dl) in info.description_links.iter().take(12).enumerate() {
                    let u = dl.url.clone();
                    let label = info
                        .description
                        .get(dl.range.clone())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or(&dl.url)
                        .to_string();
                    links_row = links_row.child(widgets::pill_btn(
                        format!("w-dlink-{li}"),
                        label,
                        Some("external-link"),
                        false,
                        p,
                        move |s: &mut AppState, tx: &mut Tx| {
                            if let Some(route) = crate::ui::app::route_from_link(&u) {
                                s.navigate(route, tx);
                            } else {
                                crate::ui::open_web(&u);
                            }
                        },
                    ));
                }
                desc_box = desc_box.child(links_row);
            }
            if info.description.len() > 240 {
                desc_box = desc_box.child(
                    el().cursor(Cursor::Pointer)
                        .on_press(|s: &mut AppState| {
                            s.tab_mut().watch.desc_expanded = !s.tab().watch.desc_expanded;
                        })
                        .child(
                            text(if watch.desc_expanded {
                                t("Show less")
                            } else {
                                t("Show more")
                            })
                            .font(p.body_bold())
                            .color(p.text),
                        ),
                );
            }
            if pl_matches && !pl.chapters.is_empty() && !settings.hide_chapters {
                desc_box = desc_box.child(row().pt(4.0).child(widgets::pill_btn(
                    "w-view-chapters",
                    t("View all chapters"),
                    Some("list-video"),
                    watch.side_panel == WatchSidePanel::Chapters,
                    p,
                    |s: &mut AppState, _| {
                        s.tab_mut().watch.side_panel = WatchSidePanel::Chapters;
                    },
                )));
            }
            sec = sec.child(desc_box);
        } else if let Some(stream_desc) = pl_matches
            .then_some(pl.streams.as_ref())
            .flatten()
            .map(|st| st.description.as_str())
            .filter(|d| !d.is_empty())
        {
            sec = sec.child(
                col()
                    .key("w-desc-fallback")
                    .w_full()
                    .padding(14.0)
                    .radius(12.0)
                    .fill(p.surface)
                    .child(text(stream_desc).font(p.body()).color(p.text2).wrap()),
            );
        }
    }

    if !settings.hide_comments {
        sec = sec.child(comments_section(s, tab_id, p));
    }

    sec
}

fn comments_section(s: &AppState, tab_id: u64, p: Pal) -> El {
    let watch = &s.tab().watch;
    let count = watch.comments_count.as_deref().unwrap_or("");
    let header_title = if count.is_empty() {
        t("Comments").to_string()
    } else {
        format!("{} · {count}", t("Comments"))
    };

    let mut box_col = col().key("w-comments").w_full().gap(12.0).pt(8.0).child(
        row()
            .w_full()
            .gap(12.0)
            .center_y()
            .child(text(header_title).font(p.title()).color(p.text))
            .child(widgets::pill_btn(
                "cs-top",
                t("Top"),
                None,
                watch.comment_sort == CommentSort::Top,
                p,
                move |s: &mut AppState, _| {
                    s.tab_mut().watch.comment_sort = CommentSort::Top;
                    let tok = s
                        .tab()
                        .watch
                        .sort_top_token
                        .clone()
                        .or_else(|| s.tab().watch.info.as_ref().and_then(|i| i.comments_sort.0.clone()));
                    if let Some(tok) = tok {
                        s.load_comments(tab_id, tok, true);
                    }
                },
            ))
            .child(widgets::pill_btn(
                "cs-new",
                t("Newest"),
                None,
                watch.comment_sort == CommentSort::Newest,
                p,
                move |s: &mut AppState, _| {
                    s.tab_mut().watch.comment_sort = CommentSort::Newest;
                    let tok = s
                        .tab()
                        .watch
                        .sort_new_token
                        .clone()
                        .or_else(|| s.tab().watch.info.as_ref().and_then(|i| i.comments_sort.1.clone()));
                    if let Some(tok) = tok {
                        s.load_comments(tab_id, tok, true);
                    }
                },
            ))
            .child(widgets::pill_btn(
                "cs-timed",
                t("Timed"),
                None,
                watch.comment_sort == CommentSort::Timed,
                p,
                |s: &mut AppState, _| {
                    s.tab_mut().watch.comment_sort = CommentSort::Timed;
                },
            )),
    );

    if let (Some(create_params), Some(account)) = (
        watch.comment_create_params.clone(),
        watch
            .comment_account
            .clone()
            .filter(|acc| web::is_current_session(acc)),
    ) {
        let p2 = create_params.clone();
        let a2 = account.clone();
        box_col = box_col.child(
            row()
                .w_full()
                .gap(8.0)
                .child(
                    text_input(&watch.comment_draft, p.body())
                        .key("cm-draft")
                        .label(t("Add a comment"))
                        .grow(1.0)
                        .h(36.0)
                        .px(12.0)
                        .radius(8.0)
                        .fill(p.surface)
                        .border(1.0, p.border)
                        .color(p.text)
                        .single_line()
                        .placeholder(t("Add a comment…"), p.text3)
                        .on_edit(|s: &mut AppState| &mut s.tab_mut().watch.comment_draft)
                        .on_submit(move |s: &mut AppState, _| {
                            submit_comment(s, tab_id, a2.clone(), p2.clone());
                        }),
                )
                .child(widgets::accent_btn(
                    "cm-post",
                    t("Comment"),
                    p,
                    move |s: &mut AppState, _| {
                        submit_comment(s, tab_id, account.clone(), create_params.clone());
                    },
                )),
        );
    }

    if watch.comments_loading && watch.comments.is_empty() {
        box_col = box_col.child(text(t("Loading comments…")).font(p.body()).color(p.text2));
        return box_col;
    }

    let ordered: Vec<&Comment> = if watch.comment_sort == CommentSort::Timed {
        let mut timed: Vec<(u64, &Comment)> = watch
            .comments
            .iter()
            .filter_map(|c| first_timestamp_secs(&c.text).map(|t| (t, c)))
            .collect();
        timed.sort_by_key(|(t, _)| *t);
        timed.into_iter().map(|(_, c)| c).collect()
    } else {
        watch.comments.iter().collect()
    };

    for (i, comment) in ordered.into_iter().enumerate() {
        box_col = box_col.child(comment_row(s, tab_id, i, comment, false, p));
        if watch.replies_open.contains(&comment.id) {
            if let Some(reps) = watch.replies.get(&comment.id) {
                for (ri, rep) in reps.iter().enumerate() {
                    box_col = box_col.child(
                        el().pl(44.0)
                            .child(comment_row(s, tab_id, ri, rep, true, p)),
                    );
                }
            }
            if let Some(Some(more_tok)) = watch.replies_tokens.get(&comment.id).cloned() {
                let cid = comment.id.clone();
                box_col = box_col.child(el().pl(44.0).child(widgets::pill_btn(
                    format!("rep-more-{cid}"),
                    t("More replies"),
                    None,
                    false,
                    p,
                    move |s: &mut AppState, _| {
                        s.load_comment_replies(tab_id, cid.clone(), more_tok.clone());
                    },
                )));
            }
        }
    }

    if let Some(next_tok) = watch.comments_token.clone() {
        box_col = box_col.child(row().py(8.0).child(widgets::pill_btn(
            "cm-more",
            if watch.comments_loading {
                t("Loading…")
            } else {
                t("Load more comments")
            },
            None,
            false,
            p,
            move |s: &mut AppState, _| s.load_comments(tab_id, next_tok.clone(), false),
        )));
    }

    box_col
}

fn comment_row(s: &AppState, tab_id: u64, idx: usize, cm: &Comment, is_reply: bool, p: Pal) -> El {
    let mut av = el()
        .size(32.0, 32.0)
        .radius(16.0)
        .clip_rounded(16.0)
        .fill(p.surface2);
    if let Some(url) = &cm.author_avatar {
        if let Some(px) = url_pixels(url) {
            av = av.pixels_fit(&px, SurfaceFit::Fill);
        }
    }
    let mut author_el = el().child(
        text(cm.author.as_str())
            .font(p.font(12.5, 600.0))
            .color(if cm.is_creator { p.accent } else { p.text }),
    );
    if let Some(aid) = cm.author_id.clone().filter(|id| !id.is_empty()) {
        author_el = author_el
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut AppState, tx: &mut Tx| {
                s.navigate(Route::Channel(aid.clone()), tx);
            });
    }
    let mut author_row = row().gap(6.0).center_y().child(author_el);
    if cm.is_verified {
        author_row = author_row.child(icon("check", 12.0, p.text2));
    }
    if cm.is_pinned {
        author_row = author_row.child(widgets::badge(t("Pinned"), p.surface2, p.text2, p));
    }
    if cm.hearted {
        author_row = author_row.child(widgets::badge("♥", p.accent.alpha(0.2), p.accent, p));
    }
    author_row = author_row.child(text(cm.published.as_str()).font(p.caption()).color(p.text2));

    let mut body = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(4.0)
        .child(author_row)
        .child(text(cm.text.as_str()).font(p.body()).color(p.text).wrap());

    if let Some((img_url, aspect_ratio)) = &cm.image {
        let w = 180.0;
        let h = (w / aspect_ratio.max(0.4)).clamp(48.0, 220.0);
        let mut img_box = el()
            .size(w, h)
            .radius(8.0)
            .clip_rounded(8.0)
            .fill(p.surface);
        if let Some(px) = url_pixels(img_url) {
            img_box = img_box.pixels_fit(&px, SurfaceFit::Fit);
        }
        body = body.child(img_box);
    }

    if !cm.emojis.is_empty() {
        let mut em_row = row().gap(4.0).flex_wrap().center_y();
        for (ei, (_code, url)) in cm.emojis.iter().take(12).enumerate() {
            if let Some(px) = url_pixels(url) {
                em_row = em_row.child(
                    el().key(format!("cm-em-{idx}-{ei}"))
                        .size(18.0, 18.0)
                        .pixels_fit(&px, SurfaceFit::Fit),
                );
            }
        }
        body = body.child(em_row);
    }

    let mut meta = row().gap(12.0).center_y();
    let active_account = s
        .tab()
        .watch
        .comment_account
        .clone()
        .filter(|acc| web::is_current_session(acc));
    let can_react = active_account.is_some()
        && (!cm.actions.like.is_empty() || !cm.actions.unlike.is_empty());
    if can_react {
        let cid_react = cm.id.clone();
        let like_acts = cm.actions.like.clone();
        let unlike_acts = cm.actions.unlike.clone();
        let liked = cm.actions.liked;
        let acc_react = active_account.clone().unwrap();
        meta = meta.child(
            row()
                .gap(4.0)
                .center_y()
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut AppState| {
                    let target_liked = !liked;
                    let actions = if target_liked {
                        like_acts.clone()
                    } else {
                        unlike_acts.clone()
                    };
                    if actions.is_empty() {
                        return;
                    }
                    toggle_comment_like_local(s, &cid_react, target_liked);
                    let acc = acc_react.clone();
                    let cid_err = cid_react.clone();
                    std::thread::spawn(move || {
                        if let Err(e) = innertube::react_to_comment(&acc, &actions) {
                            let err = e.to_string();
                            dispatch(move |state, _| {
                                toggle_comment_like_local(state, &cid_err, !target_liked);
                                state.push_toast(err);
                            });
                        }
                    });
                })
                .child(icon(
                    if liked { "thumbs-up-fill" } else { "thumbs-up" },
                    13.0,
                    if liked { p.accent } else { p.text2 },
                ))
                .child(
                    text(cm.likes.as_str())
                        .font(p.caption())
                        .color(if liked { p.accent } else { p.text2 }),
                ),
        );
    } else if !cm.likes.is_empty() {
        meta = meta.child(
            row()
                .gap(4.0)
                .center_y()
                .child(icon("thumbs-up", 13.0, p.text2))
                .child(text(cm.likes.as_str()).font(p.caption()).color(p.text2)),
        );
    }
    if let (Some(reply_params), Some(_)) = (cm.actions.reply.clone(), active_account.as_ref()) {
        let cid_rep = cm.id.clone();
        meta = meta.child(
            el().cursor(Cursor::Pointer)
                .on_press(move |s: &mut AppState| {
                    let cur = s.tab().watch.reply_target.as_ref().map(|(id, _)| id.as_str());
                    if cur == Some(cid_rep.as_str()) {
                        s.tab_mut().watch.reply_target = None;
                    } else {
                        s.tab_mut().watch.reply_target =
                            Some((cid_rep.clone(), reply_params.clone()));
                        s.tab_mut().watch.reply_draft = TextEdit::new("");
                    }
                })
                .child(text(t("Reply")).font(p.caption()).color(p.text2)),
        );
    }
    if !is_reply {
        if let Some(rep_tok) = cm.replies_token.clone() {
            let cid = cm.id.clone();
            let opened = s.tab().watch.replies_open.contains(&cid);
            let lbl = if opened {
                t("Hide replies").to_string()
            } else if !cm.reply_count.is_empty() {
                format!("{} ({})", t("Replies"), cm.reply_count)
            } else {
                t("View replies").to_string()
            };
            meta = meta.child(
                el().cursor(Cursor::Pointer)
                    .on_press(move |s: &mut AppState| {
                        if s.tab().watch.replies_open.contains(&cid) {
                            s.tab_mut().watch.replies_open.remove(&cid);
                        } else if s.tab().watch.replies.contains_key(&cid) {
                            s.tab_mut().watch.replies_open.insert(cid.clone());
                        } else {
                            s.load_comment_replies(tab_id, cid.clone(), rep_tok.clone());
                        }
                    })
                    .child(text(lbl).font(p.caption()).color(p.link)),
            );
        }
    }
    body = body.child(meta);
    if let Some((target_id, params)) = s.tab().watch.reply_target.clone() {
        if target_id == cm.id {
            if let Some(acc) = active_account {
                let p2 = params.clone();
                let a2 = acc.clone();
                body = body.child(
                    row()
                        .w_full()
                        .gap(6.0)
                        .pt(4.0)
                        .child(
                            text_input(&s.tab().watch.reply_draft, p.small())
                                .key(format!("rep-draft-{}", cm.id))
                                .label(t("Reply"))
                                .grow(1.0)
                                .h(32.0)
                                .px(10.0)
                                .radius(8.0)
                                .fill(p.surface)
                                .border(1.0, p.border)
                                .color(p.text)
                                .single_line()
                                .placeholder(t("Write a reply…"), p.text3)
                                .on_edit(|s: &mut AppState| &mut s.tab_mut().watch.reply_draft)
                                .on_submit(move |s: &mut AppState, _| {
                                    submit_reply(s, a2.clone(), p2.clone());
                                }),
                        )
                        .child(widgets::accent_btn(
                            format!("rep-send-{}", cm.id),
                            t("Reply"),
                            p,
                            move |s: &mut AppState, _| {
                                submit_reply(s, acc.clone(), params.clone());
                            },
                        )),
                );
            }
        }
    }

    row()
        .key(format!("cm-{}-{idx}-{}", is_reply as u8, cm.id))
        .w_full()
        .gap(10.0)
        .child(av)
        .child(body)
}

fn send_chat_message(s: &mut AppState, ch_id: String, vid_id: String) {
    let msg = s.tab().watch.chat_draft.text.trim().to_string();
    if msg.is_empty() || ch_id.is_empty() {
        return;
    }
    s.tab_mut().watch.chat_draft = TextEdit::new("");
    std::thread::spawn(move || {
        if let Err(e) = auth::send_live_chat(&ch_id, &vid_id, &msg) {
            let err = e.to_string();
            dispatch(move |state, _| state.push_toast(err));
        }
    });
}

fn side_panel_view(s: &AppState, tab_id: u64, width: f32, p: Pal) -> El {
    let watch = &s.tab().watch;
    let pl = s.player();
    let settings = store::settings_snapshot();
    let pl_matches = pl.video.as_ref().is_some_and(|v| v.id == watch.video_id);

    let mut tabs_row = row().w_full().gap(6.0);
    tabs_row = tabs_row.child(widgets::pill_btn(
        "sp-upnext",
        t("Up next"),
        None,
        watch.side_panel == WatchSidePanel::UpNext,
        p,
        |s: &mut AppState, _| s.tab_mut().watch.side_panel = WatchSidePanel::UpNext,
    ));
    if pl_matches && !pl.chapters.is_empty() && !settings.hide_chapters {
        tabs_row = tabs_row.child(widgets::pill_btn(
            "sp-chapters",
            t("Chapters"),
            None,
            watch.side_panel == WatchSidePanel::Chapters,
            p,
            |s: &mut AppState, _| s.tab_mut().watch.side_panel = WatchSidePanel::Chapters,
        ));
    }
    if watch.info.as_ref().and_then(|i| i.live_chat.as_ref()).is_some() {
        tabs_row = tabs_row.child(widgets::pill_btn(
            "sp-chat",
            t("Live chat"),
            None,
            watch.side_panel == WatchSidePanel::LiveChat,
            p,
            |s: &mut AppState, _| s.tab_mut().watch.side_panel = WatchSidePanel::LiveChat,
        ));
    }

    let mut side = col().key("watch-side").w(width).gap(10.0).child(tabs_row);

    match watch.side_panel {
        WatchSidePanel::Chapters => {
            if pl_matches {
                for (i, ch) in pl.chapters.iter().enumerate() {
                    let start = ch.start;
                    let active = pl
                        .current_chapter()
                        .is_some_and(|c| (c.start - start).abs() < 0.5);
                    let mut ch_row = row()
                        .key(format!("ch-{i}"))
                        .w_full()
                        .padding(10.0)
                        .gap(10.0)
                        .center_y()
                        .radius(10.0)
                        .fill(if active { p.surface2 } else { p.surface })
                        .hover(p.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut AppState| s.player_mut().seek_to(start));
                    if let Some(thumb) = &ch.thumbnail {
                        if let Some(px) = url_pixels(thumb) {
                            ch_row = ch_row.child(
                                el().size(64.0, 36.0)
                                    .radius(6.0)
                                    .clip_rounded(6.0)
                                    .pixels_fit(&px, SurfaceFit::Fill),
                            );
                        }
                    }
                    side = side.child(
                        ch_row
                            .child(widgets::badge(
                                format_duration(start as u64),
                                p.accent.alpha(0.2),
                                p.accent,
                                p,
                            ))
                            .child(text(ch.title.as_str()).font(p.body()).color(p.text).wrap()),
                    );
                }
            }
        }
        WatchSidePanel::LiveChat => {
            if let Some((top_tok, all_tok)) = watch.info.as_ref().and_then(|i| i.live_chat.clone()) {
                let mut chat_hdr = row().w_full().gap(6.0).center_y();
                let t1 = top_tok.clone();
                chat_hdr = chat_hdr.child(widgets::pill_btn(
                    "chat-top",
                    t("Top chat"),
                    None,
                    !watch.chat_all,
                    p,
                    move |s: &mut AppState, _| {
                        let w = &mut s.tab_mut().watch;
                        w.chat_all = false;
                        w.chat_messages.clear();
                        w.chat_seen.clear();
                        w.chat_token = Some(t1.clone());
                        w.chat_next_poll = Some(Instant::now());
                    },
                ));
                if !all_tok.is_empty() {
                    let all_t = all_tok;
                    chat_hdr = chat_hdr.child(widgets::pill_btn(
                        "chat-all",
                        t("Live chat"),
                        None,
                        watch.chat_all,
                        p,
                        move |s: &mut AppState, _| {
                            let w = &mut s.tab_mut().watch;
                            w.chat_all = true;
                            w.chat_messages.clear();
                            w.chat_seen.clear();
                            w.chat_token = Some(all_t.clone());
                            w.chat_next_poll = Some(Instant::now());
                        },
                    ));
                }
                side = side.child(chat_hdr);
            }
            if let Some(err) = &watch.chat_error {
                side = side.child(text(err.as_str()).font(p.caption()).color(p.text2));
            }
            let mut chat_list = col()
                .key("live-chat-list")
                .w_full()
                .h(460.0)
                .padding(10.0)
                .gap(6.0)
                .radius(12.0)
                .fill(p.surface)
                .scroll(ScrollSpec::stick_bottom());
            for (i, msg) in watch.chat_messages.iter().enumerate() {
                let author_color = match msg.role {
                    ChatRole::Owner => Color::srgb(0xffd600),
                    ChatRole::Moderator => p.link,
                    ChatRole::Member => p.members,
                    ChatRole::Viewer => p.text2,
                };
                let mut r = row().key(format!("chat-{i}-{}", msg.id)).w_full().gap(6.0);
                if let Some(av_url) = &msg.author_photo {
                    if let Some(px) = url_pixels(av_url) {
                        r = r.child(
                            el().size(20.0, 20.0)
                                .radius(10.0)
                                .clip_rounded(10.0)
                                .pixels_fit(&px, SurfaceFit::Fill),
                        );
                    }
                }
                if let Some(amount) = &msg.paid {
                    r = r.child(widgets::badge(
                        amount.clone(),
                        p.accent,
                        Color::WHITE,
                        p,
                    ));
                }
                r = r.child(
                    text(msg.author.as_str())
                        .font(p.font(12.0, 600.0))
                        .color(author_color),
                );
                if msg.verified {
                    r = r.child(icon("check", 12.0, p.text2));
                }
                r = r.child(text(msg.text.as_str()).font(p.small()).color(p.text).wrap());
                chat_list = chat_list.child(r);
            }
            side = side.child(chat_list);
            if auth::signed_in() || web::connected() {
                let ch_id = watch
                    .info
                    .as_ref()
                    .map(|i| i.channel.id.clone())
                    .unwrap_or_default();
                let vid_id = watch.video_id.clone();
                let ch2 = ch_id.clone();
                let vid2 = vid_id.clone();
                side = side.child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .child(
                            text_input(&watch.chat_draft, p.body())
                                .key("chat-input")
                                .label(t("Live chat message"))
                                .grow(1.0)
                                .single_line()
                                .placeholder(t("Say something…"), p.text3)
                                .on_edit(|s: &mut AppState| &mut s.tab_mut().watch.chat_draft)
                                .on_submit(move |s: &mut AppState, _| {
                                    send_chat_message(s, ch2.clone(), vid2.clone());
                                }),
                        )
                        .child(widgets::accent_btn(
                            "chat-send",
                            t("Send"),
                            p,
                            move |s: &mut AppState, _| {
                                send_chat_message(s, ch_id.clone(), vid_id.clone());
                            },
                        )),
                );
            }
        }
        WatchSidePanel::UpNext => {
            if !pl.queue.is_empty() {
                let loop_on = pl.loop_queue;
                let mut q_list = col()
                    .key("w-queue-list")
                    .w_full()
                    .max_h(360.0)
                    .gap(4.0)
                    .scroll(ScrollSpec::default());
                for (i, item) in pl.queue.iter().enumerate() {
                    let active = pl.queue_pos == Some(i);
                    let v_click = item.clone();
                    q_list = q_list.child(compact_video_row_with_press(
                        format!("wq-{i}-{}", item.id),
                        item,
                        active,
                        p,
                        move |s: &mut AppState, tx: &mut Tx| {
                            s.player_mut().queue_pos = Some(i);
                            s.open_video(v_click.clone(), None, None, tx);
                        },
                    ));
                }
                let queue_title = watch
                    .info
                    .as_ref()
                    .and_then(|i| i.playlist.as_ref())
                    .map(|pl_info| pl_info.title.as_str())
                    .filter(|t| !t.is_empty())
                    .map(|t_str| format!("{t_str} ({})", pl.queue.len()))
                    .unwrap_or_else(|| format!("{} ({})", t("Queue"), pl.queue.len()));
                let q_box = col()
                    .w_full()
                    .padding(10.0)
                    .gap(6.0)
                    .radius(12.0)
                    .fill(p.surface)
                    .child(
                        row()
                            .w_full()
                            .justify_between()
                            .center_y()
                            .child(
                                text(queue_title)
                                    .font(p.body_bold())
                                    .color(p.text)
                                    .truncate()
                                    .shrink(),
                            )
                            .child(
                                row()
                                    .gap(4.0)
                                    .child(
                                        el().key("q-loop")
                                            .role("button")
                                            .label(t("Loop queue"))
                                            .size(32.0, 32.0)
                                            .radius(16.0)
                                            .center()
                                            .cursor(Cursor::Pointer)
                                            .fill(if loop_on {
                                                p.accent.alpha(0.2)
                                            } else {
                                                Color::TRANSPARENT
                                            })
                                            .hover(p.hover)
                                            .on_press(|s: &mut AppState| {
                                                let next = !s.player().loop_queue;
                                                s.player_mut().loop_queue = next;
                                            })
                                            .child(icon(
                                                "repeat",
                                                16.0,
                                                if loop_on { p.accent } else { p.text },
                                            )),
                                    )
                                    .child(widgets::icon_btn(
                                        "q-shuf",
                                        "shuffle",
                                        t("Shuffle"),
                                        p,
                                        |s: &mut AppState, _| s.player_mut().shuffle_queue(),
                                    ))
                                    .child(widgets::icon_btn(
                                        "q-rm-watched",
                                        "check",
                                        t("Remove watched"),
                                        p,
                                        |s: &mut AppState, _| {
                                            let watched = store::watched_ids();
                                            let n = s.player_mut().remove_watched(&watched);
                                            s.push_toast(tf!("Removed {0} watched videos", n));
                                        },
                                    ))
                                    .child(widgets::icon_btn(
                                        "q-clr",
                                        "list-x",
                                        t("Clear queue"),
                                        p,
                                        |s: &mut AppState, _| s.player_mut().clear_queue(),
                                    )),
                            ),
                    )
                    .child(q_list);
                side = side.child(q_box);
            }
            if !settings.hide_related {
                if let Some(info) = &watch.info {
                    for (i, item) in info.related.iter().enumerate() {
                        match item {
                            Item::Video(v) if !store::is_filtered(v, &settings) => {
                                side = side.child(compact_video_row(
                                    format!("rel-{i}-{}", v.id),
                                    v,
                                    false,
                                    p,
                                ));
                            }
                            Item::Playlist(pl_item) => {
                                side = side.child(playlist_card(
                                    format!("rel-pl-{i}-{}", pl_item.id),
                                    pl_item,
                                    (width - 8.0).max(200.0),
                                    p,
                                ));
                            }
                            _ => {}
                        }
                    }
                    if let Some(rel_tok) = info.related_continuation.clone() {
                        let serial = watch.serial;
                        side = side.child(row().w_full().center().py(8.0).child(widgets::pill_btn(
                            "rel-more",
                            t("Load more"),
                            None,
                            false,
                            p,
                            move |_, _| {
                                let tok = rel_tok.clone();
                                std::thread::spawn(move || {
                                    if let Ok(page) = innertube::related_continue(&tok) {
                                        dispatch(move |state, _| {
                                            if let Some(tab) = state.tab_by_id_mut(tab_id) {
                                                if tab.watch.serial == serial {
                                                    if let Some(inf) = &mut tab.watch.info {
                                                        inf.related.extend(page.items);
                                                        inf.related_continuation = page.continuation;
                                                    }
                                                }
                                            }
                                        });
                                    }
                                });
                            },
                        )));
                    }
                }
            }
        }
    }

    side
}

fn submit_comment(s: &mut AppState, tab_id: u64, account: std::sync::Arc<()>, params: String) {
    let body = s.tab().watch.comment_draft.text.trim().to_string();
    if body.is_empty() {
        return;
    }
    s.tab_mut().watch.comment_draft = TextEdit::new("");
    std::thread::spawn(move || {
        let res = innertube::post_comment(&account, &params, &body);
        dispatch(move |state, _| match res {
            Ok(()) => {
                state.push_toast(t("Comment posted"));
                let tok = state
                    .tab_by_id_mut(tab_id)
                    .and_then(|tab| tab.watch.sort_new_token.clone().or_else(|| tab.watch.sort_top_token.clone()));
                if let Some(tok) = tok {
                    state.load_comments(tab_id, tok, true);
                }
            }
            Err(e) => state.push_toast(e.to_string()),
        });
    });
}

fn submit_reply(s: &mut AppState, account: std::sync::Arc<()>, params: String) {
    let body = s.tab().watch.reply_draft.text.trim().to_string();
    if body.is_empty() {
        return;
    }
    s.tab_mut().watch.reply_draft = TextEdit::new("");
    s.tab_mut().watch.reply_target = None;
    std::thread::spawn(move || {
        let res = innertube::post_reply(&account, &params, &body);
        dispatch(move |state, _| match res {
            Ok(()) => state.push_toast(t("Reply posted")),
            Err(e) => state.push_toast(e.to_string()),
        });
    });
}

fn toggle_comment_like_local(s: &mut AppState, cid: &str, liked: bool) {
    let update = |c: &mut Comment| {
        if c.id == cid && c.actions.liked != liked {
            c.actions.liked = liked;
            let cur = parse_count(&c.likes).unwrap_or(0);
            let next = if liked { cur + 1 } else { cur.saturating_sub(1) };
            c.likes = if next == 0 {
                String::new()
            } else {
                compact_number(next)
            };
        }
    };
    let w = &mut s.tab_mut().watch;
    for c in &mut w.comments {
        update(c);
    }
    for reps in w.replies.values_mut() {
        for c in reps {
            update(c);
        }
    }
}

fn first_timestamp_secs(text: &str) -> Option<u64> {
    for tok in text.split(|c: char| !c.is_ascii_digit() && c != ':') {
        let parts: Vec<&str> = tok.split(':').collect();
        if parts.len() == 2 || parts.len() == 3 {
            if let (Ok(a), Ok(b)) = (parts[0].parse::<u64>(), parts[1].parse::<u64>()) {
                if parts.len() == 2 && b < 60 {
                    return Some(a * 60 + b);
                }
                if parts.len() == 3 {
                    if let Ok(c) = parts[2].parse::<u64>() {
                        if b < 60 && c < 60 {
                            return Some(a * 3600 + b * 60 + c);
                        }
                    }
                }
            }
        }
    }
    None
}
