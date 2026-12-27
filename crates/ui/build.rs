//! Packs lang/*.json into one file: first the English keys, then for each language the translations in the same
//! order, each language squeezed by itself, so that only the one in use is unpacked.

use std::{env, fs, io::Write, path::PathBuf};

include!("../render/src/languages.rs");

fn squeezed(texts: &[&str]) -> Vec<u8> {
    let mut to = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
    to.write_all(texts.join("\0").as_bytes()).expect("pack a language");
    to.finish().expect("pack a language")
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../render/src/languages.rs");
    println!("cargo:rerun-if-changed=../../lang");
    let read = |name: &str| -> serde_json::Value {
        let text = fs::read_to_string(format!("../../lang/{name}.json")).unwrap_or_else(|e| panic!("lang/{name}.json: {e}"));
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("lang/{name}.json: {e}"))
    };
    let texts = read("texts");
    let keys: Vec<String> = texts.as_array().expect("a list of texts").iter().map(|t| {
        let text = t["text"].as_str().expect("a text");
        t["context"].as_str().map_or(text.into(), |c| format!("{text}\u{4}{c}"))
    }).collect();
    let mut parts = vec![squeezed(&keys.iter().map(String::as_str).collect::<Vec<_>>())];
    for (code, _) in &LANGUAGES[1..] {
        let all = read(code);
        parts.push(squeezed(&keys.iter().map(|k| all[k].as_str().unwrap_or_else(|| panic!("lang/{code}.json lacks {k}"))).collect::<Vec<_>>()));
    }
    let mut out = Vec::new();
    for p in &parts {
        out.extend((p.len() as u32).to_le_bytes());
    }
    parts.iter().for_each(|p| out.extend(p));
    fs::write(PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR")).join("languages.bin"), out).expect("write the languages");
}
