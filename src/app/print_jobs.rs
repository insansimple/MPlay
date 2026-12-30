//! Handler aksi dan worker background untuk Pratinjau & Cetak (`PrintDialog`) (Plan 30).

use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    sync::{Arc, Mutex},
    thread,
};

use slint::ComponentHandle;

use crate::{
    domain::print::{
        PaperSize, PrintFitMode, PrintJobConfig, PrintMarginPreset, PrintOrientation,
        PrintPageRangeMode, PrintSourceKind, resolve_page_sequence,
    },
    infra::print::{self, PrintSourceData, pdf_writer, printer_spool},
    ui::MainWindow,
};

use super::{
    AppState,
    print_view::{PrintUiState, PrintWorkerEvent, sync_config_fields_only},
};

pub(super) fn handle_action(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    act: &str,
    param: &str,
) {
    if act == "drain-events" {
        super::print_view::drain_print_updates(ui, state);
        return;
    }
    if act == "close" {
        let busy = state.borrow().print_ui.borrow().busy;
        if !busy {
            let mut d = ui.get_print_dialog();
            d.open = false;
            ui.set_print_dialog(d);
        }
        return;
    }

    let preview_dirty = {
        let st = state.borrow();
        let mut pu = st.print_ui.borrow_mut();
        apply_config_mutation(&mut pu, act, param)
    };

    match act {
        "print-now" => start_spool_print(ui, state),
        "export-pdf" => pick_export_pdf_dest(ui, state),
        _ if preview_dirty => {
            sync_config_fields_only(ui, &state.borrow().print_ui.borrow());
            request_preview_refresh(ui, state);
        }
        _ => sync_config_fields_only(ui, &state.borrow().print_ui.borrow()),
    }
}

fn apply_config_mutation(pu: &mut PrintUiState, act: &str, param: &str) -> bool {
    match act {
        "preview-prev" if pu.preview_seq_index > 0 => {
            pu.preview_seq_index -= 1;
            true
        }
        "preview-next" if pu.preview_seq_index + 1 < pu.sequence.len() => {
            pu.preview_seq_index += 1;
            true
        }
        "set-printer" => {
            pu.config.printer_name = param.to_string();
            false
        }
        "set-paper" => {
            let idx = param.trim().parse::<usize>().unwrap_or(0);
            pu.config.paper_size = PaperSize::ALL.get(idx).copied().unwrap_or(PaperSize::A4);
            pu.preview_seq_index = 0;
            true
        }
        "set-orientation" => {
            pu.config.orientation = match param.trim() {
                "1" => PrintOrientation::Portrait,
                "2" => PrintOrientation::Landscape,
                _ => PrintOrientation::Auto,
            };
            pu.preview_seq_index = 0;
            true
        }
        "set-fit" => {
            pu.config.fit_mode = match param.trim() {
                "1" => PrintFitMode::FillPage,
                "2" => PrintFitMode::ActualSize,
                _ => PrintFitMode::FitToPage,
            };
            true
        }
        "set-margin" => {
            pu.config.margin_preset = match param.trim() {
                "0" => PrintMarginPreset::None,
                "1" => PrintMarginPreset::Narrow,
                "3" => PrintMarginPreset::Wide,
                _ => PrintMarginPreset::Normal,
            };
            pu.preview_seq_index = 0;
            true
        }
        "set-range-mode" => {
            pu.config.range_mode = PrintPageRangeMode::from_id(param);
            pu.preview_seq_index = 0;
            true
        }
        "set-custom-range" => {
            pu.config.custom_range = param.to_string();
            pu.preview_seq_index = 0;
            true
        }
        "set-copies" => {
            pu.config
                .set_copies_clamped(param.trim().parse::<i32>().unwrap_or(1));
            false
        }
        "toggle-reverse" => {
            pu.config.reverse_order = !pu.config.reverse_order;
            pu.preview_seq_index = 0;
            true
        }
        "toggle-header-footer" => {
            pu.config.include_header_footer = !pu.config.include_header_footer;
            true
        }
        _ => false,
    }
}

pub(super) fn spawn_printer_probe(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let slot = Arc::clone(&state.borrow().print_ui.borrow().events);
    let weak = ui.as_weak();
    thread::spawn(move || {
        let list = printer_spool::list_printers();
        if let Ok(mut g) = slot.lock() {
            g.push(PrintWorkerEvent::PrintersLoaded(list));
        }
        notify_drain(weak);
    });
}

pub(super) fn request_preview_refresh(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let (gen_id, source, cfg, cur_page, seq_idx, slot, range_err) = {
        let st = state.borrow();
        let mut pu = st.print_ui.borrow_mut();
        pu.req_gen = pu.req_gen.saturating_add(1);
        let gen_id = pu.req_gen;
        let range_err = if pu.config.range_mode == PrintPageRangeMode::Custom
            && pu.total_doc_pages > 0
            && pu.config.source_kind != PrintSourceKind::Markdown
        {
            resolve_page_sequence(
                pu.config.range_mode,
                &pu.config.custom_range,
                pu.current_page,
                pu.total_doc_pages,
                pu.config.reverse_order,
            )
            .err()
            .map(|e| e.to_string())
        } else {
            None
        };
        (
            gen_id,
            pu.source.clone(),
            pu.config.clone(),
            pu.current_page,
            pu.preview_seq_index,
            Arc::clone(&pu.events),
            range_err,
        )
    };

    if let Some(err) = range_err {
        let mut d = ui.get_print_dialog();
        d.error_text = err.into();
        d.preview_loading = false;
        ui.set_print_dialog(d);
        return;
    }

    let Some(source) = source else {
        return;
    };
    let mut d = ui.get_print_dialog();
    d.preview_loading = true;
    d.error_text = "".into();
    ui.set_print_dialog(d);

    let weak = ui.as_weak();
    thread::spawn(move || {
        let res =
            print::build_preview_page(&source, &cfg, cur_page, seq_idx).map_err(|e| e.to_string());
        if let Ok(mut g) = slot.lock() {
            g.push(PrintWorkerEvent::PreviewReady {
                gen_id,
                result: res,
            });
        }
        notify_drain(weak);
    });
}

fn start_spool_print(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let (gen_id, source, cfg, cur_page, slot) = {
        let st = state.borrow();
        let mut pu = st.print_ui.borrow_mut();
        if pu.busy {
            return;
        }
        pu.busy = true;
        pu.req_gen = pu.req_gen.saturating_add(1);
        (
            pu.req_gen,
            pu.source.clone(),
            pu.config.clone(),
            pu.current_page,
            Arc::clone(&pu.events),
        )
    };
    let Some(source) = source else {
        return;
    };

    let mut d = ui.get_print_dialog();
    d.printing = true;
    d.progress = 0.0;
    d.status_text = crate::domain::i18n::tr(
        "Menyiapkan halaman cetak (300 DPI)...",
        "Preparing print pages (300 DPI)...",
    )
    .into();
    d.error_text = "".into();
    ui.set_print_dialog(d);

    let weak = ui.as_weak();
    thread::spawn(move || {
        let pages_res = print::render_all_target_pages(&source, &cfg, cur_page, |done, total| {
            let p = if total == 0 {
                0.0
            } else {
                (done as f32 / total as f32) * 0.8
            };
            push_progress(
                &slot,
                &weak,
                gen_id,
                p,
                format!(
                    "{} {done}/{total}...",
                    crate::domain::i18n::tr("Merender halaman", "Rendering page")
                ),
            );
        });
        let finish_res = match pages_res {
            Ok(pages) => {
                push_progress(
                    &slot,
                    &weak,
                    gen_id,
                    0.9,
                    crate::domain::i18n::tr("Mengirim ke printer...", "Sending to printer...")
                        .into(),
                );
                let count = pages.len();
                printer_spool::print_pages_to_printer(&cfg, &pages)
                    .map(|()| {
                        format!(
                            "{} {count} {} {}",
                            crate::domain::i18n::tr("Terkirim", "Sent"),
                            crate::domain::i18n::tr("halaman ke", "page(s) to"),
                            cfg.printer_name
                        )
                    })
                    .map_err(|e| e.to_string())
            }
            Err(err) => Err(err.to_string()),
        };
        if let Ok(mut g) = slot.lock() {
            g.push(PrintWorkerEvent::JobFinished {
                gen_id,
                result: finish_res,
            });
        }
        notify_drain(weak);
    });
}

fn pick_export_pdf_dest(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let (slot, default_name) = {
        let st = state.borrow();
        let pu = st.print_ui.borrow();
        if pu.busy {
            return;
        }
        let stem = pu
            .doc_title
            .rsplit_once('.')
            .map_or(pu.doc_title.as_str(), |(s, _)| s);
        (Arc::clone(&pu.pending_export_dest), format!("{stem}.pdf"))
    };
    let weak = ui.as_weak();
    thread::spawn(move || {
        let picked = rfd::FileDialog::new()
            .set_file_name(&default_name)
            .add_filter(
                crate::domain::i18n::tr("Dokumen PDF", "PDF Documents"),
                &["pdf"],
            )
            .save_file();
        if let Ok(mut g) = slot.lock() {
            *g = Some(picked);
        }
        notify_drain(weak);
    });
}

pub(super) fn drain_export_picker(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let picked = {
        let st = state.borrow();
        let pu = st.print_ui.borrow();
        pu.pending_export_dest
            .lock()
            .ok()
            .and_then(|mut g| g.take())
    };
    let Some(Some(dest)) = picked else {
        return;
    };

    let (gen_id, source, cfg, cur_page, slot) = {
        let st = state.borrow();
        let mut pu = st.print_ui.borrow_mut();
        pu.busy = true;
        pu.req_gen = pu.req_gen.saturating_add(1);
        (
            pu.req_gen,
            pu.source.clone(),
            pu.config.clone(),
            pu.current_page,
            Arc::clone(&pu.events),
        )
    };
    let Some(source) = source else {
        return;
    };

    let mut d = ui.get_print_dialog();
    d.printing = true;
    d.progress = 0.0;
    d.status_text =
        crate::domain::i18n::tr("Mengekspor halaman ke PDF...", "Exporting pages to PDF...").into();
    d.error_text = "".into();
    ui.set_print_dialog(d);

    spawn_export_pdf_worker(ui.as_weak(), slot, gen_id, source, cfg, cur_page, dest);
}

fn spawn_export_pdf_worker(
    weak: slint::Weak<MainWindow>,
    slot: Arc<Mutex<Vec<PrintWorkerEvent>>>,
    gen_id: u64,
    source: PrintSourceData,
    cfg: PrintJobConfig,
    cur_page: usize,
    dest: PathBuf,
) {
    thread::spawn(move || {
        let pages_res = print::render_all_target_pages(&source, &cfg, cur_page, |done, total| {
            let p = if total == 0 {
                0.0
            } else {
                (done as f32 / total as f32) * 0.8
            };
            push_progress(
                &slot,
                &weak,
                gen_id,
                p,
                format!(
                    "{} {done}/{total}...",
                    crate::domain::i18n::tr("Merender halaman", "Rendering page")
                ),
            );
        });
        let finish_res = match pages_res {
            Ok(pages) => {
                push_progress(
                    &slot,
                    &weak,
                    gen_id,
                    0.9,
                    crate::domain::i18n::tr("Menulis berkas PDF...", "Writing PDF file...").into(),
                );
                let count = pages.len();
                pdf_writer::export_pages_to_pdf(&dest, &pages)
                    .map(|()| {
                        format!(
                            "{} ({count} {}): {}",
                            crate::domain::i18n::tr("PDF tersimpan", "PDF saved"),
                            crate::domain::i18n::tr("hal.", "p."),
                            dest.display()
                        )
                    })
                    .map_err(|e| e.to_string())
            }
            Err(err) => Err(err.to_string()),
        };
        if let Ok(mut g) = slot.lock() {
            g.push(PrintWorkerEvent::JobFinished {
                gen_id,
                result: finish_res,
            });
        }
        notify_drain(weak);
    });
}

fn push_progress(
    slot: &Arc<std::sync::Mutex<Vec<PrintWorkerEvent>>>,
    weak: &slint::Weak<MainWindow>,
    gen_id: u64,
    progress: f32,
    status: String,
) {
    if let Ok(mut g) = slot.lock() {
        g.push(PrintWorkerEvent::JobProgress {
            gen_id,
            progress,
            status,
        });
    }
    notify_drain(weak.clone());
}

fn notify_drain(weak: slint::Weak<MainWindow>) {
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(win) = weak.upgrade() {
            win.invoke_print_action("drain-events".into(), "".into());
        }
    });
}
