use super::*;

#[test]
fn parses_search_queries_and_youtube_urls() {
    assert_eq!(
        parse_youtube_input("rust async tutorial").unwrap(),
        YoutubeInputKind::SearchQuery("rust async tutorial".into())
    );

    assert_eq!(
        parse_youtube_input("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=12s").unwrap(),
        YoutubeInputKind::VideoUrl {
            video_id: Some("dQw4w9WgXcQ".into()),
            url: "https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=12s".into(),
        }
    );

    assert_eq!(
        parse_youtube_input("youtu.be/abcDEF12345").unwrap(),
        YoutubeInputKind::VideoUrl {
            video_id: Some("abcDEF12345".into()),
            url: "https://youtu.be/abcDEF12345".into(),
        }
    );

    assert_eq!(
        parse_youtube_input("https://youtube.com/shorts/xyz_987-ABc?feature=share").unwrap(),
        YoutubeInputKind::VideoUrl {
            video_id: Some("xyz_987-ABc".into()),
            url: "https://youtube.com/shorts/xyz_987-ABc?feature=share".into(),
        }
    );

    assert_eq!(
        parse_youtube_input("https://www.youtube.com/playlist?list=PL1234567890").unwrap(),
        YoutubeInputKind::PlaylistUrl {
            playlist_id: "PL1234567890".into(),
            url: "https://www.youtube.com/playlist?list=PL1234567890".into(),
        }
    );

    assert_eq!(
        parse_youtube_input("https://www.youtube.com/channel/UC_x5XG1OV2P6uZZ5FSM9Ttw").unwrap(),
        YoutubeInputKind::ChannelUrl {
            channel_id: Some("UC_x5XG1OV2P6uZZ5FSM9Ttw".into()),
            handle: None,
            url: "https://www.youtube.com/channel/UC_x5XG1OV2P6uZZ5FSM9Ttw".into(),
        }
    );

    assert_eq!(
        parse_youtube_input("https://www.youtube.com/@rustlang/videos").unwrap(),
        YoutubeInputKind::ChannelUrl {
            channel_id: None,
            handle: Some("@rustlang".into()),
            url: "https://www.youtube.com/@rustlang/videos".into(),
        }
    );
}

#[test]
fn rejects_empty_and_non_youtube_urls() {
    assert!(matches!(
        parse_youtube_input("   "),
        Err(YoutubeError::InvalidUrl(_))
    ));
    assert!(matches!(
        parse_youtube_input("https://example.com/watch?v=dQw4w9WgXcQ"),
        Err(YoutubeError::InvalidUrl(_))
    ));
}

#[test]
fn maps_quality_and_download_formats_to_ytdlp_selectors() {
    assert_eq!(YoutubeQuality::all().len(), 6);
    assert_eq!(YoutubeQuality::from_id("720p"), YoutubeQuality::P720);
    assert_eq!(
        YoutubeQuality::from_id("audio-only"),
        YoutubeQuality::AudioOnly
    );
    assert!(YoutubeQuality::AudioOnly.is_audio_only());
    assert!(!YoutubeQuality::P1080.is_audio_only());
    assert!(YoutubeQuality::P720.ytdl_format().contains("height<=720"));
    assert_eq!(YoutubeQuality::AudioOnly.ytdl_format(), "bestaudio/best");

    let mp4_args = YoutubeDownloadFormat::VideoMp4.ytdlp_format_args(YoutubeQuality::P720);
    assert!(mp4_args.iter().any(|a| a.contains("height<=720")));
    assert!(mp4_args.iter().any(|a| a == "mp4"));

    let mp3_args = YoutubeDownloadFormat::AudioMp3.ytdlp_format_args(YoutubeQuality::P1080);
    assert!(mp3_args.iter().any(|a| a == "mp3"));
    let m4a_args = YoutubeDownloadFormat::AudioM4a.ytdlp_format_args(YoutubeQuality::P1080);
    assert!(m4a_args.iter().any(|a| a == "m4a"));
}

#[test]
fn builds_rss_feed_url_and_formats_labels() {
    let feed = channel_rss_url("UC_x5XG1OV2P6uZZ5FSM9Ttw").unwrap();
    assert_eq!(
        feed,
        "https://www.youtube.com/feeds/videos.xml?channel_id=UC_x5XG1OV2P6uZZ5FSM9Ttw"
    );
    assert!(channel_rss_url("invalid-id").is_err());

    assert_eq!(format_duration_secs(204), "03:24");
    assert_eq!(format_duration_secs(3910), "1:05:10");
    assert_eq!(format_view_count(820), "820 x ditonton");
    assert_eq!(format_view_count(1_500_000), "1.5 jt x ditonton");
    assert_eq!(
        sanitize_download_filename("Video: Rust/2026 *Test*?"),
        "Video_ Rust_2026 _Test__"
    );
    assert_eq!(sanitize_download_filename("..."), "youtube_media");
}

#[test]
fn parses_ytdlp_progress_and_destination_lines() {
    let p = parse_ytdlp_progress_line("[download]  42.5% of   54.12MiB at    3.45MiB/s ETA 00:08")
        .unwrap();
    assert!((p.ratio - 0.425).abs() < 0.001);
    assert_eq!(p.speed_label.as_deref(), Some("3.45MiB/s"));
    assert_eq!(p.eta_label.as_deref(), Some("00:08"));
    assert!(!p.merging);

    let m =
        parse_ytdlp_progress_line("[Merger] Merging formats into \"C:\\Videos\\out.mp4\"").unwrap();
    assert!(m.merging);
    assert_eq!(
        parse_ytdlp_destination_line("[Merger] Merging formats into \"C:\\Videos\\out.mp4\""),
        Some("C:\\Videos\\out.mp4".into())
    );
    assert_eq!(
        parse_ytdlp_destination_line("[ExtractAudio] Destination: C:\\Music\\track.mp3"),
        Some("C:\\Music\\track.mp3".into())
    );
    assert!(parse_ytdlp_progress_line("[youtube] Extracting URL").is_none());
}
