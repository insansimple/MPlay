use super::*;
use crate::domain::downloader::{DownloadCategory, DownloadEngineKind};

#[test]
fn deletes_final_part_and_ytdlp_fragments_without_touching_neighbors() {
    let dir = std::env::temp_dir().join(format!("mplay_del_dl_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let targets = [
        "Video Uji.mp4",
        "Video Uji.mp4.mpart",
        "Video Uji.f137.mp4.part",
        "Video Uji.mp4.ytdl",
    ];
    for n in targets.iter().chain(std::iter::once(&"Video Lain.mp4")) {
        std::fs::write(dir.join(n), b"data").unwrap();
    }
    let task = DownloadTask {
        id: 42,
        url: "https://example.com/video.mp4".into(),
        title: "Video Uji".into(),
        filename: "Video Uji.mp4".into(),
        target_dir: dir.clone(),
        category: DownloadCategory::Video,
        engine_kind: DownloadEngineKind::YtDlp,
        status: DownloadStatus::Completed,
        total_bytes: 4,
        downloaded_bytes: 4,
        speed_bps: 0,
        eta_secs: 0,
        active_connections: 0,
        supports_range: false,
        etag: None,
        referer: None,
        user_agent: None,
        custom_headers_json: None,
        quality_preset: None,
        error_message: None,
        created_at: 1,
        completed_at: Some(2),
        segments: Vec::new(),
    };
    delete_task_files_from_disk(&task);
    for n in targets {
        assert!(!dir.join(n).exists(), "{n} harus terhapus");
    }
    assert!(dir.join("Video Lain.mp4").exists());
    let _ = std::fs::remove_dir_all(&dir);
}
