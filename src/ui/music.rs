use super::cards::compact_video_row_with_press;
use super::image_cache::url_pixels;
use super::state::AppState;
use super::{Pal, Route, icon, widgets};
use crate::api::json::format_duration;
use crate::i18n::t;
use rune::{
    BackdropBlur, Color, Cursor, Drag, El, Phase, ScrollSpec, SurfaceFit, Tx, col, el, row, text,
};
use std::time::{Duration, Instant};

pub const MUSIC_BAR_H: f32 = 68.0;

pub fn bottom_bar(s: &AppState, width: f32, p: Pal) -> El {
    let pl = s.player();
    let Some(v) = &pl.video else {
        return el().size(0.0, 0.0);
    };
    let dur = pl.duration.max(0.0);
    let frac = if dur > 0.0 {
        (pl.time / dur).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let paused_or_eof = pl.paused || pl.eof;
    let mut art = el()
        .size(44.0, 44.0)
        .radius(6.0)
        .clip_rounded(6.0)
        .fill(p.surface2);
    if let Some(px) = url_pixels(&v.thumbnail) {
        art = art.pixels_fit(&px, SurfaceFit::Fill);
    }

    let vol_w = 80.0;
    let vol_frac = if pl.muted {
        0.0
    } else {
        (pl.volume / 100.0).clamp(0.0, 1.0) as f32
    };
    let vol_bar = el()
        .key("music-vol")
        .size(vol_w, 18.0)
        .cursor(Cursor::Pointer)
        .on_drag(move |s: &mut AppState, d: &mut Drag, _| {
            let v = ((d.x / vol_w).clamp(0.0, 1.0) * 100.0) as f64;
            match d.phase {
                Phase::Down | Phase::Move => s.player_mut().set_volume_live(v),
                Phase::Up => s.player_mut().set_volume(v),
            }
        })
        .child(
            el().absolute(0.0, 7.0)
                .size(vol_w, 4.0)
                .radius(2.0)
                .fill(p.border),
        )
        .child(
            el().absolute(0.0, 7.0)
                .size(vol_w * vol_frac, 4.0)
                .radius(2.0)
                .fill(p.accent),
        );

    col()
        .key("music-bar")
        .w(width)
        .h(MUSIC_BAR_H)
        .fill(p.surface.alpha(0.95))
        .backdrop_blur(BackdropBlur::new(16.0))
        .border_sides([1.0, 0.0, 0.0, 0.0], p.border)
        .on_wheel(|s: &mut AppState, w, _| {
            if w.dy.abs() > 0.1 {
                let d = if w.dy < 0.0 { 5.0 } else { -5.0 };
                let v = (s.player().volume + d).clamp(0.0, 100.0);
                s.player_mut().set_volume(v);
                return true;
            }
            false
        })
        .child(
            el().key("music-scrub")
                .size(width, 6.0)
                .fill(p.border)
                .cursor(Cursor::Pointer)
                .on_drag(move |s: &mut AppState, d: &mut Drag, _| {
                    let dur = s.player().duration;
                    if dur <= 0.0 {
                        return;
                    }
                    let target = ((d.x / width).clamp(0.0, 1.0) as f64) * dur;
                    match d.phase {
                        Phase::Down | Phase::Up => {
                            s.last_scrub_seek = Instant::now();
                            s.player_mut().seek_to_mode(target, true);
                        }
                        Phase::Move => {
                            if s.last_scrub_seek.elapsed() >= Duration::from_millis(90) {
                                s.last_scrub_seek = Instant::now();
                                s.player_mut().seek_to_mode(target, false);
                            }
                        }
                    }
                })
                .child(el().size(width * frac, 6.0).fill(p.accent)),
        )
        .child(
            row()
                .w(width)
                .grow(1.0)
                .px(16.0)
                .center_y()
                .justify_between()
                .child(
                    row()
                        .gap(10.0)
                        .center_y()
                        .child(widgets::icon_btn(
                            "mb-prev",
                            "skip-back",
                            t("Previous"),
                            p,
                            |s: &mut AppState, tx: &mut Tx| s.play_previous(tx),
                        ))
                        .child(widgets::icon_btn(
                            "mb-play",
                            if paused_or_eof {
                                "play-fill"
                            } else {
                                "pause-fill"
                            },
                            t("Play / Pause"),
                            p,
                            |s: &mut AppState, _| s.player_mut().toggle_pause(),
                        ))
                        .child(widgets::icon_btn(
                            "mb-next",
                            "skip-forward",
                            t("Next"),
                            p,
                            |s: &mut AppState, tx: &mut Tx| s.play_next(tx),
                        ))
                        .child(
                            text(format!(
                                "{} / {}",
                                format_duration(pl.time as u64),
                                format_duration(dur as u64)
                            ))
                            .font(p.small())
                            .color(p.text2),
                        ),
                )
                .child(
                    row()
                        .gap(10.0)
                        .center_y()
                        .cursor(Cursor::Pointer)
                        .on_press(|s: &mut AppState| {
                            s.music_now_playing = !s.music_now_playing;
                        })
                        .child(art)
                        .child(
                            col()
                                .max_w(320.0)
                                .gap(2.0)
                                .child(
                                    text(v.title.as_str())
                                        .font(p.body_bold())
                                        .color(p.text)
                                        .truncate(),
                                )
                                .child(
                                    text(v.channel_name.as_str())
                                        .font(p.small())
                                        .color(p.text2)
                                        .truncate(),
                                ),
                        ),
                )
                .child(
                    row()
                        .gap(8.0)
                        .center_y()
                        .child(widgets::icon_btn(
                            "mb-mute",
                            if pl.muted { "volume-x" } else { "volume-2" },
                            t("Mute"),
                            p,
                            |s: &mut AppState, _| s.player_mut().toggle_mute(),
                        ))
                        .child(vol_bar)
                        .child(widgets::icon_btn(
                            "mb-close",
                            "x",
                            t("Close music mode"),
                            p,
                            |s: &mut AppState, _| {
                                s.music_mode = false;
                                s.music_now_playing = false;
                                if !matches!(s.tab().route(), Route::Watch { .. }) && !s.pip_open {
                                    s.player_mut().stop();
                                }
                            },
                        )),
                ),
        )
}

pub fn now_playing_view(s: &AppState, width: f32, height: f32, p: Pal) -> El {
    let pl = s.player();
    let Some(v) = &pl.video else {
        return widgets::empty_state(
            t("Nothing playing"),
            t("Pick a song or video to start listening"),
            p,
        );
    };
    let art_size = (width * 0.34).clamp(240.0, 440.0);
    if !pl.audio_only && !s.is_pip_player(pl.id) {
        pl.update_render_size(art_size, art_size, s.scale_factor);
    }
    let mut visual = el()
        .size(art_size, art_size)
        .radius(16.0)
        .clip_rounded(16.0)
        .fill(p.surface);
    if !pl.audio_only {
        visual = visual.native_surface(&pl.surface, SurfaceFit::Fit);
    } else if let Some(px) = url_pixels(&v.thumbnail) {
        visual = visual.pixels_fit(&px, SurfaceFit::Fill);
    }

    let vid_id = v.id.clone();
    let left = col()
        .grow(1.0)
        .min_w(0.0)
        .h(height)
        .center()
        .gap(16.0)
        .padding(24.0)
        .child(visual)
        .child(text(v.title.as_str()).font(p.heading()).color(p.text).wrap())
        .child(text(v.channel_name.as_str()).font(p.body()).color(p.text2))
        .child(
            row()
                .gap(8.0)
                .child(widgets::pill_btn(
                    "np-mode",
                    if pl.audio_only {
                        t("Show video")
                    } else {
                        t("Audio only")
                    },
                    Some("headphones"),
                    pl.audio_only,
                    p,
                    |s: &mut AppState, _| {
                        let next = !s.player().audio_only;
                        s.player_mut().set_audio_only(next);
                    },
                ))
                .child(widgets::pill_btn(
                    "np-watch",
                    t("Open watch page"),
                    Some("external-link"),
                    false,
                    p,
                    move |s: &mut AppState, tx: &mut Tx| {
                        s.music_now_playing = false;
                        s.navigate(
                            Route::Watch {
                                id: vid_id.clone(),
                                playlist: None,
                                start: None,
                            },
                            tx,
                        );
                    },
                )),
        );

    let loop_on = pl.loop_queue;
    let mut q_col = col()
        .key("music-queue")
        .w(380.0)
        .h(height)
        .padding(16.0)
        .gap(8.0)
        .scroll(ScrollSpec::default())
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .child(text(t("Up next")).font(p.title()).color(p.text))
                .child(
                    row()
                        .gap(4.0)
                        .child(widgets::icon_btn(
                            "mq-shuf",
                            "shuffle",
                            t("Shuffle"),
                            p,
                            |s: &mut AppState, _| s.player_mut().shuffle_queue(),
                        ))
                        .child(
                            el().key("mq-loop")
                                .role("button")
                                .label(t("Loop queue"))
                                .size(36.0, 36.0)
                                .radius(18.0)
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
                                    18.0,
                                    if loop_on { p.accent } else { p.text },
                                )),
                        ),
                ),
        );
    for (i, item) in pl.queue.iter().enumerate() {
        let active = pl.queue_pos == Some(i);
        let vid = item.clone();
        q_col = q_col.child(compact_video_row_with_press(
            format!("mq-{i}"),
            item,
            active,
            p,
            move |s: &mut AppState, _| {
                let p = s.player_mut();
                p.queue_pos = Some(i);
                p.play(vid.clone(), None);
            },
        ));
    }

    row()
        .key("music-now-playing")
        .size(width, height)
        .fill(p.bg)
        .child(left)
        .child(q_col)
}
