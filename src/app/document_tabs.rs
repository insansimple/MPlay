//! Manajemen pembukaan, perpindahan, dan penutupan multi-tab dokumen PDF di lapisan aplikasi.

use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
};

use slint::Image;

use crate::{
    domain::{document::DocumentViewState, document_tabs::DocumentTabId},
    ui::{DocumentData, MainWindow, StatusTone, VideoViewState},
};

use super::{AppState, document_models, document_view::DocumentUiState, shell};

pub fn open_document(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    path: &Path,
    password: Option<&str>,
) {
    let pw = password.map(str::to_string);
    let st = state.borrow();
    let mut du = st.document_ui.borrow_mut();
    snapshot_active_tab(ui, &mut du);
    let prev_active = du.tabs.active_id();
    let (tab_id, is_new) = du.tabs.open_or_focus(path.to_path_buf(), pw.clone());
    let already_loaded =
        !is_new && prev_active == Some(tab_id) && pw.is_none() && du.meta.is_some();
    if already_loaded {
        document_models::sync_tabs_to_ui(ui, &du);
        shell::set_status(ui, "Dokumen sudah terbuka", StatusTone::Info);
        return;
    }
    let _ = du.tabs.switch_to(tab_id);
    activate_tab_load(ui, &mut du);
}

pub fn open_documents(ui: &MainWindow, state: &Rc<RefCell<AppState>>, paths: &[PathBuf]) {
    let valid: Vec<&PathBuf> = paths.iter().filter(|p| p.is_file()).collect();
    if valid.is_empty() {
        return;
    }
    let st = state.borrow();
    let mut du = st.document_ui.borrow_mut();
    snapshot_active_tab(ui, &mut du);
    let prev_active = du.tabs.active_id();
    let mut target_id = None;
    let mut any_new = false;
    for path in valid {
        let (id, is_new) = du.tabs.open_or_focus(path.clone(), None);
        any_new |= is_new;
        target_id = Some(id);
    }
    let Some(id) = target_id else {
        return;
    };
    if !any_new && prev_active == Some(id) && du.meta.is_some() {
        document_models::sync_tabs_to_ui(ui, &du);
        return;
    }
    let switched = du.tabs.switch_to(id);
    if switched || du.meta.is_none() {
        activate_tab_load(ui, &mut du);
    } else {
        document_models::sync_tabs_to_ui(ui, &du);
    }
}

pub(super) fn snapshot_active_tab(ui: &MainWindow, du: &mut DocumentUiState) {
    let view = du.view.clone();
    let nav_open = du.nav_open;
    let info_open = ui.get_document().info_open;
    let password = du.active_password.clone();
    let meta = du.meta.clone();
    if let Some(tab) = du.tabs.active_mut() {
        tab.view = view;
        tab.nav_open = nav_open;
        tab.info_open = info_open;
        if password.is_some() {
            tab.password = password;
        }
        if meta.is_some() {
            tab.meta = meta;
        }
    }
}

pub(super) fn activate_tab_load(ui: &MainWindow, du: &mut DocumentUiState) {
    let Some(snap) = du.tabs.active().cloned() else {
        return;
    };
    let Some(worker) = du.worker.clone() else {
        return;
    };
    let gen_id = worker.open(snap.path.clone(), snap.password.clone());
    du.active_gen = gen_id;
    du.active_path = Some(snap.path);
    du.active_password = snap.password;
    du.pending_restore_view = (snap.view.page_count > 0).then_some(snap.view);
    du.nav_open = snap.nav_open;
    du.clear_caches();
    document_models::sync_tabs_to_ui(ui, du);

    let mut d = ui.get_document();
    d.view_state = VideoViewState::Loading;
    d.file_name = snap.file_name.clone().into();
    d.nav_open = snap.nav_open;
    d.info_open = snap.info_open;
    d.error_detail = "".into();
    d.needs_password = false;
    d.rendering = false;
    d.has_render_progress = false;
    d.render_status = "".into();
    d.search_query = "".into();
    d.search_status = "".into();
    ui.set_document(d);
    shell::set_status(
        ui,
        &format!("Memuat PDF: {}", snap.file_name),
        StatusTone::Info,
    );
}

pub(super) fn clear_active_document(ui: &MainWindow, du: &mut DocumentUiState) {
    du.active_gen = du.active_gen.saturating_add(1);
    du.active_path = None;
    du.active_password = None;
    du.pending_restore_view = None;
    du.clear_caches();
    du.view = DocumentViewState::default();
    document_models::sync_tabs_to_ui(ui, du);
    ui.set_document_page_image(Image::default());
    ui.set_document_page_w(0.0);
    ui.set_document_page_h(0.0);
    ui.set_document(DocumentData {
        view_state: VideoViewState::Empty,
        nav_open: du.nav_open,
        ..Default::default()
    });
    shell::set_status(ui, "Semua tab dokumen PDF ditutup", StatusTone::Neutral);
}

pub(super) fn handle_tab_action(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    act: &str,
    param: &str,
) -> bool {
    match act {
        "switch-tab" => {
            if let Ok(id) = param.trim().parse::<DocumentTabId>() {
                let st = state.borrow();
                let mut du = st.document_ui.borrow_mut();
                if du.tabs.active_id() != Some(id) {
                    snapshot_active_tab(ui, &mut du);
                    if du.tabs.switch_to(id) {
                        activate_tab_load(ui, &mut du);
                    }
                }
            }
            true
        }
        "close-tab" => {
            if let Ok(id) = param.trim().parse::<DocumentTabId>() {
                close_tab_by_id(ui, state, id);
            }
            true
        }
        "close-active-tab" => {
            let active = state.borrow().document_ui.borrow().tabs.active_id();
            if let Some(id) = active {
                close_tab_by_id(ui, state, id);
            }
            true
        }
        "next-tab" | "prev-tab" => {
            let delta = if act == "next-tab" { 1 } else { -1 };
            let st = state.borrow();
            let mut du = st.document_ui.borrow_mut();
            snapshot_active_tab(ui, &mut du);
            if du.tabs.switch_relative(delta).is_some() {
                activate_tab_load(ui, &mut du);
            }
            true
        }
        _ => false,
    }
}

fn close_tab_by_id(ui: &MainWindow, state: &Rc<RefCell<AppState>>, id: DocumentTabId) {
    let st = state.borrow();
    let mut du = st.document_ui.borrow_mut();
    let was_active = du.tabs.active_id() == Some(id);
    let Some(next_active) = du.tabs.close(id) else {
        return;
    };
    if !was_active {
        document_models::sync_tabs_to_ui(ui, &du);
        return;
    }
    match next_active {
        Some(_) => activate_tab_load(ui, &mut du),
        None => clear_active_document(ui, &mut du),
    }
}
