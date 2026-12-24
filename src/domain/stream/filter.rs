//! Filter gabungan dan pencarian teks cepat untuk ribuan channel Radio & TV (≥ 5.000 item).

use std::collections::BTreeSet;

use super::{Channel, StreamKind, StreamStatus};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChannelFilter {
    pub kind: Option<StreamKind>,
    pub status: Option<StreamStatus>,
    pub group: Option<String>,
    pub country: Option<String>,
    pub favorites_only: bool,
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
        if let Some(st) = self.status
            && ch.status != st
        {
            return false;
        }
        if self.favorites_only && !ch.is_favorite {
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
#[must_use]
pub fn filter_channel_indices(channels: &[Channel], filter: &ChannelFilter) -> Vec<usize> {
    let q = filter.query.trim().to_lowercase();
    channels
        .iter()
        .enumerate()
        .filter_map(|(i, ch)| filter.matches(ch, &q).then_some(i))
        .collect()
}

/// Mengembalikan daftar unik `group_title` terurut alfabetis untuk dropdown filter.
#[must_use]
pub fn collect_groups(channels: &[Channel]) -> Vec<String> {
    let mut set = BTreeSet::new();
    for ch in channels {
        let g = ch.group_title.trim();
        if !g.is_empty() {
            set.insert(g.to_string());
        }
    }
    set.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::stream::StreamStatus;

    fn make_channels(n: usize) -> Vec<Channel> {
        (0..n)
            .map(|i| Channel {
                id: i as i64,
                source_id: None,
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
            })
            .collect()
    }

    #[test]
    fn filters_five_thousand_channels_accurately() {
        let list = make_channels(5_000);
        let groups = collect_groups(&list);
        assert_eq!(groups, vec!["Berita", "Musik"]);

        let f = ChannelFilter {
            kind: Some(StreamKind::Radio),
            status: None,
            group: Some("Berita".into()),
            country: Some("ID".into()),
            favorites_only: true,
            query: "nusantara 30".into(),
        };
        let hits = filter_channel_indices(&list, &f);
        assert!(!hits.is_empty());
        for idx in hits {
            let c = &list[idx];
            assert_eq!(c.kind, StreamKind::Radio);
            assert_eq!(c.group_title, "Berita");
            assert!(c.is_favorite);
        }

        let mut tagged = make_channels(6);
        tagged[0].status = StreamStatus::Live;
        tagged[1].status = StreamStatus::Offline;
        tagged[2].status = StreamStatus::Error;
        tagged[3].status = StreamStatus::Checking;
        tagged[4].status = StreamStatus::Buffering;
        tagged[5].status = StreamStatus::Unknown;
        for st in [
            StreamStatus::Live,
            StreamStatus::Offline,
            StreamStatus::Error,
            StreamStatus::Checking,
            StreamStatus::Buffering,
            StreamStatus::Unknown,
        ] {
            let res = filter_channel_indices(
                &tagged,
                &ChannelFilter {
                    status: Some(st),
                    ..ChannelFilter::default()
                },
            );
            assert_eq!(res.len(), 1);
            assert_eq!(tagged[res[0]].status, st);
        }
    }
}
