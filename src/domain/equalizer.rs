//! Model domain murni equalizer grafis 10-band beserta builder string filter audio `libmpv` (`lavfi`).

pub const EQ_BAND_COUNT: usize = 10;
pub const EQ_FREQUENCIES: [u32; EQ_BAND_COUNT] =
    [31, 62, 125, 250, 500, 1_000, 2_000, 4_000, 8_000, 16_000];
pub const EQ_FREQ_LABELS: [&str; EQ_BAND_COUNT] = [
    "31", "62", "125", "250", "500", "1k", "2k", "4k", "8k", "16k",
];
pub const EQ_MIN_DB: f64 = -12.0;
pub const EQ_MAX_DB: f64 = 12.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EqualizerPreset {
    #[default]
    Flat,
    Rock,
    Pop,
    Jazz,
    Classic,
    Vocal,
    BassBoost,
    Custom,
}

impl EqualizerPreset {
    pub const ALL: [Self; 7] = [
        Self::Flat,
        Self::Rock,
        Self::Pop,
        Self::Jazz,
        Self::Classic,
        Self::Vocal,
        Self::BassBoost,
    ];

    #[must_use]
    pub const fn label_id(self) -> &'static str {
        match self {
            Self::Flat => "Datar",
            Self::Rock => "Rock",
            Self::Pop => "Pop",
            Self::Jazz => "Jazz",
            Self::Classic => "Klasik",
            Self::Vocal => "Vokal",
            Self::BassBoost => "Bass Boost",
            Self::Custom => "Kustom",
        }
    }

    #[must_use]
    pub const fn label_en(self) -> &'static str {
        match self {
            Self::Flat => "Flat",
            Self::Rock => "Rock",
            Self::Pop => "Pop",
            Self::Jazz => "Jazz",
            Self::Classic => "Classical",
            Self::Vocal => "Vocal",
            Self::BassBoost => "Bass Boost",
            Self::Custom => "Custom",
        }
    }

    #[must_use]
    pub fn label_localized(self) -> &'static str {
        if super::i18n::active_language().is_en() {
            self.label_en()
        } else {
            self.label_id()
        }
    }

    #[must_use]
    pub const fn gains_db(self) -> [f64; EQ_BAND_COUNT] {
        match self {
            Self::Flat | Self::Custom => [0.0; EQ_BAND_COUNT],
            Self::Rock => [4.5, 3.0, 1.5, 0.0, -1.5, -1.0, 1.5, 3.0, 4.0, 4.5],
            Self::Pop => [-1.5, 1.0, 3.0, 4.0, 3.0, 0.0, -1.0, -1.0, 1.5, 2.5],
            Self::Jazz => [3.0, 2.0, 1.0, 2.0, -1.5, -1.5, 0.0, 1.5, 2.5, 3.0],
            Self::Classic => [4.0, 3.0, 2.0, 1.0, -1.0, -1.0, 0.0, 2.0, 3.0, 3.5],
            Self::Vocal => [-2.5, -2.0, -1.0, 1.5, 4.0, 4.5, 3.0, 1.0, -1.0, -1.5],
            Self::BassBoost => [7.5, 6.0, 4.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct EqualizerState {
    pub enabled: bool,
    pub preset: EqualizerPreset,
    pub bands: [f64; EQ_BAND_COUNT],
}

impl Default for EqualizerState {
    fn default() -> Self {
        Self {
            enabled: false,
            preset: EqualizerPreset::Flat,
            bands: [0.0; EQ_BAND_COUNT],
        }
    }
}

impl EqualizerState {
    pub fn set_band(&mut self, index: usize, db: f64) {
        if index >= EQ_BAND_COUNT {
            return;
        }
        self.bands[index] = clamp_eq_db(db);
        self.preset = EqualizerPreset::Custom;
    }

    pub fn apply_preset(&mut self, preset: EqualizerPreset) {
        self.preset = preset;
        if preset != EqualizerPreset::Custom {
            self.bands = preset.gains_db();
        }
    }

    pub fn reset(&mut self) {
        self.preset = EqualizerPreset::Flat;
        self.bands = [0.0; EQ_BAND_COUNT];
    }

    /// Membangun string filter audio `libmpv` (`lavfi=[equalizer=...]`).
    /// Mengembalikan string kosong saat EQ nonaktif atau semua band 0 dB agar tidak membebani CPU.
    #[must_use]
    pub fn build_mpv_af_filter(&self) -> String {
        if !self.enabled || self.bands.iter().all(|&g| g.abs() < 0.05) {
            return String::new();
        }
        let filters: Vec<String> = EQ_FREQUENCIES
            .iter()
            .zip(self.bands.iter())
            .filter(|(_, g)| g.abs() >= 0.05)
            .map(|(freq, gain)| format!("equalizer=f={freq}:t=o:w=1:g={:.1}", clamp_eq_db(*gain)))
            .collect();
        format!("lavfi=[{}]", filters.join(","))
    }
}

#[must_use]
pub fn clamp_eq_db(db: f64) -> f64 {
    if !db.is_finite() {
        return 0.0;
    }
    db.clamp(EQ_MIN_DB, EQ_MAX_DB)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_eq_and_builds_valid_mpv_filter() {
        let mut eq = EqualizerState::default();
        assert_eq!(eq.build_mpv_af_filter(), "");
        eq.enabled = true;
        assert_eq!(eq.build_mpv_af_filter(), "");

        eq.set_band(0, 99.0);
        eq.set_band(9, -99.0);
        assert_eq!(eq.bands[0], EQ_MAX_DB);
        assert_eq!(eq.bands[9], EQ_MIN_DB);
        assert_eq!(eq.preset, EqualizerPreset::Custom);
        assert_eq!(
            eq.build_mpv_af_filter(),
            "lavfi=[equalizer=f=31:t=o:w=1:g=12.0,equalizer=f=16000:t=o:w=1:g=-12.0]"
        );

        eq.apply_preset(EqualizerPreset::BassBoost);
        assert!(
            eq.build_mpv_af_filter()
                .contains("equalizer=f=31:t=o:w=1:g=7.5")
        );
        eq.reset();
        assert_eq!(eq.build_mpv_af_filter(), "");
    }
}
