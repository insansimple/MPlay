//! Orchestrator antrian konversi background (Plan 14): 1 job paralel default,
//! kontrol Start/Pause/Cancel/Retry/Remove, dan update progress ter-throttle.

use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use crate::{
    domain::convert::JobStatus,
    infra::ffmpeg::{
        FfmpegError, locate_ffmpeg_paths,
        runner::{RunOptions, run_ffmpeg},
    },
};

const PROGRESS_THROTTLE: Duration = Duration::from_millis(120);

#[derive(Debug, Clone)]
pub struct QueueProgressUpdate {
    pub job_id: i64,
    pub status: JobStatus,
    pub ratio: f64,
    pub speed: Option<f64>,
    pub eta_secs: Option<f64>,
    pub error_log: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ActiveJobRequest {
    pub job_id: i64,
    pub input_path: PathBuf,
    pub target_ext: String,
    pub image_quality: Option<u8>,
    pub args: Vec<String>,
    pub part_path: PathBuf,
    pub final_path: PathBuf,
    pub total_duration_secs: f64,
    pub low_priority: bool,
}

pub struct ConvertQueueWorker {
    active_cancel: Option<Arc<AtomicBool>>,
    updates: Arc<Mutex<Vec<QueueProgressUpdate>>>,
    paused: bool,
    custom_ffmpeg_dir: Option<PathBuf>,
}

impl Default for ConvertQueueWorker {
    fn default() -> Self {
        Self {
            active_cancel: None,
            updates: Arc::new(Mutex::new(Vec::new())),
            paused: false,
            custom_ffmpeg_dir: None,
        }
    }
}

impl ConvertQueueWorker {
    #[must_use]
    pub fn is_running(&self) -> bool {
        self.active_cancel.is_some()
    }

    #[must_use]
    pub fn is_paused(&self) -> bool {
        self.paused
    }

    #[allow(dead_code)] // Dihubungkan ke layar Settings pada Plan 19.
    pub fn set_custom_ffmpeg_dir(&mut self, dir: Option<PathBuf>) {
        self.custom_ffmpeg_dir = dir;
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
        if paused {
            self.cancel_active();
        }
    }

    pub fn cancel_active(&mut self) {
        if let Some(flag) = self.active_cancel.take() {
            flag.store(true, Ordering::SeqCst);
        }
    }

    pub fn drain_updates(&mut self) -> Vec<QueueProgressUpdate> {
        let out = self
            .updates
            .lock()
            .map(|mut g| std::mem::take(&mut *g))
            .unwrap_or_default();
        if out.iter().any(|u| {
            matches!(
                u.status,
                JobStatus::Completed | JobStatus::Failed | JobStatus::Canceled
            )
        }) {
            self.active_cancel = None;
        }
        out
    }

    pub fn start_job(&mut self, req: ActiveJobRequest) -> Result<(), FfmpegError> {
        if self.paused {
            return Ok(());
        }
        let is_image = crate::domain::media_kind::classify_path(&req.input_path)
            == crate::domain::media_kind::MediaKind::Image;
        if is_image {
            self.start_image_job(req);
            return Ok(());
        }
        let paths = locate_ffmpeg_paths(self.custom_ffmpeg_dir.as_deref())?;
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_worker = Arc::clone(&cancel);
        let updates = Arc::clone(&self.updates);
        self.active_cancel = Some(cancel);

        thread::spawn(move || {
            push_update(
                &updates,
                QueueProgressUpdate {
                    job_id: req.job_id,
                    status: JobStatus::Running,
                    ratio: 0.0,
                    speed: None,
                    eta_secs: None,
                    error_log: None,
                },
            );

            let mut last_emit = Instant::now();
            let result = run_ffmpeg(
                RunOptions {
                    ffmpeg_path: &paths.ffmpeg,
                    args: &req.args,
                    part_path: &req.part_path,
                    final_path: &req.final_path,
                    cancel: cancel_worker,
                    low_priority: req.low_priority,
                },
                |snap| {
                    if last_emit.elapsed() < PROGRESS_THROTTLE && !snap.finished {
                        return;
                    }
                    last_emit = Instant::now();
                    push_update(
                        &updates,
                        QueueProgressUpdate {
                            job_id: req.job_id,
                            status: JobStatus::Running,
                            ratio: snap.ratio(req.total_duration_secs),
                            speed: snap.speed,
                            eta_secs: snap.eta_secs(req.total_duration_secs),
                            error_log: None,
                        },
                    );
                },
            );

            let final_update = result_to_update(req.job_id, result);
            push_update(&updates, final_update);
        });
        Ok(())
    }

    fn start_image_job(&mut self, req: ActiveJobRequest) {
        let cancel = Arc::new(AtomicBool::new(false));
        let updates = Arc::clone(&self.updates);
        self.active_cancel = Some(cancel);

        thread::spawn(move || {
            push_update(
                &updates,
                QueueProgressUpdate {
                    job_id: req.job_id,
                    status: JobStatus::Running,
                    ratio: 0.1,
                    speed: None,
                    eta_secs: None,
                    error_log: None,
                },
            );
            let res = super::convert_image::convert_image_to_file(
                &req.input_path,
                &req.part_path,
                &req.final_path,
                &req.target_ext,
                req.image_quality,
            );
            let final_update = match res {
                Ok(()) => QueueProgressUpdate {
                    job_id: req.job_id,
                    status: JobStatus::Completed,
                    ratio: 1.0,
                    speed: None,
                    eta_secs: Some(0.0),
                    error_log: None,
                },
                Err(msg) => QueueProgressUpdate {
                    job_id: req.job_id,
                    status: JobStatus::Failed,
                    ratio: 0.0,
                    speed: None,
                    eta_secs: None,
                    error_log: Some(msg),
                },
            };
            push_update(&updates, final_update);
        });
    }
}

impl Drop for ConvertQueueWorker {
    fn drop(&mut self) {
        self.cancel_active();
    }
}

fn push_update(slot: &Arc<Mutex<Vec<QueueProgressUpdate>>>, update: QueueProgressUpdate) {
    if let Ok(mut g) = slot.lock() {
        g.push(update);
    }
}

fn result_to_update(job_id: i64, result: Result<(), FfmpegError>) -> QueueProgressUpdate {
    match result {
        Ok(()) => QueueProgressUpdate {
            job_id,
            status: JobStatus::Completed,
            ratio: 1.0,
            speed: None,
            eta_secs: Some(0.0),
            error_log: None,
        },
        Err(FfmpegError::Canceled) => QueueProgressUpdate {
            job_id,
            status: JobStatus::Canceled,
            ratio: 0.0,
            speed: None,
            eta_secs: None,
            error_log: None,
        },
        Err(err) => QueueProgressUpdate {
            job_id,
            status: JobStatus::Failed,
            ratio: 0.0,
            speed: None,
            eta_secs: None,
            error_log: Some(err.to_string()),
        },
    }
}
