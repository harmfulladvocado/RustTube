mod api;
mod config;
mod extractor;
mod player;
mod install;

use clap::{Parser, Subcommand, ValueEnum};
use anyhow::Result;

// ─── CLI definition ──────────────────────────────────────────────────────────

#[derive(Parser)]
#[command(
    author, version, about = "A fast YouTube CLI. Stream, search, and subscribe from your terminal.",
    long_about = None,
    after_help = "Run `RustTube <COMMAND> --help` for detailed usage of any command."
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(ValueEnum, Clone, Default, Debug)]
pub enum SearchType {
    #[default]
    Videos,
    Playlists,
    Accounts,
    Music,
}

#[derive(Subcommand)]
enum Commands {
    /// Install or update RustTube to your user PATH
    Install,

    /// View or change settings
    ///
    /// Examples:
    ///   RustTube config
    ///   RustTube config quality 1080
    ///   RustTube config info on
    ///   RustTube config info off
    Config {
        #[command(subcommand)]
        setting: Option<ConfigSetting>,
    },

    /// Search for videos, playlists, channels, or music
    ///
    /// Results are numbered. Use the number with `play` or `download`.
    ///
    /// Examples:
    ///   RustTube search "rust tutorial"
    ///   RustTube search "lofi" --search-type music
    ///   RustTube search "fireship" --search-type accounts
    Search {
        query: String,
        #[arg(short, long, value_enum, default_value_t = SearchType::Videos)]
        search_type: SearchType,
    },

    /// Subscribe to a channel by ID, name, or search result number
    ///
    /// Examples:
    ///   RustTube subscribe UCaYhcUwRBNscFNUKTjgPFiA
    ///   RustTube sub "Fireship"
    ///   RustTube sub 0            (uses result #0 from last channel search)
    #[command(alias = "sub")]
    Subscribe {
        channel_id_or_name: String,
    },

    /// Remove a subscription by name, ID, or subscription list number
    ///
    /// Examples:
    ///   RustTube unsubscribe "Fireship"
    ///   RustTube unsub 2          (removes subscription #2 from `subs` list)
    ///   RustTube unsub UCVjgV3T7WbKRHGEBWYAQbYQ
    #[command(alias = "unsub")]
    Unsubscribe {
        name_or_id: String,
    },

    /// List all your current subscriptions
    #[command(alias = "subscriptions")]
    Subs,

    /// Fetch latest videos from subscriptions or a specific channel
    ///
    /// Examples:
    ///   RustTube feed
    ///   RustTube feed "Fireship"
    ///   RustTube feed UCVjgV3T7WbKRHGEBWYAQbYQ
    Feed {
        channel: Option<String>,
    },

    /// Download a video (URL, ID, or search result number)
    ///
    /// Examples:
    ///   RustTube download dQw4w9WgXcQ
    ///   RustTube download 3           (downloads result #3 from last search)
    Download {
        url_or_index: String,
    },

    /// Stream a video in MPV or VLC (URL, ID, or search result number)
    ///
    /// Examples:
    ///   RustTube play dQw4w9WgXcQ
    ///   RustTube play 3            (plays result #3 from the last search)
    Play {
        url_or_index: String,
    },
}

#[derive(Subcommand)]
enum ConfigSetting {
    /// Set the maximum video quality (height in pixels, e.g. 1080)
    Quality { height: u32 },
    /// Toggle video info display before playing (on/off)
    Info { value: OnOff },
    /// Number of description lines to show (0 = full)
    DescLines { n: usize },
}

#[derive(ValueEnum, Clone, Debug)]
enum OnOff { On, Off }

// ─── Last-search cache ───────────────────────────────────────────────────────

/// Stores the IDs from the last search/feed so commands can use result numbers.
/// Each line is one ID. For channels the ID is the UC... channel ID.
/// For videos the ID is the video ID (11 chars).
struct SearchCache {
    ids: Vec<String>,
}

impl SearchCache {
    fn path() -> std::path::PathBuf {
        std::env::temp_dir().join("RustTube").join("last_search.txt")
    }

    fn load() -> Option<Self> {
        let text = std::fs::read_to_string(Self::path()).ok()?;
        let ids: Vec<String> = text.lines().filter(|l| !l.is_empty()).map(str::to_owned).collect();
        if ids.is_empty() { None } else { Some(Self { ids }) }
    }

    fn save(ids: &[String]) {
        if let Some(dir) = Self::path().parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(Self::path(), ids.join("\n"));
    }

    fn get(&self, idx: usize) -> Option<&str> {
        self.ids.get(idx).map(String::as_str)
    }
}

/// Resolves a user argument to a YouTube URL, or returns an error message.
/// Handles: plain numbers (cache lookup), full URLs, bare video IDs.
fn resolve_to_video_url(arg: &str) -> Result<String, String> {
    if let Ok(idx) = arg.parse::<usize>() {
        match SearchCache::load() {
            Some(cache) => match cache.get(idx) {
                Some(id) => Ok(format!("https://www.youtube.com/watch?v={}", id)),
                None => Err(format!("No result #{} in the last search/feed.", idx)),
            },
            None => Err("No search results cached. Run `RustTube search` or `feed` first.".into()),
        }
    } else if arg.starts_with("http") {
        Ok(arg.to_owned())
    } else {
        Ok(format!("https://www.youtube.com/watch?v={}", arg))
    }
}

// ─── Table rendering ─────────────────────────────────────────────────────────

fn truncate(s: &str, max: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max {
        s.to_owned()
    } else {
        let mut t: String = chars[..max.saturating_sub(1)].iter().collect();
        t.push('…');
        t
    }
}

pub fn fmt_count(n: u64) -> String {
    if n >= 1_000_000_000 {
        format!("{:.1}B", n as f64 / 1_000_000_000.0)
    } else if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.0}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

/// A generic column descriptor for the table renderer.
struct Col {
    header: &'static str,
    width:  usize,
    right:  bool, // right-align (numbers)
}

/// Generic table: each row is a Vec<String> matching cols order.
fn print_generic_table(cols: &[Col], rows: &[Vec<String>]) {
    let sep = |l: &str, m: &str, r: &str, f: &str| {
        let inner: Vec<String> = cols.iter().map(|c| f.repeat(c.width + 2)).collect();
        format!("{}{}{}", l, inner.join(m), r)
    };

    let render_row = |cells: &[String]| {
        let mut s = String::from("│");
        for (col, cell) in cols.iter().zip(cells.iter()) {
            let text = truncate(cell, col.width);
            if col.right {
                s += &format!(" {:>w$} │", text, w = col.width);
            } else {
                s += &format!(" {:<w$} │", text, w = col.width);
            }
        }
        s
    };

    let header_cells: Vec<String> = cols.iter().map(|c| c.header.to_owned()).collect();

    println!("{}", sep("╭", "┬", "╮", "─"));
    println!("{}", render_row(&header_cells));
    println!("{}", sep("├", "┼", "┤", "─"));
    for row in rows {
        println!("{}", render_row(row));
    }
    println!("{}", sep("╰", "┴", "╯", "─"));
}

fn term_width() -> usize {
    if let Ok(val) = std::env::var("COLUMNS") {
        if let Ok(n) = val.trim().parse::<usize>() {
            if n > 20 { return n; }
        }
    }
    #[cfg(windows)]
    return 120;

    #[cfg(not(windows))]
    {
        #[cfg(unix)]
        {
            #[repr(C)]
            struct Winsize { rows: u16, cols: u16, _x: u16, _y: u16 }
            extern "C" { fn ioctl(fd: i32, req: u64, ...) -> i32; }
            #[cfg(target_os = "macos")]
            const TIOCGWINSZ: u64 = 0x40087468;
            #[cfg(not(target_os = "macos"))]
            const TIOCGWINSZ: u64 = 0x5413;
            let mut ws = Winsize { rows: 0, cols: 0, _x: 0, _y: 0 };
            if unsafe { ioctl(1, TIOCGWINSZ, &mut ws as *mut Winsize) } == 0 && ws.cols > 20 {
                return ws.cols as usize;
            }
        }
        100
    }
}

// ─── Specialised table printers ──────────────────────────────────────────────

/// Video/music/playlist search results table.
/// Columns: #  title  channel  id  time  views
fn print_video_table(
    results: &[api::SearchResult],
    ids: &[String],
    show_views: bool,
    show_duration: bool,
) {
    let tw = term_width();
    let idx_w  = ids.len().to_string().len().max(1);
    let id_w   = ids.iter().map(|s| s.len()).max().unwrap_or(11).max(2);
    let dur_w  = if show_duration { 7usize } else { 0 };
    let view_w = if show_views   { 6usize } else { 0 };
    let chan_w = results.iter()
        .map(|r| r.author.as_deref().unwrap_or("").len())
        .max().unwrap_or(7).max(7).min(26);

    // Overhead: each col uses "│ " + " " = 3 chars, plus final "│"
    let col_count = 4 + if show_duration { 1 } else { 0 } + if show_views { 1 } else { 0 };
    let overhead = col_count * 3 + 1;
    let fixed = idx_w + chan_w + id_w + dur_w + view_w;
    let title_w = tw.saturating_sub(overhead + fixed).max(10);

    let mut cols = vec![
        Col { header: "#",       width: idx_w,   right: false },
        Col { header: "title",   width: title_w, right: false },
        Col { header: "channel", width: chan_w,   right: false },
        Col { header: "id",      width: id_w,     right: false },
    ];
    if show_duration { cols.push(Col { header: "time",  width: dur_w,  right: true }); }
    if show_views    { cols.push(Col { header: "views", width: view_w, right: true }); }

    let rows: Vec<Vec<String>> = results.iter().enumerate().map(|(i, r)| {
        let mut row = vec![
            i.to_string(),
            r.title.clone(),
            r.author.clone().unwrap_or_default(),
            ids[i].clone(),
        ];
        if show_duration { row.push(r.duration.clone().unwrap_or_default()); }
        if show_views    { row.push(r.views.map(fmt_count).unwrap_or_default()); }
        row
    }).collect();

    print_generic_table(&cols, &rows);
}

/// Channel search results table.
/// Columns: #  channel  id  subs
fn print_channel_table(results: &[api::SearchResult], ids: &[String]) {
    let tw = term_width();
    let idx_w  = ids.len().to_string().len().max(1);
    let id_w   = ids.iter().map(|s| s.len()).max().unwrap_or(24).max(2);
    let subs_w = 6usize;

    let overhead = 4 * 3 + 1; // 4 cols
    let fixed = idx_w + id_w + subs_w;
    let chan_w = tw.saturating_sub(overhead + fixed).max(10).min(40);

    let cols = vec![
        Col { header: "#",       width: idx_w,  right: false },
        Col { header: "channel", width: chan_w,  right: false },
        Col { header: "id",      width: id_w,    right: false },
        Col { header: "subs",    width: subs_w,  right: true  },
    ];

    let rows: Vec<Vec<String>> = results.iter().enumerate().map(|(i, r)| {
        vec![
            i.to_string(),
            r.title.clone(), // for channels title == channel name
            ids[i].clone(),
            r.subscribers.map(fmt_count).unwrap_or_default(),
        ]
    }).collect();

    print_generic_table(&cols, &rows);
}

/// Feed table.
/// Columns: #  date  title  channel  id
fn print_feed_table(feed: &[api::ChannelVideo], multi_channel: bool) {
    let tw = term_width();
    let idx_w  = feed.len().to_string().len().max(1);
    let date_w = 10usize; // YYYY-MM-DD
    let id_w   = 11usize;
    let chan_w  = if multi_channel {
        feed.iter().map(|v| v.author.len()).max().unwrap_or(7).max(7).min(24)
    } else { 0 };

    let col_count = 4 + if multi_channel { 1 } else { 0 };
    let overhead  = col_count * 3 + 1;
    let fixed     = idx_w + date_w + id_w + chan_w;
    let title_w   = tw.saturating_sub(overhead + fixed).max(10);

    let mut cols = vec![
        Col { header: "#",     width: idx_w,   right: false },
        Col { header: "date",  width: date_w,  right: false },
        Col { header: "title", width: title_w, right: false },
    ];
    if multi_channel {
        cols.push(Col { header: "channel", width: chan_w, right: false });
    }
    cols.push(Col { header: "id", width: id_w, right: false });

    let rows: Vec<Vec<String>> = feed.iter().enumerate().map(|(i, v)| {
        let mut row = vec![
            i.to_string(),
            v.published_date().to_owned(),
            v.title.clone(),
        ];
        if multi_channel { row.push(v.author.clone()); }
        row.push(v.video_id.clone());
        row
    }).collect();

    print_generic_table(&cols, &rows);
}

/// Subscriptions table.
/// Columns: #  channel  id
fn print_subs_table(subs: &[(String, String)]) {
    let tw = term_width();
    let idx_w = subs.len().to_string().len().max(1);
    let id_w  = subs.iter().map(|(_, id)| id.len()).max().unwrap_or(24);

    let overhead = 3 * 3 + 1;
    let chan_w = tw.saturating_sub(overhead + idx_w + id_w).max(10);

    let cols = vec![
        Col { header: "#",       width: idx_w,  right: false },
        Col { header: "channel", width: chan_w,  right: false },
        Col { header: "id",      width: id_w,    right: false },
    ];

    let rows: Vec<Vec<String>> = subs.iter().enumerate().map(|(i, (name, id))| {
        vec![i.to_string(), name.clone(), id.clone()]
    }).collect();

    print_generic_table(&cols, &rows);
}

// ─── main ────────────────────────────────────────────────────────────────────

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();

    if let Commands::Install = &cli.command {
        install::install()?;
        return Ok(());
    }

    let mut conf = config::Config::load()?;
    let has_ffmpeg = config::ffmpeg_available();

    match &cli.command {
        Commands::Install => unreachable!(),

        // ── config ───────────────────────────────────────────────────────────
        Commands::Config { setting } => match setting {
            None => {
                println!("quality:    {}p", conf.quality());
                println!("ffmpeg:     {}", if has_ffmpeg { "available" } else { "not found (install for 1080p+)" });
                println!("show_info:  {}", if conf.show_info { "on" } else { "off" });
                println!("desc_lines: {}", conf.desc_lines);
                println!("config:     {}", config::Config::path()?.display());
            }
            Some(ConfigSetting::Quality { height }) => {
                if *height > 720 && !has_ffmpeg {
                    eprintln!(
                        "Warning: {}p requires ffmpeg, which was not found. \
                         Quality saved but playback will fall back to 720p until ffmpeg is installed.",
                        height
                    );
                }
                conf.quality = Some(*height);
                conf.save()?;
                println!("Quality set to {}p.", height);
            }
            Some(ConfigSetting::Info { value }) => {
                conf.show_info = matches!(value, OnOff::On);
                conf.save()?;
                println!("Video info: {}.", if conf.show_info { "on" } else { "off" });
            }
            Some(ConfigSetting::DescLines { n }) => {
                conf.desc_lines = *n;
                conf.save()?;
                println!("Description lines set to {}.", n);
            }
        },

        // ── search ───────────────────────────────────────────────────────────
        Commands::Search { query, search_type } => {
            let results = api::search(query, search_type).await?;
            if results.is_empty() {
                println!("No results found.");
                return Ok(());
            }

            let ids: Vec<String> = results.iter()
                .map(|r| r.video_id.clone().or_else(|| r.playlist_id.clone()).or_else(|| r.author_id.clone()).unwrap_or_default())
                .collect();
            SearchCache::save(&ids);

            match search_type {
                SearchType::Accounts => {
                    print_channel_table(&results, &ids);
                    println!("  Tip: `RustTube sub <#>` to subscribe by number.");
                }
                _ => {
                    let show_views    = results.iter().any(|r| r.views.is_some());
                    let show_duration = results.iter().any(|r| r.duration.is_some());
                    print_video_table(&results, &ids, show_views, show_duration);
                    println!("  Tip: `RustTube play <#>` or `download <#>` to use a result by number.");
                }
            }
        }

        // ── subscribe ────────────────────────────────────────────────────────
        Commands::Subscribe { channel_id_or_name } => {
            // If it's a number, use the last search cache (must be a channel search)
            let id: String = if let Ok(idx) = channel_id_or_name.parse::<usize>() {
                match SearchCache::load() {
                    Some(cache) => match cache.get(idx) {
                        Some(id) if id.starts_with("UC") => id.to_owned(),
                        Some(id) => {
                            eprintln!(
                                "Result #{} is a video ({}), not a channel. \
                                 Run `RustTube search --search-type accounts <name>` first.",
                                idx, id
                            );
                            return Ok(());
                        }
                        None => {
                            eprintln!("No result #{} in the last search.", idx);
                            return Ok(());
                        }
                    },
                    None => {
                        eprintln!("No search results cached. Run `RustTube search --search-type accounts <name>` first.");
                        return Ok(());
                    }
                }
            } else if channel_id_or_name.starts_with("UC") && channel_id_or_name.len() > 20 {
                channel_id_or_name.clone()
            } else {
                print!("Searching for channel \"{}\"... ", channel_id_or_name);
                use std::io::Write;
                let _ = std::io::stdout().flush();
                match api::resolve_channel_id(channel_id_or_name).await {
                    Some(id) => { println!("found {}", id); id }
                    None => {
                        println!();
                        eprintln!("Could not find a channel matching \"{}\". Try the channel ID directly.", channel_id_or_name);
                        return Ok(());
                    }
                }
            };

            if conf.subscriptions.contains(&id) {
                println!("Already subscribed to {}.", id);
                return Ok(());
            }

            let name = api::channel_name(&id).await.unwrap_or_else(|| id.clone());
            conf.add_subscription(id.clone())?;
            println!("Subscribed to {} ({}).", name, id);
        }

        // ── unsubscribe ──────────────────────────────────────────────────────
        Commands::Unsubscribe { name_or_id } => {
            if conf.subscriptions.is_empty() {
                println!("You have no subscriptions.");
                return Ok(());
            }

            // By index number (from `subs` list)
            if let Ok(idx) = name_or_id.parse::<usize>() {
                if let Some(id) = conf.subscriptions.get(idx).cloned() {
                    let name = api::channel_name(&id).await.unwrap_or_else(|| id.clone());
                    conf.remove_subscription(&id)?;
                    println!("Unsubscribed from {} ({}).", name, id);
                } else {
                    eprintln!("No subscription #{}. Run `RustTube subs` to see the list.", idx);
                }
                return Ok(());
            }

            // By exact ID
            if conf.subscriptions.contains(name_or_id) {
                conf.remove_subscription(name_or_id)?;
                println!("Unsubscribed from {}.", name_or_id);
                return Ok(());
            }

            // By name: resolve all concurrently, then match
            println!("Looking up channel names...");
            let needle = name_or_id.to_lowercase();
            let pairs: Vec<(String, String)> = futures::future::join_all(
                conf.subscriptions.iter().map(|id| {
                    let id = id.clone();
                    async move {
                        let name = api::channel_name(&id).await.unwrap_or_default();
                        (name, id)
                    }
                })
            ).await;

            let matches: Vec<&(String, String)> = pairs.iter()
                .filter(|(name, _)| name.to_lowercase().contains(&needle))
                .collect();

            match matches.len() {
                0 => {
                    println!("No subscribed channel matches \"{}\". Run `RustTube subs` to see your subscriptions.", name_or_id);
                }
                1 => {
                    let (name, id) = matches[0];
                    conf.remove_subscription(id)?;
                    println!("Unsubscribed from {} ({}).", name, id);
                }
                _ => {
                    println!("Multiple channels match \"{}\". Be more specific:", name_or_id);
                    for (name, id) in &matches {
                        println!("  {} ({})", name, id);
                    }
                }
            }
        }

        // ── subs ─────────────────────────────────────────────────────────────
        Commands::Subs => {
            if conf.subscriptions.is_empty() {
                println!("No subscriptions yet. Use: RustTube subscribe <name or ID>");
            } else {
                println!("Resolving channel names...");
                let resolved: Vec<(String, String)> = futures::future::join_all(
                    conf.subscriptions.iter().map(|id| {
                        let id = id.clone();
                        async move {
                            let name = api::channel_name(&id).await.unwrap_or_else(|| "Unknown".into());
                            (name, id)
                        }
                    })
                ).await;
                print_subs_table(&resolved);
                println!("  Tip: `RustTube unsub <#>` to remove a subscription by number.");
            }
        }

        // ── feed ─────────────────────────────────────────────────────────────
        Commands::Feed { channel } => {
            let (channel_ids, multi_channel) = match channel {
                Some(name_or_id) => {
                    let id = resolve_to_channel_id(name_or_id, &conf).await?;
                    (vec![id], false)
                }
                None => {
                    if conf.subscriptions.is_empty() {
                        println!("No subscriptions yet. Use: RustTube subscribe <name or ID>");
                        return Ok(());
                    }
                    let multi = conf.subscriptions.len() > 1;
                    (conf.subscriptions.clone(), multi)
                }
            };

            let feed = api::feed(&channel_ids).await?;
            if feed.is_empty() {
                println!("No videos found.");
            } else {
                let ids: Vec<String> = feed.iter().map(|v| v.video_id.clone()).collect();
                SearchCache::save(&ids);
                print_feed_table(&feed, multi_channel);
                println!("  Tip: `RustTube play <#>` or `download <#>` to use a result by number.");
            }
        }

        // ── download ─────────────────────────────────────────────────────────
        Commands::Download { url_or_index } => {
            let url = match resolve_to_video_url(url_or_index) {
                Ok(u) => u,
                Err(e) => { eprintln!("{}", e); return Ok(()); }
            };
            extractor::download(&url, conf.quality(), has_ffmpeg).await?;
        }

        // ── play ─────────────────────────────────────────────────────────────
        Commands::Play { url_or_index } => {
            let url = match resolve_to_video_url(url_or_index) {
                Ok(u) => u,
                Err(e) => { eprintln!("{}", e); return Ok(()); }
            };
            player::play(&url, &conf, has_ffmpeg, conf.show_info).await?;
        }
    }

    Ok(())
}

// ─── Helpers ─────────────────────────────────────────────────────────────────

/// Resolves a channel argument to a channel ID.
/// Accepts: UC... ID, numbered result from last channel search, or a name to search.
async fn resolve_to_channel_id(name_or_id: &str, conf: &config::Config) -> Result<String> {
    // UC... ID
    if name_or_id.starts_with("UC") && name_or_id.len() > 20 {
        return Ok(name_or_id.to_owned());
    }
    // Number: try the last search cache
    if let Ok(idx) = name_or_id.parse::<usize>() {
        if let Some(cache) = SearchCache::load() {
            if let Some(id) = cache.get(idx) {
                return Ok(id.to_owned());
            }
        }
    }
    // Name: check subscriptions first (fast, no network needed for IDs)
    // We can't match subscription names without a network call, so go straight to search.
    let needle = name_or_id.to_lowercase();
    // Fast path: maybe it's a subscription ID substring
    if let Some(id) = conf.subscriptions.iter().find(|id| id.to_lowercase().contains(&needle)) {
        return Ok(id.clone());
    }
    // Search YouTube
    print!("Searching for channel \"{}\"... ", name_or_id);
    use std::io::Write;
    let _ = std::io::stdout().flush();
    match api::resolve_channel_id(name_or_id).await {
        Some(id) => { println!("found {}", id); Ok(id) }
        None => {
            println!();
            anyhow::bail!("Could not find a channel matching \"{}\".", name_or_id)
        }
    }
}