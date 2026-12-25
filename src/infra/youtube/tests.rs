use super::{
    rss::parse_youtube_atom_feed,
    thumb_cache::thumb_cache_filename,
    ytdlp::{parse_ytdlp_channel_json, parse_ytdlp_json_items, search_videos_page},
};
use crate::domain::youtube::YoutubeError;

#[test]
fn parses_youtube_atom_rss_feed_cleanly() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns:yt="http://www.youtube.com/xml/schemas/2015" xmlns:media="http://search.yahoo.com/mrss/" xmlns="http://www.w3.org/2005/Atom">
  <title>Rustacean Channel</title>
  <entry>
    <yt:videoId>dQw4w9WgXcQ</yt:videoId>
    <yt:channelId>UC_x5XG1OV2P6uZZ5FSM9Ttw</yt:channelId>
    <title>Belajar Slint &amp; Rust</title>
    <link rel="alternate" href="https://www.youtube.com/watch?v=dQw4w9WgXcQ"/>
    <author><name>Rustacean Channel</name></author>
    <published>2026-12-20T09:30:00+00:00</published>
    <media:group>
      <media:thumbnail url="https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg" width="480" height="360"/>
      <media:community>
        <media:statistics views="125000"/>
      </media:community>
    </media:group>
  </entry>
</feed>"#;

    let (title, items) = parse_youtube_atom_feed(xml).unwrap();
    assert_eq!(title.as_deref(), Some("Rustacean Channel"));
    assert_eq!(items.len(), 1);
    let item = &items[0];
    assert_eq!(item.video_id, "dQw4w9WgXcQ");
    assert_eq!(item.channel_id, "UC_x5XG1OV2P6uZZ5FSM9Ttw");
    assert_eq!(item.channel_name, "Rustacean Channel");
    assert_eq!(item.title, "Belajar Slint & Rust");
    assert_eq!(item.published_label, "2026-12-20");
    assert_eq!(item.view_count_label, "125.0 rb x ditonton");
    assert_eq!(
        item.thumbnail_url,
        "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg"
    );
}

#[test]
fn parses_ytdlp_playlist_and_channel_json() {
    let payload = r#"{
        "id": "ytsearch2:rust",
        "entries": [
            {
                "id": "abcDEF12345",
                "title": "Demo MPlay",
                "channel_id": "UC_x5XG1OV2P6uZZ5FSM9Ttw",
                "channel": "MPlay Dev",
                "duration": 195,
                "view_count": 4200,
                "upload_date": "20261224"
            },
            {
                "id": "priv1234567",
                "title": "[Private video]"
            }
        ]
    }"#;

    let items = parse_ytdlp_json_items(payload).unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].video_id, "abcDEF12345");
    assert_eq!(items[0].duration_label, "03:15");
    assert_eq!(items[0].published_label, "2026-12-24");
    assert_eq!(items[0].view_count_label, "4.2 rb x ditonton");

    let sub = parse_ytdlp_channel_json(payload).unwrap();
    assert_eq!(sub.channel_id, "UC_x5XG1OV2P6uZZ5FSM9Ttw");
    assert_eq!(sub.channel_name, "MPlay Dev");
    assert!(sub.feed_url.ends_with("UC_x5XG1OV2P6uZZ5FSM9Ttw"));
}

#[test]
fn builds_safe_thumbnail_filenames_and_rejects_empty_search() {
    assert_eq!(thumb_cache_filename("dQw4w9WgXcQ"), "dQw4w9WgXcQ.png");
    assert_eq!(thumb_cache_filename("..//invalid.."), "invalid.png");
    assert!(matches!(
        search_videos_page("   ", 1, 20),
        Err(YoutubeError::InvalidUrl(_))
    ));
}
