use crate::api::innertube::SearchFilter;
use crate::api::types::Item;
use crate::i18n::t;
use crate::ui::cards::{channel_row, compact_video_row, playlist_card};
use crate::ui::state::AppState;
use crate::ui::{Pal, widgets};
use rune::{El, ScrollSpec, col, row, text};

pub const SORT_OPTIONS: &[(u8, &str)] = &[
    (0, "Relevance"),
    (2, "Upload date"),
    (3, "View count"),
    (1, "Rating"),
];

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
                    sr.show_filters || !sr.filter.is_default(),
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
        let q = sr.query.clone();
        return page.child(
            col()
                .key("sr-error")
                .w_full()
                .py(40.0)
                .gap(12.0)
                .center()
                .child(text(t("Search failed")).font(p.title()).color(p.text))
                .child(text(err.as_str()).font(p.body()).color(p.danger))
                .child(widgets::accent_btn(
                    "sr-retry",
                    t("Retry"),
                    p,
                    move |s: &mut AppState, _| s.load_search(tab_id, q.clone()),
                )),
        );
    }

    if sr.loading && sr.items.is_empty() {
        return page.child(widgets::empty_state(t("Searching…"), "", p));
    }

    if sr.items.is_empty() {
        return page.child(widgets::empty_state(
            t("No results"),
            t("Try different keywords or filters."),
            p,
        ));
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
                if sr.loading {
                    t("Loading…")
                } else {
                    t("Load more")
                },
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
    let mut sort_row = row().w_full().gap(6.0).flex_wrap().center_y().child(
        text(t("Sort by")).font(p.caption()).color(p.text2),
    );
    for &(idx, lbl) in SORT_OPTIONS {
        let active = filter.sort == idx;
        sort_row = sort_row.child(widgets::pill_btn(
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

    let mut date_row = row().w_full().gap(6.0).flex_wrap().center_y().child(
        text(t("Upload date")).font(p.caption()).color(p.text2),
    );
    for (idx, lbl) in [
        (0, "Any time"),
        (1, "Last hour"),
        (2, "Today"),
        (3, "This week"),
        (4, "This month"),
        (5, "This year"),
    ] {
        let active = filter.date == idx;
        date_row = date_row.child(widgets::pill_btn(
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

    let mut kind_row = row().w_full().gap(6.0).flex_wrap().center_y().child(
        text(t("Type")).font(p.caption()).color(p.text2),
    );
    for (idx, lbl) in [
        (0, "All"),
        (1, "Video"),
        (2, "Channel"),
        (3, "Playlist"),
        (4, "Movie"),
    ] {
        let active = filter.kind == idx;
        kind_row = kind_row.child(widgets::pill_btn(
            format!("sf-kind-{idx}"),
            t(lbl),
            None,
            active,
            p,
            move |s: &mut AppState, _| {
                let q = s.tab().search.query.clone();
                s.tab_mut().search.filter.kind = idx;
                s.load_search(tab_id, q);
            },
        ));
    }

    let mut dur_row = row().w_full().gap(6.0).flex_wrap().center_y().child(
        text(t("Duration")).font(p.caption()).color(p.text2),
    );
    for (idx, lbl) in [
        (0, "Any"),
        (1, "Under 4 min"),
        (3, "4–20 min"),
        (2, "Over 20 min"),
    ] {
        let active = filter.duration == idx;
        dur_row = dur_row.child(widgets::pill_btn(
            format!("sf-dur-{idx}"),
            t(lbl),
            None,
            active,
            p,
            move |s: &mut AppState, _| {
                let q = s.tab().search.query.clone();
                s.tab_mut().search.filter.duration = idx;
                s.load_search(tab_id, q);
            },
        ));
    }

    let feat_row = row()
        .w_full()
        .gap(6.0)
        .flex_wrap()
        .center_y()
        .child(text(t("Features")).font(p.caption()).color(p.text2))
        .child(widgets::pill_btn(
            "sf-live",
            t("Live"),
            None,
            filter.live,
            p,
            move |s: &mut AppState, _| {
                let q = s.tab().search.query.clone();
                let f = &mut s.tab_mut().search.filter.live;
                *f = !*f;
                s.load_search(tab_id, q);
            },
        ))
        .child(widgets::pill_btn(
            "sf-4k",
            "4K",
            None,
            filter.four_k,
            p,
            move |s: &mut AppState, _| {
                let q = s.tab().search.query.clone();
                let f = &mut s.tab_mut().search.filter.four_k;
                *f = !*f;
                s.load_search(tab_id, q);
            },
        ))
        .child(widgets::pill_btn(
            "sf-hd",
            "HD",
            None,
            filter.hd,
            p,
            move |s: &mut AppState, _| {
                let q = s.tab().search.query.clone();
                let f = &mut s.tab_mut().search.filter.hd;
                *f = !*f;
                s.load_search(tab_id, q);
            },
        ))
        .child(widgets::pill_btn(
            "sf-sub",
            t("Subtitles/CC"),
            None,
            filter.subtitles,
            p,
            move |s: &mut AppState, _| {
                let q = s.tab().search.query.clone();
                let f = &mut s.tab_mut().search.filter.subtitles;
                *f = !*f;
                s.load_search(tab_id, q);
            },
        ))
        .child(widgets::pill_btn(
            "sf-cc",
            t("Creative Commons"),
            None,
            filter.creative_commons,
            p,
            move |s: &mut AppState, _| {
                let q = s.tab().search.query.clone();
                let f = &mut s.tab_mut().search.filter.creative_commons;
                *f = !*f;
                s.load_search(tab_id, q);
            },
        ))
        .child(widgets::pill_btn(
            "sf-hdr",
            "HDR",
            None,
            filter.hdr,
            p,
            move |s: &mut AppState, _| {
                let q = s.tab().search.query.clone();
                let f = &mut s.tab_mut().search.filter.hdr;
                *f = !*f;
                s.load_search(tab_id, q);
            },
        ));

    col()
        .w_full()
        .gap(8.0)
        .padding(12.0)
        .radius(10.0)
        .fill(p.surface)
        .child(sort_row)
        .child(date_row)
        .child(kind_row)
        .child(dur_row)
        .child(feat_row)
}

#[cfg(test)]
mod tests {
    use super::SORT_OPTIONS;

    #[test]
    fn sort_options_match_innertube_search_filter_enum() {
        let find = |name: &str| SORT_OPTIONS.iter().find(|(_, l)| *l == name).map(|(i, _)| *i);
        assert_eq!(find("Relevance"), Some(0));
        assert_eq!(find("Rating"), Some(1));
        assert_eq!(find("Upload date"), Some(2));
        assert_eq!(find("View count"), Some(3));
    }
}
