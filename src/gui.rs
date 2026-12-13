//! GPU-accelerated desktop app built with GPUI.

mod embedded;
mod libvlc;
mod text_input;
pub(crate) mod theme;

use std::collections::HashMap;
use std::future::Future;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use gpui::{
    actions, canvas, div, ease_in_out, img, prelude::*, px, relative, rgb, rgba, size,
    uniform_list, Animation, AnimationExt, AnyElement, App, Application, Bounds, ClickEvent,
    Context, Div, ElementId, Entity, FocusHandle, Focusable, FontWeight, ImageSource, KeyBinding,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit,
    RenderImage, SharedString, Subscription, TitlebarOptions, Window, WindowBounds, WindowOptions,
};

use crate::api::{self, ChannelVideo, SearchResult, SearchType};
use crate::config::{self, Config, SidebarItem};
use crate::player;
use crate::util::fmt_count;

use text_input::{TextInput, TextInputEvent};

actions!(
    rusttube,
    [
        FocusSearch,
        Refresh,
        Quit,
        ShowSearch,
        ShowFeed,
        ShowSubs,
        ShowSettings,
    ]
);

const QUALITIES: [u32; 6] = [360, 480, 720, 1080, 1440, 2160];

#[derive(Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
enum Tab {
    Search,
    Feed,
    Subs,
    Settings,
}

impl Tab {}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SearchKind {
    Videos,
    Music,
    Playlists,
    Channels,
}

impl SearchKind {
    const ALL: [SearchKind; 4] = [
        SearchKind::Videos,
        SearchKind::Music,
        SearchKind::Playlists,
        SearchKind::Channels,
    ];

    fn to_cli(self) -> SearchType {
        match self {
            SearchKind::Videos => SearchType::Videos,
            SearchKind::Music => SearchType::Music,
            SearchKind::Playlists => SearchType::Playlists,
            SearchKind::Channels => SearchType::Accounts,
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Copy)]
enum Toggle {
    Info,
    External,
    Lazy,
    SidebarHeader,
    SidebarLabels,
}

#[derive(Default)]
struct CategoryState {
    results: Vec<SearchResult>,
    result_ids: Vec<String>,
    loaded: bool,
    loading: bool,
    error: Option<String>,
}

struct PlayerView {
    generation: u64,
    title: String,
    url: String,
    error: Option<String>,
    // merge progress while the audio and video streams are downloaded into one file
    preparing: Option<f32>,
    cache_dir: Option<std::path::PathBuf>,
    stop: Arc<AtomicBool>,
    player: Option<Arc<libvlc::VlcPlayer>>,
    frame: Option<Arc<RenderImage>>,
    paused: bool,
    position: f64,
    duration: f64,
    volume: f32,
    dragging: bool,
    // target shown while the network stream catches up to a seek
    seek_target: Option<(f64, Instant)>,
    // a seek pauses until the new frame decodes so audio and video resume together
    resume_after_seek: bool,
    seek_base_count: u64,
    hovered: bool,
    controls_visible: bool,
    video_bounds: Arc<Mutex<Option<Bounds<gpui::Pixels>>>>,
    progress_bounds: Arc<Mutex<Option<Bounds<gpui::Pixels>>>>,
}

impl PlayerView {
    fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(player) = self.player.as_ref() {
            player.set_paused(true);
        }
    }
}

impl Drop for PlayerView {
    fn drop(&mut self) {
        self.stop();
        if let Some(dir) = self.cache_dir.take() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

enum Status {
    Idle,
    Info(String),
    Error(String),
}

impl Status {
    fn parts(&self) -> (u32, &str) {
        match self {
            Status::Idle => (theme::text_dim(), ""),
            Status::Info(message) => (theme::success(), message),
            Status::Error(message) => (theme::danger(), message),
        }
    }
}

struct DownloadState {
    title: String,
    progress: f32,
}

enum ThumbnailState {
    Loading,
    Ready(Arc<RenderImage>),
    Failed,
}

struct RustTubeApp {
    runtime: tokio::runtime::Handle,
    config: Config,
    has_ffmpeg: bool,
    tab: Tab,
    search_kind: SearchKind,
    search_input: Entity<TextInput>,
    sub_input: Entity<TextInput>,
    categories: [CategoryState; 4],
    search_generation: u64,
    feed: Vec<ChannelVideo>,
    feed_multi: bool,
    feed_loaded: bool,
    feed_generation: u64,
    subs: Vec<(String, String)>,
    subs_loaded: bool,
    busy: bool,
    busy_label: String,
    status: Status,
    download: Option<DownloadState>,
    player: Option<PlayerView>,
    player_generation: u64,
    thumbnails: HashMap<String, ThumbnailState>,
    avatars: HashMap<String, ThumbnailState>,
    theme_field: theme::Field,
    picker_h: f32,
    picker_s: f32,
    picker_v: f32,
    hex_input: Entity<TextInput>,
    sidebar_title_input: Entity<TextInput>,
    sidebar_sub_input: Entity<TextInput>,
    sidebar_label_inputs: [Entity<TextInput>; 3],
    sidebar_settings_input: Entity<TextInput>,
    player_focus: FocusHandle,
    pending_player_focus: bool,
    pending_search_focus: bool,
    fullscreen: bool,
    _subscriptions: Vec<Subscription>,
}

impl RustTubeApp {
    fn new(cx: &mut Context<Self>, runtime: tokio::runtime::Handle) -> Self {
        let config = Config::load().unwrap_or_default();
        theme::set(config.theme.clone());
        let has_ffmpeg = false;
        let search_input = cx.new(|cx| TextInput::new(cx, "Search YouTube"));
        let sub_input = cx.new(|cx| TextInput::new(cx, "Channel name or UC... id"));
        let hex_input = cx.new(|cx| TextInput::new(cx, "#rrggbb"));
        let sidebar_title_input = cx.new(|cx| TextInput::new(cx, "Sidebar title"));
        let sidebar_sub_input = cx.new(|cx| TextInput::new(cx, "Sidebar subtitle"));
        sidebar_title_input.update(cx, |input, cx| {
            input.set_text(config.sidebar.title.clone(), cx);
        });
        sidebar_sub_input.update(cx, |input, cx| {
            input.set_text(config.sidebar.subtitle.clone(), cx);
        });
        let sidebar_label_inputs = SidebarItem::ALL.map(|item| {
            let input = cx.new(|cx| TextInput::new(cx, "Sidebar label"));
            input.update(cx, |input, cx| {
                input.set_text(config.sidebar.labels.get(item).to_string(), cx);
            });
            input
        });
        let sidebar_settings_input = cx.new(|cx| TextInput::new(cx, "Settings label"));
        sidebar_settings_input.update(cx, |input, cx| {
            input.set_text(config.sidebar.labels.settings_label().to_string(), cx);
        });
        let subtitle_font_input = cx.new(|cx| TextInput::new(cx, "Segoe UI"));
        subtitle_font_input.update(cx, |_input, _cx| {});
        let player_focus = cx.focus_handle();
        let theme_field = theme::Field::Bg;
        let (picker_h, picker_s, picker_v) = theme::rgb_to_hsv(theme_field.get(&config.theme));

        let mut app = Self {
            runtime,
            config,
            has_ffmpeg,
            tab: Tab::Search,
            search_kind: SearchKind::Videos,
            search_input: search_input.clone(),
            sub_input: sub_input.clone(),
            categories: std::array::from_fn(|_| CategoryState::default()),
            search_generation: 0,
            feed: Vec::new(),
            feed_multi: false,
            feed_loaded: false,
            feed_generation: 0,
            subs: Vec::new(),
            subs_loaded: false,
            busy: false,
            busy_label: String::new(),
            status: Status::Idle,
            download: None,
            player: None,
            player_generation: 0,
            thumbnails: HashMap::new(),
            avatars: HashMap::new(),
            theme_field,
            picker_h,
            picker_s,
            picker_v,
            hex_input: hex_input.clone(),
            sidebar_title_input: sidebar_title_input.clone(),
            sidebar_sub_input: sidebar_sub_input.clone(),
            sidebar_label_inputs: sidebar_label_inputs.clone(),
            sidebar_settings_input: sidebar_settings_input.clone(),
            player_focus,
            pending_player_focus: false,
            pending_search_focus: false,
            fullscreen: false,
            _subscriptions: Vec::new(),
        };

        let search_sub = cx.subscribe(&search_input, |this, _input, event: &TextInputEvent, cx| {
            if *event == TextInputEvent::Submit {
                this.run_search(cx);
            }
        });
        let sub_sub = cx.subscribe(&sub_input, |this, _input, event: &TextInputEvent, cx| {
            if *event == TextInputEvent::Submit {
                this.add_subscription(cx);
            }
        });
        let hex_sub = cx.subscribe(&hex_input, |this, _input, event: &TextInputEvent, cx| {
            if *event == TextInputEvent::Submit {
                this.apply_hex(cx);
            }
        });
        let sidebar_title_sub = cx.subscribe(
            &sidebar_title_input,
            |this, _input, event: &TextInputEvent, cx| {
                if *event == TextInputEvent::Submit {
                    let text = this.sidebar_title_input.read(cx).text().trim().to_string();
                    this.config.sidebar.title = text;
                    let _ = this.config.save();
                    cx.notify();
                }
            },
        );
        let sidebar_sub_sub = cx.subscribe(
            &sidebar_sub_input,
            |this, _input, event: &TextInputEvent, cx| {
                if *event == TextInputEvent::Submit {
                    let text = this.sidebar_sub_input.read(cx).text().trim().to_string();
                    this.config.sidebar.subtitle = text;
                    let _ = this.config.save();
                    cx.notify();
                }
            },
        );
        let label_subs = sidebar_label_inputs
            .iter()
            .zip(SidebarItem::ALL)
            .map(|(input, item)| {
                cx.subscribe(input, move |this, _input, event: &TextInputEvent, cx| {
                    if *event != TextInputEvent::Submit {
                        return;
                    }
                    let text = this.sidebar_label_inputs[item as usize]
                        .read(cx)
                        .text()
                        .trim()
                        .to_string();
                    match item {
                        SidebarItem::Search => this.config.sidebar.labels.search = text,
                        SidebarItem::Feed => this.config.sidebar.labels.feed = text,
                        SidebarItem::Subscriptions => {
                            this.config.sidebar.labels.subscriptions = text
                        }
                    }
                    let _ = this.config.save();
                    cx.notify();
                })
            })
            .collect::<Vec<_>>();
        let settings_label_sub = cx.subscribe(
            &sidebar_settings_input,
            |this, _input, event: &TextInputEvent, cx| {
                if *event == TextInputEvent::Submit {
                    let text = this
                        .sidebar_settings_input
                        .read(cx)
                        .text()
                        .trim()
                        .to_string();
                    this.config.sidebar.labels.settings = text;
                    let _ = this.config.save();
                    cx.notify();
                }
            },
        );
        let subtitle_font_sub = cx.subscribe(
            &subtitle_font_input,
            |_this, _input, event: &TextInputEvent, _cx| {
                if *event == TextInputEvent::Submit {}
            },
        );
        app._subscriptions = vec![
            search_sub,
            sub_sub,
            hex_sub,
            sidebar_title_sub,
            sidebar_sub_sub,
            settings_label_sub,
            subtitle_font_sub,
        ];
        app._subscriptions.extend(label_subs);
        // detect ffmpeg off the UI thread so the window opens right away
        let runtime = app.runtime.clone();
        cx.spawn(async move |this, cx| {
            let has_ffmpeg = runtime
                .spawn_blocking(config::ffmpeg_available)
                .await
                .unwrap_or(false);
            this.update(cx, |this, cx| {
                this.has_ffmpeg = has_ffmpeg;
                cx.notify();
            })
            .ok();
        })
        .detach();
        app.sync_picker(cx);
        app
    }

    fn sync_picker(&mut self, cx: &mut Context<Self>) {
        let color = self.theme_field.get(&self.config.theme);
        let (h, s, v) = theme::rgb_to_hsv(color);
        self.picker_h = h;
        self.picker_s = s;
        self.picker_v = v;
        let text = theme::hex(color);
        self.hex_input
            .update(cx, |input, cx| input.set_text(text, cx));
    }

    fn select_theme_field(&mut self, field: theme::Field, cx: &mut Context<Self>) {
        self.theme_field = field;
        self.sync_picker(cx);
        cx.notify();
    }

    fn apply_palette(&mut self, index: usize, cx: &mut Context<Self>) {
        self.config.theme = theme::preset(index);
        theme::set(self.config.theme.clone());
        if let Err(err) = self.config.save() {
            self.status = Status::Error(format!("Failed to save theme: {err}"));
        }
        self.sync_picker(cx);
        cx.notify();
    }

    fn apply_picker(&mut self, color: u32, keep_hsv: bool, cx: &mut Context<Self>) {
        self.theme_field.set(&mut self.config.theme, color);
        if !keep_hsv {
            let (h, s, v) = theme::rgb_to_hsv(color);
            self.picker_h = h;
            self.picker_s = s;
            self.picker_v = v;
        }
        theme::set(self.config.theme.clone());
        if let Err(err) = self.config.save() {
            self.status = Status::Error(format!("Failed to save theme: {err}"));
        }
        let text = theme::hex(color);
        self.hex_input
            .update(cx, |input, cx| input.set_text(text, cx));
        cx.notify();
    }

    fn apply_picker_hsv(&mut self, cx: &mut Context<Self>) {
        let color = theme::hsv_to_rgb(self.picker_h, self.picker_s, self.picker_v);
        self.apply_picker(color, true, cx);
    }

    fn apply_hex(&mut self, cx: &mut Context<Self>) {
        let raw = self.hex_input.read(cx).text();
        match theme::parse_hex(&raw) {
            Some(color) => self.apply_picker(color, false, cx),
            None => {
                self.status = Status::Error("Invalid hex color. Use #rrggbb.".into());
                cx.notify();
            }
        }
    }

    fn adjust_channel(&mut self, channel: usize, delta: i16, cx: &mut Context<Self>) {
        let color = self.theme_field.get(&self.config.theme);
        let (mut r, mut g, mut b) = theme::to_rgb(color);
        let value = match channel {
            0 => &mut r,
            1 => &mut g,
            _ => &mut b,
        };
        *value = (*value as i16 + delta).clamp(0, 255) as u8;
        let color = theme::from_rgb(r, g, b);
        self.apply_picker(color, false, cx);
    }

    fn run_search(&mut self, cx: &mut Context<Self>) {
        let query = self.search_input.read(cx).text().trim().to_string();
        if query.is_empty() {
            self.status = Status::Error("Type something to search.".into());
            cx.notify();
            return;
        }

        self.search_generation += 1;
        let generation = self.search_generation;
        for kind in SearchKind::ALL {
            self.categories[kind.index()] = CategoryState::default();
        }

        let primary = self.search_kind;
        self.busy = true;
        self.busy_label = "Searching YouTube...".into();
        self.status = Status::Idle;
        self.search_category(primary, query.clone(), generation, true, cx);

        if self.config.lazy_categories {
            for kind in SearchKind::ALL {
                if kind != primary {
                    self.search_category(kind, query.clone(), generation, false, cx);
                }
            }
        }
        cx.notify();
    }

    fn search_category(
        &mut self,
        kind: SearchKind,
        query: String,
        generation: u64,
        primary: bool,
        cx: &mut Context<Self>,
    ) {
        let index = kind.index();
        self.categories[index].loading = true;
        self.categories[index].error = None;

        let handle = self.runtime.clone();
        let search_type = kind.to_cli();
        let engine = self.config.fetch_engine;
        cx.spawn(async move |this, cx| {
            let result = run_network(handle, async move {
                api::search(&query, &search_type, engine).await
            })
            .await;
            this.update(cx, |this, cx| {
                if this.search_generation != generation {
                    return;
                }
                this.categories[index].loading = false;
                match result {
                    Ok(results) => {
                        let empty = results.is_empty();
                        let ids = results
                            .iter()
                            .map(|result| {
                                result
                                    .video_id
                                    .clone()
                                    .or_else(|| result.playlist_id.clone())
                                    .or_else(|| result.author_id.clone())
                                    .unwrap_or_default()
                            })
                            .collect();
                        let thumb_ids: Vec<String> = results
                            .iter()
                            .filter_map(|result| result.video_id.clone())
                            .collect();
                        let avatar_items: Vec<(String, String)> = results
                            .iter()
                            .filter_map(|result| {
                                Some((result.author_id.clone()?, result.author_icon.clone()?))
                            })
                            .collect();
                        this.categories[index].results = results;
                        this.categories[index].result_ids = ids;
                        this.categories[index].loaded = true;
                        this.categories[index].error = None;
                        this.load_thumbnails(thumb_ids, cx);
                        this.load_avatars(avatar_items, cx);
                        if primary {
                            this.busy = false;
                            if empty {
                                this.status = Status::Info("No results found.".into());
                            }
                        }
                    }
                    Err(err) => {
                        this.categories[index].error = Some(err.clone());
                        if primary {
                            this.busy = false;
                            this.status = Status::Error(err);
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn load_feed(&mut self, cx: &mut Context<Self>) {
        if self.config.subscriptions.is_empty() {
            self.feed.clear();
            self.feed_loaded = true;
            self.status = Status::Info("No subscriptions yet.".into());
            cx.notify();
            return;
        }

        self.feed_generation += 1;
        let generation = self.feed_generation;
        let ids = self.config.subscriptions.clone();
        let multi = ids.len() > 1;
        self.busy = true;
        self.busy_label = "Loading feed...".into();
        self.status = Status::Idle;
        cx.notify();

        let handle = self.runtime.clone();
        cx.spawn(async move |this, cx| {
            let result = run_network(handle, async move { api::feed(&ids).await }).await;
            this.update(cx, |this, cx| {
                if this.feed_generation != generation {
                    return;
                }
                this.busy = false;
                this.feed_loaded = true;
                match result {
                    Ok(feed) => {
                        if feed.is_empty() {
                            this.status = Status::Info("No videos found.".into());
                        }
                        this.feed = feed;
                        this.feed_multi = multi;
                    }
                    Err(err) => this.status = Status::Error(err),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn load_thumbnails(&mut self, video_ids: Vec<String>, cx: &mut Context<Self>) {
        for video_id in video_ids {
            self.ensure_thumbnail(video_id, cx);
        }
    }

    fn ensure_thumbnail(&mut self, video_id: String, cx: &mut Context<Self>) {
        if video_id.is_empty() || self.thumbnails.contains_key(&video_id) {
            return;
        }
        self.thumbnails
            .insert(video_id.clone(), ThumbnailState::Loading);
        let handle = self.runtime.clone();
        cx.spawn(async move |this, cx| {
            let image = load_thumbnail(handle, &video_id).await;
            this.update(cx, |this, cx| {
                let state = match image {
                    Some(image) => ThumbnailState::Ready(image),
                    None => ThumbnailState::Failed,
                };
                this.thumbnails.insert(video_id, state);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn load_avatars(&mut self, items: Vec<(String, String)>, cx: &mut Context<Self>) {
        for (key, url) in items {
            self.ensure_avatar(key, url, cx);
        }
    }

    fn ensure_avatar(&mut self, key: String, url: String, cx: &mut Context<Self>) {
        if key.is_empty() || url.is_empty() || self.avatars.contains_key(&key) {
            return;
        }
        self.avatars.insert(key.clone(), ThumbnailState::Loading);
        let handle = self.runtime.clone();
        cx.spawn(async move |this, cx| {
            let image = load_image_url(handle, url).await;
            this.update(cx, |this, cx| {
                let state = match image {
                    Some(image) => ThumbnailState::Ready(image),
                    None => ThumbnailState::Failed,
                };
                this.avatars.insert(key, state);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn load_subs(&mut self, cx: &mut Context<Self>) {
        if self.config.subscriptions.is_empty() {
            self.subs.clear();
            self.subs_loaded = true;
            cx.notify();
            return;
        }

        let ids = self.config.subscriptions.clone();
        self.busy = true;
        self.busy_label = "Resolving channels...".into();
        self.status = Status::Idle;
        cx.notify();

        let handle = self.runtime.clone();
        cx.spawn(async move |this, cx| {
            let result = run_network(handle, async move {
                let pairs = futures::future::join_all(ids.into_iter().map(|id| async move {
                    let info = api::channel_info(&id).await;
                    let name = info.name.unwrap_or_else(|| "Unknown".to_string());
                    (name, id, info.avatar)
                }))
                .await;
                Ok::<_, anyhow::Error>(pairs)
            })
            .await;

            this.update(cx, |this, cx| {
                this.busy = false;
                this.subs_loaded = true;
                match result {
                    Ok(subs) => {
                        let avatars: Vec<(String, String)> = subs
                            .iter()
                            .filter_map(|(_, id, icon)| icon.clone().map(|url| (id.clone(), url)))
                            .collect();
                        this.subs = subs.into_iter().map(|(name, id, _)| (name, id)).collect();
                        this.load_avatars(avatars, cx);
                    }
                    Err(err) => this.status = Status::Error(err),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn add_subscription(&mut self, cx: &mut Context<Self>) {
        let raw = self.sub_input.read(cx).text().trim().to_string();
        if raw.is_empty() {
            return;
        }

        let lookup = raw.clone();
        self.busy = true;
        self.busy_label = format!("Looking up \"{raw}\"...");
        self.status = Status::Idle;
        cx.notify();

        let handle = self.runtime.clone();
        cx.spawn(async move |this, cx| {
            let resolved = run_network(handle, async move {
                let id = if lookup.starts_with("UC") && lookup.len() > 20 {
                    Some(lookup.clone())
                } else {
                    api::resolve_channel_id(&lookup).await
                };
                Ok::<_, anyhow::Error>(id)
            })
            .await;

            this.update(cx, |this, cx| {
                this.busy = false;
                match resolved {
                    Ok(Some(id)) => this.finish_subscribe(id, cx),
                    Ok(None) => {
                        this.status = Status::Error(format!("Could not find \"{raw}\"."));
                    }
                    Err(err) => this.status = Status::Error(err),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn finish_subscribe(&mut self, id: String, cx: &mut Context<Self>) {
        if self.config.subscriptions.contains(&id) {
            self.status = Status::Info("Already subscribed.".into());
            return;
        }

        self.config.subscriptions.push(id.clone());
        match self.config.save() {
            Ok(()) => {
                self.subs_loaded = false;
                self.feed_loaded = false;
                self.status = Status::Info("Subscribed.".into());
                self.sub_input.update(cx, |input, cx| input.clear(cx));
                if self.tab == Tab::Subs {
                    self.load_subs(cx);
                }
            }
            Err(err) => {
                self.config.subscriptions.retain(|existing| existing != &id);
                self.status = Status::Error(format!("Could not save subscription: {err:#}"));
            }
        }
    }

    fn remove_subscription(&mut self, id: String, cx: &mut Context<Self>) {
        self.config.subscriptions.retain(|existing| existing != &id);
        match self.config.save() {
            Ok(()) => {
                self.subs.retain(|(_, existing)| existing != &id);
                self.feed_loaded = false;
                self.status = Status::Info("Unsubscribed.".into());
            }
            Err(err) => self.status = Status::Error(format!("Could not save config: {err:#}")),
        }
        cx.notify();
    }

    fn play_video(
        &mut self,
        video_id: String,
        title: String,
        duration: Option<f64>,
        cx: &mut Context<Self>,
    ) {
        if video_id.is_empty() {
            return;
        }

        let url = format!("https://www.youtube.com/watch?v={video_id}");
        if self.config.use_external_player {
            self.busy = true;
            self.busy_label = "Resolving stream...".into();
            self.status = Status::Idle;
            cx.notify();

            let handle = self.runtime.clone();
            let conf = self.config.clone();
            let has_ffmpeg = self.has_ffmpeg;
            cx.spawn(async move |this, cx| {
                let result = run_network(handle, async move {
                    player::play_background(&url, &conf, has_ffmpeg).await
                })
                .await;

                this.update(cx, |this, cx| {
                    this.busy = false;
                    this.status = match result {
                        Ok(()) => Status::Info("Streaming in external player.".into()),
                        Err(err) => Status::Error(err),
                    };
                    cx.notify();
                })
                .ok();
            })
            .detach();
            return;
        }

        self.start_internal_player(url, title, duration, cx);
    }

    fn save_video(&mut self, video_id: String, title: String, cx: &mut Context<Self>) {
        if video_id.is_empty() {
            return;
        }
        if self.download.is_some() {
            self.status = Status::Info("A download is already in progress.".into());
            cx.notify();
            return;
        }

        let url = format!("https://www.youtube.com/watch?v={video_id}");
        let quality = self.config.quality();
        let has_ffmpeg = self.has_ffmpeg;
        let dir = download_directory();
        if let Err(err) = std::fs::create_dir_all(&dir) {
            self.status = Status::Error(format!("Could not create download folder: {err}"));
            cx.notify();
            return;
        }

        self.download = Some(DownloadState {
            title: title.clone(),
            progress: 0.0,
        });
        self.status = Status::Idle;
        cx.notify();

        let handle = self.runtime.clone();
        cx.spawn(async move |this, cx| {
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            let mut download = handle.spawn(async move {
                player::download_video(&url, quality, has_ffmpeg, &dir, tx).await
            });

            let mut channel_open = true;
            let outcome = loop {
                tokio::select! {
                    progress = rx.recv(), if channel_open => {
                        match progress {
                            Some(progress) => {
                                this.update(cx, |this, cx| {
                                    if let Some(download) = this.download.as_mut() {
                                        download.progress = progress;
                                    }
                                    cx.notify();
                                })
                                .ok();
                            }
                            None => channel_open = false,
                        }
                    }
                    result = &mut download => break result,
                }
            };

            let result = match outcome {
                Ok(Ok(())) => Ok(()),
                Ok(Err(err)) => Err(friendly_error(&err)),
                Err(err) => Err(format!("The download was interrupted. ({err})")),
            };

            this.update(cx, |this, cx| {
                this.download = None;
                this.status = match result {
                    Ok(()) => Status::Info(format!("Saved {title}.")),
                    Err(err) => Status::Error(err),
                };
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn start_internal_player(
        &mut self,
        url: String,
        title: String,
        duration_hint: Option<f64>,
        cx: &mut Context<Self>,
    ) {
        if let Some(player) = self.player.take() {
            player.stop();
        }

        let generation = self.player_generation + 1;
        self.player_generation = generation;
        let cache_dir = std::env::temp_dir()
            .join("RustTube")
            .join(format!("play-{}-{generation}", std::process::id()));
        let _ = std::fs::create_dir_all(&cache_dir);
        self.player = Some(PlayerView {
            generation,
            title,
            url: url.clone(),
            error: None,
            preparing: Some(0.0),
            cache_dir: Some(cache_dir.clone()),
            stop: Arc::new(AtomicBool::new(false)),
            player: None,
            frame: None,
            paused: false,
            position: 0.0,
            duration: duration_hint.unwrap_or(0.0),
            volume: self.config.volume,
            dragging: false,
            seek_target: None,
            resume_after_seek: false,
            seek_base_count: 0,
            hovered: false,
            controls_visible: false,
            video_bounds: Arc::new(Mutex::new(None)),
            progress_bounds: Arc::new(Mutex::new(None)),
        });
        self.status = Status::Idle;
        self.pending_player_focus = true;
        self.pending_search_focus = false;
        cx.notify();

        let handle = self.runtime.clone();
        let quality = self.config.quality();
        let start_volume = self.config.volume;
        let has_ffmpeg = self.has_ffmpeg;
        let stop = self.player.as_ref().unwrap().stop.clone();

        cx.spawn(async move |this, cx| {
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            let download_dir = cache_dir.clone();
            let mut download = handle.spawn(async move {
                embedded::prepare(&url, quality, has_ffmpeg, &download_dir, tx).await
            });

            let mut channel_open = true;
            let path = loop {
                tokio::select! {
                    progress = rx.recv(), if channel_open => {
                        match progress {
                            Some(progress) => {
                                if stop.load(Ordering::SeqCst) {
                                    download.abort();
                                    let _ = std::fs::remove_dir_all(&cache_dir);
                                    return;
                                }
                                this.update(cx, |this, cx| {
                                    if this.player.as_ref().map(|p| p.generation) == Some(generation) {
                                        if let Some(player) = this.player.as_mut() {
                                            player.preparing = Some(progress);
                                        }
                                        cx.notify();
                                    }
                                })
                                .ok();
                            }
                            None => channel_open = false,
                        }
                    }
                    result = &mut download => break result,
                }
            };

            let path = match path {
                Ok(Ok(path)) => path,
                Ok(Err(err)) => {
                    this.update(cx, |this, cx| {
                        if this.player.as_ref().map(|p| p.generation) == Some(generation) {
                            if let Some(player) = this.player.as_mut() {
                                player.error = Some(friendly_error(&err));
                            }
                            cx.notify();
                        }
                    })
                    .ok();
                    return;
                }
                Err(err) => {
                    this.update(cx, |this, cx| {
                        if this.player.as_ref().map(|p| p.generation) == Some(generation) {
                            if let Some(player) = this.player.as_mut() {
                                player.error =
                                    Some(format!("The download was interrupted. ({err})"));
                            }
                            cx.notify();
                        }
                    })
                    .ok();
                    return;
                }
            };

            if stop.load(Ordering::SeqCst) {
                let _ = std::fs::remove_dir_all(&cache_dir);
                return;
            }

            let mrl = file_mrl(&path);
            let open = handle.spawn_blocking(move || {
                libvlc::VlcPlayer::open_with_audio(&mrl, None, start_volume)
            });
            let player = match open.await {
                Ok(Ok(player)) => Arc::new(player),
                Ok(Err(err)) => {
                    this.update(cx, |this, cx| {
                        if this.player.as_ref().map(|p| p.generation) == Some(generation) {
                            if let Some(player) = this.player.as_mut() {
                                player.error = Some(format!("{err:#}"));
                            }
                            cx.notify();
                        }
                    })
                    .ok();
                    return;
                }
                Err(err) => {
                    this.update(cx, |this, cx| {
                        if this.player.as_ref().map(|p| p.generation) == Some(generation) {
                            if let Some(player) = this.player.as_mut() {
                                player.error = Some(format!("Could not start the player: {err}"));
                            }
                            cx.notify();
                        }
                    })
                    .ok();
                    return;
                }
            };

            let mut alive = true;
            this.update(cx, |this, cx| {
                let Some(view) = this.player.as_mut() else {
                    alive = false;
                    return;
                };
                if view.generation != generation {
                    alive = false;
                    return;
                }
                view.position = player.time();
                view.paused = !player.is_playing();
                view.preparing = None;
                view.player = Some(player.clone());
                cx.notify();
            })
            .ok();
            if !alive {
                return;
            }

            loop {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                let frame = player.take_frame();
                let displayed = player.frame_count();
                let position = player.time();
                let length = player.length();
                let paused = !player.is_playing();
                let volume = player.volume();
                let mut alive = true;
                this.update(cx, |this, cx| {
                    let Some(view) = this.player.as_mut() else {
                        alive = false;
                        return;
                    };
                    if view.generation != generation {
                        alive = false;
                        return;
                    }
                    let mut changed = false;
                    if let Some(frame) = frame {
                        if let Some(image) = video_frame_image(frame) {
                            view.frame = Some(Arc::new(image));
                            changed = true;
                        }
                    }
                    if !view.dragging {
                        let mut shown = position;
                        if let Some((target, at)) = view.seek_target {
                            let elapsed = at.elapsed();
                            // after a seek, resume only once the video output has
                            // shown a frame at the new position, so audio cannot
                            // run ahead while the decoder catches up
                            let ready = if view.resume_after_seek {
                                (displayed > view.seek_base_count
                                    && elapsed >= Duration::from_millis(100))
                                    || elapsed >= Duration::from_secs(5)
                            } else {
                                (position - target).abs() <= 1.0
                                    || elapsed >= Duration::from_secs(3)
                            };
                            if ready {
                                view.seek_target = None;
                                if view.resume_after_seek {
                                    view.resume_after_seek = false;
                                    if let Some(vlc) = view.player.as_ref() {
                                        vlc.set_paused(false);
                                    }
                                    view.paused = false;
                                    changed = true;
                                }
                            } else {
                                shown = target;
                            }
                        }
                        if (view.position - shown).abs() >= 0.001 {
                            view.position = shown;
                            changed = true;
                        }
                    }
                    if length > 0.0 && (view.duration - length).abs() >= 0.001 {
                        view.duration = length;
                        changed = true;
                    }
                    if view.paused != paused {
                        view.paused = paused;
                        changed = true;
                    }
                    if (view.volume - volume).abs() >= 0.5 {
                        view.volume = volume;
                        changed = true;
                    }
                    if changed {
                        cx.notify();
                    }
                })
                .ok();
                if !alive {
                    break;
                }
            }

            let _ = handle.spawn_blocking(move || drop(player)).await;
            let _ = std::fs::remove_dir_all(&cache_dir);
        })
        .detach();
    }

    fn stop_player(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(player) = self.player.take() {
            player.stop();
        }
        if window.is_fullscreen() {
            window.toggle_fullscreen();
        }
        self.fullscreen = false;
        self.pending_player_focus = false;
        self.pending_search_focus = true;
        cx.notify();
    }

    fn toggle_player_pause(&mut self, cx: &mut Context<Self>) {
        let Some(player) = self.player.as_ref() else {
            return;
        };
        let paused = player.paused;
        let vlc = player.player.clone();
        if let Some(vlc) = vlc {
            vlc.set_paused(!paused);
        }
        if let Some(player) = self.player.as_mut() {
            player.paused = !paused;
        }
        cx.notify();
    }

    fn seek_player(&mut self, delta: f64, cx: &mut Context<Self>) {
        let Some(player) = self.player.as_ref() else {
            return;
        };
        let mut target = (player.position + delta).max(0.0);
        if player.duration > 0.0 {
            target = target.min(player.duration);
        }
        self.apply_seek(target, cx);
    }

    // Seek within the merged local file; audio and video are one stream so a
    // plain set_time keeps them together.
    fn apply_seek(&mut self, target: f64, cx: &mut Context<Self>) {
        let Some(player) = self.player.as_mut() else {
            return;
        };
        if let Some(vlc) = player.player.clone() {
            vlc.set_time(target);
        }
        player.position = target;
        player.seek_target = Some((target, Instant::now()));
        cx.notify();
    }

    fn seek_to_pointer(&mut self, x: gpui::Pixels, cx: &mut Context<Self>) {
        let Some(player) = self.player.as_ref() else {
            return;
        };
        let bounds = player
            .progress_bounds
            .lock()
            .ok()
            .and_then(|bounds| *bounds);
        let Some(bounds) = bounds else {
            return;
        };
        let width = f32::from(bounds.size.width);
        if width <= 0.0 {
            return;
        }
        let fraction = (f32::from(x - bounds.origin.x) / width).clamp(0.0, 1.0);
        let duration = player.duration;
        if duration <= 0.0 {
            return;
        }
        let target = duration * f64::from(fraction);
        // preview only, the real seek happens on mouse up
        if let Some(player) = self.player.as_mut() {
            player.position = target;
            player.seek_target = Some((target, Instant::now()));
        }
        cx.notify();
    }

    fn on_progress_down(
        &mut self,
        event: &MouseDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(player) = self.player.as_mut() {
            player.dragging = true;
        }
        self.seek_to_pointer(event.position.x, cx);
    }

    fn on_progress_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.player.as_ref().is_some_and(|player| player.dragging) {
            self.seek_to_pointer(event.position.x, cx);
        }
    }

    fn on_progress_up(
        &mut self,
        _event: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = self.player.as_ref().and_then(|player| player.seek_target);
        if let Some((target, _)) = target {
            self.apply_seek(target, cx);
        }
        if let Some(player) = self.player.as_mut() {
            player.dragging = false;
            player.controls_visible = player.hovered;
        }
        cx.notify();
    }

    fn on_player_mouse_exit(&mut self, cx: &mut Context<Self>) {
        let Some(player) = self.player.as_mut() else {
            return;
        };
        player.hovered = false;
        if player.dragging {
            return;
        }
        if player.controls_visible {
            player.controls_visible = false;
            cx.notify();
        }
    }

    fn on_player_hover(&mut self, hovered: &bool, window: &mut Window, cx: &mut Context<Self>) {
        let hovered = *hovered;
        let inside = if hovered {
            true
        } else {
            let Some(player) = self.player.as_ref() else {
                return;
            };
            let bounds = player.video_bounds.lock().ok().and_then(|bounds| *bounds);
            bounds.is_some_and(|bounds| bounds.contains(&window.mouse_position()))
        };
        let Some(player) = self.player.as_mut() else {
            return;
        };
        player.hovered = inside;
        let visible = inside || player.dragging;
        if player.controls_visible != visible {
            player.controls_visible = visible;
            cx.notify();
        }
    }

    fn on_player_mouse_move(
        &mut self,
        _event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(player) = self.player.as_mut() else {
            return;
        };
        player.hovered = true;
        if !player.controls_visible {
            player.controls_visible = true;
            cx.notify();
        }
    }

    fn set_player_volume(&mut self, volume: f32, cx: &mut Context<Self>) {
        let volume = volume.clamp(0.0, 1.0);
        let vlc = self
            .player
            .as_ref()
            .and_then(|player| player.player.clone());
        if let Some(vlc) = vlc {
            vlc.set_volume(volume);
        }
        if let Some(player) = self.player.as_mut() {
            player.volume = volume;
        }
        cx.notify();
    }

    fn mute_player(&mut self, cx: &mut Context<Self>) {
        let muted = self
            .player
            .as_ref()
            .is_some_and(|player| player.volume <= 0.001);
        let target = if muted { self.config.volume } else { 0.0 };
        self.set_player_volume(target, cx);
    }

    fn on_player_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.player.is_none() {
            return;
        }
        let key = event.keystroke.key.as_str();
        match key {
            "escape" => {
                cx.stop_propagation();
                self.stop_player(window, cx);
            }
            "f" => {
                cx.stop_propagation();
                self.toggle_fullscreen(window, cx);
            }
            "space" | "k" => {
                cx.stop_propagation();
                self.toggle_player_pause(cx);
            }
            "j" => {
                cx.stop_propagation();
                self.seek_player(-10.0, cx);
            }
            "l" => {
                cx.stop_propagation();
                self.seek_player(10.0, cx);
            }
            "left" => {
                cx.stop_propagation();
                self.seek_player(-5.0, cx);
            }
            "right" => {
                cx.stop_propagation();
                self.seek_player(5.0, cx);
            }
            "up" => {
                cx.stop_propagation();
                let volume = self.player.as_ref().map_or(0.0, |player| player.volume);
                self.set_player_volume(volume + 0.05, cx);
            }
            "down" => {
                cx.stop_propagation();
                let volume = self.player.as_ref().map_or(0.0, |player| player.volume);
                self.set_player_volume(volume - 0.05, cx);
            }
            "m" => {
                cx.stop_propagation();
                self.mute_player(cx);
            }
            _ => {}
        }
    }

    fn toggle_fullscreen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.toggle_fullscreen();
        self.fullscreen = window.is_fullscreen();
        cx.notify();
    }

    fn render_thumbnail(&self, video_id: &str) -> AnyElement {
        let frame = div()
            .w(px(176.))
            .h(px(99.))
            .flex_shrink_0()
            .rounded_md()
            .overflow_hidden()
            .bg(rgb(theme::surface_alt()));

        match self.thumbnails.get(video_id) {
            Some(ThumbnailState::Ready(image)) => frame
                .child(
                    img(ImageSource::Render(image.clone()))
                        .size_full()
                        .object_fit(ObjectFit::Cover),
                )
                .into_any_element(),
            Some(ThumbnailState::Loading) => frame
                .flex()
                .items_center()
                .justify_center()
                .child(pulse_dot())
                .into_any_element(),
            _ => frame
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(theme::text_dim()))
                        .child("No preview"),
                )
                .into_any_element(),
        }
    }

    fn render_avatar(&self, key: &str, size: f32, initial: String) -> AnyElement {
        let frame = div()
            .size(px(size))
            .flex_shrink_0()
            .rounded_full()
            .overflow_hidden()
            .bg(rgb(theme::surface_alt()))
            .border_1()
            .border_color(rgb(theme::border()));
        match self.avatars.get(key) {
            Some(ThumbnailState::Ready(image)) => frame
                .child(
                    img(ImageSource::Render(image.clone()))
                        .size_full()
                        .object_fit(ObjectFit::Cover),
                )
                .into_any_element(),
            Some(ThumbnailState::Loading) => frame
                .flex()
                .items_center()
                .justify_center()
                .child(pulse_dot())
                .into_any_element(),
            _ => frame
                .flex()
                .items_center()
                .justify_center()
                .text_lg()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme::text()))
                .child(initial)
                .into_any_element(),
        }
    }

    fn render_results(&self, cx: &mut Context<Self>) -> AnyElement {
        let state = &self.categories[self.search_kind.index()];
        if state.loading && state.results.is_empty() {
            return loading_state("Searching YouTube...").into_any_element();
        }
        if let Some(error) = state.error.as_ref() {
            return error_state(error, cx).into_any_element();
        }
        if state.results.is_empty() {
            if state.loaded {
                return empty_state("No results", "Try a different query.").into_any_element();
            }
            return empty_state("Search YouTube", "Type a query above and press Enter.")
                .into_any_element();
        }

        let count = state.results.len();
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .rounded_lg()
            .border_1()
            .border_color(rgb(theme::border()))
            .overflow_hidden()
            .child(
                uniform_list(
                    ("search-results", self.search_kind as usize),
                    count,
                    cx.processor(|this, range: Range<usize>, _window, cx| {
                        let mut rows = Vec::with_capacity(range.len());
                        for index in range {
                            rows.push(this.render_result_row(index, cx));
                        }
                        rows
                    }),
                )
                .w_full()
                .h_full(),
            )
            .into_any_element()
    }

    fn render_result_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let state = &self.categories[self.search_kind.index()];
        let Some(result) = state.results.get(index) else {
            return div().into_any_element();
        };

        let id = state.result_ids.get(index).cloned().unwrap_or_default();
        let title = result.title.clone();
        let channel = result.author.clone().unwrap_or_default();
        let meta = result_meta(result);
        let is_channel = self.search_kind == SearchKind::Channels;
        let is_playlist = result.playlist_id.is_some();
        let is_video = result.video_id.is_some();
        let subscribers = result.subscribers;
        let subscribed = self.config.subscriptions.iter().any(|entry| entry == &id);
        let play_duration = result.duration.as_deref().and_then(parse_duration);

        if is_channel {
            let initial = title
                .chars()
                .next()
                .unwrap_or('?')
                .to_uppercase()
                .to_string();
            let subs = subscribers
                .map(|count| format!("{} subscribers", fmt_count(count)))
                .unwrap_or_else(|| "Channel".to_string());
            let subscribe_id = id.clone();
            let channel_url = format!("https://www.youtube.com/channel/{id}");
            let actions = div()
                .flex()
                .items_center()
                .gap_2()
                .flex_shrink_0()
                .child(action_button(
                    ("subscribe", index),
                    if subscribed {
                        "Subscribed"
                    } else {
                        "Subscribe"
                    },
                    !subscribed,
                    cx.listener(move |this, _event, _window, cx| {
                        cx.stop_propagation();
                        if subscribed {
                            this.status = Status::Info("Already subscribed.".into());
                            cx.notify();
                        } else {
                            this.finish_subscribe(subscribe_id.clone(), cx);
                        }
                    }),
                ));

            let avatar = self.render_avatar(&id, 56.0, initial);

            return div()
                .id(("result", index))
                .flex()
                .items_center()
                .gap_4()
                .w_full()
                .h(px(88.))
                .px_4()
                .cursor_pointer()
                .border_b_1()
                .border_color(rgb(theme::border()))
                .hover(|row| row.bg(rgb(theme::surface())))
                .on_click(cx.listener(move |_this, _event, _window, cx| cx.open_url(&channel_url)))
                .child(avatar)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(theme::text()))
                                .truncate()
                                .child(title),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(theme::text_muted()))
                                .child(subs),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(theme::text_dim()))
                                .truncate()
                                .child(id),
                        ),
                )
                .child(actions)
                .into_any_element();
        }

        let actions = if is_playlist {
            div().flex().items_center().gap_2().flex_shrink_0()
        } else {
            let save_id = id.clone();
            let save_title = title.clone();
            div()
                .flex()
                .items_center()
                .gap_2()
                .flex_shrink_0()
                .child(action_button(
                    ("save", index),
                    "Save",
                    false,
                    cx.listener(move |this, _event, _window, cx| {
                        cx.stop_propagation();
                        this.save_video(save_id.clone(), save_title.clone(), cx);
                    }),
                ))
        };

        let leading = if is_video {
            self.render_thumbnail(&id)
        } else {
            div()
                .w(px(176.))
                .h(px(99.))
                .flex_shrink_0()
                .rounded_md()
                .bg(rgb(theme::surface_alt()))
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .text_color(rgb(theme::text_dim()))
                .child("Playlist")
                .into_any_element()
        };

        let playlist_url = format!("https://www.youtube.com/playlist?list={id}");
        let play_id = id.clone();
        let play_title = title.clone();

        div()
            .id(("result", index))
            .flex()
            .items_center()
            .gap_4()
            .w_full()
            .h(px(116.))
            .px_4()
            .cursor_pointer()
            .border_b_1()
            .border_color(rgb(theme::border()))
            .hover(|row| row.bg(rgb(theme::surface())))
            .when(is_playlist, |row| {
                row.on_click(
                    cx.listener(move |_this, _event, _window, cx| cx.open_url(&playlist_url)),
                )
            })
            .when(!is_playlist, |row| {
                row.on_click(cx.listener(move |this, _event, _window, cx| {
                    this.play_video(play_id.clone(), play_title.clone(), play_duration, cx)
                }))
            })
            .child(leading)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(theme::text()))
                            .truncate()
                            .child(title),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .text_color(rgb(theme::text_muted()))
                            .child(div().truncate().child(channel))
                            .when(!meta.is_empty(), |line| {
                                line.child(
                                    div().text_color(rgb(theme::text_dim())).child("\u{2022}"),
                                )
                                .child(div().truncate().child(meta))
                            }),
                    ),
            )
            .child(actions)
            .into_any_element()
    }

    fn render_feed(&self, cx: &mut Context<Self>) -> AnyElement {
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .w_full()
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(theme::text()))
                    .child("Feed"),
            )
            .child(action_button(
                ("reload-feed", 0usize),
                "Reload",
                false,
                cx.listener(|this, _event, _window, cx| this.load_feed(cx)),
            ));

        let body: AnyElement = if self.config.subscriptions.is_empty() {
            empty_state(
                "No subscriptions yet",
                "Add channels from the Subscriptions tab or search.",
            )
            .into_any_element()
        } else if self.busy && self.feed.is_empty() {
            loading_state(&self.busy_label).into_any_element()
        } else if self.feed.is_empty() {
            empty_state("Feed is empty", "Reload to load the latest videos.").into_any_element()
        } else {
            let count = self.feed.len();
            let multi = self.feed_multi;
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .w_full()
                .rounded_lg()
                .border_1()
                .border_color(rgb(theme::border()))
                .overflow_hidden()
                .child(
                    uniform_list(
                        "feed",
                        count,
                        cx.processor(move |this, range: Range<usize>, _window, cx| {
                            let mut rows = Vec::with_capacity(range.len());
                            for index in range {
                                // only fetch thumbnails for rows actually on screen
                                if let Some(video_id) =
                                    this.feed.get(index).map(|video| video.video_id.clone())
                                {
                                    this.ensure_thumbnail(video_id, cx);
                                }
                                rows.push(this.render_feed_row(index, multi, cx));
                            }
                            rows
                        }),
                    )
                    .w_full()
                    .h_full(),
                )
                .into_any_element()
        };

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .gap_3()
            .child(header)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(body),
            )
            .into_any_element()
    }

    fn render_feed_row(&self, index: usize, multi: bool, cx: &mut Context<Self>) -> AnyElement {
        let Some(video) = self.feed.get(index) else {
            return div().into_any_element();
        };

        let id = video.video_id.clone();
        let title = video.title.clone();
        let save_title = title.clone();
        let thumbnail = self.render_thumbnail(&id);
        let play_id = id.clone();
        let play_title = title.clone();
        let save_id = id;
        let channel = video.author.clone();
        let date = video.published_date().to_string();

        div()
            .id(("feed", index))
            .flex()
            .items_center()
            .gap_4()
            .w_full()
            .h(px(116.))
            .px_4()
            .cursor_pointer()
            .border_b_1()
            .border_color(rgb(theme::border()))
            .hover(|row| row.bg(rgb(theme::surface())))
            .on_click(cx.listener(move |this, _event, _window, cx| {
                this.play_video(play_id.clone(), play_title.clone(), None, cx)
            }))
            .child(thumbnail)
            .child(
                div()
                    .w(px(84.))
                    .text_xs()
                    .text_color(rgb(theme::text_muted()))
                    .child(date),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .child(title),
                    )
                    .when(multi, |column| {
                        column.child(
                            div()
                                .text_xs()
                                .text_color(rgb(theme::text_dim()))
                                .truncate()
                                .child(channel),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .child(action_button(
                        ("feed-save", index),
                        "Save",
                        false,
                        cx.listener(move |this, _event, _window, cx| {
                            cx.stop_propagation();
                            this.save_video(save_id.clone(), save_title.clone(), cx);
                        }),
                    )),
            )
            .into_any_element()
    }

    fn render_subs(&self, cx: &mut Context<Self>) -> AnyElement {
        let add_row = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_1()
                    .h(px(40.))
                    .px_3()
                    .rounded_lg()
                    .bg(rgb(theme::surface()))
                    .border_1()
                    .border_color(rgb(theme::border()))
                    .child(div().flex_1().child(self.sub_input.clone())),
            )
            .child(action_button(
                ("add-sub", 0usize),
                "Add",
                true,
                cx.listener(|this, _event, _window, cx| this.add_subscription(cx)),
            ));

        let body = if !self.subs.is_empty() {
            div()
                .flex()
                .flex_col()
                .h_full()
                .w_full()
                .rounded_lg()
                .border_1()
                .border_color(rgb(theme::border()))
                .id("subs-list")
                .overflow_y_scroll()
                .children(self.subs.iter().enumerate().map(|(index, (name, id))| {
                    let remove_id = id.clone();
                    let initial = name
                        .chars()
                        .next()
                        .unwrap_or('?')
                        .to_uppercase()
                        .to_string();
                    div()
                        .id(("sub", index))
                        .flex()
                        .items_center()
                        .gap_4()
                        .h(px(58.))
                        .px_4()
                        .border_b_1()
                        .border_color(rgb(theme::border()))
                        .hover(|row| row.bg(rgb(theme::surface())))
                        .child(self.render_avatar(id, 36.0, initial))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .gap_1()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::MEDIUM)
                                        .truncate()
                                        .child(name.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(theme::text_dim()))
                                        .child(id.clone()),
                                ),
                        )
                        .child(action_button(
                            ("unsub", index),
                            "Unsubscribe",
                            false,
                            cx.listener(move |this, _event, _window, cx| {
                                this.remove_subscription(remove_id.clone(), cx)
                            }),
                        ))
                }))
                .into_any_element()
        } else if self.busy {
            loading_state(&self.busy_label).into_any_element()
        } else {
            empty_state("No subscriptions", "Add a channel by name or ID above.").into_any_element()
        };

        div()
            .flex()
            .flex_col()
            .h_full()
            .w_full()
            .gap_4()
            .p_6()
            .child(add_row)
            .child(div().flex_1().min_h_0().w_full().child(body))
            .into_any_element()
    }

    fn render_theme_card(&self, cx: &mut Context<Self>) -> AnyElement {
        card()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .px_5()
                    .py_4()
                    .child(section("Palettes"))
                    .child(self.render_preset_pills(cx))
                    .child(divider())
                    .child(section("Custom colors"))
                    .child(self.render_field_pills(cx))
                    .child(divider())
                    .child(self.render_color_controls(cx)),
            )
            .into_any_element()
    }

    fn render_preset_pills(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .children(theme::PRESET_NAMES.iter().enumerate().map(|(index, name)| {
                let active = self.config.theme == theme::preset(index);
                let accent = self.config.theme.accent;
                let accent_soft = self.config.theme.accent_soft;
                let surface_alt = self.config.theme.surface_alt;
                let border = self.config.theme.border;
                let border_strong = self.config.theme.border_strong;
                let text = self.config.theme.text;
                let text_muted = self.config.theme.text_muted;
                div()
                    .id(("palette", index))
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .text_xs()
                    .cursor_pointer()
                    .border_1()
                    .when(active, |pill| {
                        pill.bg(rgb(accent_soft))
                            .border_color(rgb(accent))
                            .text_color(rgb(accent))
                    })
                    .when(!active, |pill| {
                        pill.bg(rgb(surface_alt))
                            .border_color(rgb(border))
                            .text_color(rgb(text_muted))
                    })
                    .hover(|pill| pill.border_color(rgb(border_strong)).text_color(rgb(text)))
                    .on_click(
                        cx.listener(move |this, _event, _window, cx| this.apply_palette(index, cx)),
                    )
                    .child(*name)
            }))
    }

    fn render_field_pills(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .children(theme::Field::ALL.iter().map(|field| {
                let field = *field;
                let active = field == self.theme_field;
                let color = field.get(&self.config.theme);
                let accent = self.config.theme.accent;
                let accent_soft = self.config.theme.accent_soft;
                let surface_alt = self.config.theme.surface_alt;
                let border = self.config.theme.border;
                let border_strong = self.config.theme.border_strong;
                let text = self.config.theme.text;
                let text_muted = self.config.theme.text_muted;
                div()
                    .id(("field", field as usize))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .text_xs()
                    .cursor_pointer()
                    .border_1()
                    .when(active, |pill| {
                        pill.bg(rgb(accent_soft))
                            .border_color(rgb(accent))
                            .text_color(rgb(accent))
                    })
                    .when(!active, |pill| {
                        pill.bg(rgb(surface_alt))
                            .border_color(rgb(border))
                            .text_color(rgb(text_muted))
                    })
                    .hover(|pill| pill.border_color(rgb(border_strong)).text_color(rgb(text)))
                    .on_click(cx.listener(move |this, _event, _window, cx| {
                        this.select_theme_field(field, cx)
                    }))
                    .child(div().size(px(10.)).rounded_sm().bg(rgb(color)))
                    .child(field.label())
            }))
    }

    fn render_color_controls(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let color = self.theme_field.get(&self.config.theme);
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .size(px(48.))
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(theme::border_strong()))
                            .bg(rgb(color)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(self.theme_field.label()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::text_muted()))
                                    .child(theme::hex(color)),
                            ),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::text_muted()))
                                    .child("Hex"),
                            )
                            .child(
                                div()
                                    .w(px(110.))
                                    .h(px(30.))
                                    .px_2()
                                    .rounded_md()
                                    .bg(rgb(theme::surface_alt()))
                                    .border_1()
                                    .border_color(rgb(theme::border()))
                                    .flex()
                                    .items_center()
                                    .child(self.hex_input.clone()),
                            ),
                    ),
            )
            .child(self.render_hue_bar(cx))
            .child(self.render_sat_bar(cx))
            .child(self.render_val_bar(cx))
            .child(self.render_rgb_steppers(cx))
    }

    fn render_hue_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        const STEPS: usize = 24;
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(theme::text_dim()))
                    .child("Hue"),
            )
            .child(
                div()
                    .flex()
                    .w_full()
                    .h(px(20.))
                    .rounded_md()
                    .overflow_hidden()
                    .border_1()
                    .border_color(rgb(theme::border()))
                    .children((0..STEPS).map(move |index| {
                        let hue = (index as f32 + 0.5) * (360.0 / STEPS as f32);
                        div()
                            .id(("hue", index))
                            .flex_1()
                            .h_full()
                            .bg(rgb(theme::hsv_to_rgb(hue, 1.0, 1.0)))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _event, _window, cx| {
                                this.picker_h = hue;
                                this.apply_picker_hsv(cx);
                            }))
                    })),
            )
    }

    fn render_sat_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        const STEPS: usize = 12;
        let hue = self.picker_h;
        let value = self.picker_v.max(0.35);
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(theme::text_dim()))
                    .child("Saturation"),
            )
            .child(
                div()
                    .flex()
                    .w_full()
                    .h(px(20.))
                    .rounded_md()
                    .overflow_hidden()
                    .border_1()
                    .border_color(rgb(theme::border()))
                    .children((0..STEPS).map(move |index| {
                        let sat = (index as f32 + 0.5) / STEPS as f32;
                        div()
                            .id(("sat", index))
                            .flex_1()
                            .h_full()
                            .bg(rgb(theme::hsv_to_rgb(hue, sat, value)))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _event, _window, cx| {
                                this.picker_s = sat;
                                this.apply_picker_hsv(cx);
                            }))
                    })),
            )
    }

    fn render_val_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        const STEPS: usize = 12;
        let hue = self.picker_h;
        let sat = self.picker_s;
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(theme::text_dim()))
                    .child("Brightness"),
            )
            .child(
                div()
                    .flex()
                    .w_full()
                    .h(px(20.))
                    .rounded_md()
                    .overflow_hidden()
                    .border_1()
                    .border_color(rgb(theme::border()))
                    .children((0..STEPS).map(move |index| {
                        let value = (index as f32 + 0.5) / STEPS as f32;
                        div()
                            .id(("val", index))
                            .flex_1()
                            .h_full()
                            .bg(rgb(theme::hsv_to_rgb(hue, sat, value)))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _event, _window, cx| {
                                this.picker_v = value;
                                this.apply_picker_hsv(cx);
                            }))
                    })),
            )
    }

    fn render_rgb_steppers(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (r, g, b) = theme::to_rgb(self.theme_field.get(&self.config.theme));
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_4()
            .child(self.render_channel(0, "R", r, cx))
            .child(self.render_channel(1, "G", g, cx))
            .child(self.render_channel(2, "B", b, cx))
    }

    fn render_channel(
        &self,
        channel: usize,
        label: &'static str,
        value: u8,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .w(px(12.))
                    .text_xs()
                    .text_color(rgb(theme::text_muted()))
                    .child(label),
            )
            .child(action_button(
                ("channel-minus", channel),
                "-",
                false,
                cx.listener(move |this, _event, _window, cx| this.adjust_channel(channel, -1, cx)),
            ))
            .child(
                div()
                    .w(px(32.))
                    .flex()
                    .justify_center()
                    .text_xs()
                    .child(value.to_string()),
            )
            .child(action_button(
                ("channel-plus", channel),
                "+",
                false,
                cx.listener(move |this, _event, _window, cx| this.adjust_channel(channel, 1, cx)),
            ))
    }

    fn nav_item(
        &self,
        tab: Tab,
        icon: &str,
        label: &str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active = self.tab == tab;
        let show_labels = self.config.sidebar.show_labels;
        div()
            .id(("nav", tab as usize))
            .flex()
            .items_center()
            .gap_3()
            .mx_2()
            .my_1()
            .px_3()
            .py_2()
            .rounded_md()
            .text_sm()
            .cursor_pointer()
            .when(active, |d| {
                d.bg(rgb(theme::accent_soft()))
                    .text_color(rgb(theme::accent()))
            })
            .when(!active, |d| {
                d.text_color(rgb(theme::text_muted()))
                    .hover(|d| d.bg(rgb(theme::surface())))
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.activate_tab(tab, window, cx);
            }))
            .child(
                div()
                    .w(px(18.))
                    .flex()
                    .justify_center()
                    .child(icon.to_string()),
            )
            .when(show_labels, |d| d.child(label.to_string()))
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut col = div()
            .flex()
            .flex_col()
            .w(px(self.config.sidebar.width()))
            .h_full()
            .bg(rgb(theme::sidebar()))
            .border_r_1()
            .border_color(rgb(theme::border()));

        let title = self.config.sidebar.title.trim();
        let subtitle = self.config.sidebar.subtitle.trim();
        if self.config.sidebar.show_header && (!title.is_empty() || !subtitle.is_empty()) {
            let mut header = div().flex().flex_col().gap_1().px_4().py_4();
            if !title.is_empty() {
                header = header.child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title.to_string()),
                );
            }
            if !subtitle.is_empty() {
                header = header.child(
                    div()
                        .text_xs()
                        .text_color(rgb(theme::text_muted()))
                        .child(subtitle.to_string()),
                );
            }
            col = col.child(header).child(divider());
        }

        for item in &self.config.sidebar.items {
            let tab = match item {
                SidebarItem::Search => Tab::Search,
                SidebarItem::Feed => Tab::Feed,
                SidebarItem::Subscriptions => Tab::Subs,
            };
            col = col.child(self.nav_item(
                tab,
                item.icon(),
                self.config.sidebar.labels.get(*item),
                cx,
            ));
        }

        col = col.child(div().flex_1());

        col.child(self.nav_item(
            Tab::Settings,
            "\u{2699}",
            self.config.sidebar.labels.settings_label(),
            cx,
        ))
    }

    fn render_content(&self, cx: &mut Context<Self>) -> AnyElement {
        let body = match self.tab {
            Tab::Search => self.render_search(cx),
            Tab::Feed => self.render_feed(cx),
            Tab::Subs => self.render_subs(cx),
            Tab::Settings => self.render_settings(cx),
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .p_4()
            .gap_3()
            .child(body)
            .into_any_element()
    }

    fn render_search(&self, cx: &mut Context<Self>) -> AnyElement {
        let search_bar = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_1()
                    .h(px(40.))
                    .px_3()
                    .rounded_lg()
                    .bg(rgb(theme::surface()))
                    .border_1()
                    .border_color(rgb(theme::border()))
                    .child(div().flex_1().child(self.search_input.clone())),
            )
            .child(action_button(
                ("run-search", 0usize),
                "Search",
                true,
                cx.listener(|this, _event, _window, cx| this.run_search(cx)),
            ));

        let mut tabs = div().flex().items_center().gap_2();
        for kind in SearchKind::ALL {
            let active = self.search_kind == kind;
            let label = match kind {
                SearchKind::Videos => "Videos",
                SearchKind::Music => "Music",
                SearchKind::Playlists => "Playlists",
                SearchKind::Channels => "Channels",
            };
            tabs = tabs.child(
                div()
                    .id(("search-kind", kind as usize))
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .text_xs()
                    .cursor_pointer()
                    .when(active, |d| {
                        d.bg(rgb(theme::accent_soft()))
                            .text_color(rgb(theme::accent()))
                    })
                    .when(!active, |d| {
                        d.bg(rgb(theme::surface_alt()))
                            .text_color(rgb(theme::text_muted()))
                            .hover(|d| d.text_color(rgb(theme::text())))
                    })
                    .on_click(cx.listener(move |this, _event, _window, cx| {
                        this.search_kind = kind;
                        cx.notify();
                    }))
                    .child(label),
            );
        }

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_3()
            .child(search_bar)
            .child(tabs)
            .child(self.render_results(cx))
            .into_any_element()
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        match self.tab {
            Tab::Search => self.run_search(cx),
            Tab::Feed => self.load_feed(cx),
            Tab::Subs => self.load_subs(cx),
            Tab::Settings => cx.notify(),
        }
    }

    /// Switches to `tab`, reloading feed and subs so they stay fresh.
    fn activate_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        if self.player.is_some() {
            self.stop_player(window, cx);
        }
        self.tab = tab;
        match tab {
            Tab::Feed => self.load_feed(cx),
            Tab::Subs => self.load_subs(cx),
            Tab::Search | Tab::Settings => cx.notify(),
        }
    }

    fn set_external_player(&mut self, kind: crate::config::PlayerKind, cx: &mut Context<Self>) {
        self.config.external_player = kind;
        let _ = self.config.save();
        cx.notify();
    }

    fn set_fetch_engine(&mut self, engine: config::FetchEngine, cx: &mut Context<Self>) {
        self.config.fetch_engine = engine;
        let _ = self.config.save();
        cx.notify();
    }

    fn set_toggle(&mut self, kind: Toggle, value: bool, cx: &mut Context<Self>) {
        match kind {
            Toggle::Info => self.config.show_info = value,
            Toggle::External => self.config.use_external_player = value,
            Toggle::Lazy => self.config.lazy_categories = value,
            Toggle::SidebarHeader => self.config.sidebar.show_header = value,
            Toggle::SidebarLabels => self.config.sidebar.show_labels = value,
        }
        let _ = self.config.save();
        cx.notify();
    }

    fn adjust_desc_lines(&mut self, delta: i32, cx: &mut Context<Self>) {
        let next = (self.config.desc_lines as i32 + delta).clamp(1, 10) as usize;
        self.config.desc_lines = next;
        let _ = self.config.save();
        cx.notify();
    }

    fn adjust_sidebar_width(&mut self, delta: f32, cx: &mut Context<Self>) {
        self.config.sidebar.width = (self.config.sidebar.width + delta).clamp(180.0, 320.0);
        let _ = self.config.save();
        cx.notify();
    }

    fn move_sidebar_item(&mut self, index: usize, delta: isize, cx: &mut Context<Self>) {
        let target = index as isize + delta;
        let len = self.config.sidebar.items.len();
        if target < 0 || target as usize >= len {
            return;
        }
        self.config.sidebar.items.swap(index, target as usize);
        let _ = self.config.save();
        cx.notify();
    }

    fn hide_sidebar_item(&mut self, item: SidebarItem, cx: &mut Context<Self>) {
        self.config.sidebar.items.retain(|entry| *entry != item);
        let _ = self.config.save();
        cx.notify();
    }

    fn show_sidebar_item(&mut self, item: SidebarItem, cx: &mut Context<Self>) {
        if !self.config.sidebar.items.contains(&item) {
            self.config.sidebar.items.push(item);
            let _ = self.config.save();
        }
        cx.notify();
    }

    fn render_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let config_path = Config::path()
            .map(|path| path.display().to_string())
            .unwrap_or_default();

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .gap_4()
            .p_4()
            .id("settings-scroll")
            .overflow_y_scroll()
            .child(section("Playback"))
            .child(
                card()
                    .child(setting_row(
                        "Video quality",
                        "Maximum height for playback and downloads.",
                        quality_pills(self.config.quality(), cx),
                    ))
                    .child(divider())
                    .child(setting_row(
                        "Search engine",
                        "Search results and external stream links. The built-in player and downloads use yt-dlp.",
                        engine_pills(self.config.fetch_engine, cx),
                    ))
                    .child(divider())
                    .child(setting_row(
                        "Use external player",
                        "Play videos in MPV or VLC instead of the built-in player.",
                        toggle_pills(
                            "external",
                            self.config.use_external_player,
                            Toggle::External,
                            cx,
                        ),
                    ))
                    .when(self.config.use_external_player, |card| {
                        card.child(divider()).child(setting_row(
                            "External player",
                            "Preferred app when external playback is on.",
                            player_pills(self.config.external_player, cx),
                        ))
                    })
                    .child(divider())
                    .child(setting_row(
                        "Lazy search categories",
                        "Load other result types in the background.",
                        toggle_pills("lazy", self.config.lazy_categories, Toggle::Lazy, cx),
                    ))
                    .child(divider())
                    .child(setting_row(
                        "Show video info",
                        "Print title, channel, and stats before playing in the terminal.",
                        toggle_pills("info", self.config.show_info, Toggle::Info, cx),
                    ))
                    .child(divider())
                    .child(setting_row(
                        "Description lines",
                        "How many description lines to show. 0 shows the full text.",
                        desc_stepper(self.config.desc_lines, cx),
                    )),
            )
            .child(section("Sidebar"))
            .child(self.render_sidebar_settings(cx))
            .child(section("Appearance"))
            .child(self.render_theme_card(cx))
            .child(section("Environment"))
            .child(
                card()
                    .child(info_row(
                        "ffmpeg",
                        if self.has_ffmpeg {
                            "available"
                        } else {
                            "not found"
                        },
                        if self.has_ffmpeg {
                            theme::success()
                        } else {
                            theme::warning()
                        },
                    ))
                    .child(divider())
                    .child(info_row("Config file", &config_path, theme::text_muted())),
            )
            .into_any_element()
    }

    fn render_sidebar_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let title_input = input_box(self.sidebar_title_input.clone());
        let subtitle_input = input_box(self.sidebar_sub_input.clone());

        let mut labels = div().flex().flex_col().gap_2();
        for item in SidebarItem::ALL {
            labels = labels.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(92.))
                            .text_xs()
                            .text_color(rgb(theme::text_muted()))
                            .child(item.label()),
                    )
                    .child(input_box(self.sidebar_label_inputs[item as usize].clone())),
            );
        }
        labels = labels.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .w(px(92.))
                        .text_xs()
                        .text_color(rgb(theme::text_muted()))
                        .child("Settings"),
                )
                .child(input_box(self.sidebar_settings_input.clone())),
        );

        let mut items = card();
        for (index, item) in self.config.sidebar.items.iter().enumerate() {
            items = items.child(self.sidebar_item_row(index, *item, cx));
            items = items.child(divider());
        }
        for item in SidebarItem::ALL {
            if self.config.sidebar.items.contains(&item) {
                continue;
            }
            items = items.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .px_5()
                    .py_3()
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(theme::text_muted()))
                            .child(format!("{} (hidden)", self.config.sidebar.labels.get(item))),
                    )
                    .child(action_button(
                        ("sidebar-show", item as usize),
                        "Show",
                        false,
                        cx.listener(move |this, _event, _window, cx| {
                            this.show_sidebar_item(item, cx);
                        }),
                    )),
            );
            items = items.child(divider());
        }

        card()
            .child(setting_row(
                "Sidebar width",
                "Width of the left navigation panel.",
                sidebar_width_stepper(self.config.sidebar.width(), cx),
            ))
            .child(divider())
            .child(setting_row(
                "Show header",
                "Display the title block at the top of the sidebar.",
                toggle_pills(
                    "sidebar-header",
                    self.config.sidebar.show_header,
                    Toggle::SidebarHeader,
                    cx,
                ),
            ))
            .child(divider())
            .child(setting_row(
                "Show labels",
                "Show text labels next to navigation icons.",
                toggle_pills(
                    "sidebar-labels",
                    self.config.sidebar.show_labels,
                    Toggle::SidebarLabels,
                    cx,
                ),
            ))
            .child(divider())
            .child(setting_row(
                "Title",
                "Heading text. Press Enter to apply.",
                title_input,
            ))
            .child(divider())
            .child(setting_row(
                "Subtitle",
                "Small text under the heading. Press Enter to apply.",
                subtitle_input,
            ))
            .child(divider())
            .child(setting_row(
                "Labels",
                "Rename sidebar items. Press Enter to apply.",
                labels,
            ))
            .child(divider())
            .child(items)
            .into_any_element()
    }

    fn sidebar_item_row(
        &self,
        index: usize,
        item: SidebarItem,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let can_up = index > 0;
        let can_down = index + 1 < self.config.sidebar.items.len();
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_4()
            .px_5()
            .py_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .min_w(px(120.))
                    .child(div().w(px(18.)).text_sm().child(item.icon()))
                    .child(
                        div()
                            .text_sm()
                            .truncate()
                            .child(self.config.sidebar.labels.get(item).to_string()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .when(can_up, |row| {
                        row.child(action_button(
                            ("sidebar-up", index),
                            "Up",
                            false,
                            cx.listener(move |this, _event, _window, cx| {
                                this.move_sidebar_item(index, -1, cx);
                            }),
                        ))
                    })
                    .when(can_down, |row| {
                        row.child(action_button(
                            ("sidebar-down", index),
                            "Down",
                            false,
                            cx.listener(move |this, _event, _window, cx| {
                                this.move_sidebar_item(index, 1, cx);
                            }),
                        ))
                    })
                    .child(action_button(
                        ("sidebar-hide", index),
                        "Hide",
                        false,
                        cx.listener(move |this, _event, _window, cx| {
                            this.hide_sidebar_item(item, cx);
                        }),
                    )),
            )
    }

    fn render_player(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(player) = self.player.as_ref() else {
            return div().into_any_element();
        };

        if player.controls_visible {
            let entity = cx.entity();
            window.on_next_frame(move |window, cx| {
                if !window.is_window_hovered() {
                    entity.update(cx, |this, cx| this.on_player_mouse_exit(cx));
                }
            });
        }

        let title = player.title.clone();
        let url = player.url.clone();
        let error = player.error.clone();
        let preparing = player.preparing;
        let frame = player.frame.clone();
        let paused = player.paused;
        let position = player.position;
        let duration = player.duration;
        let volume = player.volume;
        let loaded = player.player.is_some();
        let controls_visible = player.controls_visible;
        let seeking = player.resume_after_seek;
        let fullscreen_label = if self.fullscreen {
            "Exit fullscreen"
        } else {
            "Fullscreen"
        };

        let top_bar = div()
            .flex()
            .items_center()
            .justify_end()
            .gap_2()
            .px_4()
            .py_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .text_color(rgb(theme::text()))
                    .truncate()
                    .child(title),
            )
            .child(action_button(
                ("player-open", 0usize),
                "Open externally",
                false,
                cx.listener(move |this, _event, _window, cx| {
                    let u = url.clone();
                    let conf = this.config.clone();
                    let has_ffmpeg = this.has_ffmpeg;
                    this.busy = true;
                    this.busy_label = "Opening external player...".into();
                    cx.notify();
                    let handle = this.runtime.clone();
                    cx.spawn(async move |this, cx| {
                        let result = run_network(handle, async move {
                            player::play_background(&u, &conf, has_ffmpeg).await
                        })
                        .await;
                        this.update(cx, |this, cx| {
                            this.busy = false;
                            this.status = match result {
                                Ok(()) => Status::Info("Opened in external player.".into()),
                                Err(err) => Status::Error(err),
                            };
                            cx.notify();
                        })
                        .ok();
                    })
                    .detach();
                }),
            ))
            .child(action_button(
                ("player-fullscreen", 0usize),
                fullscreen_label,
                false,
                cx.listener(|this, _event, window, cx| this.toggle_fullscreen(window, cx)),
            ))
            .child(action_button(
                ("player-close", 0usize),
                "Close",
                false,
                cx.listener(|this, _event, window, cx| this.stop_player(window, cx)),
            ));

        let pause_icon = if paused {
            div()
                .font_family("Segoe UI Symbol")
                .text_xl()
                .child("\u{25b6}")
                .into_any_element()
        } else {
            div()
                .flex()
                .items_center()
                .gap(px(3.))
                .child(div().w(px(4.)).h(px(16.)).rounded_sm().bg(rgb(0xffffff)))
                .child(div().w(px(4.)).h(px(16.)).rounded_sm().bg(rgb(0xffffff)))
                .into_any_element()
        };
        let overlay = (loaded && controls_visible).then(|| {
            div()
                .size_full()
                .absolute()
                .top_0()
                .left_0()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .px_4()
                        .py_2()
                        .rounded_full()
                        .bg(rgba(0x00000099))
                        .child(overlay_button(
                            ("player-rewind-overlay", 0usize),
                            "-10s",
                            cx.listener(|this, _event, _window, cx| this.seek_player(-10.0, cx)),
                        ))
                        .child(overlay_button(
                            ("player-pause-overlay", 0usize),
                            pause_icon,
                            cx.listener(|this, _event, _window, cx| this.toggle_player_pause(cx)),
                        ))
                        .child(overlay_button(
                            ("player-forward-overlay", 0usize),
                            "+10s",
                            cx.listener(|this, _event, _window, cx| this.seek_player(10.0, cx)),
                        )),
                )
        });

        let controls = if loaded && controls_visible {
            let progress = if duration > 0.0 {
                (position / duration).clamp(0.0, 1.0) as f32
            } else {
                0.0
            };
            let bounds_slot = player.progress_bounds.clone();
            Some(
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_4()
                    .py_3()
                    .border_t_1()
                    .border_color(rgba(0xffffff22))
                    .bg(rgba(0x000000cc))
                    .child(
                        div()
                            .w(px(96.))
                            .text_xs()
                            .text_color(rgba(0xffffffb0))
                            .child(format!(
                                "{} / {}",
                                format_clock(position),
                                format_clock(duration)
                            )),
                    )
                    .child(
                        div()
                            .id("player-progress")
                            .flex_1()
                            .min_w(px(80.))
                            .h(px(16.))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_progress_down))
                            .on_mouse_move(cx.listener(Self::on_progress_move))
                            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_progress_up))
                            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_progress_up))
                            .child(
                                canvas(
                                    move |bounds, _window, _cx| {
                                        if let Ok(mut slot) = bounds_slot.lock() {
                                            *slot = Some(bounds);
                                        }
                                    },
                                    |_bounds, _, _window, _cx| {},
                                )
                                .absolute()
                                .size_full(),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .h(px(6.))
                                    .rounded_full()
                                    .bg(rgba(0xffffff33))
                                    .child(
                                        div()
                                            .h_full()
                                            .w(relative(progress))
                                            .rounded_full()
                                            .bg(rgb(theme::accent())),
                                    ),
                            ),
                    )
                    .child(action_button(
                        ("player-volume-down", 0usize),
                        "Vol -",
                        false,
                        cx.listener(|this, _event, _window, cx| {
                            let volume = this.player.as_ref().map_or(0.0, |player| player.volume);
                            this.set_player_volume(volume - 0.05, cx);
                        }),
                    ))
                    .child(
                        div()
                            .w(px(42.))
                            .text_xs()
                            .text_color(rgba(0xffffffb0))
                            .child(format!("{:.0}%", volume * 100.0)),
                    )
                    .child(action_button(
                        ("player-volume-up", 0usize),
                        "Vol +",
                        false,
                        cx.listener(|this, _event, _window, cx| {
                            let volume = this.player.as_ref().map_or(0.0, |player| player.volume);
                            this.set_player_volume(volume + 0.05, cx);
                        }),
                    ))
                    .child(action_button(
                        ("player-mute", 0usize),
                        "Mute",
                        false,
                        cx.listener(|this, _event, _window, cx| this.mute_player(cx)),
                    ))
                    .into_any_element(),
            )
        } else {
            None
        };

        let body = if let Some(err) = error {
            div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .flex_1()
                .gap_2()
                .bg(rgb(0x000000))
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(theme::danger()))
                        .child("Could not start embedded player"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(theme::text_muted()))
                        .max_w(px(640.))
                        .child(err),
                )
                .into_any_element()
        } else {
            let video_bounds = player.video_bounds.clone();
            let mut video = div()
                .id("player-video")
                .flex_1()
                .min_h_0()
                .w_full()
                .bg(rgb(0x000000))
                .flex()
                .items_center()
                .justify_center()
                .on_hover(cx.listener(Self::on_player_hover))
                .on_mouse_move(cx.listener(Self::on_player_mouse_move))
                .child(
                    canvas(
                        move |bounds, _window, _cx| {
                            if let Ok(mut slot) = video_bounds.lock() {
                                *slot = Some(bounds);
                            }
                        },
                        |_bounds, _, _window, _cx| {},
                    )
                    .absolute()
                    .size_full(),
                );
            if let Some(image) = frame {
                video = video.child(
                    img(ImageSource::Render(image))
                        .size_full()
                        .object_fit(ObjectFit::Contain),
                );
            } else {
                let message = if let Some(progress) = preparing {
                    format!("Preparing video... {:.0}%", progress * 100.0)
                } else if loaded {
                    "Starting playback...".to_string()
                } else {
                    "Resolving stream...".to_string()
                };
                video = video.child(
                    div()
                        .text_sm()
                        .text_color(rgb(theme::text_muted()))
                        .child(message),
                );
            }
            if let Some(overlay) = overlay {
                video = video.child(overlay);
            }
            if seeking {
                video = video.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .pt_3()
                        .child(
                            div()
                                .px_3()
                                .py_1()
                                .rounded_full()
                                .bg(rgba(0x000000aa))
                                .text_xs()
                                .text_color(rgba(0xffffffdd))
                                .child("Seeking..."),
                        ),
                );
            }
            if let Some(controls) = controls {
                video = video.child(controls);
            }
            video.into_any_element()
        };

        div()
            .id("player-root")
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .track_focus(&self.player_focus)
            .on_key_down(cx.listener(Self::on_player_key))
            .child(top_bar)
            .child(body)
            .into_any_element()
    }

    fn render_status_bar(&self) -> AnyElement {
        if !self.busy && self.download.is_none() && matches!(self.status, Status::Idle) {
            return div().into_any_element();
        }

        let (color, text) = if self.busy {
            (theme::accent(), self.busy_label.as_str())
        } else {
            self.status.parts()
        };

        div()
            .flex()
            .items_center()
            .gap_3()
            .h(px(38.))
            .px_5()
            .border_t_1()
            .border_color(rgb(theme::border()))
            .bg(rgb(theme::sidebar()))
            .child(if self.busy {
                pulse_dot().into_any_element()
            } else {
                div()
                    .size(px(8.))
                    .rounded_full()
                    .bg(rgb(color))
                    .into_any_element()
            })
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(color))
                    .child(text.to_owned()),
            )
            .child(div().flex_1())
            .when_some(self.download.as_ref(), |bar, download| {
                bar.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(theme::text_muted()))
                                .child(format!(
                                    "{}  {:.0}%",
                                    download.title,
                                    download.progress * 100.0
                                )),
                        )
                        .child(
                            div()
                                .w(px(160.))
                                .h(px(6.))
                                .rounded_full()
                                .bg(rgb(theme::border()))
                                .child(
                                    div()
                                        .h_full()
                                        .w(relative(download.progress))
                                        .rounded_full()
                                        .bg(rgb(theme::accent())),
                                ),
                        ),
                )
            })
            .into_any_element()
    }
}

impl Render for RustTubeApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.fullscreen = window.is_fullscreen();
        if self.pending_player_focus && self.player.is_some() {
            self.pending_player_focus = false;
            window.focus(&self.player_focus);
        }
        if self.pending_search_focus && self.player.is_none() {
            self.pending_search_focus = false;
            let focus = self.search_input.read(cx).focus_handle(cx);
            window.focus(&focus);
        }

        let root = div()
            .flex()
            .size_full()
            .bg(rgb(theme::bg()))
            .text_color(rgb(theme::text()))
            .text_size(px(14.))
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| {
                this.activate_tab(Tab::Search, window, cx);
                this.pending_search_focus = true;
                window.focus(&this.search_input.read(cx).focus_handle(cx));
            }))
            .on_action(cx.listener(|this, _: &ShowSearch, window, cx| {
                this.activate_tab(Tab::Search, window, cx);
                this.pending_search_focus = true;
                window.focus(&this.search_input.read(cx).focus_handle(cx));
            }))
            .on_action(cx.listener(|this, _: &Refresh, _window, cx| this.refresh(cx)))
            .on_action(cx.listener(|_this, _: &Quit, _window, cx| cx.quit()))
            .on_action(cx.listener(|this, _: &ShowFeed, window, cx| {
                this.activate_tab(Tab::Feed, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowSubs, window, cx| {
                this.activate_tab(Tab::Subs, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowSettings, window, cx| {
                this.activate_tab(Tab::Settings, window, cx);
            }));

        if self.fullscreen && self.player.is_some() {
            return root.child(self.render_player(window, cx));
        }

        let body = if self.player.is_some() {
            self.render_player(window, cx)
        } else {
            self.render_content(cx)
        };

        root.child(self.render_sidebar(cx)).child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .h_full()
                .child(body)
                .child(self.render_status_bar()),
        )
    }
}

async fn run_network<T: Send + 'static>(
    handle: tokio::runtime::Handle,
    future: impl Future<Output = anyhow::Result<T>> + Send + 'static,
) -> Result<T, String> {
    match handle.spawn(future).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(err)) => Err(friendly_error(&err)),
        Err(err) => Err(format!("The request was interrupted. Try again. ({err})")),
    }
}

fn friendly_error(err: &anyhow::Error) -> String {
    let mut offline = false;
    for cause in err.chain() {
        if let Some(reqwest_err) = cause.downcast_ref::<reqwest::Error>() {
            if reqwest_err.is_connect() || reqwest_err.is_timeout() || reqwest_err.is_request() {
                offline = true;
            }
        }
        let text = cause.to_string().to_lowercase();
        if text.contains("dns")
            || text.contains("connect")
            || text.contains("network")
            || text.contains("timed out")
            || text.contains("timeout")
            || text.contains("offline")
            || text.contains("failed to lookup")
        {
            offline = true;
        }
    }
    if offline {
        "You appear to be offline. Check your internet connection and try again.".to_string()
    } else {
        format!("{err:#}")
    }
}

fn download_directory() -> std::path::PathBuf {
    let base = dirs::download_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    base.join("RustTube")
}

// turn a local path into a VLC MRL
fn file_mrl(path: &std::path::Path) -> String {
    let path = path.to_string_lossy().replace('\\', "/");
    if path.starts_with('/') {
        format!("file://{path}")
    } else {
        format!("file:///{path}")
    }
}

fn video_frame_image(frame: libvlc::VideoFrame) -> Option<RenderImage> {
    let buffer = image::RgbaImage::from_raw(frame.width, frame.height, frame.data)?;
    Some(RenderImage::new(vec![image::Frame::new(buffer)]))
}

async fn load_thumbnail(
    handle: tokio::runtime::Handle,
    video_id: &str,
) -> Option<Arc<RenderImage>> {
    let url = format!("https://i.ytimg.com/vi/{video_id}/mqdefault.jpg");
    load_image_url(handle, url).await
}

async fn load_image_url(handle: tokio::runtime::Handle, url: String) -> Option<Arc<RenderImage>> {
    let _permit = image_semaphore().acquire().await.ok()?;
    // reqwest needs the tokio reactor, so fetch there
    let bytes = handle
        .spawn(async move {
            let response = api::http_client().get(&url).send().await.ok()?;
            if !response.status().is_success() {
                return None;
            }
            response.bytes().await.ok()
        })
        .await
        .ok()??;
    // decoding is CPU heavy, keep it off the async runtime
    let image = handle
        .spawn_blocking(move || decode_thumbnail(&bytes))
        .await
        .ok()??;
    Some(Arc::new(image))
}

// limit parallel image downloads so large feeds don't flood the network
fn image_semaphore() -> &'static tokio::sync::Semaphore {
    static SEMAPHORE: OnceLock<tokio::sync::Semaphore> = OnceLock::new();
    SEMAPHORE.get_or_init(|| tokio::sync::Semaphore::new(12))
}

fn decode_thumbnail(bytes: &[u8]) -> Option<RenderImage> {
    let mut rgba = image::load_from_memory(bytes).ok()?.into_rgba8();
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Some(RenderImage::new(vec![image::Frame::new(rgba)]))
}

fn result_meta(result: &SearchResult) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(3);
    if let Some(duration) = result.duration.as_ref() {
        parts.push(duration.clone());
    }
    if let Some(views) = result.views {
        parts.push(format!("{} views", fmt_count(views)));
    }
    if let Some(subscribers) = result.subscribers {
        parts.push(format!("{} subs", fmt_count(subscribers)));
    }
    parts.join("  ")
}

fn parse_duration(value: &str) -> Option<f64> {
    let mut total = 0.0;
    let mut parts = 0;
    for part in value.split(':') {
        total = total * 60.0 + part.trim().parse::<f64>().ok()?;
        parts += 1;
    }
    if parts >= 2 {
        Some(total)
    } else {
        None
    }
}

fn input_box(input: Entity<TextInput>) -> impl IntoElement {
    div()
        .w(px(200.))
        .h(px(30.))
        .px_2()
        .rounded_md()
        .bg(rgb(theme::surface_alt()))
        .border_1()
        .border_color(rgb(theme::border()))
        .flex()
        .items_center()
        .child(input)
}

fn sidebar_width_stepper(width: f32, cx: &mut Context<RustTubeApp>) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(action_button(
            ("sidebar-width-minus", 0usize),
            "-",
            false,
            cx.listener(|this, _event, _window, cx| this.adjust_sidebar_width(-10.0, cx)),
        ))
        .child(
            div()
                .w(px(56.))
                .flex()
                .justify_center()
                .text_sm()
                .child(format!("{:.0}", width)),
        )
        .child(action_button(
            ("sidebar-width-plus", 0usize),
            "+",
            false,
            cx.listener(|this, _event, _window, cx| this.adjust_sidebar_width(10.0, cx)),
        ))
}

fn format_clock(seconds: f64) -> String {
    let total = seconds.max(0.0).round() as u64;
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let seconds = total % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

fn overlay_button(
    id: impl Into<ElementId>,
    label: impl IntoElement,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .size(px(40.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(rgba(0x000000aa))
        .text_color(rgb(0xffffff))
        .text_lg()
        .cursor_pointer()
        .hover(|button| button.bg(rgba(0x000000dd)))
        .on_click(on_click)
        .child(label)
}

fn action_button(
    id: impl Into<ElementId>,
    label: &'static str,
    accent: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .h(px(28.))
        .px_3()
        .rounded_md()
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .when(accent, |button| {
            button
                .bg(rgb(theme::accent()))
                .text_color(rgb(theme::on_accent()))
                .hover(|button| button.bg(rgb(theme::accent_hover())))
        })
        .when(!accent, |button| {
            button
                .bg(rgb(theme::surface_alt()))
                .text_color(rgb(theme::text_muted()))
                .border_1()
                .border_color(rgb(theme::border()))
                .hover(|button| {
                    button
                        .bg(rgb(theme::surface_hover()))
                        .text_color(rgb(theme::text()))
                        .border_color(rgb(theme::border_strong()))
                })
        })
        .on_click(on_click)
        .child(label)
}

fn section(title: &str) -> impl IntoElement {
    div()
        .flex_shrink_0()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(theme::text_dim()))
        .child(title.to_uppercase())
}

fn card() -> Div {
    div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .w_full()
        .rounded_lg()
        .bg(rgb(theme::surface()))
        .border_1()
        .border_color(rgb(theme::border()))
        .overflow_hidden()
}

fn setting_row(
    label: &'static str,
    description: &'static str,
    control: impl IntoElement,
) -> impl IntoElement {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_4()
        .px_5()
        .py_4()
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(180.))
                .gap_1()
                .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(label))
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(theme::text_muted()))
                        .child(description),
                ),
        )
        .child(div().flex_shrink_0().child(control))
}

fn info_row(label: &'static str, value: &str, color: u32) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_6()
        .px_5()
        .py_4()
        .child(
            div()
                .text_sm()
                .text_color(rgb(theme::text_muted()))
                .child(label),
        )
        .child(
            div()
                .text_sm()
                .text_color(rgb(color))
                .truncate()
                .child(value.to_owned()),
        )
}

fn divider() -> impl IntoElement {
    div().h(px(1.)).w_full().bg(rgb(theme::border()))
}

fn quality_pills(current: u32, cx: &mut Context<RustTubeApp>) -> impl IntoElement {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_1()
        .children(QUALITIES.into_iter().map(move |height| {
            let active = height == current;
            div()
                .id(("quality", height as usize))
                .px_3()
                .py_1()
                .rounded_md()
                .text_xs()
                .cursor_pointer()
                .border_1()
                .when(active, |pill| {
                    pill.bg(rgb(theme::accent_soft()))
                        .border_color(rgb(theme::accent()))
                        .text_color(rgb(theme::accent()))
                })
                .when(!active, |pill| {
                    pill.bg(rgb(theme::surface_alt()))
                        .border_color(rgb(theme::border()))
                        .text_color(rgb(theme::text_muted()))
                })
                .hover(|pill| {
                    pill.border_color(rgb(theme::border_strong()))
                        .text_color(rgb(theme::text()))
                })
                .on_click(cx.listener(move |this, _event, _window, cx| {
                    this.config.quality = Some(height);
                    let _ = this.config.save();
                    this.status = Status::Info(format!("Quality set to {height}p."));
                    cx.notify();
                }))
                .child(format!("{height}p"))
        }))
}

fn toggle_pills(
    id: &'static str,
    current: bool,
    kind: Toggle,
    cx: &mut Context<RustTubeApp>,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_1()
        .children(
            [(true, "On"), (false, "Off")]
                .into_iter()
                .map(move |(value, label)| {
                    let active = value == current;
                    div()
                        .id((id, usize::from(value)))
                        .px_3()
                        .py_1()
                        .rounded_md()
                        .text_xs()
                        .cursor_pointer()
                        .border_1()
                        .when(active, |pill| {
                            pill.bg(rgb(theme::accent_soft()))
                                .border_color(rgb(theme::accent()))
                                .text_color(rgb(theme::accent()))
                        })
                        .when(!active, |pill| {
                            pill.bg(rgb(theme::surface_alt()))
                                .border_color(rgb(theme::border()))
                                .text_color(rgb(theme::text_muted()))
                        })
                        .hover(|pill| {
                            pill.border_color(rgb(theme::border_strong()))
                                .text_color(rgb(theme::text()))
                        })
                        .on_click(cx.listener(move |this, _event, _window, cx| {
                            this.set_toggle(kind, value, cx);
                        }))
                        .child(label)
                }),
        )
}

fn player_pills(current: config::PlayerKind, cx: &mut Context<RustTubeApp>) -> impl IntoElement {
    div().flex().items_center().gap_1().children(
        [config::PlayerKind::Mpv, config::PlayerKind::Vlc]
            .into_iter()
            .map(move |kind| {
                let active = kind == current;
                div()
                    .id(("player", kind as usize))
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .text_xs()
                    .cursor_pointer()
                    .border_1()
                    .when(active, |pill| {
                        pill.bg(rgb(theme::accent_soft()))
                            .border_color(rgb(theme::accent()))
                            .text_color(rgb(theme::accent()))
                    })
                    .when(!active, |pill| {
                        pill.bg(rgb(theme::surface_alt()))
                            .border_color(rgb(theme::border()))
                            .text_color(rgb(theme::text_muted()))
                    })
                    .hover(|pill| {
                        pill.border_color(rgb(theme::border_strong()))
                            .text_color(rgb(theme::text()))
                    })
                    .on_click(cx.listener(move |this, _event, _window, cx| {
                        this.set_external_player(kind, cx);
                    }))
                    .child(kind.label())
            }),
    )
}

fn engine_pills(current: config::FetchEngine, cx: &mut Context<RustTubeApp>) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_1()
        .children(config::FetchEngine::ALL.into_iter().map(move |engine| {
            let active = engine == current;
            div()
                .id(("engine", engine as usize))
                .px_3()
                .py_1()
                .rounded_md()
                .text_xs()
                .cursor_pointer()
                .border_1()
                .when(active, |pill| {
                    pill.bg(rgb(theme::accent_soft()))
                        .border_color(rgb(theme::accent()))
                        .text_color(rgb(theme::accent()))
                })
                .when(!active, |pill| {
                    pill.bg(rgb(theme::surface_alt()))
                        .border_color(rgb(theme::border()))
                        .text_color(rgb(theme::text_muted()))
                })
                .hover(|pill| {
                    pill.border_color(rgb(theme::border_strong()))
                        .text_color(rgb(theme::text()))
                })
                .on_click(cx.listener(move |this, _event, _window, cx| {
                    this.set_fetch_engine(engine, cx);
                }))
                .child(engine.label())
        }))
}

fn desc_stepper(lines: usize, cx: &mut Context<RustTubeApp>) -> impl IntoElement {
    let value = if lines == 0 {
        "Full".to_string()
    } else {
        lines.to_string()
    };
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(action_button(
            ("desc-minus", 0usize),
            "-",
            false,
            cx.listener(|this, _event, _window, cx| this.adjust_desc_lines(-1, cx)),
        ))
        .child(
            div()
                .w(px(56.))
                .flex()
                .justify_center()
                .text_sm()
                .child(value),
        )
        .child(action_button(
            ("desc-plus", 0usize),
            "+",
            false,
            cx.listener(|this, _event, _window, cx| this.adjust_desc_lines(1, cx)),
        ))
}

fn error_state(message: &str, cx: &mut Context<RustTubeApp>) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .size_full()
        .gap_3()
        .p_6()
        .child(
            div()
                .text_lg()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme::text()))
                .child("Could not load results"),
        )
        .child(
            div()
                .max_w(px(520.))
                .text_sm()
                .text_color(rgb(theme::text_muted()))
                .child(message.to_owned()),
        )
        .child(action_button(
            ("retry", 0usize),
            "Try again",
            true,
            cx.listener(|this, _event, _window, cx| this.refresh(cx)),
        ))
}

fn empty_state(title: &str, hint: &str) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .size_full()
        .gap_2()
        .p_6()
        .child(
            div()
                .text_lg()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme::text()))
                .child(title.to_owned()),
        )
        .child(
            div()
                .text_sm()
                .text_color(rgb(theme::text_muted()))
                .child(hint.to_owned()),
        )
}

fn loading_state(label: &str) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .justify_center()
        .size_full()
        .gap_3()
        .child(pulse_dot())
        .child(
            div()
                .text_sm()
                .text_color(rgb(theme::text_muted()))
                .child(label.to_owned()),
        )
}

fn pulse_dot() -> impl IntoElement {
    div()
        .size(px(8.))
        .rounded_full()
        .bg(rgb(theme::accent()))
        .with_animation(
            "loading-pulse",
            Animation::new(Duration::from_millis(850))
                .repeat()
                .with_easing(ease_in_out),
            |dot, delta| dot.opacity(0.25 + 0.75 * delta),
        )
}

/// Launches the desktop app. Blocks until the window is closed.
pub fn run() {
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(err) => {
            eprintln!("Failed to start async runtime: {err}");
            return;
        }
    };
    let handle = runtime.handle().clone();

    Application::new().run(move |cx: &mut App| {
        cx.bind_keys(text_input::key_bindings());
        cx.bind_keys([
            KeyBinding::new("ctrl-f", FocusSearch, None),
            KeyBinding::new("ctrl-r", Refresh, None),
            KeyBinding::new("ctrl-q", Quit, None),
            KeyBinding::new("ctrl-1", ShowSearch, None),
            KeyBinding::new("ctrl-2", ShowFeed, None),
            KeyBinding::new("ctrl-3", ShowSubs, None),
            KeyBinding::new("ctrl-4", ShowSettings, None),
        ]);

        let bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some(SharedString::from("RustTube")),
                ..Default::default()
            }),
            ..Default::default()
        };

        let handle = handle.clone();
        let window = cx.open_window(options, move |_, cx| {
            let handle = handle.clone();
            cx.new(move |cx| RustTubeApp::new(cx, handle))
        });

        match window {
            Ok(window) => {
                let _ = window.update(cx, |view, window, cx| {
                    let focus = view.search_input.read(cx).focus_handle(cx);
                    window.focus(&focus);
                });
                cx.activate(true);
            }
            Err(err) => {
                eprintln!("Failed to open window: {err:#}");
                cx.quit();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{friendly_error, parse_duration};

    #[test]
    fn parses_result_durations() {
        assert_eq!(parse_duration("12:34"), Some(754.0));
        assert_eq!(parse_duration("1:02:03"), Some(3723.0));
        assert_eq!(parse_duration("213"), None);
    }

    #[test]
    fn offline_errors_are_friendly() {
        let err = anyhow::anyhow!("error trying to connect: dns error");
        assert_eq!(
            friendly_error(&err),
            "You appear to be offline. Check your internet connection and try again."
        );
    }

    #[test]
    fn other_errors_are_unchanged() {
        let err = anyhow::anyhow!("yt-dlp is missing");
        assert_eq!(friendly_error(&err), "yt-dlp is missing");
    }
}
