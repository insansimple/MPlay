//! Pembentuk model baris UI & status badge untuk dialog Unduh Awal Engine Runtime.

use std::{cell::RefCell, rc::Rc};

use slint::VecModel;

use crate::{
    domain::{
        i18n,
        runtime_setup::{
            EngineInstallStatus, EnginePackageSpec, all_engine_specs, progress_ratio,
            spec_for_kind_and_gpu,
        },
    },
    ui::{EngineRow, MainWindow, StatusTone},
};

use super::{AppState, settings_view};

pub(super) fn sync_engine_rows_to_ui(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let st = state.borrow();
    let es = st.engine_setup_ui.borrow();
    let gpu_name = es.gpu_name.as_deref();
    let mut missing = 0usize;
    let mut busy_any = false;

    let rows: Vec<EngineRow> = all_engine_specs()
        .iter()
        .map(|base| {
            let spec = spec_for_kind_and_gpu(base.kind, gpu_name);
            let status = es
                .statuses
                .get(&spec.kind)
                .cloned()
                .unwrap_or(EngineInstallStatus::Missing);
            build_engine_row(spec, &status, &mut missing, &mut busy_any)
        })
        .collect();

    win.set_engine_rows(Rc::new(VecModel::from(rows)).into());
    win.set_engine_missing_count(i32::try_from(missing).unwrap_or(0));
    win.set_engine_any_busy(busy_any);
}

fn build_engine_row(
    spec: &EnginePackageSpec,
    status: &EngineInstallStatus,
    missing: &mut usize,
    busy_any: &mut bool,
) -> EngineRow {
    let ui = describe_engine_status(status, missing, busy_any);
    EngineRow {
        id: spec.kind.id().into(),
        name: spec.display_name.into(),
        role: spec.role_summary.into(),
        license: spec.license_label.into(),
        size_text: settings_view::format_bytes(spec.approx_size_bytes).into(),
        status_text: ui.text.into(),
        status_tone: ui.tone,
        busy: ui.busy,
        indeterminate: ui.indet,
        progress: ui.prog,
        installed: ui.installed,
        can_retry: ui.can_retry,
    }
}

struct StatusUi {
    text: String,
    tone: StatusTone,
    busy: bool,
    indet: bool,
    prog: f32,
    installed: bool,
    can_retry: bool,
}

impl StatusUi {
    fn ready() -> Self {
        Self {
            text: i18n::tr("Tersedia", "Available").into(),
            tone: StatusTone::Ok,
            busy: false,
            indet: false,
            prog: 1.0,
            installed: true,
            can_retry: false,
        }
    }

    fn missing_or_err(text: String, tone: StatusTone, can_retry: bool) -> Self {
        Self {
            text,
            tone,
            busy: false,
            indet: false,
            prog: 0.0,
            installed: false,
            can_retry,
        }
    }

    fn working(text: String, indet: bool, prog: f32) -> Self {
        Self {
            text,
            tone: StatusTone::Info,
            busy: true,
            indet,
            prog,
            installed: false,
            can_retry: false,
        }
    }
}

fn describe_engine_status(
    status: &EngineInstallStatus,
    missing: &mut usize,
    busy_any: &mut bool,
) -> StatusUi {
    match status {
        EngineInstallStatus::Available(_) => StatusUi::ready(),
        EngineInstallStatus::NeedsGpuUpgrade(gpu) => {
            *missing += 1;
            StatusUi::missing_or_err(
                format!(
                    "{} ({} {gpu})",
                    i18n::tr("Hanya CPU", "CPU only"),
                    i18n::tr("unduh Vulkan untuk", "download Vulkan for")
                ),
                StatusTone::Warn,
                false,
            )
        }
        EngineInstallStatus::Missing => {
            *missing += 1;
            StatusUi::missing_or_err(
                i18n::tr("Belum ada", "Missing").into(),
                StatusTone::Warn,
                false,
            )
        }
        EngineInstallStatus::Downloading { downloaded, total } => {
            *busy_any = true;
            let r = progress_ratio(*downloaded, *total);
            let txt = if *total > 0 {
                format!(
                    "{} {}%",
                    i18n::tr("Mengunduh", "Downloading"),
                    (r * 100.0).round() as i32
                )
            } else {
                i18n::tr("Menghubungkan...", "Connecting...").into()
            };
            StatusUi::working(txt, *total == 0, r)
        }
        EngineInstallStatus::Verifying => {
            *busy_any = true;
            StatusUi::working(
                i18n::tr("Verifikasi SHA-256...", "Verifying SHA-256...").into(),
                true,
                0.9,
            )
        }
        EngineInstallStatus::Extracting => {
            *busy_any = true;
            StatusUi::working(
                i18n::tr("Mengekstrak...", "Extracting...").into(),
                true,
                0.95,
            )
        }
        EngineInstallStatus::Failed(msg) => {
            *missing += 1;
            StatusUi::missing_or_err(
                format!("{}: {msg}", i18n::tr("Gagal", "Failed")),
                StatusTone::Error,
                true,
            )
        }
    }
}
