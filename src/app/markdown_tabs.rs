//! Manajemen multi-tab dokumen Markdown & Teks serta loader latar belakang per tab.

use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    thread,
};

use slint::ComponentHandle;

use crate::{
    domain::markdown::{MarkdownViewState, tabs::MarkdownTabId},
    infra::markdown_renderer,
    ui::{MainWindow, MarkdownData, StatusTone, Theme, VideoViewState},
};

use super::{AppState, markdown_models, markdown_view::MarkdownUiState, shell};

pub fn open_markdown(ui: &MainWindow, state: &Rc<RefCell<AppState>>, path: &Path) {
    let st = state.borrow();
    let mut md = st.markdown_ui.borrow_mut();
    snapshot_active_tab(&mut md);
    let prev_active = md.tabs.active_id();
    let (tab_id, is_new) = md.tabs.open_or_focus(path.to_path_buf());
    if !is_new && prev_active == Some(tab_id) && md.loaded.is_some() {
        markdown_models::sync_tabs_to_ui(ui, &md);
        shell::set_status(ui, "Dokumen sudah terbuka", StatusTone::Info);
        return;
    }
    let _ = md.tabs.switch_to(tab_id);
    activate_tab_load(ui, &mut md);
}

pub fn open_markdowns(ui: &MainWindow, state: &Rc<RefCell<AppState>>, paths: &[PathBuf]) {
    let valid: Vec<&PathBuf> = paths.iter().filter(|p| p.is_file()).collect();
    if valid.is_empty() {
        return;
    }
    let st = state.borrow();
    let mut md = st.markdown_ui.borrow_mut();
    snapshot_active_tab(&mut md);
    let prev_active = md.tabs.active_id();
    let mut target_id = None;
    let mut any_new = false;
    for p in valid {
        let (id, is_new) = md.tabs.open_or_focus(p.clone());
        any_new |= is_new;
        target_id = Some(id);
    }
    let Some(id) = target_id else {
        return;
    };
    if !any_new && prev_active == Some(id) && md.loaded.is_some() {
        markdown_models::sync_tabs_to_ui(ui, &md);
        return;
    }
    if md.tabs.switch_to(id) || md.loaded.is_none() {
        activate_tab_load(ui, &mut md);
    } else {
        markdown_models::sync_tabs_to_ui(ui, &md);
    }
}

pub(super) fn snapshot_active_tab(md: &mut MarkdownUiState) {
    let view = md.view.clone();
    let outline_open = md.outline_open;
    let info_open = md.info_open;
    let load_remote = md.load_remote_images;
    let meta = md.loaded.as_ref().map(|l| l.metadata.clone());
    if let Some(tab) = md.tabs.active_mut() {
        tab.view = view;
        tab.outline_open = outline_open;
        tab.info_open = info_open;
        tab.load_remote_images = load_remote;
        if meta.is_some() {
            tab.meta = meta;
        }
    }
}

pub(super) fn activate_tab_load(ui: &MainWindow, md: &mut MarkdownUiState) {
    let Some(snap) = md.tabs.active().cloned() else {
        return;
    };
    md.active_gen = md.active_gen.saturating_add(1);
    let gen_id = md.active_gen;
    md.loaded = None;
    md.outline_open = snap.outline_open;
    md.info_open = snap.info_open;
    md.load_remote_images = snap.load_remote_images;
    md.pending_restore = snap.meta.as_ref().map(|_| snap.view.clone());
    md.outline_model.set_vec(Vec::new());
    md.block_model.set_vec(Vec::new());
    markdown_models::sync_tabs_to_ui(ui, md);

    let mut d = ui.get_markdown();
    d.view_state = VideoViewState::Loading;
    d.file_name = snap.file_name.clone().into();
    d.outline_open = snap.outline_open;
    d.info_open = snap.info_open;
    d.error_detail = "".into();
    ui.set_markdown(d);
    shell::set_status(
        ui,
        &format!("Memuat dokumen: {}", snap.file_name),
        StatusTone::Info,
    );

    let dark = ui.global::<Theme>().get_dark();
    let slot = Arc::clone(&md.pending_load);
    let weak = ui.as_weak();
    let path = snap.path;
    let load_remote = snap.load_remote_images;
    thread::spawn(move || {
        let res = markdown_renderer::load_markdown_file(&path, dark, load_remote);
        if let Ok(mut g) = slot.lock() {
            *g = Some((gen_id, path, res));
        }
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(win) = weak.upgrade() {
                win.invoke_markdown_action("drain-events".into(), "".into());
            }
        });
    });
}

fn clear_active_markdown(ui: &MainWindow, md: &mut MarkdownUiState) {
    md.active_gen = md.active_gen.saturating_add(1);
    md.loaded = None;
    md.pending_restore = None;
    md.view = MarkdownViewState::default();
    md.outline_model.set_vec(Vec::new());
    md.block_model.set_vec(Vec::new());
    markdown_models::sync_tabs_to_ui(ui, md);
    ui.set_markdown(MarkdownData {
        view_state: VideoViewState::Empty,
        outline_open: md.outline_open,
        zoom_percent: 100,
        zoom_label: "100%".into(),
        fit_read_width: true,
        ..Default::default()
    });
    shell::set_status(
        ui,
        "Semua tab dokumen Markdown/teks ditutup",
        StatusTone::Neutral,
    );
}

pub(super) fn handle_tab_action(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    act: &str,
    param: &str,
) -> bool {
    match act {
        "switch-tab" => {
            if let Ok(id) = param.trim().parse::<MarkdownTabId>() {
                let st = state.borrow();
                let mut md = st.markdown_ui.borrow_mut();
                if md.tabs.active_id() != Some(id) {
                    snapshot_active_tab(&mut md);
                    if md.tabs.switch_to(id) {
                        activate_tab_load(ui, &mut md);
                    }
                }
            }
            true
        }
        "close-tab" => {
            if let Ok(id) = param.trim().parse::<MarkdownTabId>() {
                close_tab_by_id(ui, state, id);
            }
            true
        }
        "close-active-tab" => {
            let id = state.borrow().markdown_ui.borrow().tabs.active_id();
            if let Some(tab_id) = id {
                close_tab_by_id(ui, state, tab_id);
            }
            true
        }
        "next-tab" | "prev-tab" => {
            let delta = if act == "next-tab" { 1 } else { -1 };
            let st = state.borrow();
            let mut md = st.markdown_ui.borrow_mut();
            snapshot_active_tab(&mut md);
            if md.tabs.switch_relative(delta).is_some() {
                activate_tab_load(ui, &mut md);
            }
            true
        }
        _ => false,
    }
}

fn close_tab_by_id(ui: &MainWindow, state: &Rc<RefCell<AppState>>, id: MarkdownTabId) {
    let st = state.borrow();
    let mut md = st.markdown_ui.borrow_mut();
    let was_active = md.tabs.active_id() == Some(id);
    let Some(next) = md.tabs.close(id) else {
        return;
    };
    if !was_active {
        markdown_models::sync_tabs_to_ui(ui, &md);
        return;
    }
    match next {
        Some(_) => activate_tab_load(ui, &mut md),
        None => clear_active_markdown(ui, &mut md),
    }
}
