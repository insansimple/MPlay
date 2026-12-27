//! Domain murni untuk Download Manager multi-koneksi & jembatan ekstensi Chrome (Plan 29).

pub mod bridge_protocol;
pub mod segment_planner;
pub mod task;
pub mod url_policy;

pub use bridge_protocol::{
    BridgeAction, BridgeDownloadPayload, BridgeRequest, BridgeResponse, DEFAULT_BRIDGE_PORT,
    DEFAULT_EXTENSION_ID, DownloaderSettings, NATIVE_HOST_NAME, decode_native_message,
    default_bridge_token, encode_native_message,
};
pub use segment_planner::{
    MIN_CHUNK_SIZE, merge_progress, parse_content_range_total, plan_segments,
};
pub use task::{
    DownloadCategory, DownloadEngineKind, DownloadError, DownloadSegment, DownloadStatus,
    DownloadTask, classify_category_by_ext, compute_eta_secs, format_bytes, format_eta,
    format_speed, resolve_unique_output_path,
};
pub use url_policy::{
    infer_filename_from_headers_or_url, sanitize_filename_strict, should_use_ytdlp_for_url,
    validate_download_url,
};
