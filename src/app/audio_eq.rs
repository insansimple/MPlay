//! Wiring equalizer grafis 10-band (`EqualizerPanel`) ke `PlaybackEngine` dengan debounce
//! agar perubahan slider tidak mem-flush filter graph `lavfi` terlalu sering (menghindari audio patah-patah).

use std::{cell::RefCell, rc::Rc, time::Duration};

use slint::{ComponentHandle, Model, ModelRc, TimerMode, VecModel};

use crate::{
    domain::{
        audio::{EQ_BAND_COUNT, EQ_FREQ_LABELS, EqualizerPreset, EqualizerState},
        playback::{PlaybackCommand, PlaybackEngine},
    },
    ui::{EqBandUi, MainWindow, StatusTone},
};

use super::{AppState, audio_view::AudioUiState, video_view};

const EQ_DEBOUNCE_MS: u64 = 120;

pub fn init_eq_ui(ui: &MainWindow, eq: &EqualizerState, model: &Rc<VecModel<EqBandUi>>) {
    ui.set_eq_bands(ModelRc::from(model.clone()));
    ui.set_eq_enabled(eq.enabled);
    ui.set_active_preset(eq.preset.label_localized().into());
}

pub fn wire_eq_callbacks(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    audio: &Rc<RefCell<AudioUiState>>,
) {
    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let aud = Rc::clone(audio);
    ui.on_eq_toggle_enabled(move || {
        if let Some(win) = weak.upgrade() {
            let filter = {
                let mut a = aud.borrow_mut();
                a.eq.enabled = !a.eq.enabled;
                win.set_eq_enabled(a.eq.enabled);
                a.eq.build_mpv_af_filter()
            };
            push_eq_filter_now(&win, &st, &aud, filter);
        }
    });

    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let aud = Rc::clone(audio);
    ui.on_eq_preset_selected(move |label| {
        if let Some(win) = weak.upgrade() {
            let preset = preset_from_label(label.as_str());
            let filter = {
                let mut a = aud.borrow_mut();
                if preset == EqualizerPreset::Custom {
                    return;
                }
                a.eq.apply_preset(preset);
                win.set_active_preset(preset.label_localized().into());
                sync_eq_model(&a.eq_model, &a.eq);
                a.eq.build_mpv_af_filter()
            };
            push_eq_filter_now(&win, &st, &aud, filter);
        }
    });

    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let aud = Rc::clone(audio);
    ui.on_eq_band_changed(move |idx, val| {
        let (Some(win), Ok(u)) = (weak.upgrade(), usize::try_from(idx)) else {
            return;
        };
        let next_db = f64::from(val);
        let changed = {
            let mut a = aud.borrow_mut();
            if (a.eq.bands[u] - next_db).abs() < 0.05 {
                false
            } else {
                a.eq.set_band(u, next_db);
                win.set_active_preset(EqualizerPreset::Custom.label_localized().into());
                update_eq_row(&a.eq_model, u, a.eq.bands[u]);
                true
            }
        };
        if changed {
            schedule_eq_filter(&win, &st, &aud);
        }
    });

    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let aud = Rc::clone(audio);
    ui.on_eq_reset_clicked(move || {
        if let Some(win) = weak.upgrade() {
            let filter = {
                let mut a = aud.borrow_mut();
                a.eq.reset();
                win.set_active_preset(EqualizerPreset::Flat.label_localized().into());
                sync_eq_model(&a.eq_model, &a.eq);
                a.eq.build_mpv_af_filter()
            };
            push_eq_filter_now(&win, &st, &aud, filter);
        }
    });
}

#[must_use]
pub fn build_eq_rows(eq: &EqualizerState) -> Vec<EqBandUi> {
    (0..EQ_BAND_COUNT)
        .map(|i| EqBandUi {
            freq_label: EQ_FREQ_LABELS[i].into(),
            db: eq.bands[i] as f32,
            db_text: format_db(eq.bands[i]).into(),
        })
        .collect()
}

fn schedule_eq_filter(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    audio: &Rc<RefCell<AudioUiState>>,
) {
    let weak = ui.as_weak();
    let st = Rc::downgrade(state);
    let aud = Rc::downgrade(audio);
    let timer = &audio.borrow().eq_debounce_timer;
    timer.stop();
    timer.start(
        TimerMode::SingleShot,
        Duration::from_millis(EQ_DEBOUNCE_MS),
        move || {
            if let (Some(win), Some(st_rc), Some(aud_rc)) =
                (weak.upgrade(), st.upgrade(), aud.upgrade())
            {
                let filter = aud_rc.borrow().eq.build_mpv_af_filter();
                push_eq_filter_now(&win, &st_rc, &aud_rc, filter);
            }
        },
    );
}

fn push_eq_filter_now(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    audio: &Rc<RefCell<AudioUiState>>,
    filter: String,
) {
    {
        let mut a = audio.borrow_mut();
        a.eq_debounce_timer.stop();
        if a.last_sent_af == filter {
            return;
        }
        a.last_sent_af = filter.clone();
    }
    if state.borrow().playback.borrow().engine.is_available()
        && let Err(err) = state
            .borrow()
            .playback
            .borrow_mut()
            .send(PlaybackCommand::SetAudioFilter(filter))
    {
        video_view::notify_status(ui, state, err.to_string(), StatusTone::Warn);
    }
}

fn sync_eq_model(model: &Rc<VecModel<EqBandUi>>, eq: &EqualizerState) {
    for (i, &band) in eq.bands.iter().enumerate().take(EQ_BAND_COUNT) {
        update_eq_row(model, i, band);
    }
}

fn update_eq_row(model: &Rc<VecModel<EqBandUi>>, idx: usize, db: f64) {
    if let Some(mut row) = model.row_data(idx) {
        row.db = db as f32;
        row.db_text = format_db(db).into();
        model.set_row_data(idx, row);
    }
}

fn format_db(db: f64) -> String {
    if db >= 0.05 {
        format!("+{db:.1}")
    } else if db <= -0.05 {
        format!("{db:.1}")
    } else {
        "0.0".into()
    }
}

fn preset_from_label(label: &str) -> EqualizerPreset {
    EqualizerPreset::ALL
        .into_iter()
        .find(|p| p.label_id() == label || p.label_en() == label)
        .unwrap_or(EqualizerPreset::Custom)
}
