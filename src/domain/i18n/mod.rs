//! Lapisan domain lokalisasi dual bahasa (Indonesia & Inggris) tanpa dependensi tipe Slint.

use std::sync::atomic::{AtomicU8, Ordering};

static ACTIVE_LANG: AtomicU8 = AtomicU8::new(0);

/// Bahasa antarmuka yang didukung aplikasi.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UiLanguage {
    #[default]
    Id,
    En,
}

impl UiLanguage {
    /// Mengurai kode bahasa tersimpan (`"id"`, `"en"`, `"en-US"`, dst.) dengan fallback ke Bahasa Indonesia.
    #[must_use]
    pub fn from_code(raw: &str) -> Self {
        let norm = raw.trim().to_ascii_lowercase();
        if norm == "en" || norm.starts_with("en-") || norm.starts_with("en_") {
            Self::En
        } else {
            Self::Id
        }
    }

    /// Kode kanonik bahasa untuk disimpan di `AppSettings.ui_language`.
    #[must_use]
    pub const fn as_code(self) -> &'static str {
        match self {
            Self::Id => "id",
            Self::En => "en",
        }
    }

    /// Kode bahasa untuk `slint::select_bundled_translation`: `""` mengembalikan sumber bawaan Indonesia.
    #[must_use]
    pub const fn slint_code(self) -> &'static str {
        match self {
            Self::Id => "",
            Self::En => "en",
        }
    }

    #[must_use]
    pub const fn is_en(self) -> bool {
        matches!(self, Self::En)
    }
}

/// Memperbarui bahasa antarmuka aktif untuk pembentuk pesan dinamis di thread manapun.
pub fn set_active_language(lang: UiLanguage) {
    let v = match lang {
        UiLanguage::Id => 0,
        UiLanguage::En => 1,
    };
    ACTIVE_LANG.store(v, Ordering::Relaxed);
}

/// Membaca bahasa antarmuka aktif saat ini.
#[must_use]
pub fn active_language() -> UiLanguage {
    match ACTIVE_LANG.load(Ordering::Relaxed) {
        1 => UiLanguage::En,
        _ => UiLanguage::Id,
    }
}

/// Memilih string terjemahan antara Bahasa Indonesia (`id`) dan Bahasa Inggris (`en`).
#[must_use]
pub const fn t<'a>(lang: UiLanguage, id: &'a str, en: &'a str) -> &'a str {
    match lang {
        UiLanguage::Id => id,
        UiLanguage::En => en,
    }
}

/// Helper singkat memakai bahasa antarmuka yang sedang aktif.
#[must_use]
pub fn tr(id: &'static str, en: &'static str) -> &'static str {
    t(active_language(), id, en)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_language_codes_with_id_fallback() {
        assert_eq!(UiLanguage::from_code("en"), UiLanguage::En);
        assert_eq!(UiLanguage::from_code(" EN-US "), UiLanguage::En);
        assert_eq!(UiLanguage::from_code("en_GB"), UiLanguage::En);
        assert_eq!(UiLanguage::from_code("id"), UiLanguage::Id);
        assert_eq!(UiLanguage::from_code(""), UiLanguage::Id);
        assert_eq!(UiLanguage::from_code("fr"), UiLanguage::Id);
        assert_eq!(UiLanguage::Id.as_code(), "id");
        assert_eq!(UiLanguage::En.as_code(), "en");
        assert_eq!(UiLanguage::Id.slint_code(), "");
        assert_eq!(UiLanguage::En.slint_code(), "en");
        assert!(UiLanguage::En.is_en());
    }

    #[test]
    fn selects_text_and_tracks_active_language() {
        assert_eq!(t(UiLanguage::Id, "Siap", "Ready"), "Siap");
        assert_eq!(t(UiLanguage::En, "Siap", "Ready"), "Ready");
        set_active_language(UiLanguage::En);
        assert_eq!(tr("Siap", "Ready"), "Ready");
        set_active_language(UiLanguage::Id);
        assert_eq!(tr("Siap", "Ready"), "Siap");
    }
}
