use std::{collections::HashMap, fs, io::Write, path::Path};

use clap::Args;
use cliclack::{ProgressBar, multi_progress, outro, progress_bar, select};
use gosh_dl::{DownloadEngine, DownloadOptions, EngineConfig};
use reqwest::Url;

use crate::{
    cli::fail::{OrFail, fail}, downloader::{Downloader, download_result, proxy::proxy_detection, start_download}, hls::{
        detect::detect_m3u8_kind,
        localize::render_localized_playlist,
        master::parse_master_playlist,
        media::parse_media_playlist,
        types::{
            M3u8Kind, MasterPlaylist, MediaPlaylist, MediaRendition, MediaType, VariantStream,
        },
    }, utils::{
        http::{parse_cookies, parse_header},
        url::filename_from_url,
    },
};

const DATABASE_PATH: &str = "media/media.db";

#[derive(Debug, Args, Clone)]
pub struct DownloadArgs {
    /// Url of m3u8.
    #[arg()]
    url: String,

    /// Continue download playlist (skip segments/files already on disk).
    #[arg(long, short, action)]
    continue_download: bool,

    /// Output directory.
    #[arg(long, short, value_name = "PATH", default_value = "")]
    output_directory: String,

    /// Custom http headers.
    #[arg(long)]
    header: Vec<String>,

    /// Cookies (In header string format).
    #[arg(long, default_value = "")]
    cookies: String,

    /// Number of concurrent download of segments.
    #[arg(long, default_value_t = 1)]
    max_concurrent_download: i32,

    /// Set timeout in seconds.
    #[arg(long, short, default_value_t = 30)]
    timeout: u64,

    /// Proxy url. [http|socks5://][USER:PASSWORD@]HOST[:PORT]
    #[arg(long, short, value_name = "URL", default_value = "")]
    proxy: String,
}

async fn build_downloader(args: &DownloadArgs) -> Downloader {
    let mut engine_config = EngineConfig::default().database_path(DATABASE_PATH);
    let mut download_options = DownloadOptions::default();

    engine_config.http.connect_timeout = args.timeout;
    engine_config.max_connections_per_download = 16;

    if let Some(proxy) = proxy_detection() {
        engine_config.http.proxy_url = Some(proxy);
    } else if !args.proxy.is_empty() {
        engine_config.http.proxy_url = Some(args.proxy.clone());
    }

    if !args.cookies.is_empty() {
        download_options.cookies = Some(parse_cookies(&args.cookies));
    }

    if !args.header.is_empty() {
        let headers: Vec<(String, String)> = args
            .header
            .iter()
            .map(|header| parse_header(header.as_str()).or_fail("Invalid --header value"))
            .collect();

        download_options.headers = headers;
    }

    let engine = DownloadEngine::new(engine_config)
        .await
        .or_fail("Error in building download engine.");

    Downloader {
        engine,
        download_options,
    }
}

pub async fn handle_download_action(args: &DownloadArgs) {
    let url = Url::parse(&args.url).or_fail("Invalid url");

    let output_directory = Path::new(&args.output_directory).join("media");
    if !output_directory.exists() {
        fs::create_dir_all(&output_directory).or_fail("Could not create output directory")
    }

    let downloader = build_downloader(&args).await;

    let root_playlist = fetch_playlist_text(&downloader, url.as_ref()).await;
    let kind = detect_m3u8_kind(&root_playlist).or_fail("Error in m3u8 detection");

    match kind {
        M3u8Kind::MasterPlaylist => {
            let master = parse_master_playlist(&root_playlist, Some(&args.url));
            handle_master_playlist(&downloader, &master, &output_directory, args).await;
        }
        M3u8Kind::MediaPlaylist => {
            download_media_playlist(
                &downloader,
                &args.url,
                &output_directory,
                "video",
                args.continue_download,
            )
            .await;
        }
        M3u8Kind::Unknown => fail("This m3u8 is unknown."),
    }

    outro("Done!").ok();
}

async fn fetch_playlist_text(downloader: &Downloader, url: &str) -> String {
    let (engine, mut download_options) = (&*downloader.engine, downloader.download_options.clone());
    download_options.save_dir = Some(std::env::temp_dir());

    let (id, events) = start_download(&engine, url, download_options)
        .await
        .or_fail("Error in get playlist.");

    let status = download_result(&engine, id, events, |_| {})
        .await
        .or_fail("Error in fetch playlist.");
    let downloaded_path = Path::join(&status.metadata.save_dir, status.metadata.filename.unwrap());

    fs::read_to_string(downloaded_path).or_fail("Error reading downloaded playlist")
}

async fn handle_master_playlist(
    downloader: &Downloader,
    master: &MasterPlaylist,
    output_directory: &Path,
    args: &DownloadArgs,
) {
    let variants = master.variants_by_quality_desc();

    if variants.is_empty() {
        fail("This master playlist has no playable variants.");
    }

    let items: Vec<(&String, String, String)> = variants
        .iter()
        .map(|v| (&v.url, describe_variant(v), String::new()))
        .collect();

    let chosen_url = select("Select quality")
        .filter_mode()
        .items(&items)
        .interact()
        .or_fail("Error in select variant");

    let chosen_variant: &VariantStream = variants
        .iter()
        .copied()
        .find(|v| v.url == *chosen_url)
        .or_fail("Selected variant disappeared unexpectedly");

    // Download the video media playlist.
    download_media_playlist(
        &downloader,
        &chosen_variant.url,
        output_directory,
        "video",
        args.continue_download,
    )
    .await;

    // If this variant references an audio group, resolve and download it too.
    let Some(audio_group_id) = &chosen_variant.audio_group else {
        return;
    };

    let audio_renditions: Vec<&MediaRendition> = master
        .renditions
        .iter()
        .filter(|r| r.media_type == MediaType::Audio && r.group_id == *audio_group_id)
        .collect();

    let chosen_audio = match audio_renditions.len() {
        0 => return,
        1 => audio_renditions[0],
        _ => {
            let audio_items: Vec<(&String, String, String)> = audio_renditions
                .iter()
                .filter_map(|r| {
                    r.url
                        .as_ref()
                        .map(|u| (u, describe_rendition(r), String::new()))
                })
                .collect();

            if audio_items.is_empty() {
                return;
            }

            let chosen_audio_url = select("Select audio track")
                .filter_mode()
                .items(&audio_items)
                .interact()
                .or_fail("Error in select audio track");

            audio_renditions
                .into_iter()
                .find(|r| r.url.as_deref() == Some(chosen_audio_url.as_str()))
                .or_fail("Selected audio track disappeared unexpectedly")
        }
    };

    let Some(audio_url) = &chosen_audio.url else {
        return;
    };

    let audio_output_directory = output_directory.join("audio");
    if !audio_output_directory.exists() {
        fs::create_dir_all(&audio_output_directory)
            .or_fail("Could not create audio output directory")
    }

    download_media_playlist(
        downloader,
        audio_url,
        &audio_output_directory,
        "audio",
        args.continue_download,
    )
    .await;
}

fn describe_variant(v: &VariantStream) -> String {
    let mut parts = Vec::new();

    if let Some(res) = v.resolution {
        parts.push(format!("{res}"));
    }

    if let Some(codecs) = &v.codecs {
        parts.push(codecs.clone());
    }

    if let Some(bw) = v.bandwidth {
        parts.push(format!("{} kbps", bw / 1000));
    }

    if parts.is_empty() {
        let unknown_variant = "Unknown variant".to_string();

        if let Ok(url) = Url::parse(&v.url) {
            return filename_from_url(&url).unwrap_or_else(|| unknown_variant.to_owned());
        }

        unknown_variant
    } else {
        parts.join(", ")
    }
}

fn describe_rendition(r: &MediaRendition) -> String {
    let mut label = r.name.clone();

    if let Some(lang) = &r.language {
        label.push_str(&format!(" ({lang})"));
    }

    if r.is_default {
        label.push_str(" [default]");
    }

    label
}

pub async fn download_media_playlist(
    downloader: &Downloader,
    url: &str,
    output_directory: &Path,
    label: &str,
    continue_download: bool,
) {
    let playlist_text = fetch_playlist_text(&downloader, url).await;

    let kind = detect_m3u8_kind(&playlist_text).or_fail("Error in m3u8 detection");
    if kind != M3u8Kind::MediaPlaylist {
        fail(format!(
            "Expected a media playlist for the {label} track but got something else."
        ));
    }

    let media_playlist: MediaPlaylist = parse_media_playlist(&playlist_text, Some(url));
    let localized_playlist = render_localized_playlist(&media_playlist);

    let mut playlist_file = fs::File::create(output_directory.join("playlist.m3u8"))
        .or_fail("Error creating playlist file");
    playlist_file
        .write_all(localized_playlist.content.as_bytes())
        .or_fail("Error writing playlist file");

    if localized_playlist.segments.is_empty() {
        eprintln!("Warning: {label} playlist has no segments, skipping.");
        return;
    }

    download_resources(&downloader, localized_playlist.keys, output_directory).await;
    download_resources(&downloader, localized_playlist.maps, output_directory).await;

    let total_segments = localized_playlist.segments.len();

    let multi = multi_progress(format!("Downloading {label}"));
    let segments_progress = multi.add(progress_bar(total_segments as u64));

    segments_progress.start(format!("0/{total_segments} segments"));

    for (index, (segment_filename, url)) in localized_playlist.segments.iter().enumerate() {
        if continue_download && output_directory.join(segment_filename).exists() {
            segments_progress.inc(1);
            continue;
        }

        let file_progress = multi.add(progress_bar(0).with_download_template());
        file_progress.start(segment_filename.clone());

        download_segment(
            downloader,
            url,
            output_directory,
            segment_filename,
            total_segments,
            index,
            &file_progress,
            &segments_progress,
        )
        .await
    }

    segments_progress.stop(format!("{label}: segments downloaded"));
    multi.stop();
}

async fn download_resources(
    downloader: &Downloader,
    files: HashMap<String, String>,
    output_directory: &Path,
) {
    let (engine, mut download_options) = (&*downloader.engine, downloader.download_options.clone());
    download_options.save_dir = Some(output_directory.to_path_buf());

    for (filename, url) in files {
        if !output_directory.join(&filename).exists() {
            let (id, events) = start_download(&engine, &url, download_options.clone())
                .await
                .or_fail("Can't download {filename}.");
            let _ = download_result(&engine, id, events, |_| {})
                .await
                .or_fail("Error in download resource");
        }
    }
}

async fn download_segment(
    downloader: &Downloader,
    url: &str,
    output_directory: &Path,
    segment_filename: &str,
    total_segments: usize,
    index: usize,
    file_progress: &ProgressBar,
    segments_progress: &ProgressBar,
) {
    let (engine, mut download_options) = (&*downloader.engine, downloader.download_options.clone());
    download_options.save_dir = Some(output_directory.to_path_buf());
    download_options.filename = Some(segment_filename.to_string());

    let (id, events) = start_download(&engine, url, download_options)
        .await
        .or_fail("Unexpected error in download segment");

    download_result(&engine, id, events, |progress| {
        if let Some(total) = progress.total_size {
            file_progress.set_length(total);
        }

        file_progress.set_position(progress.completed_size);
    })
    .await
    .or_fail("Error in download segment.");

    file_progress.stop("");

    segments_progress.inc(1);
    segments_progress.start(format!("{}/{total_segments} segments", index + 1));
}
