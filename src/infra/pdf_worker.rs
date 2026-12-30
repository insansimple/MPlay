//! Worker background khusus dokumen PDF: memakai satu `RenderCache` persisten per berkas
//! dan membatalkan antrean render usang agar navigasi, gulir, dan zoom tetap responsif.

use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
};

use hayro::{RenderCache, hayro_interpret::InterpreterCache};

use crate::domain::{
    document::{DocumentError, DocumentMetadata, Rotation},
    document_search::PdfPageTextIndex,
};

use super::{
    pdf_renderer::{self, LoadedPdf, RenderedPdfPage},
    pdf_search,
};

#[derive(Debug, Clone)]
pub struct PdfRenderTarget {
    pub page_index: usize,
    pub scale: f32,
    pub scale_milli: u32,
    pub rotation: Rotation,
}

pub enum PdfWorkerEvent {
    Opened {
        gen_id: u64,
        path: PathBuf,
        result: Result<(DocumentMetadata, Vec<(f64, f64)>), DocumentError>,
    },
    Rendered {
        gen_id: u64,
        seq_id: u64,
        scale_milli: u32,
        rotation: Rotation,
        is_thumb: bool,
        result: Result<RenderedPdfPage, DocumentError>,
    },
    SearchBatchIndexed {
        gen_id: u64,
        total_pages: usize,
        items: Vec<(usize, Option<PdfPageTextIndex>)>,
    },
    SearchFinished {
        gen_id: u64,
    },
}

enum WorkerCmd {
    Open {
        gen_id: u64,
        path: PathBuf,
        password: Option<String>,
    },
    RenderBatch {
        gen_id: u64,
        seq_id: u64,
        is_thumb: bool,
        targets: Vec<PdfRenderTarget>,
    },
    IndexSearch {
        gen_id: u64,
    },
}

#[derive(Clone)]
pub struct PdfWorker {
    tx: Sender<WorkerCmd>,
    active_gen: Arc<AtomicU64>,
    page_seq: Arc<AtomicU64>,
    thumb_seq: Arc<AtomicU64>,
    events: Arc<Mutex<Vec<PdfWorkerEvent>>>,
}

impl PdfWorker {
    pub fn spawn(notify_ui: Arc<dyn Fn() + Send + Sync>) -> Self {
        let (tx, rx) = mpsc::channel();
        let active_gen = Arc::new(AtomicU64::new(0));
        let page_seq = Arc::new(AtomicU64::new(0));
        let thumb_seq = Arc::new(AtomicU64::new(0));
        let events = Arc::new(Mutex::new(Vec::new()));

        let w_ctx = WorkerLoopCtx {
            active_gen: Arc::clone(&active_gen),
            page_seq: Arc::clone(&page_seq),
            thumb_seq: Arc::clone(&thumb_seq),
            events: Arc::clone(&events),
            notify_ui,
        };
        thread::spawn(move || worker_loop(&rx, &w_ctx));

        Self {
            tx,
            active_gen,
            page_seq,
            thumb_seq,
            events,
        }
    }

    pub fn open(&self, path: PathBuf, password: Option<String>) -> u64 {
        let gen_id = self.active_gen.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = self.tx.send(WorkerCmd::Open {
            gen_id,
            path,
            password,
        });
        gen_id
    }

    pub fn request_renders(
        &self,
        gen_id: u64,
        is_thumb: bool,
        targets: Vec<PdfRenderTarget>,
    ) -> u64 {
        let seq_id = if is_thumb {
            self.thumb_seq.fetch_add(1, Ordering::SeqCst) + 1
        } else {
            self.page_seq.fetch_add(1, Ordering::SeqCst) + 1
        };
        let _ = self.tx.send(WorkerCmd::RenderBatch {
            gen_id,
            seq_id,
            is_thumb,
            targets,
        });
        seq_id
    }

    pub fn request_search_index(&self, gen_id: u64) {
        let _ = self.tx.send(WorkerCmd::IndexSearch { gen_id });
    }

    pub fn drain_events(&self) -> Vec<PdfWorkerEvent> {
        self.events
            .lock()
            .ok()
            .map(|mut g| std::mem::take(&mut *g))
            .unwrap_or_default()
    }
}

struct WorkerLoopCtx {
    active_gen: Arc<AtomicU64>,
    page_seq: Arc<AtomicU64>,
    thumb_seq: Arc<AtomicU64>,
    events: Arc<Mutex<Vec<PdfWorkerEvent>>>,
    notify_ui: Arc<dyn Fn() + Send + Sync>,
}

impl WorkerLoopCtx {
    fn push_event(&self, ev: PdfWorkerEvent) {
        if let Ok(mut g) = self.events.lock() {
            g.push(ev);
        }
        (self.notify_ui)();
    }

    fn is_stale(&self, gen_id: u64, seq_id: u64, is_thumb: bool) -> bool {
        if self.active_gen.load(Ordering::Acquire) != gen_id {
            return true;
        }
        if is_thumb {
            self.thumb_seq.load(Ordering::Acquire) != seq_id
        } else {
            self.page_seq.load(Ordering::Acquire) != seq_id
        }
    }
}

fn worker_loop(rx: &Receiver<WorkerCmd>, ctx: &WorkerLoopCtx) {
    let mut deferred_open: Option<(u64, PathBuf, Option<String>)> = None;

    loop {
        let (gen_id, path, pw) = if let Some(next) = deferred_open.take() {
            next
        } else {
            match rx.recv() {
                Ok(WorkerCmd::Open {
                    gen_id,
                    path,
                    password,
                }) => (gen_id, path, password),
                Ok(WorkerCmd::RenderBatch { .. } | WorkerCmd::IndexSearch { .. }) => continue,
                Err(_) => break,
            }
        };

        if ctx.active_gen.load(Ordering::Acquire) != gen_id {
            continue;
        }

        let loaded = pdf_renderer::open_pdf(&path, pw.as_deref());
        match loaded {
            Ok(doc) => {
                let meta = doc.meta.clone();
                let sizes = pdf_renderer::all_page_points(&doc);
                ctx.push_event(PdfWorkerEvent::Opened {
                    gen_id,
                    path,
                    result: Ok((meta, sizes)),
                });
                deferred_open = run_document_session(rx, ctx, gen_id, &doc);
            }
            Err(err) => {
                ctx.push_event(PdfWorkerEvent::Opened {
                    gen_id,
                    path,
                    result: Err(err),
                });
            }
        }
    }
}

fn run_document_session(
    rx: &Receiver<WorkerCmd>,
    ctx: &WorkerLoopCtx,
    doc_gen: u64,
    loaded: &LoadedPdf,
) -> Option<(u64, PathBuf, Option<String>)> {
    let pdf = pdf_renderer::inner_pdf(loaded);
    // Satu `RenderCache` persisten digunakan ulang selama sesi dokumen aktif.
    let cache = RenderCache::new();

    while let Ok(cmd) = rx.recv() {
        match cmd {
            WorkerCmd::Open {
                gen_id,
                path,
                password,
            } => return Some((gen_id, path, password)),
            WorkerCmd::RenderBatch {
                gen_id,
                seq_id,
                is_thumb,
                targets,
            } => {
                if gen_id != doc_gen || ctx.is_stale(gen_id, seq_id, is_thumb) {
                    continue;
                }
                for target in targets {
                    if ctx.is_stale(gen_id, seq_id, is_thumb) {
                        break;
                    }
                    let res = pdf_renderer::render_pdf_page_with_cache(
                        pdf,
                        &cache,
                        target.page_index,
                        target.scale,
                        target.rotation,
                    );
                    if ctx.active_gen.load(Ordering::Acquire) != gen_id {
                        break;
                    }
                    ctx.push_event(PdfWorkerEvent::Rendered {
                        gen_id,
                        seq_id,
                        scale_milli: target.scale_milli,
                        rotation: target.rotation,
                        is_thumb,
                        result: res,
                    });
                }
            }
            WorkerCmd::IndexSearch { gen_id } => {
                if gen_id != doc_gen || ctx.active_gen.load(Ordering::Acquire) != gen_id {
                    continue;
                }
                index_document_pages(pdf, ctx, doc_gen);
            }
        }
    }
    None
}

fn index_document_pages(pdf: &hayro::hayro_syntax::Pdf, ctx: &WorkerLoopCtx, doc_gen: u64) {
    let total_pages = pdf.pages().len();
    let interp_cache = InterpreterCache::new();
    let mut batch = Vec::with_capacity(8);

    for page_index in 0..total_pages {
        if ctx.active_gen.load(Ordering::Acquire) != doc_gen {
            return;
        }
        let idx = pdf_search::extract_page_text_index(pdf, &interp_cache, page_index);
        batch.push((page_index, idx));
        if batch.len() >= 8 {
            ctx.push_event(PdfWorkerEvent::SearchBatchIndexed {
                gen_id: doc_gen,
                total_pages,
                items: std::mem::take(&mut batch),
            });
        }
    }
    if !batch.is_empty() && ctx.active_gen.load(Ordering::Acquire) == doc_gen {
        ctx.push_event(PdfWorkerEvent::SearchBatchIndexed {
            gen_id: doc_gen,
            total_pages,
            items: batch,
        });
    }
    if ctx.active_gen.load(Ordering::Acquire) == doc_gen {
        ctx.push_event(PdfWorkerEvent::SearchFinished { gen_id: doc_gen });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn worker_reports_missing_file_cleanly() {
        let notified = Arc::new(AtomicU64::new(0));
        let n = Arc::clone(&notified);
        let worker = PdfWorker::spawn(Arc::new(move || {
            n.fetch_add(1, Ordering::SeqCst);
        }));
        let req_gen = worker.open(PathBuf::from("tidak_ada_pdf_worker_test.pdf"), None);
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(2) {
            let evs = worker.drain_events();
            if let Some(PdfWorkerEvent::Opened { gen_id, result, .. }) = evs.into_iter().next() {
                assert_eq!(gen_id, req_gen);
                assert!(matches!(result, Err(DocumentError::NotFound(_))));
                assert!(notified.load(Ordering::SeqCst) >= 1);
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("timeout menunggu event PdfWorker");
    }
}
