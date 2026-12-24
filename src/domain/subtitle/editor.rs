//! Operasi editor segmen subtitle (Plan 16): edit teks/waktu, split, merge, offset global, re-index.

use super::{SubtitleCue, SubtitleError};

pub fn reindex_cues(cues: &mut [SubtitleCue]) {
    for (i, cue) in cues.iter_mut().enumerate() {
        cue.index = i + 1;
    }
}

pub fn update_cue_text(
    cues: &mut [SubtitleCue],
    idx: usize,
    new_text: String,
) -> Result<(), SubtitleError> {
    let cue = cues.get_mut(idx).ok_or(SubtitleError::InvalidIndex(idx))?;
    cue.text = new_text;
    Ok(())
}

pub fn update_cue_time(
    cues: &mut [SubtitleCue],
    idx: usize,
    start_ms: u64,
    end_ms: u64,
) -> Result<(), SubtitleError> {
    if start_ms >= end_ms {
        return Err(SubtitleError::InvalidRange {
            index: idx + 1,
            start_ms,
            end_ms,
        });
    }
    let cue = cues.get_mut(idx).ok_or(SubtitleError::InvalidIndex(idx))?;
    cue.start_ms = start_ms;
    cue.end_ms = end_ms;
    Ok(())
}

/// Memecah satu segmen pada `split_ms` dan posisi karakter UTF-8 `char_pos`.
pub fn split_cue(
    cues: &mut Vec<SubtitleCue>,
    idx: usize,
    split_ms: u64,
    char_pos: usize,
) -> Result<(), SubtitleError> {
    let cue = cues.get(idx).ok_or(SubtitleError::InvalidIndex(idx))?;
    if split_ms <= cue.start_ms || split_ms >= cue.end_ms {
        return Err(SubtitleError::InvalidEdit(
            "waktu split harus berada di antara start dan end segmen".into(),
        ));
    }
    let chars: Vec<char> = cue.text.chars().collect();
    if char_pos == 0 || char_pos >= chars.len() {
        return Err(SubtitleError::InvalidEdit(
            "posisi karakter split harus berada di tengah teks".into(),
        ));
    }
    let first_text: String = chars[..char_pos].iter().collect();
    let second_text: String = chars[char_pos..].iter().collect();
    let end_ms = cue.end_ms;
    let start_ms = cue.start_ms;

    cues[idx] = SubtitleCue {
        index: idx + 1,
        start_ms,
        end_ms: split_ms,
        text: first_text.trim_end().to_string(),
    };
    cues.insert(
        idx + 1,
        SubtitleCue {
            index: idx + 2,
            start_ms: split_ms,
            end_ms,
            text: second_text.trim_start().to_string(),
        },
    );
    reindex_cues(cues);
    Ok(())
}

/// Menggabungkan segmen `idx` dan `idx + 1` menjadi satu segmen.
pub fn merge_next_cue(cues: &mut Vec<SubtitleCue>, idx: usize) -> Result<(), SubtitleError> {
    if idx + 1 >= cues.len() {
        return Err(SubtitleError::InvalidIndex(idx + 1));
    }
    let next = cues.remove(idx + 1);
    let cur = &mut cues[idx];
    cur.end_ms = cur.end_ms.max(next.end_ms);
    if !next.text.trim().is_empty() {
        if !cur.text.trim().is_empty() {
            cur.text.push(' ');
        }
        cur.text.push_str(next.text.trim());
    }
    reindex_cues(cues);
    Ok(())
}

/// Menggeser seluruh timestamp sebesar `delta_ms` dengan batas minimum `0 ms`.
pub fn shift_all_cues(cues: &mut [SubtitleCue], delta_ms: i64) {
    for cue in cues.iter_mut() {
        cue.start_ms = shift_ms(cue.start_ms, delta_ms);
        cue.end_ms = shift_ms(cue.end_ms, delta_ms).max(cue.start_ms.saturating_add(1));
    }
}

fn shift_ms(ms: u64, delta_ms: i64) -> u64 {
    if delta_ms >= 0 {
        ms.saturating_add(delta_ms.unsigned_abs())
    } else {
        ms.saturating_sub(delta_ms.unsigned_abs())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_merges_shifts_and_reindexes_cues() {
        let mut cues = vec![
            SubtitleCue {
                index: 9,
                start_ms: 1_000,
                end_ms: 5_000,
                text: "Halo semua".into(),
            },
            SubtitleCue {
                index: 12,
                start_ms: 5_500,
                end_ms: 8_000,
                text: "Selamat datang".into(),
            },
        ];

        assert!(split_cue(&mut cues, 0, 1_000, 4).is_err());
        assert!(split_cue(&mut cues, 0, 3_000, 0).is_err());
        split_cue(&mut cues, 0, 3_000, 5).unwrap();
        assert_eq!(cues.len(), 3);
        assert_eq!(cues[0].text, "Halo");
        assert_eq!(cues[1].text, "semua");
        assert_eq!(cues[2].index, 3);

        assert!(merge_next_cue(&mut cues, 2).is_err());
        merge_next_cue(&mut cues, 0).unwrap();
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].text, "Halo semua");
        assert_eq!(cues[0].end_ms, 5_000);

        shift_all_cues(&mut cues, -2_000);
        assert_eq!(cues[0].start_ms, 0);
        assert_eq!(cues[0].end_ms, 3_000);
        assert_eq!(cues[1].start_ms, 3_500);
    }
}
