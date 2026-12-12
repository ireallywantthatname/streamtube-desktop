use super::aspect;
use super::controller::{EQ_PRESETS, KeyboardFeedback, eq_label};
use crate::api::annotations::{Action as AnnAction, Kind as AnnKind};
use crate::api::json::format_duration;
use crate::api::services;
use crate::api::types::EndScreenTarget;
use crate::i18n::{t, tf};
use crate::store;
use crate::ui::ambient::glow_backdrop;
use crate::ui::state::{AppState, ContextMenu, PlayerMenu, WatchSidePanel};
use crate::ui::{Pal, Route, icon};
use rune::tok::motion;
use rune::{BackdropBlur, Color, Cursor, Drag, El, Phase, SurfaceFit, Tx, col, el, row, text};

pub fn playback_error_message(error: &str) -> String {
    if let Some((_, signed_in_error)) = error.rsplit_once("\nyt-dlp (signed in): ") {
        return if crate::api::streams::verification_requested(signed_in_error) {
            t("YouTube requested verification again when opening this video with your account.").into()
        } else if signed_in_error == "No playable stream found" {
            t("No playable stream found").into()
        } else {
            crate::ui::friendly_error(signed_in_error)
        };
    }
    if error == "No playable stream found" {
        return t("No playable stream found").into();
    }
    let lower = error.to_ascii_lowercase();
    if lower.contains("sign in to confirm") && (lower.contains("not a bot") || lower.contains("your age")) {
        let msg = if crate::incognito::active() {
            "YouTube blocked anonymous playback for this video. Turn off Incognito to play it with your account."
        } else if crate::api::web::connected() {
            "YouTube requested verification before providing a video stream."
        } else {
            "YouTube blocked anonymous playback for this video. Connect “YouTube watch history” in Settings to play it with your account, or try another network."
        };
        return t(msg).into();
    }
    crate::ui::friendly_error(error)
}

pub fn player_view(s: &AppState, width: f32, height: f32, p: Pal, compact: bool) -> El {
    let pl = s.player();
    let settings = store::settings_snapshot();
    let mode = aspect::Mode::parse(&settings.aspect_mode);
    let fit = match mode {
        aspect::Mode::Fill | aspect::Mode::Auto => SurfaceFit::Fill,
        _ => SurfaceFit::Fit,
    };
    let radius = if s.fullscreen || s.theater || compact { 0.0 } else { 12.0 };
    let show_controls = s.controls_visible();

    let mut stage = el()
        .key("player-stage")
        .size(width, height)
        .radius(radius)
        .clip_rounded(radius)
        .fill(Color::BLACK)
        .on_hover_change(|s: &mut AppState, inside, _| {
            s.player_hovered = inside;
            if inside {
                s.bump_controls();
            }
        })
        .on_pointer_move_local(|s: &mut AppState, _, _| {
            s.bump_controls();
        })
        .on_press(|s: &mut AppState| {
            s.bump_controls();
            s.player_menu = None;
            s.context_menu = None;
            let p = s.player_mut();
            p.toggle_pause();
            let fb = if p.paused {
                KeyboardFeedback::Pause
            } else {
                KeyboardFeedback::Play
            };
            p.show_feedback(fb);
        })
        .on_double_press(|s: &mut AppState, tx: &mut Tx| {
            if store::settings_snapshot().double_click_fullscreen {
                s.fullscreen = !s.fullscreen;
                tx.set_full_screen(s.fullscreen);
            }
        })
        .on_secondary_press(|s: &mut AppState, pt, _| {
            s.context_menu = Some(ContextMenu {
                x: pt.x,
                y: pt.y,
                video: s.player().video.clone(),
                for_player: true,
            });
        })
        .on_wheel(|s: &mut AppState, w, _| {
            if w.dy.abs() > 0.1 {
                let delta = if w.dy < 0.0 { 5.0 } else { -5.0 };
                let vol = (s.player().volume + delta).clamp(0.0, 100.0);
                s.player_mut().set_volume(vol);
                s.show_feedback(KeyboardFeedback::Volume(vol));
                s.bump_controls();
                return true;
            }
            false
        });

    if !pl.audio_only {
        stage = stage.child(
            el().key("video-surface")
                .absolute(0.0, 0.0)
                .size(width, height)
                .native_surface(&pl.surface, fit),
        );
    } else {
        stage = stage.child(
            col()
                .key("audio-only-stage")
                .absolute(0.0, 0.0)
                .size(width, height)
                .center()
                .gap(12.0)
                .fill(Color::srgb(0x141418))
                .child(icon("headphones", 48.0, p.accent))
                .child(text(t("Audio only")).font(p.title()).color(Color::WHITE))
                .child(
                    text(pl.video.as_ref().map(|v| v.title.as_str()).unwrap_or(""))
                        .font(p.body())
                        .color(Color::WHITE.alpha(0.7)),
                ),
        );
    }

    if settings.annotations && !compact {
        stage = stage.child(annotations_overlay(s, width, height, p));
    }

    if !compact && pl.duration > 20.0 && pl.time >= pl.duration - 20.0 && !pl.endscreen.is_empty() {
        stage = stage.child(endscreen_overlay(s, width, height, p));
    }

    if settings.show_player_title && show_controls && !compact {
        if let Some(v) = &pl.video {
            stage = stage.child(
                row()
                    .key("player-top-bar")
                    .absolute(0.0, 0.0)
                    .w(width)
                    .px(16.0)
                    .py(12.0)
                    .gradient(Color::BLACK.alpha(0.72), Color::TRANSPARENT)
                    .child(
                        text(v.title.as_str())
                            .font(p.title())
                            .color(Color::WHITE)
                            .truncate(),
                    ),
            );
        }
    }

    if pl.loading || pl.buffering {
        stage = stage.child(
            el().key("player-loading")
                .absolute(0.0, 0.0)
                .size(width, height)
                .center()
                .child(
                    row()
                        .px(16.0)
                        .py(10.0)
                        .gap(8.0)
                        .radius(20.0)
                        .fill(Color::BLACK.alpha(0.65))
                        .backdrop_blur(BackdropBlur::new(12.0))
                        .child(icon("loader-circle", 18.0, Color::WHITE))
                        .child(text(t("Loading…")).font(p.body()).color(Color::WHITE)),
                ),
        );
    }

    if let Some(err) = &pl.error {
        let msg = playback_error_message(err);
        stage = stage.child(
            col()
                .key("player-error")
                .absolute(0.0, 0.0)
                .size(width, height)
                .center()
                .gap(12.0)
                .padding(24.0)
                .fill(Color::BLACK.alpha(0.78))
                .child(icon("circle-alert", 32.0, p.danger))
                .child(text(msg).font(p.body()).color(Color::WHITE).wrap())
                .child(
                    row()
                        .gap(8.0)
                        .child(osd_pill("retry-btn", t("Retry"), p, |s: &mut AppState, _| {
                            if let Some(v) = s.player().video.clone() {
                                let t_pos = s.player().time;
                                s.player_mut().play(v, Some(t_pos));
                            }
                        }))
                        .child(osd_pill(
                            "ext-btn",
                            t("Open in external player"),
                            p,
                            |s: &mut AppState, _| {
                                if let Some(v) = s.player().video.clone() {
                                    crate::downloads::open_external_at(&v.id, s.player().time);
                                }
                            },
                        )),
                ),
        );
    }

    if let Some(fb) = pl.active_feedback() {
        stage = stage.child(feedback_overlay(fb, width, height, p));
    }

    if let Some(seg) = &pl.sb_prompt {
        let cat = services::sponsor_category_name(&seg.category);
        stage = stage.child(
            row()
                .key("sb-prompt")
                .absolute((width - 280.0).max(12.0), (height - 110.0).max(12.0))
                .px(14.0)
                .py(8.0)
                .gap(10.0)
                .center_y()
                .radius(20.0)
                .fill(Color::BLACK.alpha(0.76))
                .backdrop_blur(BackdropBlur::new(14.0))
                .border(1.0, Color::WHITE.alpha(0.18))
                .child(text(tf!("Skip {0}?", t(cat))).font(p.body_bold()).color(Color::WHITE))
                .child(osd_pill("sb-skip", t("Skip"), p, |s: &mut AppState, _| {
                    s.player_mut().skip_sb_prompt();
                }))
                .child(osd_btn("sb-dismiss", "x", t("Dismiss"), |s: &mut AppState, _| {
                    s.player_mut().dismiss_sb_prompt();
                })),
        );
    }

    if let Some(target) = pl.jump_ahead_target() {
        if show_controls && !compact {
            stage = stage.child(
                el().key("jump-ahead")
                    .absolute((width - 150.0).max(12.0), (height - 112.0).max(12.0))
                    .child(osd_pill(
                        "jump-ahead-btn",
                        t("Jump ahead"),
                        p,
                        move |s: &mut AppState, _| {
                            s.player_mut().seek_to(target);
                        },
                    )),
            );
        }
    }

    if pl.show_stats && !compact {
        stage = stage.child(stats_overlay(s, p));
    }

    if let Some(menu) = s.player_menu {
        if !compact {
            stage = stage.child(gear_menu(s, menu, width, height, p));
        }
    }

    if show_controls {
        stage = stage.child(controls_bar(s, width, height, p, compact));
    }

    el().key("player-root")
        .size(width, height)
        .child(glow_backdrop(pl.ambient, settings.ambient_mode && !compact, p.dark))
        .child(stage)
}

fn feedback_overlay(fb: KeyboardFeedback, width: f32, height: f32, p: Pal) -> El {
    let (ic, label) = match fb {
        KeyboardFeedback::Play => ("play-fill", String::new()),
        KeyboardFeedback::Pause => ("pause-fill", String::new()),
        KeyboardFeedback::Mute(true) => ("volume-x", t("Muted").to_string()),
        KeyboardFeedback::Mute(false) => ("volume-2", format!("{}%", 100)),
        KeyboardFeedback::Volume(v) => ("volume-2", format!("{}%", v.round() as i32)),
        KeyboardFeedback::Seek(d) => (
            if d >= 0.0 { "fast-forward" } else { "skip-back" },
            format!("{:+.0}s", d),
        ),
        KeyboardFeedback::Speed(sp) => ("fast-forward", format!("{sp:.2}x")),
    };
    let mut pill = row()
        .px(18.0)
        .py(12.0)
        .gap(8.0)
        .center()
        .radius(28.0)
        .fill(Color::BLACK.alpha(0.72))
        .backdrop_blur(BackdropBlur::new(14.0))
        .child(icon(ic, 24.0, Color::WHITE));
    if !label.is_empty() {
        pill = pill.child(text(label).font(p.title()).color(Color::WHITE));
    }
    el().key("player-feedback")
        .absolute(0.0, 0.0)
        .size(width, height)
        .center()
        .child(pill)
}

fn annotations_overlay(s: &AppState, width: f32, height: f32, p: Pal) -> El {
    let pl = s.player();
    let t_now = pl.time;
    let mut layer = el()
        .key("annotations-layer")
        .absolute(0.0, 0.0)
        .size(width, height);
    for ann in pl.annotations.iter() {
        if !ann.visible_at(t_now) || ann.text.trim().is_empty() {
            continue;
        }
        let ax = (ann.x * width).clamp(0.0, (width - 40.0).max(0.0));
        let ay = (ann.y * height).clamp(0.0, (height - 24.0).max(0.0));
        let aw = (ann.w * width).clamp(60.0, width - ax);
        let ah = (ann.h * height).clamp(24.0, height - ay);
        let bg = Color::srgb(ann.bg).alpha(ann.bg_alpha.clamp(0.25, 0.92));
        let fg = Color::srgb(ann.fg);
        let mut box_el = el()
            .key(format!("ann-{}", ann.id))
            .absolute(ax, ay)
            .w(aw)
            .min_h(ah)
            .px(8.0)
            .py(4.0)
            .radius(if ann.kind == AnnKind::Highlight { 4.0 } else { 8.0 })
            .fill(bg)
            .border(1.0, Color::WHITE.alpha(0.25))
            .child(text(ann.text.as_str()).font(p.small()).color(fg).wrap());
        if let Some(act) = ann.action.clone() {
            box_el = box_el.cursor(Cursor::Pointer).on_press(move |s: &mut AppState, tx: &mut Tx| {
                match &act {
                    AnnAction::YouTube(url) => {
                        if let Some(route) = crate::ui::app::route_from_link(url) {
                            s.navigate(route, tx);
                        } else {
                            crate::ui::open_web(url);
                        }
                    }
                    AnnAction::Seek(sec) => s.player_mut().seek_to(*sec),
                    AnnAction::Web(url) => crate::ui::open_web(url),
                }
            });
        }
        layer = layer.child(box_el);
    }
    layer
}

fn endscreen_overlay(s: &AppState, width: f32, height: f32, p: Pal) -> El {
    let pl = s.player();
    let mut layer = el()
        .key("endscreen-layer")
        .absolute(0.0, 0.0)
        .size(width, height);
    for (i, card) in pl.endscreen.iter().enumerate() {
        let cx = (card.left * width).clamp(8.0, (width - 140.0).max(8.0));
        let cy = (card.top * height).clamp(8.0, (height - 100.0).max(8.0));
        let cw = (card.width * width).clamp(110.0, 260.0);
        let ch = (cw / card.aspect_ratio.max(0.5)).clamp(64.0, 180.0);
        let target = card.target.clone();
        let mut el_card = col()
            .key(format!("end-{i}"))
            .absolute(cx, cy)
            .size(cw, ch)
            .radius(10.0)
            .clip_rounded(10.0)
            .fill(Color::BLACK.alpha(0.75))
            .border(1.5, Color::WHITE.alpha(0.3))
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut AppState, tx: &mut Tx| match &target {
                Some(EndScreenTarget::Video { id, playlist_id }) => {
                    s.navigate(
                        Route::Watch {
                            id: id.clone(),
                            playlist: playlist_id.clone(),
                            start: None,
                        },
                        tx,
                    );
                }
                Some(EndScreenTarget::Playlist { id, .. }) => s.navigate(Route::Playlist(id.clone()), tx),
                Some(EndScreenTarget::Channel { id }) => s.navigate(Route::Channel(id.clone()), tx),
                None => {}
            });
        if let Some(img) = &card.image {
            if let Some(px) = crate::ui::image_cache::url_pixels(img) {
                el_card = el_card.pixels_fit(&px, SurfaceFit::Fill);
            }
        }
        el_card = el_card.child(
            el().absolute(0.0, ch - 34.0)
                .w(cw)
                .px(8.0)
                .py(6.0)
                .fill(Color::BLACK.alpha(0.72))
                .child(text(card.title.as_str()).font(p.caption()).color(Color::WHITE).truncate()),
        );
        layer = layer.child(el_card);
    }
    layer
}

fn stats_overlay(s: &AppState, p: Pal) -> El {
    let rows = s.player().stats();
    let mut box_col = col()
        .key("stats-for-nerds")
        .absolute(14.0, 14.0)
        .w(340.0)
        .padding(12.0)
        .gap(5.0)
        .radius(10.0)
        .fill(Color::BLACK.alpha(0.82))
        .backdrop_blur(BackdropBlur::new(14.0))
        .border(1.0, Color::WHITE.alpha(0.16))
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .child(text(t("Stats for nerds")).font(p.body_bold()).color(Color::WHITE))
                .child(osd_btn("stats-close", "x", t("Close"), |s: &mut AppState, _| {
                    s.player_mut().show_stats = false;
                })),
        );
    for (k, v) in rows {
        box_col = box_col.child(
            row()
                .w_full()
                .justify_between()
                .gap(8.0)
                .child(text(k).font(p.caption()).color(Color::WHITE.alpha(0.68)))
                .child(text(v).font(p.caption()).color(Color::WHITE).truncate()),
        );
    }
    box_col
}

fn controls_bar(s: &AppState, width: f32, height: f32, p: Pal, compact: bool) -> El {
    let pl = s.player();
    let bar_h = if compact { 58.0 } else { 78.0 };
    let scrub_w = (width - 28.0).max(80.0);
    let dur = pl.duration.max(0.0);
    let frac = if dur > 0.0 {
        (pl.time / dur).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };

    let mut track = el()
        .key("scrub-bar")
        .size(scrub_w, 18.0)
        .cursor(Cursor::Pointer)
        .on_drag(move |s: &mut AppState, d: &mut Drag, _| {
            let dur = s.player().duration;
            if dur > 0.0 && matches!(d.phase, Phase::Down | Phase::Move | Phase::Up) {
                let target = ((d.x / scrub_w).clamp(0.0, 1.0) as f64) * dur;
                s.player_mut().seek_to(target);
                s.bump_controls();
            }
        })
        .child(
            el().key("scrub-bg")
                .absolute(0.0, 7.0)
                .size(scrub_w, 4.0)
                .radius(2.0)
                .fill(Color::WHITE.alpha(0.28)),
        );

    if dur > 0.0 {
        for (i, (a, b)) in pl.buffered_ranges().into_iter().enumerate() {
            let x0 = ((a / dur).clamp(0.0, 1.0) as f32) * scrub_w;
            let x1 = ((b / dur).clamp(0.0, 1.0) as f32) * scrub_w;
            if x1 > x0 + 1.0 {
                track = track.child(
                    el().key(format!("buf-{i}"))
                        .absolute(x0, 7.0)
                        .size(x1 - x0, 4.0)
                        .radius(2.0)
                        .fill(Color::WHITE.alpha(0.45)),
                );
            }
        }
        for (i, seg) in pl.segments.iter().enumerate() {
            let x0 = ((seg.start / dur).clamp(0.0, 1.0) as f32) * scrub_w;
            let x1 = ((seg.end / dur).clamp(0.0, 1.0) as f32) * scrub_w;
            let w = (x1 - x0).max(3.0);
            let col_sb = Color::srgb(services::sponsor_category_color(&seg.category));
            track = track.child(
                el().key(format!("sb-{i}"))
                    .absolute(x0, 6.0)
                    .size(w, 6.0)
                    .radius(2.0)
                    .fill(col_sb),
            );
        }
        for (i, ch) in pl.chapters.iter().enumerate() {
            if ch.start > 0.5 && ch.start < dur {
                let cx = ((ch.start / dur).clamp(0.0, 1.0) as f32) * scrub_w;
                track = track.child(
                    el().key(format!("ch-tick-{i}"))
                        .absolute(cx, 6.0)
                        .size(2.0, 6.0)
                        .fill(Color::BLACK.alpha(0.85)),
                );
            }
        }
    }

    track = track
        .child(
            el().key("scrub-fill")
                .absolute(0.0, 7.0)
                .size(scrub_w * frac, 4.0)
                .radius(2.0)
                .fill(p.accent),
        )
        .child(
            el().key("scrub-knob")
                .absolute((scrub_w * frac - 6.0).clamp(0.0, (scrub_w - 12.0).max(0.0)), 3.0)
                .size(12.0, 12.0)
                .radius(6.0)
                .fill(p.accent)
                .border(1.5, Color::WHITE),
        );

    let time_label = if pl.is_live() {
        "LIVE".to_string()
    } else {
        format!("{} / {}", format_duration(pl.time as u64), format_duration(dur as u64))
    };

    let vol_w = 64.0;
    let vol_frac = if pl.muted { 0.0 } else { (pl.volume / 100.0).clamp(0.0, 1.0) as f32 };
    let vol_slider = el()
        .key("vol-slider")
        .size(vol_w, 18.0)
        .cursor(Cursor::Pointer)
        .on_drag(move |s: &mut AppState, d: &mut Drag, _| {
            if matches!(d.phase, Phase::Down | Phase::Move | Phase::Up) {
                let v = ((d.x / vol_w).clamp(0.0, 1.0) * 100.0) as f64;
                s.player_mut().set_volume(v);
            }
        })
        .child(
            el().absolute(0.0, 7.0)
                .size(vol_w, 4.0)
                .radius(2.0)
                .fill(Color::WHITE.alpha(0.3)),
        )
        .child(
            el().absolute(0.0, 7.0)
                .size(vol_w * vol_frac, 4.0)
                .radius(2.0)
                .fill(Color::WHITE),
        );

    let mut left = row()
        .gap(4.0)
        .center_y()
        .child(osd_btn(
            "ctl-play",
            if pl.paused || pl.eof { "play-fill" } else { "pause-fill" },
            t("Play / Pause"),
            |s: &mut AppState, _| {
                s.player_mut().toggle_pause();
                s.bump_controls();
            },
        ))
        .child(osd_btn("ctl-next", "skip-forward", t("Next"), |s: &mut AppState, tx: &mut Tx| {
            s.play_next(tx);
        }))
        .child(osd_btn(
            "ctl-mute",
            if pl.muted || pl.volume <= 0.1 { "volume-x" } else { "volume-2" },
            t("Mute"),
            |s: &mut AppState, _| s.player_mut().toggle_mute(),
        ));

    if !compact {
        left = left.child(vol_slider);
    }

    left = left.child(
        el().px(8.0)
            .child(text(time_label).font(p.small()).color(Color::WHITE)),
    );

    if !compact {
        if let Some(ch) = pl.current_chapter() {
            let ch_title = ch.title.clone();
            left = left.child(
                row()
                    .key("ctl-chapter")
                    .px(8.0)
                    .py(4.0)
                    .radius(6.0)
                    .hover(Color::WHITE.alpha(0.14))
                    .cursor(Cursor::Pointer)
                    .on_press(|s: &mut AppState| {
                        let tab = s.tab_mut();
                        tab.watch.side_panel = if tab.watch.side_panel == WatchSidePanel::Chapters {
                            WatchSidePanel::UpNext
                        } else {
                            WatchSidePanel::Chapters
                        };
                    })
                    .child(text(format!("· {ch_title}")).font(p.small()).color(Color::WHITE).truncate()),
            );
        }
    }

    let mut right = row().gap(4.0).center_y();
    if !compact {
        right = right
            .child(osd_btn(
                "ctl-cc",
                if pl.caption.is_some() { "captions" } else { "captions-off" },
                t("Captions"),
                |s: &mut AppState, _| s.player_mut().toggle_captions(),
            ))
            .child(osd_btn(
                "ctl-audio",
                "headphones",
                t("Audio only"),
                |s: &mut AppState, _| {
                    let next = !s.player().audio_only;
                    s.player_mut().set_audio_only(next);
                },
            ))
            .child(osd_btn(
                "ctl-shot",
                "camera",
                t("Screenshot"),
                |s: &mut AppState, _| s.player_mut().screenshot(),
            ))
            .child(osd_btn(
                "ctl-music",
                "music",
                t("Music mode"),
                |s: &mut AppState, _| {
                    s.music_mode = !s.music_mode;
                    if s.music_mode {
                        s.music_now_playing = true;
                    }
                },
            ))
            .child(osd_btn(
                "ctl-gear",
                "settings",
                t("Settings"),
                |s: &mut AppState, _| {
                    s.player_menu = if s.player_menu.is_some() {
                        None
                    } else {
                        Some(PlayerMenu::Main)
                    };
                },
            ))
            .child(osd_btn(
                "ctl-pip",
                "picture-in-picture",
                t("Picture-in-picture"),
                |s: &mut AppState, tx: &mut Tx| {
                    crate::ui::pip::toggle(s, tx);
                },
            ))
            .child(osd_btn(
                "ctl-theater",
                "rectangle-horizontal",
                t("Theater mode"),
                |s: &mut AppState, _| {
                    s.theater = !s.theater;
                    store::update_settings(|st| st.theater_mode = s.theater);
                },
            ));
    }

    right = right.child(osd_btn(
        "ctl-fs",
        if s.fullscreen { "minimize-2" } else { "maximize-2" },
        t("Fullscreen"),
        |s: &mut AppState, tx: &mut Tx| {
            s.fullscreen = !s.fullscreen;
            tx.set_full_screen(s.fullscreen);
        },
    ));

    col()
        .key("player-controls")
        .absolute(0.0, (height - bar_h).max(0.0))
        .size(width, bar_h)
        .px(14.0)
        .pb(8.0)
        .pt(6.0)
        .gap(4.0)
        .gradient(Color::TRANSPARENT, Color::BLACK.alpha(0.86))
        .on_press(|s: &mut AppState| s.bump_controls())
        .child(track)
        .child(row().w_full().justify_between().center_y().child(left).child(right))
}

fn gear_menu(s: &AppState, menu: PlayerMenu, width: f32, height: f32, p: Pal) -> El {
    let pl = s.player();
    let settings = store::settings_snapshot();
    let mw = 260.0;
    let mut list = col()
        .key("gear-menu")
        .absolute((width - mw - 14.0).max(12.0), (height - 340.0).max(12.0))
        .w(mw)
        .padding(8.0)
        .gap(2.0)
        .radius(12.0)
        .fill(Color::srgb(0x161618).alpha(0.92))
        .backdrop_blur(BackdropBlur::new(18.0))
        .border(1.0, Color::WHITE.alpha(0.14))
        .motion(motion::SNAPPY)
        .on_press(|s: &mut AppState| s.bump_controls());

    match menu {
        PlayerMenu::Main => {
            list = list
                .child(menu_row(
                    "gm-q",
                    t("Quality"),
                    &format!("{}p", pl.quality),
                    p,
                    |s: &mut AppState, _| s.player_menu = Some(PlayerMenu::Quality),
                ))
                .child(menu_row(
                    "gm-sp",
                    t("Playback speed"),
                    &format!("{:.2}x", pl.speed),
                    p,
                    |s: &mut AppState, _| s.player_menu = Some(PlayerMenu::Speed),
                ))
                .child(menu_row(
                    "gm-cc",
                    t("Captions"),
                    pl.caption
                        .and_then(|i| pl.streams.as_ref()?.captions.get(i))
                        .map(|c| c.name.as_str())
                        .unwrap_or(t("Off")),
                    p,
                    |s: &mut AppState, _| s.player_menu = Some(PlayerMenu::Captions),
                ))
                .child(menu_row(
                    "gm-au",
                    t("Audio track"),
                    pl.audio_track.as_deref().unwrap_or(t("Default")),
                    p,
                    |s: &mut AppState, _| s.player_menu = Some(PlayerMenu::Audio),
                ))
                .child(menu_row(
                    "gm-asp",
                    t("Aspect ratio"),
                    aspect::label(&settings.aspect_mode),
                    p,
                    |s: &mut AppState, _| s.player_menu = Some(PlayerMenu::Aspect),
                ))
                .child(menu_row(
                    "gm-eq",
                    t("Equalizer"),
                    eq_label(&settings.eq_preset),
                    p,
                    |s: &mut AppState, _| s.player_menu = Some(PlayerMenu::Eq),
                ))
                .child(menu_row(
                    "gm-amb",
                    t("Ambient mode"),
                    if settings.ambient_mode { t("On") } else { t("Off") },
                    p,
                    |s: &mut AppState, _| {
                        store::update_settings(|st| st.ambient_mode = !st.ambient_mode);
                        s.player_mut().apply_settings();
                    },
                ))
                .child(menu_row(
                    "gm-ann",
                    t("Annotations"),
                    if settings.annotations { t("On") } else { t("Off") },
                    p,
                    |_, _| {
                        store::update_settings(|st| st.annotations = !st.annotations);
                    },
                ))
                .child(menu_row(
                    "gm-loop",
                    t("Loop video"),
                    if pl.loop_video { t("On") } else { t("Off") },
                    p,
                    |s: &mut AppState, _| {
                        let next = !s.player().loop_video;
                        s.player_mut().set_loop(next);
                    },
                ))
                .child(menu_row(
                    "gm-stats",
                    t("Stats for nerds"),
                    if pl.show_stats { t("On") } else { t("Off") },
                    p,
                    |s: &mut AppState, _| {
                        s.player_mut().show_stats = !s.player().show_stats;
                        s.player_menu = None;
                    },
                ));
        }
        PlayerMenu::Quality => {
            list = list.child(menu_back(t("Quality"), p));
            for q in pl.available_qualities() {
                let active = pl.quality == q;
                list = list.child(menu_row(
                    format!("q-{q}"),
                    &format!("{q}p"),
                    if active { "✓" } else { "" },
                    p,
                    move |s: &mut AppState, _| {
                        s.player_mut().set_quality(q);
                        s.player_menu = None;
                    },
                ));
            }
        }
        PlayerMenu::Speed => {
            list = list.child(menu_back(t("Playback speed"), p));
            for sp in [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0] {
                let active = (pl.speed - sp).abs() < 0.02;
                list = list.child(menu_row(
                    format!("sp-{sp}"),
                    &format!("{sp}x"),
                    if active { "✓" } else { "" },
                    p,
                    move |s: &mut AppState, _| {
                        s.player_mut().set_speed(sp);
                        s.player_menu = None;
                    },
                ));
            }
        }
        PlayerMenu::Captions => {
            list = list.child(menu_back(t("Captions"), p)).child(menu_row(
                "cc-off",
                t("Off"),
                if pl.caption.is_none() { "✓" } else { "" },
                p,
                |s: &mut AppState, _| {
                    s.player_mut().set_caption(None);
                    s.player_menu = None;
                },
            ));
            if let Some(info) = &pl.streams {
                for (i, cap) in info.captions.iter().enumerate() {
                    let active = pl.caption == Some(i);
                    list = list.child(menu_row(
                        format!("cc-{i}"),
                        &cap.name,
                        if active { "✓" } else { "" },
                        p,
                        move |s: &mut AppState, _| {
                            s.player_mut().set_caption(Some(i));
                            s.player_menu = None;
                        },
                    ));
                }
            }
        }
        PlayerMenu::Audio => {
            list = list.child(menu_back(t("Audio track"), p)).child(menu_row(
                "au-def",
                t("Default"),
                if pl.audio_track.is_none() { "✓" } else { "" },
                p,
                |s: &mut AppState, _| {
                    s.player_mut().set_audio_track(None);
                    s.player_menu = None;
                },
            ));
            for track in pl.audio_tracks() {
                let active = pl.audio_track.as_deref() == Some(track.as_str());
                let t2 = track.clone();
                list = list.child(menu_row(
                    format!("au-{track}"),
                    &track,
                    if active { "✓" } else { "" },
                    p,
                    move |s: &mut AppState, _| {
                        s.player_mut().set_audio_track(Some(t2.clone()));
                        s.player_menu = None;
                    },
                ));
            }
        }
        PlayerMenu::Aspect => {
            list = list.child(menu_back(t("Aspect ratio"), p));
            for &(val, lbl) in aspect::MODES {
                let active = settings.aspect_mode == val;
                list = list.child(menu_row(
                    format!("asp-{val}"),
                    t(lbl),
                    if active { "✓" } else { "" },
                    p,
                    move |s: &mut AppState, _| {
                        store::update_settings(|st| st.aspect_mode = val.to_string());
                        s.player_mut().apply_settings();
                        s.player_menu = None;
                    },
                ));
            }
        }
        PlayerMenu::Eq => {
            list = list.child(menu_back(t("Equalizer"), p));
            for &(id, lbl, _) in EQ_PRESETS {
                let active = settings.eq_preset == id;
                list = list.child(menu_row(
                    format!("eq-{id}"),
                    t(lbl),
                    if active { "✓" } else { "" },
                    p,
                    move |s: &mut AppState, _| {
                        s.player_mut().set_eq_preset(id);
                        s.player_menu = None;
                    },
                ));
            }
        }
    }
    list
}

fn menu_back(title: &str, p: Pal) -> El {
    row()
        .key("gm-back")
        .w_full()
        .h(32.0)
        .px(8.0)
        .gap(6.0)
        .center_y()
        .radius(6.0)
        .hover(Color::WHITE.alpha(0.12))
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut AppState| s.player_menu = Some(PlayerMenu::Main))
        .child(icon("chevron-left", 16.0, Color::WHITE))
        .child(text(title).font(p.body_bold()).color(Color::WHITE))
}

fn menu_row(
    key: impl Into<String>,
    label: &str,
    right: &str,
    p: Pal,
    on_press: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    row()
        .key(key.into())
        .w_full()
        .h(32.0)
        .px(10.0)
        .center_y()
        .justify_between()
        .radius(6.0)
        .hover(Color::WHITE.alpha(0.12))
        .cursor(Cursor::Pointer)
        .on_press(on_press)
        .child(text(label).font(p.small()).color(Color::WHITE))
        .child(text(right).font(p.small()).color(Color::WHITE.alpha(0.7)))
}

fn osd_btn(
    key: impl Into<String>,
    name: &str,
    label: &str,
    on_press: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    el().key(key.into())
        .role("button")
        .label(label)
        .size(32.0, 32.0)
        .radius(16.0)
        .center()
        .cursor(Cursor::Pointer)
        .hover(Color::WHITE.alpha(0.18))
        .on_press(on_press)
        .child(icon(name, 18.0, Color::WHITE))
}

fn osd_pill(
    key: impl Into<String>,
    label: &str,
    p: Pal,
    on_press: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    el().key(key.into())
        .role("button")
        .label(label)
        .px(12.0)
        .py(5.0)
        .radius(14.0)
        .fill(Color::WHITE.alpha(0.2))
        .hover(Color::WHITE.alpha(0.32))
        .cursor(Cursor::Pointer)
        .on_press(on_press)
        .child(text(label).font(p.small()).color(Color::WHITE))
}

#[cfg(test)]
mod playback_error_tests {
    use super::playback_error_message;

    #[test]
    fn explains_youtube_bot_check_errors() {
        let message = playback_error_message("visionOS: Sign in to confirm you’re not a bot");
        assert!(message.contains("anonymous playback"));
        assert!(message.contains("try another network."));
    }

    #[test]
    fn explains_incognito_anonymous_playback_errors() {
        let _guard = crate::incognito::TestGuard::enable();
        let message = playback_error_message("visionOS: Sign in to confirm you’re not a bot");
        assert!(message.contains("Turn off Incognito"));
    }

    #[test]
    fn keeps_unrelated_playback_errors() {
        let error = "Playback error: invalid parameter";
        assert_eq!(playback_error_message(error), error);
    }
}
