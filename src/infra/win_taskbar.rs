//! Integrasi Windows Taskbar Progress (`ITaskbarList3`), AUMID proses, dan pemulihan fokus jendela.

use crate::domain::desktop_integration::TaskbarProgressState;

/// Mendaftarkan AppUserModelID proses Windows saat startup agar taskbar & notifikasi menyatu ke MPlay.
pub fn init_process_app_id() {
    #[cfg(windows)]
    {
        let _ = winsafe::SetCurrentProcessExplicitAppUserModelID(super::win_open_with::MPLAY_AUMID);
        super::win_open_with::ensure_aumid_registered();
    }
}

/// Memulihkan dan mengangkat jendela utama MPlay ke depan (foreground) saat menerima handoff instance baru.
pub fn restore_and_focus_main_window() {
    #[cfg(windows)]
    {
        if let Some(hwnd) = locate_own_main_hwnd() {
            let _ = hwnd.ShowWindow(winsafe::co::SW::RESTORE);
            let _ = hwnd.SetForegroundWindow();
        }
    }
}

/// Pengendali bilah progres Taskbar Windows (`ITaskbarList3`) tanpa menulis blok `unsafe`.
#[derive(Default)]
pub struct WinTaskbarProgress {
    #[cfg(windows)]
    com_ready: bool,
    #[cfg(windows)]
    taskbar: Option<winsafe::ITaskbarList3>,
    last_state: Option<TaskbarProgressState>,
}

impl WinTaskbarProgress {
    /// Menyinkronkan status progres Taskbar dengan perubahan minimal (anti-spam COM).
    pub fn sync(&mut self, enabled: bool, next: TaskbarProgressState) {
        let effective = if enabled {
            next
        } else {
            TaskbarProgressState::NoProgress
        };
        if !should_push_taskbar_update(self.last_state, effective) {
            return;
        }
        self.last_state = Some(effective);

        #[cfg(windows)]
        self.apply_windows(effective);
    }

    #[cfg(windows)]
    fn ensure_taskbar(&mut self) -> Option<&winsafe::ITaskbarList3> {
        use winsafe::{co, prelude::*};
        if !self.com_ready {
            // Event loop Slint/winit umumnya sudah menginisialisasi STA; Abaikan S_FALSE/RPC_E_CHANGED_MODE.
            let _ = winsafe::CoInitializeEx(
                co::COINIT::APARTMENTTHREADED | co::COINIT::DISABLE_OLE1DDE,
            );
            self.com_ready = true;
        }
        if self.taskbar.is_none() {
            match winsafe::CoCreateInstance::<winsafe::ITaskbarList3>(
                &co::CLSID::TaskbarList,
                None::<&winsafe::IUnknown>,
                co::CLSCTX::INPROC_SERVER,
            ) {
                Ok(tb) => {
                    if let Err(err) = tb.HrInit() {
                        tracing::warn!(error = %err, "HrInit ITaskbarList3 gagal");
                        return None;
                    }
                    self.taskbar = Some(tb);
                }
                Err(err) => {
                    tracing::warn!(error = %err, "gagal membuat ITaskbarList3");
                    return None;
                }
            }
        }
        self.taskbar.as_ref()
    }

    #[cfg(windows)]
    fn apply_windows(&mut self, state: TaskbarProgressState) {
        use winsafe::{co, prelude::*};
        let Some(hwnd) = locate_own_main_hwnd() else {
            return;
        };
        let Some(tb) = self.ensure_taskbar() else {
            return;
        };

        match state {
            TaskbarProgressState::NoProgress => {
                let _ = tb.SetProgressState(&hwnd, co::TBPF::NOPROGRESS);
            }
            TaskbarProgressState::Indeterminate => {
                let _ = tb.SetProgressState(&hwnd, co::TBPF::INDETERMINATE);
            }
            TaskbarProgressState::Normal(p) => {
                let val = ((p.clamp(0.0, 1.0)) * 100.0).round() as u64;
                let _ = tb.SetProgressState(&hwnd, co::TBPF::NORMAL);
                let _ = tb.SetProgressValue(&hwnd, val.max(1), 100);
            }
            TaskbarProgressState::Error(p) => {
                let val = ((p.clamp(0.0, 1.0)) * 100.0).round() as u64;
                let _ = tb.SetProgressState(&hwnd, co::TBPF::ERROR);
                let _ = tb.SetProgressValue(&hwnd, val.max(1), 100);
            }
        }
    }
}

#[cfg(windows)]
fn locate_own_main_hwnd() -> Option<winsafe::HWND> {
    let my_pid = std::process::id();
    let mut found: Option<winsafe::HWND> = None;
    let _ = winsafe::EnumWindows(|hwnd| {
        let (_, pid) = hwnd.GetWindowThreadProcessId();
        if pid != my_pid || !hwnd.IsWindowVisible() {
            return true;
        }
        if let Ok(title) = hwnd.GetWindowText()
            && title.contains("MPlay")
        {
            found = Some(hwnd);
            return false;
        }
        true
    });
    found
}

fn should_push_taskbar_update(
    prev: Option<TaskbarProgressState>,
    next: TaskbarProgressState,
) -> bool {
    match (prev, next) {
        (None, _) => true,
        (Some(TaskbarProgressState::Normal(a)), TaskbarProgressState::Normal(b))
        | (Some(TaskbarProgressState::Error(a)), TaskbarProgressState::Error(b)) => {
            ((a * 100.0).round() as i32) != ((b * 100.0).round() as i32)
        }
        (Some(a), b) => std::mem::discriminant(&a) != std::mem::discriminant(&b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn throttles_identical_percentage_updates() {
        assert!(should_push_taskbar_update(
            None,
            TaskbarProgressState::NoProgress
        ));
        assert!(!should_push_taskbar_update(
            Some(TaskbarProgressState::Normal(0.501)),
            TaskbarProgressState::Normal(0.504)
        ));
        assert!(should_push_taskbar_update(
            Some(TaskbarProgressState::Normal(0.50)),
            TaskbarProgressState::Normal(0.51)
        ));
    }
}
