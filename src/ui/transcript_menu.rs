use super::state::{AppState, Modal};
use super::{Pal, widgets};
use crate::api::types::{CaptionTrack, VideoItem};
use crate::downloads::transcript::{self, Choice};
use crate::events::dispatch;
use crate::i18n::t;
use rune::{Color, El, ScrollSpec, TextEdit, Tx, col, el, row, text, text_input};

pub fn open_picker(s: &mut AppState, video: VideoItem, tracks: Vec<CaptionTrack>) {
    s.transcript_filter = TextEdit::new("");
    let choices: Vec<Choice> = tracks
        .into_iter()
        .map(|track| {
            let original = track.lang.ends_with("-orig");
            Choice { track, original }
        })
        .collect();
    s.modal = Some(Modal::Transcript(video, choices));
}

pub fn open_for_video(s: &mut AppState, video: VideoItem, format: Option<String>) {
    let vid = video.id.clone();
    s.push_toast(t("Loading transcripts..."));
    std::thread::spawn(move || match transcript::available(&vid) {
        Ok(choices) if choices.is_empty() => {
            dispatch(|state, _| state.push_toast(t("No captions available for this video")));
        }
        Ok(choices) => {
            dispatch(move |state, _| {
                if let Some(fmt) = format {
                    if choices.len() == 1 {
                        crate::downloads::start_with_track(
                            video,
                            Some(fmt),
                            Some(choices[0].track.clone()),
                        );
                        return;
                    }
                }
                state.transcript_filter = TextEdit::new("");
                state.modal = Some(Modal::Transcript(video, choices));
            });
        }
        Err(_) => {
            dispatch(|state, _| state.push_toast(t("Could not load captions")));
        }
    });
}

pub fn modal_view(s: &AppState, video: &VideoItem, choices: &[Choice], p: Pal) -> El {
    let query = s.transcript_filter.text.trim();
    let mut list = col()
        .key("tr-list")
        .w_full()
        .max_h(340.0)
        .gap(6.0)
        .scroll(ScrollSpec::default());
    let mut shown = 0usize;
    for (i, choice) in choices.iter().enumerate() {
        if !query.is_empty() && !choice.matches(query) {
            continue;
        }
        shown += 1;
        let label = choice.label();
        let v_txt = video.clone();
        let t_txt = choice.track.clone();
        let v_srt = video.clone();
        let t_srt = choice.track.clone();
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
                .gap(8.0)
                .child(text(label).font(p.body()).color(p.text).truncate().shrink())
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
                                s.close_modal();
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
                                s.close_modal();
                            },
                        )),
                ),
        );
    }
    if shown == 0 {
        list = list.child(
            text(if choices.is_empty() {
                t("No captions available for this video")
            } else {
                t("No matching languages")
            })
            .font(p.body())
            .color(p.text2),
        );
    }

    let mut dialog = col()
        .key("transcript-dialog")
        .w(460.0)
        .padding(20.0)
        .gap(12.0)
        .radius(14.0)
        .fill(p.surface)
        .border(1.0, p.border)
        .on_press(|_: &mut AppState| {})
        .child(text(t("Download transcript")).font(p.title()).color(p.text));

    if choices.len() > 4 {
        dialog = dialog.child(
            text_input(&s.transcript_filter, p.body())
                .key("tr-filter")
                .label(t("Filter language"))
                .w_full()
                .single_line()
                .placeholder(t("Filter language..."), p.text3)
                .on_edit(|s: &mut AppState| &mut s.transcript_filter),
        );
    }

    dialog = dialog.child(list).child(
        row().w_full().justify_end().child(widgets::pill_btn(
            "tr-close",
            t("Close"),
            None,
            false,
            p,
            |s: &mut AppState, _: &mut Tx| s.close_modal(),
        )),
    );

    el().key("transcript-backdrop")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .center()
        .fill(Color::BLACK.alpha(0.55))
        .on_press(|s: &mut AppState| s.close_modal())
        .child(dialog)
}
