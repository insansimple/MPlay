//! Kontroler Penampil Dokumen PDF (Plan 21): pemuatan & rasterisasi non-blocking di worker
//! persisten, mode halaman tunggal & gulir, navigasi thumbnail kiri, Ctrl+Scroll zoom, & riwayat.

use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use slint::{ComponentHandle, Timer, TimerMode, VecModel};

use crate::{
    domain::{
        document::{DocumentMetadata, DocumentViewMode, DocumentViewState, Rotation},
        document_search::{PdfPageTextIndex, PdfSearchState},
        document_tabs::DocumentTabManager,
    },
    infra::{pdf_renderer::RenderedPdfPage, pdf_worker::PdfWorker},
    ui::{MainWindow, PdfNavRow, PdfPageRow, PdfSearchRect, PdfTabRow},
};

use super::{
    AppState, document_events, document_models, document_render, document_search,
    document_tabs::{activate_tab_load, handle_tab_action},
    input, print_view,
};

pub use super::document_tabs::{open_document, open_documents};

const MAX_CACHED_PAGES: usize = 24;
const MAX_CACHED_THUMBS: usize = 48;

pub struct DocumentUiState {
    pub active_path: Option<PathBuf>,
    pub active_password: Option<String>,
    pub meta: Option<DocumentMetadata>,
    pub page_points: Vec<(f64, f64)>,
    pub view: DocumentViewState,
    pub pending_restore_view: Option<DocumentViewState>,
    pub nav_open: bool,
    pub active_gen: u64,
    pub active_page_seq: u64,
    pub render_total: usize,
    pub render_done: usize,
    pub page_cache: HashMap<(usize, u32, Rotation), RenderedPdfPage>,
    page_lru: VecDeque<(usize, u32, Rotation)>,
    pub thumb_cache: HashMap<(usize, Rotation), RenderedPdfPage>,
    thumb_lru: VecDeque<(usize, Rotation)>,
    pub tabs: DocumentTabManager,
    pub tabs_model: Rc<VecModel<PdfTabRow>>,
    pub nav_model: Rc<VecModel<PdfNavRow>>,
    pub scroll_model: Rc<VecModel<PdfPageRow>>,
    pub search: PdfSearchState,
    pub search_pages: Vec<Option<PdfPageTextIndex>>,
    pub search_rects_model: Rc<VecModel<PdfSearchRect>>,
    pub zoom_debounce_timer: Timer,
    pub worker: Option<PdfWorker>,
}

impl Default for DocumentUiState {
    fn default() -> Self {
        Self {
            active_path: None,
            active_password: None,
            meta: None,
            page_points: Vec::new(),
            view: DocumentViewState::default(),
            pending_restore_view: None,
            nav_open: true,
            active_gen: 0,
            active_page_seq: 0,
            render_total: 0,
            render_done: 0,
            page_cache: HashMap::new(),
            page_lru: VecDeque::new(),
            thumb_cache: HashMap::new(),
            thumb_lru: VecDeque::new(),
            tabs: DocumentTabManager::default(),
            tabs_model: Rc::new(VecModel::default()),
            nav_model: Rc::new(VecModel::default()),
            scroll_model: Rc::new(VecModel::default()),
            search: PdfSearchState::default(),
            search_pages: Vec::new(),
            search_rects_model: Rc::new(VecModel::default()),
            zoom_debounce_timer: Timer::default(),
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

    pub(super) fn clear_caches(&mut self) {
        self.meta = None;
        self.page_points.clear();
        self.page_cache.clear();
        self.page_lru.clear();
        self.thumb_cache.clear();
        self.thumb_lru.clear();
        self.nav_model.set_vec(Vec::new());
        self.scroll_model.set_vec(Vec::new());
        self.search = PdfSearchState::default();
        self.search_pages.clear();
        self.search_rects_model.set_vec(Vec::new());
        self.zoom_debounce_timer.stop();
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
    ui.set_doc_search_rects(doc_ui.borrow().search_rects_model.clone().into());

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

pub fn drain_document_updates(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    document_events::drain_document_updates(ui, state);
}

fn handle_action(ui: &MainWindow, state: &Rc<RefCell<AppState>>, act: &str, param: &str) {
    if handle_tab_action(ui, state, act, param)
        || document_search::handle_search_action(ui, state, act, param)
        || handle_page_nav_action(ui, state, act, param)
    {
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
            let st = state.borrow();
            let mut du = st.document_ui.borrow_mut();
            activate_tab_load(ui, &mut du);
        }
        "unlock" => {
            let st = state.borrow();
            let mut du = st.document_ui.borrow_mut();
            du.active_password = Some(param.to_string());
            if let Some(tab) = du.tabs.active_mut() {
                tab.password = Some(param.to_string());
            }
            activate_tab_load(ui, &mut du);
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
            on_zoom_or_mode_changed(ui, state, mode == DocumentViewMode::Scroll, false);
        }
        "zoom-in" | "zoom-out" => {
            let zoom_in = act == "zoom-in";
            {
                let st = state.borrow();
                let mut du = st.document_ui.borrow_mut();
                let eff = document_models::current_effective_zoom(ui, &du);
                du.view.zoom_from_fit(eff, zoom_in);
            }
            on_zoom_or_mode_changed(ui, state, false, true);
        }
        "fit-width" => {
            state.borrow().document_ui.borrow_mut().view.set_fit_width();
            on_zoom_or_mode_changed(ui, state, false, false);
        }
        "fit-page" => {
            state.borrow().document_ui.borrow_mut().view.set_fit_page();
            on_zoom_or_mode_changed(ui, state, false, false);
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
        "print" => print_view::open_print_for_pdf(ui, state),
        _ => {}
    }
}

pub(super) fn on_page_changed_public(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    old_page: usize,
) {
    on_page_changed(ui, state, old_page);
}

fn on_page_changed(ui: &MainWindow, state: &Rc<RefCell<AppState>>, old_page: usize) {
    let (is_scroll, view_snap) = {
        let st = state.borrow();
        let du = st.document_ui.borrow();
        document_models::update_nav_active_row(&du, old_page, du.view.current_page);
        document_search::rebuild_highlight_rects(ui, &du);
        if let (Some(p), Some(m)) = (du.active_path.as_ref(), du.meta.as_ref()) {
            document_render::save_document_history(state, p, m, du.view.current_page);
        }
        (
            du.view.view_mode == DocumentViewMode::Scroll,
            du.view.clone(),
        )
    };
    document_models::sync_view_fields_only(ui, &view_snap, &mut ui.get_document());
    bump_nav_and_scroll_jump(ui, is_scroll);
    document_render::request_visible_pages_render(ui, state, None);
    document_render::request_nav_thumbs(state, None);
}

fn on_zoom_or_mode_changed(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    jump_scroll: bool,
    debounce_render: bool,
) {
    let (view_snap, single_size) = {
        let st = state.borrow();
        let du = st.document_ui.borrow();
        document_models::refresh_scroll_row_sizes(ui, &du);
        document_search::rebuild_highlight_rects(ui, &du);
        let single_size = (du.view.view_mode == DocumentViewMode::SinglePage)
            .then(|| document_models::single_page_display_size(ui, &du))
            .flatten();
        (du.view.clone(), single_size)
    };
    if let Some((dw, dh)) = single_size {
        ui.set_document_page_w(dw);
        ui.set_document_page_h(dh);
    }
    document_models::sync_view_fields_only(ui, &view_snap, &mut ui.get_document());
    if jump_scroll {
        bump_nav_and_scroll_jump(ui, true);
    }
    if debounce_render {
        let weak = ui.as_weak();
        let st_cb = Rc::downgrade(state);
        state
            .borrow()
            .document_ui
            .borrow()
            .zoom_debounce_timer
            .start(
                TimerMode::SingleShot,
                Duration::from_millis(105),
                move || {
                    if let (Some(win), Some(st)) = (weak.upgrade(), st_cb.upgrade()) {
                        document_render::request_visible_pages_render(&win, &st, None);
                    }
                },
            );
    } else {
        state
            .borrow()
            .document_ui
            .borrow()
            .zoom_debounce_timer
            .stop();
        document_render::request_visible_pages_render(ui, state, None);
    }
}

fn on_rotation_changed(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let view_snap = {
        let st = state.borrow();
        let du = st.document_ui.borrow();
        document_models::rebuild_page_models(ui, &du);
        document_search::rebuild_highlight_rects(ui, &du);
        du.view.clone()
    };
    document_models::sync_view_fields_only(ui, &view_snap, &mut ui.get_document());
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
