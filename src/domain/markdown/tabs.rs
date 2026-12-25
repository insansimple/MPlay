//! Manajemen multi-tab dokumen Markdown & Teks terbuka (`MarkdownTabManager`).

use std::path::{Path, PathBuf};

use super::{MarkdownMetadata, MarkdownViewState, is_plain_text_path};

pub type MarkdownTabId = u64;

#[derive(Debug, Clone)]
pub struct MarkdownTabSnapshot {
    pub id: MarkdownTabId,
    pub path: PathBuf,
    pub file_name: String,
    pub view: MarkdownViewState,
    pub outline_open: bool,
    pub info_open: bool,
    pub load_remote_images: bool,
    pub meta: Option<MarkdownMetadata>,
}

#[derive(Debug, Default)]
pub struct MarkdownTabManager {
    tabs: Vec<MarkdownTabSnapshot>,
    active_id: Option<MarkdownTabId>,
    next_id: MarkdownTabId,
}

impl MarkdownTabManager {
    #[must_use]
    pub fn tabs(&self) -> &[MarkdownTabSnapshot] {
        &self.tabs
    }

    #[must_use]
    pub const fn active_id(&self) -> Option<MarkdownTabId> {
        self.active_id
    }

    #[must_use]
    pub fn active(&self) -> Option<&MarkdownTabSnapshot> {
        let id = self.active_id?;
        self.tabs.iter().find(|t| t.id == id)
    }

    pub fn active_mut(&mut self) -> Option<&mut MarkdownTabSnapshot> {
        let id = self.active_id?;
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    pub fn open_or_focus(&mut self, path: PathBuf) -> (MarkdownTabId, bool) {
        if let Some(existing) = self.tabs.iter().find(|t| path_eq(&t.path, &path)) {
            return (existing.id, false);
        }
        self.next_id = self.next_id.saturating_add(1);
        let id = self.next_id;
        let is_plain_text = is_plain_text_path(&path);
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Dokumen.md")
            .to_string();
        self.tabs.push(MarkdownTabSnapshot {
            id,
            path,
            file_name,
            view: MarkdownViewState::default(),
            outline_open: !is_plain_text,
            info_open: false,
            load_remote_images: false,
            meta: None,
        });
        (id, true)
    }

    pub fn switch_to(&mut self, id: MarkdownTabId) -> bool {
        if self.active_id == Some(id) || !self.tabs.iter().any(|t| t.id == id) {
            return false;
        }
        self.active_id = Some(id);
        true
    }

    pub fn switch_relative(&mut self, delta: isize) -> Option<MarkdownTabId> {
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

    pub fn close(&mut self, id: MarkdownTabId) -> Option<Option<MarkdownTabId>> {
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
    fn opens_deduplicates_switches_and_closes_markdown_tabs() {
        let mut mgr = MarkdownTabManager::default();
        let (id1, new1) = mgr.open_or_focus(PathBuf::from("README.md"));
        assert!(new1);
        assert!(mgr.switch_to(id1));
        assert!(mgr.active().map(|t| t.outline_open).unwrap_or(false));

        let (id2, new2) = mgr.open_or_focus(PathBuf::from("notes.txt"));
        assert!(new2);
        assert!(mgr.switch_to(id2));
        assert!(!mgr.active().map(|t| t.outline_open).unwrap_or(true));

        let (dup, is_new) = mgr.open_or_focus(PathBuf::from("README.md"));
        assert!(!is_new);
        assert_eq!(dup, id1);
        assert_eq!(mgr.switch_relative(1), Some(id1));
        assert_eq!(mgr.close(id1), Some(Some(id2)));
        assert_eq!(mgr.close(id2), Some(None));
    }
}
