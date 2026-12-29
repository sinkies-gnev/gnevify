//! gnevify — музыкальный плеер (SoundCloud): плейлисты, микс по тональностям,
//! 10-полосный эквалайзер, нормализация громкости, кроссфейд.

// Launch as a GUI from Explorer while keeping the debug console.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod artwork;
mod dsp;
mod discovery;
mod recommendations;
mod shuffle;
mod meta;
mod player;
mod playlist_file;
mod sc;
mod symph;
mod track;
mod wave;
#[cfg(windows)]
mod media_keys;
mod yandex;
mod spotify;
#[cfg(windows)]
mod vk;
#[cfg(windows)]
mod updates;

use eframe::egui;
use egui::{Align2, Color32, FontId, Id, Layout, Margin, Mesh, Pos2, Rect, RichText, Rounding, Sense, Shape, Stroke, Vec2};
use player::{Player, PlayerEvent};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};
use track::{Source, Track};

// ---------- палитра ----------
const BG: Color32 = Color32::from_gray(10);
const CANVAS_TOP: Color32 = Color32::from_gray(15);
const CARD: Color32 = Color32::from_gray(22);
const CARD_H: Color32 = Color32::from_gray(33);
// Монохромные акценты (имена сохранены, чтобы не править все вызовы).
const GREEN: Color32 = Color32::from_gray(235); // ACCENT: почти белый
const GREEN_B: Color32 = Color32::from_gray(255); // яркий акцент
const GREEN_D: Color32 = Color32::from_gray(120); // тусклый акцент
const TEAL: Color32 = Color32::from_gray(172); // средний серый
const TEXT: Color32 = Color32::from_gray(242);
const SUBTLE: Color32 = Color32::from_gray(165);
const RED: Color32 = Color32::from_gray(216);

/// Иконки Material Design Icons (шрифт assets/mdi.ttf).
mod ic {
    pub const PLAY: &str = "\u{F040A}";
    pub const PAUSE: &str = "\u{F03E4}";
    pub const NEXT: &str = "\u{F04AD}";
    pub const PREV: &str = "\u{F04AE}";
    pub const HEART: &str = "\u{F02D1}";
    pub const HEART_O: &str = "\u{F02D5}";
    pub const MAGNIFY: &str = "\u{F0349}";
    pub const COG: &str = "\u{F0493}";
    pub const TUNE: &str = "\u{F066A}";
    pub const VOL_HIGH: &str = "\u{F057E}";
    pub const VOL_MUTE: &str = "\u{F075F}";
    pub const PLUS: &str = "\u{F0415}";
    pub const CLOSE: &str = "\u{F0156}";
    pub const IMPORT: &str = "\u{F01DA}";
    pub const REFRESH: &str = "\u{F0450}";
    pub const MUSIC: &str = "\u{F0387}";
    pub const INFO: &str = "\u{F02FD}";
    pub const ALERT: &str = "\u{F0028}";
    pub const CHECK: &str = "\u{F012C}";
    pub const QUEUE: &str = "\u{F0CB9}";
    pub const WAVEFORM: &str = "\u{F147D}";
}

fn app_icon() -> egui::IconData {
    egui::IconData { rgba: include_bytes!("assets/gnevify.rgba").to_vec(), width: 256, height: 256 }
}

const ABOUT_DEVELOPERS: [(&str, &str); 2] = [
    ("sinkies", "https://t.me/gnevmods"),
    ("evrash", "https://t.me/pcuxokud"),
];

const MDI_FONT: &[u8] = include_bytes!("assets/mdi.ttf");

fn icon_id(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name("icons".into()))
}

fn gray_alpha(gray: u8, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(gray, gray, gray, alpha)
}
fn line() -> Color32 {
    gray_alpha(255, 14)
}

// ---------- конфиг ----------

pub fn config_dir() -> std::path::PathBuf {
    if let Some(path) = std::env::var_os("GNEVIFY_DATA_DIR").filter(|p| !p.is_empty()) {
        return std::path::PathBuf::from(path);
    }
    dirs::config_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("eurosound")
}

#[derive(serde::Serialize, serde::Deserialize, Clone)]
pub struct EqCfg {
    pub enabled: bool,
    pub preamp_db: f32,
    pub gains: [f32; 10],
}

impl Default for EqCfg {
    fn default() -> Self {
        Self { enabled: false, preamp_db: 0.0, gains: [0.0; 10] }
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone)]
pub struct Playlist {
    pub id: u64,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artwork: Option<String>,
    pub tracks: Vec<Track>,
}

#[derive(serde::Serialize, serde::Deserialize, Clone)]
struct Config {
    #[serde(default)]
    volume: f32,
    #[serde(default)]
    liked: Vec<Track>,
    #[serde(default)]
    playlists: Vec<Playlist>,
    #[serde(default)]
    eq: EqCfg,
    #[serde(default = "normalization_default")]
    normalize: bool,
    #[serde(default)]
    crossfade: f32,
    #[serde(default)]
    mix: bool,
    #[serde(default)]
    shuffle: shuffle::Mode,
}

fn normalization_default() -> bool { true }

impl Default for Config {
    fn default() -> Self {
        Self {
            volume: 0.8,
            liked: vec![],
            playlists: vec![],
            eq: EqCfg::default(),
            normalize: true,
            crossfade: 6.0,
            mix: false,
            shuffle: shuffle::Mode::Off,
        }
    }
}

impl Config {
    fn path() -> std::path::PathBuf {
        config_dir().join("config.json")
    }
    fn load() -> Self {
        // миграция: старые конфиги могли содержать VK-треки и токен —
        // читаем как raw JSON и оставляем только SoundCloud
        let raw: Option<serde_json::Value> = std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok());
        match raw {
            Some(mut v) => {
                if let Some(obj) = v.as_object_mut() {
                    obj.remove("token");
                    if let Some(liked) = obj.get_mut("liked").and_then(|l| l.as_array_mut()) {
                        liked.retain(|t| t.get("source").and_then(|s| s.as_str()) == Some("Sc"));
                    }
                }
                let mut c: Config = serde_json::from_value(v).unwrap_or_default();
                // mute не храним: тишина при старте выглядит как «нет звука»
                if !(0.005..=1.0).contains(&c.volume) {
                    c.volume = 0.8;
                }
                c
            }
            None => Config::default(),
        }
    }
    fn save(&self) -> Result<(), String> {
        let path = Self::path();
        if let Some(dir) = path.parent() { std::fs::create_dir_all(dir).map_err(|e| e.to_string())?; }
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        let temp = path.with_extension("json.tmp");
        std::fs::write(&temp, bytes).map_err(|e| e.to_string())?;
        std::fs::rename(&temp, &path).map_err(|e| e.to_string())
    }
    fn effective_sc_id(&self) -> String {
        // Portable builds can reuse this installation's public catalog identifier.
        std::env::var("GNEVIFY_SC_CLIENT_ID").ok()
            .filter(|id| !id.trim().is_empty())
            .or_else(|| (!sc::DEFAULT_CLIENT_ID.is_empty()).then(|| sc::DEFAULT_CLIENT_ID.to_owned()))
            .or_else(|| self.liked.iter().rev()
                .chain(self.playlists.iter().rev().flat_map(|list| list.tracks.iter().rev()))
                .filter_map(|t| t.sc.as_ref())
                .map(|sc| sc.client_id.trim())
                .find(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric()))
                .map(str::to_owned))
            .unwrap_or_default()
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
enum SearchTab { #[default] Tracks, Playlists }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum View {
    Wave,
    Search,
    Liked,
    Playlist(u64),
    SoundCloudPage,
    Daily,
    About,
}

enum SearchData { Tracks(Vec<Track>), Playlists(Vec<discovery::PlaylistSummary>) }

#[derive(Clone)]
enum RemoteTarget { Playlist(i64), Author(Box<Track>) }

struct OnlineImport {
    title: String,
    tracks: Vec<Track>,
    skipped: usize,
    unread: usize,
}

impl From<(String, Vec<Track>, usize)> for OnlineImport {
    fn from((title, tracks, skipped): (String, Vec<Track>, usize)) -> Self {
        Self { title, tracks, skipped, unread: 0 }
    }
}

enum ApiMsg {
    SearchResult(u64, Result<SearchData, String>),
    RemoteResult(u64, Result<discovery::RemotePage, String>),
    ExternalImportResult(Result<OnlineImport, String>),
    WaveResult(u64, Result<(Vec<Track>, bool), String>),
    SmartResult(u64, Vec<Track>),
    DailyResult(Result<recommendations::Daily, String>),
    TrackRefreshed(u64, Result<Box<Track>, String>),
}

/// Всплывающее уведомление.
struct Toast {
    text: String,
    since: Instant,
    ok: bool,
}

/// Эффект появления экрана.
struct Fx {
    alpha: f32,
}

struct MusicApp {
    api_tx: Sender<ApiMsg>,
    api_rx: Receiver<ApiMsg>,
    sc_http: reqwest::blocking::Client,

    config: Config,
    player: Player,
    queue_base: Vec<Track>,
    queue_auto: bool,
    smart_ids: std::collections::HashSet<i64>,
    smart_request: u64,
    smart_loading: bool,
    smart_anchor: Option<wave::Seed>,
    smart_retry: Option<Instant>,
    smart_misses: u8,
    daily: Option<recommendations::Daily>,
    daily_selected: Option<usize>,
    daily_loading: bool,
    daily_error: Option<String>,
    fail_count: u32,
    refreshed_epoch: Option<u64>,

    view: View,
    view_changed: Instant,
    search_query: String,
    search_tab: SearchTab,
    search_request: u64,
    last_search: Option<String>,
    remote_page: Option<discovery::RemotePage>,
    remote_target: Option<RemoteTarget>,
    remote_request: u64,
    remote_error: Option<String>,
    playlist_results: Vec<discovery::PlaylistSummary>,
    remote_back: View,
    search_results: Vec<Track>,
    wave_list: Vec<Track>,
    history: wave::History,
    listen: wave::ListenSession,
    recent_wave: std::collections::VecDeque<i64>,
    wave_request: u64,
    wave_personalized: bool,
    wave_error: Option<String>,
    wave_active: bool,
    wave_loading: bool,
    wave_started: Instant,
    wave_retry: wave::Refill,
    wave_batch: usize,
    loading: bool,
    api_error: Option<String>,

    /// Режим «Микс»: выстраивает очередь по тональностям/BPM.
    settings_open: bool,
    eq_open: bool,
    /// Snapshot of the clicked track, independent of the current screen or queue.
    add_menu: Option<(Track, Pos2)>,
    covers: artwork::Covers,
    queue_open: bool,
    /// Кадр открытия меню (чтобы клик открытия его не закрывал).
    add_menu_frame: u64,

    toast: Option<Toast>,
    pending_delete: Option<u64>,
    import_open: bool,
    import_url: String,
    import_busy: bool,
    import_error: Option<String>,
    media_keys: Option<std::sync::mpsc::Receiver<u32>>,
    volume_before_mute: f32,
    art: Option<(egui::TextureHandle, egui::TextureHandle)>,
    intro_started: Option<f64>,
    #[cfg(windows)]
    updates: updates::UpdateDialog,
    start: Instant,
}

impl MusicApp {
    fn new() -> Self {
        let (api_tx, api_rx) = mpsc::channel();
        let config = Config::load();
        let volume = config.volume;
        let mut player = Player::new();
        player.set_volume(config.volume);
        player.set_normalize(config.normalize);
        player.set_soundcloud_id(config.effective_sc_id());
        player.crossfade = config.crossfade.clamp(0.0, 12.0);
        player.mix = config.mix;
        player.eq = std::sync::Arc::new(crate::dsp::EqState::new(
            config.eq.enabled,
            config.eq.preamp_db,
            config.eq.gains,
        ));
        let sc_http = reqwest::blocking::Client::builder()
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/131.0 Safari/537.36")
            .timeout(Duration::from_secs(90))
            .build()
            .expect("http-клиент");
        Self {
            api_tx,
            api_rx,
            sc_http,
            config,
            player,
            queue_base: Vec::new(),
            queue_auto: false,
            smart_ids: Default::default(),
            smart_request: 0,
            smart_loading: false,
            smart_anchor: None,
            smart_retry: None,
            smart_misses: 0,
            daily: recommendations::Daily::load(),
            daily_selected: None,
            daily_loading: false,
            daily_error: None,
            fail_count: 0,
            refreshed_epoch: None,
            view: View::Wave,
            view_changed: Instant::now(),
            search_query: String::new(),
            search_tab: SearchTab::default(),
            search_request: 0,
            last_search: None,
            remote_page: None,
            remote_target: None,
            remote_request: 0,
            remote_error: None,
            playlist_results: Vec::new(),
            remote_back: View::Search,
            search_results: vec![],
            wave_list: vec![],
            history: wave::History::load(),
            listen: wave::ListenSession::default(),
            recent_wave: std::collections::VecDeque::new(),
            wave_request: 0,
            wave_personalized: false,
            wave_error: None,
            wave_active: false,
            wave_loading: false,
            wave_started: Instant::now(),
            wave_retry: wave::Refill::default(),
            wave_batch: 0,
            loading: false,
            api_error: None,
            settings_open: false,
            eq_open: false,
            add_menu: None,
            covers: artwork::Covers::new(),
            queue_open: false,
            add_menu_frame: 0,
            toast: None,
            pending_delete: None,
            import_open: false,
            import_url: String::new(),
            import_busy: false,
            import_error: None,
            media_keys: None,
            volume_before_mute: volume,
            art: None,
            intro_started: None,
            #[cfg(windows)]
            updates: updates::UpdateDialog::default(),
            start: Instant::now(),
        }
    }

    fn set_view(&mut self, v: View) {
        if self.view != v {
            self.view_changed = Instant::now();
        }
        self.view = v;
        if v==View::Daily && self.daily.as_ref().is_none_or(|d| d.day!=recommendations::day()) && self.daily_error.is_none() {
            self.load_daily();
        }
    }

    fn push_toast(&mut self, text: &str, ok: bool) {
        self.toast = Some(Toast { text: text.into(), since: Instant::now(), ok });
    }

    // ---------- плейлисты ----------

    fn playlist(&self, id: u64) -> Option<&Playlist> {
        self.config.playlists.iter().find(|p| p.id == id)
    }

    fn available_playlist_id(&self) -> u64 {
        let mut id = current_millis();
        while self.playlist(id).is_some() { id += 1; }
        id
    }

    fn create_playlist(&mut self, name: &str) -> u64 {
        let id = self.available_playlist_id();
        let name = if name.trim().is_empty() { "Новый плейлист".to_string() } else { name.trim().to_string() };
        self.config.playlists.push(Playlist { id, name: name.clone(), artwork: None, tracks: vec![] });
        self.save_config();
        self.push_toast(&format!("Плейлист «{}» создан", name), true);
        id
    }

    fn delete_playlist(&mut self, id: u64) {
        let Some(index) = self.config.playlists.iter().position(|p| p.id == id) else { return; };
        let removed = self.config.playlists.remove(index);
        if let Err(error) = self.try_save_config() {
            self.config.playlists.insert(index, removed);
            self.push_toast(&format!("Не удалось удалить плейлист: {error}"), false);
            return;
        }
        if self.view == View::Playlist(id) { self.set_view(View::Wave); }
        self.push_toast("Плейлист удалён", true);
    }

    fn draw_delete_confirmation(&mut self, ctx: &egui::Context) {
        let Some(id) = self.pending_delete else { return; };
        let Some(playlist) = self.playlist(id) else { self.pending_delete = None; return; };
        let name = playlist.name.clone();
        let mut open = true;
        let mut confirm = false;
        let mut cancel = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        egui::Window::new("Удаление плейлиста").id(Id::new("delete_playlist_dialog"))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO).order(egui::Order::Foreground)
            .resizable(false).collapsible(false).open(&mut open).show(ctx, |ui| {
                ui.set_max_width(360.0);
                ui.label(format!("Удалить «{name}» из медиатеки?"));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    cancel |= ui.button("Отмена").clicked();
                    confirm = ui.button("Удалить плейлист").clicked();
                });
            });
        if confirm || cancel || !open { self.pending_delete = None; }
        if confirm { self.delete_playlist(id); }
    }

    fn import_playlist(&mut self) {
        let Some(path) = rfd::FileDialog::new().set_title("Импорт плейлиста gnevify")
            .add_filter("Плейлист gnevify", &["json"]).pick_file() else { return; };
        match playlist_file::read(&path) {
            Ok(playlist) => self.store_imported_playlist(playlist.name, playlist.tracks, 0, playlist.artwork),
            Err(error) => self.push_toast(&error, false),
        }
    }

    fn store_imported_playlist(&mut self, name: String, tracks: Vec<Track>, skipped: usize, artwork: Option<String>) {
        self.store_imported_playlist_with_counts(name, tracks, skipped, 0, artwork);
    }

    fn store_imported_playlist_with_counts(&mut self, name: String, tracks: Vec<Track>, skipped: usize, unread: usize, artwork: Option<String>) {
        let id = self.available_playlist_id();
        let mut message = format!("«{name}» сохранён · {} треков", tracks.len());
        if skipped > 0 { message.push_str(&format!(" · не найдено: {skipped}")); }
        if unread > 0 { message.push_str(&format!(" · не прочитано: {unread}")); }
        self.config.playlists.push(Playlist { id, name, artwork, tracks });
        if let Err(error) = self.try_save_config() {
            self.config.playlists.pop();
            self.push_toast(&format!("Не удалось сохранить плейлист: {error}"), false);
            return;
        }
        self.set_view(View::Playlist(id));
        self.push_toast(&message, true);
    }

    fn draw_import(&mut self, ctx: &egui::Context) {
        if !self.import_open { return; }
        let mut open = true;
        let mut json = false;
        let mut online = false;
        egui::Window::new("Импорт плейлиста").id(Id::new("playlist_import_dialog"))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO).order(egui::Order::Foreground)
            .resizable(false).collapsible(false).open(&mut open).show(ctx, |ui| {
                ui.set_width(410.0);
                ui.add_enabled_ui(!self.import_busy, |ui| {
                    json = ui.button("Открыть файл GNEVIFY (.json)").clicked();
                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(8.0);
                    #[cfg(windows)]
                    let providers = "Яндекс Музыка, Spotify и VK Музыка";
                    #[cfg(not(windows))]
                    let providers = "Яндекс Музыка и Spotify";
                    ui.label(RichText::new(providers).font(display_font(17.0)));
                    ui.label(RichText::new("Скопируй публичную ссылку через «Поделиться». Совпадения ищем в музыкальном каталоге.").color(SUBTLE));
                    ui.add_space(4.0);
                    let edit = ui.add(egui::TextEdit::singleline(&mut self.import_url)
                        .hint_text("Публичная ссылка на плейлист").desired_width(390.0));
                    ui.add_space(5.0);
                    online = ui.add_enabled(!self.import_url.trim().is_empty(),egui::Button::new("Импортировать по ссылке")).clicked()
                        || edit.lost_focus() && ui.input(|i|i.key_pressed(egui::Key::Enter));
                });
                if self.import_busy { ui.spinner(); ui.label("Читаем плейлист и ищем совпадения…"); }
                if let Some(error) = &self.import_error { ui.label(RichText::new(error).color(RED)); }
            });
        self.import_open = open || self.import_busy;
        if json {
            self.import_open = false;
            self.import_playlist();
        }
        if online && !self.import_url.trim().is_empty() { self.start_online_import(); }
    }

    fn start_online_import(&mut self) {
        if self.import_busy { return; }
        self.import_error = None;
        self.import_busy = true;
        let link = self.import_url.trim().to_owned();
        self.with_soundcloud(move |client| {
            let target = yandex::shared_link(&link).unwrap_or_default();
            let url = reqwest::Url::parse(&target).ok();
            let host = url.as_ref().and_then(reqwest::Url::host_str).unwrap_or_default();
            #[cfg(windows)]
            if vk::is_vk_host(host) {
                return ApiMsg::ExternalImportResult(vk::import(client, &target));
            }
            let result = if target.starts_with("spotify:playlist:") || matches!(host, "open.spotify.com" | "spotify.link" | "spoti.fi") {
                spotify::import(client, &target)
            } else {
                yandex::import(client, &link)
            };
            ApiMsg::ExternalImportResult(result.map(Into::into))
        });
    }

    fn export_playlist(&mut self, id: u64) {
        let Some(playlist) = self.playlist(id) else { return; };
        let safe_name: String = playlist.name.chars().map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }
        }).take(64).collect();
        let Some(path) = rfd::FileDialog::new().set_title("Экспорт плейлиста gnevify")
            .add_filter("Плейлист gnevify", &["json"]).set_file_name(format!("gnevify-{safe_name}.json"))
            .save_file() else { return; };
        match playlist_file::write(&path, playlist) {
            Ok(()) => self.push_toast("Плейлист экспортирован", true),
            Err(error) => self.push_toast(&format!("Не удалось экспортировать: {error}"), false),
        }
    }

    /// Добавить трек в плейлист (без дублей).
    fn add_to_playlist(&mut self, id: u64, t: &Track) {
        let name = match self.config.playlists.iter_mut().find(|p| p.id == id) {
            Some(p) => {
                if p.tracks.iter().any(|x| x.full_id() == t.full_id()) {
                    self.push_toast("Уже в этом плейлисте", false);
                    return;
                }
                p.tracks.push(t.clone());
                p.name.clone()
            }
            None => return,
        };
        if self.try_save_config().is_err() {
            if let Some(playlist) = self.config.playlists.iter_mut().find(|p| p.id == id) {
                playlist.tracks.pop();
            }
            self.push_toast("Не удалось сохранить трек в плейлисте", false);
            return;
        }
        self.push_toast(&format!("Добавлено в «{}»", name), true);
    }

    fn remove_from_playlist(&mut self, id: u64, full_id: &str) {
        if let Some(p) = self.config.playlists.iter_mut().find(|p| p.id == id) {
            p.tracks.retain(|x| x.full_id() != full_id);
        }
        self.save_config();
    }

    // ---------- лайки ----------

    fn is_liked(&self, t: &Track) -> bool {
        self.config.liked.iter().any(|l| l.full_id() == t.full_id())
    }

    fn toggle_like(&mut self, t: &Track) {
        if let Some(pos) = self.config.liked.iter().position(|l| l.full_id() == t.full_id()) {
            self.config.liked.remove(pos);
            self.push_toast("Удалено из «Лайкнутых»", false);
        } else {
            self.config.liked.push(t.clone());
            self.push_toast("Добавлено в «Лайкнутые»", true);
        }
        self.save_config();
    }

    fn save_config(&self) {
        if let Err(error) = self.try_save_config() { eprintln!("Настройки: {error}"); }
    }

    fn try_save_config(&self) -> Result<(), String> {
        let cfg = Config {
            volume: if self.player.volume > 0.0 { self.player.volume } else { self.volume_before_mute },
            liked: self.config.liked.clone(),
            playlists: self.config.playlists.clone(),
            eq: self.config.eq.clone(),
            normalize: self.player.normalize,
            crossfade: self.player.crossfade,
            mix: self.player.mix,
            shuffle: self.config.shuffle,
        };
        cfg.save()
    }

    // ---------- данные ----------

    fn trigger_search(&mut self) {
        if self.search_query.trim().is_empty() {
            return;
        }
        self.loading = true;
        self.api_error = None;
        self.search_request = self.search_request.wrapping_add(1);
        let request = self.search_request;
        let q = self.search_query.trim().to_string();
        self.last_search = Some(q.clone());
        let tab = self.search_tab;
        self.with_soundcloud(move |client| {
            let result = match tab {
                SearchTab::Tracks => client.search(&q, 50).map(SearchData::Tracks),
                SearchTab::Playlists => discovery::search_playlists(client, &q).map(SearchData::Playlists),
            };
            ApiMsg::SearchResult(request, result)
        });
    }

    fn with_soundcloud(&self, job: impl FnOnce(&mut sc::ScClient) -> ApiMsg + Send + 'static) {
        let tx = self.api_tx.clone();
        let http = self.sc_http.clone();
        let cid = self.config.effective_sc_id();
        thread::spawn(move || {
            let mut client = sc::ScClient::new(http, cid);
            let result = job(&mut client);
            let _ = tx.send(result);
        });
    }

    fn start_wave(&mut self) {
        if self.wave_loading { return; }
        self.wave_retry = wave::Refill::default();
        self.request_wave();
    }

    fn request_wave(&mut self) {
        self.wave_active = true;
        self.wave_loading = true;
        self.wave_error = None;
        self.wave_started = Instant::now();
        self.wave_request = self.wave_request.wrapping_add(1);
        let request = self.wave_request;
        let batch = self.wave_batch;
        self.wave_batch = batch.wrapping_add(1);
        let library = self.config.playlists.iter().rev().flat_map(|p| p.tracks.iter()).take(500).cloned().collect::<Vec<_>>();
        let seeds = self.history.wave_seeds(&self.config.liked, &library, batch);
        let recent = self.history.recent().chain(self.recent_wave.iter().copied())
            .chain(self.player.queue.iter().filter(|_| self.player.endless).map(|t| t.id)).collect();
        let familiar = self.history.familiar_artists(&self.config.liked, &library);
        self.with_soundcloud(move |client| ApiMsg::WaveResult(request, wave::build(client, seeds, &recent, &familiar, batch)));
    }

    fn service_wave(&mut self) {
        let now = Instant::now();
        if self.wave_loading && now.duration_since(self.wave_started) >= Duration::from_secs(30) {
            self.wave_failed("Волна грузится слишком долго. Проверь интернет и нажми «Повторить».".into());
        }
        if !self.player.endless || self.wave_loading { return; }
        if let Some(index) = self.player.index {
            let remaining = self.player.queue.len().saturating_sub(index + 1);
            if self.wave_retry.should_request(now, remaining) {
                self.request_wave();
            }
        }
    }

    fn wave_failed(&mut self, error: String) {
        self.wave_loading = false;
        self.wave_retry.failed(Instant::now());
        self.wave_error = Some(error);
    }

    fn media_command(&mut self, key: u32) {
        match key {
            0xB0 if self.player.current().is_some() => self.skip_current_track(),
            0xB1 if self.player.current().is_some() => self.player.prev(),
            0xB2 => {
                self.cancel_smart();
                self.wave_request = self.wave_request.wrapping_add(1);
                self.wave_loading = false;
                self.wave_active = false;
                self.player.endless = false;
                self.player.smart_continuation = false;
                self.player.stop();
            }
            0xB3 if self.player.current().is_some() => self.player.toggle(),
            0xB3 if !self.wave_loading => self.start_wave(),
            0x28 | 0x26 => {
                let step = if key == 0x28 { -0.05 } else { 0.05 };
                let v = (self.player.volume + step).clamp(0.0, 1.0);
                if v > 0.0 { self.volume_before_mute = v; }
                self.player.set_volume(v);
                #[cfg(not(test))]
                self.save_config();
            }
            _ => (),
        }
    }

    fn skip_current_track(&mut self) {
        if let Some(track) = self.player.current()
            && (self.queue_auto || self.smart_ids.contains(&track.id))
        {
            self.history.record(track, true);
        }
        self.player.next();
    }

    fn track_listening(&mut self) {
        let Some(track) = self.player.current() else {
            self.listen = wave::ListenSession::default();
            return;
        };
        let playing = !self.player.paused && !self.player.downloading;
        if self.listen.observe(track, self.player.position(), playing && !self.player.waiting_for_wave()) {
            self.history.record(track, self.queue_auto || self.smart_ids.contains(&track.id));
        }
        if self.player.endless && !self.player.downloading && self.player.position() > Duration::from_secs(2)
            && !self.recent_wave.contains(&track.id) {
            self.recent_wave.push_front(track.id);
            self.recent_wave.truncate(16);
        }
    }


    fn taste_seeds(&self) -> Vec<wave::Seed> {
        let library=self.config.playlists.iter().rev().flat_map(|p|p.tracks.iter()).take(500).cloned().collect::<Vec<_>>();
        self.history.seeds(&self.config.liked,&library)
    }

    fn load_daily(&mut self) {
        if self.daily_loading { return; }
        self.daily_loading=true;
        self.daily_error=None;
        let today=recommendations::day();
        let seeds=self.taste_seeds();
        self.with_soundcloud(move |c| ApiMsg::DailyResult(recommendations::build_daily(c,&seeds,today)));
    }

    fn cancel_smart(&mut self) {
        self.smart_request = self.smart_request.wrapping_add(1);
        self.smart_loading = false;
        self.smart_retry = None;
        self.smart_misses = 0;
    }

    fn request_smart(&mut self) {
        if !self.player.smart_continuation || self.player.index.is_none() || self.smart_loading
            || self.smart_retry.is_some_and(|at| Instant::now() < at) { return; }
        let index = self.player.index.unwrap();
        let queue = &self.player.queue;
        let mut seeds = Vec::new();
        let mut add = |seed: wave::Seed| {
            if seeds.len() < 5 && !seeds.iter().any(|s: &wave::Seed| s.id() == seed.id()) {
                seeds.push(seed);
            }
        };
        if let Some(anchor) = self.smart_anchor.clone() { add(anchor); }
        if let Some(current) = self.player.current().filter(|t| !self.smart_ids.contains(&t.id)) {
            let affinity = if self.is_liked(current) { 8.0 } else { 5.0 };
            add(wave::Seed::weighted(current, affinity));
        }
        for seed in self.history.seeds(&[], &[]).into_iter().take(2) {
            add(seed);
        }
        for t in queue[index+1..].iter().filter(|t| !self.smart_ids.contains(&t.id)).take(3) {
            let affinity = if self.is_liked(t) { 7.0 } else { 3.0 };
            add(wave::Seed::weighted(t, affinity));
        }
        // Refill from original tracks, so recommendations do not become taste seeds.
        let offset = (index + usize::from(self.smart_misses)) % self.queue_base.len().max(1);
        for t in self.queue_base.iter().cycle().skip(offset).take(self.queue_base.len()) {
            if seeds.len() == 5 { break; }
            if !seeds.iter().any(|seed| seed.id() == t.id) {
                seeds.push(wave::Seed::weighted(t, if self.is_liked(t) { 7.0 } else { 2.0 }));
            }
        }
        if seeds.is_empty() { return; }
        let lookback = if self.smart_misses < 2 { 72 } else if self.smart_misses < 4 { 24 } else { 6 };
        let excluded = self.queue_base.iter().map(|t| t.id)
            .chain(queue[index.saturating_sub(lookback)..].iter().map(|t| t.id))
            .chain(self.history.recent()).collect();
        let familiar = self.history.familiar_artists(&self.config.liked, &self.queue_base);
        self.smart_request = self.smart_request.wrapping_add(1);
        let serial = self.smart_request;
        self.smart_loading = true;
        self.with_soundcloud(move |c| ApiMsg::SmartResult(serial, recommendations::suggestions(c, &seeds, &excluded, &familiar)));
    }

    fn service_smart(&mut self) {
        if !self.player.smart_continuation { return; }
        if let Some(index) = self.player.index {
            if self.player.queue.len().saturating_sub(index + 1) < 6 || self.player.waiting_for_smart() {
                self.request_smart();
            }
        }
    }

    fn cycle_shuffle(&mut self) {
        use rand::seq::SliceRandom;
        self.config.shuffle=self.config.shuffle.next();
        self.cancel_smart();
        self.player.smart_continuation = self.config.shuffle == shuffle::Mode::Smart && !self.player.endless;
        if let Some(i)=self.player.index.filter(|_| !self.player.endless) {
            let mut tail=shuffle::remaining(&self.queue_base,&self.player.queue[..=i]);
            if self.config.shuffle!=shuffle::Mode::Off { tail.shuffle(&mut rand::thread_rng()); }
            self.player.queue.truncate(i+1);
            self.player.queue.extend(tail);
            self.smart_ids.retain(|id|self.player.queue[..=i].iter().any(|t|t.id==*id));
            if self.player.smart_continuation {
                self.smart_anchor = self.player.current().map(|t| wave::Seed::weighted(t, if self.is_liked(t) { 9.0 } else { 7.0 }));
                self.request_smart();
            } else if self.player.waiting_for_smart() {
                if i + 1 < self.player.queue.len() { self.player.resume_smart_tail(); }
                else { self.player.stop(); }
            }
        }
        self.save_config();
        self.push_toast(self.config.shuffle.label(),true);
    }

    fn play_list(&mut self, list: Vec<Track>, index: usize) {
        self.fail_count = 0;
        self.refreshed_epoch = None;
        self.listen = wave::ListenSession::default();
        self.cancel_smart();
        self.smart_ids.clear();
        self.queue_auto=matches!(self.view,View::Wave|View::Daily);
        let wave=self.view==View::Wave;
        self.smart_anchor = list.get(index).map(|t| wave::Seed::weighted(t, if self.is_liked(t) { 9.0 } else { 7.0 }));
        self.queue_base=list.clone();
        if wave || self.config.shuffle==shuffle::Mode::Off {
            self.player.play_queue(list,index);
        } else {
            self.player.play_queue(shuffle::shuffled(&list,index,&mut rand::thread_rng()),0);
        }
        self.player.endless=wave;
        self.player.smart_continuation = !wave && self.config.shuffle == shuffle::Mode::Smart;
        self.wave_request = self.wave_request.wrapping_add(1);
        self.wave_loading = false;
        self.wave_error = None;
        self.wave_retry = wave::Refill::default();
        self.wave_active = wave;
        if !wave && self.config.shuffle==shuffle::Mode::Smart { self.request_smart(); }
    }

    fn handle_api(&mut self, msg: ApiMsg) {
        match msg {
            ApiMsg::SearchResult(request, result) => {
                if request != self.search_request { return; }
                self.loading = false;
                match result {
                    Ok(SearchData::Tracks(list)) => self.search_results = list,
                    Ok(SearchData::Playlists(list)) => self.playlist_results = list,
                    Err(error) => self.api_error = Some(error),
                }
            }
            ApiMsg::RemoteResult(request, result) => {
                if request != self.remote_request { return; }
                match result {
                    Ok(page) => self.remote_page = Some(page),
                    Err(error) => self.remote_error = Some(error),
                }
            }
            ApiMsg::ExternalImportResult(result) => {
                self.import_busy = false;
                match result {
                    Ok(OnlineImport { tracks, skipped, unread, .. }) if tracks.is_empty() => {
                        let mut message = "В каталоге нет точных совпадений. Плейлист не создан.".to_owned();
                        if unread > 0 { message.push_str(&format!(" Прочитано {skipped}, не прочитано {unread}.")); }
                        self.import_error = Some(message);
                    }
                    Ok(OnlineImport { title, tracks, skipped, unread }) => {
                        self.import_open = false;
                        self.import_url.clear();
                        self.store_imported_playlist_with_counts(title, tracks, skipped, unread, None);
                    }
                    Err(error) => self.import_error = Some(error),
                }
            }
            ApiMsg::SmartResult(request, tracks) => {
                if request != self.smart_request || !self.player.smart_continuation { return; }
                self.smart_loading = false;
                if let Some(index) = self.player.index {
                    let lookback = if self.smart_misses < 2 { 72 } else if self.smart_misses < 4 { 24 } else { 6 };
                    let removed = shuffle::prune_recommendations(&mut self.player.queue, &mut self.smart_ids, index.saturating_sub(lookback));
                    let index = index - removed;
                    self.player.index = Some(index);
                    let added = shuffle::inject(&mut self.player.queue, index, &tracks);
                    if added.is_empty() {
                        self.smart_misses = self.smart_misses.saturating_add(1);
                        self.smart_retry = Some(Instant::now() + Duration::from_secs((1u64 << self.smart_misses.min(5)).min(20)));
                    } else {
                        self.smart_misses = 0;
                        self.smart_retry = Some(Instant::now() + Duration::from_secs(1));
                        self.smart_ids.extend(added);
                        self.player.resume_smart_tail();
                    }
                }
            }
            ApiMsg::DailyResult(result) => {
                self.daily_loading=false;
                match result {
                    Ok(daily) => { daily.save(); self.daily=Some(daily); self.daily_selected=None; }
                    Err(err) => self.daily_error=Some(err),
                }
            }
            ApiMsg::WaveResult(request, result) => {
                if request != self.wave_request || !self.wave_loading { return; }
                self.wave_loading = false;
                match result {
                    Ok((list, personalized)) => {
                        let continuing = self.player.endless && self.player.index.is_some();
                        let queue = if continuing { self.player.queue.as_slice() } else { &[] };
                        let list = wave::order_batch(queue, list);
                        if list.is_empty() {
                            self.wave_failed("Не нашли новых треков для волны.".into());
                            return;
                        }
                        self.wave_personalized = personalized;
                        self.wave_retry = wave::Refill::default();
                        if continuing {
                            self.player.append_wave(list);
                            self.wave_list.clone_from(&self.player.queue);
                            return;
                        }
                        self.wave_list = list.clone();
                        self.listen = wave::ListenSession::default();
                        self.cancel_smart();
                        self.smart_ids.clear();
                        self.queue_auto=true;
                        self.queue_base.clear();
                        self.player.play_queue(list, 0);
                        self.player.endless = true;
                        self.fail_count = 0;
                        self.refreshed_epoch = None;
                    }
                    Err(error) => self.wave_failed(error),
                }
            }
            ApiMsg::TrackRefreshed(epoch, res) => {
                if epoch != self.player.playback_epoch || !self.player.downloading { return; }
                match res {
                    Ok(t) => {
                        if let Some(i) = self.player.index {
                            if self.player.queue[i].full_id() == t.full_id() {
                                self.player.queue[i] = *t;
                                self.player.retry_current();
                                self.refreshed_epoch = Some(self.player.playback_epoch);
                            }
                        }
                    }
                    Err(e) => self.player.on_download_error(e),
                }
            }
        }
    }

    fn handle_player_event(&mut self, ev: PlayerEvent) {
        match ev {
            PlayerEvent::Ready(path) => {
                if self.player.accepts(&path) {
                    self.player.on_ready(path);
                    self.fail_count = 0;
                    self.refreshed_epoch = None;
                }
            }
            PlayerEvent::DownloadProgress(p) => {
                self.player.download_progress = p;
            }
            PlayerEvent::Prepared(path, ok) => self.player.on_prepared(path, ok),
            PlayerEvent::Analyzed(id) => self.player.on_analyzed(id),
            PlayerEvent::DownloadError(path, e) => {
                if !self.player.accepts(&path) || !self.player.downloading { return; }
                let epoch = self.player.playback_epoch;
                if self.refreshed_epoch != Some(epoch) {
                    if let Some(t) = self.player.current().cloned() {
                        if t.source == Source::Sc {
                            self.refreshed_epoch = Some(epoch);
                            let http = self.sc_http.clone();
                            let cid = self.config.effective_sc_id();
                            let tid = t.id;
                            let tx = self.api_tx.clone();
                            thread::spawn(move || {
                                let res = sc::refresh_track(&http, &cid, tid)
                                    .map(Box::new)
                                    .map_err(|e| e);
                                let _ = tx.send(ApiMsg::TrackRefreshed(epoch, res));
                            });
                        } else {
                            self.player.on_download_error(e);
                        }
                    }
                } else {
                    self.player.on_download_error(e);
                }
            }
        }
    }

    fn skip_failed(&mut self) {
        self.fail_count += 1;
        if self.fail_count < 4 || self.player.smart_continuation {
            self.player.skip();
        } else {
            self.player.stop();
            if self.player.endless {
                self.wave_request = self.wave_request.wrapping_add(1);
                self.wave_failed("Не удалось воспроизвести несколько треков волны. Нажми «Повторить».".into());
            }
            self.fail_count = 0;
        }
    }
}

fn current_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}


impl MusicApp {
    fn update_modal_open(&self) -> bool {
        #[cfg(windows)]
        { self.updates.is_open() }
        #[cfg(not(windows))]
        { false }
    }

    // ================= ДИЗАЙН =================

    // ---- сайдбар ----
    fn draw_sidebar(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("sidebar")
            .show_separator_line(false)
            .frame(
                egui::Frame::default()
                    .inner_margin(Margin {
                        left: 14.0,
                        right: 14.0,
                        top: 22.0,
                        bottom: 14.0,
                    }),
            )
            .resizable(false)
            .exact_width(206.0)
            .show(ctx, |ui| {
                if self.update_modal_open() { ui.disable(); }
                let (brand, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 63.0), Sense::hover());
                let (logo, _) = self.dashboard_art(ui.ctx());
                let mark = Rect::from_center_size(brand.left_center() + egui::vec2(24.0,0.0), Vec2::splat(40.0));
                vgrad(ui.painter(),mark,12.0.into(),vec![(0.0,Color32::from_gray(37)),(1.0,Color32::from_gray(18))]);
                ui.painter().rect_stroke(mark.shrink(0.5),12.0,Stroke::new(1.0_f32,Color32::from_gray(58)));
                textured(ui.painter(), mark.shrink(5.0), 7.0, logo, 1.0);
                let label = Rect::from_min_max(egui::pos2(mark.right()+12.0,brand.top()),brand.max);
                ui.painter().text(label.left_center(), Align2::LEFT_CENTER, "GNEVIFY", display_font(23.0), TEXT);
                ui.painter().hline(brand.x_range(),brand.bottom(),Stroke::new(1.0_f32,line()));
                ui.add_space(14.0);

                // ---- навигация ----
                self.nav_item(ui, View::Wave, ic::WAVEFORM, "Моя волна", false);
                self.nav_item(ui, View::Daily, ic::MUSIC, "Миксы дня", false);
                self.nav_item(ui, View::Search, ic::MAGNIFY, "Поиск", false);
                self.nav_item(ui, View::Liked, ic::HEART_O, "Лайкнутые", false);
                self.nav_item(ui, View::About, ic::INFO, "О приложении", false);
                ui.add_space(16.0);

                // ---- ПЛЕЙЛИСТЫ ----
                let (hr, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 32.0), Sense::hover());
                ui.painter().text(egui::pos2(hr.left() + 2.0, hr.center().y), Align2::LEFT_CENTER, "ПЛЕЙЛИСТЫ", FontId::proportional(10.5), SUBTLE);
                // кнопка «+»
                let plus = Rect::from_center_size(hr.right_center()-egui::vec2(14.0,0.0),Vec2::splat(27.0));
                if control(ui,plus,"Создать плейлист",Some(ic::PLUS),false,true,1.0).clicked() {
                    let id = self.create_playlist(&format!("Плейлист {}", self.config.playlists.len()+1));
                    self.set_view(View::Playlist(id));
                }
                let import = plus.translate(egui::vec2(-32.0, 0.0));
                if control(ui,import,"Импорт плейлиста",Some(ic::IMPORT),false,true,1.0).clicked() {
                    self.import_open = true;
                }
                ui.add_space(6.0);

                // список плейлистов
                let playlists: Vec<_> = self.config.playlists.iter().map(|p| (p.id,p.name.clone(),p.tracks.len())).collect();
                if !playlists.is_empty() {
                    let list_height = (ui.available_height()-145.0).max(50.0);
                    egui::ScrollArea::vertical().id_salt("library-scroll").max_height(list_height).show(ui,|ui| {
                        for (id,name,count) in &playlists { self.playlist_row(ui,*id,name,*count); }
                    });
                }
                if playlists.is_empty() {
                    ui.label(RichText::new("Пока пусто — нажми +").color(SUBTLE).size(11.0));
                    ui.add_space(2.0);
                }

                // ---- низ: EQ + настройки ----
                ui.with_layout(Layout::bottom_up(egui::Align::LEFT), |ui| {
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 38.0), Sense::click());
                    let anim = ui.ctx().animate_bool_with_time_and_easing(Id::new("btn_settings"), resp.hovered() || resp.has_focus(), 0.17, ease_out);
                    let press = press_progress(ui, &resp, true);
                    ui.painter().rect_filled(button_paint_rect(r, press), Rounding::same(10.0), gray_alpha(255, (12.0 * anim + 13.0 * press) as u8));
                    ui.painter().text(egui::pos2(r.left() + 22.0, r.center().y), Align2::CENTER_CENTER, ic::COG, icon_id(16.0), lerp_col(SUBTLE, TEXT, anim));
                    ui.painter().text(egui::pos2(r.left() + 44.0, r.center().y), Align2::LEFT_CENTER, "Настройки", FontId::proportional(13.5), lerp_col(SUBTLE, TEXT, anim));
                    if resp.clicked() {
                        self.settings_open = true;
                    }
                    ui.add_space(6.0);
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 38.0), Sense::click());
                    let anim = ui.ctx().animate_bool_with_time_and_easing(Id::new("btn_eq"), resp.hovered() || resp.has_focus(), 0.17, ease_out);
                    let press = press_progress(ui, &resp, true);
                    ui.painter().rect_filled(button_paint_rect(r, press), Rounding::same(10.0), gray_alpha(255, (12.0 * anim + 13.0 * press) as u8));
                    // индикатор «EQ включён»
                    if self.player.eq.snapshot().enabled {
                        ui.painter().circle_filled(egui::pos2(r.right() - 14.0, r.center().y), 3.5, GREEN);
                    }
                    ui.painter().text(egui::pos2(r.left() + 22.0, r.center().y), Align2::CENTER_CENTER, ic::TUNE, icon_id(16.0), lerp_col(SUBTLE, TEXT, anim));
                    ui.painter().text(egui::pos2(r.left() + 44.0, r.center().y), Align2::LEFT_CENTER, "Эквалайзер", FontId::proportional(13.5), lerp_col(SUBTLE, TEXT, anim));
                    if resp.clicked() {
                        self.eq_open = true;
                    }
                    ui.add_space(8.0);
                    let n = self.config.liked.len();
                    let pl = self.config.playlists.len();
                    ui.label(RichText::new(format!("\u{2665} {} \u{2022} плейлистов: {}", n, pl)).color(SUBTLE).size(11.0));
                });
            });
    }

    fn playlist_row(&mut self, ui: &mut egui::Ui, id: u64, name: &str, n: usize) {
        let selected = self.view == View::Playlist(id);
        let w = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 42.0), Sense::hover());
        let (row, del) = playlist_row_actions(rect);
        let resp = ui.interact(row, ui.id().with(("pl_click", id)), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
        let hov = ui.ctx().animate_value_with_time(Id::new(("pl_hov", id)), if ui.rect_contains_pointer(rect) || resp.has_focus() { 1.0 } else { 0.0 }, 0.15);
        let sel = ui.ctx().animate_value_with_time(Id::new(("pl_sel", id)), if selected { 1.0 } else { 0.0 }, 0.2);
        let press = press_progress(ui, &resp, true);
        let bg_a = 11.0 * hov + 10.0 * sel + 11.0 * press;
        if bg_a > 0.5 {
            ui.painter().rect_filled(button_paint_rect(rect, press), Rounding::same(10.0), gray_alpha(255, bg_a as u8));
        }
        // мини-обложка с градиентом по имени
        let art = Rect::from_min_size(egui::pos2(rect.left() + 4.0, rect.center().y - 15.0), Vec2::splat(30.0));
        let cover = self.playlist(id).and_then(|p| artwork::playlist_cover(p.artwork.as_deref(), &p.tracks));
        if ui.is_rect_visible(art) {
            self.paint_cover(ui.painter(), art, 8.0, cover.as_deref(), playlist_colors(name), 1.0);
        }
        let title = Rect::from_min_max(row.min + egui::vec2(44.0, 5.0), egui::pos2(row.right()-5.0,row.top()+23.0));
        fit_text(ui.painter(), title, name, 12.5, lerp_col(SUBTLE,TEXT,sel));
        fit_text(ui.painter(), title.translate(egui::vec2(0.0,17.0)), &format!("{n} треков"), 10.0, SUBTLE);
        ui.push_id(("playlist_actions", id), |ui| {
            if control(ui,del,"Удалить плейлист",Some(ic::CLOSE),false,true, 0.65+0.35*hov).clicked() {
                self.pending_delete = Some(id);
            }
        });
        if resp.clicked() {
            self.set_view(View::Playlist(id));
        }
    }

    fn nav_item(&mut self, ui: &mut egui::Ui, view: View, icon: &str, label: &str, extra: bool) {
        let selected = self.view == view || extra;
        let w = ui.available_width();
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 40.0), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
        let hov = ui.ctx().animate_value_with_time(Id::new(("nav_hov", label)), if resp.hovered() { 1.0 } else { 0.0 }, 0.16);
        let sel = ui.ctx().animate_value_with_time(Id::new(("nav_sel", label)), if selected { 1.0 } else { 0.0 }, 0.2);
        let press = press_progress(ui, &resp, true);
        let bg_a = 7.0 * hov + 11.0 * sel + 13.0 * press;
        if bg_a > 0.5 {
            ui.painter().rect_filled(button_paint_rect(rect, press), Rounding::same(10.0), gray_alpha(255, bg_a as u8));
        }
        if resp.has_focus() {
            ui.painter().rect_stroke(rect.shrink(0.5), 10.0, Stroke::new(1.0_f32, gray_alpha(255, 114)));
        }
        let dx = hov * 2.0 - press;
        ui.painter().text(egui::pos2(rect.left() + 24.0 + dx, rect.center().y), Align2::CENTER_CENTER, icon, icon_id(17.0), lerp_col(lerp_col(SUBTLE, TEXT, hov), GREEN, sel));
        ui.painter().text(egui::pos2(rect.left() + 50.0 + dx, rect.center().y), Align2::LEFT_CENTER, label, FontId::proportional(14.0), lerp_col(lerp_col(SUBTLE, TEXT, hov), TEXT, sel));
        if resp.clicked() {
            self.set_view(view);
        }
    }

    // ---- центральная зона ----
    fn draw_content(&mut self, ctx: &egui::Context) {
        let t = ease_out((self.view_changed.elapsed().as_secs_f32() / 0.26).min(1.0));
        let fx = Fx { alpha: 0.86 + 0.14 * t };
        egui::CentralPanel::default()
            .frame(egui::Frame::default().fill(Color32::TRANSPARENT).inner_margin(Margin { left: 28.0, right: 28.0, top: 22.0, bottom: 12.0 }))
            .show(ctx, |ui| {
                if self.update_modal_open() { ui.disable(); }
                ui.add_space((1.0 - t) * 8.0);
                match self.view {
                    View::Wave => self.view_wave(ui, &fx),
                    View::Daily => self.view_daily(ui, &fx),
                    View::About => self.view_about(ui, &fx),
                    View::Search => self.view_search(ui, &fx),
                    View::Liked => self.view_liked(ui, &fx),
                    View::Playlist(id) => self.view_playlist(ui, &fx, id),
                    View::SoundCloudPage => self.view_soundcloud(ui, &fx),
                }
            });
    }

    fn paint_ambient(ctx: &egui::Context) {
        let bounds = ctx.screen_rect();
        let painter = ctx.layer_painter(egui::LayerId::background()).with_clip_rect(bounds);
        vgrad(&painter, bounds, Rounding::ZERO, vec![(0.0, CANVAS_TOP), (1.0, BG)]);
    }

    fn paint_intro(&mut self, ctx: &egui::Context, elapsed: f32) {
        let bounds = ctx.screen_rect();
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::new("intro")));
        let alpha = 1.0 - ease_out(((elapsed - 0.64) / 0.32).clamp(0.0, 1.0));
        let appear = ease_out((elapsed / 0.40).clamp(0.0, 1.0));
        painter.rect_filled(bounds, 0.0, fade_col(BG, alpha));
        let middle = bounds.center() - egui::vec2(0.0, 15.0);
        paint_halo(&painter, middle, 130.0, 5.0 * appear * alpha);
        let (logo, _) = self.dashboard_art(ctx);
        let center = middle + egui::vec2(0.0, (1.0 - appear) * 8.0 - 14.0);
        let mark = Rect::from_center_size(center, Vec2::splat(92.0 * (0.90 + 0.10 * appear)));
        textured(&painter, mark, 0.0, logo, appear * alpha);
        painter.text(painter.round_pos_to_pixels(middle + egui::vec2(0.0, 44.0)), Align2::CENTER_CENTER,
            "GNEVIFY", display_font(29.0), fade_col(TEXT, appear * alpha));
        ctx.request_repaint_after(Duration::from_millis(16));
    }

    fn page_header(ui: &mut egui::Ui, fx: &Fx, title: &str, sub: &str) {
        ui.label(RichText::new(title).font(display_font(35.0)).color(fade_col(TEXT, fx.alpha)));
        ui.label(RichText::new(sub).size(13.0).color(fade_col(SUBTLE, fx.alpha)));
    }

    fn dashboard_art(&mut self, ctx: &egui::Context) -> (egui::TextureId, egui::TextureId) {
        let (logo, wave) = self.art.get_or_insert_with(|| {
            let logo = image_texture(include_bytes!("assets/brand.png"));
            let wave = image::load_from_memory(include_bytes!("assets/wave.png")).expect("wave art").into_rgba8();
            let size = [wave.width() as usize,wave.height() as usize];
            (ctx.load_texture("gnevify-mark",logo,Default::default()),
             ctx.load_texture("gnevify-wave",egui::ColorImage::from_rgba_unmultiplied(size,wave.as_raw()),Default::default()))
        });
        (logo.id(),wave.id())
    }

    fn view_about(&mut self, ui: &mut egui::Ui, fx: &Fx) {
        Self::page_header(ui, fx, "О приложении", concat!("GNEVIFY · ", env!("CARGO_PKG_VERSION")));
        ui.add_space(12.0);
        #[cfg(windows)]
        if ui.button("Проверить обновления").clicked() {
            self.updates.check(ui.ctx(), true);
        }
        egui::ScrollArea::vertical().id_salt("about-scroll").show(ui, |ui| {
            let width = ui.available_width().min(600.0);
            ui.allocate_ui_with_layout(egui::vec2(width, 0.0), Layout::top_down(egui::Align::Min), |ui| {
                ui.label(RichText::new("GNEVIFY — музыкальный плеер. «Моя волна» и «Миксы дня» подбирают музыку по твоим лайкам, сохранённым трекам и прослушиваниям.").color(SUBTLE).size(16.0));
                ui.add_space(8.0);
                ui.label(RichText::new("Лайки, плейлисты и история хранятся на этом устройстве. Для поиска и прослушивания нужен интернет.").color(SUBTLE).size(14.0));
                ui.add_space(24.0);
                ui.heading(RichText::new("Разработчики").color(TEXT));
                ui.add_space(8.0);
                for (name, url) in ABOUT_DEVELOPERS {
                    ui.push_id(name, |ui| {
                        let (row, _) = ui.allocate_exact_size(egui::vec2(width, 58.0), Sense::hover());
                        dashboard_card(ui.painter(), row, fx.alpha);
                        ui.painter().text(row.left_center() + egui::vec2(16.0, 0.0), Align2::LEFT_CENTER, name, display_font(19.0), TEXT);
                        let link = Rect::from_center_size(row.right_center() - egui::vec2(64.0, 0.0), egui::vec2(104.0, 34.0));
                        if control(ui, link, "Telegram", None, false, true, fx.alpha)
                            .on_hover_text(url).clicked()
                        {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                        }
                    });
                    ui.add_space(6.0);
                }
            });
        });
    }

    fn view_daily(&mut self, ui:&mut egui::Ui, fx:&Fx) {
        let current=self.daily.as_ref().and_then(|d| self.daily_selected.and_then(|n|d.mixes.get(n))).cloned();
        if let Some(mix)=current {
            let (bar,_)=ui.allocate_exact_size(egui::vec2(ui.available_width(),36.0),Sense::hover());
            let back=Rect::from_min_size(bar.min,egui::vec2(92.0,34.0));
            let play=Rect::from_min_size(back.right_top()+egui::vec2(10.0,0.0),egui::vec2(110.0,34.0));
            if control(ui,back,"К миксам",None,false,true,fx.alpha).clicked() { self.daily_selected=None; return; }
            if control(ui,play,"Слушать",None,true,true,fx.alpha).clicked() { self.play_list(mix.tracks.clone(),0); }
            ui.add_space(15.0);
            Self::page_header(ui,fx,&mix.name,&mix.subtitle);
            ui.add_space(12.0);
            egui::ScrollArea::vertical().id_salt("daily_tracks").auto_shrink([false,false]).show(ui,|ui|self.track_rows(ui,fx,&mix.tracks));
            return;
        }
        Self::page_header(ui,fx,"Миксы дня","Подборки по твоим прослушиваниям, жанрам и связям между треками");
        ui.add_space(16.0);
        if self.daily_loading {
            ui.horizontal(|ui| { ui.spinner(); ui.label("Собираем миксы…"); });
            return;
        }
        if let Some(error)=self.daily_error.clone() {
            if Self::error_card(ui,fx,&error) { self.load_daily(); }
        } else if let Some(daily)=self.daily.as_ref() {
            let mixes=daily.mixes.clone();
            egui::ScrollArea::vertical().id_salt("daily_mixes").show(ui,|ui| {
                for (i,mix) in mixes.iter().enumerate() {
                    ui.push_id(i,|ui| {
                        let (r,_)=ui.allocate_exact_size(egui::vec2(ui.available_width(),82.0),Sense::hover());
                        dashboard_card(ui.painter(),r,fx.alpha);
                        let play=Rect::from_center_size(r.right_center()-egui::vec2(57.0,0.0),egui::vec2(90.0,34.0));
                        let info=Rect::from_min_max(r.min+egui::vec2(16.0,7.0),egui::pos2(play.left()-10.0,r.bottom()-7.0));
                        let body=ui.interact(info,ui.id().with("open_mix"),Sense::click());
                        body.widget_info(||egui::WidgetInfo::labeled(egui::WidgetType::Button,true,&mix.name));
                        let title=Rect::from_min_max(info.min,egui::pos2(info.right(),r.center().y+2.0));
                        fit_text(ui.painter(),title,&mix.name,18.0,if body.hovered(){Color32::WHITE}else{TEXT});
                        fit_text(ui.painter(),title.translate(egui::vec2(0.0,27.0)),&format!("{} треков · {}",mix.tracks.len(),mix.subtitle),12.0,SUBTLE);
                        if body.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { self.daily_selected=Some(i); }
                        if control(ui,play,"Слушать",None,true,true,fx.alpha).clicked() { self.play_list(mix.tracks.clone(),0); }
                    });
                    ui.add_space(8.0);
                }
            });
        }
    }

    fn view_wave(&mut self, ui: &mut egui::Ui, fx: &Fx) {
        let (_,art) = self.dashboard_art(ui.ctx());
        let w = ui.available_width();
        let subtitle = if self.wave_personalized {
            "По твоим прослушиваниям и лайкам"
        } else if self.history.is_empty() && self.config.liked.is_empty() && self.config.playlists.iter().all(|p| p.tracks.is_empty()) {
            "Начни слушать, чтобы настроить подборку под себя"
        } else {
            if self.wave_list.is_empty() { "Подборка по твоей истории и лайкам" } else { "Обнови волну, чтобы применить свежую историю" }
        };
        Self::page_header(ui, fx, "Моя волна", subtitle);
        ui.add_space(15.0);
        let (area,_) = ui.allocate_exact_size(Vec2::new(w,262.0),Sense::hover());
        let (primary, right_top, right_bottom) = dashboard_layout(area);
        let p = ui.painter().clone();
        lens(&p, primary, 24.0, fx.alpha);
        textured(&p, primary, 24.0, art, fx.alpha * 0.18);
        let x = primary.left()+24.0;
        p.text(egui::pos2(x, primary.top()+27.0),Align2::LEFT_TOP,
            if self.player.endless && self.player.current().is_some() {"СЕЙЧАС ИГРАЕТ"} else {"РАДИО"},FontId::proportional(11.0),fade_col(SUBTLE,fx.alpha));
        let current = self.player.current().filter(|_| self.player.endless);
        let title = current.map(|t|t.title.as_str()).unwrap_or("Включи волну");
        let sub = current.map(|t|t.artist.as_str()).unwrap_or("Новая подборка с каждым запуском");
        let text_rect = Rect::from_min_max(egui::pos2(x,primary.top()+60.0),egui::pos2(primary.right()-20.0, primary.top()+116.0));
        fit_text(&p,text_rect,title,32.0,fade_col(TEXT,fx.alpha));
        fit_text(&p,text_rect.translate(egui::vec2(0.0,39.0)),sub,14.0,fade_col(SUBTLE,fx.alpha));
        let playing = self.player.endless && self.player.current().is_some() && !self.player.paused && !self.player.downloading && !self.player.waiting_for_wave();
        let play = Rect::from_min_size(egui::pos2(x,primary.bottom()-66.0),Vec2::new(143.0,42.0));
        if control(ui,play,if playing {"Приостановить"} else {"Запустить волну"},None,true,!self.wave_loading || self.player.endless,fx.alpha).clicked() {
            if self.player.endless && self.player.current().is_some() { self.player.toggle(); }
            else { self.start_wave(); }
        }
        let refresh = Rect::from_min_size(play.right_top()+egui::vec2(8.0,0.0),Vec2::splat(42.0));
        if control(ui,refresh,"Обновить волну",Some(ic::REFRESH),false,!self.wave_loading,fx.alpha).clicked() { self.start_wave(); }
        for rect in [right_top,right_bottom] { dashboard_card(&p,rect,fx.alpha); }
        let tx = right_top.left()+15.0;
        p.text(egui::pos2(tx,right_top.top()+14.0),Align2::LEFT_TOP,"Сведение",FontId::proportional(16.0),fade_col(TEXT,fx.alpha));
        let ready = self.player.mix_ready_count();
        let state = if self.player.is_crossfading() { "Идёт переход".to_owned() }
            else if !self.player.mix { "Тональность и темп".to_owned() }
            else if ready > 0 { format!("Кандидатов готово · {ready}") }
            else if self.player.current().is_some() { "Анализ очереди…".to_owned() } else { "Готов к запуску".to_owned() };
        fit_text(&p,Rect::from_min_size(egui::pos2(tx,right_top.top()+38.0),Vec2::new(right_top.width()-28.0,20.0)),&state,12.0,fade_col(SUBTLE,fx.alpha));
        self.mix_chip(ui,Rect::from_min_size(egui::pos2(tx,right_top.bottom()-46.0),Vec2::new(right_top.width()-30.0,32.0)),fx);
        let x = right_bottom.left()+15.0;
        p.text(egui::pos2(x,right_bottom.top()+14.0),Align2::LEFT_TOP,"Далее",FontId::proportional(16.0),fade_col(TEXT,fx.alpha));
        let upcoming = self.player.upcoming();
        let next = upcoming.map(|t|t.title.as_str()).unwrap_or("Очередь пуста");
        let info = upcoming.map(|t|self.player.meta_of(t).map(|m|format!("{} · {} BPM",m.camelot(),m.bpm.round() as u32)).unwrap_or_else(||t.artist.clone())).unwrap_or_default();
        fit_text(&p,Rect::from_min_size(egui::pos2(x,right_bottom.top()+44.0),Vec2::new(right_bottom.width()-30.0,24.0)),next,14.0,fade_col(TEXT,fx.alpha));
        fit_text(&p,Rect::from_min_size(egui::pos2(x,right_bottom.top()+71.0),Vec2::new(right_bottom.width()-30.0,20.0)),&info,12.0,fade_col(SUBTLE,fx.alpha));
        ui.add_space(20.0);
        if self.wave_loading { ui.spinner(); }
        if let Some(err) = self.wave_error.clone() {
            if Self::error_card(ui,fx,&err) { self.start_wave(); }
        }
        let list = self.wave_list.clone();
        if !list.is_empty() {
            ui.label(RichText::new("Треки волны").size(19.0).strong());
            ui.add_space(4.0);
            egui::ScrollArea::vertical().auto_shrink([false,false]).show(ui, |ui| self.track_rows(ui,fx,&list));
        }
    }

    /// Чип-переключатель «Микс».
    fn mix_chip(&mut self, ui: &mut egui::Ui, r: Rect, fx: &Fx) {
        let on = self.player.mix;
        if control(ui,r,if on {"Микс включён"} else {"Включить микс"},None,on,true,fx.alpha).clicked() {
            self.player.mix = !on;
            self.save_config();
            self.push_toast(if !on {"Микс включён · подбираем тональность и темп"} else {"Микс выключен"}, true);
        }
    }

    fn view_search(&mut self, ui: &mut egui::Ui, fx: &Fx) {
        Self::page_header(ui, fx, "Поиск", "Треки и публичные плейлисты");
        ui.add_space(16.0);

        let width = ui.available_width().min(850.0);
        let (field, _) = ui.allocate_exact_size(egui::vec2(width,54.0), Sense::hover());
        vgrad(ui.painter(),field,Rounding::same(17.0),vec![(0.0,fade_col(Color32::from_gray(30),fx.alpha)),(1.0,fade_col(Color32::from_gray(20),fx.alpha))]);
        let edit_rect = Rect::from_min_max(field.min+egui::vec2(48.0,0.0),field.max-egui::vec2(183.0,0.0));
        let edit = ui.put(edit_rect,egui::TextEdit::singleline(&mut self.search_query)
            .id(Id::new("track_search_input"))
            .hint_text(match self.search_tab { SearchTab::Tracks => "Трек или исполнитель", SearchTab::Playlists => "Название плейлиста" })
            .margin(Margin::ZERO)
            .desired_width(edit_rect.width())
            .min_size(edit_rect.size())
            .vertical_align(egui::Align::Center)
            .font(FontId::proportional(15.0))
            .text_color(TEXT)
            .frame(false));
        let focus = ui.ctx().animate_bool_with_time(edit.id.with("focus"),edit.has_focus(),0.15);
        ui.painter().rect_stroke(field.shrink(0.5),17.0,Stroke::new(1.0_f32,fade_col(Color32::from_gray((49.0+32.0*focus) as u8),fx.alpha)));
        ui.painter().text(field.left_center()+egui::vec2(26.0,0.0),Align2::CENTER_CENTER,ic::MAGNIFY,icon_id(18.0),fade_col(SUBTLE,fx.alpha));
        let find = Rect::from_center_size(field.right_center()-egui::vec2(48.0,0.0),egui::vec2(80.0,36.0));
        let paste = Rect::from_center_size(find.left_center()-egui::vec2(44.0,0.0),egui::vec2(77.0,36.0));
        if control(ui,paste,"Вставить",None,false,true,fx.alpha).clicked() && let Some(text) = read_clipboard() {
            self.search_query = text;
            edit.request_focus();
        }
        if control(ui,find,"Найти",None,true,!self.search_query.trim().is_empty(),fx.alpha).clicked()
            || ui.is_enabled() && edit.lost_focus() && ui.input(|i|i.key_pressed(egui::Key::Enter)) {
            self.trigger_search();
        }
        ui.add_space(18.0);

        let (tabs, _) = ui.allocate_exact_size(egui::vec2(width,34.0),Sense::hover());
        for (index, (tab,label)) in [(SearchTab::Tracks,"Треки"),(SearchTab::Playlists,"Плейлисты")].into_iter().enumerate() {
            let rect = Rect::from_min_size(tabs.min+egui::vec2(index as f32*115.0,0.0),egui::vec2(105.0,34.0));
            if control(ui,rect,label,None,self.search_tab==tab,true,fx.alpha).clicked() && self.search_tab != tab {
                self.search_tab = tab;
                if self.search_query.trim().is_empty() {
                    self.search_request = self.search_request.wrapping_add(1);
                    self.loading = false;
                    self.last_search = None;
                    self.api_error = None;
                    self.search_results.clear();
                    self.playlist_results.clear();
                } else { self.trigger_search(); }
            }
        }
        ui.add_space(16.0);

        if self.loading {
            ui.vertical_centered(|ui| {
                ui.add_space(36.0);
                ui.spinner();
                ui.add_space(6.0);
                ui.label(RichText::new("Ищем\u{2026}").color(SUBTLE).size(13.0));
            });
            return;
        }
        if let Some(err) = self.api_error.clone() {
            if Self::error_card(ui, fx, &err) {
                self.trigger_search();
            }
            return;
        }
        if self.search_tab == SearchTab::Playlists && !self.playlist_results.is_empty() {
            self.view_playlist_results(ui, fx);
            return;
        }
        let list = if self.search_tab == SearchTab::Tracks { self.search_results.clone() } else { Vec::new() };
        if list.is_empty() {
            ui.vertical_centered(|ui| {
                ui.add_space(54.0);
                ui.label(RichText::new(if self.last_search.is_some() { "По этому запросу ничего не найдено" } else { "Введите запрос и нажмите Enter" }).color(fade_col(SUBTLE, fx.alpha)).size(14.0));
            });
            return;
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            self.track_rows(ui, fx, &list);
        });
    }

    fn view_playlist_results(&mut self, ui: &mut egui::Ui, fx: &Fx) {
        let results = self.playlist_results.clone();
        egui::ScrollArea::vertical().id_salt("sc-playlist-search").show(ui, |ui| {
            for item in results {
                let (r, action) = ui.allocate_exact_size(egui::vec2(ui.available_width(),58.0),Sense::click());
                action.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button,true,&item.title));
                let hover = ui.ctx().animate_bool_with_time(action.id.with("hover"),action.hovered() || action.has_focus(),0.15);
                ui.painter().rect_filled(r,11.0,fade_col(Color32::from_gray(17+(11.0*hover) as u8),fx.alpha));
                let cover = Rect::from_center_size(r.left_center() + egui::vec2(25.0, 0.0), Vec2::splat(36.0));
                if ui.is_rect_visible(cover) {
                    self.paint_cover(ui.painter(), cover, 9.0, item.artwork.as_deref(), playlist_colors(&item.title), fx.alpha);
                }
                let first = Rect::from_min_max(r.min+egui::vec2(49.0,4.0),egui::pos2(r.right()-30.0,r.top()+30.0));
                fit_text(ui.painter(),first,&item.title,15.0,TEXT);
                fit_text(ui.painter(),first.translate(egui::vec2(0.0,23.0)),&format!("{} · {} треков",item.author,item.count),12.0,SUBTLE);
                ui.painter().text(r.right_center()-egui::vec2(15.0,0.0),Align2::CENTER_CENTER,"›",FontId::proportional(20.0),SUBTLE);
                if action.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { self.open_remote(RemoteTarget::Playlist(item.id)); }
            }
        });
    }

    fn open_artist(&mut self, track: &Track) { self.open_remote(RemoteTarget::Author(Box::new(track.clone()))); }

    fn open_remote(&mut self, target: RemoteTarget) {
        if self.view != View::SoundCloudPage { self.remote_back = self.view; }
        self.set_view(View::SoundCloudPage);
        self.add_menu = None;
        self.remote_request = self.remote_request.wrapping_add(1);
        self.remote_target = Some(target.clone());
        self.remote_page = None;
        self.remote_error = None;
        let request = self.remote_request;
        self.with_soundcloud(move |client| {
            let result = match target {
                RemoteTarget::Playlist(id) => discovery::load_playlist(client,id),
                RemoteTarget::Author(track) => discovery::load_author(client,&track),
            };
            ApiMsg::RemoteResult(request,result)
        });
    }

    fn view_soundcloud(&mut self, ui: &mut egui::Ui, fx: &Fx) {
        let (back, _) = ui.allocate_exact_size(egui::vec2(85.0,30.0),Sense::hover());
        if control(ui,back,"Назад",None,false,true,fx.alpha).clicked() {
            self.set_view(self.remote_back);
            return;
        }
        ui.add_space(16.0);
        if let Some(error) = self.remote_error.clone() {
            if Self::error_card(ui,fx,&error) && let Some(target) = self.remote_target.clone() { self.open_remote(target); }
            return;
        }
        let Some(page) = self.remote_page.as_ref() else { ui.spinner(); return; };
        let (title, subtitle, tracks, artwork) = (page.title.clone(), page.subtitle.clone(), page.tracks.clone(), page.artwork.clone());
        if matches!(self.remote_target, Some(RemoteTarget::Playlist(_))) {
            let art = artwork::playlist_cover(artwork.as_deref(), &tracks);
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(66.0), Sense::hover());
                self.paint_cover(ui.painter(), rect, 14.0, art.as_deref(), playlist_colors(&title), fx.alpha);
                ui.vertical(|ui| Self::page_header(ui,fx,&title,&subtitle));
            });
        } else {
            Self::page_header(ui,fx,&title,&subtitle);
        }
        ui.add_space(14.0);
        if tracks.is_empty() {
            ui.label(RichText::new("Нет доступных треков для воспроизведения.").color(SUBTLE));
            return;
        }
        let (bar, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(),38.0),Sense::hover());
        let play = Rect::from_min_size(bar.min,egui::vec2(118.0,36.0));
        if control(ui,play,"Слушать",None,true,true,fx.alpha).clicked() { self.play_list(tracks.clone(),0); }
        if matches!(self.remote_target,Some(RemoteTarget::Playlist(_))) {
            let save = Rect::from_min_size(play.right_top()+egui::vec2(10.0,0.0),egui::vec2(178.0,36.0));
            if control(ui,save,"Сохранить в медиатеку",None,false,true,fx.alpha).clicked() {
                self.store_imported_playlist(title,tracks,0, artwork);
                return;
            }
        }
        ui.add_space(10.0);
        egui::ScrollArea::vertical().id_salt(("sc-page",self.remote_request)).auto_shrink([false,false]).show(ui, |ui| self.track_rows(ui,fx,&tracks));
    }

    fn view_liked(&mut self, ui: &mut egui::Ui, fx: &Fx) {
        let n = self.config.liked.len();
        Self::page_header(ui, fx, "Лайкнутые треки", &format!("{} треков \u{2022} сохранено на этом компьютере", n));
        ui.add_space(16.0);
        let list = self.config.liked.clone();
        if list.is_empty() {
            ui.vertical_centered(|ui| {
                ui.add_space(36.0);
                let (r, _) = ui.allocate_exact_size(Vec2::splat(116.0), Sense::hover());
                vgrad(ui.painter(), r, Rounding::same(58.0), vec![(0.0, fade_col(CARD_H, fx.alpha)), (1.0, fade_col(CARD, fx.alpha))]);
                ui.painter().text(r.center(), Align2::CENTER_CENTER, ic::HEART, icon_id(46.0), fade_col(GREEN, fx.alpha));
                ui.add_space(14.0);
                ui.label(RichText::new("Нажимай \u{2665} у треков \u{2014} они появятся здесь").color(fade_col(SUBTLE, fx.alpha)).size(14.0));
            });
            return;
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            self.track_rows(ui, fx, &list);
        });
    }

    // ---- страница плейлиста ----
    fn view_playlist(&mut self, ui: &mut egui::Ui, fx: &Fx, id: u64) {
        let (name, count, pl_tracks, art) = match self.playlist(id) {
            Some(p) => (p.name.clone(), p.tracks.len(), p.tracks.clone(), artwork::playlist_cover(p.artwork.as_deref(), &p.tracks)),
            None => {
                Self::page_header(ui, fx, "Плейлист", "не найден");
                return;
            }
        };
        let w = ui.available_width();
        // ---- hero плейлиста ----
        let (hr, _) = ui.allocate_exact_size(Vec2::new(w, 164.0), Sense::hover());
        let (c1, c2) = playlist_colors(&name);
        lens(ui.painter(), hr, 20.0, fx.alpha);

        // обложка плейлиста
        let cover = Rect::from_min_size(egui::pos2(hr.left() + 26.0, hr.center().y - 54.0), Vec2::splat(108.0));
        soft_shadow(ui.painter(), cover, Rounding::same(14.0), fx.alpha);
        self.paint_cover(ui.painter(), cover, 16.0, art.as_deref(), (c1, c2), fx.alpha);
        // заголовок
        ui.painter().text(egui::pos2(hr.left() + 160.0, hr.top() + 28.0), Align2::LEFT_TOP, "ПЛЕЙЛИСТ", FontId::proportional(10.5), fade_col(gray_alpha(255, 140), fx.alpha));
        fit_text(ui.painter(),Rect::from_min_max(hr.min+egui::vec2(160.0,44.0),egui::pos2(hr.right()-24.0,hr.top()+88.0)),&name,30.0,fade_col(TEXT,fx.alpha));
        ui.painter().text(egui::pos2(hr.left() + 160.0, hr.bottom() - 32.0), Align2::LEFT_CENTER, format!("{} треков", count), FontId::proportional(12.0), fade_col(SUBTLE, fx.alpha));

        ui.add_space(10.0);
        let (bar, _) = ui.allocate_exact_size(Vec2::new(w, 54.0), Sense::hover());
        let [play, mix, export, delete] = playlist_actions(bar);
        if control(ui,play,"Играть плейлист",None,true,!pl_tracks.is_empty(),fx.alpha).clicked() {
            self.play_list(pl_tracks.clone(),0);
        }
        self.mix_chip(ui, mix, fx);
        if control(ui,export,"Экспорт JSON",None,false,true,fx.alpha).clicked() { self.export_playlist(id); }
        if control(ui,delete,"Удалить плейлист",Some(ic::CLOSE),false,true,fx.alpha).clicked() { self.pending_delete = Some(id); }
        ui.add_space(8.0);

        if pl_tracks.is_empty() {
            ui.vertical_centered(|ui| {
                ui.add_space(30.0);
                ui.label(RichText::new("Добавляй треки кнопкой + из поиска или волны").color(fade_col(SUBTLE, fx.alpha)).size(13.5));
            });
            return;
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            self.playlist_rows(ui, fx, id, &pl_tracks);
        });
    }

    fn playlist_rows(&mut self, ui: &mut egui::Ui, fx: &Fx, _id: u64, list: &[Track]) {
        self.track_rows(ui,fx,list);
    }

    /// Карточка ошибки. true — нажали «Повторить».
    fn error_card(ui: &mut egui::Ui, fx: &Fx, msg: &str) -> bool {
        let max_w = ui.available_width().min(640.0);
        let text_w = (max_w - 150.0).max(120.0);
        let galley = ui.ctx().fonts(|f| f.layout(msg.to_owned(), FontId::proportional(13.0), fade_col(TEXT, fx.alpha), text_w));
        let gh = galley.rect.height();
        let h = (gh + 26.0).max(58.0);
        let (r, _) = ui.allocate_exact_size(Vec2::new(max_w, h), Sense::hover());
        ui.painter().rect_filled(r, Rounding::same(12.0), fade_col(gray_alpha(220, 22), fx.alpha));
        ui.painter().rect_stroke(r, Rounding::same(12.0), Stroke::new(1.0_f32, fade_col(gray_alpha(220, 55), fx.alpha)));
        ui.painter().text(egui::pos2(r.left() + 22.0, r.center().y), Align2::CENTER_CENTER, ic::ALERT, icon_id(15.0), fade_col(RED, fx.alpha));
        ui.painter().galley(egui::pos2(r.left() + 46.0, r.center().y - gh / 2.0), galley, TEXT);
        let btn = Rect::from_min_max(egui::pos2(r.right() - 116.0, r.center().y - 17.0), egui::pos2(r.right() - 12.0, r.center().y + 17.0));
        let bresp = ui.interact(btn, Id::new("err_retry"), Sense::click());
        let ba = ui.ctx().animate_value_with_time(Id::new("err_retry_a"), if bresp.hovered() { 1.0 } else { 0.0 }, 0.13);
        ui.painter().rect_filled(btn, Rounding::same(17.0), fade_col(gray_alpha(220, (38.0 + 45.0 * ba) as u8), fx.alpha));
        ui.painter().text(btn.center(), Align2::CENTER_CENTER, "Повторить", FontId::proportional(12.5), fade_col(lerp_col(RED, TEXT, ba * 0.4), fx.alpha));
        bresp.clicked()
    }

    // ---- строки треков ----
    fn track_rows(&mut self, ui: &mut egui::Ui, fx: &Fx, list: &[Track]) {
        let w = ui.available_width();
        let cur = ui.cursor();
        ui.painter().text(egui::pos2(cur.left() + 26.0, cur.top() + 10.0), Align2::CENTER_CENTER, "#", FontId::proportional(10.5), fade_col(SUBTLE, fx.alpha));
        ui.painter().text(egui::pos2(cur.left() + 52.0, cur.top() + 10.0), Align2::LEFT_CENTER, "НАЗВАНИЕ", FontId::proportional(10.5), fade_col(SUBTLE, fx.alpha));
        ui.painter().text(egui::pos2(cur.left() + w - 170.0, cur.top() + 10.0), Align2::LEFT_CENTER, "ТОНАЛЬНОСТЬ", FontId::proportional(10.5), fade_col(SUBTLE, fx.alpha));
        ui.painter().text(egui::pos2(cur.right() - 12.0, cur.top() + 10.0), Align2::RIGHT_CENTER, "ВРЕМЯ", FontId::proportional(10.5), fade_col(SUBTLE, fx.alpha));
        ui.painter().line_segment([egui::pos2(cur.left(), cur.top() + 22.0), egui::pos2(cur.left() + w, cur.top() + 22.0)], Stroke::new(1.0_f32, fade_col(line(), fx.alpha)));
        ui.add_space(28.0);
        for i in 0..list.len() {
            self.track_row_common(ui, fx, list, i);
        }
        ui.add_space(18.0);
    }

    /// Общая строка трека. show_add — показывать кнопку «+ в плейлист».
    fn track_row_common(&mut self, ui: &mut egui::Ui, fx: &Fx, list: &[Track], i: usize) {
        let track = &list[i];
        let id = ui.id().with(("track", track.id, i));
        let (rect,_) = ui.allocate_exact_size(egui::vec2(ui.available_width(),56.0),Sense::hover());
        if !ui.is_rect_visible(rect) { return; }
        let center = rect.center();
        let title_right = rect.right()-254.0;
        let play_hit = Rect::from_min_max(rect.min,egui::pos2(title_right,rect.top()+28.0));
        let number_hit = Rect::from_min_max(egui::pos2(rect.left(),rect.top()+28.0),egui::pos2(rect.left()+50.0,rect.bottom()));
        let number_play = ui.interact(number_hit,id.with("number"),Sense::click());
        let play = ui.interact(play_hit,id,Sense::click());
        play.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button,true,&track.title));
        let current = self.player.current().is_some_and(|cur|cur.id == track.id);
        let hovered = ui.rect_contains_pointer(rect) || play.has_focus();
        let highlight = ui.ctx().animate_bool_with_time(id.with("row"), hovered, 0.14);
        let selected = ui.ctx().animate_bool_with_time(id.with("current"), current, 0.20);
        let press = press_progress(ui, &play, true).max(press_progress(ui, &number_play, true));
        let painter = ui.painter().clone();
        let shade = egui::lerp((16.0 + 10.0 * highlight)..=35.0, selected) + 7.0 * press;
        painter.rect_filled(button_paint_rect(rect, press * 0.5), 11.0,
            fade_col(Color32::from_gray(shade.round() as u8), fx.alpha));
        let cover = Rect::from_center_size(egui::pos2(rect.left() + 25.0, center.y), Vec2::splat(36.0));
        self.paint_cover(&painter, cover, 8.0, track.artwork.as_deref(), track_colors(track), fx.alpha);
        if hovered || current {
            painter.rect_filled(cover, 8.0, fade_col(gray_alpha(10, 175), fx.alpha));
            painter.text(cover.center(), Align2::CENTER_CENTER, if current { ic::WAVEFORM } else { ic::PLAY },
                icon_id(18.0), fade_col(TEXT, fx.alpha));
        }
        let text = Rect::from_min_max(rect.min+egui::vec2(52.0,7.0),egui::pos2(title_right,rect.top()+28.0));
        fit_text(&painter,text,&track.title,14.0,fade_col(TEXT,fx.alpha));
        let artist = Rect::from_min_max(rect.min+egui::vec2(52.0,28.0),egui::pos2(title_right,rect.bottom()-4.0));
        let open_artist = ui.interact(artist,id.with("artist"),Sense::click());
        open_artist.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button,true,format!("Профиль: {}", track.artist)));
        let hover = open_artist.hovered() || open_artist.has_focus();
        fit_text(&painter,artist,&track.artist,12.0,fade_col(if hover { TEXT } else { SUBTLE },fx.alpha));
        if open_artist.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Другие треки автора").clicked() {
            self.open_artist(track);
        }
        if let Some(meta) = self.player.meta_of(track) {
            let pill = Rect::from_center_size(egui::pos2(rect.right()-211.0,center.y),egui::vec2(74.0,22.0));
            glass(&painter,pill,Rounding::same(11.0),fx.alpha);
            let details = if meta.bpm > 0.0 {format!("{} · {}",meta.camelot(),meta.bpm.round() as u32)} else {meta.camelot()};
            painter.text(pill.center(),Align2::CENTER_CENTER,details,FontId::monospace(10.0),fade_col(TEXT,fx.alpha));
        }
        ui.push_id(id,|ui| {
            let liked = self.is_liked(track);
            let heart = Rect::from_center_size(egui::pos2(rect.right()-108.0,center.y),Vec2::splat(29.0));
            if control(ui,heart,if liked {"Убрать из любимых"} else {"Добавить в любимые"},Some(if liked {ic::HEART} else {ic::HEART_O}),false,true,fx.alpha).clicked() { self.toggle_like(track); }
            let action = heart.translate(egui::vec2(35.0,0.0));
            if control(ui,action,"Добавить в плейлист",Some(ic::PLUS),false,true,fx.alpha).clicked() {
                self.open_add_menu(ui.ctx(), track, action.center());
            }
            if let View::Playlist(id) = self.view {
                let remove = heart.translate(egui::vec2(-35.0, 0.0));
                if control(ui,remove,"Убрать из плейлиста",Some(ic::CLOSE),false,true,fx.alpha).clicked() {
                    self.remove_from_playlist(id,&track.full_id());
                }
            }

        });
        painter.text(egui::pos2(rect.right()-13.0,center.y),Align2::RIGHT_CENTER,fmt_secs(track.duration),FontId::monospace(11.0),fade_col(SUBTLE,fx.alpha));
        if play.clicked() || number_play.clicked() {
            if current && !self.player.downloading { self.player.toggle(); }
            else { self.play_list(list.to_vec(),i); }
        }
    }

    // ---- попап «добавить в плейлист» ----
    fn open_add_menu(&mut self, ctx: &egui::Context, track: &Track, anchor: Pos2) {
        self.add_menu = Some((track.clone(), anchor));
        self.add_menu_frame = ctx.cumulative_pass_nr();
    }

    fn draw_add_menu(&mut self, ctx: &egui::Context) {
        let Some((track, anchor)) = self.add_menu.clone() else { return; };
        let pls: Vec<_> = self.config.playlists.iter().map(|p| {
            (p.id, trunc(&p.name, 25), p.tracks.iter().any(|entry| entry.id == track.id))
        }).collect();
        let list_height = (pls.len() as f32 * 36.0).min(234.0);
        let h = 90.0 + list_height;
        let w = 250.0;
        let screen = ctx.input(|i| i.screen_rect());
        let pos = Pos2::new(
            (anchor.x - w / 2.0).clamp(screen.left() + 8.0, screen.right() - w - 8.0),
            (anchor.y + 20.0).clamp(screen.top()+8.0,screen.bottom()-h-8.0),
        );
        let menu_rect = Rect::from_min_size(pos, Vec2::new(w, h));
        let mut close = false;
        let mut action: Option<u64> = None;
        let mut create_new = false;
        egui::Area::new(Id::new("add_menu_area"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .interactable(true)
            .show(ctx, |ui| {
                let (r, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
                lens(ui.painter(), r, 16.0, 1.0);
                ui.painter().text(egui::pos2(r.left() + 16.0, r.top() + 16.0), Align2::LEFT_CENTER, "ДОБАВИТЬ В ПЛЕЙЛИСТ", FontId::proportional(10.0), SUBTLE);
                let list = Rect::from_min_size(r.min+egui::vec2(12.0,33.0),egui::vec2(w-24.0,list_height));
                if list_height > 0.0 {
                    ui.scope_builder(egui::UiBuilder::new().max_rect(list),|ui| {
                        ui.set_clip_rect(list.intersect(ui.clip_rect()));
                        egui::ScrollArea::vertical().max_height(list_height).show(ui,|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            for (id, name, already_added) in &pls {
                                let (row,_) = ui.allocate_exact_size(egui::vec2(ui.available_width(),34.0),Sense::hover());
                                if ui.push_id(*id, |ui| control(ui, row, name, None, false, !already_added, 1.0)).inner.clicked() { action = Some(*id); }
                            }
                        });
                    });
                }
                let button = Rect::from_min_size(r.left_bottom()+egui::vec2(12.0,-46.0),egui::vec2(w-24.0,34.0));
                create_new = control(ui,button,"Новый плейлист",None,true,true,1.0).clicked();
                let _ = resp;
            });
        // клик вне меню — закрыть (но не тем же кликом, что открыл меню)
        let cur_frame = ctx.cumulative_pass_nr();
        if cur_frame > self.add_menu_frame {
            if ctx.input(|i| i.pointer.any_click()) {
                if let Some(p) = ctx.input(|i| i.pointer.latest_pos()) {
                    if !menu_rect.contains(p) {
                        close = true;
                    }
                }
            }
        }
        if close || ctx.input(|i|i.key_pressed(egui::Key::Escape)) {
            self.add_menu = None;
        }
        if let Some(id) = action {
            self.add_to_playlist(id, &track);
            self.add_menu = None;
        }
        if create_new {
            let name = format!("Плейлист {}", self.config.playlists.len() + 1);
            self.store_imported_playlist(name, vec![track], 0, None);
            self.add_menu = None;
        }
    }

    // ---- нижний плеер-бар: фиксированные зоны (иконка громкости не вылезает) ----
    fn paint_cover(&mut self, painter: &egui::Painter, rect: Rect, radius: f32, url: Option<&str>, colors: (Color32, Color32), alpha: f32) {
        if let Some(texture) = self.covers.texture(painter.ctx(), url) {
            textured(painter, rect, radius, texture, alpha);
        } else {
            let (a, b) = colors;
            vgrad(painter, rect, Rounding::same(radius), vec![(0.0, fade_col(a, alpha)), (1.0, fade_col(b, alpha))]);
            painter.text(rect.center(), Align2::CENTER_CENTER, ic::MUSIC, icon_id(rect.width() * 0.42), fade_col(TEXT, alpha * 0.84));
        }
        painter.rect_stroke(rect.shrink(0.5), radius, Stroke::new(1.0_f32, fade_col(gray_alpha(255, 38), alpha)));
    }

    fn draw_player_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("transport")
            .show_separator_line(false)
            .exact_height(94.0)
            .frame(egui::Frame::none())
            .show(ctx, |ui| {
                if self.update_modal_open() { ui.disable(); }
                let (area, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 94.0), Sense::hover());
                let p = ui.painter().clone();
                let layout = TransportLayout::new(area);
                let current = self.player.current().cloned();
                let dur = self.player.duration();
                let pos = self.player.position().min(dur);
                let waiting = self.player.waiting_for_smart();
                let active = current.is_some() && !self.player.downloading && !waiting;
                let cover = Rect::from_center_size(egui::pos2(area.left() + 46.0, area.center().y), Vec2::splat(48.0));
                let (a,b) = current.as_ref().map(track_colors).unwrap_or((Color32::from_gray(43), CARD));
                self.paint_cover(&p, cover, 13.0, current.as_ref().and_then(|track| track.artwork.as_deref()), (a, b), 1.0);
                let title = current.as_ref().map(|t| t.title.as_str()).unwrap_or("Сейчас ничего не играет");
                let wave_waiting = self.player.waiting_for_wave();
                let artist = if waiting { if self.smart_loading { "Подбираем похожие треки…" } else { "Ищем дальше · повторим автоматически" } }
                    else if wave_waiting && self.wave_loading { "Подбираем треки для волны…" }
                    else if wave_waiting && self.wave_retry.exhausted() { "Волна ждёт обновления" }
                    else if self.player.measuring_loudness() { "Измеряем громкость трека…" }
                    else { current.as_ref().map(|t| t.artist.as_str()).unwrap_or("Выберите трек или запустите волну") };
                let text_left = cover.right() + 13.0;
                let text_right = layout.add.left() - 10.0;
                fit_text(&p, Rect::from_min_max(egui::pos2(text_left,area.center().y - 18.0), egui::pos2(text_right,area.center().y+1.0)), title, 14.0,TEXT);
                let recommended=current.as_ref().is_some_and(|t|self.smart_ids.contains(&t.id));
                let credit=if recommended { format!("Рекомендация · {artist}") } else { artist.to_owned() };
                fit_text(&p, Rect::from_min_max(egui::pos2(text_left,area.center().y+3.0), egui::pos2(text_right,area.center().y+20.0)), &credit, 12.0,SUBTLE);
                let center = layout.timeline.center().x;
                let prev = Rect::from_center_size(egui::pos2(center-52.0,area.top()+31.0), Vec2::splat(36.0));
                let play = Rect::from_center_size(egui::pos2(center,area.top()+31.0),Vec2::splat(44.0));
                let next = prev.translate(egui::vec2(104.0,0.0));
                let sh = Rect::from_center_size(egui::pos2(center-100.0,area.top()+31.0),Vec2::splat(34.0));
                let mode=self.config.shuffle;
                let response=control(ui,sh,mode.label(),Some(""),mode!=shuffle::Mode::Off,true,1.0)
                    .on_hover_text(format!("Следующий режим: {}. Для плейлистов и других списков треков.",mode.next().label()));
                paint_shuffle_icon(&p,sh,mode,self.smart_loading);
                if response.clicked() { self.cycle_shuffle(); }

                if control(ui,prev,"Предыдущий трек",Some(ic::PREV),false,active || waiting,1.0).clicked() { self.player.prev(); }
                let playing = active && !self.player.paused && !wave_waiting;
                if control(ui,play,if playing {"Пауза"} else {"Воспроизвести"},Some(if playing {ic::PAUSE} else {ic::PLAY}),true,!self.player.downloading && !waiting,1.0).clicked() {
                    if active { self.player.toggle(); } else if current.is_none() && !self.wave_loading { self.start_wave(); }
                }
                if control(ui,next,"Следующий трек",Some(ic::NEXT),false,current.is_some() && (!self.player.downloading || self.player.smart_continuation),1.0).clicked() { self.skip_current_track(); }
                let progress = if self.player.downloading { self.player.download_progress } else if dur.is_zero() {0.0} else { pos.as_secs_f32()/dur.as_secs_f32() };
                let time_y = layout.timeline.center().y;
                let start = if self.player.measuring_loudness() { "LUFS…".into() } else if self.player.downloading {format!("{:.0}%", progress*100.0)} else {fmt_dur(pos)};
                p.text(egui::pos2(layout.timeline.left()-9.0,time_y),Align2::RIGHT_CENTER,start,FontId::monospace(11.0),SUBTLE);
                p.text(egui::pos2(layout.timeline.right()+9.0,time_y),Align2::LEFT_CENTER,fmt_dur(dur),FontId::monospace(11.0),SUBTLE);
                let (seek, time) = slider_at(ui, layout.timeline, "Перемотка", progress, active && !wave_waiting && !dur.is_zero());
                if (seek.clicked() || seek.drag_stopped()) && let Some(t) = time {
                    self.player.seek(dur.mul_f32(t.min(0.998)));
                    self.listen.reposition(self.player.position());
                }
                if control(ui, layout.add, "Добавить текущий трек в плейлист", Some(ic::PLUS), false, current.is_some(), 1.0).clicked()
                    && let Some(track) = &current {
                    self.open_add_menu(ctx, track, layout.add.center());
                }
                if control(ui, layout.queue, "Очередь воспроизведения", Some(ic::QUEUE), self.queue_open, current.is_some(), 1.0).clicked() {
                    self.queue_open = !self.queue_open;
                }
                if control(ui,layout.eq,"Эквалайзер",Some(ic::TUNE),self.player.eq.snapshot().enabled,true,1.0).clicked() {
                    self.settings_open = false; self.eq_open = !self.eq_open;
                }
                let muted = self.player.volume <= 0.0;
                if control(ui,layout.mute,if muted {"Включить звук"} else {"Выключить звук"},Some(if muted {ic::VOL_MUTE} else {ic::VOL_HIGH}),false,true,1.0).clicked() {
                    if muted { self.player.set_volume(self.volume_before_mute); }
                    else { self.volume_before_mute = self.player.volume; self.player.set_volume(0.0); }
                }
                let (volume_resp, volume) = slider_at(ui, layout.volume, "Громкость", self.player.volume, true);
                if (volume_resp.clicked() || volume_resp.dragged()) && let Some(v) = volume {
                    self.player.set_volume(v);
                    if v > 0.0 { self.volume_before_mute = v; }
                }
                if volume_resp.clicked() || volume_resp.drag_stopped() { self.save_config(); }
                p.text(egui::pos2(area.right()-20.0, layout.volume.center().y),Align2::RIGHT_CENTER,format!("{:.0}%",self.player.volume*100.0),FontId::monospace(11.0),SUBTLE);
            });
    }

    fn draw_queue_panel(&mut self, ctx: &egui::Context) {
        let Some(track) = self.player.current().cloned() else { return; };
        egui::TopBottomPanel::bottom("transport_detail").exact_height(174.0)
            .frame(egui::Frame::none()).show(ctx, |ui| {
            if self.update_modal_open() { ui.disable(); }
            let (bounds, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 174.0), Sense::hover());
            let width = (bounds.width() - 40.0).min(840.0);
            let r = Rect::from_center_size(bounds.center(), egui::vec2(width, 158.0));
            lens(ui.painter(), r, 20.0, 1.0);
            ui.painter().text(r.left_top() + egui::vec2(19.0, 24.0), Align2::LEFT_CENTER, "Очередь воспроизведения", display_font(17.0), TEXT);
            let close = Rect::from_center_size(r.right_top() + egui::vec2(-24.0, 23.0), Vec2::splat(28.0));
            if control(ui, close, "Свернуть панель", Some(ic::CLOSE), false, true, 1.0).clicked() {
                self.queue_open = false;
            }
            let content = Rect::from_min_max(r.min + egui::vec2(16.0, 45.0), r.max - egui::vec2(16.0, 10.0));
            let start = self.player.index.map_or(self.player.queue.len(), |i| i + 1);
            let tracks: Vec<_> = self.player.queue[start..].to_vec();
            if tracks.is_empty() {
                let message = if self.smart_loading { "Подбираем похожие треки…" } else { "В очереди больше нет треков" };
                ui.painter().text(content.center(), Align2::CENTER_CENTER, message, FontId::proportional(14.0), SUBTLE);
            }
            ui.scope_builder(egui::UiBuilder::new().max_rect(content), |ui| {
                ui.set_clip_rect(content.intersect(ui.clip_rect()));
                egui::ScrollArea::vertical().id_salt(("queue_dock", self.smart_request, track.id))
                    .max_height(content.height()).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (i, next) in tracks.iter().enumerate() {
                        let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width() - 12.0, 31.0), Sense::hover());
                        if !ui.is_rect_visible(row) { continue; }
                        let cover = Rect::from_min_size(row.min + egui::vec2(0.0, 2.0), Vec2::splat(27.0));
                        self.paint_cover(ui.painter(), cover, 6.0, next.artwork.as_deref(), track_colors(next), 1.0);
                        let add = Rect::from_center_size(row.right_center() - egui::vec2(15.0, 0.0), Vec2::splat(27.0));
                        let label = if self.smart_ids.contains(&next.id) {
                            format!("{} · {}  /  Рекомендация", next.title, next.artist)
                        } else { format!("{} · {}", next.title, next.artist) };
                        fit_text(ui.painter(), Rect::from_min_max(row.min + egui::vec2(36.0, 0.0), egui::pos2(add.left() - 8.0, row.bottom())), &label, 13.0, TEXT);
                        if ui.push_id((i, next.id), |ui| control(ui, add, "Добавить в плейлист", Some(ic::PLUS), false, true, 1.0)).inner.clicked() {
                            self.open_add_menu(ctx, next, add.center());
                        }
                    }
                });
            });
        });
    }

    // ---- ЭКВАЛАЙЗЕР: детальный, как в Яндекс.Музыке ----
    fn draw_eq(&mut self, ctx: &egui::Context) {
        if !self.eq_open {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.eq_open = false;
        }
        let screen = ctx.input(|i| i.screen_rect());
        // затемнение фона (scrim)
        egui::Area::new(Id::new("eq_scrim"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.left_top())
            .interactable(true)
            .show(ctx, |ui| {
                let (r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter().rect_filled(r, Rounding::ZERO, gray_alpha(0, 150));
                if resp.clicked() {
                    self.eq_open = false;
                }
            });
        egui::Window::new("eq")
            .id(Id::new("eq_win"))
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .order(egui::Order::Foreground)
            .pivot(Align2::CENTER_CENTER)
            .current_pos(screen.center())
            .frame(
                egui::Frame::default()
                    .fill(CARD)
                    .rounding(Rounding::same(18.0))
                    .stroke(Stroke::new(1.0_f32, line()))
                    .inner_margin(Margin::symmetric(26.0, 22.0)),
            )
            .show(ctx, |ui| {
                ui.set_min_width(620.0);
                let anim = ui.ctx().animate_value_with_time(Id::new("eq_win_a"), 1.0, 0.25);
                let a = ease_out(anim);
                ui.add_space((1.0 - a) * 24.0);

                // заголовок + переключатель
                let mut eqd = self.player.eq.snapshot();
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new("Эквалайзер").strong().size(19.0).color(TEXT));
                        ui.label(RichText::new("10 полос \u{2022} применяется к звуку на лету").size(11.5).color(SUBTLE));
                    });
                    let on = eqd.enabled;
                    let nstate = self.switch(ui, Id::new("eq_sw"), on);
                    if nstate != on {
                        eqd.enabled = nstate;
                    }
                    let (xr, xresp) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
                    let xa = ui.ctx().animate_value_with_time(Id::new("eq_close"), if xresp.hovered() { 1.0 } else { 0.0 }, 0.13);
                    ui.painter().circle_filled(xr.center(), 15.0, gray_alpha(255, (13.0 + 20.0 * xa) as u8));
                    ui.painter().text(xr.center(), Align2::CENTER_CENTER, ic::CLOSE, icon_id(13.0), lerp_col(SUBTLE, TEXT, xa));
                    if xresp.clicked() {
                        self.eq_open = false;
                    }
                });
                ui.add_space(14.0);

                // ---- вертикальные ползунки ----
                let eq_h = 210.0;
                let col_w = 46.0;
                let total_w = dsp::EQ_BANDS.len() as f32 * col_w;
                let (area, _) = ui.allocate_exact_size(Vec2::new(total_w, eq_h + 30.0), Sense::hover());
                let ox = area.left();
                let oy_c = area.center().y - 15.0;
                // сетка дБ
                for db in [-12i32, -6, 0, 6, 12] {
                    let y = oy_c - db as f32 / 12.0 * (eq_h / 2.0);
                    ui.painter().line_segment(
                        [egui::pos2(ox + 2.0, y), egui::pos2(ox + total_w - 2.0, y)],
                        Stroke::new(1.0_f32, if db == 0 { gray_alpha(255, 30) } else { gray_alpha(255, 10) }),
                    );
                    ui.painter().text(egui::pos2(ox - 6.0, y), Align2::RIGHT_CENTER, format!("{:+}", db), FontId::proportional(8.5), SUBTLE);
                }
                // точки-ползунки
                let pts: Vec<Pos2> = dsp::EQ_BANDS
                    .iter()
                    .enumerate()
                    .map(|(i, _)| {
                        let cx = ox + i as f32 * col_w + col_w / 2.0;
                        let v = eqd.gains_db[i];
                        Pos2::new(cx, oy_c - v / 12.0 * (eq_h / 2.0))
                    })
                    .collect();
                // кривая через ползунки (Catmull-Rom)
                let eq_area = Rect::from_min_max(
                    Pos2::new(ox, area.top()),
                    Pos2::new(ox + total_w, area.bottom()),
                );
                self.draw_eq_curve(ui, &pts, eq_area);
                // колонки
                for i in 0..10 {
                    let cx = pts[i].x;
                    let col = Rect::from_center_size(egui::pos2(cx, oy_c), Vec2::new(30.0, eq_h));
                    let hit = ui.interact(col, Id::new(("eq_band", i)), Sense::click_and_drag());
                    let hov = hit.hovered() || hit.dragged();
                    // трек
                    let tw = if hov { 8.0 } else { 6.0 };
                    ui.painter().rect_filled(
                        Rect::from_center_size(egui::pos2(cx, oy_c), Vec2::new(tw, eq_h)),
                        Rounding::same(tw / 2.0),
                        gray_alpha(255, (20.0 + if hov { 16.0 } else { 0.0 }) as u8),
                    );
                    // заполнение от нуля до значения
                    let v = eqd.gains_db[i];
                    let vy = oy_c - v / 12.0 * (eq_h / 2.0);
                    let top = vy.min(oy_c);
                    let hgt = (oy_c - vy).abs();
                    if hgt > 0.5 {
                        let fill = Rect::from_min_size(egui::pos2(cx - tw / 2.0, top), Vec2::new(tw, hgt));
                        vgrad(ui.painter(), fill, Rounding::same(tw / 2.0), vec![(0.0, GREEN), (1.0, GREEN_D)]);
                    }
                    // ручка
                    ui.painter().circle_filled(pts[i], if hov { 8.0 } else { 6.5 }, Color32::WHITE);
                    ui.painter().circle_filled(pts[i], if hov { 6.5 } else { 5.0 }, GREEN);
                    // подпись частоты
                    let lbl = if dsp::EQ_BANDS[i] >= 1000.0 {
                        format!("{:.0}k", dsp::EQ_BANDS[i] / 1000.0)
                    } else {
                        format!("{:.0}", dsp::EQ_BANDS[i])
                    };
                    ui.painter().text(egui::pos2(cx, area.bottom() - 8.0), Align2::CENTER_CENTER, lbl, FontId::proportional(9.5), if hov { TEXT } else { SUBTLE });
                    // дБ над ручкой
                    if hov {
                        let bubble = Rect::from_center_size(egui::pos2(cx, vy - 18.0), Vec2::new(40.0, 18.0));
                        ui.painter().rect_filled(bubble, Rounding::same(9.0), CARD_H);
                        ui.painter().text(bubble.center(), Align2::CENTER_CENTER, format!("{:+.1}", v), FontId::proportional(9.5), TEXT);
                    }
                    if hit.dragged() {
                        if let Some(p) = hit.interact_pointer_pos() {
                            let dv = ((oy_c - p.y) / (eq_h / 2.0) * 12.0).clamp(-12.0, 12.0);
                            eqd.gains_db[i] = dv;
                        }
                    }
                    if hit.clicked() && !hit.dragged() {
                        if (hit.interact_pointer_pos().map(|p| (p.y - pts[i].y).abs() < 10.0)).unwrap_or(false) {
                            eqd.gains_db[i] = 0.0;
                        }
                    }
                }
                ui.add_space(10.0);

                // ---- пресеты ----
                ui.horizontal(|ui| {
                    ui.label(RichText::new("ПРЕСЕТЫ").size(10.0).color(SUBTLE));
                });
                ui.add_space(6.0);
                let presets: &[(&str, [f32; 10])] = &[
                    ("Плоский", [0.0; 10]),
                    ("Басы", [6.0, 5.0, 4.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
                    ("Вокал", [-2.0, -1.0, 0.0, 2.0, 4.0, 4.0, 2.0, 0.0, -1.0, -2.0]),
                    ("Электроника", [5.0, 4.0, 1.0, 0.0, -2.0, 1.0, 2.0, 3.0, 4.0, 5.0]),
                    ("Рок", [4.0, 3.0, 1.0, 0.0, -1.0, 1.0, 3.0, 4.0, 3.0, 2.0]),
                    ("Акустика", [3.0, 2.0, 0.0, 1.0, 2.0, 3.0, 2.0, 1.0, 2.0, 3.0]),
                    ("Ночь", [-3.0, -2.0, 0.0, 2.0, 3.0, 3.0, 2.0, 1.0, -1.0, -3.0]),
                ];
                ui.horizontal(|ui| {
                    for (name, gains) in presets {
                        let active = *gains == eqd.gains_db;
                        let (r, resp) = ui.allocate_exact_size(Vec2::new(92.0, 30.0), Sense::click());
                        let a = ui.ctx().animate_value_with_time(Id::new(("preset", name)), if resp.hovered() { 1.0 } else { 0.0 }, 0.12);
                        if active {
                            hgrad(ui.painter(), r, Rounding::same(15.0), vec![(0.0, GREEN), (1.0, TEAL)]);
                            ui.painter().text(r.center(), Align2::CENTER_CENTER, *name, FontId::proportional(11.5), Color32::BLACK);
                        } else {
                            glass(ui.painter(), r, Rounding::same(15.0), 0.5 + 0.5 * a);
                            ui.painter().text(r.center(), Align2::CENTER_CENTER, *name, FontId::proportional(11.5), lerp_col(SUBTLE, TEXT, a));
                        }
                        if resp.clicked() {
                            eqd.gains_db = *gains;
                            self.push_toast(&format!("Пресет «{}» применён", name), true);
                        }
                    }
                });
                ui.add_space(12.0);

                // ---- преамп ----
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Преамп").size(12.0).color(TEXT));
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(220.0, 20.0), Sense::click_and_drag());
                    let ha = ui.ctx().animate_value_with_time(Id::new("preamp"), if resp.hovered() || resp.dragged() { 1.0 } else { 0.0 }, 0.12);
                    let bh = 4.0 + 2.0 * ha;
                    let bar = Rect::from_center_size(r.center(), Vec2::new(r.width(), bh));
                    let v = (eqd.preamp_db + 12.0) / 24.0;
                    ui.painter().rect_filled(bar, Rounding::same(bh / 2.0), gray_alpha(255, 26));
                    let fill = Rect::from_min_size(bar.min, Vec2::new(bar.width() * v, bar.height()));
                    hgrad(ui.painter(), fill, Rounding::same(bh / 2.0), vec![(0.0, GREEN_D), (1.0, GREEN)]);
                    ui.painter().circle_filled(egui::pos2(bar.left() + bar.width() * v, bar.center().y), 5.0, Color32::WHITE);
                    if resp.clicked() || resp.dragged() {
                        if let Some(pt) = resp.interact_pointer_pos() {
                            let x = ((pt.x - bar.left()) / bar.width()).clamp(0.0, 1.0);
                            eqd.preamp_db = x * 24.0 - 12.0;
                        }
                    }
                    ui.label(RichText::new(format!("{:+.1} дБ", eqd.preamp_db)).monospace().size(10.5).color(SUBTLE));
                });
                ui.add_space(6.0);
                // применяем локальные изменения к живому EQ + конфигу
                let snap = self.player.eq.snapshot();
                if eqd != snap {
                    let (en, pre, gains) = (eqd.enabled, eqd.preamp_db, eqd.gains_db);
                    self.player.eq.with(|d| {
                        d.enabled = en;
                        d.preamp_db = pre;
                        d.gains_db = gains;
                    });
                }
                if eqd.enabled != self.config.eq.enabled
                    || eqd.preamp_db != self.config.eq.preamp_db
                    || eqd.gains_db != self.config.eq.gains
                {
                    self.config.eq.enabled = eqd.enabled;
                    self.config.eq.preamp_db = eqd.preamp_db;
                    self.config.eq.gains = eqd.gains_db;
                    self.save_config();
                }
            });
    }

    /// Плавная кривая через ползунки EQ (Catmull-Rom).
    fn draw_eq_curve(&mut self, ui: &mut egui::Ui, pts: &[Pos2], area: Rect) {
        if pts.len() < 2 {
            return;
        }
        let on = self.player.eq.snapshot().enabled;
        let col = if on { GREEN } else { SUBTLE };
        let catmull = |p0: Pos2, p1: Pos2, p2: Pos2, p3: Pos2, t: f32| -> Pos2 {
            let t2 = t * t;
            let t3 = t2 * t;
            Pos2::new(
                0.5 * ((2.0 * p1.x) + (-p0.x + p2.x) * t + (2.0 * p0.x - 5.0 * p1.x + 4.0 * p2.x - p3.x) * t2 + (-p0.x + 3.0 * p1.x - 3.0 * p2.x + p3.x) * t3),
                0.5 * ((2.0 * p1.y) + (-p0.y + p2.y) * t + (2.0 * p0.y - 5.0 * p1.y + 4.0 * p2.y - p3.y) * t2 + (-p0.y + 3.0 * p1.y - 3.0 * p2.y + p3.y) * t3),
            )
        };
        let mut path: Vec<Pos2> = Vec::new();
        for i in 0..pts.len() {
            let p0 = pts[i.saturating_sub(1)];
            let p1 = pts[i];
            let p2 = pts[(i + 1).min(pts.len() - 1)];
            let p3 = pts[(i + 2).min(pts.len() - 1)];
            for s in 0..12 {
                let t = s as f32 / 12.0;
                path.push(catmull(p0, p1, p2, p3, t));
            }
        }
        path.push(pts[pts.len() - 1]);
        // заливка: корректные полосы-квады (по 2 треугольника на сегмент)
        let base_y = area.bottom() - 14.0;
        let clip = ui.clip_rect().intersect(area);
        let mut mesh = Mesh::default();
        let fill = gray_alpha(col.r(), 30);
        for w in path.windows(2) {
            let a = w[0];
            let b = w[1];
            let base = mesh.vertices.len() as u32;
            mesh.colored_vertex(a, fill);
            mesh.colored_vertex(b, fill);
            mesh.colored_vertex(egui::pos2(b.x, base_y), fill);
            mesh.colored_vertex(egui::pos2(a.x, base_y), fill);
            mesh.add_triangle(base, base + 1, base + 2);
            mesh.add_triangle(base, base + 2, base + 3);
        }
        ui.painter().with_clip_rect(clip).add(Shape::mesh(mesh));
        ui.painter().with_clip_rect(clip).add(Shape::line(path, Stroke::new(2.5_f32, col)));
    }

    /// Переключатель-свитч. Возвращает новое состояние.
    fn switch(&mut self, ui: &mut egui::Ui, id: Id, on: bool) -> bool {
        let (r, resp) = ui.allocate_exact_size(Vec2::new(46.0, 24.0), Sense::click());
        let anim = ui.ctx().animate_value_with_time(id.with("sw"), if on { 1.0 } else { 0.0 }, 0.16);
        if on {
            hgrad(ui.painter(), r, Rounding::same(12.0), vec![(0.0, GREEN), (1.0, TEAL)]);
        } else {
            ui.painter().rect_filled(r, Rounding::same(12.0), gray_alpha(255, 26));
        }
        let kx = r.left() + 12.0 + anim * (r.width() - 24.0);
        ui.painter().circle_filled(egui::pos2(kx, r.center().y), 9.0, if on { BG } else { Color32::WHITE });
        if resp.clicked() {
            !on
        } else {
            on
        }
    }

    // ---- настройки ----
    fn draw_settings(&mut self, ctx: &egui::Context) {
        let target = if self.settings_open { 1.0 } else { 0.0 };
        let anim = ctx.animate_value_with_time(Id::new("settings_anim"), target, 0.24);
        if !self.settings_open && anim < 0.02 {
            return;
        }
        let a = ease_out(anim);
        if self.settings_open && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.settings_open = false;
        }
        let screen = ctx.input(|i| i.screen_rect());
        egui::Area::new(Id::new("settings_scrim"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.left_top())
            .interactable(true)
            .show(ctx, |ui| {
                let (r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter().rect_filled(r, Rounding::ZERO, gray_alpha(0, (150.0 * a) as u8));
                if resp.clicked() {
                    self.settings_open = false;
                }
            });
        egui::Window::new("settings")
            .id(Id::new("settings_win"))
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .order(egui::Order::Foreground)
            .pivot(Align2::CENTER_CENTER)
            .current_pos(screen.center())
            .frame(
                egui::Frame::default()
                    .fill(CARD)
                    .rounding(Rounding::same(16.0))
                    .stroke(Stroke::new(1.0_f32, line()))
                    .inner_margin(Margin::symmetric(28.0, 24.0)),
            )
            .show(ctx, |ui| {
                ui.set_min_width(520.0);
                ui.add_space((1.0 - a) * 28.0);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new("Настройки").strong().size(19.0).color(TEXT));
                        ui.label(RichText::new("Звук и подключение").size(11.5).color(SUBTLE));
                    });
                    let (xr, xresp) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
                    let xa = ui.ctx().animate_value_with_time(Id::new("settings_close"), if xresp.hovered() { 1.0 } else { 0.0 }, 0.13);
                    ui.painter().circle_filled(xr.center(), 15.0, gray_alpha(255, (13.0 + 20.0 * xa) as u8));
                    ui.painter().text(xr.center(), Align2::CENTER_CENTER, ic::CLOSE, icon_id(13.0), lerp_col(SUBTLE, TEXT, xa));
                    if xresp.clicked() {
                        self.settings_open = false;
                    }
                });

                // ---- ЗВУК ----
                ui.add_space(18.0);
                ui.label(RichText::new("ЗВУК").size(10.5).color(SUBTLE));
                ui.add_space(8.0);
                // нормализация громкости
                let (cr, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 58.0), Sense::hover());
                glass(ui.painter(), cr, Rounding::same(12.0), a);
                ui.painter().text(egui::pos2(cr.left() + 16.0, cr.top() + 18.0), Align2::LEFT_CENTER, "Одна громкость для треков", FontId::proportional(13.0), TEXT);
                ui.painter().text(egui::pos2(cr.left() + 16.0, cr.bottom() - 16.0), Align2::LEFT_CENTER, "Общий уровень −14 LUFS с запасом для пиков", FontId::proportional(10.5), SUBTLE);
                let sw_r = Rect::from_center_size(egui::pos2(cr.right() - 38.0, cr.center().y), Vec2::new(46.0, 24.0));
                let previous = self.player.normalize;
                let next = self.switch_at(ui, Id::new("set_norm_sw"), sw_r, previous);
                if next != previous {
                    self.player.set_normalize(next);
                    self.config.normalize = next;
                    self.save_config();
                    self.push_toast(if next { "Нормализация громкости включена" } else { "Нормализация выключена" }, true);
                }
                ui.add_space(8.0);
                // кроссфейд
                let (cr, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 70.0), Sense::hover());
                glass(ui.painter(), cr, Rounding::same(12.0), a);
                ui.painter().text(egui::pos2(cr.left() + 16.0, cr.top() + 18.0), Align2::LEFT_CENTER, "Кроссфейд между треками", FontId::proportional(13.0), TEXT);
                let val = if self.player.crossfade > 0.05 { format!("{:.0} с", self.player.crossfade) } else { "выкл".into() };
                ui.painter().text(egui::pos2(cr.right() - 16.0, cr.top() + 18.0), Align2::RIGHT_CENTER, val, FontId::proportional(12.0), GREEN);
                // слайдер кроссфейда
                let sb = Rect::from_min_max(
                    egui::pos2(cr.left() + 16.0, cr.bottom() - 26.0),
                    egui::pos2(cr.right() - 60.0, cr.bottom() - 14.0),
                );
                let sresp = ui.interact(sb, Id::new("set_cf"), Sense::click_and_drag());
                let ha = ui.ctx().animate_value_with_time(Id::new("set_cf_a"), if sresp.hovered() || sresp.dragged() { 1.0 } else { 0.0 }, 0.12);
                let bh = 4.0 + 2.0 * ha;
                let bar = Rect::from_center_size(sb.center(), Vec2::new(sb.width(), bh));
                let v = self.player.crossfade / 12.0;
                ui.painter().rect_filled(bar, Rounding::same(bh / 2.0), gray_alpha(255, 26));
                hgrad(ui.painter(), Rect::from_min_size(bar.min, Vec2::new(bar.width() * v.max(0.005), bar.height())), Rounding::same(bh / 2.0), vec![(0.0, GREEN_D), (1.0, GREEN)]);
                ui.painter().circle_filled(egui::pos2(bar.left() + bar.width() * v, bar.center().y), 5.0, Color32::WHITE);
                if sresp.clicked() || sresp.dragged() {
                    if let Some(pt) = sresp.interact_pointer_pos() {
                        let x = ((pt.x - bar.left()) / bar.width()).clamp(0.0, 1.0);
                        self.player.crossfade = if x < 0.04 { 0.0 } else { x * 12.0 };
                    }
                }
                if self.player.crossfade != self.config.crossfade {
                    self.config.crossfade = self.player.crossfade;
                    self.save_config();
                }
                // EQ-строка
                ui.add_space(8.0);
                let (cr, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 58.0), Sense::hover());
                glass(ui.painter(), cr, Rounding::same(12.0), a);
                ui.painter().text(egui::pos2(cr.left() + 16.0, cr.center().y - 8.0), Align2::LEFT_CENTER, "Эквалайзер", FontId::proportional(13.0), TEXT);
                ui.painter().text(egui::pos2(cr.left() + 16.0, cr.center().y + 11.0), Align2::LEFT_CENTER, "10 полос, пресеты, применяется на лету", FontId::proportional(10.5), SUBTLE);
                let btn = Rect::from_min_max(egui::pos2(cr.right() - 130.0, cr.center().y - 16.0), egui::pos2(cr.right() - 14.0, cr.center().y + 16.0));
                let bresp = ui.interact(btn, Id::new("set_eq_open"), Sense::click());
                let ba = ui.ctx().animate_value_with_time(Id::new("set_eq_open_a"), if bresp.hovered() { 1.0 } else { 0.0 }, 0.13);
                hgrad(ui.painter(), btn, Rounding::same(16.0), vec![(0.0, lerp_col(GREEN, GREEN_B, ba)), (1.0, lerp_col(GREEN_D, GREEN, ba))]);
                ui.painter().text(btn.center(), Align2::CENTER_CENTER, "Открыть", FontId::proportional(12.5), Color32::BLACK);
                if bresp.clicked() {
                    self.settings_open = false;
                    self.eq_open = true;
                }

                ui.add_space(16.0);
                ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                    if accent_button(ui, "Сохранить", 124.0).clicked() {
                        self.save_config();
                        self.push_toast("Настройки сохранены", true);
                        self.settings_open = false;
                    }
                    if ghost_button(ui, "Отмена", 92.0).clicked() {
                        self.settings_open = false;
                    }
                });
            });
    }

    /// Свитч, нарисованный в заданном прямоугольнике.
    fn switch_at(&mut self, ui: &mut egui::Ui, id: Id, r: Rect, on: bool) -> bool {
        let resp = ui.interact(r, id, Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true,
            if on { "Выключить нормализацию громкости" } else { "Включить нормализацию громкости" }));
        let anim = ui.ctx().animate_value_with_time(id.with("sw"), if on { 1.0 } else { 0.0 }, 0.16);
        if on {
            hgrad(ui.painter(), r, Rounding::same(12.0), vec![(0.0, GREEN), (1.0, TEAL)]);
        } else {
            ui.painter().rect_filled(r, Rounding::same(12.0), gray_alpha(255, 26));
        }
        let kx = r.left() + 12.0 + anim * (r.width() - 24.0);
        ui.painter().circle_filled(egui::pos2(kx, r.center().y), 9.0, if on { BG } else { Color32::WHITE });
        if resp.clicked() {
            !on
        } else {
            on
        }
    }

    // ---- уведомление ----
    fn draw_toast(&mut self, ctx: &egui::Context) {
        let Some(toast) = &self.toast else { return; };
        let elapsed = toast.since.elapsed().as_secs_f32();
        if elapsed >= 3.4 { self.toast = None; return; }
        let alpha = ease_out((elapsed/0.24).min((3.4-elapsed)/0.32));
        let screen = ctx.screen_rect();
        let width = ctx.fonts(|fonts| fonts.layout_no_wrap(toast.text.clone(),FontId::proportional(13.0),TEXT).size().x + 74.0).clamp(208.0,screen.width()-36.0);
        let pos = egui::pos2(screen.right()-18.0-width,screen.bottom()-158.0+16.0*(1.0-alpha));
        egui::Area::new(Id::new("notice"))
            .order(egui::Order::Foreground).fixed_pos(pos).interactable(false)
            .show(ctx, |ui| {
                let (card,_) = ui.allocate_exact_size(egui::vec2(width,52.0),Sense::hover());
                let painter = ui.painter();
                soft_shadow(painter,card,Rounding::same(15.0),alpha);
                dashboard_card(painter,card,alpha);
                let mark = card.left_center()+egui::vec2(26.0,0.0);
                painter.circle_filled(mark,13.0,fade_col(Color32::from_gray(59),alpha));
                painter.text(mark,Align2::CENTER_CENTER,if toast.ok {ic::CHECK} else {ic::ALERT},icon_id(16.0),fade_col(TEXT,alpha));
                fit_text(painter,Rect::from_min_max(card.min+egui::vec2(48.0,5.0),card.max-egui::vec2(12.0,5.0)),&toast.text,13.0,fade_col(TEXT,alpha));
            });
    }
}

impl eframe::App for MusicApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Some(key) = self.media_keys.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.media_command(key);
        }
        // e2e-тест: EUROSOUND_AUTOWAVE=1 -> через 1.5с стартуем волну автоматически
        if std::env::var("EUROSOUND_AUTOWAVE").is_ok()
            && !self.wave_active
            && self.start.elapsed() > Duration::from_millis(1500)
        {
            eprintln!("E2E: auto-start wave");
            self.start_wave();
        }
        // e2e-тест: EUROSOUND_AUTOEQ=1 -> открыть окно эквалайзера
        if std::env::var("EUROSOUND_AUTOEQ").is_ok() && self.start.elapsed() > Duration::from_millis(600) {
            self.eq_open = true;
        }
        while let Ok(msg) = self.api_rx.try_recv() {
            self.handle_api(msg);
        }
        while let Some(ev) = self.player.poll() {
            self.handle_player_event(ev);
        }
        self.track_listening();
        if let Some(e) = self.player.take_decode_error() {
            eprintln!("плеер: {}", e);
            self.skip_failed();
        }
        if self.view==View::Daily && self.daily.as_ref().is_some_and(|d|d.day!=recommendations::day()) && self.daily_error.is_none() { self.load_daily(); }
        if self.player.is_finished() {
            self.fail_count = 0;
            self.player.next();
        }
        self.player.tick();
        self.service_smart();
        self.service_wave();

        let update_was_open = self.update_modal_open();
        #[cfg(windows)]
        self.updates.poll();
        let update_modal_open = self.update_modal_open();
        if update_modal_open && !update_was_open {
            ctx.memory_mut(|memory| memory.stop_text_input());
        }
        let close_detail = !update_modal_open && ctx.input(|i| i.key_pressed(egui::Key::Escape))
            && self.add_menu.is_none() && !self.settings_open && !self.eq_open && !self.import_open
            && self.pending_delete.is_none() && self.queue_open;
        if close_detail { self.queue_open = false; }
        let fullscreen = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        if !update_modal_open && ctx.input(|i| i.key_pressed(egui::Key::F11) || (fullscreen && !close_detail && i.key_pressed(egui::Key::Escape) && !self.settings_open && !self.eq_open && self.add_menu.is_none())) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!fullscreen));
        }
        Self::paint_ambient(ctx);
        let clock = ctx.input(|input| input.time);
        let intro_elapsed = (clock - *self.intro_started.get_or_insert(clock)) as f32;
        if intro_elapsed < 0.64 {
            self.paint_intro(ctx, intro_elapsed);
            return;
        }
        self.covers.poll(ctx);
        self.draw_player_bar(ctx);
        if self.queue_open { self.draw_queue_panel(ctx); }
        self.draw_sidebar(ctx);
        self.draw_content(ctx);
        if !self.update_modal_open() {
            self.draw_add_menu(ctx);
            self.draw_delete_confirmation(ctx);
            self.draw_import(ctx);
            self.draw_settings(ctx);
            self.draw_eq(ctx);
            self.draw_toast(ctx);
        }
        if intro_elapsed < 0.96 { self.paint_intro(ctx, intro_elapsed); }
        #[cfg(windows)]
        self.updates.draw(ctx);

        let fast = self.player.is_crossfading() || self.toast.is_some() || self.add_menu.is_some();
        ctx.request_repaint_after(if fast || self.view_changed.elapsed() < Duration::from_millis(350) { Duration::from_millis(16) } else { Duration::from_millis(100) });
    }
}

// ---------- вспомогательные ----------


struct TransportLayout {
    timeline: Rect,
    add: Rect,
    queue: Rect,
    eq: Rect,
    mute: Rect,
    volume: Rect,
}

impl TransportLayout {
    fn new(area: Rect) -> Self {
        let center = area.center();
        let volume_start = area.right() - 150.0;
        let center_width = (area.width() - 570.0).clamp(120.0, 500.0);
        let timeline = Rect::from_center_size(egui::pos2(center.x, area.top() + 72.0), egui::vec2(center_width, 22.0));
        Self {
            timeline,
            add: Rect::from_center_size(egui::pos2(timeline.left() - 75.0, area.center().y - 6.0), Vec2::splat(32.0)),
            queue: Rect::from_center_size(egui::pos2(volume_start - 108.0, center.y), Vec2::splat(32.0)),
            eq: Rect::from_center_size(egui::pos2(volume_start - 68.0, center.y), Vec2::splat(36.0)),
            mute: Rect::from_center_size(egui::pos2(volume_start - 27.0, center.y), Vec2::splat(36.0)),
            volume: Rect::from_min_size(egui::pos2(volume_start, center.y - 12.0), egui::vec2(84.0, 24.0)),
        }
    }
}

fn dashboard_layout(area: Rect) -> (Rect, Rect, Rect) {
    let width = (area.width() * 0.32).clamp(178.0, 282.0);
    let x = area.right() - width;
    let half = (area.height() - 14.0) / 2.0;
    (Rect::from_min_max(area.min, egui::pos2(x - 14.0, area.bottom())),
     Rect::from_min_size(egui::pos2(x, area.top()), egui::vec2(width, half)),
     Rect::from_min_size(egui::pos2(x, area.top() + half + 14.0), egui::vec2(width, half)))
}

fn textured(painter: &egui::Painter, rect: Rect, radius: f32, texture: egui::TextureId, alpha: f32) {
    let mut shape = egui::epaint::RectShape::filled(rect, radius, fade_col(Color32::WHITE, alpha));
    shape.fill_texture_id = texture;
    shape.uv = Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0,1.0));
    painter.add(shape);
}

fn fit_text(painter: &egui::Painter, rect: Rect, text: &str, size: f32, color: Color32) {
    if !rect.is_positive() { return; }
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), FontId::proportional(size), color);
    job.wrap.max_width = rect.width();
    job.wrap.max_rows = 1;
    let galley = painter.layout_job(job);
    let pos = painter.round_pos_to_pixels(egui::pos2(rect.left(), rect.center().y - galley.size().y * 0.5));
    painter.with_clip_rect(rect).galley(pos, galley, color);
}

fn dashboard_card(painter: &egui::Painter, rect: Rect, alpha: f32) {
    lens(painter, rect, 20.0, alpha);
}

fn button_paint_rect(hitbox: Rect, press: f32) -> Rect {
    hitbox.shrink(hitbox.width().min(hitbox.height()) * 0.045 * press.clamp(0.0, 1.0))
}

fn press_progress(ui: &egui::Ui, response: &egui::Response, enabled: bool) -> f32 {
    // Press takes hold quickly; the release settles more slowly. The hitbox is independent.
    let down = enabled && response.is_pointer_button_down_on();
    ui.ctx().animate_bool_with_time_and_easing(
        response.id.with("press"), down, if down { 0.085 } else { 0.17 }, ease_out,
    )
}

fn control(ui: &egui::Ui, r: Rect, label: &str, icon: Option<&str>, primary: bool, enabled: bool, alpha: f32) -> egui::Response {
    let id = ui.id().with(("control", label));
    let response = ui.interact(r,id,if enabled {Sense::click()} else {Sense::hover()});
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled,label));
    let hover = ui.ctx().animate_bool_with_time_and_easing(id.with("hover"), enabled && (response.hovered() || response.has_focus()), 0.17, ease_out);
    let press = press_progress(ui, &response, enabled);
    let r = button_paint_rect(r, press);
    let base = if primary { (92.0, 73.0) } else { (33.0, 26.0) };
    let offset = 8.0 * hover - 16.0 * press;
    let gray = |v: f32| fade_col(Color32::from_gray((v+offset).clamp(0.0,255.0) as u8), alpha * if enabled {1.0} else {0.48});
    let rounding = Rounding::same((r.height().min(r.width()) * 0.5).min(15.0));
    vgrad(ui.painter(),r,rounding,vec![(0.0,gray(base.0)),(1.0,gray(base.1))]);
    ui.painter().rect_stroke(r.shrink(0.5),rounding,Stroke::new(1.0_f32,fade_col(gray_alpha(255, if response.has_focus() { 114 } else { 14 }),alpha)));
    let color = fade_col(TEXT, alpha * if enabled {1.0} else {0.48});
    ui.painter().text(r.center(),Align2::CENTER_CENTER,icon.unwrap_or(label),
        if icon.is_some() {icon_id(19.0)} else {FontId::proportional(12.5)},color);
    if icon.is_some() { response.on_hover_text(label) } else { response }
}

fn paint_shuffle_icon(p:&egui::Painter,r:Rect,mode:shuffle::Mode,loading:bool) {
    let c=r.center();
    let color=if mode==shuffle::Mode::Off { SUBTLE } else { TEXT };
    let v=|x,y|c+egui::vec2(x,y);
    if loading {
        for x in [-5.0,0.0,5.0] { p.circle_filled(v(x,0.0),1.2,color); }
        return;
    }
    let stroke=Stroke::new(1.55_f32,color);
    for points in [vec![v(-8.0,-5.0),v(-4.0,-5.0),v(4.0,5.0),v(8.0,5.0)],vec![v(-8.0,5.0),v(-4.0,5.0),v(4.0,-5.0),v(8.0,-5.0)]] { p.add(Shape::line(points,stroke)); }
    for y in [-5.0,5.0] { p.add(Shape::line(vec![v(5.5,y-2.5),v(8.0,y),v(5.5,y+2.5)],stroke)); }
    if mode==shuffle::Mode::Smart {
        p.add(Shape::convex_polygon(vec![v(-8.0,-14.0),v(-4.0,-10.0),v(-8.0,-6.0),v(-12.0,-10.0)],color,Stroke::NONE));
    }
}

fn slider_at(ui: &egui::Ui, rect: Rect, label: &str, current: f32, enabled: bool) -> (egui::Response, Option<f32>) {
    let id = ui.id().with(label);
    let response = ui.interact(rect, id, if enabled {Sense::click_and_drag()} else {Sense::hover()});
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Slider,enabled,label));
    let hover = ui.ctx().animate_bool_with_time(id.with("hover"),enabled && (response.hovered() || response.dragged()),0.12);
    let padding = 5.0;
    let start = rect.left()+padding;
    let width = rect.width()-padding*2.0;
    let pointer = response.interact_pointer_pos().or_else(|| {
        response.drag_stopped().then(|| ui.input(|i|i.pointer.latest_pos())).flatten()
    });
    let value = pointer.map(|p| ((p.x-start)/width).clamp(0.0,1.0));
    let fraction = value.filter(|_|response.dragged()).unwrap_or(current).clamp(0.0,1.0);
    let track = Rect::from_center_size(rect.center(),egui::vec2(width,3.0+3.0*hover));
    ui.painter().rect_filled(track,track.height()/2.0,Color32::from_gray(49));
    if fraction > 0.0 {
        let fill = Rect::from_min_size(track.min,egui::vec2(track.width()*fraction,track.height()));
        hgrad(ui.painter(),fill,Rounding::same(track.height()*0.5),vec![(0.0,Color32::from_gray(131)),(1.0,Color32::from_gray(231))]);
    }
    if enabled && (label == "Громкость" || hover > 0.02) {
        ui.painter().circle_filled(egui::pos2(start+width*fraction,track.center().y),3.5+1.3*hover,TEXT);
    }
    (response,value)
}

fn playlist_row_actions(rect: Rect) -> (Rect, Rect) {
    let delete = Rect::from_center_size(rect.right_center()-egui::vec2(15.0,0.0), Vec2::splat(24.0));
    (Rect::from_min_max(rect.min,egui::pos2(delete.left()-4.0,rect.bottom())), delete)
}

fn playlist_actions(rect: Rect) -> [Rect;4] {
    let mut left = rect.left();
    [142.0, 126.0, 114.0, 36.0].map(|width| {
        let item = Rect::from_min_size(egui::pos2(left,rect.center().y-18.0),egui::vec2(width,36.0));
        left += width + 10.0;
        item
    })
}

#[cfg(test)]
mod layout_tests {
    use super::*;
    #[test]
    fn pressed_button_artwork_stays_inside_its_unchanged_target() {
        let hitbox = Rect::from_min_size(Pos2::new(12.0, 17.0), Vec2::new(36.0, 44.0));
        let rest = button_paint_rect(hitbox, 0.0);
        let partial = button_paint_rect(hitbox, 0.5);
        let pressed = button_paint_rect(hitbox, 1.0);
        assert_eq!(rest, hitbox);
        assert!(hitbox.contains_rect(partial) && partial.contains_rect(pressed));
        assert!(pressed.width() < partial.width() && partial.width() < rest.width());
        assert!(pressed.center().distance(hitbox.center()) < 0.01);
    }

    #[test]
    fn sidebar_delete_has_its_own_hitbox() {
        let area = Rect::from_min_size(egui::pos2(14.0,100.0),egui::vec2(178.0,42.0));
        let (open, delete) = playlist_row_actions(area);
        assert!(area.contains_rect(open) && area.contains_rect(delete));
        assert!(!open.intersects(delete));
        assert!(!open.contains(delete.center()));
    }
    #[test]
    fn playlist_toolbar_hitboxes_are_disjoint() {
        for width in [620.0, 960.0, 1500.0] {
            let area = Rect::from_min_size(egui::pos2(0.0,100.0),egui::vec2(width,54.0));
            for (i, item) in playlist_actions(area).iter().enumerate() {
                assert!(area.contains_rect(*item));
                for other in playlist_actions(area).iter().skip(i + 1) { assert!(!item.expand(4.0).intersects(*other)); }
            }
        }
    }
    #[test]
    fn transport_save_and_queue_have_independent_targets() {
        for width in [900.0, 1240.0, 1920.0] {
            let area = Rect::from_min_size(Pos2::ZERO, egui::vec2(width, 94.0));
            let layout = TransportLayout::new(area);
            for button in [layout.add, layout.queue] {
                assert!(area.contains_rect(button));
                for other in [layout.timeline, layout.eq, layout.mute, layout.volume] {
                    assert!(!button.intersects(other));
                }
            }
            assert!(!layout.queue.intersects(layout.add));
        }
    }
    #[test]
    fn transport_controls_inside_window_at_supported_sizes() {
        for width in [900.0, 1024.0, 1240.0, 1920.0] {
            let area = Rect::from_min_size(egui::pos2(70.0,700.0),egui::vec2(width,94.0));
            let layout = TransportLayout::new(area);
            for item in [layout.timeline,layout.eq,layout.mute,layout.volume] {
                assert!(area.shrink(6.0).contains_rect(item));
            }
            assert!(layout.eq.left() - layout.timeline.right() > 35.0);
        }
    }
}

fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t) * (1.0 - t) * (1.0 - t)
}

fn lerp_col(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    Color32::from_rgb(
        (a.r() as f32 + (b.r() as f32 - a.r() as f32) * t) as u8,
        (a.g() as f32 + (b.g() as f32 - a.g() as f32) * t) as u8,
        (a.b() as f32 + (b.b() as f32 - a.b() as f32) * t) as u8,
    )
}

fn fade_col(c: Color32, a: f32) -> Color32 { c.gamma_multiply(a.clamp(0.0, 1.0)) }

/// Вертикальный многостоповый градиент (mesh).
fn vgrad(painter: &egui::Painter, rect: Rect, rounding: Rounding, stops: Vec<(f32, Color32)>) {
    hgrad_impl(painter, rect, rounding, stops, true)
}

/// Горизонтальный многостоповый градиент (mesh).
fn hgrad(painter: &egui::Painter, rect: Rect, rounding: Rounding, stops: Vec<(f32, Color32)>) {
    hgrad_impl(painter, rect, rounding, stops, false)
}

fn hgrad_impl(painter: &egui::Painter, rect: Rect, rounding: Rounding, stops: Vec<(f32, Color32)>, vertical: bool) {
    if stops.len() < 2 || !rect.is_positive() || !painter.clip_rect().intersects(rect) { return; }
    let mut mesh = Mesh::default();
    let mut tessellator = egui::epaint::Tessellator::new(painter.ctx().pixels_per_point(), Default::default(), [1, 1], vec![]);
    let shape = egui::epaint::RectShape::filled(rect, rounding, Color32::WHITE);
    tessellator.tessellate_rect(&shape, &mut mesh);
    for v in &mut mesh.vertices {
        let along = if vertical { (v.pos.y - rect.top()) / rect.height() }
            else { (v.pos.x - rect.left()) / rect.width() };
        let &(lo, a) = stops.iter().rev().find(|s| s.0 <= along).unwrap_or(&stops[0]);
        let &(hi, b) = stops.iter().find(|s| s.0 > along).unwrap_or(stops.last().unwrap());
        let t = if hi > lo { ((along - lo) / (hi - lo)).clamp(0.0, 1.0) } else { 0.0 };
        let channel = |x: u8, y: u8| egui::lerp(x as f32..=y as f32, t).round() as u8;
        v.color = Color32::from_rgba_premultiplied(channel(a.r(), b.r()), channel(a.g(), b.g()),
            channel(a.b(), b.b()), channel(a.a(), b.a())).gamma_multiply(v.color.a() as f32 / 255.0);
    }
    painter.add(Shape::mesh(mesh));
}

/// «Стекло»: полупрозрачная заливка + блик сверху + обводка.
fn glass(painter: &egui::Painter, rect: Rect, rounding: Rounding, a: f32) {
    vgrad(painter, rect, rounding, vec![(0.0, fade_col(gray_alpha(255, 26), a)),
        (1.0, fade_col(gray_alpha(255, 10), a))]);
    painter.rect_stroke(rect.shrink(0.5), rounding, Stroke::new(1.0_f32, fade_col(gray_alpha(255, 35), a)));
}

fn lens(painter: &egui::Painter, rect: Rect, radius: f32, a: f32) {
    let rounding = Rounding::same(radius);
    vgrad(painter, rect, rounding, vec![
        (0.0, fade_col(gray_alpha(34, 210), a)),
        (1.0, fade_col(gray_alpha(22, 204), a)),
    ]);
    painter.rect_stroke(rect.shrink(0.5), rounding, Stroke::new(1.0_f32, fade_col(gray_alpha(255, 12), a)));
}

fn soft_shadow(painter: &egui::Painter, rect: Rect, rounding: Rounding, a: f32) {
    painter.add(egui::epaint::RectShape::filled(rect.translate(egui::vec2(0.0, 6.0)), rounding,
        fade_col(gray_alpha(0, 135), a)).with_blur_width(20.0));
}

/// Цвета обложки плейлиста: монохромный градиент, вариация светлоты по хешу имени.
fn playlist_colors(name: &str) -> (Color32, Color32) {
    let h = name.bytes().map(|b| b as u32).sum::<u32>();
    let l1 = (190 + (h % 6) * 7) as u8; // 190..225
    let l2 = (64 + (h % 5) * 9) as u8; // 64..100
    (Color32::from_gray(l1), Color32::from_gray(l2))
}

/// Цвета обложки трека: монохромный градиент по id.
fn track_colors(t: &Track) -> (Color32, Color32) {
    let l1 = (198 + (t.id % 6) * 6) as u8; // 198..228
    let l2 = (70 + (t.id % 5) * 8) as u8; // 70..102
    (Color32::from_gray(l1), Color32::from_gray(l2))
}

fn trunc(s: &str, max_chars: usize) -> String {
    let n = s.chars().count();
    if n <= max_chars {
        return s.to_string();
    }
    let cut: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    format!("{}\u{2026}", cut)
}

fn ghost_button(ui: &mut egui::Ui, label: &str, w: f32) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 34.0), Sense::click());
    let a = ui.ctx().animate_value_with_time(Id::new(("ghost", label)), if resp.hovered() { 1.0 } else { 0.0 }, 0.13);
    ui.painter().rect_filled(r, Rounding::same(17.0), gray_alpha(255, (13.0 + 20.0 * a) as u8));
    ui.painter().text(r.center(), Align2::CENTER_CENTER, label, FontId::proportional(12.5), lerp_col(SUBTLE, TEXT, a));
    resp
}

fn accent_button(ui: &mut egui::Ui, label: &str, w: f32) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 36.0), Sense::click());
    let a = ui.ctx().animate_value_with_time(Id::new(("accent", label)), if resp.hovered() { 1.0 } else { 0.0 }, 0.13);
    hgrad(ui.painter(), r, Rounding::same(18.0), vec![(0.0, lerp_col(GREEN, GREEN_B, a)), (1.0, lerp_col(GREEN_D, GREEN, a))]);
    ui.painter().text(r.center(), Align2::CENTER_CENTER, label, FontId::proportional(13.0), Color32::BLACK);
    resp
}

fn read_clipboard() -> Option<String> {
    arboard::Clipboard::new().ok().and_then(|mut c| c.get_text().ok()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn fmt_secs(s: u32) -> String {
    format!("{}:{:02}", s / 60, s % 60)
}

fn fmt_dur(d: Duration) -> String {
    fmt_secs(d.as_secs() as u32)
}

// WinAPI: мьютекс одиночного экземпляра
#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateMutexW(lpmutexattributes: *const core::ffi::c_void, binitialowner: i32, lpname: *const u16) -> *mut core::ffi::c_void;
    fn GetLastError() -> u32;
}
unsafe fn windows_create_mutex(name: *const u16) -> *mut core::ffi::c_void {
    unsafe { CreateMutexW(std::ptr::null(), 0, name) }
}
unsafe fn windows_already_existed(_h: *mut core::ffi::c_void) -> bool {
    // ERROR_ALREADY_EXISTS = 183
    unsafe { GetLastError() == 183 }
}

fn display_font(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name("display".into()))
}

fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    for (name, bytes) in [
        ("mdi", MDI_FONT),
        ("source", include_bytes!("assets/SourceSans3-Regular.ttf").as_slice()),
        ("source-semibold", include_bytes!("assets/SourceSans3-Semibold.ttf").as_slice()),
    ] {
        fonts.font_data.insert(name.to_owned(), egui::FontData::from_static(bytes));
    }
    let proportional = fonts.families.entry(egui::FontFamily::Proportional).or_default();
    proportional.insert(0, "source".to_owned());
    let mut display = proportional.clone();
    display.insert(0, "source-semibold".to_owned());
    fonts.families.insert(egui::FontFamily::Name("display".into()), display);
    fonts.families.insert(egui::FontFamily::Name("icons".into()), vec!["mdi".to_owned()]);
    ctx.set_fonts(fonts);
}

fn paint_halo(painter: &egui::Painter, center: Pos2, radius: f32, intensity: f32) {
    // A triangulated radial gradient stays crisp at any DPI and has no texture blocks.
    let mut mesh = Mesh::default();
    let rings = 16_u32;
    let segments = 40_u32;
    // Add just a few display-space levels so the light stays subtle on near-black.
    let tint = |t: f32| {
        Color32::from_additive_luminance((intensity * (1.0 - t * t).powi(3)).round() as u8)
    };
    mesh.colored_vertex(center, tint(0.0));
    for ring in 1..=rings {
        let fraction = ring as f32 / rings as f32;
        for segment in 0..segments {
            let angle = std::f32::consts::TAU * segment as f32 / segments as f32;
            let (sin, cos) = angle.sin_cos();
            mesh.colored_vertex(center + egui::vec2(cos, sin * 0.82) * (radius * fraction), tint(fraction));
            let outer = 1 + (ring - 1) * segments;
            let next = (segment + 1) % segments;
            if ring == 1 {
                mesh.add_triangle(0, outer + segment, outer + next);
            } else {
                let inner = outer - segments;
                mesh.add_triangle(inner + segment, outer + segment, outer + next);
                mesh.add_triangle(inner + segment, outer + next, inner + next);
            }
        }
    }
    painter.add(Shape::mesh(mesh));
}

fn image_texture(bytes: &[u8]) -> egui::ColorImage {
    let image = image::load_from_memory(bytes).expect("bundled image").into_rgba8();
    egui::ColorImage::from_rgba_unmultiplied([image.width() as usize,image.height() as usize],image.as_raw())
}

#[cfg(target_os = "windows")]
fn style_window_chrome(context: &eframe::CreationContext<'_>) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(hwnd: *mut std::ffi::c_void, attribute: u32,
            value: *const std::ffi::c_void, size: u32) -> i32;
    }
    let Ok(handle) = context.window_handle() else { return; };
    let RawWindowHandle::Win32(window) = handle.as_raw() else { return; };
    let hwnd = window.hwnd.get() as *mut std::ffi::c_void;
    // Win11 DWM: keep native caption controls, Snap Layouts and resize behavior.
    let color = |gray: u32| gray * 0x010101;
    for (attribute, value) in [(20,1_u32),(34,color(CANVAS_TOP.r() as u32)),(35,color(CANVAS_TOP.r() as u32)),(36,color(226))] {
        unsafe { DwmSetWindowAttribute(hwnd, attribute, (&value as *const u32).cast(), 4); }
    }
}

fn setup_theme(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = CARD;
    v.extreme_bg_color = CARD;
    v.faint_bg_color = CARD;
    v.hyperlink_color = SUBTLE;
    v.warn_fg_color = TEXT;
    v.error_fg_color = TEXT;
    v.code_bg_color = CARD;
    v.selection.bg_fill = CARD_H;
    v.selection.stroke = Stroke::new(1.0_f32, GREEN);
    v.widgets.noninteractive.bg_fill = BG;
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.noninteractive.rounding = Rounding::same(8.0);
    v.widgets.inactive.bg_fill = CARD;
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.inactive.rounding = Rounding::same(10.0);
    v.widgets.hovered.bg_fill = CARD_H;
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.hovered.rounding = Rounding::same(10.0);
    v.widgets.active.bg_fill = CARD_H;
    v.widgets.active.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.active.rounding = Rounding::same(10.0);
    v.window_stroke = Stroke::new(1.0_f32, line());
    ctx.set_visuals(v);
    ctx.tessellation_options_mut(|options| options.round_text_to_pixels = true);
}

/// Headless-тест аудиоцепочки: EUROSOUND_SMOKE=1 -> играет кэш-трек 6 сек.
fn audio_smoke_test() {
    eprintln!("=== AUDIO SMOKE TEST ===");
    let cache = std::env::temp_dir().join("vk-music");
    let mut found: Option<i64> = None;
    if let Ok(entries) = std::fs::read_dir(&cache) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if let Some(id) = name.strip_prefix("sc_").and_then(|r| r.strip_suffix(".mp4")) {
                if e.metadata().map(|m| m.len() > 1024).unwrap_or(false) {
                    found = id.parse().ok();
                    if found.is_some() {
                        break;
                    }
                }
            }
        }
    }
    let id = match found {
        Some(i) => i,
        None => {
            eprintln!("TEST: нет кэш-файлов");
            return;
        }
    };
    eprintln!("TEST: играю sc_{}.mp4", id);
    let mut player = player::Player::new();
    player.set_volume(0.8);
    let t = track::Track {
        source: track::Source::Sc,
        id,
        owner_id: 0,
        artist: "smoke".into(),
        title: "smoke".into(),
        duration: 300, artwork: None,
        url: String::new(),
        sc: None,
    };
    player.play_queue(vec![t], 0);
    std::thread::sleep(Duration::from_secs(6));
    eprintln!("TEST: finished={} pos={:?}", player.is_finished(), player.position());
    eprintln!("=== END TEST ===");
}

fn main() -> eframe::Result<()> {
    if std::env::var("EUROSOUND_SMOKE").is_ok() {
        audio_smoke_test();
        return Ok(());
    }
    use std::sync::atomic::{AtomicBool, Ordering};
    static RUNNING: AtomicBool = AtomicBool::new(false);
    if RUNNING.swap(true, Ordering::SeqCst) {
        eprintln!("gnevify уже запущен — закрой первое окно");
        return Ok(());
    }
    {
        let name: Vec<u16> = "EuroSoundSingleInstance\0".encode_utf16().collect();
        let handle = unsafe { windows_create_mutex(name.as_ptr()) };
        if unsafe { windows_already_existed(handle) } {
            eprintln!("gnevify уже запущен (мьютекс) — это окно закроется");
            return Ok(());
        }
        let _ = handle;
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(if cfg!(windows) { "" } else { "GNEVIFY" })
            .with_inner_size([1240.0, 800.0])
            .with_icon(app_icon())
            .with_min_inner_size([900.0, 620.0]),
        persist_window: false,
        ..Default::default()
    };
    eframe::run_native(
        "GNEVIFY",
        options,
        Box::new(|cc| {
            #[cfg(target_os = "windows")]
            style_window_chrome(cc);
            setup_theme(&cc.egui_ctx);
            setup_fonts(&cc.egui_ctx);
            let app = MusicApp::new();
            #[cfg(windows)]
            let app = {
                let mut app = app;
                app.media_keys = Some(media_keys::listen(cc.egui_ctx.clone()));
                app.updates.check(&cc.egui_ctx, false);
                app
            };
            Ok(Box::new(app))
        }),
    )
}

#[cfg(test)]
#[test]
#[ignore = "requires local catalog access"]
fn catalog_live_check() {
    let config = Config::load();
    let mut client = sc::ScClient::new(reqwest::blocking::Client::new(), config.effective_sc_id());
    let rows = client.search("ONDA", 10).unwrap();
    assert!(!rows.is_empty());
    let library: Vec<_> = config.playlists.iter().flat_map(|p| p.tracks.iter().cloned()).collect();
    let history = wave::History::load();
    let seeds = history.wave_seeds(&config.liked, &library, 0);
    let excluded = history.recent().collect();
    let artists = history.familiar_artists(&config.liked, &library);

    let wave = recommendations::wave_suggestions(&client, &seeds, &excluded, &artists, 0, 10);
    let smart = recommendations::suggestions(&client, &seeds, &excluded, &artists);
    eprintln!("ONDA={} wave={} smart={}", rows.len(), wave.len(), smart.len());
    assert!(!wave.is_empty() && !smart.is_empty());
}

#[test]
fn media_stop_cancels_pending_playback() {
    let mut app = MusicApp::new();
    app.wave_loading = true;
    app.smart_loading = true;
    app.player.endless = true;
    app.player.volume = 0.02;
    app.media_command(0x28);
    assert_eq!(app.player.volume, 0.0);
    app.media_command(0xB2);
    assert!(!app.wave_loading && !app.smart_loading && !app.player.endless);
}

#[test]
fn wave_result_appends_without_resetting_current_playback() {
    let mut app = MusicApp::new();
    let track = |id, artist: &str| Track {
        id, source: track::Source::Sc, owner_id: id, artist: artist.into(),
        title: format!("Track {id}"), duration: 180, artwork: None, url: String::new(), sc: None,
    };
    app.player.queue = vec![track(1, "A"), track(2, "B")];
    app.player.index = Some(0);
    app.player.endless = true;
    app.player.paused = true;
    app.player.playback_epoch = 123;
    app.wave_loading = true;
    app.handle_api(ApiMsg::WaveResult(0, Ok((vec![track(3, "C")], true))));
    assert_eq!(app.player.queue.iter().map(|t| t.id).collect::<Vec<_>>(), [1, 2, 3]);
    assert_eq!(app.player.index, Some(0));
    assert_eq!(app.player.playback_epoch, 123);
    assert!(app.player.paused);
    assert_eq!(app.wave_list.iter().map(|t| t.id).collect::<Vec<_>>(), [1, 2, 3]);
}

#[cfg(test)]
#[test]
fn stale_wave_result_cannot_change_a_new_playback_queue() {
    let mut app = MusicApp::new();
    app.wave_loading = true;
    app.wave_request = 9;
    app.handle_api(ApiMsg::WaveResult(8, Err("stale".into())));
    assert!(app.wave_loading);
    assert!(app.wave_error.is_none());
}

#[cfg(test)]
#[test]
fn about_lists_both_developers() {
    assert_eq!(ABOUT_DEVELOPERS, [("sinkies", "https://t.me/gnevmods"), ("evrash", "https://t.me/pcuxokud")]);
}
