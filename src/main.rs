mod api;
mod config;
mod extractor;
mod player;
mod install;

use clap::{Parser, Subcommand, ValueEnum};
use anyhow::Result;

#[derive(Parser)]
#[command(
    author, version, about, long_about = None,
    after_help = "For detailed usage of any command, run `RustTube <COMMAND> --help` (e.g. `RustTube subscribe --help`)."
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
    ///
    /// Copies the current executable into a versioned directory under your
    /// local data folder and, on Windows, appends that directory to the User
    /// PATH via PowerShell so you can run `RustTube` from any terminal.
    /// On other platforms the target directory is printed and must be added
    /// to PATH manually. Running this again acts as a self-update.
    Install,

    /// Search for videos, playlists, or channels
    ///
    /// Queries YouTube and prints up to 15 results. Each result shows the
    /// title, author/channel name, and the relevant ID in parentheses.
    ///
    /// Use the --search-type flag to choose what to search for:
    ///   videos    — YouTube videos (default)
    ///   playlists — YouTube playlists
    ///   accounts  — YouTube channels
    ///   music     — videos with " music" appended to the query
    ///
    /// Example:
    ///   RustTube search "lofi hip hop" --search-type music
    Search {
        /// The search query
        query: String,
        /// What to search for: videos, playlists, accounts, or music
        #[arg(short, long, value_enum, default_value_t = SearchType::Videos)]
        search_type: SearchType,
    },

    /// Add a channel subscription
    ///
    /// Saves the given channel ID to your local subscriptions list so it
    /// appears in `RustTube feed`. The ID is the UCxxxxxxx string found in
    /// a channel URL, e.g. UCaYhcUwRBNscFNUKTjgPFiA.
    ///
    /// Example:
    ///   RustTube subscribe UCaYhcUwRBNscFNUKTjgPFiA
    Subscribe {
        /// The channel ID to subscribe to (e.g. UCaYhcUwRBNscFNUKTjgPFiA)
        channel_id: String,
    },

    /// Remove a channel subscription
    ///
    /// Deletes the given channel ID from your local subscriptions list.
    /// Has no effect if the channel is not currently subscribed.
    ///
    /// Example:
    ///   RustTube unsubscribe UCaYhcUwRBNscFNUKTjgPFiA
    Unsubscribe {
        /// The channel ID to unsubscribe from
        channel_id: String,
    },

    /// List all your current subscriptions
    ///
    /// Prints every channel ID you have subscribed to, one per line.
    /// If you have no subscriptions yet, a hint is shown on how to add one.
    Subs,

    /// Fetch latest videos from your subscriptions
    ///
    /// Reads the public RSS feed for each subscribed channel and prints the
    /// most recent videos in the format:
    ///   <title> - <channel> (<video_id>) [<published_date>]
    ///
    /// No API key is required. Dates are in YYYY-MM-DD format.
    /// Add channels first with `RustTube subscribe <channel_id>`.
    Feed,

    /// Download a video to the current directory
    ///
    /// Uses yt-dlp to download the best available MP4 stream and saves it
    /// in the current working directory as "<title>.mp4". yt-dlp must be
    /// installed and available on your PATH.
    ///
    /// If you have a cookies.txt file at:
    ///   Linux/macOS: ~/.config/RustTube/cookies.txt
    ///   Windows:     %APPDATA%\RustTube\cookies.txt
    /// it will be passed to yt-dlp automatically (useful for age-gated or
    /// member-only content).
    ///
    /// Example:
    ///   RustTube download https://www.youtube.com/watch?v=dQw4w9WgXcQ
    ///   RustTube download dQw4w9WgXcQ
    Download {
        /// The YouTube video URL or video ID
        url: String,
    },

    /// Play a video directly in VLC, MPV, or MPlayer
    ///
    /// Downloads the video in the background to a temporary file, waits
    /// until at least 500 KB has buffered (up to 20 seconds), then opens
    /// the file in the first media player found on your PATH in this order:
    ///   Linux/macOS: vlc, mpv, mplayer
    ///   Windows:     vlc, Program Files VLC, mpv
    ///
    /// The temporary file is deleted automatically when the player closes.
    /// yt-dlp must be installed and on your PATH.
    ///
    /// You can pass either a full URL or just a video ID:
    ///   RustTube play https://www.youtube.com/watch?v=dQw4w9WgXcQ
    ///   RustTube play dQw4w9WgXcQ
    Play {
        /// The YouTube video URL or video ID
        url: String,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();

    if let Commands::Install = &cli.command {
        install::install()?;
        return Ok(());
    }

    let mut conf = config::Config::load()?;

    match &cli.command {
        Commands::Install => {} // Handled above
        Commands::Search { query, search_type } => {
            let results = api::search(query, search_type).await?;
            for res in results {
                let author = res.author.unwrap_or_else(|| "Unknown".to_string());
                let id = res.video_id
                    .unwrap_or_else(|| res.playlist_id
                        .unwrap_or_else(|| res.author_id
                            .unwrap_or_default()));
                println!("{} - {} ({})", res.title, author, id);
            }
        }
        Commands::Subscribe { channel_id } => {
            conf.add_subscription(channel_id.clone())?;
            println!("Subscribed to {}", channel_id);
        }
        Commands::Unsubscribe { channel_id } => {
            conf.remove_subscription(channel_id)?;
            println!("Unsubscribed from {}", channel_id);
        }
        Commands::Subs => {
            if conf.subscriptions.is_empty() {
                println!("You don't have any subscriptions yet. You can add one by running: RustTube subscribe <channel_id>");
            } else {
                // Fetch all channel names concurrently
                let futures: Vec<_> = conf.subscriptions.iter()
                    .map(|id| {
                        let id = id.clone();
                        async move {
                            let name = api::channel_name(&id).await
                                .unwrap_or_else(|| "Unknown".to_string());
                            (name, id)
                        }
                    })
                    .collect();
                let resolved = futures::future::join_all(futures).await;
                for (name, id) in resolved {
                    println!("{} ({})", name, id);
                }
            }
        }
        Commands::Feed => {
            if conf.subscriptions.is_empty() {
                println!("You don't have any subscriptions yet. You can add one by running: RustTube subscribe <channel_id>");
                return Ok(());
            }
            let feed = api::feed(&conf.subscriptions).await?;
            if feed.is_empty() {
                println!("No videos found in your feed.");
            } else {
                for item in feed {
                    println!("{} - {} ({}) [{}]", item.title, item.author, item.video_id, item.published_text);
                }
            }
        }
        Commands::Download { url } => {
            extractor::download(url).await?;
        }
        Commands::Play { url } => {
            let mut full_url = url.clone();
            if !full_url.starts_with("http") {
                full_url = format!("https://www.youtube.com/watch?v={}", url);
            }
            player::play(&full_url).await?;
        }
    }

    Ok(())
}