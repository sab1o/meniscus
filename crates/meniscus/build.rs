//! Embeds meniscus.manifest and a generated multi-size Meniscus icon into Meniscus.exe.

use std::{env, fs, path::PathBuf, process::Command};

include!("icon.rs");

/// Where updates come from and whose signature they need, for `update.rs`. dev/release.ps1 can name another folder to
/// try it out. A file that is not there is as one that is empty: no updates.
fn release() {
    println!("cargo:rerun-if-env-changed=MENISCUS_RELEASE");
    let from = env::var_os("MENISCUS_RELEASE").map_or_else(|| PathBuf::from("../../release"), PathBuf::from);
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    for name in ["source.txt", "key.pub"] {
        let at = from.join(name);
        println!("cargo:rerun-if-changed={}", at.display());
        fs::write(out.join(name), fs::read_to_string(at).unwrap_or_default().trim()).expect("write release source");
    }
}

fn main() {
    println!("cargo:rerun-if-changed=meniscus.manifest");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=icon.rs");
    release();
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let manifest = fs::read_to_string("meniscus.manifest").expect("read executable manifest");
    let manifest_path = out.join("Meniscus.manifest");
    let ico_path = out.join("meniscus.ico");
    let resource_path = out.join("Meniscus.rc");
    let obj = out.join("Meniscus.o");
    fs::write(manifest_path, manifest).expect("write executable manifest");
    write_ico(&ico_path);
    fs::write(&resource_path, "1 24 \"Meniscus.manifest\"\n1 ICON \"meniscus.ico\"\n").expect("write resource");
    let windres = env::var_os("WINDRES").unwrap_or_else(|| "x86_64-w64-mingw32-windres".into());
    let status = Command::new(windres)
        .current_dir(out)
        .args(["-i", "Meniscus.rc", "-O", "coff", "-o"])
        .arg(&obj)
        .status()
        .expect("start windres");
    assert!(status.success(), "could not embed Meniscus resources");
    println!("cargo:rustc-link-arg-bin=Meniscus={}", obj.display());
}
