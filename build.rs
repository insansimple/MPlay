use std::{
    collections::HashMap,
    env,
    path::{Path, PathBuf},
};

#[allow(clippy::expect_used)] // Build script harus gagal cepat jika kompilasi Slint bermasalah.
fn main() {
    configure_libmpv_link_search();

    let library = HashMap::from([("lucide".to_string(), PathBuf::from(lucide_slint::lib()))]);
    let config = slint_build::CompilerConfiguration::new().with_library_paths(library);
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
    }
}

fn has_mpv_import_lib(dir: &Path) -> bool {
    dir.join("mpv.lib").is_file() || dir.join("libmpv.dll.a").is_file()
}
