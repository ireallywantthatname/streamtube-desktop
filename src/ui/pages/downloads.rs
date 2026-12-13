use super::super::image_cache::url_pixels;
use super::super::state::AppState;
use super::super::widgets::{empty_state, icon_btn, pill_btn};
use super::super::Pal;
use crate::api::innertube;
use crate::downloads::{self, JobStatus, ToolFetch};
use crate::i18n::{t, tf};
use crate::store;
use rune::{Cursor, El, FileDialogOptions, ScrollSpec, SurfaceFit, Tx, col, el, row, text};

pub fn view(s: &AppState, width: f32, height: f32, p: Pal) -> El {
    let jobs = downloads::jobs_snapshot();
    let ytdlp = s.cached_ytdlp.as_deref();
    let ffmpeg = s.cached_ffmpeg.as_deref();
    let ytdlp_fetch = downloads::ytdlp_fetch();
    let ffmpeg_fetch = downloads::ffmpeg_fetch();
    let dl_dir = store::settings_snapshot().download_dir.clone();
    let has_finished = jobs.iter().any(|j| {
        matches!(
            j.status,
            JobStatus::Done(_) | JobStatus::Failed(_) | JobStatus::Cancelled
        )
    });

    let dir_open = dl_dir.clone();
    let mut header = row()
        .w_full()
        .gap(8.0)
        .flex_wrap()
        .center_y()
        .child(text(t("Downloads")).font(p.h1()).color(p.text))
        .child(el().grow(1.0))
        .child(pill_btn(
            "dl-open-dir",
            t("Open folder"),
            Some("folder"),
            false,
            p,
            move |_, _| {
                if !dir_open.is_empty() {
                    downloads::reveal_in_folder(&dir_open);
                }
            },
        ))
        .child(pill_btn(
            "dl-change-dir",
            t("Change folder"),
            Some("folder"),
            false,
            p,
            |_, tx: &mut Tx| {
                let opts = FileDialogOptions {
                    title: t("Choose download folder").into(),
                    ..Default::default()
                };
                tx.open_folder(opts, |state: &mut AppState, res, _| {
                    if let Ok(Some(dir)) = res {
                        let d = dir.to_string_lossy().into_owned();
                        store::update_settings(|st| {
                            st.download_dir = d.clone();
                            st.download_dir_chosen = true;
                        });
                        state.download_dir_edit = rune::TextEdit::new(&d);
                        state.push_toast(t("Download folder saved"));
                    }
                });
            },
        ));
    if has_finished {
        header = header.child(pill_btn(
            "dl-clear-done",
            t("Clear finished"),
            Some("trash-2"),
            false,
            p,
            |_, _| {
                downloads::clear_history();
            },
        ));
    }

    let tools_bar = row()
        .w_full()
        .padding(14.0)
        .gap(14.0)
        .center_y()
        .radius(12.0)
        .fill(p.surface)
        .child(tool_status(
            "yt-dlp",
            ytdlp,
            ytdlp_fetch.as_ref(),
            downloads::YTDLP_SIZE,
            p,
            || downloads::fetch_ytdlp(),
        ))
        .child(tool_status(
            "FFmpeg",
            ffmpeg,
            ffmpeg_fetch.as_ref(),
            downloads::FFMPEG_SIZE,
            p,
            || downloads::fetch_ffmpeg(),
        ));

    let mut content = col()
        .key("downloads-scroll")
        .size(width, height)
        .padding(20.0)
        .gap(16.0)
        .scroll(ScrollSpec::default())
        .child(header)
        .child(tools_bar);

    if jobs.is_empty() {
        content = content.child(empty_state(
            t("No downloads yet"),
            t("Use the Download button on any video or playlist to save it locally."),
            p,
        ));
    } else {
        let mut list = col().w_full().gap(10.0);
        for job in jobs.iter().rev() {
            let jid = job.id;
            let (status_label, status_color, path_done) = match &job.status {
                JobStatus::Queued => (t("Queued").to_string(), p.text2, None),
                JobStatus::Running => {
                    let pct = (job.progress * 100.0).round() as u32;
                    let d = if job.detail.is_empty() {
                        format!("{pct}%")
                    } else {
                        format!("{pct}% · {}", job.detail)
                    };
                    (d, p.accent, None)
                }
                JobStatus::Done(path) => (t("Completed").to_string(), p.success, Some(path.clone())),
                JobStatus::Failed(err) => (tf!("Failed: {0}", err), p.danger, None),
                JobStatus::Cancelled => (t("Cancelled").to_string(), p.text2, None),
            };

            let mut actions = row().gap(6.0).center_y();
            match &job.status {
                JobStatus::Queued | JobStatus::Running => {
                    actions = actions.child(pill_btn(
                        format!("dl-cancel-{jid}"),
                        t("Cancel"),
                        Some("x"),
                        false,
                        p,
                        move |_, _| downloads::cancel(jid),
                    ));
                }
                JobStatus::Done(_) => {
                    if let Some(path) = path_done.clone() {
                        let p_reveal = path.clone();
                        actions = actions
                            .child(pill_btn(
                                format!("dl-open-{jid}"),
                                t("Open"),
                                Some("external-link"),
                                false,
                                p,
                                move |_, _| downloads::open_file(&path),
                            ))
                            .child(icon_btn(
                                format!("dl-reveal-{jid}"),
                                "folder",
                                t("Reveal in folder"),
                                p,
                                move |_, _| downloads::reveal_in_folder(&p_reveal),
                            ));
                    }
                    actions = actions
                        .child(icon_btn(
                            format!("dl-del-{jid}"),
                            "trash-2",
                            t("Delete file"),
                            p,
                            move |_, _| {
                                downloads::delete_file(jid);
                            },
                        ))
                        .child(icon_btn(
                            format!("dl-rm-{jid}"),
                            "x",
                            t("Remove"),
                            p,
                            move |_, _| {
                                downloads::remove(jid);
                            },
                        ));
                }
                JobStatus::Failed(_) | JobStatus::Cancelled => {
                    let v = job.video.clone();
                    let fmt = job.format.clone();
                    actions = actions
                        .child(pill_btn(
                            format!("dl-retry-{jid}"),
                            t("Retry"),
                            Some("refresh-cw"),
                            false,
                            p,
                            move |_, _| downloads::start(v.clone(), Some(fmt.clone())),
                        ))
                        .child(icon_btn(
                            format!("dl-rm-{jid}"),
                            "x",
                            t("Remove"),
                            p,
                            move |_, _| {
                                downloads::remove(jid);
                            },
                        ));
                }
            }

            let thumb_url = if job.video.thumbnail.is_empty() {
                innertube::default_thumb(&job.video.id)
            } else {
                job.video.thumbnail.clone()
            };
            let mut thumb = el()
                .size(96.0, 54.0)
                .radius(6.0)
                .clip_rounded(6.0)
                .fill(p.surface2);
            if let Some(px) = url_pixels(&thumb_url) {
                thumb = thumb.pixels_fit(&px, SurfaceFit::Fill);
            }
            let v_open = job.video.clone();
            let mut info_col = col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(
                    text(job.video.title.as_str())
                        .font(p.body_bold())
                        .color(p.text)
                        .truncate(),
                );
            if !job.video.channel_name.is_empty() {
                info_col = info_col.child(
                    text(job.video.channel_name.as_str())
                        .font(p.caption())
                        .color(p.text2)
                        .truncate(),
                );
            }
            info_col = info_col.child(
                text(format!("{} · {}", job.format, status_label))
                    .font(p.small())
                    .color(status_color)
                    .truncate(),
            );
            if let Some(path) = &path_done {
                info_col = info_col.child(
                    text(path.as_str())
                        .font(p.caption())
                        .color(p.text3)
                        .truncate(),
                );
            }

            let mut card = col()
                .key(format!("dl-job-{jid}"))
                .w_full()
                .padding(14.0)
                .gap(8.0)
                .radius(12.0)
                .fill(p.surface)
                .child(
                    row()
                        .w_full()
                        .gap(12.0)
                        .center_y()
                        .child(
                            row()
                                .grow(1.0)
                                .min_w(0.0)
                                .gap(12.0)
                                .center_y()
                                .cursor(Cursor::Pointer)
                                .on_press(move |s: &mut AppState, tx: &mut Tx| {
                                    s.open_video(v_open.clone(), None, None, tx);
                                })
                                .child(thumb)
                                .child(info_col),
                        )
                        .child(actions),
                );

            if matches!(job.status, JobStatus::Running | JobStatus::Queued) {
                let frac = job.progress.clamp(0.0, 1.0);
                let bar_w = (width - 68.0).max(120.0);
                card = card.child(
                    el().size(bar_w, 4.0)
                        .radius(2.0)
                        .fill(p.surface2)
                        .child(el().size(bar_w * frac, 4.0).radius(2.0).fill(p.accent)),
                );
            }

            list = list.child(card);
        }
        content = content.child(list);
    }

    content
}

fn tool_status(
    name: &'static str,
    installed: Option<&str>,
    fetch: Option<&ToolFetch>,
    size: &str,
    p: Pal,
    on_install: impl Fn() + 'static,
) -> El {
    let mut r = row().grow(1.0).gap(10.0).center_y();
    let status_text = match (installed, fetch) {
        (Some(_), _) => (t("Installed").to_string(), p.success),
        (None, Some(ToolFetch::Downloading(pct))) => (format!("{pct}%"), p.accent),
        (None, Some(ToolFetch::Unpacking)) => (t("Installing…").to_string(), p.accent),
        (None, None) => (format!("{} ({size})", t("Not installed")), p.text2),
    };
    r = r.child(
        col()
            .grow(1.0)
            .gap(2.0)
            .child(text(name).font(p.body_bold()).color(p.text))
            .child(
                text(status_text.0)
                    .font(p.small())
                    .color(status_text.1)
                    .truncate(),
            ),
    );
    if installed.is_none() && fetch.is_none() {
        r = r.child(pill_btn(
            format!("install-{name}"),
            t("Install"),
            Some("download"),
            false,
            p,
            move |_, _| on_install(),
        ));
    }
    r
}
