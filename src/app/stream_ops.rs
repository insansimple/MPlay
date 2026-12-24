//! Operasi background streaming Radio & TV (Plan 12): load SQLite, import M3U/XMLTV,
//! tambah saluran manual, segarkan sumber, dan batch health check.

use std::{
    cell::RefCell,
    collections::HashSet,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{SystemTime, UNIX_EPOCH},
};

use slint::Model;

use crate::{
    domain::stream::{Channel, EpgProgram, StreamKind, StreamStatus},
    infra::{
        http::HttpClient,
        storage::{StorageWorker, stream_repo::NewStreamSource},
        stream_sync::{
            DEFAULT_HEALTH_CONCURRENCY, check_channels_streaming, fetch_and_parse_epg,
            fetch_and_parse_m3u,
        },
    },
    ui::{ChannelRow, EpgRow, MainWindow, StatusTone},
};

use super::{AppState, shell, stream_list, stream_view::StreamUiState};

pub const ALL_GROUPS_LABEL: &str = "Semua grup";
const MANUAL_SOURCE_LOC: &str = "mplay://manual";
const MANUAL_SOURCE_NAME: &str = "Saluran Manual";

pub struct LoadedStreamState {
    pub channels: Vec<Channel>,
    pub notice: Option<(String, StatusTone)>,
}

pub enum HealthUpdate {
    Item(i64, StreamStatus),
    Finished { canceled: bool },
}

type LoadedSlot = Arc<Mutex<Option<Result<LoadedStreamState, String>>>>;
type HealthSlot = Arc<Mutex<Vec<HealthUpdate>>>;

#[derive(Default)]
pub struct AsyncStreamSlots {
    pub loaded: LoadedSlot,
    pub health: HealthSlot,
    pub epg: Arc<Mutex<Option<Vec<EpgProgram>>>>,
    pub error: Arc<Mutex<Option<String>>>,
}

pub fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

pub fn load_from_db_async(storage: &Rc<StorageWorker>, slots: &AsyncStreamSlots) {
    let slot = Arc::clone(&slots.loaded);
    if let Err(err) = storage.submit(Box::new(move |db| {
        let res = db
            .list_channels(None)
            .map(|channels| LoadedStreamState {
                channels,
                notice: None,
            })
            .map_err(|e| e.to_string());
        if let Ok(mut g) = slot.lock() {
            *g = Some(res);
        }
    })) {
        tracing::warn!(error = %err, "gagal mengirim tugas muat saluran");
    }
}

pub fn import_m3u_async(
    storage: &Rc<StorageWorker>,
    slots: &AsyncStreamSlots,
    name: String,
    location: String,
    user_agent: Option<String>,
) {
    let storage = Rc::clone(storage);
    let slot = Arc::clone(&slots.loaded);
    let err_slot = Arc::clone(&slots.error);
    let (tx, rx) = std::sync::mpsc::channel();
    let loc_clone = location.clone();
    let ua_clone = user_agent.clone();
    thread::spawn(move || {
        let res = HttpClient::new()
            .and_then(|cli| fetch_and_parse_m3u(&cli, &loc_clone, None, ua_clone.as_deref()))
            .map_err(|e| e.to_string());
        let _ = tx.send(res);
    });

    // Tunggu di thread worker storage agar thread UI tidak pernah terblokir.
    if let Err(err) = storage.submit(Box::new(move |db| {
        let report = match rx.recv() {
            Ok(Ok(rep)) => rep,
            Ok(Err(msg)) => {
                if let Ok(mut g) = err_slot.lock() {
                    *g = Some(msg);
                }
                return;
            }
            Err(_) => {
                if let Ok(mut g) = err_slot.lock() {
                    *g = Some("gagal menerima hasil import M3U".into());
                }
                return;
            }
        };
        let src_name = if name.trim().is_empty() {
            location.rsplit(['/', '\\']).next().unwrap_or("Playlist")
        } else {
            name.trim()
        };
        let save_res = db
            .upsert_stream_source(&NewStreamSource {
                name: src_name,
                source_type: "m3u",
                url_or_path: location.trim(),
                user_agent: user_agent.as_deref(),
                auto_refresh: false,
            })
            .and_then(|src| db.sync_channels_for_source(src.id, &report.channels))
            .and_then(|count| db.list_channels(None).map(|channels| (count, channels)));

        let out = save_res
            .map(|(count, channels)| LoadedStreamState {
                channels,
                notice: Some((
                    format!("Playlist diimpor ({count} saluran)"),
                    StatusTone::Ok,
                )),
            })
            .map_err(|e| e.to_string());
        if let Ok(mut g) = slot.lock() {
            *g = Some(out);
        }
    })) {
        tracing::warn!(error = %err, "gagal menyimpan hasil import M3U");
    }
}

pub fn import_epg_async(
    storage: &Rc<StorageWorker>,
    slots: &AsyncStreamSlots,
    name: String,
    location: String,
    user_agent: Option<String>,
) {
    let storage = Rc::clone(storage);
    let epg_slot = Arc::clone(&slots.epg);
    let err_slot = Arc::clone(&slots.error);
    let (tx, rx) = std::sync::mpsc::channel();
    let loc_clone = location.clone();
    let ua_clone = user_agent.clone();
    thread::spawn(move || {
        let res = HttpClient::new()
            .and_then(|cli| fetch_and_parse_epg(&cli, &loc_clone, ua_clone.as_deref()))
            .map_err(|e| e.to_string());
        let _ = tx.send(res);
    });

    if let Err(err) = storage.submit(Box::new(move |db| {
        let guide = match rx.recv() {
            Ok(Ok(g)) => g,
            Ok(Err(msg)) => {
                if let Ok(mut g) = err_slot.lock() {
                    *g = Some(msg);
                }
                return;
            }
            Err(_) => return,
        };
        let src_name = if name.trim().is_empty() {
            "Panduan EPG"
        } else {
            name.trim()
        };
        let _ = db.upsert_stream_source(&NewStreamSource {
            name: src_name,
            source_type: "epg",
            url_or_path: location.trim(),
            user_agent: user_agent.as_deref(),
            auto_refresh: false,
        });
        let all: Vec<EpgProgram> = guide.programs().to_vec();
        let prune = now_unix_secs() - 3600;
        if let Err(e) = db.sync_epg_programs(&all, prune) {
            if let Ok(mut g) = err_slot.lock() {
                *g = Some(e.to_string());
            }
            return;
        }
        if let Ok(mut g) = epg_slot.lock() {
            *g = Some(all);
        }
    })) {
        tracing::warn!(error = %err, "gagal menyimpan panduan EPG");
    }
}

pub fn add_manual_channel_async(
    storage: &Rc<StorageWorker>,
    slots: &AsyncStreamSlots,
    ch: Channel,
) {
    let slot = Arc::clone(&slots.loaded);
    if let Err(err) = storage.submit(Box::new(move |db| {
        let res = db
            .upsert_stream_source(&NewStreamSource {
                name: MANUAL_SOURCE_NAME,
                source_type: "m3u",
                url_or_path: MANUAL_SOURCE_LOC,
                user_agent: None,
                auto_refresh: false,
            })
            .and_then(|src| {
                let mut existing = db.list_channels(Some(src.id))?;
                existing.push(ch);
                db.sync_channels_for_source(src.id, &existing)?;
                db.list_channels(None)
            })
            .map(|channels| LoadedStreamState {
                channels,
                notice: Some(("Saluran manual ditambahkan".into(), StatusTone::Ok)),
            })
            .map_err(|e| e.to_string());
        if let Ok(mut g) = slot.lock() {
            *g = Some(res);
        }
    })) {
        tracing::warn!(error = %err, "gagal menambah saluran manual");
    }
}

pub fn start_health_check(
    channels: Vec<Channel>,
    cancel: Arc<AtomicBool>,
    slots: &AsyncStreamSlots,
) {
    cancel.store(false, Ordering::SeqCst);
    if let Ok(mut g) = slots.health.lock() {
        g.clear();
    }
    let slot = Arc::clone(&slots.health);
    thread::spawn(move || {
        let (tx, rx) = mpsc::channel();
        let cancel_worker = Arc::clone(&cancel);
        let slot_forward = Arc::clone(&slot);
        let forwarder = thread::spawn(move || {
            for (id, status) in rx {
                if let Ok(mut g) = slot_forward.lock() {
                    g.push(HealthUpdate::Item(id, status));
                }
            }
        });
        check_channels_streaming(&channels, DEFAULT_HEALTH_CONCURRENCY, cancel_worker, &tx);
        drop(tx);
        let _ = forwarder.join();
        let canceled = cancel.load(Ordering::SeqCst);
        if let Ok(mut g) = slot.lock() {
            g.push(HealthUpdate::Finished { canceled });
        }
    });
}

pub fn start_channel_check(ui: &MainWindow, stream: &Rc<RefCell<StreamUiState>>) {
    let channels: Vec<Channel> = {
        let mut s = stream.borrow_mut();
        let target_ids: HashSet<i64> = s.filtered_ids.iter().copied().collect();
        let list: Vec<Channel> = if target_ids.is_empty() {
            s.all_channels.clone()
        } else {
            s.all_channels
                .iter()
                .filter(|c| target_ids.contains(&c.id))
                .cloned()
                .collect()
        };
        if list.is_empty() {
            return;
        }
        for ch in &mut s.all_channels {
            if target_ids.is_empty() || target_ids.contains(&ch.id) {
                ch.status = StreamStatus::Checking;
            }
        }
        for idx in 0..s.channels_model.row_count() {
            if let Some(mut row) = s.channels_model.row_data(idx) {
                row.status_label = StreamStatus::Checking.label_id().into();
                row.status_tone = status_tone(StreamStatus::Checking);
                s.channels_model.set_row_data(idx, row);
            }
        }
        s.checking = true;
        s.check_done = 0;
        s.check_total = list.len();
        list
    };
    let total = channels.len();
    let label = format!("Diperiksa 0/{total}");
    let mut d = ui.get_radio_tv();
    d.checking = true;
    d.count_text = label.clone().into();
    ui.set_radio_tv(d);
    let cancel = Arc::clone(&stream.borrow().health_cancel);
    start_health_check(channels, cancel, &stream.borrow().slots);
    shell::set_status(ui, &label, StatusTone::Info);
}

pub fn cancel_channel_check(ui: &MainWindow, stream: &Rc<RefCell<StreamUiState>>) {
    stream.borrow().health_cancel.store(true, Ordering::SeqCst);
    let (done, total) = {
        let mut s = stream.borrow_mut();
        s.checking = false;
        (s.check_done, s.check_total)
    };
    let mut d = ui.get_radio_tv();
    d.checking = false;
    ui.set_radio_tv(d);
    stream_list::apply_filter_to_ui(ui, stream);
    shell::set_status(
        ui,
        &format!("Pemeriksaan dibatalkan ({done}/{total})"),
        StatusTone::Neutral,
    );
}

pub fn apply_health_results(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    stream: &Rc<RefCell<StreamUiState>>,
    updates: Vec<HealthUpdate>,
) {
    let mut persisted = Vec::new();
    let mut finished_canceled = None;
    let (done, total, shown, all_total, still_checking) = {
        let mut s = stream.borrow_mut();
        for upd in updates {
            match upd {
                HealthUpdate::Item(id, st) => {
                    s.check_done = s.check_done.saturating_add(1).min(s.check_total);
                    if let Some(ch) = s.all_channels.iter_mut().find(|c| c.id == id) {
                        ch.status = st;
                    }
                    if let Some(idx) = s.filtered_ids.iter().position(|cid| *cid == id)
                        && let Some(mut row) = s.channels_model.row_data(idx)
                    {
                        row.status_label = st.label_id().into();
                        row.status_tone = status_tone(st);
                        s.channels_model.set_row_data(idx, row);
                    }
                    persisted.push((id, st));
                }
                HealthUpdate::Finished { canceled } => {
                    s.checking = false;
                    finished_canceled = Some(canceled);
                }
            }
        }
        (
            s.check_done,
            s.check_total,
            s.filtered_ids.len(),
            s.all_channels.len(),
            s.checking,
        )
    };
    if !persisted.is_empty() {
        persist_health_results_async(&state.borrow().storage, persisted);
    }
    let mut d = ui.get_radio_tv();
    d.checking = still_checking;
    if finished_canceled.is_some() {
        d.count_text = format!("{shown} / {all_total} saluran").into();
        ui.set_radio_tv(d);
        shell::set_status(
            ui,
            &format!("Selesai diperiksa {done}/{total}"),
            StatusTone::Ok,
        );
    } else if still_checking {
        let label = format!("Diperiksa {done}/{total}");
        d.count_text = label.clone().into();
        ui.set_radio_tv(d);
        shell::set_status(ui, &label, StatusTone::Info);
    } else {
        ui.set_radio_tv(d);
    }
}

pub fn persist_favorite_async(storage: &Rc<StorageWorker>, id: i64, fav: bool) {
    if let Err(err) = storage.submit(Box::new(move |db| {
        if let Err(e) = db.set_channel_favorite(id, fav) {
            tracing::warn!(error = %e, "gagal menyimpan favorit saluran");
        }
    })) {
        tracing::warn!(error = %err, "gagal mengirim tugas favorit");
    }
}

pub fn persist_health_results_async(
    storage: &Rc<StorageWorker>,
    results: Vec<(i64, StreamStatus)>,
) {
    if let Err(err) = storage.submit(Box::new(move |db| {
        for (id, status) in results {
            if let Err(e) = db.update_channel_status(id, status) {
                tracing::trace!(error = %e, "gagal memperbarui status saluran");
            }
        }
    })) {
        tracing::warn!(error = %err, "gagal mengirim hasil health check");
    }
}

pub fn to_channel_row(
    ch: &Channel,
    now_text: String,
    next_text: String,
    active: bool,
) -> ChannelRow {
    ChannelRow {
        id: i32::try_from(ch.id).unwrap_or(0),
        name: ch.name.clone().into(),
        group: ch.group_title.clone().into(),
        is_radio: ch.kind == StreamKind::Radio,
        is_favorite: ch.is_favorite,
        status_label: ch.status.label_id().into(),
        status_tone: status_tone(ch.status),
        now_text: now_text.into(),
        next_text: next_text.into(),
        has_logo: false,
        logo: slint::Image::default(),
        active,
    }
}

pub fn status_tone(status: StreamStatus) -> StatusTone {
    match status {
        StreamStatus::Live => StatusTone::Ok,
        StreamStatus::Checking | StreamStatus::Buffering => StatusTone::Info,
        StreamStatus::Offline => StatusTone::Warn,
        StreamStatus::Error => StatusTone::Error,
        StreamStatus::Unknown => StatusTone::Neutral,
    }
}

pub fn to_epg_row(p: &EpgProgram) -> EpgRow {
    EpgRow {
        time_range: format!("{} - {}", fmt_hhmm(p.start_ts), fmt_hhmm(p.end_ts)).into(),
        title: p.title.clone().into(),
        description: p.description.clone().unwrap_or_default().into(),
    }
}

fn fmt_hhmm(ts: i64) -> String {
    let day_secs = ts.rem_euclid(86_400);
    let h = day_secs / 3600;
    let m = (day_secs % 3600) / 60;
    format!("{h:02}:{m:02}")
}
