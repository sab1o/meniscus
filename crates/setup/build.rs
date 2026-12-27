//! Puts what is installed into the setup, packed with zlib, less than half as large: `MENISCUS_PAYLOAD` names the folder with Meniscus.exe and
//! meniscus_dialog.dll, `licenses/` comes from beside the crates. Without it the setup still builds, and says when it
//! is run that there is nothing in it.

use std::{env, fs, path::Path, path::PathBuf, process::Command};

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

/// All of it as one, by the packer that Windows has itself: a quarter smaller than each file by itself.
fn packed(all: &[u8]) -> Vec<u8> {
    use std::{ffi::c_void, ptr::null};
    #[link(name = "cabinet", kind = "raw-dylib")]
    unsafe extern "system" {
        fn CreateCompressor(way: u32, memory: *const c_void, to: *mut *mut c_void) -> i32;
        fn SetCompressorInformation(with: *mut c_void, what: u32, is: *const c_void, long: usize) -> i32;
        fn Compress(with: *mut c_void, from: *const u8, long: usize, to: *mut u8, room: usize, came: *mut usize) -> i32;
        fn CloseCompressor(with: *mut c_void) -> i32;
    }
    // LZMS, and as one block however long it is.
    const LZMS: u32 = 5;
    const BLOCK: u32 = 1;
    let (mut with, mut long) = (std::ptr::null_mut(), 0);
    let mut out = vec![0; all.len() + (1 << 16)];
    let block = all.len().max(1 << 20) as u32;
    // SAFETY: buffers of the lengths told, and one packer that is closed again.
    unsafe {
        assert!(CreateCompressor(LZMS, null(), &mut with) != 0, "LZMS");
        SetCompressorInformation(with, BLOCK, (&raw const block).cast(), 4);
        let done = Compress(with, all.as_ptr(), all.len(), out.as_mut_ptr(), out.len(), &mut long);
        CloseCompressor(with);
        assert!(done != 0, "pack: {}", std::io::Error::last_os_error());
    }
    out.truncate(long);
    out
}

fn main() {
    println!("cargo:rerun-if-env-changed=MENISCUS_PAYLOAD");
    for f in ["build.rs", "setup.manifest", "../meniscus/icon.rs", "../render/src/languages.rs", "../../lang"] {
        println!("cargo:rerun-if-changed={f}");
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    fs::write(out.join("says.rs"), says()).expect("write what it says");
    let (mut all, mut list, mut whole) = (String::new(), String::new(), Vec::new());
    if let Some(from) = env::var_os("MENISCUS_PAYLOAD").map(PathBuf::from) {
        let mut add = |name: &str, at: &Path| {
            println!("cargo:rerun-if-changed={}", at.display());
            assert!(at.is_file(), "{} is not there", at.display());
            let bytes = fs::read(at).expect("read what is installed");
            let mut sum = flate2::Crc::new();
            sum.update(&bytes);
            all += &format!("    ({name:?}, {}, {}),\n", bytes.len(), sum.sum());
            list += &format!("{name}\t{}\t{}\n", whole.len(), bytes.len());
            whole.extend(bytes);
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
    // For the test that a broken one is told.
    fs::write(out.join("sample.lzms"), packed(&b"what is installed ".repeat(1000))).expect("write the sample");
    let at = out.join("payload.lzms");
    fs::write(&at, if whole.is_empty() { Vec::new() } else { packed(&whole) }).expect("write what is packed");
    // For dev/verify-build.ps1: where each file is in it.
    fs::write(out.join("payload.tsv"), list).expect("write the list");
    let told = format!(
        "/// Each file by its place in the folder of Meniscus, how large it is, and its sum.\npub const PAYLOAD: &[(&str, usize, u32)] = &[\n{all}];\n/// All of them, one behind the other, packed.\npub const PACKED: &[u8] = include_bytes!({at:?});\n"
    );
    fs::write(out.join("payload.rs"), told).expect("write payload.rs");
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
