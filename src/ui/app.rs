use super::cards::video_route;
use super::music;
use super::pages;
use super::pip;
use super::state::{AppState, ContextMenu, Modal};
use super::transcript_menu;
use super::{Pal, Route, icon, widgets};
use crate::api::{auth, innertube};
use crate::downloads;
use crate::events::{self, AppEvent, dispatch};
use crate::i18n::t;
use crate::media_session::{Command as MediaCommand, Snapshot, State as MediaState};
use crate::player::aspect;
use crate::player::controller::KeyboardFeedback;
use crate::store;
use crate::tray::TrayCommand;
use rune::tok::motion;
use rune::{
    BackdropBlur, CloseResponse, Color, Cursor, Cx, El, Key, KeyEvent, MediaKey, ScrollSpec, Tx,
    Waker, WindowGeometry, col, el, row, text, text_input,
};
use std::time::{Duration, Instant};

const TOP_BAR_H: f32 = 54.0;
const TAB_BAR_H: f32 = 36.0;
const SIDEBAR_W: f32 = 228.0;
const RAIL_W: f32 = 76.0;
const RAIL_BELOW: f32 = 1000.0;
const NO_SIDEBAR_BELOW: f32 = 800.0;

pub fn shortcut_key(key: &str) -> &str {
    match key {
        "ф" | "Ф" => "a",
        "и" | "И" => "b",
        "с" | "С" => "c",
        "в" | "В" => "d",
        "у" | "У" => "e",
        "а" | "А" => "f",
        "п" | "П" => "g",
        "р" | "Р" => "h",
        "ш" | "Ш" => "i",
        "о" | "О" => "j",
        "л" | "Л" => "k",
        "д" | "Д" => "l",
        "ь" | "Ь" => "m",
        "т" | "Т" => "n",
        "щ" | "Щ" => "o",
        "з" | "З" => "p",
        "й" | "Й" => "q",
        "к" | "К" => "r",
        "ы" | "Ы" => "s",
        "е" | "Е" => "t",
        "г" | "Г" => "u",
        "м" | "М" => "v",
        "ц" | "Ц" => "w",
        "ч" | "Ч" => "x",
        "н" | "Н" => "y",
        "я" | "Я" => "z",
        "б" => ",",
        "Б" => "<",
        "ю" => ".",
        "Ю" => ">",
        "э" => "'",
        "Э" => "\"",
        _ => key,
    }
}

pub fn route_from_link(arg: &str) -> Option<Route> {
    let arg = crate::links::normalize(arg);
    let search_arg = arg
        .contains("/results?")
        .then(|| {
            arg.split(['?', '&'])
                .find_map(|kv| kv.strip_prefix("search_query="))
        })
        .flatten()
        .map(|q| crate::api::http::urldecode(&q.replace('+', " ")))
        .filter(|q| !q.trim().is_empty());
    let param = |key: &str| {
        arg.split(['?', '&', '#'])
            .skip(1)
            .find_map(|kv| kv.strip_prefix(key).and_then(|v| v.strip_prefix('=')))
            .map(str::to_string)
    };
    search_arg.map(Route::Search).or_else(|| {
        innertube::parse_youtube_url(&arg).map(|r| match r {
            innertube::ResolvedUrl::Video(id) => Route::Watch {
                id,
                playlist: param("list").filter(|l| !l.is_empty()),
                start: param("t")
                    .or_else(|| param("start"))
                    .and_then(|t| parse_link_time(&t))
                    .filter(|t| *t > 0.0),
            },
            innertube::ResolvedUrl::Channel(id) => Route::Channel(id),
            innertube::ResolvedUrl::Playlist(id) => Route::Playlist(id),
        })
    })
}

fn parse_link_time(t: &str) -> Option<f64> {
    if let Ok(s) = t.trim_end_matches('s').parse::<f64>() {
        return Some(s);
    }
    let (mut total, mut num) = (0.0, String::new());
    for c in t.chars() {
        if c.is_ascii_digit() || c == '.' {
            num.push(c);
        } else {
            let n: f64 = num.parse().ok()?;
            num.clear();
            total += n
                * match c {
                    'h' => 3600.0,
                    'm' => 60.0,
                    's' => 1.0,
                    _ => return None,
                };
        }
    }
    num.is_empty().then_some(total)
}

pub fn setup(s: &mut AppState, waker: Waker) {
    events::set_waker(waker.clone());
    super::image_cache::init(waker.clone());
    s.attach_waker(waker);
    downloads::load_history();
    crate::mpris::init();
    crate::tray::sync_enabled();
    super::app_icon::apply();
    crate::updater::check_on_startup();
    s.refresh_store_caches();
    s.refresh_tool_caches();
    s.sync_account_history(true);
    s.ensure_current_route_loaded();
}

pub fn on_window_geometry(s: &mut AppState, geom: WindowGeometry, _tx: &mut Tx) -> bool {
    let scale = (geom.scale_factor as f32).clamp(0.5, 4.0);
    s.scale_factor = scale;
    if geom.physical_size.0 > 0 && geom.physical_size.1 > 0 {
        let lw = geom.physical_size.0 as f32 / scale;
        let lh = geom.physical_size.1 as f32 / scale;
        if (lw - s.viewport.0).abs() > 0.5 || (lh - s.viewport.1).abs() > 0.5 {
            s.viewport = (lw, lh);
            if !geom.full_screen && !geom.maximized && lw >= 720.0 && lh >= 480.0 {
                let val = serde_json::json!({ "w": lw.round(), "h": lh.round() });
                store::kv_set("window", &val.to_string());
            }
            return true;
        }
    }
    false
}

pub fn on_close_request(s: &mut AppState, tx: &mut Tx) -> CloseResponse {
    if store::settings_snapshot().minimize_to_tray {
        crate::tray::sync_enabled();
        if crate::tray::is_host_shown() {
            s.hidden_to_tray = true;
            s.hide_main_window();
            return CloseResponse::Defer;
        }
    }
    s.hidden_to_tray = false;
    flush_on_exit(s, tx);
    tx.quit();
    CloseResponse::Close
}

pub fn poll(s: &mut AppState, _now: f64, tx: &mut Tx) -> bool {
    let mut changed = false;

    for ev in events::drain() {
        match ev {
            AppEvent::Mpv { player_id, event } => {
                if let Some(p) = s.player_by_id_mut(player_id) {
                    if p.on_mpv_event(event) {
                        changed = true;
                    }
                }
            }
            AppEvent::PreviewMpv(event) => {
                if s.preview.on_event(event) {
                    changed = true;
                }
            }
            AppEvent::Media(cmd) => {
                apply_media_command(s, cmd, tx);
                changed = true;
            }
            AppEvent::Tray(cmd) => {
                match cmd {
                    TrayCommand::Show(token) => s.show_main_window(token),
                    TrayCommand::TogglePause => s.player_mut().toggle_pause(),
                    TrayCommand::HostLost => {
                        if s.hidden_to_tray {
                            s.show_main_window(None);
                        }
                    }
                    TrayCommand::Quit => {
                        flush_on_exit(s, tx);
                        tx.quit();
                    }
                }
                changed = true;
            }
            AppEvent::OpenLink(arg) => {
                s.show_main_window(None);
                if let Some(route) = route_from_link(&arg) {
                    s.navigate(route, tx);
                    changed = true;
                }
            }
            AppEvent::Toast(msg) => {
                s.push_toast(msg);
                changed = true;
            }
            AppEvent::Refresh => {
                changed = true;
            }
            AppEvent::Task(task) => {
                task(s, tx);
                changed = true;
            }
        }
    }

    if s.refresh_store_caches() {
        changed = true;
    }
    if s.refresh_tool_caches() {
        changed = true;
    }

    if !s.history_sync_in_flight && !crate::incognito::active() {
        let should_sync = s
            .history_sync_at
            .is_some_and(|at| at.elapsed() >= Duration::from_secs(300));
        if should_sync {
            s.sync_account_history(false);
        }
    }

    let now = Instant::now();
    if let Some(due) = s.search_suggest_due {
        if now >= due {
            s.fire_search_suggestions();
        }
    }

    if let Some(since) = s.space_down_at {
        if since.elapsed() >= Duration::from_millis(280) && s.player().boost.is_none() {
            s.player_mut().start_boost();
            s.show_feedback(KeyboardFeedback::Speed(2.0));
            changed = true;
        }
    }

    let before_toasts = s.toasts.len();
    s.toasts.retain(|t| t.expires > now);
    if s.toasts.len() != before_toasts {
        changed = true;
    }

    let settings = store::settings_snapshot();
    let active_idx = s.active_tab.min(s.tabs.len().saturating_sub(1));
    let mut ended_players: Vec<(usize, bool)> = Vec::new();
    if s.shared_player.ended_event {
        s.shared_player.ended_event = false;
        ended_players.push((active_idx, true));
    }
    for (idx, tab) in s.tabs.iter_mut().enumerate() {
        if let Some(p) = &mut tab.player {
            if p.ended_event {
                p.ended_event = false;
                ended_players.push((idx, false));
            }
        }
    }

    for (tab_idx, is_shared) in ended_players {
        let is_active = tab_idx == active_idx;
        let route = s.tabs[tab_idx].route();
        if matches!(route, Route::Shorts(_)) {
            if is_active {
                if settings.shorts_autoadvance {
                    pages::shorts::step(s, 1);
                } else {
                    s.player_mut().seek_to(0.0);
                    s.player_mut().set_paused(false);
                }
            }
            changed = true;
            continue;
        }
        let has_queue_next = if is_shared {
            s.shared_player.has_next_in_queue()
        } else {
            s.tabs[tab_idx]
                .player
                .as_ref()
                .is_some_and(crate::player::controller::Player::has_next_in_queue)
        };
        let mut started_next = false;
        if has_queue_next || settings.autoplay_next {
            if is_active {
                let before_id = s.player().video.as_ref().map(|v| v.id.clone());
                s.play_next(tx);
                started_next = s.player().video.as_ref().map(|v| v.id.clone()) != before_id;
            } else if let Some(p) = &mut s.tabs[tab_idx].player {
                if let Some(next) = p.next_video() {
                    p.play(next, None);
                    started_next = true;
                }
            }
        }
        if is_active && !started_next && settings.exit_fullscreen_at_end && s.fullscreen {
            s.fullscreen = false;
            tx.set_full_screen(false);
        }
        changed = true;
    }

    let controls_vis = s.controls_visible();
    let feedback_vis = s.player().active_feedback().is_some();
    let sb_unskip_vis = s.player().active_sb_unskip().is_some();
    if controls_vis != s.last_controls_visible
        || feedback_vis != s.last_feedback_visible
        || sb_unskip_vis != s.last_sb_unskip_visible
    {
        s.last_controls_visible = controls_vis;
        s.last_feedback_visible = feedback_vis;
        s.last_sb_unskip_visible = sb_unskip_vis;
        changed = true;
    }

    let active_route = s.tab().route();
    let active_shows_video = matches!(active_route, Route::Watch { .. } | Route::Shorts(_))
        || s.fullscreen
        || s.windowed_fullscreen
        || s.miniplayer_open
        || s.music_now_playing;
    let active_uses_own = s.tabs[active_idx].player.is_some();
    let pip_pid = s.pip_open.then_some(s.pip_player_id).flatten();
    s.shared_player
        .set_video_visible((!active_uses_own && active_shows_video) || pip_pid == Some(s.shared_player.id));
    for (i, tab) in s.tabs.iter_mut().enumerate() {
        if let Some(p) = &mut tab.player {
            p.set_video_visible((i == active_idx && active_shows_video) || pip_pid == Some(p.id));
        }
    }

    let caption_margin = if controls_vis && !matches!(active_route, Route::Shorts(_)) {
        64
    } else {
        22
    };
    {
        let p = s.player_mut();
        p.set_caption_margin(caption_margin);
        if p.show_stats {
            p.refresh_stats_async();
        }
    }

    s.preview.tick_idle();

    if matches!(active_route, Route::Watch { .. }) {
        let tab_id = s.tab().id;
        if let Some(due) = s.tab().watch.chat_next_poll {
            if now >= due {
                s.poll_live_chat(tab_id);
            }
        }
    }

    let keep_awake = s.any_playing_video();
    if keep_awake != s.last_keep_awake {
        s.last_keep_awake = keep_awake;
        tx.set_keep_awake(keep_awake);
    }

    let title = format!("{} - Stream Tube", s.tab().title);
    if title != s.last_window_title {
        s.last_window_title = title.clone();
        tx.set_title(title);
    }

    let snap = Snapshot::of(s.player());
    let playing = snap.as_ref().is_some_and(|sn| sn.state == MediaState::Playing);
    let snap_changed = snap != s.last_mpris_snap;
    if snap_changed || (playing && s.last_mpris_push.elapsed() >= Duration::from_secs(1)) {
        s.last_mpris_push = now;
        s.last_mpris_snap = snap.clone();
        let time = s.player().time;
        crate::mpris::publish(snap, time);
    }

    let active_video = s.any_playing_video();
    let has_timed = !s.toasts.is_empty()
        || feedback_vis
        || sb_unskip_vis
        || (controls_vis && Instant::now() < s.controls_until)
        || s.search_suggest_due.is_some()
        || (matches!(active_route, Route::Watch { .. }) && s.tab().watch.chat_next_poll.is_some());
    if s.space_down_at.is_some() && s.player().boost.is_none() {
        tx.wake_after(Duration::from_millis(80));
    } else if active_video || has_timed {
        tx.wake_after(Duration::from_millis(250));
    }

    changed
}

fn apply_media_command(s: &mut AppState, cmd: MediaCommand, tx: &mut Tx) {
    if !matches!(cmd, MediaCommand::Raise) && s.player().video.is_none() {
        return;
    }
    match cmd {
        MediaCommand::Play => {
            if s.player().paused || s.player().eof {
                s.player_mut().toggle_pause();
            }
        }
        MediaCommand::Pause | MediaCommand::Stop => {
            if !s.player().paused {
                s.player_mut().set_paused(true);
            }
        }
        MediaCommand::Toggle => s.player_mut().toggle_pause(),
        MediaCommand::Next => s.play_next(tx),
        MediaCommand::Previous => s.play_previous(tx),
        MediaCommand::Seek(t) => s.player_mut().seek_to(t),
        MediaCommand::SeekBy(by) => s.player_mut().seek_by(by),
        MediaCommand::Raise => s.show_main_window(None),
    }
}

pub fn flush_on_exit(s: &mut AppState, tx: &mut Tx) {
    if s.flushed_on_exit {
        return;
    }
    s.flushed_on_exit = true;
    s.preview.stop();
    pip::close_floating(s, tx);
    if !s.fullscreen && s.viewport.0 >= 720.0 && s.viewport.1 >= 480.0 {
        let val = serde_json::json!({ "w": s.viewport.0.round(), "h": s.viewport.1.round() });
        store::kv_set("window", &val.to_string());
    }
    for p in s.all_players_mut() {
        p.save_progress(true);
        p.finish_playback_history();
    }
    if let Some(pending) = crate::api::web::pending_reports() {
        let _ = pending.recv_timeout(Duration::from_secs(2));
    }
    crate::links::cleanup();
    crate::tray::remove();
}

pub fn on_key_up(s: &mut AppState, ev: &KeyEvent, _tx: &mut Tx) -> bool {
    if matches!(&ev.key, Key::Text(raw) if raw == " ") {
        if s.space_down_at.take().is_some() {
            if s.player().boost.is_some() {
                s.player_mut().end_boost();
            } else if s.modal.is_none() && s.player().video.is_some() {
                s.player_mut().toggle_pause();
                let fb = if s.player().paused {
                    KeyboardFeedback::Pause
                } else {
                    KeyboardFeedback::Play
                };
                s.show_feedback(fb);
                s.bump_controls();
            }
            return true;
        }
    }
    false
}

pub fn on_key_capture(s: &mut AppState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.key == Key::Escape && tx.text_focused() {
        tx.blur();
        s.search_focused = false;
        s.search_selected = None;
        if s.modal.is_some() {
            s.close_modal();
        }
        return true;
    }
    false
}

fn search_input_key_preview(s: &mut AppState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !s.search_suggestions.is_empty() {
        let count = s.search_suggestions.len().min(8);
        match ev.key {
            Key::Down => {
                let next = match s.search_selected {
                    None => 0,
                    Some(i) => (i + 1) % count,
                };
                s.search_selected = Some(next);
                return true;
            }
            Key::Up => {
                let next = match s.search_selected {
                    None => count.saturating_sub(1),
                    Some(0) => count.saturating_sub(1),
                    Some(i) => i - 1,
                };
                s.search_selected = Some(next);
                return true;
            }
            Key::Enter => {
                if let Some(i) = s.search_selected {
                    if let Some(q) = s.search_suggestions.get(i).cloned() {
                        s.search_edit = rune::TextEdit::new(&q);
                        s.submit_search(q, tx);
                        tx.blur();
                        return true;
                    }
                }
            }
            _ => {}
        }
    }
    if ev.key == Key::Escape {
        tx.blur();
        s.search_focused = false;
        s.search_selected = None;
        return true;
    }
    false
}

pub fn on_key(s: &mut AppState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if on_key_capture(s, ev, tx) {
        return true;
    }

    let has_video = s.player().video.is_some();
    match &ev.key {
        Key::Media(MediaKey::PlayPause) if has_video => {
            s.player_mut().toggle_pause();
            return true;
        }
        Key::Media(MediaKey::Play) if has_video => {
            s.player_mut().set_paused(false);
            return true;
        }
        Key::Media(MediaKey::Pause | MediaKey::Stop) if has_video => {
            s.player_mut().set_paused(true);
            return true;
        }
        Key::Media(MediaKey::Next) if has_video => {
            s.play_next(tx);
            return true;
        }
        Key::Media(MediaKey::Previous) if has_video => {
            s.play_previous(tx);
            return true;
        }
        _ => {}
    }

    if ev.key == Key::Escape {
        if s.modal.is_some() {
            s.close_modal();
            return true;
        }
        if s.context_menu.is_some() {
            s.context_menu = None;
            return true;
        }
        if s.player_menu.is_some() {
            s.player_menu = None;
            return true;
        }
        if s.drawer_open {
            s.drawer_open = false;
            return true;
        }
        if s.fullscreen {
            s.fullscreen = false;
            tx.set_full_screen(false);
            return true;
        }
        if s.windowed_fullscreen {
            s.windowed_fullscreen = false;
            return true;
        }
        return false;
    }

    if s.modal.is_some() {
        return false;
    }

    if let Key::Command(c) = ev.key {
        match c.to_ascii_lowercase() {
            't' => {
                s.open_tab(Route::Home, true);
                return true;
            }
            'w' => {
                let idx = s.active_tab;
                s.close_tab(idx);
                return true;
            }
            '1'..='8' => {
                let n = (c as usize) - ('1' as usize);
                s.switch_tab(n);
                return true;
            }
            '9' => {
                let last = s.tabs.len().saturating_sub(1);
                s.switch_tab(last);
                return true;
            }
            'r' => {
                s.reload_current_route();
                return true;
            }
            'l' | 'k' => {
                s.search_focused = true;
                s.fetch_search_suggestions();
                tx.focus("search-input", true);
                return true;
            }
            '+' | '=' => {
                let cur = store::settings_snapshot().ui_scale;
                let next = store::ui_scale_step(cur, 1);
                store::update_settings(|st| st.ui_scale = next);
                s.push_toast(format!("UI scale: {}%", (next * 100.0).round() as i32));
                return true;
            }
            '-' => {
                let cur = store::settings_snapshot().ui_scale;
                let next = store::ui_scale_step(cur, -1);
                store::update_settings(|st| st.ui_scale = next);
                s.push_toast(format!("UI scale: {}%", (next * 100.0).round() as i32));
                return true;
            }
            '0' => {
                store::update_settings(|st| st.ui_scale = store::UI_SCALE_DEFAULT);
                s.push_toast(t("UI scale: 100%"));
                return true;
            }
            _ => {}
        }
    }

    if ev.mods.ctrl {
        match &ev.key {
            Key::Tab => {
                let len = s.tabs.len().max(1);
                let next = if ev.mods.shift {
                    (s.active_tab + len - 1) % len
                } else {
                    (s.active_tab + 1) % len
                };
                s.switch_tab(next);
                return true;
            }
            Key::PageUp => {
                let len = s.tabs.len().max(1);
                let prev = (s.active_tab + len - 1) % len;
                s.switch_tab(prev);
                return true;
            }
            Key::PageDown => {
                let len = s.tabs.len().max(1);
                let next = (s.active_tab + 1) % len;
                s.switch_tab(next);
                return true;
            }
            _ => {}
        }
    }

    if ev.mods.alt {
        match ev.key {
            Key::Left => {
                s.go_back(tx);
                return true;
            }
            Key::Right => {
                s.go_forward(tx);
                return true;
            }
            _ => {}
        }
    }

    match &ev.key {
        Key::BrowserBack => {
            s.go_back(tx);
            return true;
        }
        Key::BrowserForward => {
            s.go_forward(tx);
            return true;
        }
        Key::Function(5) => {
            s.reload_current_route();
            return true;
        }
        _ => {}
    }

    if tx.text_focused() {
        return false;
    }

    if ev.mods.ctrl {
        match &ev.key {
            Key::Left if has_video => {
                s.player_mut().seek_chapter(-1);
                return true;
            }
            Key::Right if has_video => {
                s.player_mut().seek_chapter(1);
                return true;
            }
            _ => {}
        }
    }

    let route = s.tab().route();
    let in_video_view = matches!(route, Route::Watch { .. } | Route::Shorts(_))
        || s.fullscreen
        || s.windowed_fullscreen;
    let in_playback_controls = in_video_view || s.music_mode || s.miniplayer_open;

    match &ev.key {
        Key::Home if has_video && in_video_view => {
            s.player_mut().seek_to(0.0);
            s.bump_controls();
            true
        }
        Key::End if has_video && in_video_view => {
            let dur = s.player().duration;
            if dur > 1.0 {
                s.player_mut().seek_to((dur - 1.0).max(0.0));
                s.bump_controls();
                return true;
            }
            false
        }
        Key::Left if has_video && in_video_view => {
            let step = store::settings_snapshot().seek_step as f64;
            s.player_mut().seek_by(-step);
            s.show_feedback(KeyboardFeedback::Seek(-step));
            s.bump_controls();
            true
        }
        Key::Right if has_video && in_video_view => {
            let step = store::settings_snapshot().seek_step as f64;
            s.player_mut().seek_by(step);
            s.show_feedback(KeyboardFeedback::Seek(step));
            s.bump_controls();
            true
        }
        Key::Up => {
            if matches!(route, Route::Shorts(_)) {
                pages::shorts::step(s, -1);
                return true;
            }
            if has_video && in_video_view {
                let v = (s.player().volume + 5.0).clamp(0.0, 100.0);
                s.player_mut().set_volume(v);
                s.show_feedback(KeyboardFeedback::Volume(v));
                return true;
            }
            false
        }
        Key::Down => {
            if matches!(route, Route::Shorts(_)) {
                pages::shorts::step(s, 1);
                return true;
            }
            if has_video && in_video_view {
                let v = (s.player().volume - 5.0).clamp(0.0, 100.0);
                s.player_mut().set_volume(v);
                s.show_feedback(KeyboardFeedback::Volume(v));
                return true;
            }
            false
        }
        Key::Text(raw) if !ev.mods.ctrl && !ev.mods.alt && !ev.mods.cmd => {
            let mapped = shortcut_key(raw);
            let lower = mapped.to_ascii_lowercase();
            if lower == "/" {
                s.search_focused = true;
                s.fetch_search_suggestions();
                tx.focus("search-input", true);
                return true;
            }
            if !has_video {
                return false;
            }
            match lower.as_str() {
                " " if in_video_view => {
                    if s.space_down_at.is_none() {
                        s.space_down_at = Some(Instant::now());
                    }
                    true
                }
                "k" if in_playback_controls => {
                    s.player_mut().toggle_pause();
                    let fb = if s.player().paused {
                        KeyboardFeedback::Pause
                    } else {
                        KeyboardFeedback::Play
                    };
                    s.show_feedback(fb);
                    s.bump_controls();
                    true
                }
                "j" if in_video_view => {
                    s.player_mut().seek_by(-10.0);
                    s.show_feedback(KeyboardFeedback::Seek(-10.0));
                    true
                }
                "l" if in_video_view => {
                    s.player_mut().seek_by(10.0);
                    s.show_feedback(KeyboardFeedback::Seek(10.0));
                    true
                }
                "m" if in_playback_controls => {
                    s.player_mut().toggle_mute();
                    let muted = s.player().muted;
                    s.show_feedback(KeyboardFeedback::Mute(muted));
                    true
                }
                "f" if in_video_view => {
                    s.fullscreen = !s.fullscreen;
                    if s.fullscreen {
                        s.windowed_fullscreen = false;
                    }
                    tx.set_full_screen(s.fullscreen);
                    true
                }
                "'" if in_video_view => {
                    if s.fullscreen {
                        s.fullscreen = false;
                        tx.set_full_screen(false);
                    }
                    s.windowed_fullscreen = !s.windowed_fullscreen;
                    true
                }
                "t" if in_video_view => {
                    s.theater = !s.theater;
                    store::update_settings(|st| st.theater_mode = s.theater);
                    true
                }
                "a" if ev.mods.shift && in_video_view => {
                    s.player_mut().ab_mark_a();
                    s.push_toast(t("Loop A set"));
                    true
                }
                "a" if in_video_view => {
                    let next = !s.player().audio_only;
                    s.player_mut().set_audio_only(next);
                    s.push_toast(if next { t("Audio only") } else { t("Video on") });
                    true
                }
                "b" if ev.mods.shift && in_video_view => {
                    s.player_mut().ab_mark_b();
                    s.push_toast(t("Loop B set"));
                    true
                }
                "x" if ev.mods.shift && in_video_view => {
                    s.player_mut().ab_clear();
                    s.push_toast(t("Loop cleared"));
                    true
                }
                "i" if ev.mods.shift && in_video_view => {
                    s.player_mut().show_stats = !s.player().show_stats;
                    true
                }
                "i" if in_playback_controls => {
                    pip::toggle(s, tx);
                    true
                }
                "c" if in_video_view => {
                    s.player_mut().toggle_captions();
                    true
                }
                "z" if in_video_view => {
                    let next = aspect::next_mode(&store::settings_snapshot().aspect_mode);
                    store::update_settings(|st| st.aspect_mode = next.to_string());
                    s.player_mut().apply_settings();
                    s.push_toast(format!("{}: {}", t("Aspect ratio"), t(aspect::label(next))));
                    true
                }
                "," if s.player().paused && in_video_view => {
                    s.player_mut().frame_step(false);
                    true
                }
                "." if s.player().paused && in_video_view => {
                    s.player_mut().frame_step(true);
                    true
                }
                ">" | "+" | "=" if in_playback_controls => {
                    s.player_mut().step_speed(true);
                    let sp = s.player().speed;
                    s.show_feedback(KeyboardFeedback::Speed(sp));
                    true
                }
                "<" | "-" if in_playback_controls => {
                    s.player_mut().step_speed(false);
                    let sp = s.player().speed;
                    s.show_feedback(KeyboardFeedback::Speed(sp));
                    true
                }
                "n" if ev.mods.shift && in_playback_controls => {
                    s.play_next(tx);
                    true
                }
                "p" if ev.mods.shift && in_playback_controls => {
                    s.play_previous(tx);
                    true
                }
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" if in_video_view => {
                    let digit = lower.parse::<u32>().unwrap_or(0) as f64;
                    let dur = s.player().duration;
                    if dur > 0.0 {
                        s.player_mut().seek_to(dur * (digit / 10.0));
                        return true;
                    }
                    false
                }
                _ => false,
            }
        }
        _ => false,
    }
}

pub fn view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let p = Pal::from_settings(cx.system_dark());
    let vw = cx.window_width().max(720.0);
    let vh = cx.window_height().max(480.0);

    if s.fullscreen || s.windowed_fullscreen {
        let mut fs = el()
            .key("fullscreen-root")
            .size(vw, vh)
            .fill(Color::BLACK)
            .child(crate::player::view::player_view(s, vw, vh, p, false));
        if let Some(ctx) = &s.context_menu {
            fs = fs.child(context_menu_overlay(s, ctx, vw, vh, p));
        }
        if let Some(modal) = &s.modal {
            fs = fs.child(modal_overlay(s, modal, p));
        }
        if !s.toasts.is_empty() {
            fs = fs.child(toasts_overlay(s, vw, vh, 0.0, p));
        }
        return fs;
    }

    let show_tabs = s.tabs.len() > 1 || store::settings_snapshot().always_show_tab_bar;
    let route = s.tab().route();
    let is_watch = matches!(route, Route::Watch { .. });
    let music_bar_h = if s.music_mode && s.player().video.is_some() {
        music::MUSIC_BAR_H
    } else {
        0.0
    };
    let header_h = TOP_BAR_H + if show_tabs { TAB_BAR_H } else { 0.0 };
    let body_h = (vh - header_h - music_bar_h).max(200.0);

    let sidebar_w = if is_watch || vw < NO_SIDEBAR_BELOW {
        0.0
    } else if !s.sidebar_open || vw < RAIL_BELOW {
        RAIL_W
    } else {
        SIDEBAR_W
    };
    let content_w = (vw - sidebar_w).max(320.0);

    let page_el = if s.music_now_playing {
        music::now_playing_view(s, content_w, body_h, p)
    } else {
        match &route {
            Route::Home | Route::Explore(_) => pages::home::view(s, content_w, body_h, p),
            Route::Watch { .. } => pages::watch::view(s, content_w, body_h, p),
            Route::Shorts(_) => pages::shorts::view(s, content_w, body_h, p),
            Route::Search(_) => pages::search::view(s, content_w, body_h, p),
            Route::Subscriptions | Route::Channels => {
                pages::subscriptions::view(s, content_w, body_h, p)
            }
            Route::Channel(_) => pages::channel::view(s, content_w, body_h, p),
            Route::Playlist(_) | Route::LocalPlaylist(_) => {
                pages::playlist::view(s, content_w, body_h, p)
            }
            Route::History | Route::Library => pages::library::view(s, content_w, body_h, p),
            Route::Downloads => pages::downloads::view(s, content_w, body_h, p),
            Route::Settings => pages::settings::view(s, content_w, body_h, p),
        }
    };

    let mut body = row().key("app-body").size(vw, body_h);
    if sidebar_w > 0.0 {
        body = body.child(sidebar_view(
            s,
            sidebar_w,
            body_h,
            sidebar_w <= RAIL_W + 1.0,
            p,
        ));
    }
    body = body.child(
        el().key("page-host")
            .size(content_w, body_h)
            .fill(p.bg)
            .child(page_el),
    );

    let mut shell = col()
        .key("app-shell")
        .size(vw, vh)
        .fill(p.bg)
        .child(top_bar(s, vw, p));
    if show_tabs {
        shell = shell.child(tab_bar(s, vw, p));
    }
    shell = shell.child(body);
    if music_bar_h > 0.0 {
        shell = shell.child(music::bottom_bar(s, vw, p));
    }

    let mut root = el().key("root").size(vw, vh).fill(p.bg).child(shell);

    if s.search_focused && !s.search_suggestions.is_empty() {
        root = root.child(search_suggestions_overlay(s, vw, p));
    }

    if s.drawer_open && (is_watch || vw < NO_SIDEBAR_BELOW) {
        root = root.child(
            el().key("drawer-scrim")
                .absolute(0.0, TOP_BAR_H)
                .size(vw, (vh - TOP_BAR_H).max(0.0))
                .fill(Color::BLACK.alpha(0.5))
                .on_press(|s: &mut AppState| s.drawer_open = false)
                .child(
                    sidebar_view(s, SIDEBAR_W, (vh - TOP_BAR_H).max(0.0), false, p)
                        .on_press(|_: &mut AppState| {}),
                ),
        );
    }

    if s.miniplayer_open && !s.pip_open && !is_watch {
        root = root.child(pip::in_app_miniplayer(s, vw, vh, p));
    }

    if let Some(ctx) = &s.context_menu {
        root = root.child(context_menu_overlay(s, ctx, vw, vh, p));
    }

    if let Some(modal) = &s.modal {
        root = root.child(modal_overlay(s, modal, p));
    }

    if !s.toasts.is_empty() {
        root = root.child(toasts_overlay(s, vw, vh, music_bar_h, p));
    }

    root
}

fn nav_arrow_btn(
    key: &str,
    ic: &str,
    label: &str,
    enabled: bool,
    p: Pal,
    on_press: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    let fg = if enabled { p.text } else { p.text3 };
    let mut b = el()
        .key(key)
        .role("button")
        .label(label)
        .size(36.0, 36.0)
        .radius(18.0)
        .center()
        .child(icon(ic, 18.0, fg));
    if enabled {
        b = b
            .cursor(Cursor::Pointer)
            .hover(p.hover)
            .press(p.pressed)
            .on_press(on_press);
    }
    b
}

fn top_bar(s: &AppState, vw: f32, p: Pal) -> El {
    let is_watch = matches!(s.tab().route(), Route::Watch { .. });
    let search_w = (vw * 0.42).clamp(240.0, 560.0);
    let (dl_active, _) = downloads::summary();
    let incog = crate::incognito::active();
    let can_back = s.tab().history.can_back();
    let can_fwd = s.tab().history.can_forward();

    let left = row()
        .gap(4.0)
        .center_y()
        .child(widgets::icon_btn(
            "tb-menu",
            "menu",
            t("Menu"),
            p,
            move |s: &mut AppState, _| {
                if is_watch || vw < NO_SIDEBAR_BELOW {
                    s.drawer_open = !s.drawer_open;
                } else {
                    s.sidebar_open = !s.sidebar_open;
                    store::kv_set("sidebar_open", if s.sidebar_open { "1" } else { "0" });
                }
            },
        ))
        .child(nav_arrow_btn(
            "tb-back",
            "arrow-left",
            t("Back"),
            can_back,
            p,
            |s: &mut AppState, tx: &mut Tx| s.go_back(tx),
        ))
        .child(nav_arrow_btn(
            "tb-fwd",
            "arrow-right",
            t("Forward"),
            can_fwd,
            p,
            |s: &mut AppState, tx: &mut Tx| s.go_forward(tx),
        ));

    let search = row()
        .key("tb-search-box")
        .w(search_w)
        .h(38.0)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .radius(19.0)
        .fill(p.surface)
        .border(1.0, if s.search_focused { p.accent } else { p.border })
        .child(
            text_input(&s.search_edit, p.body())
                .key("search-input")
                .label(t("Search"))
                .grow(1.0)
                .min_w(0.0)
                .placeholder(t("Search YouTube or paste a link…"), p.text3)
                .single_line()
                .on_key_preview(search_input_key_preview)
                .on_edit(|s: &mut AppState| &mut s.search_edit)
                .on_focus_change(|s: &mut AppState, focused, _| {
                    s.search_focused = focused;
                    if focused {
                        s.fetch_search_suggestions();
                    } else {
                        s.search_selected = None;
                    }
                })
                .on_input_change(|s: &mut AppState, _| {
                    s.search_focused = true;
                    s.fetch_search_suggestions();
                })
                .on_submit(|s: &mut AppState, tx: &mut Tx| {
                    let q = s.search_edit.text.clone();
                    s.submit_search(q, tx);
                    tx.blur();
                }),
        )
        .child(widgets::icon_btn(
            "tb-search-go",
            "search",
            t("Search"),
            p,
            |s: &mut AppState, tx: &mut Tx| {
                let q = s.search_edit.text.clone();
                s.submit_search(q, tx);
                tx.blur();
            },
        ));

    let mut right = row()
        .gap(4.0)
        .center_y()
        .child(widgets::icon_btn(
            "tb-newtab",
            "plus",
            t("New tab"),
            p,
            |s: &mut AppState, _| s.open_tab(Route::Home, true),
        ))
        .child(
            el().key("tb-incog")
                .role("button")
                .label(t("Incognito"))
                .size(36.0, 36.0)
                .radius(18.0)
                .center()
                .cursor(Cursor::Pointer)
                .fill(if incog {
                    p.accent.alpha(0.22)
                } else {
                    Color::TRANSPARENT
                })
                .hover(p.hover)
                .on_press(|s: &mut AppState| {
                    let next = !crate::incognito::active();
                    crate::incognito::set(next);
                    if next {
                        for p in s.all_players_mut() {
                            p.abandon_playback_history();
                        }
                    }
                    s.after_account_change();
                    s.push_toast(if next {
                        t("Incognito on")
                    } else {
                        t("Incognito off")
                    });
                })
                .child(icon("incognito", 18.0, if incog { p.accent } else { p.text })),
        )
        .child(widgets::icon_btn(
            "tb-dl",
            "download",
            t("Downloads"),
            p,
            |s: &mut AppState, tx: &mut Tx| s.navigate(Route::Downloads, tx),
        ));

    if dl_active > 0 {
        right = right.child(widgets::badge(dl_active.to_string(), p.accent, Color::WHITE, p));
    }

    if let Some(acc) = auth::account() {
        let label = acc.name;
        let has_other = !auth::other_accounts().is_empty();
        right = right.child(widgets::pill_btn(
            "tb-account",
            label,
            Some("circle-user"),
            false,
            p,
            move |s: &mut AppState, tx: &mut Tx| {
                if has_other {
                    if let Some(next_acc) = auth::switch_to(0) {
                        s.after_account_change();
                        s.push_toast(crate::i18n::tf!("Switched to {0}", next_acc.name));
                        return;
                    }
                }
                s.settings_section = super::state::SettingsSection::Account;
                s.navigate(Route::Settings, tx);
            },
        ));
    }

    right = right.child(widgets::icon_btn(
        "tb-settings",
        "settings",
        t("Settings"),
        p,
        |s: &mut AppState, tx: &mut Tx| s.navigate(Route::Settings, tx),
    ));

    row()
        .key("top-bar")
        .w(vw)
        .h(TOP_BAR_H)
        .px(12.0)
        .center_y()
        .justify_between()
        .fill(p.bg)
        .border_sides([0.0, 0.0, 1.0, 0.0], p.border)
        .window_drag()
        .child(left)
        .child(search)
        .child(right)
}

fn tab_bar(s: &AppState, vw: f32, p: Pal) -> El {
    let can_close = s.tabs.len() > 1;
    let mut strip = row()
        .key("tab-bar")
        .w(vw)
        .h(TAB_BAR_H)
        .px(10.0)
        .gap(6.0)
        .center_y()
        .fill(p.surface)
        .border_sides([0.0, 0.0, 1.0, 0.0], p.border)
        .scroll_x()
        .scroll_x_wheel(true);

    for (i, tab) in s.tabs.iter().enumerate() {
        let active = i == s.active_tab;
        let mut item = row()
            .key(format!("tab-{}", tab.id))
            .h(28.0)
            .max_w(220.0)
            .px(10.0)
            .gap(8.0)
            .center_y()
            .radius(8.0)
            .fill(if active { p.bg } else { Color::TRANSPARENT })
            .hover(if active { p.bg } else { p.hover })
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut AppState| s.switch_tab(i))
            .on_middle_press(move |s: &mut AppState| s.close_tab(i))
            .child(
                text(tab.title.as_str())
                    .font(p.small())
                    .color(if active { p.text } else { p.text2 })
                    .truncate()
                    .shrink(),
            );
        if can_close {
            item = item.child(
                el().key(format!("tab-x-{}", tab.id))
                    .size(18.0, 18.0)
                    .radius(9.0)
                    .center()
                    .hover(p.hover)
                    .on_press(move |s: &mut AppState| s.close_tab(i))
                    .child(icon("x", 12.0, p.text2)),
            );
        }
        strip = strip.child(item);
    }

    strip.child(
        el().key("tab-add")
            .size(26.0, 26.0)
            .radius(13.0)
            .center()
            .cursor(Cursor::Pointer)
            .hover(p.hover)
            .on_press(|s: &mut AppState| s.open_tab(Route::Home, true))
            .child(icon("plus", 14.0, p.text2)),
    )
}

fn sidebar_view(s: &AppState, width: f32, height: f32, rail: bool, p: Pal) -> El {
    let route = s.tab().route();
    let settings = store::settings_snapshot();
    let mut list = col()
        .key("sidebar")
        .size(width, height)
        .padding(8.0)
        .gap(3.0)
        .fill(p.bg)
        .border_sides([0.0, 1.0, 0.0, 0.0], p.border)
        .scroll(ScrollSpec::default())
        .child(nav_item(
            "nav-home",
            "home",
            t("Home"),
            route == Route::Home,
            rail,
            p,
            |s, tx| {
                s.navigate(Route::Home, tx);
            },
        ));

    if !settings.hide_shorts {
        list = list.child(nav_item(
            "nav-shorts",
            "zap",
            "Shorts",
            matches!(route, Route::Shorts(_)),
            rail,
            p,
            |s, tx| s.navigate(Route::Shorts(None), tx),
        ));
    }

    list = list
        .child(nav_item(
            "nav-subs",
            "tv",
            t("Subscriptions"),
            route == Route::Subscriptions,
            rail,
            p,
            |s, tx| s.navigate(Route::Subscriptions, tx),
        ))
        .child(nav_item(
            "nav-history",
            "history",
            t("History"),
            route == Route::History,
            rail,
            p,
            |s, tx| s.navigate(Route::History, tx),
        ))
        .child(nav_item(
            "nav-library",
            "list-video",
            t("Playlists"),
            route == Route::Library,
            rail,
            p,
            |s, tx| s.navigate(Route::Library, tx),
        ))
        .child(nav_item(
            "nav-downloads",
            "download",
            t("Downloads"),
            route == Route::Downloads,
            rail,
            p,
            |s, tx| s.navigate(Route::Downloads, tx),
        ));

    if !rail && !settings.hide_explore {
        list = list
            .child(el().h(1.0).w_full().my(6.0).fill(p.border))
            .child(
                el().px(10.0)
                    .py(4.0)
                    .child(text(t("Explore")).font(p.caption()).color(p.text2)),
            );
        for (idx, (label, _)) in innertube::EXPLORE.iter().enumerate() {
            let active = route == Route::Explore(idx);
            let ic = match *label {
                "Music" => "music",
                "Gaming" => "gamepad-2",
                "News" => "newspaper",
                "Sports" => "trophy",
                "Live" => "radio",
                "Fashion & Beauty" => "sparkles",
                "Learning" => "graduation-cap",
                _ => "flame",
            };
            list = list.child(nav_item(
                format!("nav-exp-{idx}"),
                ic,
                t(label),
                active,
                false,
                p,
                move |s, tx| s.navigate(Route::Explore(idx), tx),
            ));
        }
    }

    if !rail {
        if auth::signed_in() {
            list = list
                .child(el().h(1.0).w_full().my(6.0).fill(p.border))
                .child(nav_item(
                    "nav-wl",
                    "clock",
                    t("Watch later"),
                    route == Route::Playlist("WL".into()),
                    false,
                    p,
                    |s, tx| s.navigate(Route::Playlist("WL".into()), tx),
                ))
                .child(nav_item(
                    "nav-ll",
                    "thumbs-up",
                    t("Liked videos"),
                    route == Route::Playlist("LL".into()),
                    false,
                    p,
                    |s, tx| s.navigate(Route::Playlist("LL".into()), tx),
                ));
        }

        if !s.cached_subs.is_empty() && !crate::incognito::active() {
            list = list
                .child(el().h(1.0).w_full().my(6.0).fill(p.border))
                .child(
                    el().px(10.0)
                        .py(4.0)
                        .child(text(t("Channels")).font(p.caption()).color(p.text2)),
                );
            for sub in s.cached_subs.iter().take(18) {
                let cid = sub.channel_id.clone();
                let active = route == Route::Channel(cid.clone());
                list = list.child(nav_item(
                    format!("nav-ch-{cid}"),
                    "circle-user",
                    &sub.name,
                    active,
                    false,
                    p,
                    move |s, tx| s.navigate(Route::Channel(cid.clone()), tx),
                ));
            }
        }
    }

    list
}

fn nav_item(
    key: impl Into<String>,
    ic: &str,
    label: &str,
    active: bool,
    rail: bool,
    p: Pal,
    on_press: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    let fg = if active { p.text } else { p.text2 };
    let bg = if active { p.surface2 } else { Color::TRANSPARENT };
    if rail {
        col()
            .key(key.into())
            .w_full()
            .py(10.0)
            .gap(4.0)
            .center()
            .radius(10.0)
            .fill(bg)
            .hover(p.surface)
            .cursor(Cursor::Pointer)
            .on_press(on_press)
            .child(icon(ic, 20.0, if active { p.accent } else { fg }))
            .child(text(label).font(p.font(10.0, 500.0)).color(fg).truncate())
    } else {
        row()
            .key(key.into())
            .w_full()
            .h(38.0)
            .px(12.0)
            .gap(12.0)
            .center_y()
            .radius(10.0)
            .fill(bg)
            .hover(p.surface)
            .cursor(Cursor::Pointer)
            .on_press(on_press)
            .child(icon(ic, 18.0, if active { p.accent } else { fg }))
            .child(text(label).font(p.body()).color(fg).truncate())
    }
}

fn search_suggestions_overlay(s: &AppState, vw: f32, p: Pal) -> El {
    let sw = (vw * 0.42).clamp(240.0, 560.0);
    let sx = ((vw - sw) / 2.0).max(16.0);
    let mut box_col = col()
        .key("search-sugg")
        .absolute(sx, TOP_BAR_H + 4.0)
        .w(sw)
        .padding(8.0)
        .gap(2.0)
        .radius(12.0)
        .fill(p.surface.alpha(0.96))
        .backdrop_blur(BackdropBlur::new(16.0))
        .border(1.0, p.border)
        .shadow(8.0, 24.0, Color::BLACK.alpha(0.35));
    for (i, item) in s.search_suggestions.iter().take(8).enumerate() {
        let q = item.clone();
        let selected = s.search_selected == Some(i);
        box_col = box_col.child(
            row()
                .key(format!("sugg-{i}"))
                .w_full()
                .h(34.0)
                .px(10.0)
                .gap(10.0)
                .center_y()
                .radius(8.0)
                .fill(if selected { p.hover } else { Color::TRANSPARENT })
                .hover(p.hover)
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut AppState, tx: &mut Tx| {
                    s.search_edit = rune::TextEdit::new(&q);
                    s.submit_search(q.clone(), tx);
                    tx.blur();
                })
                .child(icon("search", 15.0, p.text2))
                .child(text(item.as_str()).font(p.body()).color(p.text).truncate()),
        );
    }
    box_col
}

fn context_menu_overlay(s: &AppState, ctx: &ContextMenu, vw: f32, vh: f32, p: Pal) -> El {
    let mw = 240.0;
    let mut rows: Vec<El> = Vec::new();
    let on_history = s.tab().route() == Route::History;

    if ctx.for_player {
        let looped = s.player().loop_video;
        rows.push(ctx_row(
            "ctx-loop",
            if looped {
                t("Disable loop")
            } else {
                t("Loop video")
            },
            p,
            |s, _| {
                let next = !s.player().loop_video;
                s.player_mut().set_loop(next);
                s.context_menu = None;
            },
        ));
        rows.push(ctx_row(
            "ctx-prev-frame",
            t("Previous frame"),
            p,
            |s, _| {
                s.player_mut().frame_step(false);
                s.context_menu = None;
            },
        ));
        rows.push(ctx_row("ctx-next-frame", t("Next frame"), p, |s, _| {
            s.player_mut().frame_step(true);
            s.context_menu = None;
        }));
        rows.push(ctx_row("ctx-shot", t("Screenshot"), p, |s, _| {
            s.player_mut().screenshot();
            s.context_menu = None;
        }));
        rows.push(ctx_row(
            "ctx-stats",
            t("Stats for nerds"),
            p,
            |s, _| {
                s.player_mut().show_stats = !s.player().show_stats;
                s.context_menu = None;
            },
        ));
    }

    if let Some(video) = ctx.video.clone() {
        let v_tab = video.clone();
        let v_q = video.clone();
        let v_wl = video.clone();
        let v_save = video.clone();
        let v_dl = video.clone();
        let v_ext = video.clone();
        let v_yt = video.clone();
        let v_copy = video.clone();
        let v_title = video.clone();
        let v_block = video.clone();
        let v_rm_hist = video.clone();

        rows.push(ctx_row("ctx-tab", t("Open in new tab"), p, move |s, _| {
            s.open_tab(video_route(&v_tab), false);
            s.context_menu = None;
        }));
        rows.push(ctx_row("ctx-queue", t("Add to queue"), p, move |s, _| {
            s.player_mut().enqueue(v_q.clone());
            s.push_toast(t("Added to queue"));
            s.context_menu = None;
        }));
        rows.push(ctx_row(
            "ctx-wl",
            t("Save to Watch later"),
            p,
            move |s, _| {
                if crate::incognito::active() {
                    s.push_toast(t("Playlists are paused in Incognito"));
                } else {
                    if let Some(wl) = s.cached_playlists.iter().find(|pl| pl.name == "Watch Later") {
                        store::playlist_add(wl.id, &v_wl);
                    }
                    if auth::signed_in() {
                        let id = v_wl.id.clone();
                        std::thread::spawn(move || {
                            let _ = auth::add_to_playlist("WL", &id);
                        });
                    }
                    s.push_toast(t("Saved to Watch later"));
                }
                s.context_menu = None;
            },
        ));
        rows.push(ctx_row(
            "ctx-save",
            t("Save to playlist"),
            p,
            move |s, _| {
                s.open_save_to_playlist(v_save.clone());
                s.context_menu = None;
            },
        ));
        rows.push(ctx_row("ctx-dl", t("Download"), p, move |s, _| {
            super::cards::open_download_modal(s, v_dl.clone());
            s.context_menu = None;
        }));
        rows.push(ctx_row(
            "ctx-ext",
            t("Open in external player"),
            p,
            move |s, _| {
                downloads::open_external(&v_ext.id);
                s.context_menu = None;
            },
        ));
        rows.push(ctx_row(
            "ctx-yt",
            t("Open on YouTube"),
            p,
            move |s, _| {
                super::open_web(&format!("https://www.youtube.com/watch?v={}", v_yt.id));
                s.context_menu = None;
            },
        ));
        rows.push(ctx_row("ctx-copy", t("Copy link"), p, move |s, tx| {
            tx.copy(format!("https://www.youtube.com/watch?v={}", v_copy.id));
            s.push_toast(t("Link copied"));
            s.context_menu = None;
        }));
        rows.push(ctx_row(
            "ctx-copy-title",
            t("Copy title"),
            p,
            move |s, tx| {
                tx.copy(v_title.title.clone());
                s.push_toast(t("Title copied"));
                s.context_menu = None;
            },
        ));
        if let Some(cid) = v_block.channel_id.clone().filter(|c| !c.is_empty()) {
            let cname = v_block.channel_name.clone();
            rows.push(ctx_row(
                "ctx-block-ch",
                t("Don't recommend channel"),
                p,
                move |s, _| {
                    let cid_c = cid.clone();
                    let cname_c = cname.clone();
                    store::update_settings(|st| {
                        if !st.blocked_channels.iter().any(|(id, _)| id.eq_ignore_ascii_case(&cid_c)) {
                            let label = if cname_c.is_empty() { cid_c.clone() } else { cname_c.clone() };
                            st.blocked_channels.push((cid_c.clone(), label));
                        }
                    });
                    s.tab_mut().home.items = super::state::filter_items(std::mem::take(
                        &mut s.tab_mut().home.items,
                    ));
                    s.push_toast(t("Channel hidden"));
                    s.context_menu = None;
                },
            ));
        }
        if on_history {
            rows.push(ctx_row(
                "ctx-rm-hist",
                t("Remove from history"),
                p,
                move |s, _| {
                    store::history_remove(&v_rm_hist.id);
                    s.refresh_store_caches();
                    s.push_toast(t("Removed from history"));
                    s.context_menu = None;
                },
            ));
        }
    }

    let est_h = (rows.len() as f32 * 34.0 + 16.0).min((vh - 16.0).max(80.0));
    let mx = ctx.x.clamp(8.0, (vw - mw - 12.0).max(8.0));
    let my = ctx.y.clamp(8.0, (vh - est_h - 8.0).max(8.0));
    let mut items = col()
        .key("ctx-menu")
        .absolute(mx, my)
        .w(mw)
        .max_h((vh - 16.0).max(80.0))
        .padding(6.0)
        .gap(2.0)
        .radius(10.0)
        .fill(p.surface.alpha(0.96))
        .backdrop_blur(BackdropBlur::new(16.0))
        .border(1.0, p.border)
        .shadow(8.0, 24.0, Color::BLACK.alpha(0.45))
        .scroll(ScrollSpec::default())
        .on_press(|_: &mut AppState| {});
    for r in rows {
        items = items.child(r);
    }

    el().key("ctx-backdrop")
        .absolute(0.0, 0.0)
        .size(vw, vh)
        .on_press(|s: &mut AppState| s.context_menu = None)
        .child(items)
}

fn ctx_row(
    key: &str,
    label: &str,
    p: Pal,
    on_press: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    row()
        .key(key)
        .w_full()
        .h(32.0)
        .px(10.0)
        .center_y()
        .radius(6.0)
        .hover(p.hover)
        .cursor(Cursor::Pointer)
        .on_press(on_press)
        .child(text(label).font(p.small()).color(p.text))
}

fn modal_overlay(s: &AppState, modal: &Modal, p: Pal) -> El {
    match modal {
        Modal::Transcript(video, choices) => transcript_menu::modal_view(s, video, choices, p),
        Modal::Download(video) => {
            let mut body = col()
                .key("dl-fmt-list")
                .w_full()
                .max_h(420.0)
                .gap(6.0)
                .scroll(ScrollSpec::default());
            for (fmt, label, _) in downloads::FORMATS {
                let v = video.clone();
                let f = (*fmt).to_string();
                body = body.child(
                    row()
                        .key(format!("dl-fmt-{fmt}"))
                        .w_full()
                        .h(36.0)
                        .px(12.0)
                        .center_y()
                        .radius(8.0)
                        .fill(p.surface2)
                        .hover(p.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut AppState| {
                            downloads::start(v.clone(), Some(f.clone()));
                            s.close_modal();
                        })
                        .child(text(t(label)).font(p.body()).color(p.text)),
                );
            }
            for (fmt, label) in downloads::TRANSCRIPTS {
                let v = video.clone();
                let f = (*fmt).to_string();
                body = body.child(
                    row()
                        .key(format!("dl-tr-{fmt}"))
                        .w_full()
                        .h(36.0)
                        .px(12.0)
                        .center_y()
                        .radius(8.0)
                        .fill(p.surface2)
                        .hover(p.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut AppState| {
                            s.close_modal();
                            transcript_menu::open_for_video(s, v.clone(), Some(f.clone()));
                        })
                        .child(text(t(label)).font(p.body()).color(p.text)),
                );
            }
            dialog_shell("dl-dialog", t("Download"), body, p)
        }
        Modal::SaveToPlaylist(video) => {
            if crate::incognito::active() {
                let body = text(t("Playlists are paused in Incognito"))
                    .font(p.body())
                    .color(p.text2)
                    .wrap();
                return dialog_shell("save-pl-dialog", t("Save to playlist"), body, p);
            }
            let mut list = col()
                .key("save-pl-list")
                .w_full()
                .max_h(320.0)
                .gap(6.0)
                .scroll(ScrollSpec::default());
            for pl in &s.cached_playlists {
                let v = video.clone();
                let pid = pl.id;
                let has = s
                    .cached_playlist_items
                    .get(&pid)
                    .is_some_and(|set| set.contains(&video.id));
                list = list.child(
                    row()
                        .key(format!("sp-{pid}"))
                        .w_full()
                        .h(36.0)
                        .px(12.0)
                        .center_y()
                        .justify_between()
                        .radius(8.0)
                        .fill(p.surface2)
                        .hover(p.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut AppState| {
                            if store::playlist_contains(pid, &v.id) {
                                store::playlist_remove(pid, &v.id);
                                s.push_toast(t("Removed from playlist"));
                            } else {
                                store::playlist_add(pid, &v);
                                s.push_toast(t("Saved to playlist"));
                            }
                            s.refresh_store_caches();
                        })
                        .child(text(pl.name.as_str()).font(p.body()).color(p.text).truncate())
                        .child(icon(
                            if has { "square-check" } else { "square" },
                            18.0,
                            if has { p.accent } else { p.text2 },
                        )),
                );
            }
            if auth::signed_in() && !s.save_remote_playlists.is_empty() {
                list = list
                    .child(el().h(1.0).w_full().my(4.0).fill(p.border))
                    .child(text(t("YouTube playlists")).font(p.caption()).color(p.text2));
                for rpl in &s.save_remote_playlists {
                    let rpl_id = rpl.id.clone();
                    let vid = video.id.clone();
                    let has = s.save_remote_contains.get(&rpl_id).copied().unwrap_or(false);
                    list = list.child(
                        row()
                            .key(format!("spr-{rpl_id}"))
                            .w_full()
                            .h(36.0)
                            .px(12.0)
                            .center_y()
                            .justify_between()
                            .radius(8.0)
                            .fill(p.surface2)
                            .hover(p.hover)
                            .cursor(Cursor::Pointer)
                            .on_press(move |s: &mut AppState| {
                                let target = !s
                                    .save_remote_contains
                                    .get(&rpl_id)
                                    .copied()
                                    .unwrap_or(false);
                                s.save_remote_contains.insert(rpl_id.clone(), target);
                                let pid_bg = rpl_id.clone();
                                let vid_bg = vid.clone();
                                std::thread::spawn(move || {
                                    let Some(session) = auth::session_identity() else {
                                        return;
                                    };
                                    let res = auth::set_account_playlist_saved(
                                        &session, &pid_bg, &vid_bg, target,
                                    );
                                    dispatch(move |state, _| match res {
                                        Ok(()) => state.push_toast(if target {
                                            t("Saved to playlist")
                                        } else {
                                            t("Removed from playlist")
                                        }),
                                        Err(_) => {
                                            state.save_remote_contains.insert(pid_bg, !target);
                                            state.push_toast(t("Could not update playlist"));
                                        }
                                    });
                                });
                            })
                            .child(
                                text(rpl.title.as_str())
                                    .font(p.body())
                                    .color(p.text)
                                    .truncate(),
                            )
                            .child(icon(
                                if has { "square-check" } else { "square" },
                                18.0,
                                if has { p.accent } else { p.text2 },
                            )),
                    );
                }
            }
            let v_new1 = video.clone();
            let v_new2 = video.clone();
            let body = col().w_full().gap(8.0).child(list).child(
                row()
                    .w_full()
                    .gap(8.0)
                    .pt(4.0)
                    .child(
                        text_input(&s.new_playlist_edit, p.body())
                            .key("new-pl-input")
                            .label(t("New playlist name"))
                            .grow(1.0)
                            .single_line()
                            .placeholder(t("New playlist name"), p.text3)
                            .on_edit(|s: &mut AppState| &mut s.new_playlist_edit)
                            .on_submit(move |s: &mut AppState, _| {
                                let name = s.new_playlist_edit.text.trim().to_string();
                                if !name.is_empty() {
                                    let pid = store::playlist_create(&name);
                                    store::playlist_add(pid, &v_new1);
                                    s.new_playlist_edit = rune::TextEdit::new("");
                                    s.refresh_store_caches();
                                    s.push_toast(t("Saved to playlist"));
                                }
                            }),
                    )
                    .child(widgets::accent_btn(
                        "create-pl-btn",
                        t("Create"),
                        p,
                        move |s: &mut AppState, _| {
                            let name = s.new_playlist_edit.text.trim().to_string();
                            if !name.is_empty() {
                                let pid = store::playlist_create(&name);
                                store::playlist_add(pid, &v_new2);
                                s.new_playlist_edit = rune::TextEdit::new("");
                                s.refresh_store_caches();
                                s.push_toast(t("Saved to playlist"));
                            }
                        },
                    )),
            );
            dialog_shell("save-pl-dialog", t("Save to playlist"), body, p)
        }
        Modal::CreatePlaylist => {
            let body = col()
                .w_full()
                .gap(12.0)
                .child(
                    text_input(&s.new_playlist_edit, p.body())
                        .key("create-pl-field")
                        .label(t("Playlist name"))
                        .w_full()
                        .single_line()
                        .placeholder(t("Playlist name"), p.text3)
                        .on_edit(|s: &mut AppState| &mut s.new_playlist_edit)
                        .on_submit(|s: &mut AppState, _| {
                            let name = s.new_playlist_edit.text.trim().to_string();
                            if !name.is_empty() {
                                let _ = store::playlist_create(&name);
                                s.new_playlist_edit = rune::TextEdit::new("");
                                s.refresh_store_caches();
                                s.close_modal();
                            }
                        }),
                )
                .child(row().w_full().justify_end().child(widgets::accent_btn(
                    "create-pl-ok",
                    t("Create"),
                    p,
                    |s: &mut AppState, _| {
                        let name = s.new_playlist_edit.text.trim().to_string();
                        if !name.is_empty() {
                            let _ = store::playlist_create(&name);
                            s.new_playlist_edit = rune::TextEdit::new("");
                            s.refresh_store_caches();
                            s.close_modal();
                        }
                    },
                )));
            dialog_shell("create-pl-dialog", t("New playlist"), body, p)
        }
        Modal::Share { id, title, time } => {
            let base = format!("https://youtu.be/{id}");
            let with_t = format!("https://youtu.be/{id}?t={}", *time as u64);
            let b2 = base.clone();
            let wt2 = with_t.clone();
            let body = col()
                .w_full()
                .gap(10.0)
                .child(text(title.as_str()).font(p.body_bold()).color(p.text).wrap())
                .child(
                    row()
                        .gap(8.0)
                        .child(widgets::accent_btn(
                            "share-copy",
                            t("Copy link"),
                            p,
                            move |s: &mut AppState, tx: &mut Tx| {
                                tx.copy(b2.clone());
                                s.push_toast(t("Link copied"));
                                s.close_modal();
                            },
                        ))
                        .child(widgets::pill_btn(
                            "share-copy-t",
                            t("Copy at current time"),
                            None,
                            false,
                            p,
                            move |s: &mut AppState, tx: &mut Tx| {
                                tx.copy(wt2.clone());
                                s.push_toast(t("Link copied"));
                                s.close_modal();
                            },
                        )),
                );
            dialog_shell("share-dialog", t("Share"), body, p)
        }
        Modal::Update => {
            let body = match crate::updater::status() {
                crate::updater::Status::Available(rel) => col()
                    .w_full()
                    .gap(10.0)
                    .child(text(rel.name).font(p.title()).color(p.text))
                    .child(
                        col()
                            .key("upd-notes")
                            .w_full()
                            .max_h(320.0)
                            .scroll(ScrollSpec::default())
                            .child(text(rel.notes).font(p.small()).color(p.text2).wrap()),
                    )
                    .child(
                        row()
                            .gap(8.0)
                            .child(widgets::accent_btn(
                                "upd-open",
                                t("Open release page"),
                                p,
                                |s, _| {
                                    crate::updater::open_release();
                                    s.close_modal();
                                },
                            ))
                            .child(widgets::pill_btn(
                                "upd-skip",
                                t("Skip this version"),
                                None,
                                false,
                                p,
                                |s, _| {
                                    crate::updater::skip();
                                    s.close_modal();
                                },
                            )),
                    ),
                _ => col().child(
                    text(t("Stream Tube is up to date."))
                        .font(p.body())
                        .color(p.text2),
                ),
            };
            dialog_shell("update-dialog", t("Update available"), body, p)
        }
        Modal::AuthDevice(dc) => {
            let code = dc.user_code.clone();
            let url = dc.sign_in_url().to_string();
            let manual_url = auth::DeviceCode::manual_url().to_string();
            let body = col()
                .w_full()
                .gap(12.0)
                .child(
                    text(t("Enter this code in your browser to sign in to YouTube:"))
                        .font(p.body())
                        .color(p.text2)
                        .wrap(),
                )
                .child(
                    el().w_full()
                        .py(12.0)
                        .center()
                        .radius(10.0)
                        .fill(p.surface2)
                        .child(text(code.as_str()).font(p.font(24.0, 700.0)).color(p.accent)),
                )
                .child(text(manual_url).font(p.caption()).color(p.text2).truncate())
                .child(
                    row()
                        .gap(8.0)
                        .child(widgets::accent_btn(
                            "auth-open",
                            t("Open browser"),
                            p,
                            move |_, _| {
                                crate::ui::open_web(&url);
                            },
                        ))
                        .child(widgets::pill_btn(
                            "auth-copy",
                            t("Copy code"),
                            None,
                            false,
                            p,
                            move |s, tx| {
                                tx.copy(code.clone());
                                s.push_toast(t("Code copied"));
                            },
                        )),
                );
            dialog_shell("auth-dialog", t("Sign in with Google"), body, p)
        }
        Modal::ConfirmClearHistory => {
            let body = col()
                .w_full()
                .gap(12.0)
                .child(
                    text(t("Clear all local watch history?"))
                        .font(p.body())
                        .color(p.text2),
                )
                .child(row().gap(8.0).justify_end().child(widgets::accent_btn(
                    "clr-yes",
                    t("Clear history"),
                    p,
                    |s, _| {
                        store::history_clear();
                        s.refresh_store_caches();
                        s.push_toast(t("History cleared"));
                        s.close_modal();
                    },
                )));
            dialog_shell("clear-hist-dialog", t("Clear history"), body, p)
        }
        Modal::ConfirmDeletePlaylist { id, name } => {
            let pid = *id;
            let body = col()
                .w_full()
                .gap(12.0)
                .child(
                    text(crate::i18n::tf!("Delete playlist \"{0}\"?", name))
                        .font(p.body())
                        .color(p.text2)
                        .wrap(),
                )
                .child(
                    row()
                        .gap(8.0)
                        .justify_end()
                        .child(widgets::pill_btn(
                            "del-pl-no",
                            t("Cancel"),
                            None,
                            false,
                            p,
                            |s, _| s.close_modal(),
                        ))
                        .child(widgets::accent_btn(
                            "del-pl-yes",
                            t("Delete"),
                            p,
                            move |s, tx| {
                                store::playlist_delete(pid);
                                s.refresh_store_caches();
                                s.close_modal();
                                s.navigate(Route::Library, tx);
                            },
                        )),
                );
            dialog_shell("del-pl-dialog", t("Delete playlist"), body, p)
        }
        Modal::DownloadPrompt(prompt) => {
            let (title, msg, primary_label, items_primary, items_360, is_ytdlp) = match prompt {
                downloads::DownloadPrompt::NeedYtdlp { items } => (
                    t("Download yt-dlp?"),
                    crate::i18n::tf!(
                        "High-quality downloads need yt-dlp ({0} from GitHub). You can download yt-dlp once or download 360p directly.",
                        downloads::YTDLP_SIZE
                    ),
                    crate::i18n::tf!("Download yt-dlp ({0})", downloads::YTDLP_SIZE),
                    items.clone(),
                    items.iter().map(|(v, _)| v.clone()).collect::<Vec<_>>(),
                    true,
                ),
                downloads::DownloadPrompt::NeedFfmpeg { items } => (
                    t("Download FFmpeg?"),
                    crate::i18n::tf!(
                        "Merging video and audio needs FFmpeg ({0} from GitHub). You can download FFmpeg once or download 360p directly.",
                        downloads::FFMPEG_SIZE
                    ),
                    crate::i18n::tf!("Download FFmpeg ({0})", downloads::FFMPEG_SIZE),
                    items.clone(),
                    items.iter().map(|(v, _)| v.clone()).collect::<Vec<_>>(),
                    false,
                ),
            };
            let body = col()
                .w_full()
                .gap(12.0)
                .child(text(msg).font(p.body()).color(p.text2).wrap())
                .child(
                    row()
                        .gap(8.0)
                        .flex_wrap()
                        .child(widgets::accent_btn(
                            "dl-tool-yes",
                            &primary_label,
                            p,
                            move |s, _| {
                                s.close_modal();
                                if is_ytdlp {
                                    downloads::queue_many_for_ytdlp(items_primary.clone());
                                } else {
                                    downloads::queue_many_for_ffmpeg(items_primary.clone());
                                }
                            },
                        ))
                        .child(widgets::pill_btn(
                            "dl-tool-360",
                            t("Download 360p"),
                            None,
                            false,
                            p,
                            move |s, _| {
                                s.close_modal();
                                downloads::start_many_with_format(items_360.clone(), "single");
                            },
                        )),
                );
            dialog_shell("dl-tool-dialog", title, body, p)
        }
    }
}

fn dialog_shell(key: &str, title: &str, body: El, p: Pal) -> El {
    el().key(format!("{key}-backdrop"))
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .center()
        .fill(Color::BLACK.alpha(0.56))
        .on_press(|s: &mut AppState| s.close_modal())
        .child(
            col()
                .key(key)
                .w(440.0)
                .padding(20.0)
                .gap(14.0)
                .radius(14.0)
                .fill(p.surface)
                .border(1.0, p.border)
                .shadow(12.0, 36.0, Color::BLACK.alpha(0.5))
                .on_press(|_s: &mut AppState| {})
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .center_y()
                        .child(text(title).font(p.title()).color(p.text))
                        .child(widgets::icon_btn(
                            format!("{key}-x"),
                            "x",
                            t("Close"),
                            p,
                            |s: &mut AppState, _| s.close_modal(),
                        )),
                )
                .child(body),
        )
}

fn toasts_overlay(s: &AppState, vw: f32, vh: f32, bottom_inset: f32, p: Pal) -> El {
    let mut stack = col()
        .key("toasts")
        .absolute(
            20.0,
            (vh - bottom_inset - 64.0 - (s.toasts.len() as f32 * 44.0)).max(64.0),
        )
        .max_w((vw - 40.0).min(420.0))
        .gap(8.0);
    for toast in &s.toasts {
        stack = stack.child(
            el().key(format!("toast-{}", toast.id))
                .px(14.0)
                .py(10.0)
                .radius(10.0)
                .fill(Color::srgb(0x18181b).alpha(0.92))
                .backdrop_blur(BackdropBlur::new(14.0))
                .border(1.0, Color::WHITE.alpha(0.14))
                .motion(motion::SNAPPY)
                .child(
                    text(toast.text.as_str())
                        .font(p.small())
                        .color(Color::WHITE)
                        .wrap(),
                ),
        );
    }
    stack
}

#[cfg(test)]
mod shortcut_tests {
    use super::{Route, parse_link_time, route_from_link, shortcut_key};

    #[test]
    fn accepts_russian_shortcut_keys() {
        assert_eq!(shortcut_key("л"), "k");
        assert_eq!(shortcut_key("Ш"), "i");
        assert_eq!(shortcut_key("е"), "t");
        assert_eq!(shortcut_key("б"), ",");
        assert_eq!(shortcut_key("Ю"), ">");
        assert_eq!(shortcut_key("э"), "'");
        assert_eq!(shortcut_key("left"), "left");
        assert_eq!(shortcut_key("m"), "m");
    }

    #[test]
    fn links_keep_time_and_playlist() {
        let r = route_from_link(
            "streamtube://open?url=https%3A%2F%2Fwww.youtube.com%2Fwatch%3Fv%3DdQw4w9WgXcQ%26t%3D1m30s%26list%3DPL123",
        );
        assert!(
            matches!(r, Some(Route::Watch { ref id, playlist: Some(ref l), start: Some(s) }) if id == "dQw4w9WgXcQ" && l == "PL123" && s == 90.0),
            "{r:?}"
        );
        let r = route_from_link("https://youtu.be/dQw4w9WgXcQ?t=42");
        assert!(
            matches!(r, Some(Route::Watch { start: Some(s), playlist: None, .. }) if s == 42.0),
            "{r:?}"
        );
        assert_eq!(parse_link_time("1h2m3s"), Some(3723.0));
        assert_eq!(parse_link_time("abc"), None);
    }

    #[test]
    fn shell_and_pages_render_headlessly() {
        use super::{AppState, view};
        use rune::{Env, Runtime};

        let mut rt = Runtime::new(AppState::new(), view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.instances.len() > 10);

        rt.update(|s, tx| {
            s.open_tab(Route::Settings, true);
            s.navigate(Route::History, tx);
            s.navigate(Route::Downloads, tx);
            s.navigate(Route::Library, tx);
            s.navigate(Route::Settings, tx);
        });
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.tabs.len(), 2);
        assert_eq!(rt.state.tab().route(), Route::Settings);

        rt.update(|s, _| {
            s.close_tab(1);
        });
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.tabs.len(), 1);
    }

    #[test]
    fn command_shortcuts_and_escape_work_headlessly() {
        use super::{AppState, Modal, on_key, view};
        use rune::{Env, Key, KeyEvent, Mods, Runtime};

        let mut rt = Runtime::new(AppState::new(), view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);

        let cmd = |c: char| KeyEvent {
            key: Key::Command(c),
            mods: Mods {
                ctrl: true,
                cmd: true,
                ..Default::default()
            },
        };
        rt.update(|s, tx| {
            assert!(on_key(s, &cmd('t'), tx));
            assert!(on_key(s, &cmd('t'), tx));
            assert_eq!(s.tabs.len(), 3);
            assert_eq!(s.active_tab, 2);
            assert!(on_key(s, &cmd('1'), tx));
            assert_eq!(s.active_tab, 0);
            assert!(on_key(s, &cmd('9'), tx));
            assert_eq!(s.active_tab, 2);
            s.close_tab(0);
            assert_eq!(s.tabs.len(), 2);
            assert_eq!(s.active_tab, 1);
            s.modal = Some(Modal::CreatePlaylist);
            assert!(on_key(
                s,
                &KeyEvent {
                    key: Key::Escape,
                    mods: Mods::default()
                },
                tx
            ));
            assert!(s.modal.is_none());
        });
    }

    #[test]
    fn go_back_clears_overlays_and_fullscreen_renders_modal() {
        use super::{AppState, ContextMenu, Modal, view};
        use rune::{Env, Runtime};

        let mut rt = Runtime::new(AppState::new(), view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);

        rt.update(|s, tx| {
            s.navigate(Route::Settings, tx);
            s.music_now_playing = true;
            s.drawer_open = true;
            s.context_menu = Some(ContextMenu {
                x: 20.0,
                y: 20.0,
                video: None,
                for_player: true,
            });
            s.go_back(tx);
            assert!(!s.music_now_playing);
            assert!(!s.drawer_open);
            assert!(s.context_menu.is_none());

            s.fullscreen = true;
            s.modal = Some(Modal::Share {
                id: "dQw4w9WgXcQ".into(),
                title: "Test".into(),
                time: 12.0,
            });
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.find("share-dialog").is_some());
    }

    #[test]
    fn filter_items_drops_blocked_channels_but_keeps_visited_channel() {
        use crate::api::types::{ChannelItem, Item, VideoItem};
        use crate::store;
        use crate::ui::state::{filter_items, filter_items_for_channel};

        let cid = "UCblockedregressiontest123";
        store::update_settings(|st| {
            st.blocked_channels.push((cid.into(), "Blocked Test".into()));
        });
        let items = vec![
            Item::Channel(ChannelItem {
                id: cid.into(),
                name: "Blocked Test".into(),
                ..Default::default()
            }),
            Item::Video(VideoItem {
                id: "v1".into(),
                channel_id: Some(cid.into()),
                ..Default::default()
            }),
        ];
        assert!(filter_items(items.clone()).is_empty());
        assert_eq!(filter_items_for_channel(items, cid).len(), 2);
        store::update_settings(|st| {
            st.blocked_channels.retain(|(id, _)| id != cid);
        });
    }

    #[test]
    fn refresh_store_caches_tracks_playlist_and_history_mutations() {
        use crate::api::types::VideoItem;
        use crate::store;

        let _lock = store::HISTORY_TEST_LOCK.lock();
        let mut s = super::AppState::new();
        assert!(!s.refresh_store_caches());

        let pl_id = store::playlist_create("cache-refresh-test");
        assert!(s.refresh_store_caches());
        assert!(!s.refresh_store_caches());
        assert_eq!(
            s.cached_playlists.iter().find(|p| p.id == pl_id).map(|p| p.count),
            Some(0)
        );

        let vid = VideoItem {
            id: "cache-refresh-vid".into(),
            title: "Cache Refresh".into(),
            duration_secs: Some(120),
            ..Default::default()
        };
        store::playlist_add(pl_id, &vid);
        assert!(s.refresh_store_caches());
        assert!(
            s.cached_playlist_items
                .get(&pl_id)
                .is_some_and(|set| set.contains(&vid.id))
        );
        assert_eq!(
            s.cached_playlists.iter().find(|p| p.id == pl_id).map(|p| p.count),
            Some(1)
        );

        store::playlist_remove(pl_id, &vid.id);
        assert!(s.refresh_store_caches());
        assert!(
            s.cached_playlist_items
                .get(&pl_id)
                .is_some_and(|set| !set.contains(&vid.id))
        );
        assert_eq!(
            s.cached_playlists.iter().find(|p| p.id == pl_id).map(|p| p.count),
            Some(0)
        );

        store::history_add(&vid);
        assert!(s.refresh_store_caches());
        store::history_progress(&vid.id, 35.0, 120.0);
        assert!(s.refresh_store_caches());
        assert_eq!(s.cached_progress.get(&vid.id).copied(), Some((35.0, 120.0)));

        store::history_remove(&vid.id);
        store::playlist_delete(pl_id);
        assert!(s.refresh_store_caches());
    }

    struct WatchTestSettingsGuard {
        prev_miniplayer: bool,
        prev_independent: bool,
    }

    impl WatchTestSettingsGuard {
        fn new(miniplayer_on_leave: bool, independent_tab_playback: bool) -> Self {
            let snap = crate::store::settings_snapshot();
            let guard = Self {
                prev_miniplayer: snap.miniplayer_on_leave,
                prev_independent: snap.independent_tab_playback,
            };
            crate::store::update_settings(|st| {
                st.miniplayer_on_leave = miniplayer_on_leave;
                st.independent_tab_playback = independent_tab_playback;
            });
            guard
        }
    }

    impl Drop for WatchTestSettingsGuard {
        fn drop(&mut self) {
            crate::store::update_settings(|st| {
                st.miniplayer_on_leave = self.prev_miniplayer;
                st.independent_tab_playback = self.prev_independent;
            });
        }
    }

    #[test]
    fn shorts_revisit_restarts_stopped_player() {
        use super::{AppState, Route, view};
        use crate::api::types::VideoItem;
        use rune::{Env, Runtime};

        let mut rt = Runtime::new(AppState::new(), view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.update(|s, tx| {
            s.tab_mut().shorts.items = vec![VideoItem {
                id: "short-revisit-1".into(),
                title: "Short 1".into(),
                is_short: true,
                ..Default::default()
            }];
            s.tab_mut().shorts.index = 0;
            s.navigate(Route::Shorts(None), tx);
            assert_eq!(
                s.player().video.as_ref().map(|v| v.id.as_str()),
                Some("short-revisit-1")
            );
            s.navigate(Route::Settings, tx);
            assert!(s.player().video.is_none());
            s.go_back(tx);
            assert_eq!(
                s.player().video.as_ref().map(|v| v.id.as_str()),
                Some("short-revisit-1")
            );
        });
    }

    #[test]
    fn watch_revisit_and_shared_tab_switch_resync_player_and_guard_mismatched_view() {
        use super::{AppState, Modal, Route, view};
        use crate::api::types::{Chapter, ChannelItem, VideoItem, WatchInfo};
        use crate::ui::state::WatchData;
        use rune::{Env, Runtime};

        let _guard = WatchTestSettingsGuard::new(false, false);
        let mut rt = Runtime::new(AppState::new(), view, (1440.0, 900.0), Env::new(true, 1.0));

        rt.update(|s, tx| {
            s.tab_mut().watch = WatchData {
                video_id: "vidA".into(),
                info: Some(WatchInfo {
                    id: "vidA".into(),
                    title: "Video A".into(),
                    channel: ChannelItem {
                        id: "chA".into(),
                        name: "Channel A".into(),
                        ..Default::default()
                    },
                    chapters: vec![Chapter {
                        title: "Intro A".into(),
                        start: 0.0,
                        thumbnail: None,
                    }],
                    ..Default::default()
                }),
                ..Default::default()
            };
            s.navigate(
                Route::Watch {
                    id: "vidA".into(),
                    playlist: None,
                    start: None,
                },
                tx,
            );
            assert_eq!(
                s.player().video.as_ref().map(|v| v.id.as_str()),
                Some("vidA")
            );
            s.player_mut().paused = false;

            s.navigate(Route::Settings, tx);
            assert!(s.player().video.is_none());

            s.go_back(tx);
            assert_eq!(
                s.player().video.as_ref().map(|v| v.id.as_str()),
                Some("vidA")
            );
            assert_eq!(s.player().chapters.len(), 1);

            s.open_tab(Route::Home, true);
            s.tab_mut().watch = WatchData {
                video_id: "vidB".into(),
                info: Some(WatchInfo {
                    id: "vidB".into(),
                    title: "Video B".into(),
                    ..Default::default()
                }),
                ..Default::default()
            };
            s.navigate(
                Route::Watch {
                    id: "vidB".into(),
                    playlist: None,
                    start: None,
                },
                tx,
            );
            assert_eq!(
                s.shared_player.video.as_ref().map(|v| v.id.as_str()),
                Some("vidB")
            );

            s.switch_tab(0);
            assert_eq!(
                s.shared_player.video.as_ref().map(|v| v.id.as_str()),
                Some("vidA")
            );
            assert_eq!(s.shared_player.chapters.len(), 1);

            s.shared_player.video = Some(VideoItem {
                id: "vidB".into(),
                title: "Video B".into(),
                ..Default::default()
            });
            s.shared_player.time = 99.0;
            s.shared_player.chapters = vec![Chapter {
                title: "Chapter B".into(),
                start: 0.0,
                thumbnail: None,
            }];
        });

        rt.frame(1.0 / 60.0);
        assert!(rt.find("sp-chapters").is_none());
        assert!(rt.find("w-view-chapters").is_none());

        rt.click("w-save");
        rt.frame(1.0 / 60.0);
        assert!(matches!(
            &rt.state.modal,
            Some(Modal::SaveToPlaylist(v)) if v.id == "vidA"
        ));

        rt.update(|s, _| s.close_modal());
        rt.frame(1.0 / 60.0);

        rt.click("w-share");
        rt.frame(1.0 / 60.0);
        assert!(matches!(
            &rt.state.modal,
            Some(Modal::Share { id, time, .. }) if id == "vidA" && *time == 0.0
        ));
    }

    #[test]
    fn large_playlist_renders_and_starts_queue_on_click() {
        use super::{AppState, Route, view};
        use crate::api::types::VideoItem;
        use crate::ui::state::PlaylistData;
        use rune::{Env, Runtime};

        let mut rt = Runtime::new(AppState::new(), view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.update(|s, tx| {
            let videos: Vec<VideoItem> = (0..500)
                .map(|i| VideoItem {
                    id: format!("v{i}"),
                    title: format!("Video {i}"),
                    channel_name: "Channel".into(),
                    duration_secs: Some(60),
                    ..Default::default()
                })
                .collect();
            s.tab_mut().playlist = PlaylistData {
                key: "yt:PL500".into(),
                title: "Big Playlist".into(),
                videos,
                ..Default::default()
            };
            s.navigate(Route::Playlist("PL500".into()), tx);
        });
        rt.frame(1.0 / 60.0);

        assert!(rt.find("pl-play-all").is_some());
        assert!(rt.find("pl-row-0-v0").is_some());
        assert!(rt.find("pl-row-499-v499").is_some());

        rt.click("pl-v-0-v0");
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.player().queue.len(), 500);
        assert_eq!(rt.state.player().queue_pos, Some(0));
        assert!(matches!(
            rt.state.tab().route(),
            Route::Watch { ref id, playlist: Some(ref pl), .. } if id == "v0" && pl == "PL500"
        ));
    }

    struct PipTestSettingsGuard {
        prev_pip_always_on_top: bool,
        prev_miniplayer_on_leave: bool,
        prev_independent: bool,
    }

    impl PipTestSettingsGuard {
        fn new(pip_always_on_top: bool, miniplayer_on_leave: bool, independent: bool) -> Self {
            let snap = crate::store::settings_snapshot();
            let guard = Self {
                prev_pip_always_on_top: snap.pip_always_on_top,
                prev_miniplayer_on_leave: snap.miniplayer_on_leave,
                prev_independent: snap.independent_tab_playback,
            };
            crate::store::update_settings(|st| {
                st.pip_always_on_top = pip_always_on_top;
                st.miniplayer_on_leave = miniplayer_on_leave;
                st.independent_tab_playback = independent;
            });
            guard
        }
    }

    impl Drop for PipTestSettingsGuard {
        fn drop(&mut self) {
            crate::store::update_settings(|st| {
                st.pip_always_on_top = self.prev_pip_always_on_top;
                st.miniplayer_on_leave = self.prev_miniplayer_on_leave;
                st.independent_tab_playback = self.prev_independent;
            });
        }
    }

    #[test]
    fn miniplayer_toggle_preserves_playback_and_avoids_previous_watch() {
        use super::{AppState, Route, pip, view};
        use crate::api::types::VideoItem;
        use crate::ui::state::WatchData;
        use rune::{Env, Runtime};

        let _lock = crate::store::HISTORY_TEST_LOCK.lock();
        let _guard = PipTestSettingsGuard::new(false, false, false);
        let mut rt = Runtime::new(AppState::new(), view, (1440.0, 900.0), Env::new(true, 1.0));

        rt.update(|s, tx| {
            s.tab_mut().watch = WatchData {
                video_id: "vid1".into(),
                ..Default::default()
            };
            s.navigate(
                Route::Watch {
                    id: "vid1".into(),
                    playlist: None,
                    start: None,
                },
                tx,
            );
            s.tab_mut().watch = WatchData {
                video_id: "vid2".into(),
                ..Default::default()
            };
            s.navigate(
                Route::Watch {
                    id: "vid2".into(),
                    playlist: None,
                    start: None,
                },
                tx,
            );
            s.player_mut().video = Some(VideoItem {
                id: "vid2".into(),
                title: "Video 2".into(),
                ..Default::default()
            });
            s.player_mut().paused = false;

            pip::toggle(s, tx);
            assert!(s.miniplayer_open);
            assert_eq!(s.tab().route(), Route::Home);
            assert_eq!(
                s.player().video.as_ref().map(|v| v.id.as_str()),
                Some("vid2")
            );
        });
    }

    #[test]
    fn pip_owner_tracks_independent_tab_and_skips_main_render_resize() {
        use super::{AppState, Route, view};
        use crate::api::types::VideoItem;
        use crate::player::view::player_view;
        use crate::ui::{Pal, music, pages};
        use rune::{Env, Runtime};

        let _lock = crate::store::HISTORY_TEST_LOCK.lock();
        let _guard = PipTestSettingsGuard::new(true, false, true);
        let mut rt = Runtime::new(AppState::new(), view, (1440.0, 900.0), Env::new(true, 1.0));

        rt.update(|s, _| {
            let pid0 = s.player().id;
            s.player_mut().video = Some(VideoItem {
                id: "pip-vid".into(),
                title: "PiP Video".into(),
                ..Default::default()
            });
            s.player_mut().update_render_size(480.0, 270.0, 1.0);
            let pip_size = s.player().render_frame_size();
            s.pip_open = true;
            s.pip_player_id = Some(pid0);

            let pal = Pal::from_settings(true);
            let _ = player_view(s, 1280.0, 720.0, pal, false);
            let _ = music::now_playing_view(s, 1280.0, 720.0, pal);
            s.tab_mut().shorts.items = vec![VideoItem {
                id: "pip-vid".into(),
                is_short: true,
                ..Default::default()
            }];
            let _ = pages::shorts::view(s, 1280.0, 720.0, pal);
            assert_eq!(s.player().render_frame_size(), pip_size);

            s.open_tab(Route::Home, true);
            assert_ne!(s.player().id, pid0);
            assert_eq!(s.pip_player().id, pid0);
            assert_eq!(
                s.pip_player().video.as_ref().map(|v| v.id.as_str()),
                Some("pip-vid")
            );
        });
    }

    #[test]
    fn download_prompt_modal_renders_for_batched_videos() {
        use super::{AppState, Modal, view};
        use crate::api::types::VideoItem;
        use crate::downloads::DownloadPrompt;
        use rune::{Env, Runtime};

        let mut rt = Runtime::new(AppState::new(), view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.update(|s, _| {
            s.modal = Some(Modal::DownloadPrompt(DownloadPrompt::NeedYtdlp {
                items: vec![
                    (
                        VideoItem {
                            id: "dl1".into(),
                            title: "One".into(),
                            ..Default::default()
                        },
                        "1080".into(),
                    ),
                    (
                        VideoItem {
                            id: "dl2".into(),
                            title: "Two".into(),
                            ..Default::default()
                        },
                        "720".into(),
                    ),
                ],
            }));
        });
        rt.frame(0.0);
        assert!(rt.find("dl-tool-dialog").is_some());
        assert!(rt.find("dl-tool-yes").is_some());
        assert!(rt.find("dl-tool-360").is_some());
    }

    struct TrayTestGuard {
        prev_minimize_to_tray: bool,
    }

    impl TrayTestGuard {
        fn new(minimize_to_tray: bool) -> Self {
            let prev_minimize_to_tray = crate::store::settings_snapshot().minimize_to_tray;
            crate::store::update_settings(|st| {
                st.minimize_to_tray = minimize_to_tray;
            });
            Self { prev_minimize_to_tray }
        }
    }

    impl Drop for TrayTestGuard {
        fn drop(&mut self) {
            crate::store::update_settings(|st| {
                st.minimize_to_tray = self.prev_minimize_to_tray;
            });
            crate::tray::remove();
        }
    }

    #[test]
    fn close_request_closes_when_no_tray_host_and_host_lost_clears_hidden() {
        use super::{AppState, CloseResponse, on_close_request, poll, view};
        use crate::events::{AppEvent, emit};
        use crate::tray::TrayCommand;
        use rune::{Env, Runtime};

        let _lock = crate::store::HISTORY_TEST_LOCK.lock();
        let _guard = TrayTestGuard::new(true);
        let mut rt = Runtime::new(AppState::new(), view, (1440.0, 900.0), Env::new(true, 1.0));

        rt.update(|s, tx| {
            let resp = on_close_request(s, tx);
            if !crate::tray::is_host_shown() {
                assert!(matches!(resp, CloseResponse::Close));
                assert!(!s.hidden_to_tray);
                assert!(s.flushed_on_exit);
            }
            s.hidden_to_tray = true;
            emit(AppEvent::Tray(TrayCommand::HostLost));
            let _ = poll(s, 0.0, tx);
            assert!(!s.hidden_to_tray);
        });
    }

    #[test]
    fn search_suggestions_keyboard_nav_and_typing_shortcuts_work_headlessly() {
        use super::{AppState, Route, on_key, on_key_capture, view};
        use crate::api::types::VideoItem;
        use rune::{Env, Key, KeyEvent, MediaKey, Mods, Runtime};

        let mut rt = Runtime::new(AppState::new(), view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.on_key = Some(on_key);
        rt.set_media_keys(true);
        rt.frame(0.0);

        rt.update(|s, tx| {
            s.player_mut().video = Some(VideoItem {
                id: "media-vid".into(),
                ..Default::default()
            });
            s.player_mut().paused = true;
            tx.focus("search-input", true);
        });
        rt.frame(0.0);
        rt.update(|s, _| {
            s.search_suggestions = vec!["rust gui".into(), "rune ui".into()];
            s.search_focused = true;
        });
        rt.frame(0.0);

        rt.key(KeyEvent::from(Key::Down));
        rt.frame(0.0);
        assert_eq!(rt.state.search_selected, Some(0));

        rt.key(KeyEvent::from(Key::Down));
        rt.frame(0.0);
        assert_eq!(rt.state.search_selected, Some(1));

        rt.key(KeyEvent::from(Key::Up));
        rt.frame(0.0);
        assert_eq!(rt.state.search_selected, Some(0));

        rt.key(KeyEvent {
            key: Key::Command('t'),
            mods: Mods {
                ctrl: true,
                cmd: true,
                ..Default::default()
            },
        });
        rt.frame(0.0);
        assert_eq!(rt.state.tabs.len(), 2);

        rt.key(KeyEvent::from(Key::Media(MediaKey::PlayPause)));
        rt.frame(0.0);
        assert!(!rt.state.player().paused);

        rt.update(|s, tx| {
            s.switch_tab(0);
            s.search_suggestions = vec!["rust gui".into(), "rune ui".into()];
            s.search_focused = true;
            s.search_selected = Some(1);
            tx.focus("search-input", true);
        });
        rt.frame(0.0);

        rt.key(KeyEvent::from(Key::Enter));
        rt.frame(0.0);
        assert_eq!(rt.state.tab().route(), Route::Search("rune ui".into()));
        assert!(!rt.state.search_focused);

        rt.update(|s, tx| {
            s.modal = Some(super::Modal::CreatePlaylist);
            s.search_focused = true;
            assert!(!on_key_capture(s, &KeyEvent::from(Key::Escape), tx));
        });
    }

    #[test]
    fn modals_and_non_video_routes_block_stray_shortcuts() {
        use super::{AppState, Modal, on_key, view};
        use crate::api::types::VideoItem;
        use rune::{Env, Key, KeyEvent, Mods, Runtime};

        let mut rt = Runtime::new(AppState::new(), view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.update(|s, tx| {
            s.player_mut().video = Some(VideoItem {
                id: "bg-vid".into(),
                ..Default::default()
            });
            s.player_mut().paused = true;

            assert!(!on_key(
                s,
                &KeyEvent {
                    key: Key::Text("f".into()),
                    mods: Mods::default(),
                },
                tx
            ));
            assert!(!s.fullscreen);

            assert!(!on_key(
                s,
                &KeyEvent {
                    key: Key::Text("'".into()),
                    mods: Mods::default(),
                },
                tx
            ));
            assert!(!s.windowed_fullscreen);

            assert!(!on_key(
                s,
                &KeyEvent {
                    key: Key::Text("k".into()),
                    mods: Mods {
                        cmd: true,
                        ..Default::default()
                    },
                },
                tx
            ));
            assert!(s.player().paused);

            s.navigate(
                Route::Watch {
                    id: "bg-vid".into(),
                    playlist: None,
                    start: None,
                },
                tx,
            );
            s.modal = Some(Modal::CreatePlaylist);

            assert!(!on_key(
                s,
                &KeyEvent {
                    key: Key::Text("k".into()),
                    mods: Mods::default(),
                },
                tx
            ));
            assert!(s.player().paused);

            assert!(!on_key(
                s,
                &KeyEvent {
                    key: Key::Command('t'),
                    mods: Mods {
                        ctrl: true,
                        cmd: true,
                        ..Default::default()
                    },
                },
                tx
            ));
            assert_eq!(s.tabs.len(), 1);

            assert!(on_key(s, &KeyEvent::from(Key::Escape), tx));
            assert!(s.modal.is_none());
        });
    }
}
