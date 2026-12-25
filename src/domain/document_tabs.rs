//! Manajemen state tab untuk beberapa berkas PDF yang dibuka bersamaan di penampil dokumen.

use std::path::{Path, PathBuf};

use super::document::{DocumentMetadata, DocumentViewState};

pub type DocumentTabId = u64;

#[derive(Debug, Clone)]
pub struct DocumentTabSnapshot {
    pub id: DocumentTabId,
    pub path: PathBuf,
    pub file_name: String,
    pub password: Option<String>,
    pub view: DocumentViewState,
    pub nav_open: bool,
    pub info_open: bool,
    pub meta: Option<DocumentMetadata>,
}

#[derive(Debug, Default)]
pub struct DocumentTabManager {
    tabs: Vec<DocumentTabSnapshot>,
    active_id: Option<DocumentTabId>,
    next_id: DocumentTabId,
}

impl DocumentTabManager {
    #[must_use]
    pub fn tabs(&self) -> &[DocumentTabSnapshot] {
        &self.tabs
    }

    #[must_use]
    pub const fn active_id(&self) -> Option<DocumentTabId> {
        self.active_id
    }

    #[must_use]
    pub fn active(&self) -> Option<&DocumentTabSnapshot> {
        let id = self.active_id?;
        self.tabs.iter().find(|t| t.id == id)
    }

    pub fn active_mut(&mut self) -> Option<&mut DocumentTabSnapshot> {
        let id = self.active_id?;
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    /// Mendaftarkan berkas PDF baru atau mengembalikan ID tab yang sudah terbuka untuk path sama.
    pub fn open_or_focus(
        &mut self,
        path: PathBuf,
        password: Option<String>,
    ) -> (DocumentTabId, bool) {
        if let Some(existing) = self.tabs.iter_mut().find(|t| path_eq(&t.path, &path)) {
            if password.is_some() {
                existing.password = password;
            }
            return (existing.id, false);
        }

        self.next_id = self.next_id.saturating_add(1);
        let id = self.next_id;
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Dokumen.pdf")
            .to_string();
        self.tabs.push(DocumentTabSnapshot {
            id,
            path,
            file_name,
            password,
            view: DocumentViewState::default(),
            nav_open: true,
            info_open: false,
            meta: None,
        });
        (id, true)
    }

    pub fn switch_to(&mut self, id: DocumentTabId) -> bool {
        if !self.tabs.iter().any(|t| t.id == id) {
            return false;
        }
        if self.active_id == Some(id) {
            return false;
        }
        self.active_id = Some(id);
        true
    }

    pub fn switch_relative(&mut self, delta: isize) -> Option<DocumentTabId> {
        if self.tabs.len() <= 1 {
            return None;
        }
        let cur_idx = self
            .active_id
            .and_then(|id| self.tabs.iter().position(|t| t.id == id))
            .unwrap_or(0);
        let len = self.tabs.len() as isize;
        let next_idx = ((cur_idx as isize + delta).rem_euclid(len)) as usize;
        let next_id = self.tabs.get(next_idx)?.id;
        if self.active_id == Some(next_id) {
            return None;
        }
        self.active_id = Some(next_id);
        Some(next_id)
    }

    /// Menutup tab `id`. Mengembalikan `None` jika `id` tidak ditemukan, atau `Some(active_id_baru)`.
    pub fn close(&mut self, id: DocumentTabId) -> Option<Option<DocumentTabId>> {
        let idx = self.tabs.iter().position(|t| t.id == id)?;
        self.tabs.remove(idx);

        if self.active_id == Some(id) {
            self.active_id = if self.tabs.is_empty() {
                None
            } else {
                let next_idx = idx.min(self.tabs.len() - 1);
                self.tabs.get(next_idx).map(|t| t.id)
            };
        }
        Some(self.active_id)
    }
}

fn path_eq(a: &Path, b: &Path) -> bool {
    if cfg!(windows) {
        a.to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy())
    } else {
        a == b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_deduplicates_switches_and_closes_tabs_cleanly() {
        let mut mgr = DocumentTabManager::default();

        let (id1, new1) = mgr.open_or_focus(PathBuf::from("C:\\Docs\\A.pdf"), None);
        assert!(new1);
        assert!(mgr.switch_to(id1));

        let (id2, new2) = mgr.open_or_focus(PathBuf::from("C:\\Docs\\B.pdf"), None);
        assert!(new2);
        assert!(mgr.switch_to(id2));
        assert_eq!(mgr.active_id(), Some(id2));

        // Path sama (beda kapitalisasi di Windows) memakai tab yang ada.
        let (dup_id, is_new) = mgr.open_or_focus(PathBuf::from("c:\\docs\\a.pdf"), None);
        if cfg!(windows) {
            assert!(!is_new);
            assert_eq!(dup_id, id1);
        }

        // Switch relatif mundur/maju melingkar.
        assert_eq!(mgr.switch_relative(1), Some(id1));
        assert_eq!(mgr.switch_relative(-1), Some(id2));

        // Menutup tab tidak aktif tidak mengubah tab aktif.
        assert_eq!(mgr.close(id1), Some(Some(id2)));
        assert_eq!(mgr.tabs().len(), 1);

        // Menutup tab terakhir mengosongkan active_id.
        assert_eq!(mgr.close(id2), Some(None));
        assert!(mgr.tabs().is_empty());
        assert_eq!(mgr.close(id2), None);
    }

    #[test]
    fn closing_active_middle_tab_selects_neighbor() {
        let mut mgr = DocumentTabManager::default();
        let (id1, _) = mgr.open_or_focus(PathBuf::from("1.pdf"), None);
        let (id2, _) = mgr.open_or_focus(PathBuf::from("2.pdf"), None);
        let (id3, _) = mgr.open_or_focus(PathBuf::from("3.pdf"), None);
        assert!(mgr.switch_to(id2));

        assert_eq!(mgr.close(id2), Some(Some(id3)));
        assert_eq!(mgr.close(id3), Some(Some(id1)));
    }
}
