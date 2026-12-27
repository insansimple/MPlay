//! Analisis amplop energi suara, penguatan adaptif, pemotongan cue hening, dan deteksi hening PCM WAV untuk Whisper.

use std::{
    fs::File,
    io::{BufReader, Read, Seek, SeekFrom},
    path::Path,
};

use crate::domain::subtitle::SubtitleCue;

const ENVELOPE_STEP_MS: u64 = 50;
const ENVELOPE_SAMPLES_PER_BIN: usize = 800; // 50 ms pada PCM 16 kHz mono
const SOFT_LIMITER_KNEE: f64 = 28_000.0;
const SOFT_LIMITER_HEADROOM: f64 = 4_760.0;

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
        for chunk in buf[..pairs * 2].as_chunks::<2>().0 {
            let s = i32::from(i16::from_le_bytes(*chunk));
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

/// Amplop energi bicara per 50 ms pada WAV PCM 16 kHz mono untuk deteksi jeda,
/// penguatan otomatis dialog pelan, serta pemangkasan jeda hening pada cue subtitle.
#[derive(Debug, Clone)]
pub struct SpeechEnvelope {
    pub bins_db: Vec<f32>,
    pub threshold_db: f32,
    pub auto_gain_db: f32,
}

impl SpeechEnvelope {
    #[must_use]
    pub fn from_wav(wav_path: &Path) -> Option<Self> {
        let mut reader = BufReader::new(File::open(wav_path).ok()?);
        let data_len = seek_wav_data_start(&mut reader)?;
        let bins_db = read_rms_bins(&mut reader, data_len)?;
        if bins_db.is_empty() {
            return None;
        }
        let mut sorted = bins_db.clone();
        sorted.sort_by(f32::total_cmp);
        let p20 = sorted[(sorted.len() * 20) / 100];
        let p85 = sorted[(sorted.len() * 85) / 100];
        let threshold_db = if p85 - p20 < 3.0 {
            -48.0
        } else {
            (p20 + 6.5).clamp(-42.0, -24.0)
        };
        let auto_gain_db = (-15.0 - p85).clamp(0.0, 10.0);
        Some(Self {
            bins_db,
            threshold_db,
            auto_gain_db,
        })
    }

    /// Memperkuat dialog pelan hanya pada jendela aktif bicara (noise-gated + soft-limiter)
    /// agar jeda hening antar-kalimat tidak ikut diperkuat menjadi noise palsu bagi Whisper.
    pub fn apply_gain_to_wav(&self, wav_path: &Path) {
        if self.auto_gain_db <= 0.5 || self.bins_db.is_empty() {
            return;
        }
        let target_gain = 10.0_f64.powf(f64::from(self.auto_gain_db) / 20.0);
        let Ok(mut bytes) = std::fs::read(wav_path) else {
            return;
        };
        let Some(data_offset) = find_wav_data_offset(&bytes) else {
            return;
        };
        let gate_db = self.threshold_db - 2.0;
        let mut active = vec![false; self.bins_db.len()];
        for (i, &db) in self.bins_db.iter().enumerate() {
            if db >= gate_db {
                for j in i.saturating_sub(2)..=(i + 2).min(active.len() - 1) {
                    active[j] = true;
                }
            }
        }
        for (sample_idx, pair) in bytes[data_offset..]
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .enumerate()
        {
            let bin = (sample_idx / ENVELOPE_SAMPLES_PER_BIN).min(active.len() - 1);
            let gain = if active[bin] { target_gain } else { 1.0 };
            let s = f64::from(i16::from_le_bytes([pair[0], pair[1]]));
            let mut v = s * gain;
            if v.abs() > SOFT_LIMITER_KNEE {
                let sign = if v >= 0.0 { 1.0 } else { -1.0 };
                let excess = (v.abs() - SOFT_LIMITER_KNEE) / SOFT_LIMITER_HEADROOM;
                v = sign * (SOFT_LIMITER_KNEE + SOFT_LIMITER_HEADROOM * excess.tanh());
            }
            let clamped = v.round().clamp(-32_767.0, 32_767.0) as i16;
            pair.copy_from_slice(&clamped.to_le_bytes());
        }
        let _ = std::fs::write(wav_path, &bytes);
    }

    /// Mencari titik jeda paling hening (jendela 200 ms) di sekitar `target_ms`.
    #[must_use]
    pub fn find_quiet_split_ms(
        &self,
        target_ms: u64,
        before_ms: u64,
        after_ms: u64,
    ) -> Option<u64> {
        let target_bin = (target_ms / ENVELOPE_STEP_MS) as usize;
        if target_bin + 4 >= self.bins_db.len() {
            return None;
        }
        let start_bin = (target_ms.saturating_sub(before_ms) / ENVELOPE_STEP_MS) as usize;
        let end_bin = ((target_ms + after_ms) / ENVELOPE_STEP_MS)
            .min((self.bins_db.len().saturating_sub(4)) as u64) as usize;
        if end_bin <= start_bin {
            return None;
        }
        let target_avg = window_avg_db(&self.bins_db, target_bin);
        let mut best_bin = target_bin;
        let mut best_avg = target_avg;
        for b in start_bin..=end_bin {
            let avg = window_avg_db(&self.bins_db, b);
            if avg < best_avg {
                best_avg = avg;
                best_bin = b;
            }
        }
        if best_avg + 1.0 < target_avg {
            Some((best_bin as u64 + 2) * ENVELOPE_STEP_MS)
        } else {
            None
        }
    }

    /// Memangkas jeda hening di awal/akhir tiap cue agar subtitle tidak menggantung saat tanpa dialog.
    #[must_use]
    pub fn trim_cues(&self, cues: Vec<SubtitleCue>) -> Vec<SubtitleCue> {
        let total_ms = (self.bins_db.len() as u64) * ENVELOPE_STEP_MS;
        let mut out = Vec::with_capacity(cues.len());
        let mut prev_end = 0u64;
        for mut cue in cues {
            if cue.start_ms >= total_ms || cue.end_ms <= cue.start_ms {
                if cue.start_ms < prev_end {
                    cue.start_ms = prev_end;
                }
                if cue.end_ms > cue.start_ms {
                    prev_end = cue.end_ms;
                    out.push(cue);
                }
                continue;
            }
            let b0 = (cue.start_ms / ENVELOPE_STEP_MS) as usize;
            let b1 = cue
                .end_ms
                .div_ceil(ENVELOPE_STEP_MS)
                .min(self.bins_db.len() as u64) as usize;
            let active: Vec<usize> = (b0..b1)
                .filter(|&i| self.bins_db[i] >= self.threshold_db)
                .collect();
            if active.len() < 3 {
                continue;
            }
            let (first_b, last_b) = pick_main_speech_cluster(&active);
            let ns = cue
                .start_ms
                .max(((first_b as u64) * ENVELOPE_STEP_MS).saturating_sub(200))
                .max(prev_end);
            let ne = cue.end_ms.min((last_b as u64 + 1) * ENVELOPE_STEP_MS + 250);
            if ne <= ns {
                continue;
            }
            cue.start_ms = ns;
            cue.end_ms = ne;
            prev_end = ne;
            out.push(cue);
        }
        out
    }
}

fn read_rms_bins<R: Read>(r: &mut R, data_len: u64) -> Option<Vec<f32>> {
    let mut raw = vec![0u8; usize::try_from(data_len).ok()?];
    r.read_exact(&mut raw).ok()?;
    let chunk_bytes = ENVELOPE_SAMPLES_PER_BIN * 2;
    let mut bins = Vec::with_capacity(raw.len() / chunk_bytes + 1);
    for chunk in raw.chunks(chunk_bytes) {
        if chunk.len() < chunk_bytes / 2 {
            break;
        }
        let pairs = chunk.len() / 2;
        let mut sum_sq = 0.0_f64;
        for b in chunk[..pairs * 2].as_chunks::<2>().0 {
            let s = f64::from(i16::from_le_bytes([b[0], b[1]]));
            sum_sq += s * s;
        }
        let rms = (sum_sq / (pairs as f64)).sqrt();
        let db = 20.0 * (rms.max(1e-6) / 32_768.0).log10();
        bins.push(db as f32);
    }
    Some(bins)
}

fn find_wav_data_offset(bytes: &[u8]) -> Option<usize> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut pos = 12usize;
    while pos + 8 <= bytes.len() {
        let size = u32::from_le_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        if &bytes[pos..pos + 4] == b"data" {
            return Some(pos + 8);
        }
        pos = pos.saturating_add(8).saturating_add(size + (size % 2));
    }
    None
}

fn window_avg_db(bins: &[f32], start: usize) -> f32 {
    let end = (start + 4).min(bins.len());
    let slice = &bins[start..end];
    slice.iter().sum::<f32>() / (slice.len().max(1) as f32)
}

fn pick_main_speech_cluster(active: &[usize]) -> (usize, usize) {
    let max_gap_bins = 40; // 2,0 detik hening memutus klaster ucapan
    let mut best = (active[0], active[0], 0usize);
    let mut cur_start = active[0];
    let mut cur_end = active[0];
    let mut cur_count = 1usize;
    for &b in &active[1..] {
        if b - cur_end <= max_gap_bins {
            cur_end = b;
            cur_count += 1;
        } else {
            if cur_count > best.2 {
                best = (cur_start, cur_end, cur_count);
            }
            cur_start = b;
            cur_end = b;
            cur_count = 1;
        }
    }
    if cur_count > best.2 {
        (cur_start, cur_end)
    } else {
        (best.0, best.1)
    }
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

        let env_wav = dir.join("env.wav");
        let mut samples = vec![10i16; 16_000 * 14]; // 14 detik hening
        for s in &mut samples[16_000 * 2..16_000 * 4] {
            *s = 3_000; // ucapan hanya di 2..4 detik
        }
        write_test_wav(&env_wav, &samples);
        let env = SpeechEnvelope::from_wav(&env_wav).unwrap();
        assert!(env.auto_gain_db > 5.0);
        let trimmed = env.trim_cues(vec![
            SubtitleCue {
                index: 1,
                start_ms: 0,
                end_ms: 1_500,
                text: "me".into(),
            },
            SubtitleCue {
                index: 2,
                start_ms: 1_000,
                end_ms: 13_000,
                text: "Halo".into(),
            },
        ]);
        assert_eq!(trimmed.len(), 1);
        assert!(trimmed[0].start_ms >= 1_800);
        assert!(trimmed[0].end_ms <= 4_300);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
