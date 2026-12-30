//! Integrasi Windows System Tray (`tray-icon`) pada thread pesan Win32 terpisah
//! (agar menu klik-kanan `TrackPopupMenu` tidak membekukan render video OpenGL utama)
//! beserta notifikasi Toast WinRT.

use std::thread;
#[cfg(windows)]
use std::{cell::RefCell, sync::mpsc, thread::JoinHandle};

use image::ImageFormat;
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem},
};

const TRAY_ICO_BYTES: &[u8] = include_bytes!("../../ui/assets/mplay.ico");

/// Aksi pengguna dari ikon atau menu konteks System Tray Windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    ToggleWindow,
    PlayPause,
    Next,
    Quit,
}

struct TrayMenuIds {
    toggle: MenuId,
    play_pause: MenuId,
    next: MenuId,
    quit: MenuId,
}

/// Pengendali ikon System Tray dan menu klik-kanannya.
pub struct WinTrayController {
    #[cfg(windows)]
    host_wnd: winsafe::gui::WindowMain,
    #[cfg(windows)]
    worker: Option<JoinHandle<()>>,
    #[cfg(not(windows))]
    _tray: TrayIcon,
    ids: TrayMenuIds,
}

impl WinTrayController {
    /// Membangun ikon System Tray MPlay pada thread pesan Win32 khusus agar menu modal tidak membekukan UI/video.
    pub fn try_new() -> Option<Self> {
        #[cfg(windows)]
        {
            spawn_windows_tray_thread()
        }
        #[cfg(not(windows))]
        {
            let icon = load_embedded_tray_icon()?;
            let (tray, ids) = build_tray_icon(icon)?;
            Some(Self { _tray: tray, ids })
        }
    }

    /// Memanen aksi menu maupun klik ikon tray yang masuk sejak tick terakhir.
    pub fn drain_actions(&self) -> Vec<TrayAction> {
        let mut out = Vec::new();
        while let Ok(ev) = MenuEvent::receiver().try_recv() {
            if ev.id == self.ids.toggle {
                out.push(TrayAction::ToggleWindow);
            } else if ev.id == self.ids.play_pause {
                out.push(TrayAction::PlayPause);
            } else if ev.id == self.ids.next {
                out.push(TrayAction::Next);
            } else if ev.id == self.ids.quit {
                out.push(TrayAction::Quit);
            }
        }
        while let Ok(ev) = TrayIconEvent::receiver().try_recv() {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }
            | TrayIconEvent::DoubleClick {
                button: MouseButton::Left,
                ..
            } = ev
            {
                out.push(TrayAction::ToggleWindow);
            }
        }
        out
    }
}

#[cfg(windows)]
impl Drop for WinTrayController {
    fn drop(&mut self) {
        use winsafe::prelude::*;
        let close_wnd = self.host_wnd.clone();
        self.host_wnd.run_ui_thread(move || {
            let _ = close_wnd.hwnd().DestroyWindow();
            Ok(())
        });
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(windows)]
thread_local! {
    static THREAD_TRAY_ICON: RefCell<Option<TrayIcon>> = const { RefCell::new(None) };
}

#[cfg(windows)]
fn spawn_windows_tray_thread() -> Option<WinTrayController> {
    use winsafe::{co, gui, prelude::*};

    let (tx, rx) = mpsc::channel::<Option<TrayMenuIds>>();
    let wnd = gui::WindowMain::new(gui::WindowMainOpts {
        title: "MPlayTrayHost",
        size: (0, 0),
        style: co::WS::POPUP,
        ex_style: co::WS_EX::TOOLWINDOW | co::WS_EX::NOACTIVATE,
        ..Default::default()
    });

    let thread_wnd = wnd.clone();
    let tx_cell = RefCell::new(Some(tx));

    wnd.on().wm_create(move |_| {
        let built = load_embedded_tray_icon().and_then(build_tray_icon);
        if let Some((tray, ids)) = built {
            THREAD_TRAY_ICON.with(|slot| *slot.borrow_mut() = Some(tray));
            if let Some(sender) = tx_cell.borrow_mut().take() {
                let _ = sender.send(Some(ids));
            }
        } else if let Some(sender) = tx_cell.borrow_mut().take() {
            let _ = sender.send(None);
        }
        Ok(0)
    });

    wnd.on().wm_destroy(|| {
        THREAD_TRAY_ICON.with(|slot| *slot.borrow_mut() = None);
        Ok(())
    });

    let Ok(worker) = thread::Builder::new()
        .name("mplay-tray".into())
        .spawn(move || {
            if let Err(err) = thread_wnd.run_main(Some(co::SW::HIDE)) {
                tracing::warn!(error = %err, "event loop tray berakhir dengan galat");
            }
        })
    else {
        return None;
    };

    match rx.recv() {
        Ok(Some(ids)) => Some(WinTrayController {
            host_wnd: wnd,
            worker: Some(worker),
            ids,
        }),
        _ => {
            let close_wnd = wnd.clone();
            wnd.run_ui_thread(move || {
                let _ = close_wnd.hwnd().DestroyWindow();
                Ok(())
            });
            let _ = worker.join();
            None
        }
    }
}

fn build_tray_icon(icon: Icon) -> Option<(TrayIcon, TrayMenuIds)> {
    use crate::domain::i18n;
    let menu = Menu::new();
    let item_toggle = MenuItem::new(
        i18n::tr("Tampilkan / Sembunyikan MPlay", "Show / Hide MPlay"),
        true,
        None,
    );
    let item_play = MenuItem::new(i18n::tr("Putar / Jeda", "Play / Pause"), true, None);
    let item_next = MenuItem::new(i18n::tr("Berikutnya", "Next"), true, None);
    let item_quit = MenuItem::new(i18n::tr("Keluar", "Quit"), true, None);

    let ids = TrayMenuIds {
        toggle: item_toggle.id().clone(),
        play_pause: item_play.id().clone(),
        next: item_next.id().clone(),
        quit: item_quit.id().clone(),
    };

    if let Err(err) = menu.append_items(&[
        &item_toggle,
        &PredefinedMenuItem::separator(),
        &item_play,
        &item_next,
        &PredefinedMenuItem::separator(),
        &item_quit,
    ]) {
        tracing::warn!(error = %err, "gagal menyusun menu System Tray");
        return None;
    }

    match TrayIconBuilder::new()
        .with_tooltip("MPlay")
        .with_icon(icon)
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()
    {
        Ok(tray) => Some((tray, ids)),
        Err(err) => {
            tracing::warn!(error = %err, "gagal membuat ikon System Tray");
            None
        }
    }
}

fn load_embedded_tray_icon() -> Option<Icon> {
    let img = image::load_from_memory_with_format(TRAY_ICO_BYTES, ImageFormat::Ico)
        .map_err(|err| tracing::warn!(error = %err, "gagal mendekode mplay.ico untuk tray"))
        .ok()?
        .into_rgba8();
    let (w, h) = img.dimensions();
    Icon::from_rgba(img.into_raw(), w, h)
        .map_err(|err| tracing::warn!(error = %err, "gagal membuat tray icon RGBA"))
        .ok()
}

/// Mengirim notifikasi Toast Windows secara asynchronous agar tidak memblokir UI.
pub fn send_completion_toast(title: &str, body: &str) {
    #[cfg(windows)]
    {
        let title_owned = title.to_string();
        let body_owned = body.to_string();
        thread::spawn(move || {
            use tauri_winrt_notification::{Duration, Sound, Toast};
            super::win_open_with::ensure_aumid_registered();
            let primary = Toast::new(super::win_open_with::MPLAY_AUMID)
                .title(&title_owned)
                .text1(&body_owned)
                .sound(Some(Sound::Default))
                .duration(Duration::Short)
                .show();
            if primary.is_err() {
                let _ = Toast::new(Toast::POWERSHELL_APP_ID)
                    .title(&title_owned)
                    .text1(&body_owned)
                    .sound(Some(Sound::Default))
                    .duration(Duration::Short)
                    .show();
            }
        });
    }
    #[cfg(not(windows))]
    {
        let _ = (title, body);
    }
}
