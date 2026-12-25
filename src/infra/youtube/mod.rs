//! Infrastruktur YouTube Explorer: `yt-dlp`, parser feed RSS Atom, downloader, dan cache thumbnail.

pub mod downloader;
pub mod rss;
pub mod thumb_cache;
pub mod ytdlp;

#[cfg(test)]
mod tests;

pub use ytdlp::{locate_ytdlp_binary, set_managed_ytdlp_dir};
