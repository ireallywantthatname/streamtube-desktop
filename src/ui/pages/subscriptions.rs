use crate::i18n::{t, tf};
use crate::store;
use crate::ui::cards::video_card;
use crate::ui::state::AppState;
use crate::ui::{Pal, Route, widgets};
use rune::{El, ScrollSpec, Tx, col, row, text};

pub fn view(s: &AppState, width: f32, height: f32, p: Pal) -> El {
    let tab = s.tab();
    let tab_id = tab.id;
    let subs_data = &tab.subs;
    let subs = store::subscriptions();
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
                            if show_channels { t("Feed") } else { t("Manage channels") },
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
                                tf!("Refreshing ({0}/{1})", subs_data.progress.0, subs_data.progress.1)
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
                    .child(text(sub.name).font(p.body_bold()).color(p.text))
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
                                    s.push_toast(t("Unsubscribed"));
                                },
                            )),
                    ),
            );
        }
        return page;
    }

    if !subs.is_empty() {
        let mut strip = row().w_full().gap(6.0);
        strip = strip.child(widgets::pill_btn(
            "sf-all",
            t("All"),
            None,
            subs_data.selected_channel.is_none(),
            p,
            |s: &mut AppState, _| s.tab_mut().subs.selected_channel = None,
        ));
        for sub in subs.iter().take(12) {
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
            subs_data
                .selected_channel
                .as_deref()
                .is_none_or(|cid| v.channel_id.as_deref() == Some(cid))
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
    let cols = ((inner_w / 320.0).floor() as usize).clamp(1, 5);
    let gap = 16.0;
    let card_w = ((inner_w - gap * (cols.saturating_sub(1) as f32)) / cols as f32).max(200.0);

    for chunk in filtered.chunks(cols) {
        let mut r = row().w_full().gap(gap);
        for (i, v) in chunk.iter().enumerate() {
            r = r.child(video_card(format!("subv-{i}-{}", v.id), v, card_w, p, s));
        }
        page = page.child(r);
    }

    page
}
