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
    if !s.is_pip_player(pl.id) {
        pl.update_render_size(width, height, s.scale_factor);
    }
    let settings = store::settings_snapshot();
    let parsed_mode = aspect::Mode::parse(&settings.aspect_mode);
    let mode = if compact {
        parsed_mode.without_zoom()
    } else {
        parsed_mode
    };
    let frame = pl.render_frame_size();
    let video = (pl.video_size.0 as f32, pl.video_size.1 as f32);
    let (region, fit_mode) = aspect::resolve(mode, frame, video, pl.auto_crop.trim);
    let (vx, vy, vw, vh) = aspect::layout((width, height), frame, region, fit_mode);
    let pic_rect = region.in_frame((vx, vy, vw, vh));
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
                s.windowed_fullscreen = false;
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

    if s.pip_open && !compact {
        stage = stage.child(
            col()
                .key("pip-placeholder")
                .absolute(0.0, 0.0)
                .size(width, height)
                .center()
                .gap(12.0)
                .fill(Color::srgb(0x121216))
                .child(icon("picture-in-picture", 42.0, p.accent))
                .child(text(t("Playing in Picture-in-Picture")).font(p.title()).color(Color::WHITE))
                .child(osd_pill("pip-return", t("Return to player"), p, |s, tx| {
                    crate::ui::pip::close_floating(s, tx);
                })),
        );
    } else if !pl.audio_only {
        stage = stage.child(
            el().key("video-surface")
                .absolute(vx, vy)
                .size(vw, vh)
                .native_surface(&pl.surface, SurfaceFit::Stretch),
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
        stage = stage.child(annotations_overlay(s, pic_rect, p));
    }

    let has_endscreen = !pl.endscreen.is_empty()
        || pl.streams.as_ref().is_some_and(|st| !st.endscreen.is_empty());
    if !compact && has_endscreen {
        if let Some(layer) = endscreen_overlay(s, pic_rect, p) {
            stage = stage.child(layer);
        }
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
        stage = stage.child(feedback_overlay(fb, pl.volume, width, height, p));
    }

    if let Some(seg) = &pl.sb_prompt {
        let cat = services::sponsor_category_name(&seg.category);
        let uuid_up = seg.uuid.clone();
        let uuid_dn = seg.uuid.clone();
        stage = stage.child(
            row()
                .key("sb-prompt")
                .absolute((width - 360.0).max(12.0), (height - 114.0).max(12.0))
                .px(14.0)
                .py(8.0)
                .gap(8.0)
                .center_y()
                .radius(20.0)
                .fill(Color::BLACK.alpha(0.78))
                .backdrop_blur(BackdropBlur::new(14.0))
                .border(1.0, Color::WHITE.alpha(0.18))
                .on_press(|s: &mut AppState| s.bump_controls())
                .child(text(tf!("Skip {0}?", t(cat))).font(p.body_bold()).color(Color::WHITE))
                .child(osd_pill("sb-skip", t("Skip"), p, |s: &mut AppState, _| {
                    s.player_mut().skip_sb_prompt();
                }))
                .child(osd_btn("sb-up", "thumbs-up", t("Upvote segment"), move |s: &mut AppState, _| {
                    s.player().vote_sb(uuid_up.clone(), true);
                }))
                .child(osd_btn("sb-dn", "thumbs-down", t("Downvote segment"), move |s: &mut AppState, _| {
                    s.player().vote_sb(uuid_dn.clone(), false);
                }))
                .child(osd_btn("sb-dismiss", "x", t("Dismiss"), |s: &mut AppState, _| {
                    s.player_mut().dismiss_sb_prompt();
                })),
        );
    } else if let Some((seg, _, _)) = pl.active_sb_unskip() {
        let cat = services::sponsor_category_name(&seg.category);
        let uuid_up = seg.uuid.clone();
        let uuid_dn = seg.uuid.clone();
        stage = stage.child(
            row()
                .key("sb-unskip")
                .absolute((width - 360.0).max(12.0), (height - 114.0).max(12.0))
                .px(14.0)
                .py(8.0)
                .gap(8.0)
                .center_y()
                .radius(20.0)
                .fill(Color::BLACK.alpha(0.78))
                .backdrop_blur(BackdropBlur::new(14.0))
                .border(1.0, Color::WHITE.alpha(0.18))
                .on_press(|s: &mut AppState| s.bump_controls())
                .child(text(tf!("Skipped {0}", t(cat))).font(p.small()).color(Color::WHITE))
                .child(osd_pill("sb-undo", t("Unskip"), p, |s: &mut AppState, _| {
                    s.player_mut().unskip_sb();
                }))
                .child(osd_btn("sb-u-up", "thumbs-up", t("Upvote segment"), move |s: &mut AppState, _| {
                    s.player().vote_sb(uuid_up.clone(), true);
                }))
                .child(osd_btn("sb-u-dn", "thumbs-down", t("Downvote segment"), move |s: &mut AppState, _| {
                    s.player().vote_sb(uuid_dn.clone(), false);
                })),
        );
    }

    if let Some(target) = pl.jump_ahead_target() {
        if show_controls && !compact {
            stage = stage.child(
                el().key("jump-ahead")
                    .absolute((width - 150.0).max(12.0), (height - 156.0).max(12.0))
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
        .child(glow_backdrop(
            pl.ambient,
            width,
            height,
            settings.ambient_mode && !compact,
            p.dark,
        ))
        .child(stage)
}

fn feedback_overlay(fb: KeyboardFeedback, volume: f64, width: f32, height: f32, p: Pal) -> El {
    let (ic, label) = match fb {
        KeyboardFeedback::Play => ("play-fill", String::new()),
        KeyboardFeedback::Pause => ("pause-fill", String::new()),
        KeyboardFeedback::Mute(true) => ("volume-x", t("Muted").to_string()),
        KeyboardFeedback::Mute(false) => ("volume-2", format!("{}%", volume.round() as i32)),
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

fn annotation_box(
    ann_x: f32,
    ann_y: f32,
    ann_w: f32,
    ann_h: f32,
    width: f32,
    height: f32,
) -> Option<(f32, f32, f32, f32)> {
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return None;
    }
    let x = if ann_x.is_finite() { ann_x } else { 0.0 };
    let y = if ann_y.is_finite() { ann_y } else { 0.0 };
    let w = if ann_w.is_finite() { ann_w } else { 0.0 };
    let h = if ann_h.is_finite() { ann_h } else { 0.0 };
    let min_w = 60.0f32.min(width);
    let min_h = 24.0f32.min(height);
    let max_x = (width - min_w).max(0.0);
    let max_y = (height - min_h).max(0.0);
    let ax = (x * width).clamp(0.0, max_x);
    let ay = (y * height).clamp(0.0, max_y);
    let max_w = (width - ax).max(min_w);
    let max_h = (height - ay).max(min_h);
    let aw = (w * width).clamp(min_w, max_w);
    let ah = (h * height).clamp(min_h, max_h);
    Some((ax, ay, aw, ah))
}

fn annotations_overlay(s: &AppState, rect: (f32, f32, f32, f32), p: Pal) -> El {
    let pl = s.player();
    let t_now = pl.time;
    let (rx, ry, width, height) = rect;
    let mut layer = el()
        .key("annotations-layer")
        .absolute(rx, ry)
        .size(width, height);
    for ann in pl.annotations.iter() {
        if !ann.visible_at(t_now) || ann.text.trim().is_empty() {
            continue;
        }
        let Some((ax, ay, aw, ah)) = annotation_box(ann.x, ann.y, ann.w, ann.h, width, height) else {
            continue;
        };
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

fn endscreen_overlay(s: &AppState, rect: (f32, f32, f32, f32), p: Pal) -> Option<El> {
    let pl = s.player();
    let t_now = pl.time;
    let items = if !pl.endscreen.is_empty() {
        &pl.endscreen[..]
    } else if let Some(st) = &pl.streams {
        &st.endscreen[..]
    } else {
        &[]
    };
    let visible: Vec<_> = items
        .iter()
        .enumerate()
        .filter(|(_, c)| {
            if c.end_secs > c.start_secs {
                t_now >= c.start_secs && t_now <= c.end_secs
            } else {
                pl.duration > 20.0 && t_now >= pl.duration - 20.0
            }
        })
        .collect();
    if visible.is_empty() {
        return None;
    }
    let (rx, ry, width, height) = rect;
    let mut layer = el()
        .key("endscreen-layer")
        .absolute(rx, ry)
        .size(width, height);
    for (i, card) in visible {
        let cw = (card.width * width).clamp(96.0, 280.0);
        let ch = (cw / card.aspect_ratio.max(0.5)).clamp(64.0, 200.0);
        let cx = (card.left * width).clamp(8.0, (width - cw - 8.0).max(8.0));
        let cy = (card.top * height).clamp(8.0, (height - ch - 8.0).max(8.0));
        let is_channel = card.style.eq_ignore_ascii_case("CHANNEL");
        let card_radius = if is_channel { (cw.min(ch) / 2.0).min(90.0) } else { 10.0 };
        let target = card.target.clone();
        let mut el_card = col()
            .key(format!("end-{i}"))
            .absolute(cx, cy)
            .size(cw, ch)
            .radius(card_radius)
            .clip_rounded(card_radius)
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
            el().absolute(0.0, (ch - 32.0).max(0.0))
                .w(cw)
                .px(8.0)
                .py(6.0)
                .fill(Color::BLACK.alpha(0.72))
                .child(text(card.title.as_str()).font(p.caption()).color(Color::WHITE).truncate()),
        );
        layer = layer.child(el_card);
    }
    Some(layer)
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
        .on_press(|s: &mut AppState| s.bump_controls())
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
    let settings = store::settings_snapshot();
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
        .size(scrub_w, 22.0)
        .cursor(Cursor::Pointer)
        .on_hover_change(|s: &mut AppState, inside, _| {
            if !inside {
                s.player_mut().scrub_hover = None;
            }
        })
        .on_pointer_move_local(move |s: &mut AppState, pt, _| {
            let f = (pt.x / scrub_w).clamp(0.0, 1.0);
            s.player_mut().scrub_hover = Some(f);
            s.bump_controls();
        })
        .on_drag(move |s: &mut AppState, d: &mut Drag, _| {
            let dur = s.player().duration;
            if dur > 0.0 {
                let f = (d.x / scrub_w).clamp(0.0, 1.0);
                let target = (f as f64) * dur;
                match d.phase {
                    Phase::Down | Phase::Up => {
                        s.player_mut().scrub_hover = Some(f);
                        s.player_mut().seek_to_mode(target, true);
                        s.bump_controls();
                    }
                    Phase::Move => {
                        s.player_mut().scrub_hover = Some(f);
                        s.player_mut().seek_to_mode(target, false);
                        s.bump_controls();
                    }
                }
            }
        })
        .child(
            el().key("scrub-bg")
                .absolute(0.0, 11.0)
                .size(scrub_w, 4.0)
                .radius(2.0)
                .fill(Color::WHITE.alpha(0.28)),
        );

    if dur > 0.0 {
        if settings.show_heatmap && !pl.heatmap.is_empty() && !compact {
            let bins = 48usize;
            let bin_w = (scrub_w / bins as f32).max(2.0);
            for b in 0..bins {
                let t0 = (b as f64 / bins as f64) * dur;
                let t1 = ((b + 1) as f64 / bins as f64) * dur;
                let score = pl
                    .heatmap
                    .iter()
                    .filter(|(s, e, _)| *e >= t0 && *s <= t1)
                    .map(|(_, _, sc)| *sc)
                    .fold(0.0f32, f32::max);
                if score > 0.05 {
                    let bh = (score * 10.0).clamp(1.0, 10.0);
                    track = track.child(
                        el().key(format!("hm-{b}"))
                            .absolute(b as f32 * bin_w, 11.0 - bh)
                            .size((bin_w - 1.0).max(1.0), bh)
                            .radius(1.0)
                            .fill(Color::WHITE.alpha(0.32)),
                    );
                }
            }
        }
        for (i, (a, b)) in pl.buffered_ranges().into_iter().enumerate() {
            let x0 = ((a / dur).clamp(0.0, 1.0) as f32) * scrub_w;
            let x1 = ((b / dur).clamp(0.0, 1.0) as f32) * scrub_w;
            if x1 > x0 + 1.0 {
                track = track.child(
                    el().key(format!("buf-{i}"))
                        .absolute(x0, 11.0)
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
                    .absolute(x0, 10.0)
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
                        .absolute(cx, 10.0)
                        .size(2.0, 6.0)
                        .fill(Color::BLACK.alpha(0.85)),
                );
            }
        }
        if let Some(a) = pl.ab_a {
            let ax = ((a / dur).clamp(0.0, 1.0) as f32) * scrub_w;
            track = track.child(
                el().key("ab-a-mark")
                    .absolute((ax - 1.5).max(0.0), 6.0)
                    .size(3.0, 14.0)
                    .radius(1.5)
                    .fill(Color::srgb(0x3EA6FF)),
            );
            if let Some(b) = pl.ab_b {
                let bx = ((b / dur).clamp(0.0, 1.0) as f32) * scrub_w;
                track = track
                    .child(
                        el().key("ab-span")
                            .absolute(ax, 10.0)
                            .size((bx - ax).max(2.0), 6.0)
                            .fill(Color::srgb(0x3EA6FF).alpha(0.35)),
                    )
                    .child(
                        el().key("ab-b-mark")
                            .absolute((bx - 1.5).max(0.0), 6.0)
                            .size(3.0, 14.0)
                            .radius(1.5)
                            .fill(Color::srgb(0x3EA6FF)),
                    );
            }
        }
    }

    track = track
        .child(
            el().key("scrub-fill")
                .absolute(0.0, 11.0)
                .size(scrub_w * frac, 4.0)
                .radius(2.0)
                .fill(p.accent),
        )
        .child(
            el().key("scrub-knob")
                .absolute((scrub_w * frac - 6.0).clamp(0.0, (scrub_w - 12.0).max(0.0)), 7.0)
                .size(12.0, 12.0)
                .radius(6.0)
                .fill(p.accent)
                .border(1.5, Color::WHITE),
        );

    let mut hover_tip: Option<El> = None;
    if !compact && dur > 0.0 {
        if let Some(hf) = pl.scrub_hover {
            let htime = (hf as f64) * dur;
            let mut tip_col = col()
                .key("scrub-tooltip-inner")
                .center()
                .gap(4.0)
                .padding(6.0)
                .radius(8.0)
                .fill(Color::BLACK.alpha(0.86))
                .border(1.0, Color::WHITE.alpha(0.18));
            let mut tip_w = 96.0f32;
            let mut tip_h = 34.0f32;
            if settings.show_storyboard {
                if let Some(sb) = &pl.storyboard {
                    if let Some((sheet_url, col_i, row_i)) = sb.frame_at(htime, dur) {
                        if let Some(px) = crate::ui::image_cache::url_pixels(&sheet_url) {
                            let tw = (sb.width as f32).clamp(120.0, 180.0);
                            let th = if sb.width > 0 && sb.height > 0 {
                                (tw * sb.height as f32 / sb.width as f32).clamp(68.0, 110.0)
                            } else {
                                90.0
                            };
                            let full_w = tw * sb.cols.max(1) as f32;
                            let full_h = th * sb.rows.max(1) as f32;
                            tip_w = tw + 12.0;
                            tip_h = th + 46.0;
                            tip_col = tip_col.child(
                                el().key("sb-frame-clip")
                                    .size(tw, th)
                                    .radius(6.0)
                                    .clip_rounded(6.0)
                                    .fill(Color::BLACK)
                                    .child(
                                        el().key("sb-sheet")
                                            .absolute(-(col_i as f32 * tw), -(row_i as f32 * th))
                                            .size(full_w, full_h)
                                            .pixels_fit(&px, SurfaceFit::Stretch),
                                    ),
                            );
                        }
                    }
                }
            }
            if let Some(ch) = pl.chapters.iter().rfind(|c| htime >= c.start) {
                tip_w = tip_w.max(150.0);
                tip_h += 16.0;
                tip_col = tip_col.child(
                    text(ch.title.as_str())
                        .font(p.caption())
                        .color(Color::WHITE)
                        .truncate(),
                );
            }
            if let Some(seg) = pl.segments.iter().find(|sg| htime >= sg.start && htime <= sg.end) {
                let cname = t(services::sponsor_category_name(&seg.category));
                tip_h += 16.0;
                tip_col = tip_col.child(
                    text(cname)
                        .font(p.caption())
                        .color(Color::srgb(services::sponsor_category_color(&seg.category))),
                );
            }
            tip_col = tip_col.child(
                text(format_duration(htime as u64))
                    .font(p.body_bold())
                    .color(Color::WHITE),
            );
            let tx_pos = (14.0 + scrub_w * hf - tip_w / 2.0).clamp(8.0, (width - tip_w - 8.0).max(8.0));
            let ty_pos = (height - bar_h - tip_h - 8.0).max(8.0);
            hover_tip = Some(
                el().key("scrub-tooltip")
                    .absolute(tx_pos, ty_pos)
                    .w(tip_w)
                    .child(tip_col),
            );
        }
    }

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
            s.windowed_fullscreen = false;
            tx.set_full_screen(s.fullscreen);
        },
    ));

    let shade_alpha = match settings.controls_shade.as_str() {
        "none" => 0.0,
        "subtle" => 0.48,
        _ => 0.86,
    };

    let bar = col()
        .key("player-controls")
        .absolute(0.0, (height - bar_h).max(0.0))
        .size(width, bar_h)
        .px(14.0)
        .pb(8.0)
        .pt(4.0)
        .gap(2.0)
        .gradient(Color::TRANSPARENT, Color::BLACK.alpha(shade_alpha))
        .on_press(|s: &mut AppState| s.bump_controls())
        .child(track)
        .child(row().w_full().justify_between().center_y().child(left).child(right));

    if let Some(tip) = hover_tip {
        el().key("player-controls-wrap")
            .absolute(0.0, 0.0)
            .size(width, height)
            .child(tip)
            .child(bar)
    } else {
        bar
    }
}

fn gear_menu(s: &AppState, menu: PlayerMenu, width: f32, height: f32, p: Pal) -> El {
    let pl = s.player();
    let settings = store::settings_snapshot();
    let mw = 260.0;
    let ab_label = match (pl.ab_a, pl.ab_b) {
        (Some(a), Some(b)) => format!("{} - {}", format_duration(a as u64), format_duration(b as u64)),
        (Some(a), None) => format!("A: {}", format_duration(a as u64)),
        _ => t("Off").to_string(),
    };
    let mut list = col()
        .key("gear-menu")
        .absolute((width - mw - 14.0).max(12.0), (height - 372.0).max(12.0))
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
                    "gm-ab",
                    t("A-B repeat"),
                    &ab_label,
                    p,
                    |s: &mut AppState, _| {
                        let pl = s.player_mut();
                        if pl.ab_a.is_none() {
                            pl.ab_mark_a();
                        } else if pl.ab_b.is_none() {
                            pl.ab_mark_b();
                        } else {
                            pl.ab_clear();
                        }
                    },
                ))
                .child(menu_row(
                    "gm-amb",
                    t("Ambient mode"),
                    if settings.ambient_mode { t("On") } else { t("Off") },
                    p,
                    |s: &mut AppState, _| {
                        store::update_settings(|st| st.ambient_mode = !st.ambient_mode);
                        for pl in s.all_players_mut() {
                            pl.apply_settings();
                        }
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
                        let next = !s.player().show_stats;
                        s.player_mut().show_stats = next;
                        if next {
                            s.player_mut().refresh_stats_async();
                        }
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
                        for pl in s.all_players_mut() {
                            pl.apply_settings();
                        }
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

#[cfg(test)]
mod annotation_box_tests {
    use super::annotation_box;

    #[test]
    fn places_normal_annotation_inside_viewport() {
        let (ax, ay, aw, ah) = annotation_box(0.125, 0.25, 0.375, 0.25, 1280.0, 720.0).unwrap();
        assert_eq!(ax, 160.0);
        assert_eq!(ay, 180.0);
        assert_eq!(aw, 480.0);
        assert_eq!(ah, 180.0);
    }

    #[test]
    fn clamps_near_edge_without_panicking() {
        let (ax, ay, aw, ah) = annotation_box(0.99, 0.99, 0.25, 0.2, 640.0, 360.0).unwrap();
        assert!(ax >= 0.0 && ax + aw <= 640.0);
        assert!(ay >= 0.0 && ay + ah <= 360.0);
        assert!(aw >= 60.0);
        assert!(ah >= 24.0);
    }

    #[test]
    fn clamps_in_tiny_container_without_panicking() {
        let (ax, ay, aw, ah) = annotation_box(0.8, 0.9, 0.5, 0.5, 30.0, 10.0).unwrap();
        assert_eq!(ax, 0.0);
        assert_eq!(ay, 0.0);
        assert_eq!(aw, 30.0);
        assert_eq!(ah, 10.0);
    }

    #[test]
    fn rejects_non_positive_or_non_finite_container_dimensions() {
        assert!(annotation_box(0.1, 0.1, 0.2, 0.2, 0.0, 100.0).is_none());
        assert!(annotation_box(0.1, 0.1, 0.2, 0.2, 100.0, 0.0).is_none());
        assert!(annotation_box(0.1, 0.1, 0.2, 0.2, -10.0, 100.0).is_none());
        assert!(annotation_box(0.1, 0.1, 0.2, 0.2, f32::NAN, 100.0).is_none());
        assert!(annotation_box(0.1, 0.1, 0.2, 0.2, 100.0, f32::INFINITY).is_none());
    }

    #[test]
    fn handles_non_finite_annotation_coordinates_safely() {
        let (ax, ay, aw, ah) = annotation_box(
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NAN,
            320.0,
            180.0,
        )
        .unwrap();
        assert!(ax.is_finite() && ay.is_finite() && aw.is_finite() && ah.is_finite());
        assert_eq!(ax, 0.0);
        assert_eq!(ay, 0.0);
        assert_eq!(aw, 60.0);
        assert_eq!(ah, 24.0);
    }
}
