//! Parser Atom/RSS feed resmi YouTube (`feeds/videos.xml`) menggunakan `reqwest` + `quick-xml`.

use quick_xml::{Reader, events::Event};

use crate::{
    domain::youtube::{YoutubeError, YoutubeVideoItem, channel_rss_url, format_view_count},
    infra::http::HttpClient,
};

const MAX_RSS_BYTES: usize = 4 * 1024 * 1024;

/// Mengunduh dan mengurai feed Atom RSS milik satu channel YouTube.
pub fn fetch_channel_feed(
    client: &HttpClient,
    channel_id: &str,
) -> Result<(Option<String>, Vec<YoutubeVideoItem>), YoutubeError> {
    let url = channel_rss_url(channel_id)?;
    let bytes = client
        .fetch_limited(&url, MAX_RSS_BYTES, None, &[])
        .map_err(|e| YoutubeError::Network(e.to_string()))?;
    let xml = String::from_utf8(bytes)
        .map_err(|e| YoutubeError::ParseFailed(format!("feed RSS bukan UTF-8: {e}")))?;
    parse_youtube_atom_feed(&xml)
}

/// Mengurai dokumen XML Atom feed YouTube (`https://www.youtube.com/feeds/videos.xml?channel_id=...`).
pub fn parse_youtube_atom_feed(
    xml: &str,
) -> Result<(Option<String>, Vec<YoutubeVideoItem>), YoutubeError> {
    let mut reader = Reader::from_str(xml);
    let mut st = FeedParseState::default();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => st.on_start(&e),
            Ok(Event::Empty(e)) => {
                if st.in_entry {
                    handle_entry_attrs(&e, e.name().as_ref(), &mut st.cur);
                }
            }
            Ok(Event::Text(e)) => {
                let txt = e
                    .xml_content(quick_xml::XmlVersion::Implicit1_0)
                    .into_owned();
                st.push_text(&txt);
            }
            Ok(Event::GeneralRef(e)) => {
                if let Some(ch) = decode_xml_entity(e.as_ref()) {
                    st.push_text(ch);
                }
            }
            Ok(Event::End(e)) => st.on_end(e.name().as_ref()),
            Ok(Event::Eof) => break,
            Err(e) => {
                return Err(YoutubeError::ParseFailed(format!(
                    "XML RSS tidak valid: {e}"
                )));
            }
            _ => {}
        }
    }

    Ok((st.feed_title, st.items))
}

#[derive(Default)]
struct FeedParseState {
    feed_title: Option<String>,
    feed_title_buf: String,
    in_feed_title: bool,
    items: Vec<YoutubeVideoItem>,
    in_entry: bool,
    in_author: bool,
    current_tag: String,
    cur: EntryDraft,
}

impl FeedParseState {
    fn on_start(&mut self, e: &quick_xml::events::BytesStart<'_>) {
        let name = e.name().as_ref().to_string();
        if name == "entry" {
            self.in_entry = true;
            self.cur = EntryDraft::default();
        } else if !self.in_entry && name == "title" && self.feed_title.is_none() {
            self.in_feed_title = true;
            self.feed_title_buf.clear();
        } else if self.in_entry && name == "author" {
            self.in_author = true;
        } else if self.in_entry {
            handle_entry_attrs(e, &name, &mut self.cur);
        }
        self.current_tag = name;
    }

    fn push_text(&mut self, txt: &str) {
        if self.in_feed_title {
            self.feed_title_buf.push_str(txt);
        } else if self.in_entry {
            assign_entry_text(&self.current_tag, self.in_author, txt, &mut self.cur);
        }
    }

    fn on_end(&mut self, name: &str) {
        if self.in_feed_title && name == "title" {
            self.in_feed_title = false;
            let clean = self.feed_title_buf.trim().to_string();
            if !clean.is_empty() {
                self.feed_title = Some(clean);
            }
        } else if name == "author" {
            self.in_author = false;
        } else if name == "entry" {
            self.in_entry = false;
            if let Some(item) =
                std::mem::take(&mut self.cur).finish(self.feed_title.as_deref().unwrap_or(""))
            {
                self.items.push(item);
            }
        }
        self.current_tag.clear();
    }
}

fn decode_xml_entity(entity: &str) -> Option<&'static str> {
    match entity {
        "amp" => Some("&"),
        "lt" => Some("<"),
        "gt" => Some(">"),
        "quot" => Some("\""),
        "apos" => Some("'"),
        _ => None,
    }
}

#[derive(Default)]
struct EntryDraft {
    video_id: String,
    channel_id: String,
    channel_name: String,
    title: String,
    watch_url: String,
    published: String,
    views: Option<u64>,
    thumbnail_url: String,
}

impl EntryDraft {
    fn finish(self, fallback_channel: &str) -> Option<YoutubeVideoItem> {
        let video_id = self.video_id.trim().to_string();
        let title = self.title.trim().to_string();
        if video_id.is_empty() || title.is_empty() {
            return None;
        }
        let watch_url = if self.watch_url.trim().is_empty() {
            format!("https://www.youtube.com/watch?v={video_id}")
        } else {
            self.watch_url.trim().to_string()
        };
        let thumbnail_url = if self.thumbnail_url.trim().is_empty() {
            format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg")
        } else {
            self.thumbnail_url.trim().to_string()
        };
        let channel_name = {
            let trimmed = self.channel_name.trim();
            if trimmed.is_empty() {
                fallback_channel.to_string()
            } else {
                trimmed.to_string()
            }
        };
        let published_trimmed = self.published.trim();
        let published_label = published_trimmed
            .get(..10)
            .unwrap_or(published_trimmed)
            .into();
        let view_count_label = self.views.map(format_view_count).unwrap_or_default();

        Some(YoutubeVideoItem {
            video_id,
            title,
            watch_url,
            channel_id: self.channel_id.trim().to_string(),
            channel_name,
            duration_secs: 0,
            duration_label: String::new(),
            published_label,
            view_count_label,
            thumbnail_url,
            is_live: false,
        })
    }
}

fn assign_entry_text(tag: &str, in_author: bool, txt: &str, cur: &mut EntryDraft) {
    match tag {
        "yt:videoId" => cur.video_id.push_str(txt),
        "yt:channelId" => cur.channel_id.push_str(txt),
        "title" => cur.title.push_str(txt),
        "published" => cur.published.push_str(txt),
        "name" if in_author => cur.channel_name.push_str(txt),
        _ => {}
    }
}

fn handle_entry_attrs(tag: &quick_xml::events::BytesStart<'_>, name: &str, cur: &mut EntryDraft) {
    match name {
        "link" => {
            if let Some(href) = attr_val(tag, "href") {
                cur.watch_url = href;
            }
        }
        "media:thumbnail" => {
            if cur.thumbnail_url.is_empty()
                && let Some(url) = attr_val(tag, "url")
            {
                cur.thumbnail_url = url;
            }
        }
        "media:statistics" => {
            if let Some(raw) = attr_val(tag, "views")
                && let Ok(v) = raw.parse::<u64>()
            {
                cur.views = Some(v);
            }
        }
        _ => {}
    }
}

fn attr_val(tag: &quick_xml::events::BytesStart<'_>, key: &str) -> Option<String> {
    for attr in tag.attributes().flatten() {
        if attr.key.as_ref() == key {
            return attr
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .ok()
                .map(|s| s.into_owned());
        }
    }
    None
}
