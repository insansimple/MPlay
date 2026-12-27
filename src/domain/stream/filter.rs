//! Filter gabungan dan pencarian teks cepat untuk ribuan channel Radio & TV (≥ 5.000 item).

use std::collections::BTreeMap;

use super::{Channel, StreamKind, StreamStatus};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChannelFilter {
    pub kind: Option<StreamKind>,
    pub status: Option<StreamStatus>,
    pub source_id: Option<i64>,
    pub group: Option<String>,
    pub country: Option<String>,
    pub favorites_only: bool,
    pub recent_only: bool,
    pub only_live: bool,
    pub query: String,
}

impl ChannelFilter {
    #[must_use]
    pub fn matches(&self, ch: &Channel, normalized_query: &str) -> bool {
        if let Some(k) = self.kind
            && ch.kind != k
        {
            return false;
        }
        if let Some(sid) = self.source_id
            && ch.source_id != Some(sid)
        {
            return false;
        }
        if let Some(st) = self.status
            && ch.status != st
        {
            return false;
        }
        if self.only_live && matches!(ch.status, StreamStatus::Error | StreamStatus::Offline) {
            return false;
        }
        if self.favorites_only && !ch.is_favorite {
            return false;
        }
        if self.recent_only && ch.last_watched_at.is_none() {
            return false;
        }
        if let Some(ref g) = self.group
            && !g.is_empty()
            && !ch.group_title.eq_ignore_ascii_case(g)
        {
            return false;
        }
        if let Some(ref c) = self.country
            && !c.is_empty()
            && !ch
                .country
                .as_deref()
                .is_some_and(|v| v.eq_ignore_ascii_case(c))
        {
            return false;
        }
        if !normalized_query.is_empty() {
            let hit = ch.name.to_lowercase().contains(normalized_query)
                || ch.group_title.to_lowercase().contains(normalized_query)
                || ch
                    .tvg_id
                    .as_deref()
                    .is_some_and(|id| id.to_lowercase().contains(normalized_query));
            if !hit {
                return false;
            }
        }
        true
    }
}

/// Mengembalikan indeks channel yang cocok dengan `filter` tanpa meng-clone struct `Channel`.
/// Jika `recent_only` aktif, hasil diurutkan dari yang paling baru ditonton.
#[must_use]
pub fn filter_channel_indices(channels: &[Channel], filter: &ChannelFilter) -> Vec<usize> {
    let q = filter.query.trim().to_lowercase();
    let mut out: Vec<usize> = channels
        .iter()
        .enumerate()
        .filter_map(|(i, ch)| filter.matches(ch, &q).then_some(i))
        .collect();
    if filter.recent_only {
        out.sort_by(|&a, &b| {
            let ta = channels[a].last_watched_at.unwrap_or(0);
            let tb = channels[b].last_watched_at.unwrap_or(0);
            tb.cmp(&ta)
        });
    }
    out
}

/// Mengembalikan daftar unik `(group_title, jumlah_saluran)` terurut alfabetis.
#[must_use]
pub fn collect_group_counts(channels: &[Channel]) -> Vec<(String, usize)> {
    let mut map: BTreeMap<String, usize> = BTreeMap::new();
    for ch in channels {
        let g = ch.group_title.trim();
        if !g.is_empty() {
            *map.entry(g.to_string()).or_insert(0) += 1;
        }
    }
    map.into_iter().collect()
}

/// Mengembalikan daftar unik `group_title` terurut alfabetis untuk dropdown filter.
#[must_use]
pub fn collect_groups(channels: &[Channel]) -> Vec<String> {
    collect_group_counts(channels)
        .into_iter()
        .map(|(g, _)| g)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_channels(n: usize) -> Vec<Channel> {
        (0..n)
            .map(|i| Channel {
                id: i as i64,
                source_id: Some(if i % 2 == 0 { 1 } else { 2 }),
                kind: if i % 3 == 0 {
                    StreamKind::Radio
                } else {
                    StreamKind::Tv
                },
                name: format!("Saluran Nusantara {i}"),
                tvg_id: Some(format!("id-{i}")),
                tvg_name: None,
                group_title: if i % 2 == 0 {
                    "Berita".into()
                } else {
                    "Musik".into()
                },
                country: Some(if i % 5 == 0 { "ID".into() } else { "US".into() }),
                logo_url: None,
                stream_url: format!("https://s.test/{i}"),
                is_favorite: i % 10 == 0,
                status: StreamStatus::Unknown,
                last_watched_at: None,
            })
            .collect()
    }

    #[test]
    fn filters_five_thousand_channels_accurately() {
        let list = make_channels(5_000);
        let counts = collect_group_counts(&list);
        assert_eq!(
            counts,
            vec![("Berita".into(), 2_500), ("Musik".into(), 2_500)]
        );
        assert_eq!(collect_groups(&list), vec!["Berita", "Musik"]);

        let f = ChannelFilter {
            kind: Some(StreamKind::Radio),
            source_id: Some(1),
            group: Some("Berita".into()),
            country: Some("ID".into()),
            favorites_only: true,
            query: "nusantara 30".into(),
            ..ChannelFilter::default()
        };
        let hits = filter_channel_indices(&list, &f);
        assert!(!hits.is_empty());
        for idx in hits {
            let c = &list[idx];
            assert_eq!(c.kind, StreamKind::Radio);
            assert_eq!(c.source_id, Some(1));
            assert_eq!(c.group_title, "Berita");
            assert!(c.is_favorite);
        }
    }

    #[test]
    fn filters_only_live_and_sorts_recent_descending() {
        let mut list = make_channels(4);
        list[0].status = StreamStatus::Error;
        list[0].last_watched_at = Some(500);
        list[1].status = StreamStatus::Offline;
        list[1].last_watched_at = Some(900);
        list[2].status = StreamStatus::Live;
        list[2].last_watched_at = Some(100);
        list[3].status = StreamStatus::Unknown;
        list[3].last_watched_at = Some(300);

        let live_idx = filter_channel_indices(
            &list,
            &ChannelFilter {
                only_live: true,
                ..ChannelFilter::default()
            },
        );
        assert_eq!(live_idx, vec![2, 3]);

        let recent_idx = filter_channel_indices(
            &list,
            &ChannelFilter {
                recent_only: true,
                only_live: true,
                ..ChannelFilter::default()
            },
        );
        assert_eq!(recent_idx, vec![3, 2]);
    }
}
