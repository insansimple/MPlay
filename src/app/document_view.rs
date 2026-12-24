//! Kontroler Penampil Dokumen PDF (Plan 21): pemuatan & rasterisasi non-blocking di worker
//! persisten, mode halaman tunggal & gulir, navigasi thumbnail kiri, Ctrl+Scroll zoom, & riwayat.

use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

use slint::{ComponentHandle, VecModel};

use crate::{
    domain::document::{DocumentMetadata, DocumentViewMode, DocumentViewState, Rotation},
    infra::{pdf_renderer::RenderedPdfPage, pdf_worker::PdfWorker},
    ui::{MainWindow, PdfNavRow, PdfPageRow, StatusTone, VideoViewState},
};

use super::{AppState, document_events, document_models, document_render, input, shell};

const MAX_CACHED_PAGES: usize = 24;
const MAX_CACHED_THUMBS: usize = 48;

pub struct DocumentUiState {
    pub active_path: Option<PathBuf>,
    pub meta: Option<DocumentMetadata>,
    pub page_points: Vec<(f64, f64)>,
    pub view: DocumentViewState,
    pub nav_open: bool,
    pub active_gen: u64,
    pub active_page_seq: u64,
    pub render_total: usize,
    pub render_done: usize,
    pub page_cache: HashMap<(usize, u32, Rotation), RenderedPdfPage>,
    page_lru: VecDeque<(usize, u32, Rotation)>,
    pub thumb_cache: HashMap<(usize, Rotation), RenderedPdfPage>,
    thumb_lru: VecDeque<(usize, Rotation)>,
    pub nav_model: Rc<VecModel<PdfNavRow>>,
    pub scroll_model: Rc<VecModel<PdfPageRow>>,
    pub worker: Option<PdfWorker>,
}

impl Default for DocumentUiState {
    fn default() -> Self {
        Self {
            active_path: None,
            meta: None,
            page_points: Vec::new(),
            view: DocumentViewState::default(),
            nav_open: true,
            active_gen: 0,
            active_page_seq: 0,
            render_total: 0,
            render_done: 0,
            page_cache: HashMap::new(),
            page_lru: VecDeque::new(),
            thumb_cache: HashMap::new(),
            thumb_lru: VecDeque::new(),
            nav_model: Rc::new(VecModel::default()),
            scroll_model: Rc::new(VecModel::default()),
            worker: None,
        }
    }
}

impl DocumentUiState {
    pub(super) fn insert_page_cache(&mut self, key: (usize, u32, Rotation), page: RenderedPdfPage) {
        if !self.page_cache.contains_key(&key) {
            if self.page_lru.len() >= MAX_CACHED_PAGES
                && let Some(oldest) = self.page_lru.pop_front()
            {
                self.page_cache.remove(&oldest);
            }
            self.page_lru.push_back(key);
        }
        self.page_cache.insert(key, page);
    }

    pub(super) fn insert_thumb_cache(&mut self, key: (usize, Rotation), page: RenderedPdfPage) {
        if !self.thumb_cache.contains_key(&key) {
            if self.thumb_lru.len() >= MAX_CACHED_THUMBS
                && let Some(oldest) = self.thumb_lru.pop_front()
            {
                self.thumb_cache.remove(&oldest);
            }
            self.thumb_lru.push_back(key);
        }
        self.thumb_cache.insert(key, page);
    }
}

pub fn wire_document_view(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    doc_ui: &Rc<RefCell<DocumentUiState>>,
) {
    let wake_weak = ui.as_weak();
    let notify: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        let w = wake_weak.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(win) = w.upgrade() {
                win.invoke_document_action("drain-events".into(), "".into());
            }
        });
    });
    doc_ui.borrow_mut().worker = Some(PdfWorker::spawn(notify));

    let weak = ui.as_weak();
    let st = Rc::clone(state);
    ui.on_document_action(move |act, param| {
        if let Some(win) = weak.upgrade() {
            handle_action(&win, &st, act.as_str(), param.as_str());
        }
    });

    let weak_scroll = ui.as_weak();
    let st_scroll = Rc::clone(state);
    ui.on_doc_scroll_viewport_changed(move |y, h| {
        if let Some(win) = weak_scroll.upgrade() {
            document_render::handle_scroll_viewport_change(&win, &st_scroll, y, h);
        }
    });

    let st_nav = Rc::clone(state);
    ui.on_doc_nav_viewport_changed(move |y, h| {
        document_render::handle_nav_viewport_change(&st_nav, y, h);
    });
}

pub fn open_document(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    path: &Path,
    password: Option<&str>,
) {
    let path_buf = path.to_path_buf();
    let file_name = path_buf
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Dokumen.pdf")
        .to_string();

    {
        let st = state.borrow();
        let mut du = st.document_ui.borrow_mut();
        let Some(worker) = du.worker.clone() else {
            return;
        };
        let gen_id = worker.open(path_buf.clone(), password.map(str::to_string));
        du.active_gen = gen_id;
        du.active_path = Some(path_buf);
        du.meta = None;
        du.page_points.clear();
        du.page_cache.clear();
        du.page_lru.clear();
        du.thumb_cache.clear();
        du.thumb_lru.clear();
    }

    let mut d = ui.get_document();
    d.view_state = VideoViewState::Loading;
    d.file_name = file_name.clone().into();
    d.error_detail = "".into();
    d.needs_password = false;
    d.rendering = false;
    d.has_render_progress = false;
    d.render_status = "".into();
    ui.set_document(d);
    shell::set_status(ui, &format!("Memuat PDF: {file_name}"), StatusTone::Info);
}

pub fn drain_document_updates(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    document_events::drain_document_updates(ui, state);
}

fn handle_action(ui: &MainWindow, state: &Rc<RefCell<AppState>>, act: &str, param: &str) {
    if handle_page_nav_action(ui, state, act, param) {
        return;
    }
    handle_view_action(ui, state, act, param);
}

fn handle_page_nav_action(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    act: &str,
    param: &str,
) -> bool {
    match act {
        "drain-events" => document_events::drain_document_updates(ui, state),
        "open" => input::pick_document_async(state),
        "retry" => {
            if let Some(p) = state.borrow().document_ui.borrow().active_path.clone() {
                open_document(ui, state, &p, None);
            }
        }
        "unlock" => {
            if let Some(p) = state.borrow().document_ui.borrow().active_path.clone() {
                open_document(ui, state, &p, Some(param));
            }
        }
        "prev-page" => {
            let old = state.borrow().document_ui.borrow().view.current_page;
            if state.borrow().document_ui.borrow_mut().view.prev_page() {
                on_page_changed(ui, state, old);
            }
        }
        "next-page" => {
            let old = state.borrow().document_ui.borrow().view.current_page;
            if state.borrow().document_ui.borrow_mut().view.next_page() {
                on_page_changed(ui, state, old);
            }
        }
        "go-page" => {
            let old = state.borrow().document_ui.borrow().view.current_page;
            if let Ok(target) = param.trim().parse::<usize>()
                && state
                    .borrow()
                    .document_ui
                    .borrow_mut()
                    .view
                    .go_to_page(target)
            {
                on_page_changed(ui, state, old);
            } else {
                document_models::sync_view_fields_only(
                    ui,
                    &state.borrow().document_ui.borrow().view,
                    &mut ui.get_document(),
                );
            }
        }
        _ => return false,
    }
    true
}

fn handle_view_action(ui: &MainWindow, state: &Rc<RefCell<AppState>>, act: &str, _param: &str) {
    match act {
        "toggle-nav" => {
            let open = {
                let st = state.borrow();
                let mut du = st.document_ui.borrow_mut();
                du.nav_open = !du.nav_open;
                du.nav_open
            };
            let mut d = ui.get_document();
            d.nav_open = open;
            if open {
                d.nav_jump_seq += 1;
            }
            ui.set_document(d);
            if open {
                document_render::request_nav_thumbs(state, None);
            }
        }
        "toggle-scroll" => {
            let mode = state
                .borrow()
                .document_ui
                .borrow_mut()
                .view
                .toggle_view_mode();
            on_zoom_or_mode_changed(ui, state, mode == DocumentViewMode::Scroll);
        }
        "zoom-in" => {
            state.borrow().document_ui.borrow_mut().view.zoom_in();
            on_zoom_or_mode_changed(ui, state, false);
        }
        "zoom-out" => {
            state.borrow().document_ui.borrow_mut().view.zoom_out();
            on_zoom_or_mode_changed(ui, state, false);
        }
        "fit-width" => {
            state.borrow().document_ui.borrow_mut().view.set_fit_width();
            on_zoom_or_mode_changed(ui, state, false);
        }
        "fit-page" => {
            state.borrow().document_ui.borrow_mut().view.set_fit_page();
            on_zoom_or_mode_changed(ui, state, false);
        }
        "rotate-cw" => {
            state.borrow().document_ui.borrow_mut().view.rotate_cw();
            on_rotation_changed(ui, state);
        }
        "rotate-ccw" => {
            state.borrow().document_ui.borrow_mut().view.rotate_ccw();
            on_rotation_changed(ui, state);
        }
        "toggle-info" => {
            let mut d = ui.get_document();
            d.info_open = !d.info_open;
            ui.set_document(d);
        }
        "focus-page" => {
            let mut d = ui.get_document();
            d.focus_page_seq += 1;
            ui.set_document(d);
        }
        _ => {}
    }
}

fn on_page_changed(ui: &MainWindow, state: &Rc<RefCell<AppState>>, old_page: usize) {
    let is_scroll = {
        let st = state.borrow();
        let du = st.document_ui.borrow();
        document_models::update_nav_active_row(&du, old_page, du.view.current_page);
        document_models::sync_view_fields_only(ui, &du.view, &mut ui.get_document());
        if let (Some(p), Some(m)) = (du.active_path.as_ref(), du.meta.as_ref()) {
            document_render::save_document_history(state, p, m, du.view.current_page);
        }
        du.view.view_mode == DocumentViewMode::Scroll
    };
    bump_nav_and_scroll_jump(ui, is_scroll);
    document_render::request_visible_pages_render(ui, state, None);
    document_render::request_nav_thumbs(state, None);
}

fn on_zoom_or_mode_changed(ui: &MainWindow, state: &Rc<RefCell<AppState>>, jump_scroll: bool) {
    {
        let st = state.borrow();
        let du = st.document_ui.borrow();
        document_models::refresh_scroll_row_sizes(ui, &du);
        document_models::sync_view_fields_only(ui, &du.view, &mut ui.get_document());
    }
    if jump_scroll {
        bump_nav_and_scroll_jump(ui, true);
    }
    document_render::request_visible_pages_render(ui, state, None);
}

fn on_rotation_changed(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    {
        let st = state.borrow();
        let du = st.document_ui.borrow();
        document_models::rebuild_page_models(ui, &du);
        document_models::sync_view_fields_only(ui, &du.view, &mut ui.get_document());
    }
    document_render::request_visible_pages_render(ui, state, None);
    document_render::request_nav_thumbs(state, None);
}

pub(super) fn bump_nav_and_scroll_jump(ui: &MainWindow, scroll_too: bool) {
    let mut d = ui.get_document();
    d.nav_jump_seq += 1;
    if scroll_too {
        d.scroll_jump_seq += 1;
    }
    ui.set_document(d);
}
