use super::super::cards::{playlist_card, video_card};
use super::super::image_cache::url_pixels;
use super::super::state::AppState;
use super::super::widgets::{empty_state, pill_btn};
use super::super::Pal;
use crate::api::innertube;
use crate::api::types::Item;
use crate::events::dispatch;
use crate::i18n::t;
use crate::store;
use rune::{Cursor, El, ScrollSpec, SurfaceFit, col, el, row, text};

pub fn view(s: &AppState, width: f32, height: f32, p: Pal) -> El {
    let tab = s.tab();
    let tab_id = tab.id;
    let ch = &tab.channel;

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
        return content.child(empty_state(t("Couldn't load channel"), err, p));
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

    let mut av = el().size(88.0, 88.0).radius(44.0).clip_rounded(44.0).fill(p.surface2);
    if let Some(url) = &page.info.avatar {
        if let Some(px) = url_pixels(url) {
            av = av.pixels_fit(&px, SurfaceFit::Fill);
        }
    }

    let subscribed = store::is_subscribed(&page.info.id);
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
    if !store::settings_snapshot().hide_subscriber_counts {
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

    let header = row()
        .w_full()
        .gap(18.0)
        .center_y()
        .child(av)
        .child(header_info)
        .child(pill_btn(
            "ch-sub",
            if subscribed { t("Subscribed") } else { t("Subscribe") },
            None,
            !subscribed,
            p,
            move |s: &mut AppState, _| {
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
            },
        ));
    content = content.child(header);

    if !page.tabs.is_empty() {
        let mut tabs_row = row().w_full().gap(8.0).pb(6.0);
        for (idx, t_item) in page.tabs.iter().enumerate() {
            let cid = page.info.id.clone();
            let params = t_item.params.clone();
            tabs_row = tabs_row.child(pill_btn(
                format!("ch-tab-{idx}"),
                t_item.title.clone(),
                None,
                ch.active_tab == idx,
                p,
                move |s: &mut AppState, _| {
                    s.tab_mut().channel.active_tab = idx;
                    s.load_channel(tab_id, cid.clone(), params.clone());
                },
            ));
        }
        content = content.child(tabs_row);
    }

    if !page.sort_chips.is_empty() {
        let mut sort_row = row().w_full().gap(8.0);
        for (idx, chip) in page.sort_chips.iter().enumerate() {
            let tok = chip.token.clone();
            let serial = ch.serial;
            sort_row = sort_row.child(pill_btn(
                format!("ch-sort-{idx}"),
                chip.title.clone(),
                None,
                chip.selected,
                p,
                move |s: &mut AppState, _| {
                    let tok = tok.clone();
                    s.tab_mut().channel.loading = true;
                    std::thread::spawn(move || {
                        let res = innertube::browse_continue(&tok);
                        dispatch(move |state, _| {
                            if let Some(tab) = state.tab_by_id_mut(tab_id) {
                                if tab.channel.serial == serial {
                                    tab.channel.loading = false;
                                    if let Ok(mut np) = res {
                                        np.items = super::super::state::filter_items(np.items);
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

    let settings = store::settings_snapshot();
    let cols = if settings.grid_columns > 0 {
        settings.grid_columns as usize
    } else {
        ((width - 40.0) / 310.0).floor().clamp(1.0, 6.0) as usize
    };
    let gap = 16.0;
    let card_w = ((width - 40.0 - gap * (cols.saturating_sub(1)) as f32) / cols as f32).max(200.0);

    if page.page.items.is_empty() {
        content = content.child(empty_state(t("Nothing here yet"), "", p));
    } else {
        let mut idx = 0;
        while idx < page.page.items.len() {
            let end = (idx + cols).min(page.page.items.len());
            let mut r = row().w_full().gap(gap);
            for (offset, item) in page.page.items[idx..end].iter().enumerate() {
                let k = format!("ch-item-{}", idx + offset);
                match item {
                    Item::Video(v) => r = r.child(video_card(k, v, card_w, p, s)),
                    Item::Playlist(pl) => r = r.child(playlist_card(k, pl, card_w, p)),
                    Item::Channel(_) => {}
                }
            }
            content = content.child(r);
            idx = end;
        }
    }

    if let Some(cont) = page.page.continuation.clone() {
        let serial = ch.serial;
        let loading = ch.loading;
        content = content.child(
            row().w_full().center().py(12.0).child(pill_btn(
                "ch-more",
                if loading { t("Loading…") } else { t("Load more") },
                None,
                false,
                p,
                move |s: &mut AppState, _| {
                    if s.tab().channel.loading {
                        return;
                    }
                    s.tab_mut().channel.loading = true;
                    let tok = cont.clone();
                    std::thread::spawn(move || {
                        let res = innertube::browse_continue(&tok);
                        dispatch(move |state, _| {
                            if let Some(tab) = state.tab_by_id_mut(tab_id) {
                                if tab.channel.serial == serial {
                                    tab.channel.loading = false;
                                    if let Ok(mut np) = res {
                                        np.items = super::super::state::filter_items(np.items);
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

    content
}
