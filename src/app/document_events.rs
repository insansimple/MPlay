//! Pemrosesan event dari `PdfWorker` (`Opened` & `Rendered`), pembaruan cache, dan progres UI.

use std::{cell::RefCell, path::Path, rc::Rc};

use crate::{
    domain::{
        document::{DocumentError, DocumentMetadata, DocumentViewMode, Rotation},
        storage::MediaType,
    },
    infra::{
        pdf_renderer::RenderedPdfPage,
        pdf_worker::{PdfWorker, PdfWorkerEvent},
    },
    ui::{MainWindow, StatusTone, VideoViewState},
};

use super::{
    AppState, document_models, document_render, document_search,
    document_view::{self},
    shell,
};

pub fn drain_document_updates(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let events = {
        let st = state.borrow();
        let du = st.document_ui.borrow();
        du.worker
            .as_ref()
            .map(PdfWorker::drain_events)
            .unwrap_or_default()
    };
    if events.is_empty() {
        return;
    }

    for ev in events {
        match ev {
            PdfWorkerEvent::Opened {
                gen_id,
                path,
                result,
            } => {
                if gen_id == state.borrow().document_ui.borrow().active_gen {
                    apply_opened_pdf(ui, state, &path, result);
                }
            }
            PdfWorkerEvent::Rendered {
                gen_id,
                seq_id,
                scale_milli,
                rotation,
                is_thumb,
                result,
            } => {
                if gen_id == state.borrow().document_ui.borrow().active_gen {
                    apply_rendered_page(ui, state, seq_id, scale_milli, rotation, is_thumb, result);
                }
            }
            PdfWorkerEvent::SearchBatchIndexed {
                gen_id,
                total_pages,
                items,
            } => {
                document_search::apply_search_batch(ui, state, gen_id, total_pages, items);
            }
            PdfWorkerEvent::SearchFinished { gen_id } => {
                document_search::finish_search_index(ui, state, gen_id);
            }
        }
    }
}

fn apply_opened_pdf(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    path: &Path,
    res: Result<(DocumentMetadata, Vec<(f64, f64)>), DocumentError>,
) {
    match res {
        Ok((meta, sizes)) => {
            let path_key = path.to_string_lossy().into_owned();
            let resume_page = state
                .borrow()
                .library_ui
                .borrow()
                .history_cache
                .iter()
                .find(|h| h.path_or_url == path_key && h.media_type == MediaType::Document)
                .and_then(|h| usize::try_from(h.last_position_ms).ok())
                .filter(|&p| p >= 1);

            let (is_scroll, active_page, nav_open, case_sens, view_snap, meta_copy) = {
                let st = state.borrow();
                let mut du = st.document_ui.borrow_mut();
                if let Some(mut restored) = du.pending_restore_view.take() {
                    restored.page_count = meta.page_count;
                    restored.current_page = restored.current_page.clamp(1, meta.page_count.max(1));
                    du.view = restored;
                } else {
                    du.view.reset_for_document(meta.page_count, resume_page);
                }
                du.page_points = sizes;
                du.meta = Some(meta.clone());
                let cur_view = du.view.clone();
                if let Some(tab) = du.tabs.active_mut() {
                    tab.meta = Some(meta.clone());
                    tab.view = cur_view.clone();
                }
                document_models::rebuild_page_models(ui, &du);
                ui.set_doc_nav_items(du.nav_model.clone().into());
                ui.set_doc_scroll_pages(du.scroll_model.clone().into());
                du.search.reset_for_document(meta.page_count);
                du.search_pages.clear();
                du.search_rects_model.set_vec(Vec::new());
                if let Some(ref w) = du.worker {
                    w.request_search_index(du.active_gen);
                }
                (
                    du.view.view_mode == DocumentViewMode::Scroll,
                    du.view.current_page,
                    du.nav_open,
                    du.search.case_sensitive,
                    cur_view,
                    meta.clone(),
                )
            };
            document_models::sync_meta_to_ui(ui, &meta_copy, nav_open, case_sens, &view_snap);
            document_view::bump_nav_and_scroll_jump(ui, is_scroll);
            document_render::request_visible_pages_render(ui, state, None);
            document_render::request_nav_thumbs(state, None);
            document_render::save_document_history(state, path, &meta, active_page);
        }
        Err(err) => {
            state.borrow().document_ui.borrow_mut().pending_restore_view = None;
            let needs_pw = matches!(
                err,
                DocumentError::PasswordRequired(_) | DocumentError::InvalidPassword(_)
            );
            let mut d = ui.get_document();
            d.view_state = VideoViewState::Failed;
            d.needs_password = needs_pw;
            d.error_detail = err.to_string().into();
            d.rendering = false;
            ui.set_document(d);
            shell::set_status(ui, &err.to_string(), StatusTone::Error);
        }
    }
}

fn apply_rendered_page(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    seq_id: u64,
    scale_milli: u32,
    rot: Rotation,
    is_thumb: bool,
    res: Result<RenderedPdfPage, DocumentError>,
) {
    match res {
        Ok(page) => {
            if is_thumb {
                let st = state.borrow();
                let mut du = st.document_ui.borrow_mut();
                if rot == du.view.rotation {
                    du.insert_thumb_cache((page.page_index, rot), page.clone());
                    document_models::update_nav_thumb_row(&du, &page);
                }
                return;
            }
            handle_rendered_full_page(ui, state, seq_id, scale_milli, rot, page);
        }
        Err(err) if !is_thumb => {
            let mut d = ui.get_document();
            d.rendering = false;
            d.has_render_progress = false;
            d.render_status = "".into();
            d.error_detail = err.to_string().into();
            ui.set_document(d);
            shell::set_status(ui, &err.to_string(), StatusTone::Warn);
        }
        Err(_) => {}
    }
}

fn handle_rendered_full_page(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    seq_id: u64,
    scale_milli: u32,
    rot: Rotation,
    page: RenderedPdfPage,
) {
    let (present_single, update_scroll, progress_info) = {
        let st = state.borrow();
        let mut du = st.document_ui.borrow_mut();
        let idx = page.page_index;
        du.insert_page_cache((idx, scale_milli, rot), page.clone());
        let is_scroll = du.view.view_mode == DocumentViewMode::Scroll;
        if is_scroll && rot == du.view.rotation {
            document_models::update_scroll_page_row(&du, &page);
        }
        if seq_id == du.active_page_seq && du.render_total > 0 {
            du.render_done = (du.render_done + 1).min(du.render_total);
        }
        let p_info = (seq_id == du.active_page_seq && du.render_total > 0)
            .then_some((du.render_done, du.render_total));
        let active_idx = du.view.current_page.saturating_sub(1);
        (
            !is_scroll && idx == active_idx && rot == du.view.rotation,
            is_scroll,
            p_info,
        )
    };

    if present_single {
        document_render::present_rendered_page(ui, &page);
    } else if update_scroll {
        update_scroll_render_badge(ui, progress_info);
    }
}

fn update_scroll_render_badge(ui: &MainWindow, info: Option<(usize, usize)>) {
    let Some((done, total)) = info else {
        return;
    };
    let mut d = ui.get_document();
    if done >= total {
        d.rendering = false;
        d.has_render_progress = false;
        d.render_status = "".into();
    } else {
        d.rendering = true;
        d.has_render_progress = total > 1;
        d.render_progress = (done as f32) / (total as f32);
        d.render_status = format!(
            "{} {done} / {total} {}...",
            crate::domain::i18n::tr("Merender", "Rendering"),
            crate::domain::i18n::tr("halaman", "pages")
        )
        .into();
    }
    ui.set_document(d);
}
