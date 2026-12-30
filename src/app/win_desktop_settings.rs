//! Handler pengaturan Windows Desktop & asosiasi Explorer di layar Pengaturan.

use std::{cell::RefCell, rc::Rc};

use crate::{
    domain::i18n,
    infra::win_open_with::{
        open_windows_default_apps, register_open_with_current_exe, set_context_menu_enabled,
        unregister_open_with_current_exe,
    },
    ui::{MainWindow, StatusTone},
};

use super::{AppState, settings_view, shell};

/// Menangani aksi Pengaturan khusus integrasi Windows Desktop.
pub(super) fn handle_desktop_settings_action(
    win: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    act: &str,
    param: &str,
) -> bool {
    let enabled = param == "true";
    match act {
        "set-win-single-instance" => {
            update_desktop_bool(
                win,
                state,
                |d| d.single_instance = enabled,
                i18n::tr("Single-Instance Explorer", "Explorer Single-Instance"),
            );
        }
        "set-win-minimize-tray" => {
            update_desktop_bool(
                win,
                state,
                |d| d.minimize_to_tray = enabled,
                i18n::tr("Minimize ke System Tray", "Minimize to System Tray"),
            );
        }
        "set-win-smtc" => {
            update_desktop_bool(
                win,
                state,
                |d| d.enable_smtc = enabled,
                i18n::tr(
                    "Kontrol Media Windows (SMTC)",
                    "Windows Media Controls (SMTC)",
                ),
            );
        }
        "set-win-taskbar-progress" => {
            update_desktop_bool(
                win,
                state,
                |d| d.show_taskbar_progress = enabled,
                i18n::tr("Progres Taskbar Windows", "Windows Taskbar Progress"),
            );
        }
        "set-win-keep-awake" => {
            update_desktop_bool(
                win,
                state,
                |d| d.prevent_display_sleep_on_video = enabled,
                i18n::tr(
                    "Penjaga Layar Tetap Menyala saat Video",
                    "Keep Display Awake on Video",
                ),
            );
        }
        "set-win-notify-toast" => {
            update_desktop_bool(
                win,
                state,
                |d| d.notify_on_job_complete = enabled,
                i18n::tr("Notifikasi Tugas Selesai", "Task Completion Notifications"),
            );
        }
        _ => return handle_explorer_action(win, state, act, enabled),
    }
    true
}

fn handle_explorer_action(
    win: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    act: &str,
    enabled: bool,
) -> bool {
    match act {
        "set-win-context-menu" => match set_context_menu_enabled(enabled) {
            Ok(msg) => {
                {
                    let mut st = state.borrow_mut();
                    st.settings.desktop.explorer_context_menu = enabled;
                    st.persist_settings();
                }
                settings_view::sync_settings_to_ui(win, state);
                settings_view::refresh_diagnostics_async(state);
                shell::set_status(win, &msg, StatusTone::Ok);
            }
            Err(err) => shell::set_status(win, &err, StatusTone::Error),
        },
        "register-open-with" => {
            let ctx = state.borrow().settings.desktop.explorer_context_menu;
            match register_open_with_current_exe(ctx) {
                Ok(msg) => {
                    shell::set_status(win, &msg, StatusTone::Ok);
                    settings_view::refresh_diagnostics_async(state);
                }
                Err(err) => shell::set_status(win, &err, StatusTone::Error),
            }
        }
        "unregister-open-with" => match unregister_open_with_current_exe() {
            Ok(msg) => {
                {
                    let mut st = state.borrow_mut();
                    st.settings.desktop.explorer_context_menu = false;
                    st.persist_settings();
                }
                settings_view::sync_settings_to_ui(win, state);
                settings_view::refresh_diagnostics_async(state);
                shell::set_status(win, &msg, StatusTone::Ok);
            }
            Err(err) => shell::set_status(win, &err, StatusTone::Error),
        },
        "open-default-apps" => match open_windows_default_apps() {
            Ok(()) => shell::set_status(
                win,
                i18n::tr(
                    "Membuka Pengaturan Aplikasi Bawaan Windows",
                    "Opening Windows Default Apps Settings",
                ),
                StatusTone::Info,
            ),
            Err(err) => shell::set_status(win, &err, StatusTone::Error),
        },
        _ => return false,
    }
    true
}

fn update_desktop_bool(
    win: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    mutate: impl FnOnce(&mut crate::domain::desktop_integration::DesktopIntegrationSettings),
    label: &str,
) {
    {
        let mut st = state.borrow_mut();
        mutate(&mut st.settings.desktop);
        st.persist_settings();
    }
    settings_view::sync_settings_to_ui(win, state);
    shell::set_status(
        win,
        &format!("{label} {}", i18n::tr("diperbarui", "updated")),
        StatusTone::Ok,
    );
}
