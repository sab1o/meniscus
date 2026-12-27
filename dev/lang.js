// Whether every translation in lang/ is whole and keeps what the English needs kept. `node dev/lang.js`
// lang/texts.json has the English texts; lang/<code>.json maps each to the translation.
const fs = require("fs"), path = require("path");
const dir = path.join(__dirname, "..", "lang");
const WANTED = "es zh-Hans hi ar pt-BR fr de ja ru ko it tr pl id vi nl uk zh-Hant th fa sv cs ro hu el he da fi nb sk bg hr sr sl lt lv et ca pt-PT bn ur ta te mr ms fil sw af is ga".split(" ");
const read = (file) => JSON.parse(fs.readFileSync(path.join(dir, file), "utf8").replace(/^\uFEFF/, ""));
const key = (t) => (t.context ? `${t.text}\u0004${t.context}` : t.text);
const texts = read("texts.json"), english = new Map(texts.map((t) => [key(t), t.text]));
const holes = (s) => (s.match(/\{\d+\}/g) || []).sort().join();
const lead = (s) => s.match(/^\s*/)[0], tail = (s) => s.match(/\s*$/)[0];
// The ending, or the form of it another script has.
const ends = [[/…\s*$/, /(…|\.\.\.)\s*$/, "…"], [/:\s*$/, /[:：]\s*$/, ":"]];
let bad = 0;
if (english.size !== texts.length) { console.error(`texts.json: ${texts.length - english.size} entries twice`); bad++; }
const codes = fs.readdirSync(dir).filter((f) => f.endsWith(".json") && f !== "texts.json").map((f) => f.slice(0, -5));
for (const code of codes.sort((a, b) => WANTED.indexOf(a) - WANTED.indexOf(b))) {
  const wrong = [];
  let all;
  try { all = read(`${code}.json`); } catch (e) { console.log(`${code}: not JSON: ${e.message}`); bad++; continue; }
  if (!WANTED.includes(code)) wrong.push("not one of the 50 languages");
  if (!all["@name"]) wrong.push('no "@name"');
  for (const [k, en] of english) {
    const v = all[k], say = JSON.stringify(k);
    if (v === undefined) { wrong.push(`missing ${say}`); continue; }
    if (typeof v !== "string" || !v.trim()) { wrong.push(`empty ${say}`); continue; }
    if (holes(v) !== holes(en)) wrong.push(`placeholders differ ${say} -> ${JSON.stringify(v)}`);
    if (lead(v) !== lead(en) || tail(v) !== tail(en)) wrong.push(`spaces at the ends differ ${say}`);
    for (const [has, may, name] of ends) if (has.test(en) && !may.test(v)) wrong.push(`"${name}" at the end is gone ${say}`);
    // "{0} min {1} s" is the same in many languages.
    if (v === en && (en.replace(/\{\d+\}/g, "").match(/[a-z]{4,}/gi) || []).length > 1 && en.trim().split(/\s+/).length > 3) wrong.push(`left in English ${say}`);
  }
  for (const k of Object.keys(all)) if (k !== "@name" && !english.has(k)) wrong.push(`extra ${JSON.stringify(k)}`);
  const n = Object.keys(all).filter((k) => english.has(k)).length;
  console.log(`${code}: ${n} of ${english.size}, ${wrong.length} problems`);
  for (const w of wrong) console.log(`  ${w}`);
  bad += wrong.length;
}
const missing = WANTED.filter((c) => !codes.includes(c));
console.log(`${WANTED.length - missing.length} of ${WANTED.length} languages here.${missing.length ? ` Missing: ${missing.join(" ")}` : ""}`);
process.exitCode = bad ? 1 : 0;
