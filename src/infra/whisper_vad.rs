//! Silero VAD (`ggml-silero-v6.2.0.bin`) dan deteksi hening cepat PCM WAV untuk Whisper.

use std::{
    fs::File,
    io::{BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};

use crate::domain::subtitle::model_catalog::WhisperModelSpec;

use super::model_manager::download_model;

pub const SILERO_VAD_FILE: &str = "ggml-silero-v6.2.0.bin";
pub const SILERO_VAD_SPEC: WhisperModelSpec = WhisperModelSpec {
    id: "silero-vad-v6",
    display_name: "Silero VAD v6.2.0",
    file_name: SILERO_VAD_FILE,
    approx_size_mb: 1,
    min_ram_mb: 64,
    sha256_hint: "2aa269b785eeb53a82983a20501ddf7c1d9c48e33ab63a41391ac6c9f7fb6987",
    download_url: "https://huggingface.co/ggml-org/whisper-vad/resolve/main/ggml-silero-v6.2.0.bin",
    quantized: false,
};

/// Mencari model Silero VAD yang sudah terpasang lokal di `models_dir`.
#[must_use]
pub fn locate_silero_vad(models_dir: &Path) -> Option<PathBuf> {
    for name in [SILERO_VAD_FILE, "ggml-silero-v5.1.2.bin"] {
        let p = models_dir.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

/// Memastikan model Silero VAD (~885 KB) tersedia; mengunduh otomatis jika belum ada.
/// Gagal jaringan tidak memblokir transkripsi (kembali `None` agar tetap berjalan tanpa `--vad`).
pub fn ensure_silero_vad(models_dir: &Path, cancel: Arc<AtomicBool>) -> Option<PathBuf> {
    if let Some(existing) = locate_silero_vad(models_dir) {
        return Some(existing);
    }
    match download_model(&SILERO_VAD_SPEC, models_dir, cancel, |_, _| {}) {
        Ok((path, _)) => Some(path),
        Err(err) => {
            tracing::warn!(error = %err, "gagal mengunduh Silero VAD otomatis; lanjut tanpa --vad");
            None
        }
    }
}

/// Pemeriksaan cepat energi audio PCM 16-bit WAV: mengembalikan `true` jika seluruh segmen
/// hampir hening total (puncak < -45 dBFS & RMS sangat rendah) sehingga bisa langsung dilewati.
#[must_use]
pub fn is_pcm_wav_silent(wav_path: &Path) -> bool {
    let Ok(file) = File::open(wav_path) else {
        return false;
    };
    let mut reader = BufReader::new(file);
    let Some(data_len) = seek_wav_data_start(&mut reader) else {
        return false;
    };
    if data_len < 32 {
        return true;
    }

    let mut buf = [0u8; 16_384];
    let mut remain = data_len;
    let mut max_abs: i32 = 0;
    let mut sum_sq: f64 = 0.0;
    let mut sample_count: u64 = 0;

    while remain > 0 {
        let to_read = usize::try_from(remain).unwrap_or(buf.len()).min(buf.len());
        let Ok(n) = reader.read(&mut buf[..to_read]) else {
            return false;
        };
        if n < 2 {
            break;
        }
        let pairs = n / 2;
        for chunk in buf[..pairs * 2].chunks_exact(2) {
            let s = i32::from(i16::from_le_bytes([chunk[0], chunk[1]]));
            let abs = s.abs();
            if abs > max_abs {
                max_abs = abs;
            }
            // Threshold puncak & RMS cepat untuk menyaring silence murni tanpa membuang bisikan.
            if abs > 220 {
                return false;
            }
            sum_sq += f64::from(s) * f64::from(s);
            sample_count += 1;
        }
        remain -= (pairs * 2) as u64;
    }
    if sample_count == 0 {
        return true;
    }
    let rms = (sum_sq / (sample_count as f64)).sqrt();
    max_abs < 220 && rms < 45.0
}

fn seek_wav_data_start<R: Read + Seek>(r: &mut R) -> Option<u64> {
    let mut riff = [0u8; 12];
    r.read_exact(&mut riff).ok()?;
    if &riff[0..4] != b"RIFF" || &riff[8..12] != b"WAVE" {
        return None;
    }
    loop {
        let mut hdr = [0u8; 8];
        r.read_exact(&mut hdr).ok()?;
        let size = u64::from(u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]));
        if &hdr[0..4] == b"data" {
            return Some(size);
        }
        let skip = i64::try_from(size + (size % 2)).unwrap_or(i64::MAX);
        r.seek(SeekFrom::Current(skip)).ok()?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write_test_wav(path: &Path, samples: &[i16]) {
        let data_len = (samples.len() * 2) as u32;
        let mut f = File::create(path).unwrap();
        f.write_all(b"RIFF").unwrap();
        f.write_all(&(data_len + 36).to_le_bytes()).unwrap();
        f.write_all(b"WAVEfmt ").unwrap();
        f.write_all(&16u32.to_le_bytes()).unwrap();
        f.write_all(&1u16.to_le_bytes()).unwrap();
        f.write_all(&1u16.to_le_bytes()).unwrap();
        f.write_all(&16_000u32.to_le_bytes()).unwrap();
        f.write_all(&32_000u32.to_le_bytes()).unwrap();
        f.write_all(&2u16.to_le_bytes()).unwrap();
        f.write_all(&16u16.to_le_bytes()).unwrap();
        f.write_all(b"data").unwrap();
        f.write_all(&data_len.to_le_bytes()).unwrap();
        for &s in samples {
            f.write_all(&s.to_le_bytes()).unwrap();
        }
    }

    #[test]
    fn detects_silent_and_non_silent_pcm_wavs() {
        let dir = std::env::temp_dir().join(format!("mplay_vad_rms_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let silent = dir.join("silent.wav");
        write_test_wav(&silent, &[10i16; 1_600]);
        assert!(is_pcm_wav_silent(&silent));

        let voiced = dir.join("voiced.wav");
        write_test_wav(&voiced, &[2_500i16; 1_600]);
        assert!(!is_pcm_wav_silent(&voiced));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
