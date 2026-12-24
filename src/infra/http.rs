//! Client HTTP aman (`reqwest::blocking`) dengan timeout, batas ukuran unduhan, header kustom,
//! dan parser biner metadata `Icy-MetaData` untuk radio internet (Plan 10).

use std::{io::Read, time::Duration};

use reqwest::{
    blocking::Client,
    header::{HeaderMap, HeaderName, HeaderValue, USER_AGENT},
};

use crate::domain::stream::{MAX_EPG_BYTES, MAX_PLAYLIST_BYTES, StreamError};

pub const DEFAULT_USER_AGENT: &str = "MPlay/0.1 (Desktop Media Suite)";
const DEFAULT_CONNECT_TIMEOUT_SECS: u64 = 10;
const DEFAULT_READ_TIMEOUT_SECS: u64 = 30;

pub struct HttpClient {
    client: Client,
}

impl HttpClient {
    pub fn new() -> Result<Self, StreamError> {
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(DEFAULT_CONNECT_TIMEOUT_SECS))
            .timeout(Duration::from_secs(DEFAULT_READ_TIMEOUT_SECS))
            .user_agent(DEFAULT_USER_AGENT)
            .build()
            .map_err(|err| StreamError::Http(err.to_string()))?;
        Ok(Self { client })
    }

    pub fn fetch_playlist_text(
        &self,
        url: &str,
        user_agent: Option<&str>,
        extra_headers: &[(String, String)],
    ) -> Result<String, StreamError> {
        let bytes = self.fetch_limited(url, MAX_PLAYLIST_BYTES, user_agent, extra_headers)?;
        String::from_utf8(bytes)
            .map_err(|err| StreamError::Http(format!("encoding playlist bukan UTF-8: {err}")))
    }

    pub fn fetch_epg_bytes(
        &self,
        url: &str,
        user_agent: Option<&str>,
        extra_headers: &[(String, String)],
    ) -> Result<Vec<u8>, StreamError> {
        self.fetch_limited(url, MAX_EPG_BYTES, user_agent, extra_headers)
    }

    pub fn fetch_limited(
        &self,
        url: &str,
        max_bytes: usize,
        user_agent: Option<&str>,
        extra_headers: &[(String, String)],
    ) -> Result<Vec<u8>, StreamError> {
        let headers = build_headers(user_agent, extra_headers)?;
        let resp = self
            .client
            .get(url)
            .headers(headers)
            .send()
            .map_err(map_reqwest_err)?;

        if !resp.status().is_success() {
            return Err(StreamError::Http(format!(
                "server mengembalikan status HTTP {}",
                resp.status().as_u16()
            )));
        }

        if let Some(len) = resp.content_length()
            && usize::try_from(len).unwrap_or(usize::MAX) > max_bytes
        {
            return Err(StreamError::InputTooLarge {
                actual: usize::try_from(len).unwrap_or(usize::MAX),
                limit: max_bytes,
            });
        }

        let limit_u64 = u64::try_from(max_bytes)
            .unwrap_or(u64::MAX)
            .saturating_add(1);
        let mut buf = Vec::new();
        resp.take(limit_u64)
            .read_to_end(&mut buf)
            .map_err(|err| StreamError::Http(err.to_string()))?;

        if buf.len() > max_bytes {
            return Err(StreamError::InputTooLarge {
                actual: buf.len(),
                limit: max_bytes,
            });
        }
        Ok(buf)
    }
}

fn build_headers(
    user_agent: Option<&str>,
    extra_headers: &[(String, String)],
) -> Result<HeaderMap, StreamError> {
    let mut map = HeaderMap::new();
    if let Some(ua) = user_agent.filter(|s| !s.trim().is_empty()) {
        let val = HeaderValue::from_str(ua.trim())
            .map_err(|err| StreamError::Http(format!("User-Agent tidak valid: {err}")))?;
        map.insert(USER_AGENT, val);
    }
    for (key, value) in extra_headers {
        let name = HeaderName::from_bytes(key.trim().as_bytes())
            .map_err(|err| StreamError::Http(format!("nama header tidak valid ({key}): {err}")))?;
        let val = HeaderValue::from_str(value.trim())
            .map_err(|err| StreamError::Http(format!("nilai header tidak valid ({key}): {err}")))?;
        map.insert(name, val);
    }
    Ok(map)
}

fn map_reqwest_err(err: reqwest::Error) -> StreamError {
    if err.is_timeout() {
        StreamError::Timeout
    } else {
        StreamError::Http(err.to_string())
    }
}

/// Mengekstrak teks `StreamTitle` dari blok metadata biner ICY (byte pertama = panjang / 16).
#[must_use]
pub fn parse_icy_metadata_block(block: &[u8]) -> Option<String> {
    let &len_units = block.first()?;
    let byte_len = usize::from(len_units) * 16;
    if byte_len == 0 {
        return None;
    }
    let slice = block.get(1..1 + byte_len)?;
    let trimmed = slice
        .iter()
        .copied()
        .take_while(|&b| b != 0)
        .collect::<Vec<u8>>();
    let text = String::from_utf8_lossy(&trimmed);
    parse_icy_stream_title(&text)
}

/// Mengurai `StreamTitle='Artis - Judul';StreamUrl='...';` menjadi string judul lagu.
#[must_use]
pub fn parse_icy_stream_title(raw: &str) -> Option<String> {
    let marker = "StreamTitle='";
    let start = raw.find(marker)? + marker.len();
    let rest = raw.get(start..)?;
    let end = rest.find("';").or_else(|| rest.rfind('\''))?;
    let title = rest.get(..end)?.trim();
    (!title.is_empty()).then(|| title.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_icy_binary_block_and_stream_title() {
        assert_eq!(parse_icy_metadata_block(&[0]), None);
        assert_eq!(parse_icy_metadata_block(&[]), None);

        let raw_meta = b"StreamTitle='Dewa 19 - Kangen';StreamUrl='';";
        let units = raw_meta.len().div_ceil(16);
        let mut block = Vec::with_capacity(1 + units * 16);
        block.push(u8::try_from(units).unwrap());
        block.extend_from_slice(raw_meta);
        block.resize(1 + units * 16, 0);

        assert_eq!(
            parse_icy_metadata_block(&block).as_deref(),
            Some("Dewa 19 - Kangen")
        );
        assert_eq!(
            parse_icy_stream_title("StreamTitle='Radio Jazz Indonesia';"),
            Some("Radio Jazz Indonesia".into())
        );
        assert_eq!(parse_icy_stream_title("StreamTitle='';"), None);
    }

    #[test]
    fn rejects_invalid_custom_headers_cleanly() {
        let bad = vec![("bad header\n".into(), "val".into())];
        assert!(build_headers(None, &bad).is_err());

        let good = vec![("X-Custom-Token".into(), "abc123".into())];
        let headers = build_headers(Some("CustomUA/1.0"), &good).unwrap();
        assert_eq!(headers.get(USER_AGENT).unwrap(), "CustomUA/1.0");
        assert_eq!(headers.get("x-custom-token").unwrap(), "abc123");
    }
}
