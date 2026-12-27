//! Katalog preset daftar siaran publik resmi (Free-to-Air / direktori terbuka)
//! yang hanya diunduh ketika pengguna mengklik tombol `Muat Siaran Publik`.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PublicStreamPreset {
    pub id: &'static str,
    pub label: &'static str,
    pub source_name: &'static str,
    pub description: &'static str,
    pub url: &'static str,
    pub attribution: &'static str,
}

pub const PUBLIC_STREAM_PRESETS: &[PublicStreamPreset] = &[
    PublicStreamPreset {
        id: "tv-id",
        label: "TV Indonesia",
        source_name: "TV Publik Indonesia (iptv-org)",
        description: "Daftar saluran TV publik Free-to-Air Indonesia dari repositori terbuka iptv-org.",
        url: "https://iptv-org.github.io/iptv/countries/id.m3u",
        attribution: "iptv-org",
    },
    PublicStreamPreset {
        id: "radio-id",
        label: "Radio Indonesia",
        source_name: "Radio Indonesia (Radio Browser)",
        description: "Daftar stasiun radio online Indonesia dari direktori terbuka Radio Browser.",
        url: "https://de1.api.radio-browser.info/m3u/stations/bycountrycodeexact/ID",
        attribution: "Radio Browser",
    },
    PublicStreamPreset {
        id: "tv-intl",
        label: "TV Internasional",
        source_name: "TV Publik Internasional (iptv-org)",
        description: "Daftar saluran TV publik berbahasa Inggris sedunia dari iptv-org.",
        url: "https://iptv-org.github.io/iptv/languages/eng.m3u",
        attribution: "iptv-org",
    },
    PublicStreamPreset {
        id: "radio-top",
        label: "Radio Populer Global",
        source_name: "Radio Populer Global (Radio Browser)",
        description: "200 stasiun radio populer sedunia dari direktori terbuka Radio Browser.",
        url: "https://de1.api.radio-browser.info/m3u/stations/topclick/200",
        attribution: "Radio Browser",
    },
];

#[must_use]
pub fn find_public_preset(id: &str) -> Option<&'static PublicStreamPreset> {
    let clean = id.trim();
    PUBLIC_STREAM_PRESETS.iter().find(|p| p.id == clean)
}

#[cfg(test)]
mod tests {
    use super::super::m3u::is_allowed_stream_url;
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn public_presets_have_unique_ids_and_valid_https_urls() {
        let mut seen = HashSet::new();
        for p in PUBLIC_STREAM_PRESETS {
            assert!(seen.insert(p.id), "duplikat id preset: {}", p.id);
            assert!(
                p.url.starts_with("https://") && is_allowed_stream_url(p.url),
                "URL tidak valid pada preset {}: {}",
                p.id,
                p.url
            );
            assert!(!p.source_name.trim().is_empty());
        }
        assert_eq!(find_public_preset("tv-id").unwrap().id, "tv-id");
        assert!(find_public_preset("tidak-ada").is_none());
    }
}
