//! Puts what is installed into the setup, packed with zlib, less than half as large: `MENISCUS_PAYLOAD` names the folder with Meniscus.exe and
//! meniscus_dialog.dll, `licenses/` comes from beside the crates. Without it the setup still builds, and says when it
//! is run that there is nothing in it.

use std::{env, fs, io::Write, path::Path, path::PathBuf, process::Command};

include!("../meniscus/icon.rs");
include!("../render/src/languages.rs");

/// The texts of `lang/` that are the setup's: the English, and the same in each of the other languages.
fn says() -> String {
    let read = |name: &str| -> serde_json::Value {
        let text = fs::read_to_string(format!("../../lang/{name}.json")).unwrap_or_else(|e| panic!("lang/{name}.json: {e}"));
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("lang/{name}.json: {e}"))
    };
    let texts = read("texts");
    let own = |t: &&serde_json::Value| t["where"].as_str().is_some_and(|w| w.starts_with("crates/setup/"));
    let english: Vec<&str> = texts.as_array().expect("a list of texts").iter().filter(own).map(|t| t["text"].as_str().expect("a text")).collect();
    let mut out = format!("const ENGLISH: &[&str] = &{english:?};\nconst SAYS: &[&[&str]] = &[\n");
    for (code, _) in &LANGUAGES[1..] {
        let all = read(code);
        let said: Vec<&str> = english.iter().map(|k| all[*k].as_str().unwrap_or_else(|| panic!("lang/{code}.json lacks {k}"))).collect();
        out += &format!("    &{said:?},\n");
    }
    out + "];\n"
}

fn main() {
    println!("cargo:rerun-if-env-changed=MENISCUS_PAYLOAD");
    for f in ["build.rs", "setup.manifest", "../meniscus/icon.rs", "../render/src/languages.rs", "../../lang"] {
        println!("cargo:rerun-if-changed={f}");
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    fs::write(out.join("says.rs"), says()).expect("write what it says");
    let mut all = String::new();
    if let Some(from) = env::var_os("MENISCUS_PAYLOAD").map(PathBuf::from) {
        let mut add = |name: &str, at: &Path| {
            println!("cargo:rerun-if-changed={}", at.display());
            assert!(at.is_file(), "{} is not there", at.display());
            let bytes = fs::read(at).expect("read what is installed");
            let mut zip = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
            zip.write_all(&bytes).expect("pack");
            let packed = out.join(format!("{}.z", name.replace('\\', "_")));
            fs::write(&packed, zip.finish().expect("pack")).expect("write what is packed");
            all += &format!("    ({name:?}, {}, include_bytes!({packed:?})),\n", bytes.len());
        };
        for name in ["Meniscus.exe", "meniscus_dialog.dll"] {
            add(name, &from.join(name));
        }
        let mut texts: Vec<_> = fs::read_dir("../../licenses").into_iter().flatten().flatten().map(|e| e.path()).collect();
        texts.sort();
        for at in texts {
            add(&format!(r"licenses\{}", at.file_name().expect("a name").to_string_lossy()), &at);
        }
    }
    fs::write(out.join("payload.rs"), format!("/// Each file by its place in the folder of Meniscus, how large it is, and what it is, packed.\npub const PAYLOAD: &[(&str, usize, &[u8])] = &[\n{all}];\n")).expect("write payload.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let version = env::var("CARGO_PKG_VERSION").expect("version");
    let numbers = version.replace('.', ",");
    write_ico(&out.join("meniscus.ico"));
    fs::copy("setup.manifest", out.join("setup.manifest")).expect("copy the manifest");
    let rc = format!(
        r#"1 24 "setup.manifest"
1 ICON "meniscus.ico"
1 VERSIONINFO
FILEVERSION {numbers},0
PRODUCTVERSION {numbers},0
FILEOS 0x40004
FILETYPE 1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "FileDescription", "Meniscus Setup"
      VALUE "ProductName", "Meniscus"
      VALUE "FileVersion", "{version}"
      VALUE "ProductVersion", "{version}"
      VALUE "OriginalFilename", "Meniscus-Setup.exe"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 0x4B0
  END
END
"#
    );
    fs::write(out.join("setup.rc"), rc).expect("write resource");
    let windres = env::var_os("WINDRES").unwrap_or_else(|| "x86_64-w64-mingw32-windres".into());
    let obj = out.join("setup.o");
    let status = Command::new(windres).current_dir(&out).args(["-i", "setup.rc", "-O", "coff", "-o"]).arg(&obj).status().expect("start windres");
    assert!(status.success(), "could not embed the resources of the setup");
    println!("cargo:rustc-link-arg-bin=Meniscus-Setup={}", obj.display());
}
