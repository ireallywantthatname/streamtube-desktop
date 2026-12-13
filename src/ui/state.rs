use super::Route;
use super::history::NavHistory;
use crate::api::auth::{self, DeviceCode};
use crate::api::innertube::{self, SearchFilter};
use crate::api::services::Votes;
use crate::api::types::*;
use crate::events::dispatch;
use crate::i18n::t;
use crate::player::controller::{KeyboardFeedback, Player};
use crate::player::preview::Preview;
use crate::store;
use rune::{AppHandle, TextEdit, Tx, Waker, WindowHandle};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

static NEXT_TAB_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_TOAST_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsSection {
    General,
    Appearance,
    Player,
    SponsorBlock,
    Filters,
    Account,
    Downloads,
    Network,
    About,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayerMenu {
    Main,
    Quality,
    Speed,
    Audio,
    Captions,
    Aspect,
    Eq,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchSidePanel {
    UpNext,
    Chapters,
    LiveChat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommentSort {
    Top,
    Timed,
    Newest,
}

#[derive(Clone)]
pub struct ToastItem {
    pub id: u64,
    pub text: String,
    pub expires: Instant,
}

#[derive(Clone)]
pub enum Modal {
    SaveToPlaylist(VideoItem),
    Download(VideoItem),
    Transcript(VideoItem, Vec<CaptionTrack>),
    CreatePlaylist,
    Share { id: String, title: String, time: f64 },
    Update,
    AuthDevice(DeviceCode),
    ConfirmClearHistory,
    DownloadPrompt(crate::downloads::DownloadPrompt),
}

#[derive(Clone)]
pub struct ContextMenu {
    pub x: f32,
    pub y: f32,
    pub video: Option<VideoItem>,
    pub for_player: bool,
}

#[derive(Default)]
pub struct HomeData {
    pub chip: usize,
    pub items: Vec<Item>,
    pub continuation: Option<String>,
    pub loading: bool,
    pub error: Option<String>,
    pub loaded: bool,
    pub serial: u64,
}

pub struct WatchData {
    pub video_id: String,
    pub info: Option<WatchInfo>,
    pub votes: Option<Votes>,
    pub loading: bool,
    pub error: Option<String>,
    pub desc_expanded: bool,
    pub side_panel: WatchSidePanel,
    pub comment_sort: CommentSort,
    pub comments: Vec<Comment>,
    pub comments_token: Option<String>,
    pub comments_loading: bool,
    pub comments_count: Option<String>,
    pub replies: HashMap<String, Vec<Comment>>,
    pub replies_open: HashSet<String>,
    pub comment_draft: TextEdit,
    pub chat_messages: Vec<ChatMessage>,
    pub chat_token: Option<String>,
    pub chat_all: bool,
    pub chat_draft: TextEdit,
    pub chat_next_poll: Option<Instant>,
    pub liked: i32,
    pub subscribed: bool,
    pub serial: u64,
}

impl Default for WatchData {
    fn default() -> Self {
        Self {
            video_id: String::new(),
            info: None,
            votes: None,
            loading: false,
            error: None,
            desc_expanded: false,
            side_panel: WatchSidePanel::UpNext,
            comment_sort: CommentSort::Top,
            comments: Vec::new(),
            comments_token: None,
            comments_loading: false,
            comments_count: None,
            replies: HashMap::new(),
            replies_open: HashSet::new(),
            comment_draft: TextEdit::new(""),
            chat_messages: Vec::new(),
            chat_token: None,
            chat_all: false,
            chat_draft: TextEdit::new(""),
            chat_next_poll: None,
            liked: 0,
            subscribed: false,
            serial: 0,
        }
    }
}

#[derive(Default)]
pub struct ShortsData {
    pub items: Vec<VideoItem>,
    pub index: usize,
    pub token: Option<String>,
    pub loading: bool,
    pub error: Option<String>,
    pub comments_open: bool,
    pub comments: Vec<Comment>,
    pub serial: u64,
}

#[derive(Default)]
pub struct SearchData {
    pub query: String,
    pub filter: SearchFilter,
    pub show_filters: bool,
    pub items: Vec<Item>,
    pub continuation: Option<String>,
    pub loading: bool,
    pub error: Option<String>,
    pub serial: u64,
}

#[derive(Default)]
pub struct SubscriptionsData {
    pub videos: Vec<VideoItem>,
    pub selected_channel: Option<String>,
    pub refreshing: bool,
    pub progress: (usize, usize),
    pub loaded: bool,
    pub serial: u64,
}

#[derive(Default)]
pub struct ChannelData {
    pub id: String,
    pub page: Option<ChannelPage>,
    pub active_tab: usize,
    pub loading: bool,
    pub error: Option<String>,
    pub desc_expanded: bool,
    pub serial: u64,
}

#[derive(Default)]
pub struct PlaylistData {
    pub key: String,
    pub title: String,
    pub description: Option<String>,
    pub author: Option<String>,
    pub videos: Vec<VideoItem>,
    pub continuation: Option<String>,
    pub local_id: Option<i64>,
    pub loading: bool,
    pub error: Option<String>,
    pub serial: u64,
}

pub struct LibraryData {
    pub filter: TextEdit,
    pub remote_playlists: Vec<PlaylistItem>,
    pub remote_loaded: bool,
}

impl Default for LibraryData {
    fn default() -> Self {
        Self {
            filter: TextEdit::new(""),
            remote_playlists: Vec::new(),
            remote_loaded: false,
        }
    }
}

pub struct TabState {
    pub id: u64,
    pub history: NavHistory,
    pub title: String,
    pub player: Option<Player>,
    pub home: HomeData,
    pub watch: WatchData,
    pub shorts: ShortsData,
    pub search: SearchData,
    pub subs: SubscriptionsData,
    pub channel: ChannelData,
    pub playlist: PlaylistData,
    pub library: LibraryData,
}

impl TabState {
    pub fn new(initial: Route, own_player: bool) -> Self {
        let title = initial.title();
        Self {
            id: NEXT_TAB_ID.fetch_add(1, Ordering::Relaxed),
            history: NavHistory::new(initial),
            title,
            player: own_player.then(Player::new),
            home: HomeData::default(),
            watch: WatchData::default(),
            shorts: ShortsData::default(),
            search: SearchData::default(),
            subs: SubscriptionsData::default(),
            channel: ChannelData::default(),
            playlist: PlaylistData::default(),
            library: LibraryData::default(),
        }
    }

    pub fn route(&self) -> Route {
        self.history.current()
    }
}

pub struct AppState {
    pub tabs: Vec<TabState>,
    pub active_tab: usize,
    pub shared_player: Player,
    pub preview: Preview,
    pub sidebar_open: bool,
    pub drawer_open: bool,
    pub fullscreen: bool,
    pub windowed_fullscreen: bool,
    pub theater: bool,
    pub music_mode: bool,
    pub music_now_playing: bool,
    pub miniplayer_open: bool,
    pub pip_open: bool,
    pub search_edit: TextEdit,
    pub search_focused: bool,
    pub search_suggestions: Vec<String>,
    pub search_seq: u64,
    pub settings_section: SettingsSection,
    pub new_playlist_edit: TextEdit,
    pub block_channel_edit: TextEdit,
    pub block_keyword_edit: TextEdit,
    pub proxy_edit: TextEdit,
    pub ytdlp_edit: TextEdit,
    pub external_player_edit: TextEdit,
    pub sb_server_edit: TextEdit,
    pub sb_id_edit: TextEdit,
    pub download_dir_edit: TextEdit,
    pub download_name_edit: TextEdit,
    pub modal: Option<Modal>,
    pub context_menu: Option<ContextMenu>,
    pub player_menu: Option<PlayerMenu>,
    pub toasts: Vec<ToastItem>,
    pub controls_until: Instant,
    pub player_hovered: bool,
    pub space_down_at: Option<Instant>,
    pub waker: Option<Waker>,
    pub app_handle: Option<AppHandle<AppState>>,
    pub pip_handle: Option<WindowHandle>,
    pub viewport: (f32, f32),
    pub scale_factor: f32,
    pub flushed_on_exit: bool,
    pub browser_signin_busy: bool,
    pub browser_signin_cancel: Arc<AtomicBool>,
    pub browser_signin_ready: Arc<AtomicBool>,
    pub browser_signin_confirm: Arc<AtomicBool>,
    pub auth_polling: bool,
    pub last_mpris_push: Instant,
    pub last_window_title: String,
    pub last_keep_awake: bool,
}

impl AppState {
    pub fn new() -> Self {
        let s = store::settings_snapshot();
        let start = match s.start_page.as_str() {
            "subscriptions" => Route::Subscriptions,
            "history" => Route::History,
            "library" => Route::Library,
            "shorts" => Route::Shorts(None),
            _ => Route::Home,
        };
        let mut initial_route = start;
        if let Some(arg) = std::env::args().nth(1) {
            if !arg.starts_with('-') {
                if let Some(r) = super::app::route_from_link(&arg) {
                    initial_route = r;
                }
            }
        }
        let independent = s.independent_tab_playback;
        let first_tab = TabState::new(initial_route, independent);
        Self {
            tabs: vec![first_tab],
            active_tab: 0,
            shared_player: Player::new(),
            preview: Preview::new(),
            sidebar_open: store::kv_get("sidebar_open").map(|v| v != "0").unwrap_or(true),
            drawer_open: false,
            fullscreen: false,
            windowed_fullscreen: false,
            theater: s.theater_mode,
            music_mode: false,
            music_now_playing: false,
            miniplayer_open: false,
            pip_open: false,
            search_edit: TextEdit::new(""),
            search_focused: false,
            search_suggestions: Vec::new(),
            search_seq: 0,
            settings_section: SettingsSection::General,
            new_playlist_edit: TextEdit::new(""),
            block_channel_edit: TextEdit::new(""),
            block_keyword_edit: TextEdit::new(""),
            proxy_edit: TextEdit::new(&s.proxy),
            ytdlp_edit: TextEdit::new(&s.ytdlp_path),
            external_player_edit: TextEdit::new(&s.external_player),
            sb_server_edit: TextEdit::new(&s.sponsorblock_server),
            sb_id_edit: TextEdit::new(&s.sb_user_id),
            download_dir_edit: TextEdit::new(&s.download_dir),
            download_name_edit: TextEdit::new(&s.download_name),
            modal: None,
            context_menu: None,
            player_menu: None,
            toasts: Vec::new(),
            controls_until: Instant::now() + Duration::from_secs(4),
            player_hovered: false,
            space_down_at: None,
            waker: None,
            app_handle: None,
            pip_handle: None,
            viewport: (1440.0, 900.0),
            scale_factor: 1.0,
            flushed_on_exit: false,
            browser_signin_busy: false,
            browser_signin_cancel: Arc::new(AtomicBool::new(false)),
            browser_signin_ready: Arc::new(AtomicBool::new(false)),
            browser_signin_confirm: Arc::new(AtomicBool::new(false)),
            auth_polling: false,
            last_mpris_push: Instant::now() - Duration::from_secs(10),
            last_window_title: String::new(),
            last_keep_awake: false,
        }
    }

    pub fn tab(&self) -> &TabState {
        &self.tabs[self.active_tab.min(self.tabs.len().saturating_sub(1))]
    }

    pub fn tab_mut(&mut self) -> &mut TabState {
        let idx = self.active_tab.min(self.tabs.len().saturating_sub(1));
        &mut self.tabs[idx]
    }

    pub fn tab_by_id_mut(&mut self, id: u64) -> Option<&mut TabState> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    pub fn player(&self) -> &Player {
        self.tab().player.as_ref().unwrap_or(&self.shared_player)
    }

    pub fn player_mut(&mut self) -> &mut Player {
        let idx = self.active_tab.min(self.tabs.len().saturating_sub(1));
        if self.tabs[idx].player.is_some() {
            self.tabs[idx].player.as_mut().unwrap()
        } else {
            &mut self.shared_player
        }
    }

    pub fn player_by_id_mut(&mut self, pid: u64) -> Option<&mut Player> {
        if self.shared_player.id == pid {
            return Some(&mut self.shared_player);
        }
        self.tabs
            .iter_mut()
            .filter_map(|t| t.player.as_mut())
            .find(|p| p.id == pid)
    }

    pub fn all_players_mut(&mut self) -> Vec<&mut Player> {
        let mut out = vec![&mut self.shared_player];
        for t in &mut self.tabs {
            if let Some(p) = &mut t.player {
                out.push(p);
            }
        }
        out
    }

    pub fn any_playing_video(&self) -> bool {
        if self.shared_player.is_actively_playing_video() {
            return true;
        }
        self.tabs
            .iter()
            .filter_map(|t| t.player.as_ref())
            .any(Player::is_actively_playing_video)
    }

    pub fn attach_waker(&mut self, waker: Waker) {
        self.waker = Some(waker.clone());
        self.shared_player.set_waker(waker.clone());
        self.preview.set_waker(waker.clone());
        for t in &self.tabs {
            if let Some(p) = &t.player {
                p.set_waker(waker.clone());
            }
        }
    }

    pub fn push_toast(&mut self, text: impl Into<String>) {
        let id = NEXT_TOAST_ID.fetch_add(1, Ordering::Relaxed);
        self.toasts.push(ToastItem {
            id,
            text: text.into(),
            expires: Instant::now() + Duration::from_secs(4),
        });
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
    }

    pub fn bump_controls(&mut self) {
        self.controls_until = Instant::now() + Duration::from_secs(3);
    }

    pub fn controls_visible(&self) -> bool {
        let p = self.player();
        p.paused || p.loading || p.error.is_some() || self.player_menu.is_some() || Instant::now() < self.controls_until
    }

    pub fn open_update_modal(&mut self, manual: bool) {
        if manual || self.modal.is_none() {
            self.modal = Some(Modal::Update);
        }
    }

    pub fn show_main_window(&self, token: Option<String>) {
        if let Some(h) = &self.app_handle {
            match token {
                Some(tok) if !tok.is_empty() => h.activate(tok),
                _ => h.open(),
            }
        }
    }

    pub fn hide_main_window(&self) {
        if let Some(h) = &self.app_handle {
            h.hide();
        }
    }

    pub fn ensure_current_route_loaded(&mut self) {
        let route = self.tab().route();
        let tab_id = self.tab().id;
        match route {
            Route::Home => {
                if !self.tab().home.loaded && !self.tab().home.loading {
                    self.load_home(tab_id, self.tab().home.chip);
                }
            }
            Route::Explore(idx) => {
                if !self.tab().home.loaded && !self.tab().home.loading {
                    self.load_explore(tab_id, idx);
                }
            }
            Route::Shorts(seed) => {
                if self.tab().shorts.items.is_empty() && !self.tab().shorts.loading {
                    self.load_shorts(tab_id, seed);
                }
            }
            Route::Subscriptions | Route::Channels => {
                if !self.tab().subs.loaded && !self.tab().subs.refreshing {
                    self.load_subscriptions(tab_id, false);
                }
            }
            Route::Search(q) => {
                if self.tab().search.query != q && !self.tab().search.loading {
                    self.load_search(tab_id, q);
                }
            }
            Route::Channel(id) => {
                if self.tab().channel.id != id && !self.tab().channel.loading {
                    self.load_channel(tab_id, id, None);
                }
            }
            Route::Playlist(id) => {
                let key = format!("yt:{id}");
                if self.tab().playlist.key != key && !self.tab().playlist.loading {
                    self.load_remote_playlist(tab_id, id);
                }
            }
            Route::LocalPlaylist(lid) => {
                self.load_local_playlist(tab_id, lid);
            }
            Route::Library => {
                if !self.tab().library.remote_loaded && auth::signed_in() {
                    self.load_library_remote(tab_id);
                }
            }
            Route::Watch { id, playlist, start } => {
                if self.tab().watch.video_id != id {
                    self.load_watch(tab_id, id, playlist, start);
                }
            }
            Route::History | Route::Settings | Route::Downloads => {}
        }
    }

    pub fn navigate(&mut self, route: Route, tx: &mut Tx) {
        let prev = self.tab().route();
        if prev == route {
            return;
        }
        self.preview.stop();
        self.drawer_open = false;
        self.context_menu = None;
        self.player_menu = None;
        self.search_focused = false;

        if matches!(prev, Route::Watch { .. }) && !matches!(route, Route::Watch { .. } | Route::Shorts(_)) {
            let s = store::settings_snapshot();
            if self.player().video.is_some() && !self.player().paused && !self.music_mode && !self.pip_open {
                if s.miniplayer_on_leave {
                    self.miniplayer_open = true;
                } else {
                    self.player_mut().stop();
                }
            }
        }
        if matches!(route, Route::Watch { .. }) {
            self.miniplayer_open = false;
            self.music_now_playing = false;
        }
        let title = route.title();
        {
            let tab = self.tab_mut();
            tab.history.push(route.clone());
            tab.title = title;
            if matches!(route, Route::Home | Route::Explore(_)) {
                tab.home.loaded = false;
            }
        }
        super::image_cache::clear_old();
        self.ensure_current_route_loaded();
        let _ = tx;
    }

    pub fn go_back(&mut self, tx: &mut Tx) {
        if let Some(route) = self.tab_mut().history.back() {
            self.tab_mut().title = route.title();
            self.ensure_current_route_loaded();
            let _ = tx;
        }
    }

    pub fn go_forward(&mut self, tx: &mut Tx) {
        if let Some(route) = self.tab_mut().history.forward() {
            self.tab_mut().title = route.title();
            self.ensure_current_route_loaded();
            let _ = tx;
        }
    }

    pub fn open_tab(&mut self, route: Route, switch: bool) {
        let independent = store::settings_snapshot().independent_tab_playback && self.tabs.len() < 3;
        let tab = TabState::new(route, independent);
        if let (Some(p), Some(w)) = (&tab.player, &self.waker) {
            p.set_waker(w.clone());
        }
        let tab_id = tab.id;
        let _ = tab_id;
        self.tabs.push(tab);
        if switch {
            self.active_tab = self.tabs.len() - 1;
            self.ensure_current_route_loaded();
        }
    }

    pub fn close_tab(&mut self, idx: usize) {
        if self.tabs.len() <= 1 || idx >= self.tabs.len() {
            return;
        }
        let mut removed = self.tabs.remove(idx);
        if let Some(p) = &mut removed.player {
            p.stop();
        }
        if self.active_tab >= self.tabs.len() {
            self.active_tab = self.tabs.len() - 1;
        }
        self.ensure_current_route_loaded();
    }

    pub fn switch_tab(&mut self, idx: usize) {
        if idx < self.tabs.len() && idx != self.active_tab {
            self.active_tab = idx;
            self.ensure_current_route_loaded();
        }
    }

    pub fn open_video(&mut self, video: VideoItem, playlist: Option<String>, start: Option<f64>, tx: &mut Tx) {
        let route = Route::Watch {
            id: video.id.clone(),
            playlist,
            start,
        };
        if let Some(pl) = video.playlist_id.clone() {
            self.navigate(Route::Playlist(pl), tx);
            return;
        }
        if video.is_short && !store::settings_snapshot().shorts_in_player {
            self.navigate(Route::Shorts(Some(video.id)), tx);
            return;
        }
        self.navigate(route, tx);
    }

    pub fn play_next(&mut self, tx: &mut Tx) {
        if let Some(next) = self.player_mut().next_video() {
            self.open_video(next, None, None, tx);
        }
    }

    pub fn play_previous(&mut self, tx: &mut Tx) {
        if let Some(prev) = self.player_mut().prev_video() {
            self.open_video(prev, None, None, tx);
        }
    }

    pub fn load_home(&mut self, tab_id: u64, chip: usize) {
        let Some(tab) = self.tab_by_id_mut(tab_id) else { return };
        tab.home.chip = chip;
        tab.home.loading = true;
        tab.home.error = None;
        tab.home.serial += 1;
        let serial = tab.home.serial;
        std::thread::spawn(move || {
            let res: anyhow::Result<Page> = if chip == 0 {
                if auth::signed_in() {
                    auth::home().or_else(|_| innertube::explore(innertube::EXPLORE[0].1))
                } else if crate::api::web::connected() {
                    crate::api::web::home().or_else(|_| innertube::explore(innertube::EXPLORE[0].1))
                } else if crate::recommend::available() {
                    let mut items = crate::recommend::for_you();
                    let (sub_vids, _) = crate::feed::cached_feed(None);
                    for v in sub_vids.into_iter().take(12) {
                        items.push(Item::Video(v));
                    }
                    if items.is_empty() {
                        innertube::explore(innertube::EXPLORE[0].1)
                    } else {
                        Ok(Page { items, continuation: None })
                    }
                } else {
                    innertube::explore(innertube::EXPLORE[0].1)
                }
            } else if chip == 1 {
                let cutoff = crate::api::json::now() - 14 * 86400;
                let (mut vids, _) = crate::feed::cached_feed(None);
                vids.retain(|v| v.published_ts.unwrap_or(0) >= cutoff);
                Ok(Page {
                    items: vids.into_iter().map(Item::Video).collect(),
                    continuation: None,
                })
            } else {
                let idx = (chip - 2).min(innertube::EXPLORE.len().saturating_sub(1));
                innertube::explore(innertube::EXPLORE[idx].1)
            };
            dispatch(move |state, _| {
                if let Some(tab) = state.tab_by_id_mut(tab_id) {
                    if tab.home.serial == serial {
                        tab.home.loading = false;
                        tab.home.loaded = true;
                        match res {
                            Ok(page) => {
                                tab.home.items = filter_items(page.items);
                                tab.home.continuation = page.continuation;
                            }
                            Err(e) => tab.home.error = Some(super::friendly_error(&e.to_string())),
                        }
                    }
                }
            });
        });
    }

    pub fn load_explore(&mut self, tab_id: u64, idx: usize) {
        let Some(tab) = self.tab_by_id_mut(tab_id) else { return };
        tab.home.loading = true;
        tab.home.error = None;
        tab.home.serial += 1;
        let serial = tab.home.serial;
        let channel_id = innertube::EXPLORE
            .get(idx)
            .map(|e| e.1)
            .unwrap_or(innertube::EXPLORE[0].1);
        let is_music = innertube::EXPLORE.get(idx).is_some_and(|e| e.0 == "Music");
        std::thread::spawn(move || {
            let res = if is_music && auth::signed_in() {
                auth::music().or_else(|_| innertube::explore(channel_id))
            } else {
                innertube::explore(channel_id)
            };
            dispatch(move |state, _| {
                if let Some(tab) = state.tab_by_id_mut(tab_id) {
                    if tab.home.serial == serial {
                        tab.home.loading = false;
                        tab.home.loaded = true;
                        match res {
                            Ok(page) => {
                                tab.home.items = filter_items(page.items);
                                tab.home.continuation = page.continuation;
                            }
                            Err(e) => tab.home.error = Some(super::friendly_error(&e.to_string())),
                        }
                    }
                }
            });
        });
    }

    pub fn load_home_more(&mut self, tab_id: u64) {
        let Some(tab) = self.tab_by_id_mut(tab_id) else { return };
        if tab.home.loading {
            return;
        }
        let Some(token) = tab.home.continuation.clone() else { return };
        tab.home.loading = true;
        let serial = tab.home.serial;
        std::thread::spawn(move || {
            let res = if auth::signed_in() {
                auth::browse_continue(&token).or_else(|_| innertube::browse_continue(&token))
            } else if crate::api::web::connected() {
                crate::api::web::browse_continue(&token).or_else(|_| innertube::browse_continue(&token))
            } else {
                innertube::browse_continue(&token)
            };
            dispatch(move |state, _| {
                if let Some(tab) = state.tab_by_id_mut(tab_id) {
                    if tab.home.serial == serial {
                        tab.home.loading = false;
                        if let Ok(page) = res {
                            tab.home.items.extend(filter_items(page.items));
                            tab.home.continuation = page.continuation;
                        }
                    }
                }
            });
        });
    }

    pub fn load_watch(&mut self, tab_id: u64, video_id: String, playlist: Option<String>, start: Option<f64>) {
        let stub = VideoItem {
            id: video_id.clone(),
            thumbnail: innertube::default_thumb(&video_id),
            ..Default::default()
        };
        let pid = {
            let Some(tab) = self.tab_by_id_mut(tab_id) else { return };
            tab.watch = WatchData {
                video_id: video_id.clone(),
                loading: true,
                liked: store::rating(&video_id) as i32,
                serial: tab.watch.serial + 1,
                ..Default::default()
            };
            tab.player.as_ref().map(|p| p.id).unwrap_or(self.shared_player.id)
        };
        let serial = self.tab_by_id_mut(tab_id).map(|t| t.watch.serial).unwrap_or(1);
        if let Some(p) = self.player_by_id_mut(pid) {
            if p.video.as_ref().map(|v| v.id.as_str()) != Some(video_id.as_str()) {
                p.play(stub, start);
            }
        }
        let vid = video_id.clone();
        let pl = playlist.clone();
        std::thread::spawn(move || {
            let res = innertube::watch_page(&vid, pl.as_deref());
            dispatch(move |state, _| {
                let info = match res {
                    Ok(info) => info,
                    Err(e) => {
                        if let Some(tab) = state.tab_by_id_mut(tab_id) {
                            if tab.watch.serial == serial {
                                tab.watch.loading = false;
                                tab.watch.error = Some(super::friendly_error(&e.to_string()));
                            }
                        }
                        return;
                    }
                };
                if let Some(p) = state.player_by_id_mut(pid) {
                    if let Some(v) = &mut p.video {
                        if v.id == info.id {
                            v.title = info.title.clone();
                            v.channel_name = info.channel.name.clone();
                            v.channel_id = Some(info.channel.id.clone());
                            v.channel_avatar = info.channel.avatar.clone();
                            v.is_live = info.is_live;
                        }
                    }
                    p.chapters = if info.chapters.is_empty() {
                        innertube::chapters_from_description(&info.description)
                    } else {
                        info.chapters.clone()
                    };
                    p.heatmap = info.heatmap.clone();
                    p.autoplay_next = info.related.iter().find_map(|i| i.as_video().cloned());
                    if let Some(wpl) = &info.playlist {
                        let idx = wpl.items.iter().position(|v| v.id == info.id).unwrap_or(0);
                        p.set_playlist_queue(wpl.items.clone(), idx);
                    }
                }
                let comments_tok = info.comments_token.clone();
                let live_chat = info.live_chat.clone();
                let ch_id = info.channel.id.clone();
                let title = info.title.clone();
                if let Some(tab) = state.tab_by_id_mut(tab_id) {
                    if tab.watch.serial == serial {
                        tab.title = title;
                        tab.watch.loading = false;
                        tab.watch.subscribed = store::is_subscribed(&ch_id);
                        tab.watch.comments_token = comments_tok.clone();
                        tab.watch.comments_count = info.comment_count_text.clone();
                        if let Some((top, _)) = live_chat {
                            tab.watch.chat_token = Some(top);
                            tab.watch.side_panel = WatchSidePanel::LiveChat;
                            tab.watch.chat_next_poll = Some(Instant::now());
                        }
                        tab.watch.info = Some(info);
                    }
                }
                if let Some(tok) = comments_tok {
                    state.load_comments(tab_id, tok, true);
                }
            });
        });

        if store::settings_snapshot().ryd {
            let vid_ryd = video_id;
            std::thread::spawn(move || {
                if let Ok(votes) = crate::api::services::ryd_votes(&vid_ryd) {
                    dispatch(move |state, _| {
                        if let Some(tab) = state.tab_by_id_mut(tab_id) {
                            if tab.watch.serial == serial {
                                tab.watch.votes = Some(votes);
                            }
                        }
                    });
                }
            });
        }
    }

    pub fn load_comments(&mut self, tab_id: u64, token: String, replace: bool) {
        let Some(tab) = self.tab_by_id_mut(tab_id) else { return };
        tab.watch.comments_loading = true;
        let serial = tab.watch.serial;
        std::thread::spawn(move || {
            let res = innertube::comments(&token);
            dispatch(move |state, _| {
                if let Some(tab) = state.tab_by_id_mut(tab_id) {
                    if tab.watch.serial == serial {
                        tab.watch.comments_loading = false;
                        if let Ok(page) = res {
                            if replace {
                                tab.watch.comments = page.comments;
                            } else {
                                tab.watch.comments.extend(page.comments);
                            }
                            tab.watch.comments_token = page.continuation;
                            if page.count_text.is_some() {
                                tab.watch.comments_count = page.count_text;
                            }
                        }
                    }
                }
            });
        });
    }

    pub fn load_comment_replies(&mut self, tab_id: u64, comment_id: String, token: String) {
        let serial = self.tab_by_id_mut(tab_id).map(|t| t.watch.serial).unwrap_or(0);
        std::thread::spawn(move || {
            if let Ok(page) = innertube::comments(&token) {
                dispatch(move |state, _| {
                    if let Some(tab) = state.tab_by_id_mut(tab_id) {
                        if tab.watch.serial == serial {
                            tab.watch.replies.insert(comment_id.clone(), page.comments);
                            tab.watch.replies_open.insert(comment_id);
                        }
                    }
                });
            }
        });
    }

    pub fn poll_live_chat(&mut self, tab_id: u64) {
        let Some(tab) = self.tab_by_id_mut(tab_id) else { return };
        let Some(tok) = tab.watch.chat_token.clone() else { return };
        tab.watch.chat_next_poll = None;
        let serial = tab.watch.serial;
        std::thread::spawn(move || {
            let res = innertube::live_chat(&tok);
            dispatch(move |state, _| {
                if let Some(tab) = state.tab_by_id_mut(tab_id) {
                    if tab.watch.serial == serial {
                        if let Ok(batch) = res {
                            tab.watch.chat_messages.extend(batch.messages);
                            if tab.watch.chat_messages.len() > 200 {
                                let drop_n = tab.watch.chat_messages.len() - 200;
                                tab.watch.chat_messages.drain(0..drop_n);
                            }
                            tab.watch.chat_token = batch.next;
                            let delay = batch.timeout_ms.clamp(2000, 15000);
                            tab.watch.chat_next_poll = Some(Instant::now() + Duration::from_millis(delay));
                        }
                    }
                }
            });
        });
    }

    pub fn load_shorts(&mut self, tab_id: u64, seed: Option<String>) {
        let Some(tab) = self.tab_by_id_mut(tab_id) else { return };
        tab.shorts.loading = true;
        tab.shorts.error = None;
        tab.shorts.serial += 1;
        let serial = tab.shorts.serial;
        let token = tab.shorts.token.clone();
        std::thread::spawn(move || {
            let res = innertube::shorts_feed(token.as_deref(), seed.as_deref());
            dispatch(move |state, _| {
                let first_video = match res {
                    Ok((items, next)) => {
                        if let Some(tab) = state.tab_by_id_mut(tab_id) {
                            if tab.shorts.serial == serial {
                                tab.shorts.loading = false;
                                let was_empty = tab.shorts.items.is_empty();
                                tab.shorts.items.extend(items);
                                tab.shorts.token = next;
                                if was_empty {
                                    tab.shorts.items.first().cloned()
                                } else {
                                    None
                                }
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    }
                    Err(e) => {
                        if let Some(tab) = state.tab_by_id_mut(tab_id) {
                            if tab.shorts.serial == serial {
                                tab.shorts.loading = false;
                                tab.shorts.error = Some(super::friendly_error(&e.to_string()));
                            }
                        }
                        None
                    }
                };
                if let Some(v) = first_video {
                    state.player_mut().play(v, None);
                }
            });
        });
    }

    pub fn load_search(&mut self, tab_id: u64, query: String) {
        if let Some(route) = super::app::route_from_link(&query) {
            if !matches!(route, Route::Search(_)) {
                if let Some(tab) = self.tab_by_id_mut(tab_id) {
                    tab.history.push(route);
                }
                self.ensure_current_route_loaded();
                return;
            }
        }
        store::search_history_add(&query);
        let Some(tab) = self.tab_by_id_mut(tab_id) else { return };
        tab.search.query = query.clone();
        tab.search.loading = true;
        tab.search.error = None;
        tab.search.serial += 1;
        let serial = tab.search.serial;
        let filter = tab.search.filter.clone();
        std::thread::spawn(move || {
            let res = innertube::search(&query, &filter);
            dispatch(move |state, _| {
                if let Some(tab) = state.tab_by_id_mut(tab_id) {
                    if tab.search.serial == serial {
                        tab.search.loading = false;
                        match res {
                            Ok(page) => {
                                tab.search.items = filter_items(page.items);
                                tab.search.continuation = page.continuation;
                            }
                            Err(e) => tab.search.error = Some(super::friendly_error(&e.to_string())),
                        }
                    }
                }
            });
        });
    }

    pub fn load_search_more(&mut self, tab_id: u64) {
        let Some(tab) = self.tab_by_id_mut(tab_id) else { return };
        if tab.search.loading {
            return;
        }
        let Some(token) = tab.search.continuation.clone() else { return };
        tab.search.loading = true;
        let serial = tab.search.serial;
        std::thread::spawn(move || {
            let res = innertube::search_continue(&token);
            dispatch(move |state, _| {
                if let Some(tab) = state.tab_by_id_mut(tab_id) {
                    if tab.search.serial == serial {
                        tab.search.loading = false;
                        if let Ok(page) = res {
                            tab.search.items.extend(filter_items(page.items));
                            tab.search.continuation = page.continuation;
                        }
                    }
                }
            });
        });
    }

    pub fn load_subscriptions(&mut self, tab_id: u64, force_refresh: bool) {
        let Some(tab) = self.tab_by_id_mut(tab_id) else { return };
        if !force_refresh {
            let (cached, _) = crate::feed::cached_feed(None);
            if !cached.is_empty() {
                tab.subs.videos = filter_videos(cached);
                tab.subs.loaded = true;
                return;
            }
        }
        tab.subs.refreshing = true;
        tab.subs.serial += 1;
        let serial = tab.subs.serial;
        std::thread::spawn(move || {
            if auth::signed_in() {
                if let Ok(page) = auth::subscriptions_feed() {
                    let vids: Vec<VideoItem> = page.items.into_iter().filter_map(|i| match i {
                        Item::Video(v) => Some(v),
                        _ => None,
                    }).collect();
                    dispatch(move |state, _| {
                        if let Some(tab) = state.tab_by_id_mut(tab_id) {
                            if tab.subs.serial == serial {
                                tab.subs.videos = filter_videos(vids);
                                tab.subs.refreshing = false;
                                tab.subs.loaded = true;
                            }
                        }
                    });
                    return;
                }
            }
            let (vids, _) = crate::feed::refresh(None, move |done, total| {
                dispatch(move |state, _| {
                    if let Some(tab) = state.tab_by_id_mut(tab_id) {
                        if tab.subs.serial == serial {
                            tab.subs.progress = (done, total);
                        }
                    }
                });
            });
            dispatch(move |state, _| {
                if let Some(tab) = state.tab_by_id_mut(tab_id) {
                    if tab.subs.serial == serial {
                        tab.subs.videos = filter_videos(vids);
                        tab.subs.refreshing = false;
                        tab.subs.loaded = true;
                    }
                }
            });
        });
    }

    pub fn load_channel(&mut self, tab_id: u64, channel_id: String, tab_params: Option<String>) {
        let Some(tab) = self.tab_by_id_mut(tab_id) else { return };
        tab.channel.id = channel_id.clone();
        tab.channel.loading = true;
        tab.channel.error = None;
        tab.channel.serial += 1;
        let serial = tab.channel.serial;
        std::thread::spawn(move || {
            let res = innertube::channel(&channel_id, tab_params.as_deref());
            dispatch(move |state, _| {
                if let Some(tab) = state.tab_by_id_mut(tab_id) {
                    if tab.channel.serial == serial {
                        tab.channel.loading = false;
                        match res {
                            Ok(mut page) => {
                                tab.title = page.info.name.clone();
                                page.page.items = filter_items(page.page.items);
                                tab.channel.page = Some(page);
                            }
                            Err(e) => tab.channel.error = Some(super::friendly_error(&e.to_string())),
                        }
                    }
                }
            });
        });
    }

    pub fn load_remote_playlist(&mut self, tab_id: u64, playlist_id: String) {
        let Some(tab) = self.tab_by_id_mut(tab_id) else { return };
        tab.playlist = PlaylistData {
            key: format!("yt:{playlist_id}"),
            loading: true,
            serial: tab.playlist.serial + 1,
            ..Default::default()
        };
        let serial = tab.playlist.serial;
        std::thread::spawn(move || {
            let res = if auth::signed_in() {
                auth::playlist(&playlist_id).or_else(|_| innertube::playlist(&playlist_id))
            } else {
                innertube::playlist(&playlist_id)
            };
            dispatch(move |state, _| {
                if let Some(tab) = state.tab_by_id_mut(tab_id) {
                    if tab.playlist.serial == serial {
                        tab.playlist.loading = false;
                        match res {
                            Ok(p) => {
                                tab.title = p.info.title.clone();
                                tab.playlist.title = p.info.title;
                                tab.playlist.description = p.description;
                                tab.playlist.author = p.info.channel_name;
                                tab.playlist.videos = p.videos;
                                tab.playlist.continuation = p.continuation;
                            }
                            Err(e) => tab.playlist.error = Some(super::friendly_error(&e.to_string())),
                        }
                    }
                }
            });
        });
    }

    pub fn load_local_playlist(&mut self, tab_id: u64, playlist_id: i64) {
        let playlists = store::playlists();
        let name = playlists
            .into_iter()
            .find(|p| p.id == playlist_id)
            .map(|p| p.name)
            .unwrap_or_else(|| t("Playlist").into());
        let videos = store::playlist_items(playlist_id);
        if let Some(tab) = self.tab_by_id_mut(tab_id) {
            tab.title = name.clone();
            tab.playlist = PlaylistData {
                key: format!("local:{playlist_id}"),
                title: name,
                description: None,
                author: None,
                videos,
                continuation: None,
                local_id: Some(playlist_id),
                loading: false,
                error: None,
                serial: tab.playlist.serial + 1,
            };
        }
    }

    pub fn load_library_remote(&mut self, tab_id: u64) {
        if let Some(tab) = self.tab_by_id_mut(tab_id) {
            tab.library.remote_loaded = true;
        }
        std::thread::spawn(move || {
            if let Ok(pls) = auth::my_playlists() {
                dispatch(move |state, _| {
                    if let Some(tab) = state.tab_by_id_mut(tab_id) {
                        tab.library.remote_playlists = pls;
                    }
                });
            }
        });
    }

    pub fn fetch_search_suggestions(&mut self) {
        let q = self.search_edit.text.trim().to_string();
        self.search_seq += 1;
        let seq = self.search_seq;
        if q.is_empty() {
            self.search_suggestions = store::search_history("", 8);
            return;
        }
        std::thread::spawn(move || {
            let list = innertube::suggestions(&q).unwrap_or_default();
            dispatch(move |state, _| {
                if state.search_seq == seq {
                    state.search_suggestions = list;
                }
            });
        });
    }

    pub fn start_device_sign_in(&mut self) {
        if self.auth_polling {
            return;
        }
        self.auth_polling = true;
        std::thread::spawn(move || match auth::start_login() {
            Ok(dc) => {
                let _ = open::that(dc.sign_in_url().as_str());
                let dc_poll = dc.clone();
                dispatch(move |state, _| {
                    state.modal = Some(Modal::AuthDevice(dc));
                });
                loop {
                    std::thread::sleep(Duration::from_secs(dc_poll.interval.max(5)));
                    match auth::poll_login(&dc_poll) {
                        Ok(auth::PollResult::Pending) => continue,
                        Ok(auth::PollResult::SlowDown) => {
                            std::thread::sleep(Duration::from_secs(5));
                            continue;
                        }
                        Ok(auth::PollResult::Approved(grant)) => {
                            let acc = grant.activate();
                            let _ = auth::sync_subscriptions();
                            let _ = auth::sync_search_history();
                            dispatch(move |state, _| {
                                state.auth_polling = false;
                                state.modal = None;
                                state.push_toast(format!("Signed in as {}", acc.name));
                            });
                            break;
                        }
                        Err(_) => {
                            dispatch(|state, _| {
                                state.auth_polling = false;
                                state.modal = None;
                            });
                            break;
                        }
                    }
                }
            }
            Err(e) => {
                let msg = e.to_string();
                dispatch(move |state, _| {
                    state.auth_polling = false;
                    state.push_toast(format!("Sign-in failed: {msg}"));
                });
            }
        });
    }

    pub fn show_feedback(&mut self, fb: KeyboardFeedback) {
        self.player_mut().show_feedback(fb);
    }
}

pub fn filter_videos(videos: Vec<VideoItem>) -> Vec<VideoItem> {
    let s = store::settings_snapshot();
    let watched = if s.hide_watched_in_feed {
        Some(store::watched_ids())
    } else {
        None
    };
    videos
        .into_iter()
        .filter(|v| {
            if store::is_filtered(v, &s) {
                return false;
            }
            if let Some(w) = &watched {
                if w.contains(&v.id) {
                    return false;
                }
            }
            true
        })
        .collect()
}

pub fn filter_items(items: Vec<Item>) -> Vec<Item> {
    items
        .into_iter()
        .filter_map(|item| match item {
            Item::Video(v) => filter_videos(vec![v]).into_iter().next().map(Item::Video),
            other => Some(other),
        })
        .collect()
}
