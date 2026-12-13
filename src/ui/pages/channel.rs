use super::super::cards::{channel_row, playlist_card, video_card};
use super::super::image_cache::url_pixels;
use super::super::state::{AppState, backfill_channel_items, filter_items_for_channel};
use super::super::widgets::{accent_btn, empty_state, pill_btn};
use super::super::Pal;
use crate::api::innertube;
use crate::api::types::Item;
use crate::events::dispatch;
use crate::i18n::t;
use crate::store;
use rune::{Cursor, El, ScrollSpec, SurfaceFit, TextEdit, col, el, row, text, text_input};

const WANTED_TABS: &[&str] = &[
    "Home",
    "Videos",
    "Shorts",
    "Live",
    "Releases",
    "Podcasts",
    "Playlists",
    "Community",
    "Channels",
];

pub fn view(s: &AppState, width: f32, height: f32, p: Pal) -> El {
    let tab = s.tab();
    let tab_id = tab.id;
    let ch = &tab.channel;
    let settings = store::settings_snapshot();

    let mut content = col()
        .key("channel-scroll")
        .size(width, height)
        .padding(20.0)
        .gap(16.0)
        .scroll(ScrollSpec::default());

    if ch.loading && ch.page.is_none() {
        return content.child(empty_state(t("Loading channel…"), "", p));
    }

    if let Some(err) = &ch.error {
        let retry_id = ch.id.clone();
        return content.child(
            col()
                .w_full()
                .py(40.0)
                .gap(12.0)
                .center()
                .child(text(t("Couldn't load channel")).font(p.title()).color(p.text))
                .child(text(err.as_str()).font(p.body()).color(p.danger))
                .child(accent_btn("ch-retry", t("Retry"), p, move |s: &mut AppState, _| {
                    s.load_channel(tab_id, retry_id.clone(), None);
                })),
        );
    }

    let Some(page) = &ch.page else {
        return content.child(empty_state(t("Channel"), t("No channel loaded."), p));
    };

    if let Some(banner_url) = &page.banner {
        if let Some(px) = url_pixels(banner_url) {
            let bw = (width - 40.0).max(320.0);
            let bh = (bw * 0.165).clamp(110.0, 220.0);
            content = content.child(
                el().key("ch-banner")
                    .size(bw, bh)
                    .radius(14.0)
                    .clip_rounded(14.0)
                    .pixels_fit(&px, SurfaceFit::Fill),
            );
        }
    }

    let mut av = el()
        .size(88.0, 88.0)
        .radius(44.0)
        .clip_rounded(44.0)
        .fill(p.surface2);
    if let Some(url) = &page.info.avatar {
        if let Some(px) = url_pixels(url) {
            av = av.pixels_fit(&px, SurfaceFit::Fill);
        }
    }

    let subscribed = s.cached_sub_ids.contains(&page.info.id);
    let cid = page.info.id.clone();
    let cname = page.info.name.clone();
    let cav = page.info.avatar.clone();

    let mut header_info = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(6.0)
        .child(text(page.info.name.as_str()).font(p.h1()).color(p.text));

    let mut sub_parts = Vec::new();
    if let Some(h) = &page.info.handle {
        if !h.is_empty() {
            sub_parts.push(h.as_str());
        }
    }
    if !settings.hide_subscriber_counts {
        if let Some(subs) = &page.info.subscribers_text {
            if !subs.is_empty() {
                sub_parts.push(subs.as_str());
            }
        }
    }
    if !sub_parts.is_empty() {
        header_info = header_info.child(
            text(sub_parts.join(" · "))
                .font(p.small())
                .color(p.text2),
        );
    }

    if let Some(desc) = &page.info.description {
        if !desc.is_empty() {
            let shown = if ch.desc_expanded || desc.chars().count() <= 160 {
                desc.clone()
            } else {
                let prefix: String = desc.chars().take(160).collect();
                format!("{prefix}…")
            };
            header_info = header_info.child(
                el().cursor(Cursor::Pointer)
                    .on_press(|s: &mut AppState| {
                        let d = &mut s.tab_mut().channel.desc_expanded;
                        *d = !*d;
                    })
                    .child(text(shown).font(p.small()).color(p.text2).wrap()),
            );
        }
    }

    let mut header_actions = row().gap(8.0).center_y();
    if store::speed_reset_available(&page.info.id) {
        let sp_cid = page.info.id.clone();
        header_actions = header_actions.child(pill_btn(
            "ch-reset-spd",
            t("Reset speed"),
            Some("rotate-ccw"),
            false,
            p,
            move |s: &mut AppState, _| {
                store::clear_channel_speed(&sp_cid);
                s.push_toast(t("Channel playback speed reset"));
            },
        ));
    }
    header_actions = header_actions.child(pill_btn(
        "ch-sub",
        if subscribed { t("Subscribed") } else { t("Subscribe") },
        None,
        !subscribed,
        p,
        move |s: &mut AppState, _| {
            if crate::incognito::active() {
                s.push_toast(t("Subscriptions are paused in Incognito"));
                return;
            }
            if store::is_subscribed(&cid) {
                store::unsubscribe(&cid);
                let id2 = cid.clone();
                if crate::api::auth::signed_in() {
                    std::thread::spawn(move || {
                        let _ = crate::api::auth::subscribe(&id2, false);
                    });
                }
                s.push_toast(t("Unsubscribed"));
            } else {
                store::subscribe(&cid, &cname, cav.as_deref());
                let id2 = cid.clone();
                if crate::api::auth::signed_in() {
                    std::thread::spawn(move || {
                        let _ = crate::api::auth::subscribe(&id2, true);
                    });
                }
                s.push_toast(t("Subscribed"));
            }
            s.refresh_store_caches();
        },
    ));

    let header = row()
        .w_full()
        .gap(18.0)
        .center_y()
        .child(av)
        .child(header_info)
        .child(header_actions);
    content = content.child(header);

    let search_cid = page.info.id.clone();
    let search_info = page.info.clone();
    let mut tabs_row = row().w_full().gap(8.0).pb(6.0).flex_wrap().center_y();
    for (idx, t_item) in page.tabs.iter().enumerate() {
        let wanted = WANTED_TABS.iter().any(|w| {
            w.eq_ignore_ascii_case(&t_item.title) || w.eq_ignore_ascii_case(&t_item.kind)
        });
        if !wanted {
            continue;
        }
        if settings.hide_shorts
            && (t_item.title.eq_ignore_ascii_case("Shorts")
                || t_item.kind.eq_ignore_ascii_case("shorts"))
        {
            continue;
        }
        let cid = page.info.id.clone();
        let params = t_item.params.clone();
        tabs_row = tabs_row.child(pill_btn(
            format!("ch-tab-{idx}"),
            t_item.title.clone(),
            None,
            !ch.search_active && ch.active_tab == idx,
            p,
            move |s: &mut AppState, _| {
                s.tab_mut().channel.search_active = false;
                s.tab_mut().channel.active_tab = idx;
                s.load_channel(tab_id, cid.clone(), params.clone());
            },
        ));
    }
    tabs_row = tabs_row.child(
        row()
            .gap(6.0)
            .center_y()
            .child(
                text_input(&ch.search_edit, p.small())
                    .key("ch-search-in")
                    .label(t("Search channel"))
                    .w(180.0)
                    .h(32.0)
                    .px(10.0)
                    .radius(16.0)
                    .fill(p.surface)
                    .border(1.0, p.border)
                    .color(p.text)
                    .single_line()
                    .placeholder(t("Search channel"), p.text3)
                    .on_edit(|s: &mut AppState| &mut s.tab_mut().channel.search_edit)
                    .on_submit(move |s: &mut AppState, _| {
                        run_channel_search(s, tab_id, search_cid.clone(), search_info.clone());
                    }),
            ),
    );
    content = content.child(tabs_row);

    if !ch.search_active && !page.sort_chips.is_empty() {
        let mut sort_row = row().w_full().gap(8.0).flex_wrap();
        for (idx, chip) in page.sort_chips.iter().enumerate() {
            let tok = chip.token.clone();
            let ch_info = page.info.clone();
            sort_row = sort_row.child(pill_btn(
                format!("ch-sort-{idx}"),
                chip.title.clone(),
                None,
                chip.selected,
                p,
                move |s: &mut AppState, _| {
                    let tok = tok.clone();
                    let info = ch_info.clone();
                    let serial = {
                        let c = &mut s.tab_mut().channel;
                        c.loading = true;
                        c.serial += 1;
                        c.serial
                    };
                    std::thread::spawn(move || {
                        let res = innertube::browse_continue(&tok);
                        dispatch(move |state, _| {
                            if let Some(tab) = state.tab_by_id_mut(tab_id) {
                                if tab.channel.serial == serial {
                                    tab.channel.loading = false;
                                    if let Ok(mut np) = res {
                                        backfill_channel_items(&mut np.items, &info);
                                        np.items = filter_items_for_channel(np.items, &info.id);
                                        if let Some(cp) = &mut tab.channel.page {
                                            cp.page = np;
                                            for (i, c) in cp.sort_chips.iter_mut().enumerate() {
                                                c.selected = i == idx;
                                            }
                                        }
                                    }
                                }
                            }
                        });
                    });
                },
            ));
        }
        content = content.child(sort_row);
    }

    let items_slice = if ch.search_active {
        &ch.search_items
    } else {
        &page.page.items
    };

    let cols = if settings.grid_columns > 0 {
        settings.grid_columns as usize
    } else {
        ((width - 40.0) / 310.0).floor().clamp(1.0, 6.0) as usize
    };
    let gap = 16.0;
    let card_w =
        ((width - 40.0 - gap * (cols.saturating_sub(1)) as f32) / cols as f32).max(200.0);

    if items_slice.is_empty() {
        content = content.child(empty_state(t("Nothing here yet"), "", p));
    } else {
        let mut row_items: Vec<El> = Vec::with_capacity(cols);
        let mut row_num = 0usize;
        for (idx, item) in items_slice.iter().enumerate() {
            let k = format!("ch-item-{idx}");
            match item {
                Item::Video(v) => row_items.push(video_card(k, v, card_w, p, s)),
                Item::Playlist(pl) => row_items.push(playlist_card(k, pl, card_w, p)),
                Item::Channel(c) => {
                    if !row_items.is_empty() {
                        let mut r = row().key(format!("ch-row-{row_num}")).w_full().gap(gap);
                        row_num += 1;
                        for el_item in row_items.drain(..) {
                            r = r.child(el_item);
                        }
                        content = content.child(r);
                    }
                    content = content.child(channel_row(format!("ch-subc-{idx}-{}", c.id), c, p, s));
                    continue;
                }
            }
            if row_items.len() == cols {
                let mut r = row().key(format!("ch-row-{row_num}")).w_full().gap(gap);
                row_num += 1;
                for el_item in row_items.drain(..) {
                    r = r.child(el_item);
                }
                content = content.child(r);
            }
        }
        if !row_items.is_empty() {
            let mut r = row().key(format!("ch-row-{row_num}")).w_full().gap(gap);
            for el_item in row_items.drain(..) {
                r = r.child(el_item);
            }
            content = content.child(r);
        }
    }

    if !ch.search_active {
        if let Some(cont) = page.page.continuation.clone() {
            let serial = ch.serial;
            let loading = ch.loading;
            let ch_info = page.info.clone();
            content = content.child(
                row().w_full().center().py(12.0).child(pill_btn(
                    "ch-more",
                    if loading {
                        t("Loading…")
                    } else {
                        t("Load more")
                    },
                    None,
                    false,
                    p,
                    move |s: &mut AppState, _| {
                        if s.tab().channel.loading {
                            return;
                        }
                        s.tab_mut().channel.loading = true;
                        let tok = cont.clone();
                        let info = ch_info.clone();
                        std::thread::spawn(move || {
                            let res = innertube::browse_continue(&tok);
                            dispatch(move |state, _| {
                                if let Some(tab) = state.tab_by_id_mut(tab_id) {
                                    if tab.channel.serial == serial {
                                        tab.channel.loading = false;
                                        if let Ok(mut np) = res {
                                            backfill_channel_items(&mut np.items, &info);
                                            np.items =
                                                filter_items_for_channel(np.items, &info.id);
                                            if let Some(cp) = &mut tab.channel.page {
                                                cp.page.items.extend(np.items);
                                                cp.page.continuation = np.continuation;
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
    } else {
        content = content.child(
            row().w_full().center().child(pill_btn(
                "ch-search-clear",
                t("Clear channel search"),
                None,
                false,
                p,
                |s: &mut AppState, _| {
                    s.tab_mut().channel.search_active = false;
                    s.tab_mut().channel.search_items.clear();
                    s.tab_mut().channel.search_edit = TextEdit::new("");
                },
            )),
        );
    }

    content
}

fn run_channel_search(
    s: &mut AppState,
    tab_id: u64,
    cid: String,
    info: crate::api::types::ChannelItem,
) {
    let q = s.tab().channel.search_edit.text.trim().to_string();
    if q.is_empty() {
        s.tab_mut().channel.search_active = false;
        return;
    }
    let serial = {
        let c = &mut s.tab_mut().channel;
        c.loading = true;
        c.search_active = true;
        c.serial += 1;
        c.serial
    };
    std::thread::spawn(move || {
        let res = innertube::channel_search(&cid, &q);
        dispatch(move |state, _| {
            if let Some(tab) = state.tab_by_id_mut(tab_id) {
                if tab.channel.serial == serial {
                    tab.channel.loading = false;
                    if let Ok(mut page) = res {
                        backfill_channel_items(&mut page.items, &info);
                        tab.channel.search_items = filter_items_for_channel(page.items, &info.id);
                    }
                }
            }
        });
    });
}
