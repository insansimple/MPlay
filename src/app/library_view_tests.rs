use super::*;

fn sample(path: &str, kind: MediaType, title: &str) -> MediaHistoryEntry {
    MediaHistoryEntry {
        path_or_url: path.into(),
        media_type: kind,
        title: title.into(),
        last_position_ms: 30_000,
        duration_ms: 120_000,
        play_count: 2,
        last_played_at: 100,
    }
}

#[test]
fn filters_history_by_media_kind_and_query() {
    let items = vec![
        sample("D:\\Video\\Intro.mp4", MediaType::Video, "Intro Video"),
        sample("D:\\Music\\Lagu.mp3", MediaType::Audio, "Lagu Pagi"),
        sample("D:\\Foto\\Sunset.png", MediaType::Image, "Sunset"),
    ];
    assert_eq!(filter_history(&items, "all", "").len(), 3);
    assert_eq!(filter_history(&items, "video", "").len(), 1);
    assert_eq!(filter_history(&items, "audio", "pagi").len(), 1);
    assert_eq!(filter_history(&items, "image", "intro").len(), 0);
    assert_eq!(to_history_row(&items[2]).progress_text.as_str(), "Gambar");
}
