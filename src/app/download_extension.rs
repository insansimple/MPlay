//! Aksi dialog pemasangan & status Ekstensi Chrome (MPlay Web Grabber) untuk Download Manager.

use std::{cell::RefCell, path::Path, rc::Rc};

use crate::{
    domain::i18n,
    infra::chrome_host_reg::{
        ensure_extension_folder_ready, open_chrome_extensions_and_folder,
        probe_chrome_extension_status, register_native_messaging_host,
        unregister_native_messaging_host,
    },
    ui::{MainWindow, StatusTone},
};

use super::{AppState, shell};

pub fn handle_extension_dialog_action(
    win: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    act: &str,
    param: &str,
) -> bool {
    let data_dir = state.borrow().paths.data_dir.clone();
    match act {
        "ext-prepare-and-open" => prepare_extension_and_open(win, state, &data_dir),
        "ext-copy-dir" => copy_extension_dir(win, param),
        "ext-register-host" => register_extension_host(win, state, &data_dir, param),
        "ext-unregister-host" => {
            let _ = unregister_native_messaging_host(&data_dir);
            refresh_ext_status_in_ui(win, state);
            let mut d = win.get_downloader();
            d.chrome_status_text = i18n::tr(
                "Registrasi Native Messaging Host dicabut.",
                "Native Messaging Host registration removed.",
            )
            .into();
            win.set_downloader(d);
            shell::set_status(
                win,
                i18n::tr("Native Host dicabut", "Native Host removed"),
                StatusTone::Info,
            );
        }
        "ext-refresh-status" => refresh_ext_status_in_ui(win, state),
        _ => return false,
    }
    true
}

fn prepare_extension_and_open(win: &MainWindow, state: &Rc<RefCell<AppState>>, data_dir: &Path) {
    match ensure_extension_folder_ready(data_dir) {
        Ok(dir) => {
            let _ = register_native_messaging_host(data_dir, "");
            refresh_ext_status_in_ui(win, state);
            open_chrome_extensions_and_folder(&dir);
            let mut d = win.get_downloader();
            d.chrome_ext_dir = dir.to_string_lossy().into_owned().into();
            d.chrome_status_text = i18n::tr(
                "Folder ekstensi disiapkan & Native Host otomatis terdaftar. Di Chrome aktifkan Developer mode -> Load unpacked.",
                "Extension folder prepared & Native Host auto-registered. In Chrome enable Developer mode -> Load unpacked.",
            )
            .into();
            win.set_downloader(d);
            shell::set_status(
                win,
                i18n::tr(
                    "Ekstensi siap & Native Host terdaftar",
                    "Extension ready & Native Host registered",
                ),
                StatusTone::Ok,
            );
        }
        Err(err) => set_chrome_error_status(win, &err.to_string()),
    }
}

fn copy_extension_dir(win: &MainWindow, param: &str) {
    if let Ok(mut cb) = arboard::Clipboard::new() {
        let _ = cb.set_text(param.to_string());
        let mut d = win.get_downloader();
        d.chrome_status_text = i18n::tr(
            "Lokasi folder ekstensi disalin ke papan klip.",
            "Extension folder path copied to clipboard.",
        )
        .into();
        win.set_downloader(d);
        shell::set_status(
            win,
            i18n::tr("Path folder disalin", "Folder path copied"),
            StatusTone::Ok,
        );
    }
}

fn register_extension_host(
    win: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    data_dir: &Path,
    param: &str,
) {
    match register_native_messaging_host(data_dir, param) {
        Ok(_) => {
            {
                let mut st = state.borrow_mut();
                st.settings.downloader.extension_id = param.trim().to_string();
                st.persist_settings();
            }
            refresh_ext_status_in_ui(win, state);
            let mut d = win.get_downloader();
            d.chrome_status_text = i18n::tr(
                "Native Messaging Host berhasil didaftarkan untuk Chrome.",
                "Native Messaging Host registered for Chrome.",
            )
            .into();
            win.set_downloader(d);
            shell::set_status(
                win,
                i18n::tr(
                    "Native Messaging Chrome terdaftar",
                    "Chrome Native Messaging registered",
                ),
                StatusTone::Ok,
            );
        }
        Err(err) => set_chrome_error_status(win, &err.to_string()),
    }
}

fn set_chrome_error_status(win: &MainWindow, msg: &str) {
    let mut d = win.get_downloader();
    d.chrome_status_text = msg.into();
    win.set_downloader(d);
    shell::set_status(win, msg, StatusTone::Error);
}

pub fn refresh_ext_status_in_ui(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let (data_dir, last_seen, bridge_port, bridge_token, ext_id) = {
        let st = state.borrow();
        let du = st.download_ui.borrow();
        let last_seen = du.bridge.as_ref().map(|b| b.last_seen_unix()).unwrap_or(0);
        let port = du
            .bridge
            .as_ref()
            .map(|b| b.port())
            .unwrap_or(st.settings.downloader.bridge_port);
        (
            st.paths.data_dir.clone(),
            last_seen,
            port,
            st.settings.downloader.bridge_token.clone(),
            st.settings.downloader.extension_id.clone(),
        )
    };
    let probe = probe_chrome_extension_status(&data_dir, last_seen);
    let mut d = win.get_downloader();
    d.chrome_ext_dir = probe.extension_dir.to_string_lossy().into_owned().into();
    d.chrome_native_registered = probe.native_host_registered;
    d.chrome_connected_recently = probe.connected_recently;
    d.chrome_ext_installed = probe.installed_or_ready;
    d.chrome_bridge_port = i32::from(bridge_port);
    d.chrome_bridge_token = bridge_token.into();
    if d.chrome_ext_id.is_empty() && !ext_id.is_empty() {
        d.chrome_ext_id = ext_id.into();
    }
    win.set_downloader(d);
}
