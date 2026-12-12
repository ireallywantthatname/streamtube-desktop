use crate::api::auth;
use crate::api::json::format_duration;
use crate::api::services::compact_count;
use crate::api::types::{ChatRole, Comment, Item};
use crate::i18n::t;
use crate::player::view::player_view;
use crate::store;
use crate::ui::cards::compact_video_row;
use crate::ui::image_cache::url_pixels;
use crate::ui::state::{AppState, CommentSort, Modal, WatchSidePanel};
use crate::ui::{Pal, Route, icon, transcript_menu, widgets};
use rune::{Color, Cursor, El, ScrollSpec, SurfaceFit, Tx, col, el, row, text, text_input};

pub fn view(s: &AppState, width: f32, height: f32, p: Pal) -> El {
    let tab = s.tab();
    let tab_id = tab.id;
    let watch = &tab.watch;
    let pl = s.player();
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
            page = page.child(col().w(width).padding(pad).gap(16.0).child(details).child(side));
        }
    } else if side_w > 0.0 {
        page = page.child(
            row()
                .w(width)
                .padding(pad)
                .gap(pad)
                .child(
                    col()
                        .w(main_w)
                        .gap(14.0)
                        .child(player_el)
                        .child(details),
                )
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

    let _ = (watch, pl);
    page
}

fn details_section(s: &AppState, tab_id: u64, width: f32, p: Pal) -> El {
    let watch = &s.tab().watch;
    let pl = s.player();
    let settings = store::settings_snapshot();

    let title = watch
        .info
        .as_ref()
        .map(|i| i.title.as_str())
        .or_else(|| pl.video.as_ref().map(|v| v.title.as_str()))
        .unwrap_or("");
    let channel_name = watch
        .info
        .as_ref()
        .map(|i| i.channel.name.as_str())
        .or_else(|| pl.video.as_ref().map(|v| v.channel_name.as_str()))
        .unwrap_or("");
    let channel_id = watch
        .info
        .as_ref()
        .map(|i| i.channel.id.clone())
        .or_else(|| pl.channel_id.clone())
        .unwrap_or_default();
    let channel_avatar = watch
        .info
        .as_ref()
        .and_then(|i| i.channel.avatar.clone())
        .or_else(|| pl.video.as_ref().and_then(|v| v.channel_avatar.clone()));
    let subs_text = watch
        .info
        .as_ref()
        .and_then(|i| i.channel.subscribers_text.as_deref())
        .unwrap_or("");

    let mut av = el().size(40.0, 40.0).radius(20.0).clip_rounded(20.0).fill(p.surface2);
    if let Some(url) = &channel_avatar {
        if let Some(px) = url_pixels(url) {
            av = av.pixels_fit(&px, SurfaceFit::Fill);
        }
    }

    let ch_nav = channel_id.clone();
    let ch_sub_id = channel_id.clone();
    let ch_sub_name = channel_name.to_string();
    let ch_sub_av = channel_avatar.clone();
    let subscribed = watch.subscribed || store::is_subscribed(&channel_id);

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
    let cur_video = pl.video.clone().unwrap_or_else(|| crate::api::types::VideoItem {
        id: vid_id.clone(),
        title: title.to_string(),
        channel_name: channel_name.to_string(),
        channel_id: (!channel_id.is_empty()).then_some(channel_id.clone()),
        ..Default::default()
    });
    let v_save = cur_video.clone();
    let v_dl = cur_video.clone();
    let v_tr = cur_video.clone();
    let tr_tracks = pl
        .streams
        .as_ref()
        .map(|st| st.captions.clone())
        .unwrap_or_default();
    let share_id = vid_id.clone();
    let share_title = title.to_string();
    let share_time = pl.time;

    let actions = row()
        .gap(8.0)
        .flex_wrap()
        .center_y()
        .child(widgets::pill_btn(
            "w-like",
            like_label,
            Some(if watch.liked == 1 { "thumbs-up-fill" } else { "thumbs-up" }),
            watch.liked == 1,
            p,
            move |s: &mut AppState, _| {
                let next: i8 = if s.tab().watch.liked == 1 { 0 } else { 1 };
                s.tab_mut().watch.liked = next as i32;
                store::set_rating(&vid_like, next);
                if auth::signed_in() {
                    let id = vid_like.clone();
                    let kind = if next == 1 { "like" } else { "none" };
                    std::thread::spawn(move || {
                        let _ = auth::like(&id, kind);
                    });
                }
            },
        ))
        .child(widgets::pill_btn(
            "w-dislike",
            dislike_label,
            Some(if watch.liked == -1 { "thumbs-down-fill" } else { "thumbs-down" }),
            watch.liked == -1,
            p,
            move |s: &mut AppState, _| {
                let next: i8 = if s.tab().watch.liked == -1 { 0 } else { -1 };
                s.tab_mut().watch.liked = next as i32;
                store::set_rating(&vid_dis, next);
                if auth::signed_in() {
                    let id = vid_dis.clone();
                    let kind = if next == -1 { "dislike" } else { "none" };
                    std::thread::spawn(move || {
                        let _ = auth::like(&id, kind);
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
                s.modal = Some(Modal::Download(v_dl.clone()));
            },
        ))
        .child(widgets::pill_btn(
            "w-tr",
            t("Transcript"),
            Some("captions"),
            false,
            p,
            move |s: &mut AppState, _| {
                transcript_menu::open_picker(s, v_tr.clone(), tr_tracks.clone());
            },
        ))
        .child(widgets::pill_btn(
            "w-save",
            t("Save"),
            Some("bookmark-plus"),
            false,
            p,
            move |s: &mut AppState, _| {
                s.modal = Some(Modal::SaveToPlaylist(v_save.clone()));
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
                    if subscribed { t("Subscribed") } else { t("Subscribe") },
                    Some(if subscribed { "bell" } else { "user-plus" }),
                    !subscribed,
                    p,
                    move |s: &mut AppState, _| {
                        if ch_sub_id.is_empty() {
                            return;
                        }
                        let on = !store::is_subscribed(&ch_sub_id);
                        if on {
                            store::subscribe(&ch_sub_id, &ch_sub_name, ch_sub_av.as_deref());
                        } else {
                            store::unsubscribe(&ch_sub_id);
                        }
                        s.tab_mut().watch.subscribed = on;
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
            let meta = format!("{}  ·  {}", info.views_text, info.date_text);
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
            if info.description.len() > 240 {
                desc_box = desc_box.child(
                    el().cursor(Cursor::Pointer)
                        .on_press(|s: &mut AppState| {
                            s.tab_mut().watch.desc_expanded = !s.tab().watch.desc_expanded;
                        })
                        .child(
                            text(if watch.desc_expanded { t("Show less") } else { t("Show more") })
                                .font(p.body_bold())
                                .color(p.text),
                        ),
                );
            }
            if !pl.chapters.is_empty() && !settings.hide_chapters {
                desc_box = desc_box.child(
                    row().pt(4.0).child(widgets::pill_btn(
                        "w-view-chapters",
                        t("View all chapters"),
                        Some("list-video"),
                        watch.side_panel == WatchSidePanel::Chapters,
                        p,
                        |s: &mut AppState, _| {
                            s.tab_mut().watch.side_panel = WatchSidePanel::Chapters;
                        },
                    )),
                );
            }
            sec = sec.child(desc_box);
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
                    if let Some(tok) = s.tab().watch.info.as_ref().and_then(|i| i.comments_sort.0.clone()) {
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
                    if let Some(tok) = s.tab().watch.info.as_ref().and_then(|i| i.comments_sort.1.clone()) {
                        s.load_comments(tab_id, tok, true);
                    }
                },
            )),
    );

    if watch.comments_loading && watch.comments.is_empty() {
        box_col = box_col.child(text(t("Loading comments…")).font(p.body()).color(p.text2));
        return box_col;
    }

    for (i, comment) in watch.comments.iter().enumerate() {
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
        }
    }

    if let Some(next_tok) = watch.comments_token.clone() {
        box_col = box_col.child(
            row().py(8.0).child(widgets::pill_btn(
                "cm-more",
                if watch.comments_loading { t("Loading…") } else { t("Load more comments") },
                None,
                false,
                p,
                move |s: &mut AppState, _| s.load_comments(tab_id, next_tok.clone(), false),
            )),
        );
    }

    box_col
}

fn comment_row(s: &AppState, tab_id: u64, idx: usize, cm: &Comment, is_reply: bool, p: Pal) -> El {
    let mut av = el().size(32.0, 32.0).radius(16.0).clip_rounded(16.0).fill(p.surface2);
    if let Some(url) = &cm.author_avatar {
        if let Some(px) = url_pixels(url) {
            av = av.pixels_fit(&px, SurfaceFit::Fill);
        }
    }
    let mut body = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(4.0)
        .child(
            row()
                .gap(8.0)
                .center_y()
                .child(
                    text(cm.author.as_str())
                        .font(p.font(12.5, 600.0))
                        .color(if cm.is_creator { p.accent } else { p.text }),
                )
                .child(text(cm.published.as_str()).font(p.caption()).color(p.text2)),
        )
        .child(text(cm.text.as_str()).font(p.body()).color(p.text).wrap());

    if let Some((img_url, aspect_ratio)) = &cm.image {
        let w = 180.0;
        let h = (w / aspect_ratio.max(0.4)).clamp(48.0, 220.0);
        let mut img_box = el().size(w, h).radius(8.0).clip_rounded(8.0).fill(p.surface);
        if let Some(px) = url_pixels(img_url) {
            img_box = img_box.pixels_fit(&px, SurfaceFit::Fit);
        }
        body = body.child(img_box);
    }

    let mut meta = row().gap(12.0).center_y();
    if !cm.likes.is_empty() {
        meta = meta.child(
            row()
                .gap(4.0)
                .center_y()
                .child(icon("thumbs-up", 13.0, p.text2))
                .child(text(cm.likes.as_str()).font(p.caption()).color(p.text2)),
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

    row()
        .key(format!("cm-{}-{idx}-{}", is_reply as u8, cm.id))
        .w_full()
        .gap(10.0)
        .child(av)
        .child(body)
}

fn side_panel_view(s: &AppState, tab_id: u64, width: f32, p: Pal) -> El {
    let watch = &s.tab().watch;
    let pl = s.player();
    let settings = store::settings_snapshot();

    let mut tabs_row = row().w_full().gap(6.0);
    tabs_row = tabs_row.child(widgets::pill_btn(
        "sp-upnext",
        t("Up next"),
        None,
        watch.side_panel == WatchSidePanel::UpNext,
        p,
        |s: &mut AppState, _| s.tab_mut().watch.side_panel = WatchSidePanel::UpNext,
    ));
    if !pl.chapters.is_empty() && !settings.hide_chapters {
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
            for (i, ch) in pl.chapters.iter().enumerate() {
                let start = ch.start;
                let active = pl.current_chapter().is_some_and(|c| (c.start - start).abs() < 0.5);
                side = side.child(
                    row()
                        .key(format!("ch-{i}"))
                        .w_full()
                        .padding(10.0)
                        .gap(10.0)
                        .center_y()
                        .radius(10.0)
                        .fill(if active { p.surface2 } else { p.surface })
                        .hover(p.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut AppState| s.player_mut().seek_to(start))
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
        WatchSidePanel::LiveChat => {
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
                chat_list = chat_list.child(
                    row()
                        .key(format!("chat-{i}-{}", msg.id))
                        .w_full()
                        .gap(6.0)
                        .child(text(msg.author.as_str()).font(p.font(12.0, 600.0)).color(author_color))
                        .child(text(msg.text.as_str()).font(p.small()).color(p.text).wrap()),
                );
            }
            side = side.child(chat_list);
            if auth::signed_in() {
                let ch_id = watch
                    .info
                    .as_ref()
                    .map(|i| i.channel.id.clone())
                    .unwrap_or_default();
                let vid_id = watch.video_id.clone();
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
                                .on_edit(|s: &mut AppState| &mut s.tab_mut().watch.chat_draft),
                        )
                        .child(widgets::accent_btn(
                            "chat-send",
                            t("Send"),
                            p,
                            move |s: &mut AppState, _| {
                                let msg = s.tab().watch.chat_draft.text.trim().to_string();
                                if msg.is_empty() || ch_id.is_empty() {
                                    return;
                                }
                                s.tab_mut().watch.chat_draft = rune::TextEdit::new("");
                                let c = ch_id.clone();
                                let v = vid_id.clone();
                                std::thread::spawn(move || {
                                    let _ = auth::send_live_chat(&c, &v, &msg);
                                });
                            },
                        )),
                );
            }
        }
        WatchSidePanel::UpNext => {
            if !pl.queue.is_empty() {
                let mut q_box = col()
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
                                text(format!("{} ({})", t("Queue"), pl.queue.len()))
                                    .font(p.body_bold())
                                    .color(p.text),
                            )
                            .child(
                                row()
                                    .gap(4.0)
                                    .child(widgets::icon_btn(
                                        "q-shuf",
                                        "shuffle",
                                        t("Shuffle"),
                                        p,
                                        |s: &mut AppState, _| s.player_mut().shuffle_queue(),
                                    ))
                                    .child(widgets::icon_btn(
                                        "q-clr",
                                        "list-x",
                                        t("Clear queue"),
                                        p,
                                        |s: &mut AppState, _| s.player_mut().clear_queue(),
                                    )),
                            ),
                    );
                for (i, item) in pl.queue.iter().take(30).enumerate() {
                    let active = pl.queue_pos == Some(i);
                    q_box = q_box.child(compact_video_row(format!("wq-{i}-{}", item.id), item, active, p));
                }
                side = side.child(q_box);
            }
            if !settings.hide_related {
                if let Some(info) = &watch.info {
                    for (i, item) in info.related.iter().enumerate() {
                        if let Item::Video(v) = item {
                            side = side.child(compact_video_row(
                                format!("rel-{i}-{}", v.id),
                                v,
                                false,
                                p,
                            ));
                        }
                    }
                }
            }
        }
    }

    let _ = tab_id;
    side
}
