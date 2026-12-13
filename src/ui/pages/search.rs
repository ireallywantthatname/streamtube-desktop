use crate::api::innertube::SearchFilter;
use crate::api::types::Item;
use crate::i18n::t;
use crate::ui::cards::{channel_row, compact_video_row, playlist_card};
use crate::ui::state::AppState;
use crate::ui::{Pal, widgets};
use rune::{El, ScrollSpec, col, row, text};

pub fn view(s: &AppState, width: f32, height: f32, p: Pal) -> El {
    let tab = s.tab();
    let tab_id = tab.id;
    let sr = &tab.search;

    let mut page = col()
        .key("search-page")
        .size(width, height)
        .padding(20.0)
        .gap(14.0)
        .scroll(ScrollSpec::default())
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .child(
                    text(format!("{}: {}", t("Search"), sr.query))
                        .font(p.heading())
                        .color(p.text),
                )
                .child(widgets::pill_btn(
                    "sr-filters-btn",
                    t("Filters"),
                    Some("settings"),
                    sr.show_filters,
                    p,
                    |s: &mut AppState, _| {
                        s.tab_mut().search.show_filters = !s.tab().search.show_filters;
                    },
                )),
        );

    if sr.show_filters {
        page = page.child(filter_bar(tab_id, &sr.filter, p));
    }

    if let Some(err) = &sr.error {
        return page.child(widgets::empty_state(t("Search failed"), err, p));
    }

    if sr.loading && sr.items.is_empty() {
        return page.child(widgets::empty_state(t("Searching…"), "", p));
    }

    if sr.items.is_empty() {
        return page.child(widgets::empty_state(t("No results"), t("Try different keywords or filters."), p));
    }

    for (i, item) in sr.items.iter().enumerate() {
        match item {
            Item::Video(v) => {
                page = page.child(compact_video_row(format!("sv-{i}-{}", v.id), v, false, p));
            }
            Item::Channel(ch) => {
                page = page.child(channel_row(format!("sc-{i}-{}", ch.id), ch, p, s));
            }
            Item::Playlist(pl) => {
                page = page.child(playlist_card(format!("sp-{i}-{}", pl.id), pl, 320.0, p));
            }
        }
    }

    if sr.continuation.is_some() {
        page = page.child(
            row().w_full().py(12.0).center().child(widgets::pill_btn(
                "sr-more",
                if sr.loading { t("Loading…") } else { t("Load more") },
                None,
                false,
                p,
                move |s: &mut AppState, _| s.load_search_more(tab_id),
            )),
        );
    }

    page
}

fn filter_bar(tab_id: u64, filter: &SearchFilter, p: Pal) -> El {
    let mut r = row().w_full().gap(8.0).padding(10.0).radius(10.0).fill(p.surface);
    for (idx, lbl) in [(0, "Relevance"), (1, "Upload date"), (2, "View count"), (3, "Rating")] {
        let active = filter.sort == idx;
        r = r.child(widgets::pill_btn(
            format!("sf-sort-{idx}"),
            t(lbl),
            None,
            active,
            p,
            move |s: &mut AppState, _| {
                let q = s.tab().search.query.clone();
                s.tab_mut().search.filter.sort = idx;
                s.load_search(tab_id, q);
            },
        ));
    }
    for (idx, lbl) in [(0, "Any time"), (1, "Last hour"), (2, "Today"), (3, "This week"), (4, "This month")] {
        let active = filter.date == idx;
        r = r.child(widgets::pill_btn(
            format!("sf-date-{idx}"),
            t(lbl),
            None,
            active,
            p,
            move |s: &mut AppState, _| {
                let q = s.tab().search.query.clone();
                s.tab_mut().search.filter.date = idx;
                s.load_search(tab_id, q);
            },
        ));
    }
    r
}
