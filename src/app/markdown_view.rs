//! Kontroler Penampil Dokumen Markdown & Teks (Plan 22): muat non-blocking, multi-tab bawah,
//! zoom & Ctrl+Scroll, Outline, pencarian teks, salin clipboard, dan riwayat `Pustaka`.

use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

use slint::{ComponentHandle, VecModel};

use crate::{
    domain::{
        markdown::{
            MarkdownError, MarkdownViewState, is_remote_url, resolve_relative_path,
            tabs::MarkdownTabManager,
        },
        media_kind::{MediaKind, classify_path},
        storage::{HistoryRepository, MediaHistoryEntry, MediaType},
    },
    infra::markdown_renderer::LoadedMarkdown,
    ui::{MainWindow, MdBlockRow, MdOutlineRow, PdfTabRow, StatusTone, VideoViewState},
};

pub use super::markdown_tabs::{open_markdown, open_markdowns};
use super::{
    AppState, input, markdown_models,
    markdown_tabs::{activate_tab_load, handle_tab_action},
    print_view, shell,
};

type PendingMarkdownLoad =
    Arc<Mutex<Option<(u64, PathBuf, Result<LoadedMarkdown, MarkdownError>)>>>;

pub struct MarkdownUiState {
    pub tabs: MarkdownTabManager,
    pub tabs_model: Rc<VecModel<PdfTabRow>>,
    pub outline_model: Rc<VecModel<MdOutlineRow>>,
    pub block_model: Rc<VecModel<MdBlockRow>>,
    pub loaded: Option<LoadedMarkdown>,
    pub view: MarkdownViewState,
    pub outline_open: bool,
    pub info_open: bool,
    pub load_remote_images: bool,
    pub active_gen: u64,
    pub pending_restore: Option<MarkdownViewState>,
    pub pending_load: PendingMarkdownLoad,
}

impl Default for MarkdownUiState {
    fn default() -> Self {
        Self {
            tabs: MarkdownTabManager::default(),
            tabs_model: Rc::new(VecModel::default()),
            outline_model: Rc::new(VecModel::default()),
            block_model: Rc::new(VecModel::default()),
            loaded: None,
            view: MarkdownViewState::default(),
            outline_open: true,
            info_open: false,
            load_remote_images: false,
            active_gen: 0,
            pending_restore: None,
            pending_load: Arc::new(Mutex::new(None)),
        }
    }
}

pub fn wire_markdown_view(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let weak = ui.as_weak();
    let st = Rc::clone(state);
    ui.on_markdown_action(move |act, param| {
        if let Some(win) = weak.upgrade() {
            handle_action(&win, &st, act.as_str(), param.as_str());
        }
    });
}

pub fn drain_markdown_updates(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let item = {
        let st = state.borrow();
        let md = st.markdown_ui.borrow();
        md.pending_load.lock().ok().and_then(|mut g| g.take())
    };
    let Some((gen_id, path, res)) = item else {
        return;
    };
    let active_gen = state.borrow().markdown_ui.borrow().active_gen;
    if gen_id != active_gen {
        return;
    }

    match res {
        Ok(loaded) => {
            let meta = loaded.metadata.clone();
            {
                let st = state.borrow();
                let mut md = st.markdown_ui.borrow_mut();
                if let Some(saved) = md.pending_restore.take() {
                    md.view = saved;
                } else {
                    md.view.reset_for_document(meta.is_plain_text, None);
                }
                if !md.view.search_query.trim().is_empty() {
                    let q = md.view.search_query.clone();
                    let raw_mode = md.view.raw_source_mode || loaded.metadata.is_plain_text;
                    md.view
                        .update_search_for_mode(&q, &loaded.blocks, &loaded.raw_lines, raw_mode);
                }
                markdown_models::rebuild_content_models(ui, &md, &loaded);
                markdown_models::sync_data_to_ui(ui, &md, Some(&loaded));
                let restored_view = md.view.clone();
                if let Some(tab) = md.tabs.active_mut() {
                    tab.meta = Some(meta.clone());
                    tab.view = restored_view;
                }
                md.loaded = Some(loaded);
            }
            save_markdown_history(state, &path, &meta);
            shell::set_status(
                ui,
                &format!(
                    "{}: {}",
                    crate::domain::i18n::tr("Dibuka", "Opened"),
                    meta.file_name
                ),
                StatusTone::Ok,
            );
        }
        Err(err) => {
            state.borrow().markdown_ui.borrow_mut().pending_restore = None;
            let mut d = ui.get_markdown();
            d.view_state = VideoViewState::Failed;
            d.error_detail = err.to_string().into();
            ui.set_markdown(d);
            shell::set_status(ui, &err.to_string(), StatusTone::Error);
        }
    }
}

fn handle_action(ui: &MainWindow, state: &Rc<RefCell<AppState>>, act: &str, param: &str) {
    if handle_tab_action(ui, state, act, param) || handle_search_action(ui, state, act, param) {
        return;
    }
    match act {
        "drain-events" => drain_markdown_updates(ui, state),
        "open" => input::pick_markdown_async(state),
        "retry" => {
            let st = state.borrow();
            let mut md = st.markdown_ui.borrow_mut();
            activate_tab_load(ui, &mut md);
        }
        "load-remote" => {
            let st = state.borrow();
            let mut md = st.markdown_ui.borrow_mut();
            if let Some(tab) = md.tabs.active_mut() {
                tab.load_remote_images = true;
            }
            activate_tab_load(ui, &mut md);
        }
        "toggle-outline" => toggle_panel_flag(ui, state, true),
        "toggle-info" => toggle_panel_flag(ui, state, false),
        "toggle-raw" => rebuild_view(ui, state, apply_toggle_raw),
        "toggle-wrap" => {
            let st = state.borrow();
            let mut md = st.markdown_ui.borrow_mut();
            md.view.toggle_wrap_lines();
            let loaded = md.loaded.clone();
            markdown_models::sync_data_to_ui(ui, &md, loaded.as_ref());
        }
        "toggle-fit-width" => {
            let st = state.borrow();
            let mut md = st.markdown_ui.borrow_mut();
            md.view.toggle_fit_width();
            let loaded = md.loaded.clone();
            markdown_models::sync_data_to_ui(ui, &md, loaded.as_ref());
        }
        "zoom-in" => update_zoom(ui, state, |v| v.zoom_in()),
        "zoom-out" => update_zoom(ui, state, |v| v.zoom_out()),
        "zoom-reset" => update_zoom(ui, state, |v| v.reset_zoom()),
        "jump-block" => {
            if let Ok(idx) = param.trim().parse::<i32>() {
                jump_to_row(ui, idx);
            }
        }
        "copy-text" => copy_to_clipboard(ui, param),
        "copy-all" => {
            let text = state
                .borrow()
                .markdown_ui
                .borrow()
                .loaded
                .as_ref()
                .map(|l| l.raw_lines.join("\n"));
            if let Some(body) = text
                && !body.is_empty()
            {
                copy_to_clipboard(ui, &body);
            }
        }
        "open-link" => handle_open_link(ui, state, param),
        "print" => print_view::open_print_for_markdown(ui, state),
        _ => {}
    }
}

fn handle_search_action(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    act: &str,
    param: &str,
) -> bool {
    match act {
        "toggle-search" => {
            let mut d = ui.get_markdown();
            d.search_open = !d.search_open;
            if d.search_open {
                d.focus_search_seq += 1;
            } else {
                clear_markdown_search(ui, state, &mut d);
                return true;
            }
            ui.set_markdown(d);
            true
        }
        "focus-search" => {
            let mut d = ui.get_markdown();
            d.search_open = true;
            d.focus_search_seq += 1;
            ui.set_markdown(d);
            true
        }
        "close-search" => {
            let mut d = ui.get_markdown();
            d.search_open = false;
            clear_markdown_search(ui, state, &mut d);
            true
        }
        "toggle-case" => {
            run_search_refresh(ui, state, None, true);
            true
        }
        "search" => {
            run_search_refresh(ui, state, Some(param), false);
            true
        }
        "next-match" | "prev-match" => {
            let jump = {
                let st = state.borrow();
                let mut md = st.markdown_ui.borrow_mut();
                let target = if act == "next-match" {
                    md.view.next_match()
                } else {
                    md.view.prev_match()
                };
                let loaded = md.loaded.clone();
                if let Some(ref l) = loaded {
                    markdown_models::refresh_search_highlights(&md, l);
                }
                markdown_models::sync_data_to_ui(ui, &md, loaded.as_ref());
                target
            };
            if let Some(idx) = jump {
                jump_to_row(ui, i32::try_from(idx).unwrap_or(0));
            }
            true
        }
        _ => false,
    }
}

fn toggle_panel_flag(ui: &MainWindow, state: &Rc<RefCell<AppState>>, is_outline: bool) {
    let st = state.borrow();
    let mut md = st.markdown_ui.borrow_mut();
    if is_outline {
        md.outline_open = !md.outline_open;
    } else {
        md.info_open = !md.info_open;
    }
    let loaded = md.loaded.clone();
    markdown_models::sync_data_to_ui(ui, &md, loaded.as_ref());
}

fn apply_toggle_raw(md: &mut MarkdownUiState) {
    md.view.toggle_raw_source();
    if !md.view.search_query.trim().is_empty()
        && let Some(ref l) = md.loaded
    {
        let q = md.view.search_query.clone();
        let raw_mode = md.view.raw_source_mode || l.metadata.is_plain_text;
        md.view
            .update_search_for_mode(&q, &l.blocks, &l.raw_lines, raw_mode);
    }
}

fn run_search_refresh(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    new_query: Option<&str>,
    toggle_case: bool,
) {
    let jump = {
        let st = state.borrow();
        let mut md = st.markdown_ui.borrow_mut();
        if toggle_case {
            md.view.toggle_case_sensitive();
        }
        let loaded = md.loaded.clone();
        if let Some(ref l) = loaded {
            let q = new_query
                .map(str::to_string)
                .unwrap_or_else(|| md.view.search_query.clone());
            let raw_mode = md.view.raw_source_mode || l.metadata.is_plain_text;
            md.view
                .update_search_for_mode(&q, &l.blocks, &l.raw_lines, raw_mode);
            markdown_models::refresh_search_highlights(&md, l);
        }
        markdown_models::sync_data_to_ui(ui, &md, loaded.as_ref());
        md.view.active_match_block()
    };
    if let Some(idx) = jump {
        jump_to_row(ui, i32::try_from(idx).unwrap_or(0));
    }
}

fn clear_markdown_search(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    d: &mut crate::ui::MarkdownData,
) {
    let st = state.borrow();
    let mut md = st.markdown_ui.borrow_mut();
    let loaded = md.loaded.clone();
    if let Some(ref l) = loaded {
        let raw_mode = md.view.raw_source_mode || l.metadata.is_plain_text;
        md.view
            .update_search_for_mode("", &l.blocks, &l.raw_lines, raw_mode);
        markdown_models::refresh_search_highlights(&md, l);
    } else {
        md.view.search_query.clear();
        md.view.search_matches.clear();
        md.view.total_occurrences = 0;
    }
    d.search_query = "".into();
    d.search_status = "".into();
    ui.set_markdown(d.clone());
}

fn rebuild_view(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    mut f: impl FnMut(&mut MarkdownUiState),
) {
    let st = state.borrow();
    let mut md = st.markdown_ui.borrow_mut();
    f(&mut md);
    let loaded = md.loaded.clone();
    if let Some(ref l) = loaded {
        markdown_models::rebuild_content_models(ui, &md, l);
    }
    markdown_models::sync_data_to_ui(ui, &md, loaded.as_ref());
}

fn update_zoom(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    mut f: impl FnMut(&mut MarkdownViewState),
) {
    let pct = {
        let st = state.borrow();
        let mut md = st.markdown_ui.borrow_mut();
        f(&mut md.view);
        md.view.zoom_percent()
    };
    let mut d = ui.get_markdown();
    if d.zoom_percent != pct {
        d.zoom_percent = pct;
        d.zoom_label = format!("{pct}%").into();
        ui.set_markdown(d);
    }
}

fn jump_to_row(ui: &MainWindow, row: i32) {
    let mut d = ui.get_markdown();
    d.jump_row = row.max(0);
    d.jump_seq += 1;
    ui.set_markdown(d);
}

fn copy_to_clipboard(ui: &MainWindow, text: &str) {
    match arboard::Clipboard::new().and_then(|mut cb| cb.set_text(text.to_string())) {
        Ok(()) => shell::set_status(
            ui,
            crate::domain::i18n::tr("Teks disalin ke papan klip", "Text copied to clipboard"),
            StatusTone::Ok,
        ),
        Err(err) => shell::set_status(
            ui,
            &format!(
                "{}: {err}",
                crate::domain::i18n::tr("Gagal menyalin", "Failed to copy")
            ),
            StatusTone::Warn,
        ),
    }
}

fn handle_open_link(ui: &MainWindow, state: &Rc<RefCell<AppState>>, raw_url: &str) {
    if is_remote_url(raw_url) {
        let res = if cfg!(windows) {
            Command::new("explorer").arg(raw_url).spawn()
        } else if cfg!(target_os = "macos") {
            Command::new("open").arg(raw_url).spawn()
        } else {
            Command::new("xdg-open").arg(raw_url).spawn()
        };
        if let Err(err) = res {
            shell::set_status(
                ui,
                &format!(
                    "{}: {err}",
                    crate::domain::i18n::tr("Gagal membuka tautan", "Failed to open link")
                ),
                StatusTone::Warn,
            );
        }
        return;
    }

    let base = state
        .borrow()
        .markdown_ui
        .borrow()
        .tabs
        .active()
        .map(|t| t.path.clone());
    let Some(base_path) = base else {
        return;
    };
    let Some(target) = resolve_relative_path(&base_path, raw_url) else {
        return;
    };
    if classify_path(&target) == MediaKind::Markdown {
        open_markdown(ui, state, &target);
    } else {
        input::open_media_path(ui, state, target);
    }
}

fn save_markdown_history(
    state: &Rc<RefCell<AppState>>,
    path: &Path,
    meta: &crate::domain::markdown::MarkdownMetadata,
) {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0);
    let entry = MediaHistoryEntry {
        path_or_url: path.to_string_lossy().into_owned(),
        media_type: MediaType::Markdown,
        title: meta.title.clone(),
        last_position_ms: 0,
        duration_ms: i64::try_from(meta.line_count).unwrap_or(i64::MAX),
        play_count: 1,
        last_played_at: ts,
    };
    let storage = Rc::clone(&state.borrow().storage);
    if let Err(err) = storage.submit(Box::new(move |db| {
        if let Err(db_err) = db.upsert_entry(&entry) {
            tracing::warn!(error = %db_err, "gagal menyimpan riwayat markdown");
        }
    })) {
        tracing::warn!(error = %err, "gagal mengirim tugas simpan riwayat markdown");
    }
}
