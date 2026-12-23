//! Model domain murni untuk audio player (Plan 08): metadata, antrian/shuffle/repeat deterministik,
//! dan equalizer grafis 10-band beserta builder string filter audio `libmpv` (`lavfi`).

use std::path::PathBuf;

pub use super::equalizer::*;
use super::playback::RepeatMode;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AudioMetadata {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub year: Option<u16>,
    pub duration_secs: u64,
    pub bitrate_kbps: u32,
    pub sample_rate_hz: u32,
    pub codec: String,
    pub cover_path: Option<PathBuf>,
}

impl AudioMetadata {
    #[must_use]
    pub fn tech_summary(&self) -> String {
        let mut parts = Vec::new();
        if !self.codec.is_empty() {
            parts.push(self.codec.to_ascii_uppercase());
        }
        if self.bitrate_kbps > 0 {
            parts.push(format!("{} kbps", self.bitrate_kbps));
        }
        if self.sample_rate_hz > 0 {
            let khz = f64::from(self.sample_rate_hz) / 1000.0;
            if (khz.fract()).abs() < 0.05 {
                parts.push(format!("{khz:.0} kHz"));
            } else {
                parts.push(format!("{khz:.1} kHz"));
            }
        }
        parts.join("  ")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueItem {
    pub id: i64,
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub duration_ms: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShuffleMode {
    #[default]
    Off,
    On,
}

#[derive(Debug, Clone)]
pub struct QueueState {
    items: Vec<QueueItem>,
    current_index: Option<usize>,
    shuffle: ShuffleMode,
    repeat: RepeatMode,
    shuffle_order: Vec<usize>,
    shuffle_pos: usize,
    rng_state: u64,
}

impl Default for QueueState {
    fn default() -> Self {
        Self::new(0x4D50_4C41_595F_4551)
    }
}

impl QueueState {
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self {
            items: Vec::new(),
            current_index: None,
            shuffle: ShuffleMode::Off,
            repeat: RepeatMode::Off,
            shuffle_order: Vec::new(),
            shuffle_pos: 0,
            rng_state: if seed == 0 { 1 } else { seed },
        }
    }

    #[must_use]
    pub fn items(&self) -> &[QueueItem] {
        &self.items
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    #[must_use]
    pub fn current_index(&self) -> Option<usize> {
        self.current_index
    }

    #[must_use]
    pub fn current(&self) -> Option<&QueueItem> {
        self.current_index.and_then(|i| self.items.get(i))
    }

    #[must_use]
    pub fn shuffle(&self) -> ShuffleMode {
        self.shuffle
    }

    #[must_use]
    pub fn repeat(&self) -> RepeatMode {
        self.repeat
    }

    pub fn replace_items(&mut self, items: Vec<QueueItem>, active_index: Option<usize>) {
        self.items = items;
        self.current_index = active_index.filter(|&i| i < self.items.len());
        self.rebuild_shuffle_order();
    }

    pub fn push(&mut self, item: QueueItem) {
        self.items.push(item);
        if self.current_index.is_none() {
            self.current_index = Some(0);
        }
        self.rebuild_shuffle_order();
    }

    pub fn set_current(&mut self, index: usize) -> Option<&QueueItem> {
        if index >= self.items.len() {
            return None;
        }
        self.current_index = Some(index);
        if let Some(pos) = self.shuffle_order.iter().position(|&i| i == index) {
            self.shuffle_pos = pos;
        }
        self.items.get(index)
    }

    pub fn remove(&mut self, index: usize) -> Option<QueueItem> {
        if index >= self.items.len() {
            return None;
        }
        let removed = self.items.remove(index);
        self.current_index = match self.current_index {
            None => None,
            Some(_) if self.items.is_empty() => None,
            Some(cur) if cur == index => Some(cur.min(self.items.len() - 1)),
            Some(cur) if index < cur => Some(cur - 1),
            Some(cur) => Some(cur),
        };
        self.rebuild_shuffle_order();
        Some(removed)
    }

    pub fn move_up(&mut self, index: usize) -> bool {
        if index == 0 || index >= self.items.len() {
            return false;
        }
        self.items.swap(index, index - 1);
        self.current_index = match self.current_index {
            Some(cur) if cur == index => Some(index - 1),
            Some(cur) if cur == index - 1 => Some(index),
            other => other,
        };
        self.rebuild_shuffle_order();
        true
    }

    pub fn move_down(&mut self, index: usize) -> bool {
        if index + 1 >= self.items.len() {
            return false;
        }
        self.items.swap(index, index + 1);
        self.current_index = match self.current_index {
            Some(cur) if cur == index => Some(index + 1),
            Some(cur) if cur == index + 1 => Some(index),
            other => other,
        };
        self.rebuild_shuffle_order();
        true
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.current_index = None;
        self.shuffle_order.clear();
        self.shuffle_pos = 0;
    }

    pub fn toggle_shuffle(&mut self) -> ShuffleMode {
        self.shuffle = match self.shuffle {
            ShuffleMode::Off => ShuffleMode::On,
            ShuffleMode::On => ShuffleMode::Off,
        };
        self.rebuild_shuffle_order();
        self.shuffle
    }

    pub fn cycle_repeat(&mut self) -> RepeatMode {
        self.repeat = match self.repeat {
            RepeatMode::Off => RepeatMode::Playlist,
            RepeatMode::Playlist => RepeatMode::Single,
            RepeatMode::Single => RepeatMode::Off,
        };
        self.repeat
    }

    pub fn next(&mut self, auto_advance: bool) -> Option<&QueueItem> {
        if self.items.is_empty() {
            return None;
        }
        if auto_advance && self.repeat == RepeatMode::Single {
            return self.current();
        }
        if self.shuffle == ShuffleMode::On {
            return self.next_shuffled();
        }
        let next_idx = match self.current_index {
            None => 0,
            Some(i) if i + 1 < self.items.len() => i + 1,
            Some(_) if self.repeat == RepeatMode::Playlist => 0,
            Some(_) => return None,
        };
        self.current_index = Some(next_idx);
        self.items.get(next_idx)
    }

    pub fn prev(&mut self) -> Option<&QueueItem> {
        if self.items.is_empty() {
            return None;
        }
        if self.shuffle == ShuffleMode::On {
            if self.shuffle_order.is_empty() {
                self.rebuild_shuffle_order();
            }
            if self.shuffle_pos > 0 {
                self.shuffle_pos -= 1;
            } else if self.repeat == RepeatMode::Playlist {
                self.shuffle_pos = self.shuffle_order.len() - 1;
            } else {
                return self.current();
            }
            let idx = self.shuffle_order[self.shuffle_pos];
            self.current_index = Some(idx);
            return self.items.get(idx);
        }
        let prev_idx = match self.current_index {
            None => 0,
            Some(0) if self.repeat == RepeatMode::Playlist => self.items.len() - 1,
            Some(0) => 0,
            Some(i) => i - 1,
        };
        self.current_index = Some(prev_idx);
        self.items.get(prev_idx)
    }

    fn next_shuffled(&mut self) -> Option<&QueueItem> {
        if self.shuffle_order.len() != self.items.len() {
            self.rebuild_shuffle_order();
        }
        if self.shuffle_pos + 1 < self.shuffle_order.len() {
            self.shuffle_pos += 1;
        } else if self.repeat == RepeatMode::Playlist {
            self.rebuild_shuffle_order();
            self.shuffle_pos = 0;
        } else {
            return None;
        }
        let idx = self.shuffle_order[self.shuffle_pos];
        self.current_index = Some(idx);
        self.items.get(idx)
    }

    fn rebuild_shuffle_order(&mut self) {
        self.shuffle_order = (0..self.items.len()).collect();
        self.shuffle_pos = 0;
        if self.shuffle != ShuffleMode::On || self.items.len() <= 1 {
            return;
        }
        // Fisher-Yates dengan LCG deterministik agar dapat diuji tanpa crate acak tambahan.
        for i in (1..self.shuffle_order.len()).rev() {
            let j = self.next_rand_usize(i + 1);
            self.shuffle_order.swap(i, j);
        }
        if let Some(cur) = self.current_index
            && let Some(pos) = self.shuffle_order.iter().position(|&v| v == cur)
        {
            self.shuffle_order.swap(0, pos);
        }
    }

    fn next_rand_usize(&mut self, bound: usize) -> usize {
        self.rng_state = self
            .rng_state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        usize::try_from((self.rng_state >> 32) % (bound as u64)).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn sample_item(id: i64, name: &str) -> QueueItem {
        QueueItem {
            id,
            path: PathBuf::from(format!("{name}.flac")),
            title: name.into(),
            artist: String::new(),
            duration_ms: 180_000,
        }
    }

    #[test]
    fn handles_queue_bounds_and_reorder() {
        let mut q = QueueState::new(42);
        assert!(q.next(false).is_none());
        assert!(q.prev().is_none());

        q.push(sample_item(1, "A"));
        assert_eq!(q.current_index(), Some(0));
        assert!(q.next(false).is_none());

        q.push(sample_item(2, "B"));
        q.push(sample_item(3, "C"));
        assert!(q.move_down(0));
        assert_eq!(q.current().unwrap().title, "A");
        assert_eq!(q.current_index(), Some(1));
        assert!(!q.move_down(2));
        assert!(q.move_up(2));
        assert_eq!(q.items()[1].title, "C");

        q.remove(1);
        assert_eq!(q.len(), 2);
        assert_eq!(q.current().unwrap().title, "A");
    }

    #[test]
    fn shuffle_visits_every_item_once_per_cycle() {
        let mut q = QueueState::new(12345);
        for i in 0..8 {
            q.push(sample_item(i, &format!("Track{i}")));
        }
        q.toggle_shuffle();
        let mut seen = HashSet::new();
        seen.insert(q.current().unwrap().id);
        while let Some(item) = q.next(false) {
            assert!(seen.insert(item.id), "duplikat pada siklus shuffle");
        }
        assert_eq!(seen.len(), 8);
    }

    #[test]
    fn repeat_single_and_playlist_behave_properly() {
        let mut q = QueueState::new(7);
        q.push(sample_item(1, "One"));
        q.push(sample_item(2, "Two"));
        assert_eq!(q.cycle_repeat(), RepeatMode::Playlist);
        assert_eq!(q.next(true).unwrap().id, 2);
        assert_eq!(q.next(true).unwrap().id, 1);

        assert_eq!(q.cycle_repeat(), RepeatMode::Single);
        assert_eq!(q.next(true).unwrap().id, 1);
        assert_eq!(q.next(false).unwrap().id, 2);
    }
}
