//! Terjemahan langsung berkas/daftar segmen subtitle yang sudah ada ke Bahasa Indonesia.

use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, Mutex, atomic::Ordering},
    thread,
};

use crate::{
    domain::subtitle::{
        ComputeBackend, DecodingMode, SubtitleCue, SubtitleFormat, SubtitleTask, TranslationStyle,
        cleanup::{DEFAULT_MAX_LINE_CHARS, clean_cues},
        format::serialize,
        model_catalog::language_label_to_code,
        translate::detect_cues_language,
    },
    infra::llama_translate::{TranslateOptions, translate_cues},
    ui::{MainWindow, StatusTone, VideoViewState},
};

use super::{
    AppState, shell,
    subtitle_gen::{GenUpdate, ensure_translator_ready, record_job_start},
    subtitle_service::{resolve_unique_output_path, write_subtitle_no_overwrite},
    subtitle_view::SubtitleUiState,
};

pub(super) struct ParsedGenConfig {
    pub stt_language: Option<String>,
    pub source_lang: Option<String>,
    pub target_lang: String,
    pub task: SubtitleTask,
    pub style: TranslationStyle,
    pub backend: ComputeBackend,
    pub decoding_mode: DecodingMode,
}

pub(super) fn parse_generation_config(d: &crate::ui::AutoSubtitleData) -> ParsedGenConfig {
    let stt_language = language_label_to_code(d.language_label.as_str()).map(str::to_string);
    let source_lang = language_label_to_code(d.translate_source_label.as_str()).map(str::to_string);
    let target_lang = language_label_to_code(d.translate_target_label.as_str())
        .unwrap_or("id")
        .to_string();
    let task = if !d.translate_enabled {
        SubtitleTask::Transcribe
    } else if target_lang == "en" {
        SubtitleTask::TranslateToEnglish
    } else {
        SubtitleTask::TranslateToIndonesian
    };
    let style = TranslationStyle::from_label(d.style_label.as_str());
    let backend = match d.backend_label.as_str() {
        "GPU saja" | "GPU only" => ComputeBackend::Gpu,
        "CPU" => ComputeBackend::Cpu { threads: 0 },
        _ => ComputeBackend::Auto,
    };
    let decoding_mode = if matches!(d.speed_label.as_str(), "Akurat" | "Accurate") {
        DecodingMode::Accurate
    } else {
        DecodingMode::Fast
    };
    ParsedGenConfig {
        stt_language,
        source_lang,
        target_lang,
        task,
        style,
        backend,
        decoding_mode,
    }
}

pub fn start_existing_translation(
    win: &MainWindow,
    st: &Rc<RefCell<AppState>>,
    sref: &Rc<RefCell<SubtitleUiState>>,
) {
    let d = win.get_auto_subtitle();
    if d.running {
        shell::set_status(
            win,
            crate::domain::i18n::tr(
                "Proses subtitle masih berjalan",
                "Subtitle process is still running",
            ),
            StatusTone::Warn,
        );
        return;
    }

    let (cues, sub_path, media_path, format) = {
        let s = sref.borrow();
        (
            s.cues.clone(),
            s.subtitle_path.clone(),
            s.input_media_path.clone(),
            s.output_format,
        )
    };
    if cues.is_empty() {
        shell::set_status(
            win,
            crate::domain::i18n::tr(
                "Buka berkas SRT/VTT atau buat subtitle terlebih dahulu",
                "Open an SRT/VTT file or generate subtitles first",
            ),
            StatusTone::Warn,
        );
        return;
    }

    let mut cfg = parse_generation_config(&d);
    cfg.task = if cfg.target_lang == "en" {
        SubtitleTask::TranslateToEnglish
    } else {
        SubtitleTask::TranslateToIndonesian
    };
    let Some(Some(model_path)) = ensure_translator_ready(win, st, &d, cfg.task, None) else {
        return;
    };
    launch_translation_job(
        win, st, sref, d, cues, sub_path, media_path, format, cfg, model_path,
    );
}

#[allow(clippy::too_many_arguments)]
fn launch_translation_job(
    win: &MainWindow,
    st: &Rc<RefCell<AppState>>,
    sref: &Rc<RefCell<SubtitleUiState>>,
    d: crate::ui::AutoSubtitleData,
    cues: Vec<SubtitleCue>,
    sub_path: Option<PathBuf>,
    media_path: Option<PathBuf>,
    format: SubtitleFormat,
    cfg: ParsedGenConfig,
    model_path: PathBuf,
) {
    let output_path = resolve_unique_output_path(&build_translated_output_path(
        sub_path.as_deref(),
        media_path.as_deref(),
        format,
        &cfg.target_lang,
    ));
    let input_path = sub_path
        .or(media_path)
        .unwrap_or_else(|| output_path.clone());
    let model_id = model_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("translator")
        .to_string();
    let target_upper = cfg.target_lang.to_ascii_uppercase();
    set_translation_running_ui(win, d, &target_upper);

    let lang_s = cfg.source_lang.clone().unwrap_or_else(|| "auto".into());
    let job_id = record_job_start(st, &input_path, &output_path, &model_id, &lang_s, cfg.task);
    let user_threads = st.borrow().settings.worker_threads;
    let source_lang = cfg
        .source_lang
        .filter(|l| l != &cfg.target_lang)
        .or_else(|| detect_cues_language(&cues).map(str::to_string));
    let cancel = Arc::clone(&sref.borrow().gen_cancel);
    cancel.store(false, Ordering::SeqCst);
    let updates = Arc::clone(&sref.borrow().pending_gen_updates);
    spawn_translation_thread(TranslationRequest {
        cues,
        model_path,
        output_path,
        format,
        style: cfg.style,
        source_lang,
        target_lang: cfg.target_lang,
        threads: if user_threads == 0 { 4 } else { user_threads },
        prefer_gpu: cfg.backend != ComputeBackend::Cpu { threads: 0 },
        cancel,
        updates,
        job_id,
    });
}

fn set_translation_running_ui(
    win: &MainWindow,
    mut d: crate::ui::AutoSubtitleData,
    target_upper: &str,
) {
    d.running = true;
    d.progress = 0.05;
    d.stage_text = format!("Memuat model translasi ke {target_upper}...").into();
    d.error_detail = "".into();
    d.view_state = VideoViewState::Active;
    win.set_auto_subtitle(d);
    shell::set_status(
        win,
        &format!("Menerjemahkan subtitle ke {target_upper}..."),
        StatusTone::Info,
    );
}

struct TranslationRequest {
    cues: Vec<SubtitleCue>,
    model_path: PathBuf,
    output_path: PathBuf,
    format: SubtitleFormat,
    style: TranslationStyle,
    source_lang: Option<String>,
    target_lang: String,
    threads: u16,
    prefer_gpu: bool,
    cancel: Arc<std::sync::atomic::AtomicBool>,
    updates: Arc<Mutex<Vec<GenUpdate>>>,
    job_id: Arc<Mutex<Option<i64>>>,
}

fn spawn_translation_thread(req: TranslationRequest) {
    let target_upper = req.target_lang.to_ascii_uppercase();
    thread::spawn(move || {
        let res = translate_cues(
            req.cues,
            &TranslateOptions {
                model_path: &req.model_path,
                style: req.style,
                source_lang: req.source_lang.as_deref(),
                target_lang: &req.target_lang,
                threads: req.threads,
                prefer_gpu: req.prefer_gpu,
            },
            &req.cancel,
            |done, total, partial| {
                let frac = (done as f32) / (total.max(1) as f32);
                if let Ok(mut g) = req.updates.lock() {
                    g.push(GenUpdate::Progress {
                        progress: 0.08 + frac * 0.84,
                        stage: format!("Menerjemahkan ke {target_upper} ({done}/{total} batch)..."),
                    });
                    g.push(GenUpdate::PartialCues {
                        cues: clean_cues(partial.to_vec(), DEFAULT_MAX_LINE_CHARS),
                    });
                }
            },
        )
        .and_then(|cues| {
            let cleaned = clean_cues(cues, DEFAULT_MAX_LINE_CHARS);
            let content = serialize(&cleaned, req.format);
            write_subtitle_no_overwrite(&req.output_path, content.as_bytes())?;
            Ok(cleaned)
        });

        let final_update = match res {
            Ok(cues) => GenUpdate::Done {
                job_id: req.job_id,
                output_path: req.output_path,
                cues,
                format: req.format,
            },
            Err(error) => GenUpdate::Failed {
                job_id: req.job_id,
                error,
            },
        };
        if let Ok(mut g) = req.updates.lock() {
            g.push(final_update);
        }
    });
}

#[must_use]
pub fn resolve_generation_paths(
    input_path: &Path,
    format: SubtitleFormat,
    will_translate: bool,
    target_lang: &str,
) -> (PathBuf, Option<PathBuf>) {
    let base_raw = input_path.with_extension(format.extension());
    let transcript_path = resolve_unique_output_path(&base_raw);
    if !will_translate {
        return (transcript_path, None);
    }
    let tr_base =
        build_translated_output_path(Some(&base_raw), Some(input_path), format, target_lang);
    let tr_path = resolve_unique_output_path(&tr_base);
    (tr_path, Some(transcript_path))
}

#[must_use]
pub fn build_translated_output_path(
    sub_path: Option<&Path>,
    media_path: Option<&Path>,
    format: SubtitleFormat,
    target_lang: &str,
) -> PathBuf {
    let ext = format.extension();
    let suffix = format!(".{}", target_lang.trim().to_ascii_lowercase());
    let Some(base) = sub_path.or(media_path) else {
        return PathBuf::from(format!("subtitle{suffix}.{ext}"));
    };
    let stem = base
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("subtitle");
    let file_name = if stem.to_ascii_lowercase().ends_with(&suffix) {
        format!("{stem}.{ext}")
    } else {
        format!("{stem}{suffix}.{ext}")
    };
    base.with_file_name(file_name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_non_clobbering_indonesian_output_path() {
        let p = build_translated_output_path(
            Some(Path::new("/tmp/Film Bagus.srt")),
            None,
            SubtitleFormat::Srt,
            "id",
        );
        assert_eq!(p, PathBuf::from("/tmp/Film Bagus.id.srt"));

        let already_id = build_translated_output_path(
            Some(Path::new("/tmp/Film Bagus.id.srt")),
            None,
            SubtitleFormat::Vtt,
            "id",
        );
        assert_eq!(already_id, PathBuf::from("/tmp/Film Bagus.id.vtt"));
    }
}
