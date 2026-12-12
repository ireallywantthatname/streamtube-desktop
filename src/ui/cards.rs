use super::image_cache::url_pixels;
use super::state::{AppState, ContextMenu, Modal};
use super::{Pal, Route, icon};
use crate::api::innertube;
use crate::api::types::{ChannelItem, PlaylistItem, VideoItem};
use crate::i18n::t;
use crate::store;
use rune::tok::motion;
use rune::{Color, Cursor, El, SurfaceFit, Tx, col, el, row, text};

fn thumbnail_radius() -> f32 {
    store::settings_snapshot().thumb_radius
}

pub fn video_card(key: String, video: &VideoItem, width: f32, p: Pal, s: &AppState) -> El {
    let thumb_h = (width * 9.0 / 16.0).round();
    let rad = thumbnail_radius();
    let thumb_url = if video.thumbnail.is_empty() {
        innertube::default_thumb(&video.id)
    } else {
        video.thumbnail.clone()
    };
    let previewing = s.preview.showing() == Some(video.id.as_str());
    let progress = store::resume_position(&video.id)
        .zip(video.duration_secs.filter(|d| *d > 0))
        .map(|(pos, dur)| (pos as f32 / dur as f32).clamp(0.0, 1.0));

    let mut thumb = el()
        .key(format!("{key}/thumb"))
        .size(width, thumb_h)
        .radius(rad)
        .clip_rounded(rad)
        .fill(p.surface);

    if previewing {
        thumb = thumb.native_surface(&s.preview.surface, SurfaceFit::Fill);
    } else if let Some(px) = url_pixels(&thumb_url) {
        thumb = thumb.pixels_fit(&px, SurfaceFit::Fill);
    }

    if video.is_live {
        thumb = thumb.child(
            el().key(format!("{key}/live"))
                .absolute(width - 48.0, thumb_h - 24.0)
                .px(6.0)
                .py(2.0)
                .radius(4.0)
                .fill(Color::srgb(0xcc0000))
                .child(text("LIVE").font(p.caption()).color(Color::WHITE)),
        );
    } else if let Some(dur) = &video.duration_text {
        if !dur.is_empty() {
            let est_w = (dur.len() as f32 * 7.2 + 12.0).max(34.0);
            thumb = thumb.child(
                el().key(format!("{key}/dur"))
                    .absolute((width - est_w - 6.0).max(4.0), thumb_h - 24.0)
                    .px(5.0)
                    .py(2.0)
                    .radius(4.0)
                    .fill(Color::BLACK.alpha(0.82))
                    .child(text(dur.as_str()).font(p.caption()).color(Color::WHITE)),
            );
        }
    }

    if let Some(frac) = progress {
        if frac > 0.02 {
            thumb = thumb
                .child(
                    el().key(format!("{key}/prog-bg"))
                        .absolute(0.0, thumb_h - 3.0)
                        .size(width, 3.0)
                        .fill(Color::WHITE.alpha(0.28)),
                )
                .child(
                    el().key(format!("{key}/prog-fg"))
                        .absolute(0.0, thumb_h - 3.0)
                        .size(width * frac, 3.0)
                        .fill(p.accent),
                );
        }
    }

    let show_avatars = !store::settings_snapshot().hide_channel_avatars;
    let show_views = !store::settings_snapshot().hide_view_counts;

    let mut meta_parts = Vec::new();
    if show_views {
        if let Some(v) = &video.views_text {
            if !v.is_empty() {
                meta_parts.push(v.as_str());
            }
        }
    }
    if let Some(pub_t) = &video.published_text {
        if !pub_t.is_empty() {
            meta_parts.push(pub_t.as_str());
        }
    }
    let meta_line = meta_parts.join(" · ");

    let v_open = video.clone();
    let v_mid = video.clone();
    let v_ctx = video.clone();
    let v_hover_id = video.id.clone();
    let ch_id = video.channel_id.clone();

    let mut info_col = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(3.0)
        .child(
            text(video.title.as_str())
                .font(p.body_bold())
                .color(p.text)
                .wrap(),
        );

    if !video.channel_name.is_empty() {
        let mut ch_el = el().child(
            text(video.channel_name.as_str())
                .font(p.small())
                .color(p.text2)
                .truncate(),
        );
        if let Some(cid) = ch_id {
            ch_el = ch_el.cursor(Cursor::Pointer).on_press(move |s: &mut AppState, tx: &mut Tx| {
                s.navigate(Route::Channel(cid.clone()), tx);
            });
        }
        info_col = info_col.child(ch_el);
    }

    if !meta_line.is_empty() {
        info_col = info_col.child(text(meta_line).font(p.small()).color(p.text2).truncate());
    }

    if video.is_members_only {
        info_col = info_col.child(
            el().px(6.0)
                .py(2.0)
                .radius(4.0)
                .fill(p.members.alpha(0.18))
                .child(text(t("Members only")).font(p.caption()).color(p.members)),
        );
    }

    let mut bottom = row().w_full().gap(10.0).pt(8.0);
    if show_avatars {
        let mut av = el().size(34.0, 34.0).radius(17.0).clip_rounded(17.0).fill(p.surface2);
        if let Some(url) = &video.channel_avatar {
            if let Some(px) = url_pixels(url) {
                av = av.pixels_fit(&px, SurfaceFit::Fill);
            }
        }
        bottom = bottom.child(av);
    }
    bottom = bottom.child(info_col);

    col()
        .key(key)
        .w(width)
        .radius(rad)
        .cursor(Cursor::Pointer)
        .motion(motion::SNAPPY)
        .on_hover_change(move |s: &mut AppState, inside, _| {
            let main_playing = s.player().video.is_some() && !s.player().paused && !s.player().eof;
            s.preview.hover(&v_hover_id, inside, main_playing);
        })
        .on_press(move |s: &mut AppState, tx: &mut Tx| {
            s.open_video(v_open.clone(), None, None, tx);
        })
        .on_middle_press(move |s: &mut AppState| {
            s.open_tab(
                Route::Watch {
                    id: v_mid.id.clone(),
                    playlist: None,
                    start: None,
                },
                false,
            );
        })
        .on_secondary_press(move |s: &mut AppState, p, _| {
            s.context_menu = Some(ContextMenu {
                x: p.x,
                y: p.y,
                video: Some(v_ctx.clone()),
                for_player: false,
            });
        })
        .child(thumb)
        .child(bottom)
}

pub fn compact_video_row(key: String, video: &VideoItem, active: bool, p: Pal) -> El {
    let thumb_w = store::settings_snapshot().up_next_thumbnail_width as f32;
    let thumb_h = (thumb_w * 9.0 / 16.0).round();
    let thumb_url = video
        .compact_thumbnail
        .clone()
        .filter(|u| !u.is_empty())
        .unwrap_or_else(|| {
            if video.thumbnail.is_empty() {
                innertube::default_thumb(&video.id)
            } else {
                video.thumbnail.clone()
            }
        });
    let mut thumb = el()
        .size(thumb_w, thumb_h)
        .radius(8.0)
        .clip_rounded(8.0)
        .fill(p.surface);
    if let Some(px) = url_pixels(&thumb_url) {
        thumb = thumb.pixels_fit(&px, SurfaceFit::Fill);
    }
    if let Some(dur) = &video.duration_text {
        if !dur.is_empty() {
            let est_w = (dur.len() as f32 * 6.8 + 10.0).max(30.0);
            thumb = thumb.child(
                el().absolute((thumb_w - est_w - 4.0).max(2.0), thumb_h - 21.0)
                    .px(4.0)
                    .py(1.0)
                    .radius(4.0)
                    .fill(Color::BLACK.alpha(0.82))
                    .child(text(dur.as_str()).font(p.caption()).color(Color::WHITE)),
            );
        }
    }

    let v_open = video.clone();
    let v_mid = video.clone();
    let v_ctx = video.clone();
    let mut meta = video.channel_name.clone();
    if let Some(views) = &video.views_text {
        if !views.is_empty() {
            if !meta.is_empty() {
                meta.push_str(" · ");
            }
            meta.push_str(views);
        }
    }

    row()
        .key(key)
        .w_full()
        .gap(10.0)
        .padding(6.0)
        .radius(10.0)
        .fill(if active { p.surface2 } else { Color::TRANSPARENT })
        .hover(p.surface)
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut AppState, tx: &mut Tx| {
            s.open_video(v_open.clone(), None, None, tx);
        })
        .on_middle_press(move |s: &mut AppState| {
            s.open_tab(
                Route::Watch {
                    id: v_mid.id.clone(),
                    playlist: None,
                    start: None,
                },
                false,
            );
        })
        .on_secondary_press(move |s: &mut AppState, p, _| {
            s.context_menu = Some(ContextMenu {
                x: p.x,
                y: p.y,
                video: Some(v_ctx.clone()),
                for_player: false,
            });
        })
        .child(thumb)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(4.0)
                .child(text(video.title.as_str()).font(p.body_bold()).color(p.text).wrap())
                .child(text(meta).font(p.small()).color(p.text2).truncate()),
        )
}

pub fn channel_row(key: String, ch: &ChannelItem, p: Pal) -> El {
    let cid = ch.id.clone();
    let mut av = el().size(64.0, 64.0).radius(32.0).clip_rounded(32.0).fill(p.surface);
    if let Some(url) = &ch.avatar {
        if let Some(px) = url_pixels(url) {
            av = av.pixels_fit(&px, SurfaceFit::Fill);
        }
    }
    let sub_text = ch.subscribers_text.as_deref().unwrap_or("");
    let subscribed = store::is_subscribed(&ch.id);
    let sub_id = ch.id.clone();
    let sub_name = ch.name.clone();
    let sub_av = ch.avatar.clone();

    row()
        .key(key)
        .w_full()
        .padding(12.0)
        .gap(16.0)
        .center_y()
        .radius(12.0)
        .fill(p.surface.alpha(0.5))
        .hover(p.surface)
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut AppState, tx: &mut Tx| {
            s.navigate(Route::Channel(cid.clone()), tx);
        })
        .child(av)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(4.0)
                .child(text(ch.name.as_str()).font(p.title()).color(p.text))
                .child(text(sub_text).font(p.small()).color(p.text2))
                .child(
                    text(ch.description.as_deref().unwrap_or(""))
                        .font(p.small())
                        .color(p.text2)
                        .truncate(),
                ),
        )
        .child(super::widgets::pill_btn(
            format!("sub-{}", ch.id),
            if subscribed { t("Subscribed") } else { t("Subscribe") },
            None,
            !subscribed,
            p,
            move |s: &mut AppState, _| {
                if store::is_subscribed(&sub_id) {
                    store::unsubscribe(&sub_id);
                    s.push_toast(t("Unsubscribed"));
                } else {
                    store::subscribe(&sub_id, &sub_name, sub_av.as_deref());
                    s.push_toast(t("Subscribed"));
                }
            },
        ))
}

pub fn playlist_card(key: String, pl: &PlaylistItem, width: f32, p: Pal) -> El {
    let thumb_h = (width * 9.0 / 16.0).round();
    let pid = pl.id.clone();
    let mut thumb = el()
        .size(width, thumb_h)
        .radius(12.0)
        .clip_rounded(12.0)
        .fill(p.surface);
    if let Some(url) = &pl.thumbnail {
        if let Some(px) = url_pixels(url) {
            thumb = thumb.pixels_fit(&px, SurfaceFit::Fill);
        }
    }
    if let Some(cnt) = &pl.video_count_text {
        thumb = thumb.child(
            row()
                .absolute(width - 84.0, thumb_h - 26.0)
                .px(8.0)
                .py(3.0)
                .gap(4.0)
                .radius(6.0)
                .fill(Color::BLACK.alpha(0.8))
                .child(icon("list-video", 14.0, Color::WHITE))
                .child(text(cnt.as_str()).font(p.caption()).color(Color::WHITE)),
        );
    }
    col()
        .key(key)
        .w(width)
        .gap(6.0)
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut AppState, tx: &mut Tx| {
            s.navigate(Route::Playlist(pid.clone()), tx);
        })
        .child(thumb)
        .child(text(pl.title.as_str()).font(p.body_bold()).color(p.text).wrap())
        .child(
            text(pl.channel_name.as_deref().unwrap_or(""))
                .font(p.small())
                .color(p.text2)
                .truncate(),
        )
}

pub fn open_download_modal(s: &mut AppState, video: VideoItem) {
    s.modal = Some(Modal::Download(video));
}
