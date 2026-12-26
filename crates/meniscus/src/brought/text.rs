//! What kind of file copied words are.

pub struct Made {
    pub name: String,
    pub ending: &'static str,
    pub all: Vec<u8>,
}

/// The editors' names of languages, and the endings of their files.
const KINDS: [(&str, &str); 38] = [
    ("python", "py"), ("javascript", "js"), ("typescript", "ts"), ("typescriptreact", "tsx"), ("javascriptreact", "jsx"), ("rust", "rs"),
    ("json", "json"), ("jsonc", "json"), ("html", "html"), ("css", "css"), ("scss", "scss"), ("less", "less"), ("markdown", "md"), ("cpp", "cpp"), ("c", "c"),
    ("csharp", "cs"), ("java", "java"), ("go", "go"), ("php", "php"), ("ruby", "rb"), ("shellscript", "sh"), ("powershell", "ps1"), ("bat", "bat"),
    ("sql", "sql"), ("yaml", "yaml"), ("toml", "toml"), ("xml", "xml"), ("lua", "lua"), ("kotlin", "kt"), ("swift", "swift"), ("dart", "dart"),
    ("vue", "vue"), ("svelte", "svelte"), ("ini", "ini"), ("r", "r"), ("perl", "pl"), ("hlsl", "hlsl"), ("glsl", "glsl"),
];

/// Visual Studio Code and its like say which language it was.
pub fn told(block: &[u8]) -> Option<String> {
    let units: Vec<u16> = block.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let all = String::from_utf16_lossy(&units);
    let mode = all.split_once("\"mode\":\"")?.1.split('"').next()?;
    Some(mode.to_string())
}

/// An address that is all there is.
pub fn link(words: &str) -> Option<&str> {
    let w = words.trim();
    let rest = w.strip_prefix("https://").or_else(|| w.strip_prefix("http://"))?;
    (rest.contains('.') && !w.contains(char::is_whitespace) && !w.contains(char::is_control)).then_some(w)
}

/// What a page called the picture that was copied from it.
pub fn pictured(html: &str) -> Option<String> {
    let tag = html.split_once("<img")?.1;
    let src = tag.split_once("src=\"")?.1.split('"').next()?;
    let path = src.strip_prefix("https://").or_else(|| src.strip_prefix("http://"))?.split(['?', '#']).next()?;
    let (stem, ending) = path.split_once('/')?.1.rsplit('/').next()?.rsplit_once('.')?;
    let known = ["png", "jpg", "jpeg", "gif", "webp", "svg", "bmp", "avif"].contains(&ending.to_ascii_lowercase().as_str());
    let name: String = stem.replace("%20", " ").replace('_', " ");
    let fine = known && (3..=60).contains(&name.len()) && name.chars().all(|c| c.is_alphanumeric() || " -.()".contains(c)) && name.contains(char::is_alphabetic);
    fine.then(|| name.trim().trim_end_matches('.').to_string()).filter(|n| !n.is_empty())
}

pub fn file(words: &str, editor: Option<&str>) -> Made {
    if let Some(to) = link(words) {
        let host = to.split("//").nth(1).unwrap_or_default().split(['/', '?', '#', ':']).next().unwrap_or_default();
        let name: String = host.trim_start_matches("www.").chars().filter(|c| c.is_alphanumeric() || ".-".contains(*c)).collect();
        return Made { name: if name.is_empty() { "Link".into() } else { name }, ending: "url", all: format!("[InternetShortcut]\r\nURL={to}\r\n").into_bytes() };
    }
    let by_editor = editor.and_then(|e| KINDS.iter().find(|k| k.0 == e)).map(|k| k.1);
    let ending = by_editor.unwrap_or_else(|| kind(words));
    let all = match ending {
        // With its mark, or spreadsheets take it for another alphabet.
        "csv" => format!("\u{feff}{}", table(words)).into_bytes(),
        // A shell stumbles over Windows' ends of lines.
        "sh" => words.replace("\r\n", "\n").into_bytes(),
        _ => words.as_bytes().to_vec(),
    };
    let name = match ending {
        "txt" => "Text",
        "csv" => "Table",
        "md" => "Notes",
        "html" => "Page",
        "svg" => "Picture",
        "json" | "yaml" | "xml" => "Data",
        "ini" | "toml" => "Settings",
        _ => "Code",
    };
    Made { name: name.into(), ending, all }
}

/// The cells of a spreadsheet, between tabs, as a file has them.
fn table(words: &str) -> String {
    if !words.contains('\t') {
        return words.into();
    }
    let cell = |c: &str| if c.contains([',', '"', '\n']) && !(c.len() > 1 && c.starts_with('"') && c.ends_with('"')) { format!("\"{}\"", c.replace('"', "\"\"")) } else { c.to_string() };
    words.trim_end_matches(['\r', '\n']).lines().map(|l| l.split('\t').map(cell).collect::<Vec<_>>().join(",") + "\r\n").collect()
}

fn word(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || "_.".contains(c))
}

/// By how its lines look. What is not plain to see stays text.
fn kind(words: &str) -> &'static str {
    let t = words.trim();
    let low = t.get(..t.floor_char_boundary(400)).unwrap_or(t).to_ascii_lowercase();
    if let Some(first) = low.strip_prefix("#!") {
        let first = first.lines().next().unwrap_or_default();
        return if first.contains("python") { "py" } else if first.contains("node") { "js" } else if first.contains("perl") { "pl" } else { "sh" };
    }
    if t.starts_with(['{', '[']) && serde_json::from_str::<serde_json::Value>(t).is_ok_and(|v| v.as_object().is_some_and(|o| !o.is_empty()) || v.as_array().is_some_and(|a| a.len() > 1 || a.first().is_some_and(|a| a.is_object()))) {
        return "json";
    }
    if low.starts_with("<?php") {
        return "php";
    }
    if low.starts_with("<svg") || low.starts_with("<?xml") && low.contains("<svg") {
        return "svg";
    }
    if low.starts_with("<?xml") {
        return "xml";
    }
    if low.starts_with("<!doctype html") || low.starts_with("<html") || t.starts_with('<') && t.ends_with('>') && ["</div>", "</p>", "</body>", "</a>", "</span>", "</ul>", "</table>"].iter().any(|e| t.contains(e)) {
        return "html";
    }
    let lines: Vec<&str> = t.lines().map(str::trim).filter(|l| !l.is_empty()).take(400).collect();
    if let Some(code) = code(&lines) {
        return code;
    }
    // The same number of cells in every line.
    let even = |by: char, least: usize, rows: usize| {
        let n = lines.first().map_or(0, |l| l.matches(by).count());
        n >= least && lines.len() >= rows && lines.iter().all(|l| l.matches(by).count() == n)
    };
    let tabs = t.lines().filter(|l| !l.trim().is_empty()).collect::<Vec<_>>();
    let cells = |l: &&str| l.trim_end_matches('\r').matches('\t').count();
    if tabs.len() > 1 && cells(&tabs[0]) > 0 && tabs.iter().skip(1).all(|l| cells(l) == cells(&tabs[0])) || even(',', 2, 3) {
        return "csv";
    }
    let key = |l: &str, by: char| l.split_once(by).is_some_and(|(k, v)| !k.is_empty() && k.trim_end().chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_-.".contains(c)) && (v.is_empty() || by == '=' || v.starts_with(' ')));
    if lines.first().is_some_and(|l| l.starts_with('[') && l.ends_with(']')) && lines.iter().filter(|l| l.contains('=')).count() * 2 >= lines.len() {
        return if lines.iter().any(|l| l.contains("= \"") || l.contains("= [")) { "toml" } else { "ini" };
    }
    if lines.len() > 2 && lines.iter().filter(|l| key(l, ':')).count() > 1 && lines.iter().all(|l| key(l, ':') || l.starts_with("- ") || l.starts_with('#') || *l == "---") {
        return "yaml";
    }
    let marks = [
        lines.iter().any(|l| l.trim_start_matches('#').starts_with(' ') && l.starts_with('#')),
        lines.iter().filter(|l| l.starts_with("- ") || l.starts_with("* ")).count() > 1,
        lines.iter().any(|l| l.starts_with("```")),
        t.matches("**").count() > 1,
        t.contains("]("),
        lines.iter().any(|l| l.starts_with("|") && l.ends_with('|')),
    ];
    if marks.iter().filter(|m| **m).count() > 1 { "md" } else { "txt" }
}

/// Every line speaks for the languages it could be of; three points decide.
fn code(lines: &[&str]) -> Option<&'static str> {
    const ALL: [&str; 14] = ["py", "js", "ts", "rs", "c", "cpp", "cs", "java", "go", "sql", "css", "ps1", "bat", "sh"];
    let mut points = [0usize; ALL.len()];
    let (mut chosen, mut said) = (false, 0);
    for l in lines {
        let mut give = |to: &str, n: usize| points[ALL.iter().position(|a| *a == to).unwrap_or(0)] += n;
        let starts = |s: &str| l.starts_with(s);
        let open = l.ends_with('{');
        // Python
        if let Some(r) = l.strip_prefix("import ").filter(|_| !l.ends_with(';')) {
            let names = r.split(',').all(|p| { let p: Vec<_> = p.split_whitespace().collect(); matches!(p[..], [a] if word(a)) || matches!(p[..], [a, "as", b] if word(a) && word(b)) });
            // "import os", but not a sentence of two words.
            if names { give("py", if r.contains(" as ") || !r.contains(' ') { 2 } else { 1 }) }
        }
        if starts("from ") && l.contains(" import ") && !l.ends_with(';') { give("py", 3) }
        if (starts("def ") || starts("async def ")) && l.contains('(') && l.ends_with(':') { give("py", 3) }
        if starts("class ") && l.ends_with(':') && !l.contains(' ') | (l.split(' ').count() < 4) { give("py", 2) }
        if starts("if __name__") || starts("elif ") && l.ends_with(':') { give("py", 3) }
        if starts("print(") && l.ends_with(')') { give("py", 2) }
        if (starts("for ") && l.contains(" in ") || starts("while ") || starts("with ")) && l.ends_with(':') && l.len() < 90 { give("py", 1) }
        if starts("self.") || starts("except ") || l == &"try:" { give("py", 2) }
        // JavaScript and TypeScript
        if (starts("const ") || starts("let ") || starts("var ")) && l.contains('=') && !starts("let mut ") && !l.contains("::") { give("js", 1); if starts("const ") || starts("var ") { give("js", 1) } }
        if (starts("function ") || starts("async function ") || starts("export ")) && (l.contains('(') || open) { give("js", 2) }
        if l.contains("=> {") || l.contains("console.log(") || l.contains("document.") && l.contains('(') || l.contains("require(") || l.ends_with("});") { give("js", 2) }
        if starts("import ") && (l.contains(" from '") || l.contains(" from \"")) { give("js", 3) }
        if starts("interface ") && open || starts("export interface ") || starts("export type ") || l.contains(": string") || l.contains(": number") || l.contains(": boolean") { give("ts", 2) }
        // Rust
        if (starts("fn ") || starts("pub fn ") || starts("async fn ")) && l.contains('(') { give("rs", 3) }
        if starts("use ") && l.contains("::") && l.ends_with(';') || starts("let mut ") || starts("impl") && open || starts("#[") || l.contains("println!(") { give("rs", 3) }
        // C and its kin
        if starts("#include ") { give("c", 4); if l.contains("stream>") || l.contains("<string>") || l.contains("<vector>") { give("cpp", 5) } }
        if l.contains("std::") && !starts("use ") { give("cpp", 5) }
        if starts("#define ") || starts("int main(") || l.contains("printf(") && l.ends_with(';') { give("c", 2) }
        if starts("using System") || starts("using ") && l.ends_with(';') && word(l[6..].trim_end_matches(';')) || l.contains("Console.Write") || starts("namespace ") { give("cs", 3) }
        if starts("import java") || l.contains("System.out.print") || l.contains("public static void main(") { give("java", 4) }
        if starts("public class ") || starts("private ") && l.ends_with(';') { give("java", 1); give("cs", 1) }
        if starts("package ") && l.split(' ').count() == 2 { if l.ends_with(';') { give("java", 3) } else { give("go", 2) } }
        if starts("func ") && open || l.contains("fmt.Print") || l.contains(" := ") { give("go", 2) }
        // Questions to a database
        let up = l.to_ascii_uppercase();
        if ["CREATE TABLE ", "INSERT INTO ", "ALTER TABLE ", "DROP TABLE "].iter().any(|s| up.starts_with(s)) || up.starts_with("SELECT ") && (starts("SELECT ") || up.contains(" FROM ") && l.ends_with(';') || up.starts_with("SELECT * FROM ")) { give("sql", 3) }
        // Looks of a page
        if open && (starts(".") || starts("#") || starts("@media") || starts("@keyframes") || starts(":root") || ["body", "html", "a", "p", "h1", "h2", "div", "button", "*", "ul", "li", "img", "input"].contains(&l.trim_end_matches('{').trim())) { chosen = true }
        if l.ends_with(';') && l.split_once(": ").is_some_and(|(k, _)| !k.is_empty() && k.chars().all(|c| c.is_ascii_lowercase() || c == '-')) || starts("--") && l.contains(':') && l.ends_with(';') { said += 1 }
        // Shells
        if ["Get-", "Set-", "New-", "Write-Host", "Remove-", "Start-", "Add-Type", "param("].iter().any(|s| starts(s)) && !l.ends_with('.') || starts("$") && l.contains(" = ") || l.contains(" -eq ") { give("ps1", 2) }
        if low_starts(l, "@echo off") { give("bat", 4) }
        if low_starts(l, "set /p ") || low_starts(l, "goto ") || low_starts(l, "rem ") && l.len() < 60 { give("bat", 1) }
        if starts("sudo ") || starts("export ") && l.contains('=') && !l.contains(' ') | !l.contains('{') && l[7..].split('=').next().is_some_and(word) || starts("echo \"$") || *l == "fi" || *l == "done" || l.contains("$(") && !starts("$(") { give("sh", 2) }
    }
    if chosen && said > 0 {
        points[10] += 3 + said;
    }
    let at = |k: &str| points[ALL.iter().position(|a| *a == k).unwrap_or(0)];
    // TypeScript is JavaScript with more in it.
    let (js, ts) = (at("js"), at("ts"));
    let (i, n) = points.iter().copied().enumerate().max_by_key(|p| (p.1, std::cmp::Reverse(p.0)))?;
    let (best, n) = if ts > 0 && (ALL[i] == "js" || ALL[i] == "ts") { ("ts", js + ts) } else { (ALL[i], n) };
    // A line or two of it can be plain enough; in a long text it takes more than that.
    (n >= 3 && n * 12 >= lines.len()).then_some(best)
}

fn low_starts(l: &str, s: &str) -> bool {
    l.get(..s.len()).is_some_and(|h| h.eq_ignore_ascii_case(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_become_what_they_are() {
        let all = [
            ("py", "import os\nimport numpy as np\n\nfor f in os.listdir('.'):\n    print(f)"),
            ("py", "def add(a, b):\r\n    return a + b\r\n"),
            ("py", "#!/usr/bin/env python3\nx = 1"),
            ("js", "const a = 1;\nconsole.log(a);"),
            ("js", "import React from 'react';\nexport default function App() {\n  return null;\n}"),
            ("ts", "interface User {\n  name: string;\n  age: number;\n}\nconst u: User = { name: 'a', age: 1 };"),
            ("rs", "use std::io;\nfn main() {\n    println!(\"hi\");\n}"),
            ("c", "#include <stdio.h>\nint main(void) {\n  printf(\"hi\");\n}"),
            ("cpp", "#include <iostream>\nint main() {\n  std::cout << 1;\n}"),
            ("cs", "using System;\nclass A { static void Main() { Console.WriteLine(1); } }"),
            ("java", "public class A {\n  public static void main(String[] a) {\n    System.out.println(1);\n  }\n}"),
            ("go", "package main\n\nimport \"fmt\"\n\nfunc main() {\n\tfmt.Println(1)\n}"),
            ("sql", "SELECT name, age FROM people WHERE age > 3"),
            ("css", ".card {\n  color: red;\n  margin: 0 auto;\n}"),
            ("ps1", "$a = Get-ChildItem\nWrite-Host $a"),
            ("bat", "@echo off\necho hi"),
            ("json", "{\"a\": [1, 2]}"),
            ("html", "<div class=\"a\"><p>hi</p></div>"),
            ("svg", "<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>"),
            ("xml", "<?xml version=\"1.0\"?><a/>"),
            ("yaml", "name: test\non: push\njobs:\n  - build"),
            ("toml", "[package]\nname = \"a\"\nversion = \"1\""),
            ("ini", "[main]\na=1\nb=2"),
            ("md", "# Trip\n\n- **bread**\n- milk"),
            ("csv", "Name\tAge\r\nAnn\t3\r\nBob\t4\r\n"),
            ("csv", "a,b,c\n1,2,3\n4,5,6"),
            // Words of people stay words.
            ("txt", "Hey, can you import the pictures from my phone? Thanks!"),
            ("txt", "From now on we import goods from abroad."),
            ("txt", "Let us meet at eight; I will bring the class photo.\nSee you: at the door."),
            ("txt", "Name: Bob\nCity: Rome\nAge: 3"),
            ("txt", "[note to self]"),
            ("txt", "Dear all,\n\nselect the menu from the list, then go to the function room.\n\nBest,\nAnn"),
            ("txt", "- milk\n- bread\n- eggs"),
            ("txt", "One, two, three"),
        ];
        for (want, words) in all {
            assert_eq!(kind(words), want, "{words}");
        }
    }

    #[test]
    fn links_tables_and_names() {
        let f = file(" https://www.example.com/a?b=1 \n", None);
        assert_eq!((f.name.as_str(), f.ending, String::from_utf8(f.all).unwrap().as_str()), ("example.com", "url", "[InternetShortcut]\r\nURL=https://www.example.com/a?b=1\r\n"));
        assert!(link("https://a.b see this").is_none() && link("see https://a.b").is_none());
        let f = file("a\tb, c\r\n1\t2\r\n", None);
        assert_eq!((f.name.as_str(), String::from_utf8(f.all).unwrap().as_str()), ("Table", "\u{feff}a,\"b, c\"\r\n1,2\r\n"));
        assert_eq!(file("x", Some("rust")).ending, "rs");
        assert_eq!(file("x", Some("plaintext")).ending, "txt");
        let mode: Vec<u8> = "..{\"version\":1,\"mode\":\"python\"}".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(told(&mode).as_deref(), Some("python"));
        assert_eq!(pictured("<img src=\"https://a.b/c/Red_fox%20two.jpg?w=3\" alt=\"\">").as_deref(), Some("Red fox two"));
        assert_eq!(pictured("<img src=\"data:image/png;base64,AAAA\">"), None);
        assert_eq!(pictured("<img src=\"https://a.b/..%2f..%2fx.png\">"), None);
    }

    #[test]
    fn plain_text_becomes_text_txt() {
        let f = file("Just a quick note.", None);
        assert_eq!(f.name, "Text");
        assert_eq!(f.ending, "txt");
        assert_eq!(f.all, b"Just a quick note.");
    }
}
