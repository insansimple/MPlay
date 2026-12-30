//! Penjadwalan render halaman/thumbnail PDF, kalkulasi viewport gulir, dan simpan riwayat.

use std::{
    cell::RefCell,
    path::Path,
    rc::Rc,
    time::{SystemTime, UNIX_EPOCH},
};

use slint::{ComponentHandle, Model};

use crate::{
    domain::{
        document::{
            DocumentMetadata, DocumentViewMode, RenderScaleInput, compute_render_scale,
            visible_pages_in_viewport,
        },
        storage::{HistoryRepository, MediaHistoryEntry, MediaType},
    },
    infra::{
        pdf_renderer::RenderedPdfPage,
        pdf_worker::{PdfRenderTarget, PdfWorker},
    },
    ui::{MainWindow, StatusTone, VideoViewState},
};

use super::{AppState, document_models, document_view::DocumentUiState, shell};

const SCROLL_ROW_GAP: f64 = 16.0;
const NAV_ROW_HEIGHT: f64 = 122.0;

pub(super) fn handle_scroll_viewport_change(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    content_y: f32,
    visible_h: f32,
) {
    let mut range_to_render: Option<(usize, usize)> = None;
    let mut page_changed: Option<usize> = None;
    {
        let st = state.borrow();
        let mut du = st.document_ui.borrow_mut();
        if du.view.view_mode != DocumentViewMode::Scroll || du.page_points.is_empty() {
            return;
        }
        let heights: Vec<f64> = (0..du.scroll_model.row_count())
            .filter_map(|i| du.scroll_model.row_data(i))
            .map(|r| f64::from(r.display_h) + SCROLL_ROW_GAP)
            .collect();
        if let Some((active, first, last)) = visible_pages_in_viewport(
            &heights,
            f64::from(-content_y.min(0.0)),
            f64::from(visible_h).max(200.0),
        ) {
            if active != du.view.current_page {
                let old = du.view.current_page;
                du.view.current_page = active;
                document_models::update_nav_active_row(&du, old, active);
                page_changed = Some(active);
            }
            range_to_render = Some((first, last));
        }
    }
    if let Some(new_p) = page_changed {
        let st = state.borrow();
        let du = st.document_ui.borrow();
        document_models::sync_view_fields_only(ui, &du.view, &mut ui.get_document());
        if let (Some(p), Some(m)) = (du.active_path.as_ref(), du.meta.as_ref()) {
            save_document_history(state, p, m, new_p);
        }
    }
    if let Some((first, last)) = range_to_render {
        request_visible_pages_render(ui, state, Some((first, last)));
    }
}

pub(super) fn request_visible_pages_render(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    scroll_range: Option<(usize, usize)>,
) {
    let dpr = f64::from(ui.window().scale_factor()).max(1.0);
    let view_w = f64::from(ui.get_doc_canvas_w()).max(320.0);
    let view_h = f64::from(ui.get_doc_canvas_h()).max(240.0);

    let (worker, gen_id, single_hit, targets, status_label) = {
        let st = state.borrow();
        let du = st.document_ui.borrow();
        let Some(worker) = du.worker.clone() else {
            return;
        };
        if du.page_points.is_empty() {
            return;
        }
        let (single_hit, desired) = collect_desired_pages(&du, scroll_range, view_w, view_h, dpr);
        let targets = build_render_targets(&du, &desired, view_w, view_h, dpr);
        let label = if targets.len() > 1 {
            format!(
                "{} 0 / {} {}...",
                crate::domain::i18n::tr("Merender", "Rendering"),
                targets.len(),
                crate::domain::i18n::tr("halaman", "pages")
            )
        } else {
            crate::domain::i18n::tr("Merender halaman...", "Rendering page...").to_string()
        };
        (worker, du.active_gen, single_hit, targets, label)
    };

    if let Some(hit) = single_hit {
        present_rendered_page(ui, &hit);
    }
    if targets.is_empty() {
        clear_render_badge(ui);
        return;
    }
    queue_worker_pages(ui, state, &worker, gen_id, targets, status_label);
}

fn collect_desired_pages(
    du: &DocumentUiState,
    scroll_range: Option<(usize, usize)>,
    view_w: f64,
    view_h: f64,
    dpr: f64,
) -> (Option<RenderedPdfPage>, Vec<usize>) {
    let total = du.page_points.len();
    let cur = du.view.current_page.saturating_sub(1).min(total - 1);
    let mut desired = Vec::new();
    let mut single_hit = None;

    if du.view.view_mode == DocumentViewMode::SinglePage {
        let sm = page_scale_milli(du, cur, view_w, view_h, dpr);
        if let Some(hit) = du.page_cache.get(&(cur, sm, du.view.rotation)) {
            single_hit = Some(hit.clone());
        } else {
            desired.push(cur);
        }
        if cur + 1 < total {
            desired.push(cur + 1);
        }
    } else {
        let (first, last) =
            scroll_range.unwrap_or_else(|| (cur.saturating_sub(1), (cur + 2).min(total - 1)));
        for i in first..=(last + 1).min(total - 1) {
            desired.push(i);
        }
        if first > 0 {
            desired.push(first - 1);
        }
    }
    (single_hit, desired)
}

fn build_render_targets(
    du: &DocumentUiState,
    desired: &[usize],
    view_w: f64,
    view_h: f64,
    dpr: f64,
) -> Vec<PdfRenderTarget> {
    let mut targets = Vec::new();
    let rot = du.view.rotation;
    for &idx in desired {
        let (pt_w, pt_h) = du.page_points[idx];
        let scale = compute_render_scale(&RenderScaleInput {
            page_pt_w: pt_w,
            page_pt_h: pt_h,
            view_w,
            view_h,
            dpr,
            zoom: du.view.zoom,
            fit_mode: du.view.fit_mode,
            rotation: rot,
        });
        let scale_milli = (scale * 1000.0).round() as u32;
        if !du.page_cache.contains_key(&(idx, scale_milli, rot)) {
            targets.push(PdfRenderTarget {
                page_index: idx,
                scale,
                scale_milli,
                rotation: rot,
            });
        }
    }
    targets
}

fn queue_worker_pages(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    worker: &PdfWorker,
    gen_id: u64,
    targets: Vec<PdfRenderTarget>,
    status_label: String,
) {
    let total = targets.len();
    let seq = worker.request_renders(gen_id, false, targets);
    {
        let st = state.borrow();
        let mut du = st.document_ui.borrow_mut();
        du.active_page_seq = seq;
        du.render_total = total;
        du.render_done = 0;
    }
    let mut d = ui.get_document();
    d.rendering = true;
    d.has_render_progress = total > 1;
    d.render_progress = 0.0;
    d.render_status = status_label.into();
    ui.set_document(d);
}

fn clear_render_badge(ui: &MainWindow) {
    let mut d = ui.get_document();
    if d.rendering {
        d.rendering = false;
        d.has_render_progress = false;
        d.render_status = "".into();
        ui.set_document(d);
    }
}

pub(super) fn request_nav_thumbs(state: &Rc<RefCell<AppState>>, range: Option<(usize, usize)>) {
    let (worker, gen_id, targets) = {
        let st = state.borrow();
        let du = st.document_ui.borrow();
        let Some(worker) = du.worker.clone() else {
            return;
        };
        if !du.nav_open || du.page_points.is_empty() {
            return;
        }
        let n = du.page_points.len();
        let cur = du.view.current_page.saturating_sub(1).min(n - 1);
        let (first, last) = range.unwrap_or_else(|| (cur.saturating_sub(3), (cur + 7).min(n - 1)));
        let rot = du.view.rotation;

        let mut list = Vec::new();
        for idx in first..=last.min(n - 1) {
            if du.thumb_cache.contains_key(&(idx, rot)) {
                continue;
            }
            let (pt_w, pt_h) = du.page_points[idx];
            let scale = document_models::nav_thumb_scale(pt_w, pt_h);
            list.push(PdfRenderTarget {
                page_index: idx,
                scale,
                scale_milli: (scale * 1000.0).round() as u32,
                rotation: rot,
            });
        }
        (worker, du.active_gen, list)
    };
    if !targets.is_empty() {
        let _ = worker.request_renders(gen_id, true, targets);
    }
}

pub(super) fn handle_nav_viewport_change(
    state: &Rc<RefCell<AppState>>,
    content_y: f32,
    visible_h: f32,
) {
    let total = state.borrow().document_ui.borrow().page_points.len();
    if total == 0 {
        return;
    }
    let top = f64::from(-content_y.min(0.0));
    let vh = f64::from(visible_h).max(NAV_ROW_HEIGHT);
    let first = ((top / NAV_ROW_HEIGHT).floor() as usize).saturating_sub(1);
    let last = (((top + vh) / NAV_ROW_HEIGHT).ceil() as usize + 3).min(total - 1);
    if first <= last {
        request_nav_thumbs(state, Some((first, last)));
    }
}

pub(super) fn present_rendered_page(ui: &MainWindow, page: &RenderedPdfPage) {
    if page.width == 0 || page.height == 0 {
        return;
    }
    let dpr = ui.window().scale_factor().max(1.0);
    ui.set_document_page_image(document_models::image_from_rendered(page));
    ui.set_document_page_w((page.width as f32) / dpr);
    ui.set_document_page_h((page.height as f32) / dpr);

    let mut d = ui.get_document();
    d.view_state = VideoViewState::Active;
    d.rendering = false;
    d.has_render_progress = false;
    d.render_status = "".into();
    ui.set_document(d);
    shell::set_status(
        ui,
        &format!(
            "PDF: Halaman {} / {}",
            page.page_index + 1,
            ui.get_document().page_count
        ),
        StatusTone::Ok,
    );
}

pub(super) fn save_document_history(
    state: &Rc<RefCell<AppState>>,
    path: &Path,
    meta: &DocumentMetadata,
    page: usize,
) {
    let title = if meta.title.trim().is_empty() {
        meta.file_name.clone()
    } else {
        meta.title.clone()
    };
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0);
    let entry = MediaHistoryEntry {
        path_or_url: path.to_string_lossy().into_owned(),
        media_type: MediaType::Document,
        title,
        last_position_ms: i64::try_from(page).unwrap_or(1),
        duration_ms: i64::try_from(meta.page_count).unwrap_or(0),
        play_count: 1,
        last_played_at: ts,
    };
    let _ = state.borrow().storage.submit(Box::new(move |db| {
        if let Err(err) = db.upsert_entry(&entry) {
            tracing::trace!(error = %err, "gagal menyimpan riwayat PDF");
        }
    }));
}

fn page_scale_milli(du: &DocumentUiState, idx: usize, view_w: f64, view_h: f64, dpr: f64) -> u32 {
    let (pt_w, pt_h) = du.page_points[idx];
    let scale = compute_render_scale(&RenderScaleInput {
        page_pt_w: pt_w,
        page_pt_h: pt_h,
        view_w,
        view_h,
        dpr,
        zoom: du.view.zoom,
        fit_mode: du.view.fit_mode,
        rotation: du.view.rotation,
    });
    (scale * 1000.0).round() as u32
}
