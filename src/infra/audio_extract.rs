//! Ekstraksi audio sementara ke PCM 16 kHz mono WAV untuk Whisper via FFmpeg (Plan 17).
//! Menggunakan guard RAII `TempAudioFile` agar file sementara selalu terhapus.

use std::{
    fs::{self, File},
    io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
    time::{SystemTime, UNIX_EPOCH},
};

pub const TRANSCRIPTION_CHUNK_SECS: u64 = 120;
pub const WAV_16K_MONO_BYTES_PER_SEC: u64 = 32_000;

pub struct WavChunk {
    pub file: TempAudioFile,
    pub offset_ms: u64,
    pub duration_ms: u64,
}

use super::ffmpeg::{
    FfmpegError, locate_ffmpeg_paths,
    runner::{RunOptions, run_ffmpeg},
};

pub struct TempAudioFile {
    path: PathBuf,
}

impl TempAudioFile {
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempAudioFile {
    fn drop(&mut self) {
        if self.path.exists()
            && let Err(err) = fs::remove_file(&self.path)
        {
            tracing::trace!(error = %err, path = %self.path.display(), "gagal menghapus WAV sementara");
        }
    }
}

/// Mengekstrak track audio dari `input_path` menjadi WAV PCM 16 kHz mono sementara.
pub fn extract_wav_16k_mono(
    input_path: &Path,
    audio_track_index: Option<u32>,
    cancel: Arc<AtomicBool>,
    custom_ffmpeg_dir: Option<&Path>,
) -> Result<TempAudioFile, FfmpegError> {
    let paths = locate_ffmpeg_paths(custom_ffmpeg_dir)?;
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let temp_dir = std::env::temp_dir();
    let final_path = temp_dir.join(format!("mplay_sub_{nonce}.wav"));
    let part_path = temp_dir.join(format!("mplay_sub_{nonce}.wav.part"));

    let mut args = vec![
        "-hide_banner".into(),
        "-nostats".into(),
        "-progress".into(),
        "pipe:1".into(),
        "-y".into(),
        "-i".into(),
        input_path.to_string_lossy().into_owned(),
    ];
    if let Some(idx) = audio_track_index {
        args.push("-map".into());
        args.push(format!("0:a:{idx}"));
    }
    args.extend([
        "-vn".into(),
        "-ac".into(),
        "1".into(),
        "-ar".into(),
        "16000".into(),
        "-c:a".into(),
        "pcm_s16le".into(),
        "-f".into(),
        "wav".into(),
        part_path.to_string_lossy().into_owned(),
    ]);

    run_ffmpeg(
        RunOptions {
            ffmpeg_path: &paths.ffmpeg,
            args: &args,
            part_path: &part_path,
            final_path: &final_path,
            cancel,
            low_priority: true,
        },
        |_| {},
    )?;

    Ok(TempAudioFile { path: final_path })
}

/// Memecah berkas WAV PCM 16 kHz mono menjadi potongan per `chunk_secs` (bila melebihi batas tersebut).
/// Mengembalikan `Vec::new()` bila durasi WAV <= `chunk_secs` sehingga file sumber dapat langsung dipakai.
pub fn split_wav_16k_mono_chunks(wav_path: &Path, chunk_secs: u64) -> io::Result<Vec<WavChunk>> {
    if chunk_secs == 0 {
        return Ok(Vec::new());
    }
    let mut reader = BufReader::new(File::open(wav_path)?);
    let (data_offset, data_len) = locate_wav_data_chunk(&mut reader)?;
    let chunk_bytes = chunk_secs.saturating_mul(WAV_16K_MONO_BYTES_PER_SEC);
    if data_len <= chunk_bytes || chunk_bytes == 0 {
        return Ok(Vec::new());
    }

    reader.seek(SeekFrom::Start(data_offset))?;
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let temp_dir = std::env::temp_dir();
    let mut chunks = Vec::new();
    let mut copied = 0u64;
    let mut idx = 0u64;

    while copied < data_len {
        let remain = data_len - copied;
        let slice_len = (remain.min(chunk_bytes)) & !1;
        if slice_len == 0 {
            break;
        }
        let path = temp_dir.join(format!("mplay_sub_chunk_{nonce}_{idx}.wav"));
        let guard = TempAudioFile { path: path.clone() };
        let mut writer = BufWriter::new(File::create(&path)?);
        let len_u32 = u32::try_from(slice_len)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "chunk WAV terlalu besar"))?;
        write_pcm_wav_header(&mut writer, len_u32)?;
        io::copy(&mut (&mut reader).take(slice_len), &mut writer)?;
        writer.flush()?;

        chunks.push(WavChunk {
            file: guard,
            offset_ms: idx.saturating_mul(chunk_secs).saturating_mul(1_000),
            duration_ms: (slice_len * 1_000) / WAV_16K_MONO_BYTES_PER_SEC,
        });
        copied += slice_len;
        idx += 1;
    }
    Ok(chunks)
}

fn locate_wav_data_chunk<R: Read + Seek>(r: &mut R) -> io::Result<(u64, u64)> {
    let mut riff = [0u8; 12];
    r.read_exact(&mut riff)?;
    if &riff[0..4] != b"RIFF" || &riff[8..12] != b"WAVE" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "bukan RIFF/WAVE",
        ));
    }
    loop {
        let mut hdr = [0u8; 8];
        if r.read_exact(&mut hdr).is_err() {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "chunk data tidak ditemukan",
            ));
        }
        let size = u64::from(u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]));
        if &hdr[0..4] == b"data" {
            let offset = r.stream_position()?;
            return Ok((offset, size));
        }
        let skip = i64::try_from(size + (size % 2)).unwrap_or(i64::MAX);
        r.seek(SeekFrom::Current(skip))?;
    }
}

fn write_pcm_wav_header<W: Write>(w: &mut W, data_len: u32) -> io::Result<()> {
    let riff_size = data_len.saturating_add(36);
    w.write_all(b"RIFF")?;
    w.write_all(&riff_size.to_le_bytes())?;
    w.write_all(b"WAVEfmt ")?;
    w.write_all(&16u32.to_le_bytes())?;
    w.write_all(&1u16.to_le_bytes())?;
    w.write_all(&1u16.to_le_bytes())?;
    w.write_all(&16_000u32.to_le_bytes())?;
    w.write_all(&32_000u32.to_le_bytes())?;
    w.write_all(&2u16.to_le_bytes())?;
    w.write_all(&16u16.to_le_bytes())?;
    w.write_all(b"data")?;
    w.write_all(&data_len.to_le_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temp_audio_file_is_removed_on_drop() {
        let p = std::env::temp_dir().join(format!("mplay_raii_{}.wav", std::process::id()));
        fs::write(&p, b"wav").unwrap();
        assert!(p.is_file());
        {
            let _guard = TempAudioFile { path: p.clone() };
        }
        assert!(!p.exists());
    }

    #[test]
    fn extracts_real_wav_16k_mono_and_cleans_up_on_drop() {
        let Ok(paths) = locate_ffmpeg_paths(None) else {
            return;
        };
        let dir = std::env::temp_dir().join(format!("mplay_extract_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let src = dir.join("tone.mkv");
        let status = std::process::Command::new(&paths.ffmpeg)
            .args([
                "-hide_banner",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=1",
                "-c:a",
                "aac",
            ])
            .arg(&src)
            .status()
            .unwrap();
        assert!(status.success());

        let wav_path = {
            let wav =
                extract_wav_16k_mono(&src, None, Arc::new(AtomicBool::new(false)), None).unwrap();
            assert!(wav.path().is_file());
            let probe =
                super::super::ffmpeg::probe::probe_media(&paths.ffprobe, wav.path(), None).unwrap();
            assert_eq!(probe.streams.len(), 1);
            assert_eq!(probe.streams[0].codec_name, "pcm_s16le");
            wav.path().to_path_buf()
        };
        assert!(!wav_path.exists(), "WAV sementara harus terhapus saat drop");

        let canceled = extract_wav_16k_mono(&src, None, Arc::new(AtomicBool::new(true)), None);
        assert!(matches!(canceled, Err(FfmpegError::Canceled)));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn splits_long_pcm_wav_into_two_minute_chunks_and_cleans_on_drop() {
        let dir = std::env::temp_dir().join(format!("mplay_split_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let src = dir.join("long.wav");
        // 250 detik PCM 16 kHz mono = 8.000.000 byte data.
        let total_bytes = 250 * 32_000usize;
        {
            let mut f = BufWriter::new(File::create(&src).unwrap());
            write_pcm_wav_header(&mut f, total_bytes as u32).unwrap();
            f.write_all(&vec![0u8; total_bytes]).unwrap();
        }
        let chunk_paths: Vec<PathBuf> = {
            let chunks = split_wav_16k_mono_chunks(&src, TRANSCRIPTION_CHUNK_SECS).unwrap();
            assert_eq!(chunks.len(), 3);
            assert_eq!(chunks[0].offset_ms, 0);
            assert_eq!(chunks[0].duration_ms, 120_000);
            assert_eq!(chunks[1].offset_ms, 120_000);
            assert_eq!(chunks[1].duration_ms, 120_000);
            assert_eq!(chunks[2].offset_ms, 240_000);
            assert_eq!(chunks[2].duration_ms, 10_000);
            assert!(chunks.iter().all(|c| c.file.path().is_file()));
            chunks.iter().map(|c| c.file.path().to_path_buf()).collect()
        };
        assert!(chunk_paths.iter().all(|p| !p.exists()));
        let _ = fs::remove_dir_all(&dir);
    }
}
