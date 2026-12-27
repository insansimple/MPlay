//! Pengawal Single-Instance & penerusan argumen CLI antar-proses lewat lock berkas OS + IPC loopback.
//! Menghindari proses ganda & bentrok kunci SQLite saat pengguna membuka berkas dari Explorer.

use std::{
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use crate::domain::desktop_integration::LaunchRequest;

const LOCK_FILENAME: &str = "mplay_instance.lock";
const PORT_FILENAME: &str = "mplay_instance.port";
const CONNECT_TIMEOUT_MS: u64 = 350;
const RETRY_DELAY_MS: u64 = 30;
const MAX_FORWARD_RETRIES: usize = 8;

/// Hasil inisialisasi single-instance saat startup.
pub enum InstanceStartup {
    /// Proses ini adalah pemilik utama (atau mode single-instance dinonaktifkan).
    Primary(Option<SingleInstanceHost>),
    /// Argumen sudah diteruskan ke jendela MPlay yang sedang berjalan; proses ini bisa keluar.
    Forwarded,
}

/// Penjaga siklus hidup host single-instance dan penerima `LaunchRequest` masuk.
pub struct SingleInstanceHost {
    lock_file: Option<File>,
    port_path: PathBuf,
    stop: Arc<AtomicBool>,
    listen_addr: String,
    rx: mpsc::Receiver<LaunchRequest>,
    worker: Option<JoinHandle<()>>,
}

impl SingleInstanceHost {
    /// Mengambil semua permintaan peluncuran baru yang dikirim instance lain (non-blocking).
    pub fn drain_requests(&self) -> Vec<LaunchRequest> {
        let mut out = Vec::new();
        while let Ok(req) = self.rx.try_recv() {
            out.push(req);
        }
        out
    }
}

impl Drop for SingleInstanceHost {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(&self.listen_addr);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
        let _ = fs::remove_file(&self.port_path);
        drop(self.lock_file.take());
    }
}

/// Mencoba menjadi instance utama atau meneruskan `request` ke instance yang sudah berjalan.
pub fn acquire_or_forward(
    data_dir: &Path,
    request: &LaunchRequest,
    enabled: bool,
) -> InstanceStartup {
    if !enabled {
        return InstanceStartup::Primary(None);
    }
    let lock_path = data_dir.join(LOCK_FILENAME);
    let port_path = data_dir.join(PORT_FILENAME);

    let Ok(file) = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&lock_path)
    else {
        return InstanceStartup::Primary(None);
    };

    match file.try_lock() {
        Ok(()) => InstanceStartup::Primary(start_host(file, port_path)),
        Err(std::fs::TryLockError::WouldBlock) => {
            if forward_to_existing(&port_path, request) {
                InstanceStartup::Forwarded
            } else {
                // Jika instance lama tidak merespons (baru saja tutup), tetap buka jendela normal.
                tracing::warn!("instance MPlay terdeteksi terkunci namun IPC tidak merespons");
                InstanceStartup::Primary(None)
            }
        }
        Err(std::fs::TryLockError::Error(err)) => {
            tracing::warn!(error = %err, "gagal mengunci berkas single-instance");
            InstanceStartup::Primary(None)
        }
    }
}

fn start_host(lock_file: File, port_path: PathBuf) -> Option<SingleInstanceHost> {
    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(l) => l,
        Err(err) => {
            tracing::warn!(error = %err, "gagal membuka socket IPC single-instance");
            return None;
        }
    };
    let addr = match listener.local_addr() {
        Ok(a) => a,
        Err(err) => {
            tracing::warn!(error = %err, "gagal membaca alamat IPC single-instance");
            return None;
        }
    };
    let listen_addr = addr.to_string();
    if let Err(err) = fs::write(&port_path, listen_addr.as_bytes()) {
        tracing::warn!(error = %err, "gagal menyimpan port IPC single-instance");
    }

    let (tx, rx) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_flag = Arc::clone(&stop);

    let worker = thread::spawn(move || {
        for stream in listener.incoming() {
            if stop_flag.load(Ordering::SeqCst) {
                break;
            }
            let Ok(mut conn) = stream else {
                continue;
            };
            let _ = conn.set_read_timeout(Some(Duration::from_millis(CONNECT_TIMEOUT_MS)));
            let mut line = String::new();
            let mut reader = BufReader::new(&conn);
            if reader.read_line(&mut line).is_ok() {
                let trimmed = line.trim();
                if !trimmed.is_empty()
                    && let Ok(req) = serde_json::from_str::<LaunchRequest>(trimmed)
                {
                    let _ = tx.send(req);
                }
            }
            let _ = conn.write_all(b"OK\n");
        }
    });

    Some(SingleInstanceHost {
        lock_file: Some(lock_file),
        port_path,
        stop,
        listen_addr,
        rx,
        worker: Some(worker),
    })
}

/// Mencoba meneruskan `request` ke instance utama MPlay yang sedang aktif dengan 1 percobaan cepat.
pub fn try_forward_once(port_path: &Path, request: &LaunchRequest) -> bool {
    let Ok(payload) = serde_json::to_string(request) else {
        return false;
    };
    send_payload_to_port_file(port_path, &payload)
}

fn forward_to_existing(port_path: &Path, request: &LaunchRequest) -> bool {
    let Ok(payload) = serde_json::to_string(request) else {
        return false;
    };
    for _ in 0..MAX_FORWARD_RETRIES {
        if send_payload_to_port_file(port_path, &payload) {
            return true;
        }
        thread::sleep(Duration::from_millis(RETRY_DELAY_MS));
    }
    false
}

fn send_payload_to_port_file(port_path: &Path, payload: &str) -> bool {
    let Ok(raw_addr) = fs::read_to_string(port_path) else {
        return false;
    };
    let Ok(parsed) = raw_addr.trim().parse() else {
        return false;
    };
    let Ok(mut stream) =
        TcpStream::connect_timeout(&parsed, Duration::from_millis(CONNECT_TIMEOUT_MS))
    else {
        return false;
    };
    let _ = stream.set_write_timeout(Some(Duration::from_millis(CONNECT_TIMEOUT_MS)));
    let _ = stream.set_read_timeout(Some(Duration::from_millis(CONNECT_TIMEOUT_MS)));
    if stream.write_all(format!("{payload}\n").as_bytes()).is_err() {
        return false;
    }
    let mut ack = String::new();
    let mut reader = BufReader::new(stream);
    if reader.read_line(&mut ack).is_ok() && ack.trim() == "OK" {
        return true;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::storage::ActivePageKind;

    #[test]
    fn acquires_host_forwards_second_launch_and_releases_on_drop() {
        let dir = env_temp_test_dir("single_instance_handoff");
        let _ = fs::create_dir_all(&dir);

        let initial = LaunchRequest::default();
        let host = match acquire_or_forward(&dir, &initial, true) {
            InstanceStartup::Primary(Some(h)) => h,
            _ => panic!("proses pertama harus menjadi Primary host"),
        };

        let second = LaunchRequest {
            files: vec![PathBuf::from("D:\\Video\\Sample.mkv")],
            enqueue: true,
            initial_tab: Some(ActivePageKind::NowPlaying),
            ..Default::default()
        };
        assert!(matches!(
            acquire_or_forward(&dir, &second, true),
            InstanceStartup::Forwarded
        ));

        thread::sleep(Duration::from_millis(40));
        let received = host.drain_requests();
        assert_eq!(received, vec![second]);

        drop(host);
        assert!(matches!(
            acquire_or_forward(&dir, &initial, true),
            InstanceStartup::Primary(Some(_))
        ));
        let _ = fs::remove_dir_all(&dir);
    }

    fn env_temp_test_dir(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("mplay_{tag}_{}", std::process::id()))
    }
}
