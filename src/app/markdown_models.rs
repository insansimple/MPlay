//! Pembantu model UI (`MdOutlineRow`, `MdBlockRow`, `PdfTabRow`) dan sinkronisasi `MarkdownData`.

use std::rc::Rc;

use slint::{ComponentHandle, Image, ModelRc, SharedPixelBuffer, SharedString, VecModel};

use crate::{
    domain::markdown::{MarkdownViewState, MdBlock, OutlineItem, TableAlignment},
    infra::markdown_renderer::{LoadedMarkdown, RenderedAsset},
    ui::{MainWindow, MarkdownData, MdBlockRow, MdOutlineRow, PdfTabRow, VideoViewState},
};

use super::{markdown_view::MarkdownUiState, settings_view};

pub(super) fn sync_tabs_to_ui(ui: &MainWindow, md: &MarkdownUiState) {
    let active_id = md.tabs.active_id();
    let rows: Vec<PdfTabRow> = md
        .tabs
        .tabs()
        .iter()
        .map(|tab| PdfTabRow {
            id: tab.id.to_string().into(),
            title: tab.file_name.clone().into(),
            full_path: tab.path.to_string_lossy().into_owned().into(),
            active: Some(tab.id) == active_id,
        })
        .collect();
    md.tabs_model.set_vec(rows);
    ui.set_md_tabs(md.tabs_model.clone().into());
}

pub(super) fn rebuild_content_models(
    ui: &MainWindow,
    md: &MarkdownUiState,
    loaded: &LoadedMarkdown,
) {
    let dpr = ui.window().scale_factor().max(1.0);
    let outline_rows: Vec<MdOutlineRow> = loaded
        .outline
        .iter()
        .enumerate()
        .map(|(i, item)| outline_to_row(item, i == md.view.active_heading_idx))
        .collect();
    md.outline_model.set_vec(outline_rows);
    ui.set_md_outline_items(md.outline_model.clone().into());

    let active_match = md.view.active_match_block();
    let blocks = if md.view.raw_source_mode || loaded.metadata.is_plain_text {
        build_raw_rows(loaded, &md.view, active_match)
    } else {
        build_formatted_rows(loaded, &md.view, active_match, dpr)
    };
    md.block_model.set_vec(blocks);
    ui.set_md_block_items(md.block_model.clone().into());
}

pub(super) fn refresh_search_highlights(md: &MarkdownUiState, loaded: &LoadedMarkdown) {
    let active_match = md.view.active_match_block();
    let len = if md.view.raw_source_mode || loaded.metadata.is_plain_text {
        loaded.raw_lines.len()
    } else {
        loaded.blocks.len()
    };

    for i in 0..len {
        if let Some(mut row) = slint::Model::row_data(&*md.block_model, i) {
            let is_match = md.view.search_matches.contains(&i);
            let is_cur = Some(i) == active_match;
            if row.is_match != is_match || row.is_current_match != is_cur {
                row.is_match = is_match;
                row.is_current_match = is_cur;
                slint::Model::set_row_data(&*md.block_model, i, row);
            }
        }
    }
}

fn format_md_search_status(view: &crate::domain::markdown::MarkdownViewState) -> String {
    if view.search_query.trim().is_empty() {
        String::new()
    } else if view.search_matches.is_empty() {
        crate::domain::i18n::tr("0 hasil", "0 results").into()
    } else if view.total_occurrences > view.search_matches.len() {
        format!(
            "{} / {} ({} {})",
            view.active_match_idx + 1,
            view.search_matches.len(),
            view.total_occurrences,
            crate::domain::i18n::tr("cocok", "matches")
        )
    } else {
        format!(
            "{} / {}",
            view.active_match_idx + 1,
            view.search_matches.len()
        )
    }
}

pub(super) fn sync_data_to_ui(
    ui: &MainWindow,
    md: &MarkdownUiState,
    loaded: Option<&LoadedMarkdown>,
) {
    let prev = ui.get_markdown();
    let search_status = format_md_search_status(&md.view);

    let (meta, has_remote, remote_loaded) = match loaded {
        Some(l) => (
            l.metadata.clone(),
            !l.remote_image_blocks.is_empty(),
            md.load_remote_images,
        ),
        None => (Default::default(), false, md.load_remote_images),
    };

    let data = MarkdownData {
        view_state: if loaded.is_some() {
            VideoViewState::Active
        } else {
            prev.view_state
        },
        file_name: if meta.file_name.is_empty() {
            prev.file_name
        } else {
            meta.file_name.into()
        },
        title: meta.title.into(),
        file_size_text: settings_view::format_bytes(meta.file_size_bytes).into(),
        line_count_text: format!(
            "{} {}",
            meta.line_count,
            crate::domain::i18n::tr("baris", "lines")
        )
        .into(),
        word_count_text: format!(
            "{} {}",
            meta.word_count,
            crate::domain::i18n::tr("kata", "words")
        )
        .into(),
        heading_count_text: format!(
            "{} {}",
            meta.heading_count,
            crate::domain::i18n::tr("heading", "headings")
        )
        .into(),
        reading_time_text: format!(
            "~{} {}",
            meta.reading_minutes.max(1),
            crate::domain::i18n::tr("menit", "min")
        )
        .into(),
        is_plain_text: meta.is_plain_text,
        raw_source: md.view.raw_source_mode,
        wrap_lines: md.view.wrap_lines,
        outline_open: md.outline_open,
        info_open: md.info_open,
        zoom_percent: md.view.zoom_percent(),
        zoom_label: format!("{}%", md.view.zoom_percent()).into(),
        fit_read_width: md.view.fit_read_width,
        has_remote_images: has_remote,
        remote_images_loaded: remote_loaded,
        search_open: prev.search_open,
        search_query: md.view.search_query.clone().into(),
        search_case_sensitive: md.view.case_sensitive,
        search_status: search_status.into(),
        error_detail: prev.error_detail,
        jump_seq: prev.jump_seq,
        jump_row: prev.jump_row,
        focus_search_seq: prev.focus_search_seq,
    };
    ui.set_markdown(data);
}

fn outline_to_row(item: &OutlineItem, active: bool) -> MdOutlineRow {
    MdOutlineRow {
        title: item.title.clone().into(),
        level: i32::from(item.level),
        block_index: i32::try_from(item.block_index).unwrap_or(0),
        active,
    }
}

fn build_raw_rows(
    loaded: &LoadedMarkdown,
    view: &MarkdownViewState,
    active_match: Option<usize>,
) -> Vec<MdBlockRow> {
    loaded
        .raw_lines
        .iter()
        .enumerate()
        .map(|(i, line)| {
            let is_match = view.search_matches.contains(&i);
            MdBlockRow {
                index: i32::try_from(i).unwrap_or(0),
                kind: "txt".into(),
                level: 0,
                text: line.clone().into(),
                meta: format!("{}", i + 1).into(),
                link_url: "".into(),
                checked: -1,
                cells: ModelRc::default(),
                table_aligns: ModelRc::default(),
                table_row_idx: 0,
                is_table_last: false,
                has_image: false,
                img: Image::default(),
                img_w: 0.0,
                img_h: 0.0,
                error_text: "".into(),
                is_match,
                is_current_match: Some(i) == active_match,
            }
        })
        .collect()
}

fn build_formatted_rows(
    loaded: &LoadedMarkdown,
    view: &MarkdownViewState,
    active_match: Option<usize>,
    dpr: f32,
) -> Vec<MdBlockRow> {
    let mut table_row_idx = 0i32;
    loaded
        .blocks
        .iter()
        .enumerate()
        .map(|(i, blk)| {
            match blk {
                MdBlock::TableHeader { .. } => table_row_idx = 0,
                MdBlock::TableRow { .. } => table_row_idx += 1,
                _ => table_row_idx = 0,
            }
            let is_table_last =
                matches!(blk, MdBlock::TableHeader { .. } | MdBlock::TableRow { .. })
                    && !matches!(loaded.blocks.get(i + 1), Some(MdBlock::TableRow { .. }));
            let mut row = block_to_row(i, blk, loaded, view, active_match, dpr);
            row.table_row_idx = table_row_idx;
            row.is_table_last = is_table_last;
            row
        })
        .collect()
}

fn block_to_row(
    idx: usize,
    block: &MdBlock,
    loaded: &LoadedMarkdown,
    view: &MarkdownViewState,
    active_match: Option<usize>,
    dpr: f32,
) -> MdBlockRow {
    let mut row = MdBlockRow {
        index: i32::try_from(idx).unwrap_or(0),
        is_match: view.search_matches.contains(&idx),
        is_current_match: Some(idx) == active_match,
        checked: -1,
        ..Default::default()
    };
    fill_block_content(&mut row, idx, block, loaded, dpr);
    row
}

fn fill_block_content(
    row: &mut MdBlockRow,
    idx: usize,
    block: &MdBlock,
    loaded: &LoadedMarkdown,
    dpr: f32,
) {
    match block {
        MdBlock::Heading { level, text, .. } => {
            row.kind = "heading".into();
            row.level = i32::from(*level);
            row.text = text.clone().into();
        }
        MdBlock::Paragraph { text, links } => {
            row.kind = "p".into();
            row.text = text.clone().into();
            if let Some(first) = links.first() {
                row.meta = first.label.clone().into();
                row.link_url = first.url.clone().into();
            }
        }
        MdBlock::CodeBlock { lang, code } => {
            row.kind = "code".into();
            row.meta = lang.clone().into();
            row.text = code.clone().into();
        }
        MdBlock::Diagram { kind, source } => {
            row.kind = if kind == "math" {
                "formula".into()
            } else {
                "diagram".into()
            };
            row.meta = if kind == "math" {
                "LaTeX".into()
            } else {
                kind.to_ascii_uppercase().into()
            };
            row.text = source.clone().into();
            attach_asset(
                row,
                loaded.assets.get(&idx),
                loaded.asset_errors.get(&idx),
                dpr,
            );
        }
        MdBlock::BlockQuote { text, callout_kind } => {
            row.kind = "quote".into();
            row.meta = callout_kind.clone().unwrap_or_default().into();
            row.text = text.clone().into();
        }
        MdBlock::ListItem { .. } => fill_list_row(row, block),
        MdBlock::TableHeader { cells, alignments } | MdBlock::TableRow { cells, alignments } => {
            fill_table_row(
                row,
                matches!(block, MdBlock::TableHeader { .. }),
                cells,
                alignments,
            );
        }
        MdBlock::Image { alt, src, .. } => {
            row.kind = "image".into();
            row.meta = if alt.is_empty() {
                src.clone().into()
            } else {
                alt.clone().into()
            };
            row.link_url = src.clone().into();
            attach_asset(
                row,
                loaded.assets.get(&idx),
                loaded.asset_errors.get(&idx),
                dpr,
            );
        }
        MdBlock::ThematicBreak => row.kind = "hr".into(),
        MdBlock::PlainTextLine { line_number, text } => {
            row.kind = "txt".into();
            row.meta = line_number.to_string().into();
            row.text = text.clone().into();
        }
    }
}

fn fill_table_row(
    row: &mut MdBlockRow,
    is_header: bool,
    cells: &[String],
    alignments: &[TableAlignment],
) {
    row.kind = if is_header {
        "table-header".into()
    } else {
        "table-row".into()
    };
    let cell_vec: Vec<SharedString> = cells.iter().map(|c| c.clone().into()).collect();
    let align_vec: Vec<i32> = alignments
        .iter()
        .map(|a| match a {
            TableAlignment::Left => 0,
            TableAlignment::Center => 1,
            TableAlignment::Right => 2,
        })
        .collect();
    row.cells = ModelRc::from(Rc::new(VecModel::from(cell_vec)));
    row.table_aligns = ModelRc::from(Rc::new(VecModel::from(align_vec)));
}

fn fill_list_row(row: &mut MdBlockRow, block: &MdBlock) {
    let MdBlock::ListItem {
        ordered,
        index,
        depth,
        checked,
        text,
        links,
    } = block
    else {
        return;
    };
    row.kind = "list".into();
    row.level = i32::from(*depth);
    row.checked = match checked {
        Some(true) => 1,
        Some(false) => 0,
        None => -1,
    };
    row.meta = if *ordered {
        format!("{index}.").into()
    } else {
        "".into()
    };
    row.text = text.clone().into();
    if let Some(first) = links.first() {
        row.link_url = first.url.clone().into();
    }
}

fn attach_asset(
    row: &mut MdBlockRow,
    asset: Option<&RenderedAsset>,
    err: Option<&String>,
    dpr: f32,
) {
    if let Some(a) = asset {
        let buf = SharedPixelBuffer::clone_from_slice(&a.rgba, a.width, a.height);
        row.img = Image::from_rgba8(buf);
        row.has_image = true;
        row.img_w = (a.width as f32) / dpr.max(1.0);
        row.img_h = (a.height as f32) / dpr.max(1.0);
    } else if let Some(msg) = err {
        row.error_text = msg.clone().into();
    }
}
