//! Pengendali pencarian teks lintas halaman di Penampil PDF, sorot posisi, dan auto-scroll (Plan 30).

use std::{cell::RefCell, rc::Rc};

use slint::{ComponentHandle, Model};

use crate::{
    domain::{
        document::{DocumentViewMode, RenderScaleInput, page_display_size},
        document_search::{PdfPageTextIndex, project_pdf_rect},
    },
    ui::{DocumentData, MainWindow, PdfSearchRect},
};

use super::{AppState, document_render, document_view::DocumentUiState};

const SCROLL_ROW_GAP: f64 = 16.0;
const SCROLL_PAGE_TOP_PAD: f64 = 8.0;

pub fn handle_search_action(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    act: &str,
    param: &str,
) -> bool {
    match act {
        "toggle-search" => {
            let mut d = ui.get_document();
            d.search_open = !d.search_open;
            if d.search_open {
                d.focus_search_seq += 1;
            } else {
                let st = state.borrow();
                let mut du = st.document_ui.borrow_mut();
                clear_search_ui(&mut du, &mut d);
            }
            ui.set_document(d);
            true
        }
        "focus-search" => {
            let mut d = ui.get_document();
            d.search_open = true;
            d.focus_search_seq += 1;
            ui.set_document(d);
            true
        }
        "close-search" => {
            let mut d = ui.get_document();
            d.search_open = false;
            {
                let st = state.borrow();
                let mut du = st.document_ui.borrow_mut();
                clear_search_ui(&mut du, &mut d);
            }
            ui.set_document(d);
            true
        }
        "search" => {
            let jump = {
                let st = state.borrow();
                let du = &mut *st.document_ui.borrow_mut();
                du.search.query = param.to_string();
                du.search.recompute_matches(&du.search_pages);
                du.search.active_match().map(|m| m.page_index + 1)
            };
            sync_search_ui(ui, state);
            if let Some(p) = jump {
                jump_to_matched_page(ui, state, p);
            }
            true
        }
        "toggle-case" => {
            let jump = {
                let st = state.borrow();
                let du = &mut *st.document_ui.borrow_mut();
                du.search.toggle_case_sensitive();
                du.search.recompute_matches(&du.search_pages);
                du.search.active_match().map(|m| m.page_index + 1)
            };
            sync_search_ui(ui, state);
            if let Some(p) = jump {
                jump_to_matched_page(ui, state, p);
            }
            true
        }
        "next-match" | "prev-match" => {
            let jump = {
                let st = state.borrow();
                let du = &mut *st.document_ui.borrow_mut();
                if act == "next-match" {
                    du.search.next_match()
                } else {
                    du.search.prev_match()
                }
                .map(|m| m.page_index + 1)
            };
            sync_search_ui(ui, state);
            if let Some(p) = jump {
                jump_to_matched_page(ui, state, p);
            }
            true
        }
        _ => false,
    }
}

pub fn apply_search_batch(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    gen_id: u64,
    total_pages: usize,
    items: Vec<(usize, Option<PdfPageTextIndex>)>,
) {
    let matched = {
        let st = state.borrow();
        let du = &mut *st.document_ui.borrow_mut();
        if gen_id != du.active_gen {
            return;
        }
        if du.search_pages.len() != total_pages {
            du.search_pages.resize(total_pages, None);
        }
        du.search.total_pages = total_pages;
        for (page_idx, idx_opt) in items {
            if page_idx < du.search_pages.len() {
                du.search_pages[page_idx] = idx_opt;
                du.search.indexed_pages = du.search.indexed_pages.max(page_idx + 1);
            }
        }
        if !du.search.query.trim().is_empty() {
            du.search.recompute_matches(&du.search_pages);
        }
        true
    };
    if matched {
        sync_search_ui(ui, state);
    }
}

pub fn finish_search_index(ui: &MainWindow, state: &Rc<RefCell<AppState>>, gen_id: u64) {
    let updated = {
        let st = state.borrow();
        let du = &mut *st.document_ui.borrow_mut();
        if gen_id != du.active_gen {
            return;
        }
        du.search.indexing = false;
        if !du.search.query.trim().is_empty() {
            du.search.recompute_matches(&du.search_pages);
        }
        true
    };
    if updated {
        sync_search_ui(ui, state);
    }
}

pub fn sync_search_ui(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let (query, case_sensitive, status_text) = {
        let st = state.borrow();
        let du = st.document_ui.borrow();
        let any_text = du.search_pages.iter().any(Option::is_some);
        rebuild_highlight_rects(ui, &du);
        (
            du.search.query.clone(),
            du.search.case_sensitive,
            du.search.status_text(any_text),
        )
    };
    let mut d = ui.get_document();
    d.search_query = query.into();
    d.search_case_sensitive = case_sensitive;
    d.search_status = status_text.into();
    ui.set_document(d);
}

pub fn rebuild_highlight_rects(ui: &MainWindow, du: &DocumentUiState) {
    if du.search.matches.is_empty() {
        du.search_rects_model.set_vec(Vec::new());
        return;
    }

    let view_w = f64::from(ui.get_doc_canvas_w()).max(320.0);
    let view_h = f64::from(ui.get_doc_canvas_h()).max(240.0);
    let dpr = f64::from(ui.window().scale_factor()).max(1.0);
    let cur_idx = du.view.current_page.saturating_sub(1);
    let is_scroll = du.view.view_mode == DocumentViewMode::Scroll;

    let mut rects = Vec::new();
    for (m_idx, m) in du.search.matches.iter().enumerate() {
        if !is_scroll && m.page_index != cur_idx {
            continue;
        }
        let Some(&(pt_w, pt_h)) = du.page_points.get(m.page_index) else {
            continue;
        };
        let input = RenderScaleInput {
            page_pt_w: pt_w,
            page_pt_h: pt_h,
            view_w,
            view_h,
            dpr,
            zoom: du.view.zoom,
            fit_mode: du.view.fit_mode,
            rotation: du.view.rotation,
        };
        let (dw, dh) = page_display_size(&input);
        let active = m_idx == du.search.active_idx;
        let page_num = i32::try_from(m.page_index + 1).unwrap_or(1);
        for &r in &m.rects {
            let (x, y, w, h) = project_pdf_rect(
                r,
                pt_w,
                pt_h,
                f64::from(dw),
                f64::from(dh),
                du.view.rotation,
            );
            rects.push(PdfSearchRect {
                page_number: page_num,
                x,
                y,
                w,
                h,
                active,
            });
        }
    }
    du.search_rects_model.set_vec(rects);
}

fn clear_search_ui(du: &mut DocumentUiState, d: &mut DocumentData) {
    du.search.query.clear();
    du.search.matches.clear();
    du.search.active_idx = 0;
    du.search_rects_model.set_vec(Vec::new());
    d.search_query = "".into();
    d.search_status = "".into();
}

fn jump_to_matched_page(ui: &MainWindow, state: &Rc<RefCell<AppState>>, target_page: usize) {
    let (changed, scroll_target) = {
        let st = state.borrow();
        let mut du = st.document_ui.borrow_mut();
        let old = du.view.current_page;
        let changed = if old != target_page && du.view.go_to_page(target_page) {
            Some(old)
        } else {
            None
        };
        let target = compute_active_match_scroll_target(ui, &du);
        (changed, target)
    };

    if let Some(old_page) = changed {
        super::document_view::on_page_changed_public(ui, state, old_page);
    } else {
        {
            let st = state.borrow();
            let du = st.document_ui.borrow();
            rebuild_highlight_rects(ui, &du);
        }
        document_render::request_visible_pages_render(ui, state, None);
    }

    if let Some((tx, ty)) = scroll_target {
        let mut d = ui.get_document();
        d.search_target_x = tx;
        d.search_target_y = ty;
        d.search_scroll_seq += 1;
        ui.set_document(d);
    }
}

fn compute_active_match_scroll_target(ui: &MainWindow, du: &DocumentUiState) -> Option<(f32, f32)> {
    let m = du.search.active_match()?;
    let rect = m.rects.first()?;
    let &(pt_w, pt_h) = du.page_points.get(m.page_index)?;
    let view_w = f64::from(ui.get_doc_canvas_w()).max(320.0);
    let view_h = f64::from(ui.get_doc_canvas_h()).max(240.0);
    let dpr = f64::from(ui.window().scale_factor()).max(1.0);
    let (dw, dh) = page_display_size(&RenderScaleInput {
        page_pt_w: pt_w,
        page_pt_h: pt_h,
        view_w,
        view_h,
        dpr,
        zoom: du.view.zoom,
        fit_mode: du.view.fit_mode,
        rotation: du.view.rotation,
    });
    let (rx, ry, rw, rh) = project_pdf_rect(
        *rect,
        pt_w,
        pt_h,
        f64::from(dw),
        f64::from(dh),
        du.view.rotation,
    );
    let center_x = rx + rw * 0.5;
    let center_y = ry + rh * 0.5;

    if du.view.view_mode == DocumentViewMode::SinglePage {
        return Some((center_x, center_y));
    }

    let mut row_top = 0.0f64;
    for i in 0..m.page_index {
        let row_h = du
            .scroll_model
            .row_data(i)
            .map_or(0.0, |r| f64::from(r.display_h))
            + SCROLL_ROW_GAP;
        row_top += row_h;
    }
    let y_in_list = row_top + SCROLL_PAGE_TOP_PAD + f64::from(center_y) - view_h * 0.45;
    Some((center_x, y_in_list.max(0.0) as f32))
}
