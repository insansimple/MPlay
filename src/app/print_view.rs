//! Kontroler modal Pratinjau & Cetak terpadu untuk Penampil Gambar, Markdown/Teks, dan PDF (Plan 30).

use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    sync::{Arc, Mutex},
};

use slint::{
    ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel,
};

use crate::{
    domain::print::{
        PaperSize, PrintFitMode, PrintJobConfig, PrintMarginPreset, PrintOrientation,
        PrintSourceKind, PrinterDeviceInfo,
    },
    infra::print::{PrintPlanSummary, PrintSourceData, RenderedPrintPage},
    ui::{MainWindow, PrintDialogData, StatusTone},
};

use super::{AppState, print_jobs, shell};

pub enum PrintWorkerEvent {
    PrintersLoaded(Vec<PrinterDeviceInfo>),
    PreviewReady {
        gen_id: u64,
        result: Result<(PrintPlanSummary, RenderedPrintPage), String>,
    },
    JobProgress {
        gen_id: u64,
        progress: f32,
        status: String,
    },
    JobFinished {
        gen_id: u64,
        result: Result<String, String>,
    },
}

pub struct PrintUiState {
    pub source: Option<PrintSourceData>,
    pub doc_title: String,
    pub current_page: usize,
    pub total_doc_pages: usize,
    pub config: PrintJobConfig,
    pub printers: Vec<PrinterDeviceInfo>,
    pub sequence: Vec<usize>,
    pub preview_seq_index: usize,
    pub req_gen: u64,
    pub busy: bool,
    pub events: Arc<Mutex<Vec<PrintWorkerEvent>>>,
    pub pending_export_dest: Arc<Mutex<Option<Option<PathBuf>>>>,
}

impl Default for PrintUiState {
    fn default() -> Self {
        Self {
            source: None,
            doc_title: String::new(),
            current_page: 1,
            total_doc_pages: 1,
            config: PrintJobConfig::for_source(PrintSourceKind::Image),
            printers: Vec::new(),
            sequence: vec![1],
            preview_seq_index: 0,
            req_gen: 0,
            busy: false,
            events: Arc::new(Mutex::new(Vec::new())),
            pending_export_dest: Arc::new(Mutex::new(None)),
        }
    }
}

pub fn wire_print_view(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let weak = ui.as_weak();
    let st = Rc::clone(state);
    ui.on_print_action(move |act, param| {
        if let Some(win) = weak.upgrade() {
            print_jobs::handle_action(&win, &st, act.as_str(), param.as_str());
        }
    });
}

pub fn open_print_for_image(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let (source, title) = {
        let st = state.borrow();
        let iu = st.image_ui.borrow();
        let Some(path) = iu.active_path.clone() else {
            shell::set_status(
                ui,
                crate::domain::i18n::tr(
                    "Belum ada gambar aktif untuk dicetak",
                    "No active image to print",
                ),
                StatusTone::Warn,
            );
            return;
        };
        let title = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(crate::domain::i18n::tr("Gambar", "Image"))
            .to_string();
        (
            PrintSourceData::Image {
                path,
                rotation: iu.transform.rotation,
                flip_h: iu.transform.flip_h,
                flip_v: iu.transform.flip_v,
            },
            title,
        )
    };
    open_dialog_with_source(ui, state, PrintSourceKind::Image, source, title, 1, 1);
}

pub fn open_print_for_markdown(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let (source, title) = {
        let st = state.borrow();
        let md = st.markdown_ui.borrow();
        let Some(tab) = md.tabs.active() else {
            shell::set_status(
                ui,
                crate::domain::i18n::tr(
                    "Belum ada dokumen aktif untuk dicetak",
                    "No active document to print",
                ),
                StatusTone::Warn,
            );
            return;
        };
        (
            PrintSourceData::Markdown {
                path: tab.path.clone(),
                raw_source_mode: md.view.raw_source_mode,
                load_remote_images: md.load_remote_images,
            },
            tab.file_name.clone(),
        )
    };
    open_dialog_with_source(ui, state, PrintSourceKind::Markdown, source, title, 1, 1);
}

pub fn open_print_for_pdf(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let (source, title, cur_page, total_pages) = {
        let st = state.borrow();
        let du = st.document_ui.borrow();
        let Some(path) = du.active_path.clone() else {
            shell::set_status(
                ui,
                crate::domain::i18n::tr(
                    "Belum ada PDF aktif untuk dicetak",
                    "No active PDF to print",
                ),
                StatusTone::Warn,
            );
            return;
        };
        let title = du
            .meta
            .as_ref()
            .map(|m| m.file_name.clone())
            .unwrap_or_else(|| crate::domain::i18n::tr("Dokumen.pdf", "Document.pdf").into());
        (
            PrintSourceData::Pdf {
                path,
                password: du.active_password.clone(),
                rotation: du.view.rotation,
            },
            title,
            du.view.current_page.max(1),
            du.view.page_count.max(1),
        )
    };
    open_dialog_with_source(
        ui,
        state,
        PrintSourceKind::Pdf,
        source,
        title,
        cur_page,
        total_pages,
    );
}

fn open_dialog_with_source(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    kind: PrintSourceKind,
    source: PrintSourceData,
    doc_title: String,
    current_page: usize,
    total_doc_pages: usize,
) {
    let need_printers = {
        let st = state.borrow();
        let mut pu = st.print_ui.borrow_mut();
        pu.source = Some(source);
        pu.doc_title = doc_title;
        pu.current_page = current_page;
        pu.total_doc_pages = total_doc_pages;
        pu.config = PrintJobConfig::for_source(kind);
        if let Some(def) = pu.printers.first() {
            pu.config.printer_name = def.name.clone();
        }
        pu.sequence = vec![1];
        pu.preview_seq_index = 0;
        pu.busy = false;
        pu.printers.is_empty()
    };

    if need_printers {
        print_jobs::spawn_printer_probe(ui, state);
    }
    ui.set_print_preview_image(Image::default());
    sync_dialog_to_ui(
        ui,
        &state.borrow().print_ui.borrow(),
        true,
        false,
        0.0,
        "",
        "",
    );
    print_jobs::request_preview_refresh(ui, state);
}

pub fn drain_print_updates(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    print_jobs::drain_export_picker(ui, state);

    let events = {
        let st = state.borrow();
        let pu = st.print_ui.borrow();
        pu.events
            .lock()
            .ok()
            .map(|mut g| std::mem::take(&mut *g))
            .unwrap_or_default()
    };
    for ev in events {
        apply_print_event(ui, state, ev);
    }
}

fn apply_print_event(ui: &MainWindow, state: &Rc<RefCell<AppState>>, ev: PrintWorkerEvent) {
    match ev {
        PrintWorkerEvent::PrintersLoaded(list) => {
            let st = state.borrow();
            let mut pu = st.print_ui.borrow_mut();
            pu.printers = list;
            if pu.config.printer_name.is_empty()
                && let Some(first) = pu.printers.first()
            {
                pu.config.printer_name = first.name.clone();
            }
            sync_printers_model(ui, &pu);
            let mut d = ui.get_print_dialog();
            d.printer_index = selected_printer_index(&pu);
            ui.set_print_dialog(d);
        }
        PrintWorkerEvent::PreviewReady { gen_id, result } => {
            if gen_id == state.borrow().print_ui.borrow().req_gen {
                apply_preview_ready(ui, state, result);
            }
        }
        PrintWorkerEvent::JobProgress {
            gen_id,
            progress,
            status,
        } => {
            if gen_id != state.borrow().print_ui.borrow().req_gen {
                return;
            }
            let mut d = ui.get_print_dialog();
            d.printing = true;
            d.progress = progress;
            d.status_text = status.into();
            ui.set_print_dialog(d);
        }
        PrintWorkerEvent::JobFinished { gen_id, result } => {
            if gen_id != state.borrow().print_ui.borrow().req_gen {
                return;
            }
            state.borrow().print_ui.borrow_mut().busy = false;
            let mut d = ui.get_print_dialog();
            d.printing = false;
            d.progress = 1.0;
            match result {
                Ok(msg) => {
                    d.status_text = msg.clone().into();
                    d.error_text = "".into();
                    shell::set_status(ui, &msg, StatusTone::Ok);
                }
                Err(err) => {
                    d.status_text = "".into();
                    d.error_text = err.clone().into();
                    shell::set_status(ui, &err, StatusTone::Error);
                }
            }
            ui.set_print_dialog(d);
        }
    }
}

fn apply_preview_ready(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    result: Result<(PrintPlanSummary, RenderedPrintPage), String>,
) {
    let mut d = ui.get_print_dialog();
    d.preview_loading = false;
    match result {
        Ok((summary, page)) => {
            {
                let st = state.borrow();
                let mut pu = st.print_ui.borrow_mut();
                pu.total_doc_pages = summary.total_doc_pages;
                pu.sequence = summary.sequence;
                if pu.preview_seq_index >= pu.sequence.len() {
                    pu.preview_seq_index = pu.sequence.len().saturating_sub(1);
                }
                if pu.config.source_kind == PrintSourceKind::Markdown {
                    pu.current_page = page.real_page_number.max(1);
                }
                d.total_doc_pages = i32::try_from(pu.total_doc_pages).unwrap_or(1);
                d.preview_seq_len = i32::try_from(pu.sequence.len()).unwrap_or(1);
                d.preview_seq_index = i32::try_from(pu.preview_seq_index).unwrap_or(0);
                d.preview_real_page = i32::try_from(page.real_page_number).unwrap_or(1);
                d.error_text = "".into();
            }
            let buf = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
                &page.rgba,
                page.width,
                page.height,
            );
            ui.set_print_preview_image(Image::from_rgba8(buf));
        }
        Err(err) => {
            d.error_text = err.into();
        }
    }
    ui.set_print_dialog(d);
}

pub(super) fn sync_config_fields_only(ui: &MainWindow, pu: &PrintUiState) {
    let prev = ui.get_print_dialog();
    sync_dialog_to_ui(
        ui,
        pu,
        prev.open,
        prev.preview_loading,
        prev.progress,
        prev.status_text.as_str(),
        prev.error_text.as_str(),
    );
}

fn sync_printers_model(ui: &MainWindow, pu: &PrintUiState) {
    let list: Vec<SharedString> = pu.printers.iter().map(|p| p.name.clone().into()).collect();
    ui.set_print_printers(ModelRc::new(VecModel::from(list)));
}

fn selected_printer_index(pu: &PrintUiState) -> i32 {
    pu.printers
        .iter()
        .position(|p| p.name == pu.config.printer_name)
        .and_then(|i| i32::try_from(i).ok())
        .unwrap_or(0)
}

fn sync_dialog_to_ui(
    ui: &MainWindow,
    pu: &PrintUiState,
    open: bool,
    preview_loading: bool,
    progress: f32,
    status_text: &str,
    error_text: &str,
) {
    sync_printers_model(ui, pu);
    let paper_index = PaperSize::ALL
        .iter()
        .position(|p| *p == pu.config.paper_size)
        .and_then(|i| i32::try_from(i).ok())
        .unwrap_or(0);
    let orientation_index = match pu.config.orientation {
        PrintOrientation::Auto => 0,
        PrintOrientation::Portrait => 1,
        PrintOrientation::Landscape => 2,
    };
    let fit_index = match pu.config.fit_mode {
        PrintFitMode::FitToPage => 0,
        PrintFitMode::FillPage => 1,
        PrintFitMode::ActualSize => 2,
    };
    let margin_index = match pu.config.margin_preset {
        PrintMarginPreset::None => 0,
        PrintMarginPreset::Narrow => 1,
        PrintMarginPreset::Normal => 2,
        PrintMarginPreset::Wide => 3,
    };
    let source_kind = match pu.config.source_kind {
        PrintSourceKind::Image => "image",
        PrintSourceKind::Markdown => "markdown",
        PrintSourceKind::Pdf => "pdf",
    };

    ui.set_print_dialog(PrintDialogData {
        open,
        source_kind: source_kind.into(),
        doc_title: pu.doc_title.clone().into(),
        total_doc_pages: i32::try_from(pu.total_doc_pages).unwrap_or(1),
        preview_seq_index: i32::try_from(pu.preview_seq_index).unwrap_or(0),
        preview_seq_len: i32::try_from(pu.sequence.len()).unwrap_or(1),
        preview_real_page: i32::try_from(
            pu.sequence.get(pu.preview_seq_index).copied().unwrap_or(1),
        )
        .unwrap_or(1),
        preview_loading,
        printing: pu.busy,
        progress,
        status_text: status_text.into(),
        error_text: error_text.into(),
        printer_index: selected_printer_index(pu),
        paper_index,
        orientation_index,
        fit_index,
        margin_index,
        range_mode: pu.config.range_mode.id().into(),
        custom_range: pu.config.custom_range.clone().into(),
        copies_text: pu.config.copies.to_string().into(),
        reverse_order: pu.config.reverse_order,
        include_header_footer: pu.config.include_header_footer,
    });
}
