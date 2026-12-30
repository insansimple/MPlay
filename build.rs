use std::{
    collections::HashMap,
    env,
    path::{Path, PathBuf},
};

#[allow(clippy::expect_used)] // Build script harus gagal cepat jika kompilasi Slint bermasalah.
fn main() {
    configure_libmpv_link_search();

    let library = HashMap::from([("lucide".to_string(), PathBuf::from(lucide_slint::lib()))]);
    let config = slint_build::CompilerConfiguration::new()
        .with_library_paths(library)
        .with_bundled_translations("i18n")
        .with_default_translation_context(slint_build::DefaultTranslationContext::None);
    slint_build::compile_with_config("ui/main.slint", config).expect("kompilasi Slint gagal");
}

fn configure_libmpv_link_search() {
    println!("cargo:rerun-if-env-changed=LIBMPV_DIR");
    let candidate = env::var_os("LIBMPV_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("vendor/mpv"));

    if has_mpv_import_lib(&candidate) {
        println!("cargo:rustc-link-search=native={}", candidate.display());
    }

    // Keputusan #5: tunda pemuatan libmpv-2.dll di Windows MSVC agar MPlay tetap bisa terbuka
    // untuk menampilkan alur unduh awal saat DLL belum tersedia.
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:libmpv-2.dll");
        println!("cargo:rustc-link-lib=delayimp");
        embed_windows_app_icon();
    }
}

fn embed_windows_app_icon() {
    let ico = PathBuf::from("ui/assets/mplay.ico");
    println!("cargo:rerun-if-changed={}", ico.display());
    let Ok(manifest_dir) = env::var("CARGO_MANIFEST_DIR") else {
        return;
    };
    let Ok(out_dir) = env::var("OUT_DIR") else {
        return;
    };
    let abs_ico = PathBuf::from(manifest_dir).join(&ico);
    if !abs_ico.is_file() {
        return;
    }
    let Some(rc_exe) = find_windows_rc_exe() else {
        return;
    };
    let rc_path = PathBuf::from(&out_dir).join("mplay_icon.rc");
    let res_path = PathBuf::from(&out_dir).join("mplay_icon.res");
    let ico_escaped = abs_ico.display().to_string().replace('\\', "/");
    if std::fs::write(&rc_path, format!("1 ICON \"{ico_escaped}\"\n")).is_err() {
        return;
    }
    if let Ok(status) = std::process::Command::new(rc_exe)
        .args(["/nologo", "/fo"])
        .arg(&res_path)
        .arg(&rc_path)
        .status()
        && status.success()
        && res_path.is_file()
    {
        println!(
            "cargo:rustc-link-arg-bin=media_player={}",
            res_path.display()
        );
    }
}

fn find_windows_rc_exe() -> Option<PathBuf> {
    if let Some(pf86) = env::var_os("ProgramFiles(x86)") {
        let kits_bin = PathBuf::from(pf86).join("Windows Kits\\10\\bin");
        if let Ok(entries) = std::fs::read_dir(&kits_bin) {
            let mut vers: Vec<PathBuf> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
            vers.sort();
            for v in vers.into_iter().rev() {
                let candidate = v.join("x64").join("rc.exe");
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    Some(PathBuf::from("rc.exe"))
}

fn has_mpv_import_lib(dir: &Path) -> bool {
    dir.join("mpv.lib").is_file() || dir.join("libmpv.dll.a").is_file()
}
