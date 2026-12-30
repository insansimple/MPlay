//! Kontroler mode audio player (Plan 08): antrian `VecModel`, persistensi playlist SQLite,
//! dan pembacaan metadata & cover art di thread background.

use std::{
    cell::RefCell,
    path::Path,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicI64, Ordering},
    },
    thread,
};

use slint::{ComponentHandle, Image, Model, ModelRc, Timer, VecModel};

use crate::{
    domain::{
        audio::{EqualizerState, QueueItem, QueueState, ShuffleMode},
        media_kind::MediaKind,
        playback::{PlaybackEngine, RepeatMode, format_time_hms},
    },
    infra::audio_meta,
    ui::{EqBandUi, MainWindow, QueueRow, StatusTone},
};

use super::{AppState, audio_eq, audio_playlist, shell};

pub use audio_playlist::drain_loaded_queue;

static NEXT_TEMP_ID: AtomicI64 = AtomicI64::new(1);

pub struct AudioUiState {
    pub queue: QueueState,
    pub eq: EqualizerState,
    pub queue_model: Rc<VecModel<QueueRow>>,
    pub eq_model: Rc<VecModel<EqBandUi>>,
    pub pending_loaded_queue: Arc<Mutex<Option<Vec<QueueItem>>>>,
    pub eq_debounce_timer: Timer,
    pub last_sent_af: String,
    pub ended_handled: bool,
}

impl Default for AudioUiState {
    fn default() -> Self {
        let eq = EqualizerState::default();
        let eq_rows = audio_eq::build_eq_rows(&eq);
        Self {
            queue: QueueState::default(),
            eq,
            queue_model: Rc::new(VecModel::default()),
            eq_model: Rc::new(VecModel::from(eq_rows)),
            pending_loaded_queue: Arc::new(Mutex::new(None)),
            eq_debounce_timer: Timer::default(),
            last_sent_af: String::new(),
            ended_handled: false,
        }
    }
}

pub fn wire_audio_view(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    audio: &Rc<RefCell<AudioUiState>>,
) {
    {
        let a = audio.borrow();
        ui.set_queue_items(ModelRc::from(a.queue_model.clone()));
        audio_eq::init_eq_ui(ui, &a.eq, &a.eq_model);
        ui.set_shuffle_enabled(a.queue.shuffle() == ShuffleMode::On);
        ui.set_repeat_label(repeat_label(a.queue.repeat()).into());
    }

    wire_queue_actions(ui, state, audio);
    wire_queue_row_ops(ui, state, audio);
    audio_eq::wire_eq_callbacks(ui, state, audio);
    audio_playlist::load_saved_playlist_async(state, audio);
}

pub fn on_audio_opened(ui: &MainWindow, state: &Rc<RefCell<AppState>>, path: &Path) {
    let audio = Rc::clone(&state.borrow().audio_ui);
    let item = {
        let mut a = audio.borrow_mut();
        if let Some(pos) = a.queue.items().iter().position(|it| it.path == path) {
            let prev = a.queue.current_index();
            a.queue.set_current(pos);
            update_active_rows(&a.queue_model, prev, Some(pos));
            a.queue.current().cloned()
        } else {
            let prev = a.queue.current_index();
            let it = make_queue_item(path);
            let new_idx = a.queue.len();
            a.queue.push(it.clone());
            a.queue.set_current(new_idx);
            a.queue_model.push(to_queue_row(&it, true));
            update_active_rows(&a.queue_model, prev, Some(new_idx));
            Some(it)
        }
    };
    if let Some(it) = item {
        load_metadata_async(ui, &it.path);
    }
}

pub fn play_prev(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let audio = Rc::clone(&state.borrow().audio_ui);
    let (prev_idx, target) = {
        let mut a = audio.borrow_mut();
        let prev = a.queue.current_index();
        let item = a.queue.prev().cloned();
        let cur = a.queue.current_index();
        (prev, item.map(|it| (cur, it)))
    };
    apply_queue_selection(ui, state, &audio, prev_idx, target);
}

pub fn play_next(ui: &MainWindow, state: &Rc<RefCell<AppState>>, auto_advance: bool) {
    let audio = Rc::clone(&state.borrow().audio_ui);
    let (prev_idx, target) = {
        let mut a = audio.borrow_mut();
        a.ended_handled = false;
        let prev = a.queue.current_index();
        let item = a.queue.next(auto_advance).cloned();
        let cur = a.queue.current_index();
        (prev, item.map(|it| (cur, it)))
    };
    apply_queue_selection(ui, state, &audio, prev_idx, target);
}

/// Menangani perpindahan lagu otomatis saat lagu audio saat ini mencapai `PlaybackState::Ended`.
pub fn maybe_auto_advance(
    ui: &MainWindow,
    engine: &Rc<RefCell<crate::app::playback::PlaybackController<crate::infra::mpv::MpvEngine>>>,
    audio: &Rc<RefCell<AudioUiState>>,
    ended: bool,
) {
    if !ended {
        audio.borrow_mut().ended_handled = false;
        return;
    }
    if !ui.get_is_audio_mode() || audio.borrow().ended_handled {
        return;
    }
    let (prev_idx, target) = {
        let mut a = audio.borrow_mut();
        a.ended_handled = true;
        let prev = a.queue.current_index();
        let item = a.queue.next(true).cloned();
        let cur = a.queue.current_index();
        (prev, item.map(|it| (cur, it)))
    };
    let Some((cur, item)) = target else {
        return;
    };
    update_active_rows(&audio.borrow().queue_model, prev_idx, cur);
    ui.set_has_active_media(true);
    ui.set_active_media_title(item.title.clone().into());
    if engine.borrow().engine.is_available() {
        if let Err(err) = engine
            .borrow_mut()
            .load_media(item.path.clone(), MediaKind::Audio, 0.0)
        {
            shell::set_status(ui, &err.to_string(), StatusTone::Error);
        } else {
            load_metadata_async(ui, &item.path);
        }
    }
}

fn wire_queue_actions(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    audio: &Rc<RefCell<AudioUiState>>,
) {
    let weak = ui.as_weak();
    let st = Rc::clone(state);
    ui.on_queue_add_files_clicked(move || {
        if weak.upgrade().is_some() {
            super::input::pick_audio_files_async(&st);
        }
    });

    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let aud = Rc::clone(audio);
    ui.on_queue_save_playlist_clicked(move || {
        if let Some(win) = weak.upgrade() {
            audio_playlist::save_queue_to_sqlite(&win, &st, &aud);
        }
    });

    let weak = ui.as_weak();
    let aud = Rc::clone(audio);
    ui.on_queue_clear_clicked(move || {
        if weak.upgrade().is_some() {
            let mut a = aud.borrow_mut();
            a.queue.clear();
            a.queue_model.set_vec(Vec::new());
        }
    });

    let weak = ui.as_weak();
    let aud = Rc::clone(audio);
    ui.on_queue_toggle_shuffle(move || {
        if let Some(win) = weak.upgrade() {
            let mode = aud.borrow_mut().queue.toggle_shuffle();
            win.set_shuffle_enabled(mode == ShuffleMode::On);
        }
    });

    let weak = ui.as_weak();
    let aud = Rc::clone(audio);
    ui.on_queue_cycle_repeat(move || {
        if let Some(win) = weak.upgrade() {
            let mode = aud.borrow_mut().queue.cycle_repeat();
            win.set_repeat_label(repeat_label(mode).into());
        }
    });
}

fn wire_queue_row_ops(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    audio: &Rc<RefCell<AudioUiState>>,
) {
    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let aud = Rc::clone(audio);
    ui.on_queue_play_row(move |idx| {
        let (Some(win), Ok(u)) = (weak.upgrade(), usize::try_from(idx)) else {
            return;
        };
        let (prev, target) = {
            let mut a = aud.borrow_mut();
            let prev = a.queue.current_index();
            let item = a.queue.set_current(u).cloned();
            (prev, item.map(|it| (Some(u), it)))
        };
        apply_queue_selection(&win, &st, &aud, prev, target);
    });

    let aud = Rc::clone(audio);
    ui.on_queue_move_up(move |idx| {
        let Ok(u) = usize::try_from(idx) else {
            return;
        };
        let mut a = aud.borrow_mut();
        if a.queue.move_up(u) {
            swap_model_rows(&a.queue_model, u, u - 1, a.queue.current_index());
        }
    });

    let aud = Rc::clone(audio);
    ui.on_queue_move_down(move |idx| {
        let Ok(u) = usize::try_from(idx) else {
            return;
        };
        let mut a = aud.borrow_mut();
        if a.queue.move_down(u) {
            swap_model_rows(&a.queue_model, u, u + 1, a.queue.current_index());
        }
    });

    let aud = Rc::clone(audio);
    ui.on_queue_remove_row(move |idx| {
        let Ok(u) = usize::try_from(idx) else {
            return;
        };
        let mut a = aud.borrow_mut();
        if a.queue.remove(u).is_some() {
            a.queue_model.remove(u);
            if let Some(cur) = a.queue.current_index()
                && let Some(mut row) = a.queue_model.row_data(cur)
            {
                row.active = true;
                a.queue_model.set_row_data(cur, row);
            }
        }
    });
}

fn load_metadata_async(ui: &MainWindow, path: &Path) {
    let weak = ui.as_weak();
    let path_buf = path.to_path_buf();
    thread::spawn(move || {
        let meta = audio_meta::extract_fallback_metadata(&path_buf);
        let dispatch = slint::invoke_from_event_loop(move || {
            let Some(win) = weak.upgrade() else {
                return;
            };
            let tech = meta.tech_summary();
            win.set_audio_artist_text(meta.artist.into());
            win.set_audio_album_text(meta.album.into());
            win.set_audio_tech_text(tech.into());
            if let Some(cover) = meta.cover_path {
                match Image::load_from_path(&cover) {
                    Ok(img) => {
                        win.set_audio_cover_image(img);
                        win.set_audio_has_cover(true);
                    }
                    Err(err) => {
                        tracing::trace!(error = %err, "gagal memuat cover art folder");
                        win.set_audio_has_cover(false);
                    }
                }
            } else {
                win.set_audio_has_cover(false);
            }
        });
        if let Err(err) = dispatch {
            tracing::trace!(error = %err, "gagal mengirim metadata audio ke UI");
        }
    });
}

fn apply_queue_selection(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    audio: &Rc<RefCell<AudioUiState>>,
    prev: Option<usize>,
    target: Option<(Option<usize>, QueueItem)>,
) {
    let Some((cur, item)) = target else {
        return;
    };
    update_active_rows(&audio.borrow().queue_model, prev, cur);
    ui.set_has_active_media(true);
    ui.set_is_audio_mode(true);
    ui.set_active_media_title(item.title.clone().into());
    let st = state.borrow();
    if st.playback.borrow().engine.is_available() {
        if let Err(err) =
            st.playback
                .borrow_mut()
                .load_media(item.path.clone(), MediaKind::Audio, 0.0)
        {
            shell::set_status(ui, &err.to_string(), StatusTone::Error);
        } else {
            load_metadata_async(ui, &item.path);
        }
    }
}

pub fn append_queue_files(audio: &Rc<RefCell<AudioUiState>>, files: Vec<std::path::PathBuf>) {
    let mut a = audio.borrow_mut();
    for path in files {
        let it = make_queue_item(&path);
        let is_active = a.queue.is_empty();
        a.queue.push(it.clone());
        a.queue_model.push(to_queue_row(&it, is_active));
    }
}

fn make_queue_item(path: &Path) -> QueueItem {
    let meta = audio_meta::extract_fallback_metadata(path);
    QueueItem {
        id: NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed),
        path: path.to_path_buf(),
        title: meta.title,
        artist: meta.artist,
        duration_ms: 0,
    }
}

pub fn to_queue_row(item: &QueueItem, active: bool) -> QueueRow {
    QueueRow {
        id: i32::try_from(item.id).unwrap_or(0),
        title: item.title.clone().into(),
        artist: item.artist.clone().into(),
        duration_text: format_dur_opt(item.duration_ms).into(),
        active,
    }
}

fn update_active_rows(model: &Rc<VecModel<QueueRow>>, prev: Option<usize>, next: Option<usize>) {
    if prev == next {
        return;
    }
    if let Some(p) = prev
        && let Some(mut row) = model.row_data(p)
    {
        row.active = false;
        model.set_row_data(p, row);
    }
    if let Some(n) = next
        && let Some(mut row) = model.row_data(n)
    {
        row.active = true;
        model.set_row_data(n, row);
    }
}

fn swap_model_rows(model: &Rc<VecModel<QueueRow>>, a: usize, b: usize, active: Option<usize>) {
    let (Some(mut ra), Some(mut rb)) = (model.row_data(a), model.row_data(b)) else {
        return;
    };
    ra.active = active == Some(b);
    rb.active = active == Some(a);
    model.set_row_data(a, rb);
    model.set_row_data(b, ra);
}

fn format_dur_opt(duration_ms: i64) -> String {
    if duration_ms <= 0 {
        String::new()
    } else {
        format_time_hms((duration_ms as f64) / 1000.0)
    }
}

pub(super) fn repeat_label(mode: RepeatMode) -> &'static str {
    let en = crate::domain::i18n::active_language().is_en();
    match mode {
        RepeatMode::Off => {
            if en {
                "Repeat: Off"
            } else {
                "Ulang: Mati"
            }
        }
        RepeatMode::Playlist => {
            if en {
                "Repeat: All"
            } else {
                "Ulang: Daftar"
            }
        }
        RepeatMode::Single => {
            if en {
                "Repeat: One"
            } else {
                "Ulang: Satu"
            }
        }
    }
}
