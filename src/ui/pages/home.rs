use crate::api::innertube;
use crate::api::types::Item;
use crate::i18n::t;
use crate::store;
use crate::ui::cards::{channel_row, playlist_card, video_card};
use crate::ui::state::AppState;
use crate::ui::{Pal, Route, widgets};
use rune::{El, ScrollSpec, Tx, col, row, text};

pub fn view(s: &AppState, width: f32, height: f32, p: Pal) -> El {
    let tab = s.tab();
    let tab_id = tab.id;
    let route = tab.route();
    let is_home = route == Route::Home;
    let settings = store::settings_snapshot();

    let mut page = col()
        .key("home-page")
        .size(width, height)
        .padding(20.0)
        .gap(16.0)
        .scroll(ScrollSpec::default());

    if is_home {
        let mut chips = row()
            .key("home-chips")
            .w_full()
            .gap(8.0)
            .scroll_x()
            .scroll_x_wheel(true);
        let mut labels: Vec<String> = vec![t("All").into(), t("Recently uploaded").into()];
        if !settings.hide_explore {
            for (name, _) in innertube::EXPLORE {
                labels.push(t(name).into());
            }
        }
        for (idx, lbl) in labels.into_iter().enumerate() {
            let active = tab.home.chip == idx;
            chips = chips.child(widgets::pill_btn(
                format!("chip-{idx}"),
                lbl,
                None,
                active,
                p,
                move |s: &mut AppState, _: &mut Tx| {
                    s.load_home(tab_id, idx);
                },
            ));
        }
        page = page.child(chips);
    } else if let Route::Explore(idx) = route {
        let title = innertube::EXPLORE.get(idx).map(|e| t(e.0)).unwrap_or("");
        page = page.child(text(title).font(p.heading()).color(p.text));
    }

    if let Some(err) = &tab.home.error {
        let retry_route = route.clone();
        page = page.child(
            col()
                .key("home-error")
                .w_full()
                .py(40.0)
                .gap(12.0)
                .center()
                .child(text(err.as_str()).font(p.body()).color(p.danger))
                .child(widgets::accent_btn(
                    "home-retry",
                    t("Retry"),
                    p,
                    move |s: &mut AppState, _| match retry_route {
                        Route::Explore(idx) => s.load_explore(tab_id, idx),
                        _ => {
                            let chip = s.tab().home.chip;
                            s.load_home(tab_id, chip);
                        }
                    },
                )),
        );
        return page;
    }

    if tab.home.loading && tab.home.items.is_empty() {
        return page.child(widgets::empty_state(t("Loading feed…"), "", p).key("home-loading"));
    }

    if tab.home.items.is_empty() {
        let subtitle = if crate::incognito::active() {
            t("Incognito mode hides personalized recommendations. Use Search or Explore to browse.")
        } else {
            t("Watch a few videos, search, or subscribe to channels to fill your Home feed.")
        };
        return page.child(
            widgets::empty_state(t("Nothing here yet"), subtitle, p).key("home-empty"),
        );
    }

    let inner_w = (width - 40.0).max(300.0);
    let configured = settings.grid_columns as usize;
    let cols = if configured > 0 {
        configured.clamp(1, 6)
    } else {
        ((inner_w / 320.0).floor() as usize).clamp(1, 5)
    };
    let gap = 16.0;
    let card_w = ((inner_w - gap * (cols.saturating_sub(1) as f32)) / cols as f32).max(200.0);

    let mut grid_rows = col().key("home-grid").w_full().gap(20.0);
    let mut row_items = Vec::with_capacity(cols);
    let mut row_num = 0usize;
    for (idx, item) in tab.home.items.iter().enumerate() {
        match item {
            Item::Video(v) => {
                row_items.push(video_card(format!("hv-{idx}-{}", v.id), v, card_w, p, s));
            }
            Item::Playlist(pl) => {
                row_items.push(playlist_card(format!("hp-{idx}-{}", pl.id), pl, card_w, p));
            }
            Item::Channel(ch) => {
                if !row_items.is_empty() {
                    let mut r = row().key(format!("home-row-{row_num}")).w_full().gap(gap);
                    row_num += 1;
                    for c in row_items.drain(..) {
                        r = r.child(c);
                    }
                    grid_rows = grid_rows.child(r);
                }
                grid_rows = grid_rows.child(channel_row(format!("hc-{idx}-{}", ch.id), ch, p, s));
                continue;
            }
        }
        if row_items.len() == cols {
            let mut r = row().key(format!("home-row-{row_num}")).w_full().gap(gap);
            row_num += 1;
            for c in row_items.drain(..) {
                r = r.child(c);
            }
            grid_rows = grid_rows.child(r);
        }
    }
    if !row_items.is_empty() {
        let mut r = row().key(format!("home-row-{row_num}")).w_full().gap(gap);
        for c in row_items.drain(..) {
            r = r.child(c);
        }
        grid_rows = grid_rows.child(r);
    }

    page = page.child(grid_rows);

    if tab.home.continuation.is_some() {
        page = page.child(
            row()
                .key("home-more-wrap")
                .w_full()
                .py(12.0)
                .center()
                .child(widgets::pill_btn(
                    "home-more",
                    if tab.home.loading {
                        t("Loading…")
                    } else {
                        t("Load more")
                    },
                    None,
                    false,
                    p,
                    move |s: &mut AppState, _| s.load_home_more(tab_id),
                )),
        );
    }

    page
}
