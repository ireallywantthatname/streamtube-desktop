use super::Route;
use super::history::NavHistory;
use crate::api::auth::{self, DeviceCode};
use crate::api::history::{Account as HistoryAccount, Entry as HistoryEntry};
use crate::api::innertube::{self, PlaylistPager, SearchFilter};
use crate::api::services::{SbUserInfo, Votes};
use crate::api::types::*;
use crate::downloads::transcript::Choice;
use crate::events::dispatch;
use crate::i18n::t;
use crate::media_session::Snapshot;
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum HomeSource {
    #[default]
    Anon,
    Account,
    Web,
    Music,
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
    Transcript(VideoItem, Vec<Choice>),
    CreatePlaylist,
    Share { id: String, title: String, time: f64 },
    Update,
    AuthDevice(DeviceCode),
    ConfirmClearHistory,
    ConfirmDeletePlaylist { id: i64, name: String },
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
    pub source: HomeSource,
    pub loaded_route: Option<Route>,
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
    pub sort_top_token: Option<String>,
    pub sort_new_token: Option<String>,
    pub comment_create_params: Option<String>,
    pub comment_account: Option<Arc<()>>,
    pub comments: Vec<Comment>,
    pub comments_token: Option<String>,
    pub comments_loading: bool,
    pub comments_serial: u64,
    pub comments_count: Option<String>,
    pub replies: HashMap<String, Vec<Comment>>,
    pub replies_tokens: HashMap<String, Option<String>>,
    pub replies_open: HashSet<String>,
    pub comment_draft: TextEdit,
    pub reply_target: Option<(String, String)>,
    pub reply_draft: TextEdit,
    pub chat_messages: Vec<ChatMessage>,
    pub chat_seen: HashSet<String>,
    pub chat_token: Option<String>,
    pub chat_all: bool,
    pub chat_error: Option<String>,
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
            sort_top_token: None,
            sort_new_token: None,
            comment_create_params: None,
            comment_account: None,
            comments: Vec::new(),
            comments_token: None,
            comments_loading: false,
            comments_serial: 0,
            comments_count: None,
            replies: HashMap::new(),
            replies_tokens: HashMap::new(),
            replies_open: HashSet::new(),
            comment_draft: TextEdit::new(""),
            reply_target: None,
            reply_draft: TextEdit::new(""),
            chat_messages: Vec::new(),
            chat_seen: HashSet::new(),
            chat_token: None,
            chat_all: false,
            chat_error: None,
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
    pub seed: Option<String>,
    pub loading: bool,
    pub error: Option<String>,
    pub comments_open: bool,
    pub comments: Vec<Comment>,
    pub comments_token: Option<String>,
    pub liked: i32,
    pub wheel_acc: f32,
    pub last_wheel: Option<Instant>,
    pub wheel_used: bool,
    pub serial: u64,
}

#[derive(Default)]
pub struct SearchData {
    pub query: String,
    pub filter: SearchFilter,
    pub show_filters: bool,
    pub items: Vec<Item>,
    pub continuation: Option<String>,
    pub seen_tokens: HashSet<String>,
    pub loading: bool,
    pub error: Option<String>,
    pub serial: u64,
}

#[derive(Default)]
pub struct SubscriptionsData {
    pub videos: Vec<VideoItem>,
    pub selected_channel: Option<String>,
    pub selected_profile: Option<i64>,
    pub content_filter: u8,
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
    pub search_edit: TextEdit,
    pub search_active: bool,
    pub search_items: Vec<Item>,
    pub serial: u64,
}

#[derive(Default)]
pub struct PlaylistData {
    pub key: String,
    pub title: String,
    pub description: Option<String>,
    pub author: Option<String>,
    pub videos: Vec<VideoItem>,
    pub pager: Option<PlaylistPager>,
    pub authed: bool,
    pub local_id: Option<i64>,
    pub renaming: bool,
    pub rename_edit: TextEdit,
    pub loading: bool,
    pub error: Option<String>,
    pub serial: u64,
}

pub struct LibraryData {
    pub filter: TextEdit,
    pub history_limit: usize,
    pub history_tab: u8,
    pub remote_history: Vec<HistoryEntry>,
    pub remote_history_cont: Option<String>,
    pub remote_history_loading: bool,
    pub remote_history_error: Option<String>,
    pub remote_playlists: Vec<PlaylistItem>,
    pub remote_loaded: bool,
    pub remote_loading: bool,
    pub remote_error: Option<String>,
}

impl Default for LibraryData {
    fn default() -> Self {
        Self {
            filter: TextEdit::new(""),
            history_limit: 50,
            history_tab: 0,
            remote_history: Vec::new(),
            remote_history_cont: None,
            remote_history_loading: false,
            remote_history_error: None,
            remote_playlists: Vec::new(),
            remote_loaded: false,
            remote_loading: false,
            remote_error: None,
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
    pub pip_player_id: Option<u64>,
    pub pip_hovered: bool,
    pub search_edit: TextEdit,
    pub search_focused: bool,
    pub search_suggestions: Vec<String>,
    pub search_selected: Option<usize>,
    pub search_suggest_due: Option<Instant>,
    pub search_seq: u64,
    pub transcript_filter: TextEdit,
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
    pub last_scrub_seek: Instant,
    pub waker: Option<Waker>,
    pub app_handle: Option<AppHandle<AppState>>,
    pub pip_handle: Option<WindowHandle>,
    pub viewport: (f32, f32),
    pub scale_factor: f32,
    pub flushed_on_exit: bool,
    pub hidden_to_tray: bool,
    pub browser_signin_busy: bool,
    pub browser_signin_cancel: Arc<AtomicBool>,
    pub browser_signin_ready: Arc<AtomicBool>,
    pub browser_signin_confirm: Arc<AtomicBool>,
    pub auth_polling: bool,
    pub auth_cancel: Arc<AtomicBool>,
    pub last_mpris_push: Instant,
    pub last_mpris_snap: Option<Snapshot>,
    pub last_window_title: String,
    pub last_keep_awake: bool,
    pub last_feedback_visible: bool,
    pub last_controls_visible: bool,
    pub last_sb_unskip_visible: bool,
    pub store_gen: u64,
    pub cached_progress: HashMap<String, (f64, f64)>,
    pub cached_subs: Vec<store::Subscription>,
    pub cached_sub_ids: HashSet<String>,
    pub cached_playlists: Vec<store::LocalPlaylist>,
    pub cached_playlist_items: HashMap<i64, HashSet<String>>,
    pub cached_tools_gen: u64,
    pub cached_ytdlp: Option<String>,
    pub cached_ytdlp_version: Option<String>,
    pub ytdlp_version_serial: u64,
    pub cached_ffmpeg: Option<String>,
    pub save_remote_playlists: Vec<PlaylistItem>,
    pub save_remote_contains: HashMap<String, bool>,
    pub save_remote_video: String,
    pub history_sync_at: Option<Instant>,
    pub history_sync_in_flight: bool,
    pub history_account_key: u64,
    pub sb_user_info: Option<SbUserInfo>,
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
        let mut state = Self {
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
            pip_player_id: None,
            pip_hovered: false,
            search_edit: TextEdit::new(""),
            search_focused: false,
            search_suggestions: Vec::new(),
            search_selected: None,
            search_suggest_due: None,
            search_seq: 0,
            transcript_filter: TextEdit::new(""),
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
            last_scrub_seek: Instant::now() - Duration::from_secs(1),
            waker: None,
            app_handle: None,
            pip_handle: None,
            viewport: (1440.0, 900.0),
            scale_factor: 1.0,
            flushed_on_exit: false,
            hidden_to_tray: false,
            browser_signin_busy: false,
            browser_signin_cancel: Arc::new(AtomicBool::new(false)),
            browser_signin_ready: Arc::new(AtomicBool::new(false)),
            browser_signin_confirm: Arc::new(AtomicBool::new(false)),
            auth_polling: false,
            auth_cancel: Arc::new(AtomicBool::new(false)),
            last_mpris_push: Instant::now() - Duration::from_secs(10),
            last_mpris_snap: None,
            last_window_title: String::new(),
            last_keep_awake: false,
            last_feedback_visible: false,
            last_controls_visible: true,
            last_sb_unskip_visible: false,
            store_gen: u64::MAX,
            cached_progress: HashMap::new(),
            cached_subs: Vec::new(),
            cached_sub_ids: HashSet::new(),
            cached_playlists: Vec::new(),
            cached_playlist_items: HashMap::new(),
            cached_tools_gen: u64::MAX,
            cached_ytdlp: None,
            cached_ytdlp_version: None,
            ytdlp_version_serial: 0,
            cached_ffmpeg: None,
            save_remote_playlists: Vec::new(),
            save_remote_contains: HashMap::new(),
            save_remote_video: String::new(),
            history_sync_at: None,
            history_sync_in_flight: false,
            history_account_key: 0,
            sb_user_info: None,
        };
        state.refresh_store_caches();
        state
    }

    pub fn refresh_store_caches(&mut self) -> bool {
        let gen_now = store::generation();
        if self.store_gen == gen_now {
            return false;
        }
        self.store_gen = gen_now;
        self.cached_progress = store::progress_map();
        self.cached_subs = store::subscriptions();
        self.cached_sub_ids = self
            .cached_subs
            .iter()
            .map(|sub| sub.channel_id.clone())
            .collect();
        self.cached_playlists = store::playlists();
        self.cached_playlist_items.clear();
        for pl in &self.cached_playlists {
            let ids: HashSet<String> = store::playlist_items(pl.id)
                .into_iter()
                .map(|v| v.id)
                .collect();
            self.cached_playlist_items.insert(pl.id, ids);
        }
        true
    }

    pub fn refresh_tool_caches(&mut self) -> bool {
        let gen_now = crate::downloads::tools_generation();
        if self.cached_tools_gen == gen_now {
            return false;
        }
        self.cached_tools_gen = gen_now;
        self.cached_ytdlp = crate::api::streams::ytdlp_path();
        self.cached_ffmpeg = crate::downloads::ffmpeg_path();
        self.cached_ytdlp_version = None;
        self.ytdlp_version_serial += 1;
        if let Some(bin) = self.cached_ytdlp.clone() {
            let serial = self.ytdlp_version_serial;
            std::thread::spawn(move || {
                let ver = crate::downloads::ytdlp_version_for(&bin);
                dispatch(move |state, _| {
                    if state.ytdlp_version_serial == serial {
                        state.cached_ytdlp_version = ver;
                    }
                });
            });
        }
        true
    }

    pub fn close_modal(&mut self) {
        if matches!(self.modal, Some(Modal::AuthDevice(_))) {
            self.auth_cancel.store(true, Ordering::SeqCst);
            self.auth_polling = false;
        }
        self.modal = None;
    }

    pub fn open_save_to_playlist(&mut self, video: VideoItem) {
        self.save_remote_video = video.id.clone();
        self.save_remote_contains.clear();
        self.modal = Some(Modal::SaveToPlaylist(video.clone()));
        if auth::signed_in() {
            let vid = video.id;
            std::thread::spawn(move || {
                let Some(session) = auth::session_identity() else { return };
                let pls = auth::my_playlists().unwrap_or_default();
                let mut contains = auth::playlists_containing(&session, &vid).unwrap_or_default();
                if contains.is_empty() {
                    for pl in pls.iter().take(8) {
                        if let Ok(has) = auth::account_playlist_contains(&session, &pl.id, &vid) {
                            contains.insert(pl.id.clone(), has);
                        }
                    }
                }
                dispatch(move |state, _| {
                    if state.save_remote_video == vid {
                        state.save_remote_playlists = pls;
                        state.save_remote_contains = contains;
                    }
                });
            });
        }
    }

    pub fn after_account_change(&mut self) {
        self.refresh_store_caches();
        for tab in &mut self.tabs {
            tab.home.loaded = false;
            tab.home.loaded_route = None;
            tab.subs.loaded = false;
            tab.library.remote_loaded = false;
            tab.library.remote_playlists.clear();
            tab.library.remote_error = None;
            tab.library.remote_history.clear();
            tab.library.remote_history_cont = None;
            tab.library.remote_history_error = None;
        }
        self.history_sync_at = None;
        self.sync_account_history(true);
        self.ensure_current_route_loaded();
    }

    pub fn sync_account_history(&mut self, include_older: bool) {
        if self.history_sync_in_flight || crate::incognito::active() {
            return;
        }
        let Some(account) = HistoryAccount::current() else {
            return;
        };
        let Some(rev) = store::history_recording_revision() else {
            return;
        };
        let key = account.key();
        self.history_sync_in_flight = true;
        self.history_account_key = key;
        self.history_sync_at = Some(Instant::now());
        let protected = self.player().video.as_ref().map(|v| v.id.clone());
        std::thread::spawn(move || {
            let res = account.sync(protected.as_deref(), include_older, rev);
            dispatch(move |state, _| {
                state.history_sync_in_flight = false;
                if let Ok(page) = res {
                    state.refresh_store_caches();
                    if state.tab().library.remote_history.is_empty() {
                        state.tab_mut().library.remote_history = page.entries;
                        state.tab_mut().library.remote_history_cont = page.continuation;
                    }
                }
            });
        });
    }

    pub fn load_remote_history(&mut self, tab_id: u64, more: bool) {
        if crate::incognito::active() {
            return;
        }
        let Some(account) = HistoryAccount::current() else {
            return;
        };
        let cont = {
            let Some(tab) = self.tab_by_id_mut(tab_id) else {
                return;
            };
            if tab.library.remote_history_loading {
                return;
            }
            tab.library.remote_history_loading = true;
            tab.library.remote_history_error = None;
            if more {
                tab.library.remote_history_cont.clone()
            } else {
                None
            }
        };
        std::thread::spawn(move || {
            let res = account.page(cont.as_deref());
            dispatch(move |state, _| {
                if let Some(tab) = state.tab_by_id_mut(tab_id) {
                    tab.library.remote_history_loading = false;
                    match res {
                        Ok(page) => {
                            if more {
                                tab.library.remote_history.extend(page.entries);
                            } else {
                                tab.library.remote_history = page.entries;
                            }
                            tab.library.remote_history_cont = page.continuation;
                        }
                        Err(e) => {
                            tab.library.remote_history_error =
                                Some(super::friendly_error(&e.to_string()));
                        }
                    }
                }
            });
        });
    }

    pub fn remove_remote_history(&mut self, tab_id: u64, video_id: String, token: String) {
        let Some(account) = HistoryAccount::current() else {
            return;
        };
        std::thread::spawn(move || {
            let res = account.remove(&video_id, &token);
            dispatch(move |state, _| match res {
                Ok(()) => {
                    if let Some(tab) = state.tab_by_id_mut(tab_id) {
                        tab.library
                            .remote_history
                            .retain(|e| e.video.id != video_id);
                    }
                    state.refresh_store_caches();
                    state.push_toast(t("Removed from YouTube history"));
                }
                Err(e) => state.push_toast(e.to_string()),
            });
        });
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

    pub fn player_by_id(&self, pid: u64) -> Option<&Player> {
        if self.shared_player.id == pid {
            return Some(&self.shared_player);
        }
        self.tabs
            .iter()
            .filter_map(|t| t.player.as_ref())
            .find(|p| p.id == pid)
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

    pub fn pip_player(&self) -> &Player {
        self.pip_player_id
            .and_then(|pid| self.player_by_id(pid))
            .unwrap_or_else(|| self.player())
    }

    pub fn pip_player_mut(&mut self) -> &mut Player {
        if let Some(pid) = self.pip_player_id {
            if self.player_by_id(pid).is_some() {
                return self.player_by_id_mut(pid).unwrap();
            }
        }
        self.player_mut()
    }

    pub fn is_pip_player(&self, pid: u64) -> bool {
        self.pip_open && self.pip_player_id == Some(pid)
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
        p.paused
            || p.loading
            || p.error.is_some()
            || self.player_menu.is_some()
            || Instant::now() < self.controls_until
    }

    pub fn open_update_modal(&mut self, manual: bool) {
        if manual || self.modal.is_none() {
            self.modal = Some(Modal::Update);
        }
    }

    pub fn show_main_window(&mut self, token: Option<String>) {
        self.hidden_to_tray = false;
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

    pub fn reload_current_route(&mut self) {
        let route = self.tab().route();
        let tab_id = self.tab().id;
        match route {
            Route::Home => {
                let chip = self.tab().home.chip;
                self.load_home(tab_id, chip);
            }
            Route::Explore(idx) => self.load_explore(tab_id, idx),
            Route::Shorts(seed) => {
                if let Some(tab) = self.tab_by_id_mut(tab_id) {
                    tab.shorts.items.clear();
                    tab.shorts.token = None;
                    tab.shorts.index = 0;
                }
                self.load_shorts(tab_id, seed);
            }
            Route::Subscriptions | Route::Channels => self.load_subscriptions(tab_id, true),
            Route::Search(q) => self.load_search(tab_id, q),
            Route::Channel(id) => self.load_channel(tab_id, id, None),
            Route::Playlist(id) => self.load_remote_playlist(tab_id, id),
            Route::LocalPlaylist(lid) => self.load_local_playlist(tab_id, lid),
            Route::Library => {
                if auth::signed_in() {
                    self.load_library_remote(tab_id);
                }
            }
            Route::Watch { id, playlist, start } => self.load_watch(tab_id, id, playlist, start),
            Route::History | Route::Settings | Route::Downloads => {}
        }
    }

    pub fn ensure_current_route_loaded(&mut self) {
        let route = self.tab().route();
        let tab_id = self.tab().id;
        match route {
            Route::Home => {
                let same = self.tab().home.loaded_route.as_ref() == Some(&Route::Home);
                if (!self.tab().home.loaded || !same) && !self.tab().home.loading {
                    self.load_home(tab_id, self.tab().home.chip);
                }
            }
            Route::Explore(idx) => {
                let target = Route::Explore(idx);
                let same = self.tab().home.loaded_route.as_ref() == Some(&target);
                if !self.tab().home.loaded || !same {
                    self.load_explore(tab_id, idx);
                }
            }
            Route::Shorts(seed) => {
                let cur_id = self
                    .tab()
                    .shorts
                    .items
                    .get(self.tab().shorts.index)
                    .map(|v| v.id.as_str());
                let seed_mismatch = seed.as_deref().is_some_and(|s| cur_id != Some(s));
                if (self.tab().shorts.items.is_empty() && !self.tab().shorts.loading) || seed_mismatch {
                    if seed_mismatch {
                        if let Some(tab) = self.tab_by_id_mut(tab_id) {
                            tab.shorts.items.clear();
                            tab.shorts.token = None;
                            tab.shorts.index = 0;
                        }
                    }
                    self.load_shorts(tab_id, seed);
                } else if let Some(cur) = self.tab().shorts.items.get(self.tab().shorts.index).cloned() {
                    let player_matches = self
                        .player()
                        .video
                        .as_ref()
                        .is_some_and(|v| v.id == cur.id);
                    if !player_matches {
                        self.player_mut().play(cur, None);
                        self.enrich_short(tab_id);
                    }
                }
            }
            Route::Subscriptions | Route::Channels => {
                if !self.tab().subs.loaded && !self.tab().subs.refreshing {
                    self.load_subscriptions(tab_id, false);
                }
            }
            Route::Search(q) => {
                if self.tab().search.query != q {
                    self.load_search(tab_id, q);
                }
            }
            Route::Channel(id) => {
                if self.tab().channel.id != id {
                    self.load_channel(tab_id, id, None);
                }
            }
            Route::Playlist(id) => {
                let key = format!("yt:{id}");
                if self.tab().playlist.key != key {
                    self.load_remote_playlist(tab_id, id);
                }
            }
            Route::LocalPlaylist(lid) => {
                self.load_local_playlist(tab_id, lid);
            }
            Route::Library => {
                if !self.tab().library.remote_loaded
                    && !self.tab().library.remote_loading
                    && auth::signed_in()
                {
                    self.load_library_remote(tab_id);
                }
            }
            Route::Watch { id, playlist, start } => {
                let player_matches = self
                    .player()
                    .video
                    .as_ref()
                    .is_some_and(|v| v.id == id);
                if self.tab().watch.video_id != id {
                    self.load_watch(tab_id, id, playlist, start);
                } else if !player_matches {
                    self.sync_watch_player(tab_id, id, playlist, start);
                }
            }
            Route::History | Route::Settings | Route::Downloads => {}
        }
    }

    fn finish_route_transition(&mut self, prev: Route, next: Route, tx: &mut Tx) {
        self.preview.stop();
        self.drawer_open = false;
        self.context_menu = None;
        self.player_menu = None;
        self.search_focused = false;
        self.search_selected = None;
        self.music_now_playing = false;

        let is_video_route = matches!(next, Route::Watch { .. } | Route::Shorts(_));
        if !is_video_route {
            if self.fullscreen {
                self.fullscreen = false;
                tx.set_full_screen(false);
            }
            self.windowed_fullscreen = false;
        }

        if matches!(prev, Route::Watch { .. }) && !is_video_route {
            let s = store::settings_snapshot();
            if self.player().video.is_some()
                && !self.player().paused
                && !self.music_mode
                && !self.pip_open
                && !self.miniplayer_open
            {
                if s.miniplayer_on_leave {
                    self.miniplayer_open = true;
                } else {
                    self.player_mut().stop();
                }
            }
        }
        if matches!(prev, Route::Shorts(_)) && !matches!(next, Route::Shorts(_)) {
            if !self.music_mode && !self.pip_open {
                self.player_mut().stop();
            }
            crate::player::shorts_preload::clear();
        }
        if matches!(next, Route::Watch { .. }) {
            self.miniplayer_open = false;
        }

        {
            let tab = self.tab_mut();
            let title = match &next {
                Route::Watch { id, .. } if tab.watch.video_id == *id => tab
                    .watch
                    .info
                    .as_ref()
                    .map(|i| i.title.clone())
                    .unwrap_or_else(|| next.title()),
                Route::Channel(id) if tab.channel.id == *id => tab
                    .channel
                    .page
                    .as_ref()
                    .map(|p| p.info.name.clone())
                    .unwrap_or_else(|| next.title()),
                Route::Playlist(id) if tab.playlist.key == format!("yt:{id}") => {
                    if tab.playlist.title.is_empty() {
                        next.title()
                    } else {
                        tab.playlist.title.clone()
                    }
                }
                _ => next.title(),
            };
            tab.title = title;
            if matches!(next, Route::Home | Route::Explore(_))
                && tab.home.loaded_route.as_ref() != Some(&next)
            {
                tab.home.loaded = false;
            }
        }

        super::image_cache::clear_old();
        self.ensure_current_route_loaded();
    }

    pub fn navigate(&mut self, route: Route, tx: &mut Tx) {
        let prev = self.tab().route();
        if prev == route {
            self.music_now_playing = false;
            self.drawer_open = false;
            return;
        }
        self.tab_mut().history.push(route.clone());
        self.finish_route_transition(prev, route, tx);
    }

    pub fn go_back(&mut self, tx: &mut Tx) {
        let prev = self.tab().route();
        if let Some(route) = self.tab_mut().history.back() {
            self.finish_route_transition(prev, route, tx);
        }
    }

    pub fn go_forward(&mut self, tx: &mut Tx) {
        let prev = self.tab().route();
        if let Some(route) = self.tab_mut().history.forward() {
            self.finish_route_transition(prev, route, tx);
        }
    }

    pub fn submit_search(&mut self, raw: String, tx: &mut Tx) {
        let q = raw.trim().to_string();
        self.search_focused = false;
        self.search_selected = None;
        if q.is_empty() {
            return;
        }
        if let Some(route) = super::app::route_from_link(&q) {
            self.navigate(route, tx);
            return;
        }
        let lower = q.to_ascii_lowercase();
        let looks_like_yt_url = (lower.starts_with("http://") || lower.starts_with("https://"))
            && (lower.contains("youtube.com/") || lower.contains("youtu.be/"));
        if looks_like_yt_url {
            let url = q.clone();
            std::thread::spawn(move || {
                let resolved = innertube::resolve_url(&url).ok();
                dispatch(move |state, tx| {
                    let route = match resolved {
                        Some(innertube::ResolvedUrl::Video(id)) => Route::Watch {
                            id,
                            playlist: None,
                            start: None,
                        },
                        Some(innertube::ResolvedUrl::Channel(id)) => Route::Channel(id),
                        Some(innertube::ResolvedUrl::Playlist(id)) => Route::Playlist(id),
                        None => Route::Search(url),
                    };
                    state.navigate(route, tx);
                });
            });
            return;
        }
        self.navigate(Route::Search(q), tx);
    }

    pub fn open_tab(&mut self, route: Route, switch: bool) {
        let independent =
            store::settings_snapshot().independent_tab_playback && self.tabs.len() < 3;
        let tab = TabState::new(route, independent);
        if let (Some(p), Some(w)) = (&tab.player, &self.waker) {
            p.set_waker(w.clone());
        }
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
            if Some(p.id) == self.pip_player_id {
                if let Some(h) = self.pip_handle.take() {
                    h.close();
                }
                self.pip_open = false;
                self.pip_player_id = None;
                self.pip_hovered = false;
            }
            p.stop();
        } else {
            let removed_vid = match removed.route() {
                Route::Watch { id, .. } => Some(id),
                Route::Shorts(_) => removed
                    .shorts
                    .items
                    .get(removed.shorts.index)
                    .map(|v| v.id.clone()),
                _ => None,
            };
            if let Some(vid) = removed_vid {
                let shared_playing_same =
                    self.shared_player.video.as_ref().map(|v| v.id.as_str()) == Some(vid.as_str());
                let other_tab_has_it = self.tabs.iter().any(|t| {
                    t.player.is_none()
                        && matches!(t.route(), Route::Watch { ref id, .. } if id == &vid)
                });
                if shared_playing_same
                    && !other_tab_has_it
                    && !self.miniplayer_open
                    && !self.pip_open
                    && !self.music_mode
                {
                    self.shared_player.stop();
                }
            }
        }
        if idx < self.active_tab {
            self.active_tab = self.active_tab.saturating_sub(1);
        } else if self.active_tab >= self.tabs.len() {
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

    pub fn open_video(
        &mut self,
        video: VideoItem,
        playlist: Option<String>,
        start: Option<f64>,
        tx: &mut Tx,
    ) {
        if video.is_short && !store::settings_snapshot().shorts_in_player {
            self.navigate(Route::Shorts(Some(video.id)), tx);
            return;
        }
        let pl = playlist.or(video.playlist_id);
        let route = Route::Watch {
            id: video.id,
            playlist: pl,
            start,
        };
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
        let Some(tab) = self.tab_by_id_mut(tab_id) else {
            return;
        };
        tab.home.chip = chip;
        tab.home.loading = true;
        tab.home.error = None;
        tab.home.serial += 1;
        let serial = tab.home.serial;
        let hide_explore = store::settings_snapshot().hide_explore;
        std::thread::spawn(move || {
            let (res, source): (anyhow::Result<Page>, HomeSource) = if chip == 0 {
                if auth::signed_in() {
                    match auth::home() {
                        Ok(p) => (Ok(p), HomeSource::Account),
                        Err(e) => {
                            if hide_explore {
                                (Err(e), HomeSource::Account)
                            } else {
                                (innertube::explore(innertube::EXPLORE[0].1), HomeSource::Anon)
                            }
                        }
                    }
                } else if crate::api::web::connected() {
                    match crate::api::web::home() {
                        Ok(p) => (Ok(p), HomeSource::Web),
                        Err(e) => {
                            if hide_explore {
                                (Err(e), HomeSource::Web)
                            } else {
                                (innertube::explore(innertube::EXPLORE[0].1), HomeSource::Anon)
                            }
                        }
                    }
                } else {
                    let mut items = if crate::recommend::available() {
                        crate::recommend::for_you()
                    } else {
                        Vec::new()
                    };
                    let (sub_vids, _) = crate::feed::cached_feed(None);
                    let mut seen: HashSet<String> = items
                        .iter()
                        .filter_map(|i| i.as_video().map(|v| v.id.clone()))
                        .collect();
                    for v in sub_vids.into_iter().take(24) {
                        if seen.insert(v.id.clone()) {
                            items.push(Item::Video(v));
                        }
                    }
                    if !items.is_empty() {
                        (
                            Ok(Page {
                                items,
                                continuation: None,
                            }),
                            HomeSource::Anon,
                        )
                    } else if hide_explore {
                        (
                            Ok(Page {
                                items: Vec::new(),
                                continuation: None,
                            }),
                            HomeSource::Anon,
                        )
                    } else {
                        (innertube::explore(innertube::EXPLORE[0].1), HomeSource::Anon)
                    }
                }
            } else if chip == 1 {
                let cutoff = crate::api::json::now() - 14 * 86400;
                let (mut vids, _) = crate::feed::cached_feed(None);
                vids.retain(|v| v.published_ts.unwrap_or(0) >= cutoff);
                (
                    Ok(Page {
                        items: vids.into_iter().map(Item::Video).collect(),
                        continuation: None,
                    }),
                    HomeSource::Anon,
                )
            } else {
                let idx = (chip - 2).min(innertube::EXPLORE.len().saturating_sub(1));
                (innertube::explore(innertube::EXPLORE[idx].1), HomeSource::Anon)
            };
            dispatch(move |state, _| {
                if let Some(tab) = state.tab_by_id_mut(tab_id) {
                    if tab.home.serial == serial {
                        tab.home.loading = false;
                        tab.home.loaded = true;
                        tab.home.loaded_route = Some(Route::Home);
                        tab.home.source = source;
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
        let Some(tab) = self.tab_by_id_mut(tab_id) else {
            return;
        };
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
            let (res, source) = if is_music && auth::signed_in() {
                match auth::music() {
                    Ok(p) => (Ok(p), HomeSource::Music),
                    Err(_) => (innertube::explore(channel_id), HomeSource::Anon),
                }
            } else {
                (innertube::explore(channel_id), HomeSource::Anon)
            };
            dispatch(move |state, _| {
                if let Some(tab) = state.tab_by_id_mut(tab_id) {
                    if tab.home.serial == serial {
                        tab.home.loading = false;
                        tab.home.loaded = true;
                        tab.home.loaded_route = Some(Route::Explore(idx));
                        tab.home.source = source;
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
        let Some(tab) = self.tab_by_id_mut(tab_id) else {
            return;
        };
        if tab.home.loading {
            return;
        }
        let Some(token) = tab.home.continuation.clone() else {
            return;
        };
        tab.home.loading = true;
        let serial = tab.home.serial;
        let source = tab.home.source;
        std::thread::spawn(move || {
            let res = match source {
                HomeSource::Music => {
                    auth::music_continue(&token).or_else(|_| innertube::browse_continue(&token))
                }
                HomeSource::Account => {
                    auth::browse_continue(&token).or_else(|_| innertube::browse_continue(&token))
                }
                HomeSource::Web => crate::api::web::browse_continue(&token)
                    .or_else(|_| innertube::browse_continue(&token)),
                HomeSource::Anon => innertube::browse_continue(&token),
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

    fn sync_watch_player(
        &mut self,
        tab_id: u64,
        video_id: String,
        playlist: Option<String>,
        start: Option<f64>,
    ) {
        let shared_pid = self.shared_player.id;
        let (pid, info, loading) = {
            let Some(tab) = self.tab_by_id_mut(tab_id) else {
                return;
            };
            let pid = tab.player.as_ref().map(|p| p.id).unwrap_or(shared_pid);
            (pid, tab.watch.info.clone(), tab.watch.loading)
        };
        if info.is_none() && !loading {
            self.load_watch(tab_id, video_id, playlist, start);
            return;
        }
        let video = if let Some(info) = &info {
            VideoItem {
                id: info.id.clone(),
                title: info.title.clone(),
                channel_name: info.channel.name.clone(),
                channel_id: (!info.channel.id.is_empty()).then_some(info.channel.id.clone()),
                channel_avatar: info.channel.avatar.clone(),
                thumbnail: innertube::default_thumb(&info.id),
                is_live: info.is_live,
                ..Default::default()
            }
        } else {
            let thumbnail = innertube::default_thumb(&video_id);
            VideoItem {
                id: video_id,
                thumbnail,
                ..Default::default()
            }
        };
        let settings = store::settings_snapshot();
        let effective_start = if settings.resume_playback && store::resume_position(&video.id).is_some() {
            None
        } else {
            start
        };
        if let Some(p) = self.player_by_id_mut(pid) {
            p.play(video, effective_start);
            if let Some(info) = &info {
                apply_watch_info_to_player(p, info, &settings);
            }
        }
    }

    pub fn load_watch(
        &mut self,
        tab_id: u64,
        video_id: String,
        playlist: Option<String>,
        start: Option<f64>,
    ) {
        let stub = VideoItem {
            id: video_id.clone(),
            thumbnail: innertube::default_thumb(&video_id),
            ..Default::default()
        };
        let pid = {
            let Some(tab) = self.tab_by_id_mut(tab_id) else {
                return;
            };
            tab.watch = WatchData {
                video_id: video_id.clone(),
                loading: true,
                liked: store::rating(&video_id) as i32,
                serial: tab.watch.serial + 1,
                ..Default::default()
            };
            tab.player
                .as_ref()
                .map(|p| p.id)
                .unwrap_or(self.shared_player.id)
        };
        let serial = self
            .tab_by_id_mut(tab_id)
            .map(|t| t.watch.serial)
            .unwrap_or(1);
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
                let settings = store::settings_snapshot();
                if let Some(p) = state.player_by_id_mut(pid) {
                    apply_watch_info_to_player(p, &info, &settings);
                }
                let comments_tok = info.comments_token.clone();
                let live_chat = info.live_chat.clone();
                let ch_id = info.channel.id.clone();
                let title = info.title.clone();
                let mut should_load_comments = false;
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
                        should_load_comments = !settings.hide_comments;
                    }
                }
                if should_load_comments {
                    if let Some(tok) = comments_tok {
                        state.load_comments(tab_id, tok, true);
                    }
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
        let Some(tab) = self.tab_by_id_mut(tab_id) else {
            return;
        };
        if !replace && tab.watch.comments_loading {
            return;
        }
        tab.watch.comments_loading = true;
        if replace {
            tab.watch.comments_serial += 1;
            tab.watch.replies.clear();
            tab.watch.replies_tokens.clear();
            tab.watch.replies_open.clear();
        }
        let serial = tab.watch.serial;
        let cserial = tab.watch.comments_serial;
        std::thread::spawn(move || {
            let res = if auth::signed_in() {
                innertube::account_comments(&token).or_else(|_| innertube::comments(&token))
            } else {
                innertube::comments(&token)
            };
            dispatch(move |state, _| {
                if let Some(tab) = state.tab_by_id_mut(tab_id) {
                    if tab.watch.serial == serial && tab.watch.comments_serial == cserial {
                        tab.watch.comments_loading = false;
                        if let Ok(page) = res {
                            if page.sort_top_token.is_some() {
                                tab.watch.sort_top_token = page.sort_top_token;
                            }
                            if page.sort_new_token.is_some() {
                                tab.watch.sort_new_token = page.sort_new_token;
                            }
                            if page.create_params.is_some() {
                                tab.watch.comment_create_params = page.create_params;
                            }
                            if page.account.is_some() {
                                tab.watch.comment_account = page.account;
                            }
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
        let (serial, cserial) = self
            .tab_by_id_mut(tab_id)
            .map(|t| (t.watch.serial, t.watch.comments_serial))
            .unwrap_or((0, 0));
        std::thread::spawn(move || {
            let res = if auth::signed_in() {
                innertube::account_comments(&token).or_else(|_| innertube::comments(&token))
            } else {
                innertube::comments(&token)
            };
            if let Ok(page) = res {
                dispatch(move |state, _| {
                    if let Some(tab) = state.tab_by_id_mut(tab_id) {
                        if tab.watch.serial == serial && tab.watch.comments_serial == cserial {
                            tab.watch
                                .replies
                                .entry(comment_id.clone())
                                .or_default()
                                .extend(page.comments);
                            tab.watch
                                .replies_tokens
                                .insert(comment_id.clone(), page.continuation);
                            tab.watch.replies_open.insert(comment_id);
                        }
                    }
                });
            }
        });
    }

    pub fn poll_live_chat(&mut self, tab_id: u64) {
        let Some(tab) = self.tab_by_id_mut(tab_id) else {
            return;
        };
        let Some(tok) = tab.watch.chat_token.clone() else {
            return;
        };
        tab.watch.chat_next_poll = None;
        let serial = tab.watch.serial;
        std::thread::spawn(move || {
            let res = innertube::live_chat(&tok);
            dispatch(move |state, _| {
                if let Some(tab) = state.tab_by_id_mut(tab_id) {
                    if tab.watch.serial == serial {
                        match res {
                            Ok(batch) => {
                                tab.watch.chat_error = None;
                                for msg in batch.messages {
                                    if msg.id.is_empty() || tab.watch.chat_seen.insert(msg.id.clone()) {
                                        tab.watch.chat_messages.push(msg);
                                    }
                                }
                                if tab.watch.chat_messages.len() > 200 {
                                    let drop_n = tab.watch.chat_messages.len() - 200;
                                    for removed in tab.watch.chat_messages.drain(0..drop_n) {
                                        if !removed.id.is_empty() {
                                            tab.watch.chat_seen.remove(&removed.id);
                                        }
                                    }
                                }
                                tab.watch.chat_token = batch.next;
                                let delay = batch.timeout_ms.clamp(2000, 15000);
                                tab.watch.chat_next_poll =
                                    Some(Instant::now() + Duration::from_millis(delay));
                            }
                            Err(_) => {
                                tab.watch.chat_error = Some(t("Reconnecting chat...").into());
                                tab.watch.chat_next_poll =
                                    Some(Instant::now() + Duration::from_secs(6));
                            }
                        }
                    }
                }
            });
        });
    }

    pub fn load_shorts(&mut self, tab_id: u64, seed: Option<String>) {
        let Some(tab) = self.tab_by_id_mut(tab_id) else {
            return;
        };
        tab.shorts.loading = true;
        tab.shorts.error = None;
        tab.shorts.seed = seed.clone();
        tab.shorts.serial += 1;
        let serial = tab.shorts.serial;
        let token = tab.shorts.token.clone();
        let pid = tab
            .player
            .as_ref()
            .map(|p| p.id)
            .unwrap_or(self.shared_player.id);
        std::thread::spawn(move || {
            let res = innertube::shorts_feed(token.as_deref(), seed.as_deref());
            dispatch(move |state, _| {
                let mut need_more = false;
                let first_video = match res {
                    Ok((items, next)) => {
                        let filtered = filter_videos(items);
                        if let Some(tab) = state.tab_by_id_mut(tab_id) {
                            if tab.shorts.serial == serial {
                                tab.shorts.loading = false;
                                let was_empty = tab.shorts.items.is_empty();
                                innertube::append_unique_videos(&mut tab.shorts.items, filtered);
                                tab.shorts.token = next;
                                need_more = tab.shorts.items.len() <= 3 && tab.shorts.token.is_some();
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
                    if let Some(p) = state.player_by_id_mut(pid) {
                        p.play(v, None);
                    }
                    state.enrich_short(tab_id);
                }
                if need_more {
                    state.load_shorts(tab_id, None);
                }
            });
        });
    }

    pub fn enrich_short(&mut self, tab_id: u64) {
        let quality = self.player().quality;
        let audio_only = self.player().audio_only;
        let Some(tab) = self.tab_by_id_mut(tab_id) else {
            return;
        };
        let idx = tab.shorts.index;
        let upcoming: Vec<VideoItem> = tab.shorts.items.iter().skip(idx).take(4).cloned().collect();
        if !upcoming.is_empty() {
            crate::player::shorts_preload::update(&upcoming, quality, audio_only, true);
        }
        let Some(cur) = tab.shorts.items.get(idx).cloned() else {
            return;
        };
        tab.shorts.liked = store::rating(&cur.id) as i32;
        if !cur.title.is_empty() && !cur.channel_name.is_empty() && tab.shorts.comments_token.is_some() {
            return;
        }
        let vid = cur.id.clone();
        let serial = tab.shorts.serial;
        std::thread::spawn(move || {
            if let Ok(info) = innertube::watch_next(&vid, None) {
                dispatch(move |state, _| {
                    if let Some(tab) = state.tab_by_id_mut(tab_id) {
                        if tab.shorts.serial == serial {
                            if let Some(item) = tab.shorts.items.iter_mut().find(|v| v.id == vid) {
                                if !info.title.is_empty() {
                                    item.title = info.title.clone();
                                }
                                if !info.channel.name.is_empty() {
                                    item.channel_name = info.channel.name.clone();
                                }
                                if !info.channel.id.is_empty() {
                                    item.channel_id = Some(info.channel.id.clone());
                                }
                                if info.channel.avatar.is_some() {
                                    item.channel_avatar = info.channel.avatar.clone();
                                }
                                if !info.views_text.is_empty() {
                                    item.views_text = Some(info.views_text.clone());
                                }
                            }
                            if tab
                                .shorts
                                .items
                                .get(tab.shorts.index)
                                .is_some_and(|v| v.id == vid)
                            {
                                tab.shorts.comments_token = info.comments_token;
                            }
                        }
                    }
                });
            }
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
        if !crate::incognito::active() {
            store::search_history_add(&query);
        }
        let Some(tab) = self.tab_by_id_mut(tab_id) else {
            return;
        };
        tab.search.query = query.clone();
        tab.search.loading = true;
        tab.search.error = None;
        tab.search.seen_tokens.clear();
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
                            Err(e) => {
                                tab.search.error = Some(super::friendly_error(&e.to_string()))
                            }
                        }
                    }
                }
            });
        });
    }

    pub fn load_search_more(&mut self, tab_id: u64) {
        let Some(tab) = self.tab_by_id_mut(tab_id) else {
            return;
        };
        if tab.search.loading {
            return;
        }
        let Some(token) = tab.search.continuation.clone() else {
            return;
        };
        if !tab.search.seen_tokens.insert(token.clone()) {
            tab.search.continuation = None;
            return;
        }
        tab.search.loading = true;
        let serial = tab.search.serial;
        std::thread::spawn(move || {
            let res = innertube::search_continue(&token);
            dispatch(move |state, _| {
                if let Some(tab) = state.tab_by_id_mut(tab_id) {
                    if tab.search.serial == serial {
                        tab.search.loading = false;
                        if let Ok(page) = res {
                            let existing_vids: HashSet<String> = tab
                                .search
                                .items
                                .iter()
                                .filter_map(|i| i.as_video().map(|v| v.id.clone()))
                                .collect();
                            for item in filter_items(page.items) {
                                if let Item::Video(ref v) = item {
                                    if existing_vids.contains(&v.id) {
                                        continue;
                                    }
                                }
                                tab.search.items.push(item);
                            }
                            tab.search.continuation = page
                                .continuation
                                .filter(|tok| !tab.search.seen_tokens.contains(tok));
                        }
                    }
                }
            });
        });
    }

    pub fn load_subscriptions(&mut self, tab_id: u64, force_refresh: bool) {
        let Some(tab) = self.tab_by_id_mut(tab_id) else {
            return;
        };
        let profile = tab.subs.selected_profile;
        let channel_filter: Option<Vec<String>> = profile.and_then(|pid| {
            store::profiles()
                .into_iter()
                .find(|p| p.id == pid)
                .map(|p| p.channels)
        });
        if !force_refresh {
            let (cached, oldest) = crate::feed::cached_feed(channel_filter.as_deref());
            let fresh = oldest
                .map(|ts| crate::api::json::now().saturating_sub(ts) < 1800)
                .unwrap_or(false);
            if !cached.is_empty() {
                tab.subs.videos = filter_videos(cached);
                tab.subs.loaded = true;
                if fresh {
                    return;
                }
            }
        }
        tab.subs.refreshing = true;
        tab.subs.progress = (0, 0);
        tab.subs.serial += 1;
        let serial = tab.subs.serial;
        std::thread::spawn(move || {
            if auth::signed_in() && profile.is_none() {
                if let Ok((mut vids, _)) = auth::subscriptions_videos(4) {
                    crate::feed::sort_feed(&mut vids);
                    dispatch(move |state, _| {
                        if let Some(tab) = state.tab_by_id_mut(tab_id) {
                            if tab.subs.serial == serial {
                                tab.subs.videos = filter_videos(vids);
                                tab.subs.refreshing = false;
                                tab.subs.progress = (0, 0);
                                tab.subs.loaded = true;
                            }
                        }
                    });
                    return;
                }
            }
            let (vids, _) = crate::feed::refresh(channel_filter, move |done, total| {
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
                        tab.subs.progress = (0, 0);
                        tab.subs.loaded = true;
                    }
                }
            });
        });
    }

    pub fn load_channel(&mut self, tab_id: u64, channel_id: String, tab_params: Option<String>) {
        let Some(tab) = self.tab_by_id_mut(tab_id) else {
            return;
        };
        if tab.channel.id != channel_id {
            tab.channel.active_tab = 0;
            tab.channel.desc_expanded = false;
            tab.channel.page = None;
            tab.channel.search_active = false;
            tab.channel.search_items.clear();
            tab.channel.search_edit = TextEdit::new("");
        }
        tab.channel.id = channel_id.clone();
        tab.channel.loading = true;
        tab.channel.error = None;
        tab.channel.serial += 1;
        let serial = tab.channel.serial;
        let ch_for_filter = channel_id.clone();
        std::thread::spawn(move || {
            let res = innertube::channel(&channel_id, tab_params.as_deref());
            dispatch(move |state, _| {
                if let Some(tab) = state.tab_by_id_mut(tab_id) {
                    if tab.channel.serial == serial {
                        tab.channel.loading = false;
                        match res {
                            Ok(mut page) => {
                                tab.title = page.info.name.clone();
                                backfill_channel_items(&mut page.page.items, &page.info);
                                page.page.items =
                                    filter_items_for_channel(page.page.items, &ch_for_filter);
                                tab.channel.page = Some(page);
                            }
                            Err(e) => {
                                tab.channel.error = Some(super::friendly_error(&e.to_string()))
                            }
                        }
                    }
                }
            });
        });
    }

    pub fn load_remote_playlist(&mut self, tab_id: u64, playlist_id: String) {
        let Some(tab) = self.tab_by_id_mut(tab_id) else {
            return;
        };
        tab.playlist = PlaylistData {
            key: format!("yt:{playlist_id}"),
            loading: true,
            serial: tab.playlist.serial + 1,
            ..Default::default()
        };
        let serial = tab.playlist.serial;
        std::thread::spawn(move || {
            let (res, authed) = if auth::signed_in() {
                match auth::playlist(&playlist_id) {
                    Ok(p) => (Ok(p), true),
                    Err(_) => (innertube::playlist(&playlist_id), false),
                }
            } else {
                (innertube::playlist(&playlist_id), false)
            };
            dispatch(move |state, _| {
                if let Some(tab) = state.tab_by_id_mut(tab_id) {
                    if tab.playlist.serial == serial {
                        tab.playlist.loading = false;
                        tab.playlist.authed = authed;
                        match res {
                            Ok(p) => {
                                tab.title = p.info.title.clone();
                                tab.playlist.title = p.info.title;
                                tab.playlist.description = p.description;
                                tab.playlist.author = p.info.channel_name;
                                tab.playlist.videos = p.videos;
                                tab.playlist.pager = Some(PlaylistPager::new(
                                    p.continuation,
                                    innertube::MAX_PLAYLIST_PAGES,
                                ));
                            }
                            Err(e) => {
                                tab.playlist.error = Some(super::friendly_error(&e.to_string()))
                            }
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
                title: name.clone(),
                description: None,
                author: None,
                videos,
                pager: None,
                authed: false,
                local_id: Some(playlist_id),
                renaming: false,
                rename_edit: TextEdit::new(&name),
                loading: false,
                error: None,
                serial: tab.playlist.serial + 1,
            };
        }
    }

    pub fn load_library_remote(&mut self, tab_id: u64) {
        if let Some(tab) = self.tab_by_id_mut(tab_id) {
            tab.library.remote_loading = true;
            tab.library.remote_error = None;
        }
        std::thread::spawn(move || {
            let res = auth::my_playlists();
            dispatch(move |state, _| {
                if let Some(tab) = state.tab_by_id_mut(tab_id) {
                    tab.library.remote_loading = false;
                    tab.library.remote_loaded = true;
                    match res {
                        Ok(pls) => tab.library.remote_playlists = pls,
                        Err(e) => {
                            tab.library.remote_error = Some(super::friendly_error(&e.to_string()))
                        }
                    }
                }
            });
        });
    }

    pub fn fetch_search_suggestions(&mut self) {
        self.search_selected = None;
        if crate::incognito::active() {
            self.search_suggestions.clear();
            self.search_suggest_due = None;
            return;
        }
        let q = self.search_edit.text.trim().to_string();
        if q.is_empty() {
            self.search_seq += 1;
            self.search_suggest_due = None;
            self.search_suggestions = store::search_history("", 8);
            return;
        }
        if q.starts_with("http://") || q.starts_with("https://") {
            self.search_suggestions.clear();
            self.search_suggest_due = None;
            return;
        }
        self.search_suggestions = store::search_history(&q, 4);
        self.search_suggest_due = Some(Instant::now() + Duration::from_millis(150));
    }

    pub fn fire_search_suggestions(&mut self) {
        self.search_suggest_due = None;
        if crate::incognito::active() {
            return;
        }
        let q = self.search_edit.text.trim().to_string();
        if q.is_empty() || q.starts_with("http://") || q.starts_with("https://") {
            return;
        }
        self.search_seq += 1;
        let seq = self.search_seq;
        std::thread::spawn(move || {
            let remote = innertube::suggestions(&q).unwrap_or_default();
            dispatch(move |state, _| {
                if state.search_seq == seq {
                    let mut merged = store::search_history(&q, 4);
                    let mut seen: HashSet<String> =
                        merged.iter().map(|s| s.to_lowercase()).collect();
                    for item in remote {
                        if seen.insert(item.to_lowercase()) {
                            merged.push(item);
                        }
                        if merged.len() >= 8 {
                            break;
                        }
                    }
                    state.search_suggestions = merged;
                }
            });
        });
    }

    pub fn start_device_sign_in(&mut self) {
        if self.auth_polling {
            return;
        }
        self.auth_polling = true;
        self.auth_cancel.store(false, Ordering::SeqCst);
        let cancel = self.auth_cancel.clone();
        std::thread::spawn(move || match auth::start_login() {
            Ok(dc) => {
                let _ = open::that(dc.sign_in_url().as_str());
                let dc_poll = dc.clone();
                dispatch(move |state, _| {
                    state.modal = Some(Modal::AuthDevice(dc));
                });
                let deadline = Instant::now() + Duration::from_secs(dc_poll.expires_in.max(60));
                loop {
                    if Instant::now() >= deadline {
                        dispatch(|state, _| {
                            state.auth_polling = false;
                            state.modal = None;
                            state.push_toast(t("Sign-in code expired"));
                        });
                        break;
                    }
                    let wait = dc_poll.interval.max(5);
                    for _ in 0..(wait * 2) {
                        if cancel.load(Ordering::SeqCst) {
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(500));
                    }
                    if cancel.load(Ordering::SeqCst) {
                        return;
                    }
                    match auth::poll_login(&dc_poll) {
                        Ok(auth::PollResult::Pending) => continue,
                        Ok(auth::PollResult::SlowDown) => {
                            for _ in 0..10 {
                                if cancel.load(Ordering::SeqCst) {
                                    return;
                                }
                                std::thread::sleep(Duration::from_millis(500));
                            }
                            continue;
                        }
                        Ok(auth::PollResult::Approved(grant)) => {
                            if cancel.load(Ordering::SeqCst) {
                                return;
                            }
                            let acc = grant.activate();
                            let _ = auth::sync_subscriptions();
                            let _ = auth::sync_search_history();
                            dispatch(move |state, _| {
                                state.auth_polling = false;
                                state.modal = None;
                                state.after_account_change();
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

pub fn backfill_channel_items(items: &mut [Item], info: &ChannelItem) {
    for item in items {
        if let Item::Video(v) = item {
            if v.channel_name.is_empty() {
                v.channel_name = info.name.clone();
            }
            if v.channel_id.is_none() {
                v.channel_id = Some(info.id.clone());
            }
            if v.channel_avatar.is_none() {
                v.channel_avatar = info.avatar.clone();
            }
        }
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
    let s = store::settings_snapshot();
    let watched = if s.hide_watched_in_feed {
        Some(store::watched_ids())
    } else {
        None
    };
    items
        .into_iter()
        .filter(|item| match item {
            Item::Video(v) => {
                if store::is_filtered(v, &s) {
                    return false;
                }
                if let Some(w) = &watched {
                    if w.contains(&v.id) {
                        return false;
                    }
                }
                true
            }
            Item::Channel(c) => !store::is_blocked_channel(&c.id, &s),
            Item::Playlist(_) => true,
        })
        .collect()
}

pub fn filter_items_for_channel(items: Vec<Item>, visited_channel_id: &str) -> Vec<Item> {
    let s = store::settings_snapshot();
    let watched = if s.hide_watched_in_feed {
        Some(store::watched_ids())
    } else {
        None
    };
    items
        .into_iter()
        .filter(|item| match item {
            Item::Video(v) => {
                let own = v.channel_id.as_deref() == Some(visited_channel_id);
                if !own && store::is_filtered(v, &s) {
                    return false;
                }
                if own {
                    if s.hide_shorts && v.is_short {
                        return false;
                    }
                    if s.hide_members_only && v.is_members_only {
                        return false;
                    }
                    if s.hide_live && v.is_live {
                        return false;
                    }
                }
                if let Some(w) = &watched {
                    if w.contains(&v.id) {
                        return false;
                    }
                }
                true
            }
            Item::Channel(c) => {
                c.id == visited_channel_id || !store::is_blocked_channel(&c.id, &s)
            }
            Item::Playlist(_) => true,
        })
        .collect()
}

fn apply_watch_info_to_player(p: &mut Player, info: &WatchInfo, settings: &store::Settings) {
    let Some(v) = &mut p.video else {
        return;
    };
    if v.id != info.id {
        return;
    }
    v.title = info.title.clone();
    v.channel_name = info.channel.name.clone();
    v.channel_id = (!info.channel.id.is_empty()).then_some(info.channel.id.clone());
    v.channel_avatar = info.channel.avatar.clone();
    v.is_live = info.is_live;
    store::history_fill_details(v);
    p.apply_channel_id((!info.channel.id.is_empty()).then(|| info.channel.id.clone()));
    p.chapters = if info.chapters.is_empty() {
        innertube::chapters_from_description(&info.description)
    } else {
        info.chapters.clone()
    };
    p.heatmap = info.heatmap.clone();
    p.autoplay_next = info
        .related
        .iter()
        .filter_map(|i| i.as_video())
        .find(|rv| !store::is_filtered(rv, settings))
        .cloned();
    if let Some(wpl) = &info.playlist {
        p.merge_playlist_window(wpl.items.clone(), &info.id);
    }
}
