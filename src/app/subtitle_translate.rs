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
        ComputeBackend, SubtitleCue, SubtitleFormat, SubtitleTask, TranslationStyle,
        cleanup::{DEFAULT_MAX_LINE_CHARS, clean_cues},
        format::serialize,
    },
    infra::llama_translate::{TranslateOptions, translate_cues_to_indonesian},
    ui::{MainWindow, StatusTone, VideoViewState},
};

use super::{
    AppState, shell,
    subtitle_gen::{GenUpdate, ensure_translator_ready, parse_generation_config, record_job_start},
    subtitle_service::write_subtitle_atomic,
    subtitle_view::SubtitleUiState,
};

pub fn start_existing_translation(
    win: &MainWindow,
    st: &Rc<RefCell<AppState>>,
    sref: &Rc<RefCell<SubtitleUiState>>,
) {
    let d = win.get_auto_subtitle();
    if d.running {
        shell::set_status(win, "Proses subtitle masih berjalan", StatusTone::Warn);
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
            "Buka berkas SRT/VTT atau buat subtitle terlebih dahulu",
            StatusTone::Warn,
        );
        return;
    }

    let (language, _, style, backend, _) = parse_generation_config(&d);
    let Some(Some(model_path)) =
        ensure_translator_ready(win, st, &d, SubtitleTask::TranslateToIndonesian, None)
    else {
        return;
    };

    let output_path =
        build_translated_output_path(sub_path.as_deref(), media_path.as_deref(), format);
    let input_path = sub_path
        .or(media_path)
        .unwrap_or_else(|| output_path.clone());
    let model_id = model_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("translator")
        .to_string();
    let cancel = Arc::clone(&sref.borrow().gen_cancel);
    cancel.store(false, Ordering::SeqCst);
    let updates = Arc::clone(&sref.borrow().pending_gen_updates);

    let mut nd = d;
    nd.running = true;
    nd.progress = 0.05;
    nd.stage_text = "Memuat model terjemahan Bahasa Indonesia...".into();
    nd.error_detail = "".into();
    nd.view_state = VideoViewState::Active;
    win.set_auto_subtitle(nd);
    shell::set_status(win, "Menerjemahkan subtitle ke ID...", StatusTone::Info);

    let lang_s = language.clone().unwrap_or_else(|| "auto".into());
    let job_id = record_job_start(
        st,
        &input_path,
        &output_path,
        &model_id,
        &lang_s,
        SubtitleTask::TranslateToIndonesian,
    );

    let user_threads = st.borrow().settings.worker_threads;
    let source_lang = language.filter(|l| l != "id");
    spawn_translation_thread(TranslationRequest {
        cues,
        model_path,
        output_path,
        format,
        style,
        source_lang,
        threads: if user_threads == 0 { 4 } else { user_threads },
        prefer_gpu: backend != ComputeBackend::Cpu { threads: 0 },
        cancel,
        updates,
        job_id,
    });
}

struct TranslationRequest {
    cues: Vec<SubtitleCue>,
    model_path: PathBuf,
    output_path: PathBuf,
    format: SubtitleFormat,
    style: TranslationStyle,
    source_lang: Option<String>,
    threads: u16,
    prefer_gpu: bool,
    cancel: Arc<std::sync::atomic::AtomicBool>,
    updates: Arc<Mutex<Vec<GenUpdate>>>,
    job_id: Arc<Mutex<Option<i64>>>,
}

fn spawn_translation_thread(req: TranslationRequest) {
    thread::spawn(move || {
        let res = translate_cues_to_indonesian(
            req.cues,
            &TranslateOptions {
                model_path: &req.model_path,
                style: req.style,
                source_lang: req.source_lang.as_deref(),
                threads: req.threads,
                prefer_gpu: req.prefer_gpu,
            },
            &req.cancel,
            |done, total, partial| {
                let frac = (done as f32) / (total.max(1) as f32);
                if let Ok(mut g) = req.updates.lock() {
                    g.push(GenUpdate::Progress {
                        progress: 0.08 + frac * 0.84,
                        stage: format!("Menerjemahkan ke ID ({done}/{total} batch)..."),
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
            write_subtitle_atomic(&req.output_path, content.as_bytes())?;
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
pub fn build_translated_output_path(
    sub_path: Option<&Path>,
    media_path: Option<&Path>,
    format: SubtitleFormat,
) -> PathBuf {
    let ext = format.extension();
    let Some(base) = sub_path.or(media_path) else {
        return PathBuf::from(format!("subtitle.id.{ext}"));
    };
    let stem = base
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("subtitle");
    let file_name = if stem.to_ascii_lowercase().ends_with(".id") {
        format!("{stem}.{ext}")
    } else {
        format!("{stem}.id.{ext}")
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
        );
        assert_eq!(p, PathBuf::from("/tmp/Film Bagus.id.srt"));

        let already_id = build_translated_output_path(
            Some(Path::new("/tmp/Film Bagus.id.srt")),
            None,
            SubtitleFormat::Vtt,
        );
        assert_eq!(already_id, PathBuf::from("/tmp/Film Bagus.id.vtt"));
    }
}
