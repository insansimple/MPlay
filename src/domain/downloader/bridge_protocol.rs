//! Protokol komunikasi JSON & framing 4-byte Native Messaging antara ekstensi Chrome dan MPlay.

use std::io::{Read, Write};

use serde::{Deserialize, Serialize};

use super::task::DownloadError;

pub const NATIVE_HOST_NAME: &str = "com.mplay.downloader";
pub const DEFAULT_EXTENSION_ID: &str = "ppjifkmfcpccmklleapkmgkjddnjnlkj";
pub const DEFAULT_BRIDGE_PORT: u16 = 47831;
pub const MAX_NATIVE_MESSAGE_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BridgeAction {
    Ping,
    EnqueueDownload,
    PlayStream,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BridgeDownloadPayload {
    pub url: String,
    pub title: String,
    pub filename: Option<String>,
    pub referer: Option<String>,
    pub user_agent: Option<String>,
    pub origin: Option<String>,
    pub cookie_header: Option<String>,
    pub quality: Option<String>,
    pub auto_start: bool,
    pub source_tag: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeRequest {
    pub action: BridgeAction,
    #[serde(default)]
    pub payload: Option<BridgeDownloadPayload>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeResponse {
    pub ok: bool,
    pub app_version: String,
    pub active_count: usize,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Konfigurasi Download Manager & integrasi ekstensi Chrome yang disimpan di `AppSettings`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DownloaderSettings {
    pub default_dir: Option<String>,
    pub max_concurrent: u8,
    pub segments_per_file: u8,
    pub speed_limit_kbps: u32,
    pub bridge_enabled: bool,
    pub bridge_port: u16,
    pub bridge_token: String,
    pub extension_id: String,
}

impl Default for DownloaderSettings {
    fn default() -> Self {
        Self {
            default_dir: None,
            max_concurrent: 3,
            segments_per_file: super::segment_planner::DEFAULT_SEGMENTS,
            speed_limit_kbps: 0,
            bridge_enabled: true,
            bridge_port: DEFAULT_BRIDGE_PORT,
            bridge_token: default_bridge_token(),
            extension_id: DEFAULT_EXTENSION_ID.into(),
        }
    }
}

#[must_use]
pub fn default_bridge_token() -> String {
    "mplay-chrome-local-token".into()
}

/// Menulis pesan Chrome Native Messaging berawalan panjang `u32` little-endian.
pub fn encode_native_message<W: Write>(
    writer: &mut W,
    json_bytes: &[u8],
) -> Result<(), DownloadError> {
    if json_bytes.len() > MAX_NATIVE_MESSAGE_BYTES {
        return Err(DownloadError::Bridge(
            "ukuran pesan melebihi batas 1 MiB".into(),
        ));
    }
    let len = u32::try_from(json_bytes.len())
        .map_err(|_| DownloadError::Bridge("panjang pesan melebihi u32".into()))?;
    writer
        .write_all(&len.to_le_bytes())
        .and_then(|()| writer.write_all(json_bytes))
        .and_then(|()| writer.flush())
        .map_err(|err| DownloadError::Bridge(err.to_string()))
}

/// Membaca satu pesan Chrome Native Messaging dari `reader`. `Ok(None)` menandakan EOF bersih.
pub fn decode_native_message<R: Read>(reader: &mut R) -> Result<Option<Vec<u8>>, DownloadError> {
    let mut len_buf = [0u8; 4];
    match reader.read_exact(&mut len_buf) {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(err) => return Err(DownloadError::Bridge(err.to_string())),
    }
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > MAX_NATIVE_MESSAGE_BYTES {
        return Err(DownloadError::Bridge(format!(
            "panjang framing Native Messaging tidak wajar: {len} byte"
        )));
    }
    let mut payload = vec![0u8; len];
    reader
        .read_exact(&mut payload)
        .map_err(|err| DownloadError::Bridge(err.to_string()))?;
    Ok(Some(payload))
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    #[test]
    fn encodes_and_decodes_native_messaging_frames() {
        let req = BridgeRequest {
            action: BridgeAction::EnqueueDownload,
            payload: Some(BridgeDownloadPayload {
                url: "https://cdn.example.com/film.mp4".into(),
                title: "Film Uji".into(),
                auto_start: true,
                ..Default::default()
            }),
        };
        let bytes = serde_json::to_vec(&req).unwrap();
        let mut wire = Vec::new();
        encode_native_message(&mut wire, &bytes).unwrap();

        let mut cursor = Cursor::new(wire);
        let decoded = decode_native_message(&mut cursor).unwrap().unwrap();
        let parsed: BridgeRequest = serde_json::from_slice(&decoded).unwrap();
        assert_eq!(parsed, req);
        assert_eq!(decode_native_message(&mut cursor).unwrap(), None);
    }

    #[test]
    fn rejects_oversized_or_zero_native_frames() {
        let mut zero = Cursor::new([0u8; 4]);
        assert!(decode_native_message(&mut zero).is_err());
        let huge = (MAX_NATIVE_MESSAGE_BYTES as u32 + 1).to_le_bytes();
        let mut cursor = Cursor::new(huge);
        assert!(decode_native_message(&mut cursor).is_err());
    }
}
