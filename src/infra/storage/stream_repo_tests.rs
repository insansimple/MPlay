use super::*;

#[test]
fn syncs_five_thousand_channels_and_preserves_favorites() {
    let db = Database::open_in_memory().unwrap();
    let src = db
        .upsert_stream_source(&NewStreamSource {
            name: "IPTV Test",
            source_type: "m3u",
            url_or_path: "https://iptv.test/list.m3u",
            user_agent: Some("MPlayTest/1.0"),
            auto_refresh: true,
        })
        .unwrap();

    let batch: Vec<Channel> = (0..5_000)
        .map(|i| Channel {
            id: 0,
            source_id: Some(src.id),
            kind: if i % 4 == 0 {
                StreamKind::Radio
            } else {
                StreamKind::Tv
            },
            name: format!("Channel {i}"),
            tvg_id: Some(format!("ch.{i}")),
            tvg_name: None,
            group_title: "General".into(),
            country: None,
            logo_url: None,
            stream_url: format!("https://s.test/{i}.m3u8"),
            is_favorite: false,
            status: StreamStatus::Unknown,
            last_watched_at: None,
        })
        .collect();

    assert_eq!(db.sync_channels_for_source(src.id, &batch).unwrap(), 5_000);
    let list = db.list_channels(Some(src.id)).unwrap();
    assert_eq!(list.len(), 5_000);

    let fav_url = list[0].stream_url.clone();
    db.set_channel_favorite(list[0].id, true).unwrap();
    db.update_channel_status(list[0].id, StreamStatus::Live)
        .unwrap();

    db.sync_channels_for_source(src.id, &batch[..10]).unwrap();
    let after = db.list_channels(Some(src.id)).unwrap();
    assert_eq!(after.len(), 10);
    assert!(
        after
            .iter()
            .find(|c| c.stream_url == fav_url)
            .unwrap()
            .is_favorite
    );
}

#[test]
fn deletes_failed_or_offline_channels_cleanly() {
    let db = Database::open_in_memory().unwrap();
    let src = db
        .upsert_stream_source(&NewStreamSource {
            name: "Prune Test",
            source_type: "m3u",
            url_or_path: "https://prune.test/list.m3u",
            user_agent: None,
            auto_refresh: false,
        })
        .unwrap();

    let batch = ["Live Ch", "Fail Ch", "Offline Ch", "Unknown Ch"]
        .into_iter()
        .enumerate()
        .map(|(i, name)| Channel {
            id: 0,
            source_id: Some(src.id),
            kind: StreamKind::Tv,
            name: name.into(),
            tvg_id: None,
            tvg_name: None,
            group_title: "Umum".into(),
            country: None,
            logo_url: None,
            stream_url: format!("https://s.test/{i}.m3u8"),
            is_favorite: false,
            status: StreamStatus::Unknown,
            last_watched_at: None,
        })
        .collect::<Vec<_>>();

    db.sync_channels_for_source(src.id, &batch).unwrap();
    let listed = db.list_channels(Some(src.id)).unwrap();
    let find_id = |n: &str| listed.iter().find(|c| c.name == n).unwrap().id;
    db.update_channel_status(find_id("Live Ch"), StreamStatus::Live)
        .unwrap();
    db.update_channel_status(find_id("Fail Ch"), StreamStatus::Error)
        .unwrap();
    db.update_channel_status(find_id("Offline Ch"), StreamStatus::Offline)
        .unwrap();

    assert_eq!(db.delete_channels_by_statuses(&[]).unwrap(), 0);
    assert_eq!(
        db.delete_channels_by_statuses(&[StreamStatus::Error])
            .unwrap(),
        1
    );
    assert_eq!(
        db.delete_channels_by_statuses(&[StreamStatus::Error, StreamStatus::Offline])
            .unwrap(),
        1
    );
    let remaining: Vec<String> = db
        .list_channels(None)
        .unwrap()
        .into_iter()
        .map(|c| c.name)
        .collect();
    assert_eq!(remaining, vec!["Live Ch", "Unknown Ch"]);
}

#[test]
fn prunes_expired_epg_and_queries_now_next() {
    let db = Database::open_in_memory().unwrap();
    let progs = vec![
        EpgProgram {
            channel_tvg_id: "tvri".into(),
            start_ts: 100,
            end_ts: 200,
            title: "Kedaluwarsa".into(),
            description: None,
        },
        EpgProgram {
            channel_tvg_id: "tvri".into(),
            start_ts: 1_000,
            end_ts: 2_000,
            title: "Sekarang".into(),
            description: Some("Detail".into()),
        },
        EpgProgram {
            channel_tvg_id: "tvri".into(),
            start_ts: 2_000,
            end_ts: 3_000,
            title: "Berikutnya".into(),
            description: None,
        },
    ];
    assert_eq!(db.sync_epg_programs(&progs, 500).unwrap(), 2);
    let (now, next) = db.query_epg_now_next("tvri", 1_500).unwrap();
    assert_eq!(now.unwrap().title, "Sekarang");
    assert_eq!(next.unwrap().title, "Berikutnya");
}

#[test]
fn updates_touches_and_deletes_individual_channel_and_source() {
    let db = Database::open_in_memory().unwrap();
    let src = db
        .upsert_stream_source(&NewStreamSource {
            name: "Sumber Uji",
            source_type: "m3u",
            url_or_path: "https://uji.test/list.m3u",
            user_agent: None,
            auto_refresh: false,
        })
        .unwrap();
    let batch = vec![
        Channel {
            id: 0,
            source_id: Some(src.id),
            kind: StreamKind::Tv,
            name: "Saluran 1".into(),
            tvg_id: None,
            tvg_name: None,
            group_title: "Berita".into(),
            country: None,
            logo_url: None,
            stream_url: "https://uji.test/1.m3u8".into(),
            is_favorite: false,
            status: StreamStatus::Unknown,
            last_watched_at: None,
        },
        Channel {
            id: 0,
            source_id: Some(src.id),
            kind: StreamKind::Radio,
            name: "Radio 2".into(),
            tvg_id: None,
            tvg_name: None,
            group_title: "Musik".into(),
            country: None,
            logo_url: None,
            stream_url: "https://uji.test/2.mp3".into(),
            is_favorite: false,
            status: StreamStatus::Unknown,
            last_watched_at: None,
        },
    ];
    db.sync_channels_for_source(src.id, &batch).unwrap();
    let list = db.list_channels(Some(src.id)).unwrap();
    let id1 = list.iter().find(|c| c.name == "Saluran 1").unwrap().id;
    let id2 = list.iter().find(|c| c.name == "Radio 2").unwrap().id;

    db.update_channel_details(
        id1,
        "TV Berita HD",
        "Nasional",
        StreamKind::Tv,
        "https://uji.test/1hd.m3u8",
    )
    .unwrap();
    db.touch_channel_watched(id1, 1_700_000_000).unwrap();
    let updated = db.list_channels(Some(src.id)).unwrap();
    let ch1 = updated.iter().find(|c| c.id == id1).unwrap();
    assert_eq!(ch1.name, "TV Berita HD");
    assert_eq!(ch1.group_title, "Nasional");
    assert_eq!(ch1.last_watched_at, Some(1_700_000_000));

    assert!(db.delete_channel(id2).unwrap());
    assert_eq!(db.list_channels(Some(src.id)).unwrap().len(), 1);
    assert!(db.delete_stream_source(src.id).unwrap());
    assert!(db.list_channels(None).unwrap().is_empty());
}
