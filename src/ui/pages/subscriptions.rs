use crate::api::auth;
use crate::i18n::{t, tf};
use crate::store;
use crate::ui::cards::video_card;
use crate::ui::state::AppState;
use crate::ui::{Pal, Route, widgets};
use rune::{El, ScrollSpec, Tx, col, row, text};

pub fn view(s: &AppState, width: f32, height: f32, p: Pal) -> El {
    if crate::incognito::active() {
        return col()
            .key("subs-page")
            .size(width, height)
            .padding(20.0)
            .child(widgets::empty_state(
                t("Incognito mode"),
                t("Subscriptions are hidden while Incognito is active."),
                p,
            ));
    }

    let tab = s.tab();
    let tab_id = tab.id;
    let subs_data = &tab.subs;
    let subs = &s.cached_subs;
    let show_channels = tab.route() == Route::Channels;

    let mut page = col()
        .key("subs-page")
        .size(width, height)
        .padding(20.0)
        .gap(16.0)
        .scroll(ScrollSpec::default())
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .child(
                    text(if show_channels {
                        t("Channels")
                    } else {
                        t("Subscriptions")
                    })
                    .font(p.heading())
                    .color(p.text),
                )
                .child(
                    row()
                        .gap(8.0)
                        .child(widgets::pill_btn(
                            "sub-toggle-ch",
                            if show_channels {
                                t("Feed")
                            } else {
                                t("Manage channels")
                            },
                            None,
                            false,
                            p,
                            move |s: &mut AppState, tx: &mut Tx| {
                                s.navigate(
                                    if show_channels {
                                        Route::Subscriptions
                                    } else {
                                        Route::Channels
                                    },
                                    tx,
                                );
                            },
                        ))
                        .child(widgets::accent_btn(
                            "sub-refresh",
                            if subs_data.refreshing {
                                if subs_data.progress.1 > 0 {
                                    tf!(
                                        "Refreshing ({0}/{1})",
                                        subs_data.progress.0,
                                        subs_data.progress.1
                                    )
                                } else {
                                    t("Refreshing…").to_string()
                                }
                            } else {
                                t("Refresh").to_string()
                            },
                            p,
                            move |s: &mut AppState, _| {
                                if !s.tab().subs.refreshing {
                                    s.load_subscriptions(tab_id, true);
                                }
                            },
                        )),
                ),
        );

    if show_channels {
        if subs.is_empty() {
            return page.child(widgets::empty_state(
                t("No subscriptions yet"),
                t("Subscribe to channels or import from YouTube Takeout / FreeTube in Settings."),
                p,
            ));
        }
        for sub in subs {
            let cid = sub.channel_id.clone();
            let cid2 = cid.clone();
            page = page.child(
                row()
                    .key(format!("sub-row-{cid}"))
                    .w_full()
                    .padding(12.0)
                    .radius(10.0)
                    .fill(p.surface)
                    .center_y()
                    .justify_between()
                    .child(text(sub.name.as_str()).font(p.body_bold()).color(p.text))
                    .child(
                        row()
                            .gap(8.0)
                            .child(widgets::pill_btn(
                                format!("sub-open-{cid}"),
                                t("Open"),
                                None,
                                false,
                                p,
                                move |s: &mut AppState, tx: &mut Tx| {
                                    s.navigate(Route::Channel(cid.clone()), tx);
                                },
                            ))
                            .child(widgets::pill_btn(
                                format!("sub-rm-{cid2}"),
                                t("Unsubscribe"),
                                None,
                                false,
                                p,
                                move |s: &mut AppState, _| {
                                    store::unsubscribe(&cid2);
                                    s.refresh_store_caches();
                                    if auth::signed_in() {
                                        let id = cid2.clone();
                                        std::thread::spawn(move || {
                                            let _ = auth::subscribe(&id, false);
                                        });
                                    }
                                    s.push_toast(t("Unsubscribed"));
                                },
                            )),
                    ),
            );
        }
        return page;
    }

    let profiles = store::profiles();
    if !profiles.is_empty() {
        let mut prof_row = row().w_full().gap(6.0).flex_wrap().center_y();
        prof_row = prof_row.child(widgets::pill_btn(
            "sp-prof-all",
            t("All profiles"),
            None,
            subs_data.selected_profile.is_none(),
            p,
            move |s: &mut AppState, _| {
                s.tab_mut().subs.selected_profile = None;
                s.load_subscriptions(tab_id, false);
            },
        ));
        for prof in profiles {
            let pid = prof.id;
            let active = subs_data.selected_profile == Some(pid);
            prof_row = prof_row.child(widgets::pill_btn(
                format!("sp-prof-{pid}"),
                prof.name.clone(),
                None,
                active,
                p,
                move |s: &mut AppState, _| {
                    s.tab_mut().subs.selected_profile = Some(pid);
                    s.load_subscriptions(tab_id, false);
                },
            ));
            if active {
                prof_row = prof_row.child(widgets::icon_btn(
                    format!("sp-prof-del-{pid}"),
                    "trash-2",
                    t("Delete profile"),
                    p,
                    move |s: &mut AppState, _| {
                        store::delete_profile(pid);
                        s.tab_mut().subs.selected_profile = None;
                        s.load_subscriptions(tab_id, false);
                        s.push_toast(t("Profile deleted"));
                    },
                ));
            }
        }
        page = page.child(prof_row);
    }

    let mut kind_row = row().w_full().gap(6.0).flex_wrap();
    for (k, lbl) in [(0u8, "All"), (1, "Videos"), (2, "Shorts"), (3, "Live")] {
        kind_row = kind_row.child(widgets::pill_btn(
            format!("sk-{k}"),
            t(lbl),
            None,
            subs_data.content_filter == k,
            p,
            move |s: &mut AppState, _| s.tab_mut().subs.content_filter = k,
        ));
    }
    page = page.child(kind_row);

    if !subs.is_empty() {
        let mut strip = row().w_full().gap(6.0).flex_wrap();
        strip = strip.child(widgets::pill_btn(
            "sf-all",
            t("All"),
            None,
            subs_data.selected_channel.is_none(),
            p,
            |s: &mut AppState, _| s.tab_mut().subs.selected_channel = None,
        ));
        for sub in subs {
            let cid = sub.channel_id.clone();
            let active = subs_data.selected_channel.as_deref() == Some(cid.as_str());
            strip = strip.child(widgets::pill_btn(
                format!("sf-{cid}"),
                sub.name.clone(),
                None,
                active,
                p,
                move |s: &mut AppState, _| s.tab_mut().subs.selected_channel = Some(cid.clone()),
            ));
        }
        page = page.child(strip);
    }

    let filtered: Vec<_> = subs_data
        .videos
        .iter()
        .filter(|v| {
            let ch_ok = subs_data
                .selected_channel
                .as_deref()
                .is_none_or(|cid| v.channel_id.as_deref() == Some(cid));
            let kind_ok = match subs_data.content_filter {
                1 => !v.is_short && !v.is_live,
                2 => v.is_short,
                3 => v.is_live,
                _ => true,
            };
            ch_ok && kind_ok
        })
        .collect();

    if filtered.is_empty() {
        return page.child(widgets::empty_state(
            t("No videos in your feed"),
            t("Subscribe to channels and click Refresh to load recent uploads."),
            p,
        ));
    }

    let inner_w = (width - 40.0).max(300.0);
    let configured = store::settings_snapshot().grid_columns as usize;
    let cols = if configured > 0 {
        configured.clamp(1, 6)
    } else {
        ((inner_w / 320.0).floor() as usize).clamp(1, 5)
    };
    let gap = 16.0;
    let card_w = ((inner_w - gap * (cols.saturating_sub(1) as f32)) / cols as f32).max(200.0);

    for (chunk_idx, chunk) in filtered.chunks(cols).enumerate() {
        let mut r = row().key(format!("sub-row-{chunk_idx}")).w_full().gap(gap);
        for (i, v) in chunk.iter().enumerate() {
            let gidx = chunk_idx * cols + i;
            r = r.child(video_card(format!("subv-{gidx}-{}", v.id), v, card_w, p, s));
        }
        page = page.child(r);
    }

    page
}
