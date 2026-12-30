//! Pembantu model UI (`PdfNavRow`, `PdfPageRow`), sinkronisasi `DocumentData`, serta konversi buffer RGBA.

use slint::{ComponentHandle, Image, Model, Rgba8Pixel, SharedPixelBuffer};

use crate::{
    domain::document::{
        DocumentMetadata, DocumentViewMode, DocumentViewState, FitMode, RenderScaleInput, Rotation,
        compute_render_scale, effective_custom_zoom, page_display_size,
    },
    infra::pdf_renderer::RenderedPdfPage,
    ui::{DocumentData, MainWindow, PdfNavRow, PdfPageRow, PdfTabRow, VideoViewState},
};

use super::{document_view::DocumentUiState, settings_view};

const MAX_NAV_THUMB_W: f32 = 136.0;
const MAX_NAV_THUMB_H: f32 = 74.0;

pub(super) fn rebuild_page_models(ui: &MainWindow, du: &DocumentUiState) {
    let view_w = f64::from(ui.get_doc_canvas_w()).max(320.0);
    let view_h = f64::from(ui.get_doc_canvas_h()).max(240.0);
    let dpr = f64::from(ui.window().scale_factor()).max(1.0);

    let mut nav_rows = Vec::with_capacity(du.page_points.len());
    let mut scroll_rows = Vec::with_capacity(du.page_points.len());

    for (idx, &(pt_w, pt_h)) in du.page_points.iter().enumerate() {
        let page_num = i32::try_from(idx + 1).unwrap_or(1);
        let (tw, th) = thumb_box_size(pt_w, pt_h, du.view.rotation);
        let thumb_hit = du.thumb_cache.get(&(idx, du.view.rotation));
        nav_rows.push(PdfNavRow {
            page_number: page_num,
            label: format!("{} {page_num}", crate::domain::i18n::tr("Hal.", "Page")).into(),
            thumbnail: thumb_hit.map_or_else(Image::default, image_from_rendered),
            has_thumb: thumb_hit.is_some(),
            thumb_w: tw,
            thumb_h: th,
            active: idx + 1 == du.view.current_page,
        });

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
        let scale_milli = (compute_render_scale(&input) * 1000.0).round() as u32;
        let page_hit = du.page_cache.get(&(idx, scale_milli, du.view.rotation));
        scroll_rows.push(PdfPageRow {
            page_number: page_num,
            display_w: dw,
            display_h: dh,
            page_image: page_hit.map_or_else(Image::default, image_from_rendered),
            has_image: page_hit.is_some(),
        });
    }

    du.nav_model.set_vec(nav_rows);
    du.scroll_model.set_vec(scroll_rows);
}

pub(super) fn refresh_scroll_row_sizes(ui: &MainWindow, du: &DocumentUiState) {
    let view_w = f64::from(ui.get_doc_canvas_w()).max(320.0);
    let view_h = f64::from(ui.get_doc_canvas_h()).max(240.0);
    let dpr = f64::from(ui.window().scale_factor()).max(1.0);

    for (idx, &(pt_w, pt_h)) in du.page_points.iter().enumerate() {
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
        let scale_milli = (compute_render_scale(&input) * 1000.0).round() as u32;
        let cached = du.page_cache.get(&(idx, scale_milli, du.view.rotation));
        let prev = du.scroll_model.row_data(idx);
        let (page_image, has_image) = match cached {
            Some(hit) => (image_from_rendered(hit), true),
            None => prev
                .filter(|r| r.has_image)
                .map_or_else(|| (Image::default(), false), |r| (r.page_image, true)),
        };
        let page_num = i32::try_from(idx + 1).unwrap_or(1);
        du.scroll_model.set_row_data(
            idx,
            PdfPageRow {
                page_number: page_num,
                display_w: dw,
                display_h: dh,
                page_image,
                has_image,
            },
        );
    }
}

pub(super) fn single_page_display_size(
    ui: &MainWindow,
    du: &DocumentUiState,
) -> Option<(f32, f32)> {
    let idx = du.view.current_page.saturating_sub(1);
    let &(pt_w, pt_h) = du.page_points.get(idx)?;
    let view_w = f64::from(ui.get_doc_canvas_w()).max(320.0);
    let view_h = f64::from(ui.get_doc_canvas_h()).max(240.0);
    let dpr = f64::from(ui.window().scale_factor()).max(1.0);
    Some(page_display_size(&RenderScaleInput {
        page_pt_w: pt_w,
        page_pt_h: pt_h,
        view_w,
        view_h,
        dpr,
        zoom: du.view.zoom,
        fit_mode: du.view.fit_mode,
        rotation: du.view.rotation,
    }))
}

pub(super) fn current_effective_zoom(ui: &MainWindow, du: &DocumentUiState) -> f64 {
    let idx = du.view.current_page.saturating_sub(1);
    let Some(&(pt_w, pt_h)) = du.page_points.get(idx) else {
        return du.view.zoom;
    };
    let view_w = f64::from(ui.get_doc_canvas_w()).max(320.0);
    let view_h = f64::from(ui.get_doc_canvas_h()).max(240.0);
    let dpr = f64::from(ui.window().scale_factor()).max(1.0);
    effective_custom_zoom(&RenderScaleInput {
        page_pt_w: pt_w,
        page_pt_h: pt_h,
        view_w,
        view_h,
        dpr,
        zoom: du.view.zoom,
        fit_mode: du.view.fit_mode,
        rotation: du.view.rotation,
    })
}

pub(super) fn update_nav_active_row(du: &DocumentUiState, old_page: usize, new_page: usize) {
    for p in [old_page, new_page] {
        let Some(idx) = p.checked_sub(1) else {
            continue;
        };
        if let Some(mut row) = du.nav_model.row_data(idx) {
            let active = p == new_page;
            if row.active != active {
                row.active = active;
                du.nav_model.set_row_data(idx, row);
            }
        }
    }
}

pub(super) fn update_nav_thumb_row(du: &DocumentUiState, page: &RenderedPdfPage) {
    if let Some(mut row) = du.nav_model.row_data(page.page_index) {
        row.thumbnail = image_from_rendered(page);
        row.has_thumb = true;
        du.nav_model.set_row_data(page.page_index, row);
    }
}

pub(super) fn update_scroll_page_row(du: &DocumentUiState, page: &RenderedPdfPage) {
    if let Some(mut row) = du.scroll_model.row_data(page.page_index) {
        row.page_image = image_from_rendered(page);
        row.has_image = true;
        du.scroll_model.set_row_data(page.page_index, row);
    }
}

pub(super) fn sync_tabs_to_ui(ui: &MainWindow, du: &DocumentUiState) {
    let active_id = du.tabs.active_id();
    let rows: Vec<PdfTabRow> = du
        .tabs
        .tabs()
        .iter()
        .map(|tab| PdfTabRow {
            id: tab.id.to_string().into(),
            title: tab.file_name.clone().into(),
            full_path: tab.path.to_string_lossy().into_owned().into(),
            active: Some(tab.id) == active_id,
        })
        .collect();
    du.tabs_model.set_vec(rows);
    ui.set_doc_tabs(du.tabs_model.clone().into());
}

pub(super) fn sync_meta_to_ui(
    ui: &MainWindow,
    meta: &DocumentMetadata,
    nav_open: bool,
    case_sensitive: bool,
    view: &DocumentViewState,
) {
    let prev = ui.get_document();
    let mut d = DocumentData {
        view_state: VideoViewState::Active,
        file_name: meta.file_name.clone().into(),
        title: meta.title.clone().into(),
        author: meta.author.clone().into(),
        subject: meta.subject.clone().into(),
        page_count_text: format!(
            "{} {}",
            meta.page_count,
            crate::domain::i18n::tr("halaman", "pages")
        )
        .into(),
        pdf_version: format!("PDF {}", meta.pdf_version).into(),
        file_size_text: settings_view::format_bytes(meta.file_size_bytes).into(),
        nav_open,
        info_open: prev.info_open,
        search_open: prev.search_open,
        search_query: prev.search_query,
        search_case_sensitive: case_sensitive,
        search_status: prev.search_status,
        focus_search_seq: prev.focus_search_seq,
        ..Default::default()
    };
    sync_view_fields_only(ui, view, &mut d);
}

pub(super) fn sync_view_fields_only(
    ui: &MainWindow,
    view: &DocumentViewState,
    d: &mut DocumentData,
) {
    d.page_count = i32::try_from(view.page_count).unwrap_or(0);
    d.current_page = i32::try_from(view.current_page).unwrap_or(1);
    d.current_page_text = view.current_page.to_string().into();
    d.scroll_mode = view.view_mode == DocumentViewMode::Scroll;
    d.fit_mode = match view.fit_mode {
        FitMode::FitWidth => "width",
        FitMode::FitPage => "page",
        FitMode::Custom => "custom",
    }
    .into();
    d.zoom_label = match view.fit_mode {
        FitMode::FitWidth | FitMode::FitPage => "".into(),
        FitMode::Custom => format!("{}%", (view.zoom * 100.0).round() as i32).into(),
    };
    ui.set_document(d.clone());
}

pub(super) fn nav_thumb_scale(pt_w: f64, pt_h: f64) -> f32 {
    (f64::from(MAX_NAV_THUMB_W) / pt_w.max(1.0))
        .min(f64::from(MAX_NAV_THUMB_H) / pt_h.max(1.0))
        .clamp(0.12, 0.6) as f32
}

pub(super) fn image_from_rendered(page: &RenderedPdfPage) -> Image {
    let buf =
        SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&page.rgba, page.width, page.height);
    Image::from_rgba8(buf)
}

fn thumb_box_size(pt_w: f64, pt_h: f64, rot: Rotation) -> (f32, f32) {
    let (ew, eh) = match rot {
        Rotation::Deg90 | Rotation::Deg270 => (pt_h.max(1.0), pt_w.max(1.0)),
        Rotation::Deg0 | Rotation::Deg180 => (pt_w.max(1.0), pt_h.max(1.0)),
    };
    let s = (f64::from(MAX_NAV_THUMB_W) / ew).min(f64::from(MAX_NAV_THUMB_H) / eh);
    (
        ((ew * s).round() as f32).max(24.0),
        ((eh * s).round() as f32).max(24.0),
    )
}
