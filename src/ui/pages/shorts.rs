use crate::i18n::t;
use crate::ui::state::{AppState, Modal};
use crate::ui::{Pal, Route, widgets};
use rune::{Color, El, SurfaceFit, Tx, col, el, row, text};

pub fn step(s: &mut AppState, delta: i32) {
    let tab_id = s.tab().id;
    let next_video = {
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
            return;
        }
        sh.index = next_idx;
        sh.items.get(next_idx).cloned()
    };
    if let Some(v) = next_video {
        s.player_mut().play(v, None);
    }
    let near_end = s.tab().shorts.index + 3 >= s.tab().shorts.items.len();
    if near_end && s.tab().shorts.token.is_some() && !s.tab().shorts.loading {
        s.load_shorts(tab_id, None);
    }
}

pub fn view(s: &AppState, width: f32, height: f32, p: Pal) -> El {
    let sh = &s.tab().shorts;
    if sh.loading && sh.items.is_empty() {
        return widgets::empty_state(t("Loading Shorts…"), "", p);
    }
    if let Some(err) = &sh.error {
        return widgets::empty_state(t("Could not load Shorts"), err, p);
    }
    let Some(cur) = sh.items.get(sh.index) else {
        return widgets::empty_state(t("No Shorts available"), "", p);
    };

    let card_h = (height - 48.0).clamp(420.0, 820.0);
    let card_w = (card_h * 9.0 / 16.0).clamp(240.0, 460.0);
    let pl = s.player();
    let v_dl = cur.clone();
    let v_watch = cur.clone();
    let ch_id = cur.channel_id.clone();

    let stage = el()
        .key("shorts-stage")
        .size(card_w, card_h)
        .radius(16.0)
        .clip_rounded(16.0)
        .fill(Color::BLACK)
        .on_press(|s: &mut AppState| s.player_mut().toggle_pause())
        .on_wheel(|s: &mut AppState, w, _| {
            if w.dy > 12.0 {
                step(s, 1);
                return true;
            } else if w.dy < -12.0 {
                step(s, -1);
                return true;
            }
            false
        })
        .child(
            el().absolute(0.0, 0.0)
                .size(card_w, card_h)
                .native_surface(&pl.surface, SurfaceFit::Fill),
        )
        .child(
            col()
                .absolute(14.0, card_h - 110.0)
                .w(card_w - 28.0)
                .gap(4.0)
                .padding(10.0)
                .radius(10.0)
                .fill(Color::BLACK.alpha(0.56))
                .child(text(cur.title.as_str()).font(p.body_bold()).color(Color::WHITE).wrap())
                .child(text(cur.channel_name.as_str()).font(p.small()).color(Color::WHITE.alpha(0.8))),
        );

    let controls = col()
        .gap(12.0)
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
            if pl.paused { "play-fill" } else { "pause-fill" },
            t("Play / Pause"),
            p,
            |s: &mut AppState, _| s.player_mut().toggle_pause(),
        ))
        .child(widgets::icon_btn(
            "sh-dl",
            "download",
            t("Download"),
            p,
            move |s: &mut AppState, _| s.modal = Some(Modal::Download(v_dl.clone())),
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
        ))
        .child(widgets::icon_btn(
            "sh-chan",
            "circle-user",
            t("Channel"),
            p,
            move |s: &mut AppState, tx: &mut Tx| {
                if let Some(cid) = &ch_id {
                    s.navigate(Route::Channel(cid.clone()), tx);
                }
            },
        ));

    row()
        .key("shorts-page")
        .size(width, height)
        .center()
        .gap(20.0)
        .child(stage)
        .child(controls)
}
