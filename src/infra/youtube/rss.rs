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

    let mut feed_title: Option<String> = None;
    let mut feed_title_buf = String::new();
    let mut in_feed_title = false;
    let mut items = Vec::new();
    let mut in_entry = false;
    let mut in_author = false;
    let mut current_tag = String::new();
    let mut cur = EntryDraft::default();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let name = e.name().as_ref().to_string();
                if name == "entry" {
                    in_entry = true;
                    cur = EntryDraft::default();
                } else if !in_entry && name == "title" && feed_title.is_none() {
                    in_feed_title = true;
                    feed_title_buf.clear();
                } else if in_entry && name == "author" {
                    in_author = true;
                } else if in_entry {
                    handle_entry_attrs(&e, &name, &mut cur);
                }
                current_tag = name;
            }
            Ok(Event::Empty(e)) => {
                let name = e.name().as_ref().to_string();
                if in_entry {
                    handle_entry_attrs(&e, &name, &mut cur);
                }
            }
            Ok(Event::Text(e)) => {
                let txt = e
                    .xml_content(quick_xml::XmlVersion::Implicit1_0)
                    .into_owned();
                if in_feed_title {
                    feed_title_buf.push_str(&txt);
                } else if in_entry {
                    assign_entry_text(&current_tag, in_author, &txt, &mut cur);
                }
            }
            Ok(Event::GeneralRef(e)) => {
                let ch = match e.as_ref() {
                    "amp" => "&",
                    "lt" => "<",
                    "gt" => ">",
                    "quot" => "\"",
                    "apos" => "'",
                    _ => "",
                };
                if !ch.is_empty() {
                    if in_feed_title {
                        feed_title_buf.push_str(ch);
                    } else if in_entry {
                        assign_entry_text(&current_tag, in_author, ch, &mut cur);
                    }
                }
            }
            Ok(Event::End(e)) => {
                let name = e.name();
                if in_feed_title && name.as_ref() == "title" {
                    in_feed_title = false;
                    let clean = feed_title_buf.trim().to_string();
                    if !clean.is_empty() {
                        feed_title = Some(clean);
                    }
                } else if name.as_ref() == "author" {
                    in_author = false;
                } else if name.as_ref() == "entry" {
                    in_entry = false;
                    if let Some(item) =
                        std::mem::take(&mut cur).finish(feed_title.as_deref().unwrap_or(""))
                    {
                        items.push(item);
                    }
                }
                current_tag.clear();
            }
            Ok(Event::Eof) => break,
            Err(e) => {
                return Err(YoutubeError::ParseFailed(format!(
                    "XML RSS tidak valid: {e}"
                )));
            }
            _ => {}
        }
    }

    Ok((feed_title, items))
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
