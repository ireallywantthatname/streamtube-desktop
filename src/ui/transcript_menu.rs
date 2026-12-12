use super::state::{AppState, Modal};
use super::{Pal, widgets};
use crate::api::types::{CaptionTrack, VideoItem};
use crate::downloads::transcript;
use crate::i18n::t;
use rune::{Color, El, Tx, col, el, row, text};

pub fn open_picker(s: &mut AppState, video: VideoItem, tracks: Vec<CaptionTrack>) {
    if tracks.len() == 1 {
        let track = tracks.into_iter().next();
        crate::downloads::start_with_track(video, Some("txt".into()), track);
        return;
    }
    s.modal = Some(Modal::Transcript(video, tracks));
}

pub fn modal_view(video: &VideoItem, tracks: &[CaptionTrack], p: Pal) -> El {
    let mut list = col().w_full().gap(6.0);
    for (i, track) in tracks.iter().enumerate() {
        let label = transcript::display_name(track);
        let v_txt = video.clone();
        let t_txt = track.clone();
        let v_srt = video.clone();
        let t_srt = track.clone();
        list = list.child(
            row()
                .key(format!("tr-{i}"))
                .w_full()
                .px(10.0)
                .py(8.0)
                .radius(8.0)
                .fill(p.surface2)
                .center_y()
                .justify_between()
                .child(text(label).font(p.body()).color(p.text))
                .child(
                    row()
                        .gap(6.0)
                        .child(widgets::pill_btn(
                            format!("tr-txt-{i}"),
                            ".txt",
                            None,
                            false,
                            p,
                            move |s: &mut AppState, _| {
                                crate::downloads::start_with_track(
                                    v_txt.clone(),
                                    Some("txt".into()),
                                    Some(t_txt.clone()),
                                );
                                s.modal = None;
                            },
                        ))
                        .child(widgets::pill_btn(
                            format!("tr-srt-{i}"),
                            ".srt",
                            None,
                            false,
                            p,
                            move |s: &mut AppState, _| {
                                crate::downloads::start_with_track(
                                    v_srt.clone(),
                                    Some("srt".into()),
                                    Some(t_srt.clone()),
                                );
                                s.modal = None;
                            },
                        )),
                ),
        );
    }
    if tracks.is_empty() {
        list = list.child(text(t("No captions available for this video")).font(p.body()).color(p.text2));
    }

    el().key("transcript-backdrop")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .center()
        .fill(Color::BLACK.alpha(0.55))
        .on_press(|s: &mut AppState| s.modal = None)
        .child(
            col()
                .key("transcript-dialog")
                .w(440.0)
                .padding(20.0)
                .gap(12.0)
                .radius(14.0)
                .fill(p.surface)
                .border(1.0, p.border)
                .child(text(t("Download transcript")).font(p.title()).color(p.text))
                .child(list)
                .child(
                    row().w_full().justify_end().child(widgets::pill_btn(
                        "tr-close",
                        t("Close"),
                        None,
                        false,
                        p,
                        |s: &mut AppState, _: &mut Tx| s.modal = None,
                    )),
                ),
        )
}
