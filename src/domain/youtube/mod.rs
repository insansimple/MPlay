//! Domain YouTube Explorer: model video/channel/unduhan, parser URL/query, dan progres `yt-dlp`.

pub mod models;
pub mod parser;
pub mod progress;

#[cfg(test)]
mod tests;

pub use models::{
    YoutubeChannelSub, YoutubeDownloadFormat, YoutubeDownloadStatus, YoutubeDownloadTask,
    YoutubeError, YoutubeQuality, YoutubeVideoItem,
};
pub use parser::{
    YoutubeInputKind, channel_rss_url, extract_channel_id, format_duration_secs, format_view_count,
    parse_youtube_input, sanitize_download_filename,
};
pub use progress::{
    YoutubeDownloadProgress, parse_ytdlp_destination_line, parse_ytdlp_progress_line,
};
