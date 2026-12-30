//! Penghitung status saluran dan penghapusan batch saluran Gagal / Offline Radio & TV.

use std::{cell::RefCell, rc::Rc};

use crate::{
    domain::stream::{Channel, StreamStatus},
    ui::{MainWindow, StatusTone},
};

use super::{AppState, shell, stream_list, stream_view::StreamUiState};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StatusCounts {
    pub live: i32,
    pub failed: i32,
    pub offline: i32,
}

#[must_use]
pub fn count_channel_statuses(channels: &[Channel]) -> StatusCounts {
    let mut live = 0i32;
    let mut failed = 0i32;
    let mut offline = 0i32;
    for ch in channels {
        match ch.status {
            StreamStatus::Live => live = live.saturating_add(1),
            StreamStatus::Error => failed = failed.saturating_add(1),
            StreamStatus::Offline => offline = offline.saturating_add(1),
            StreamStatus::Unknown | StreamStatus::Checking | StreamStatus::Buffering => {}
        }
    }
    StatusCounts {
        live,
        failed,
        offline,
    }
}

pub fn delete_channels_by_statuses(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    stream: &Rc<RefCell<StreamUiState>>,
    statuses: &[StreamStatus],
) {
    if stream.borrow().checking {
        shell::set_status(
            ui,
            "Hentikan pemeriksaan status sebelum menghapus saluran",
            StatusTone::Warn,
        );
        return;
    }

    let (removed, active_cleared) = {
        let mut s = stream.borrow_mut();
        let before = s.all_channels.len();
        s.all_channels.retain(|c| !statuses.contains(&c.status));
        let removed = before.saturating_sub(s.all_channels.len());
        let mut active_cleared = false;
        if let Some(active_id) = s.active_channel_id
            && !s.all_channels.iter().any(|c| c.id == active_id)
        {
            s.active_channel_id = None;
            s.epg_model.set_vec(Vec::new());
            active_cleared = true;
        }
        (removed, active_cleared)
    };

    if removed == 0 {
        shell::set_status(
            ui,
            "Tidak ada saluran dengan status tersebut",
            StatusTone::Neutral,
        );
        return;
    }

    let statuses_owned = statuses.to_vec();
    if let Err(err) = state.borrow().storage.submit(Box::new(move |db| {
        if let Err(db_err) = db.delete_channels_by_statuses(&statuses_owned) {
            tracing::warn!(error = %db_err, "gagal menghapus saluran bermasalah dari SQLite");
        }
    })) {
        tracing::warn!(error = %err, "gagal mengirim tugas hapus saluran");
    }

    stream_list::rebuild_groups(stream);
    stream_list::apply_filter_to_ui(ui, stream);

    let mut d = ui.get_radio_tv();
    if active_cleared {
        d.selected_name = "".into();
        d.selected_group_label = "".into();
    }
    if d.failed_count + d.offline_count == 0 {
        d.prune_open = false;
    }
    ui.set_radio_tv(d);
    shell::set_status(
        ui,
        &format!("{removed} saluran dihapus dari daftar"),
        StatusTone::Ok,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn sync_health_progress_ui(
    ui: &MainWindow,
    done: usize,
    total: usize,
    shown: usize,
    all_total: usize,
    still_checking: bool,
    finished: bool,
    latest_name: Option<String>,
    counts: StatusCounts,
) {
    let mut d = ui.get_radio_tv();
    d.checking = still_checking;
    d.live_count = counts.live;
    d.failed_count = counts.failed;
    d.offline_count = counts.offline;
    if finished {
        d.check_progress = 0.0;
        d.check_current_name = "".into();
        d.count_text = format!(
            "{shown} / {all_total} {}",
            crate::domain::i18n::tr("saluran", "channels")
        )
        .into();
        ui.set_radio_tv(d);
        shell::set_status(
            ui,
            &format!(
                "{} {done}/{total}",
                crate::domain::i18n::tr("Selesai diperiksa", "Finished checking")
            ),
            StatusTone::Ok,
        );
    } else if still_checking {
        let label = format!(
            "{} {done}/{total}",
            crate::domain::i18n::tr("Diperiksa", "Checked")
        );
        d.check_progress = if total > 0 {
            done as f32 / total as f32
        } else {
            0.0
        };
        d.check_status_text = format!("{done} / {total}").into();
        if let Some(name) = latest_name {
            d.check_current_name = name.into();
        }
        d.count_text = label.clone().into();
        ui.set_radio_tv(d);
        shell::set_status(ui, &label, StatusTone::Info);
    } else {
        ui.set_radio_tv(d);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::stream::StreamKind;

    fn sample_channel(id: i64, status: StreamStatus) -> Channel {
        Channel {
            id,
            source_id: None,
            kind: StreamKind::Tv,
            name: format!("Ch {id}"),
            tvg_id: None,
            tvg_name: None,
            group_title: "Umum".into(),
            country: None,
            logo_url: None,
            stream_url: format!("https://ex.test/{id}.m3u8"),
            is_favorite: false,
            status,
            last_watched_at: None,
        }
    }

    #[test]
    fn counts_live_failed_and_offline_accurately() {
        let list = vec![
            sample_channel(1, StreamStatus::Live),
            sample_channel(2, StreamStatus::Live),
            sample_channel(3, StreamStatus::Error),
            sample_channel(4, StreamStatus::Offline),
            sample_channel(5, StreamStatus::Unknown),
        ];
        assert_eq!(
            count_channel_statuses(&list),
            StatusCounts {
                live: 2,
                failed: 1,
                offline: 1,
            }
        );
    }
}
