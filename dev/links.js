// Whether every link and picture in the pages here leads somewhere: files, and headings in them. `node dev/links.js`
// Addresses on the web are only listed, with --web. They are not asked.
const fs = require("fs"), path = require("path"), { execFileSync } = require("child_process");
const root = path.join(__dirname, "..");
const pages = execFileSync("git", ["-C", root, "ls-files", "-co", "--exclude-standard", "*.md"], { encoding: "utf8" }).split(/\r?\n/).filter(Boolean);
const bare = (text) => text.replace(/^```[\s\S]*?^```/gm, "").replace(/^ {4}.*$/gm, "").replace(/`[^`\n]*`/g, (c) => "x".repeat(c.length));
// As GitHub makes them of headings.
function anchors(text) {
  const seen = {}, out = new Set();
  for (const [, head] of text.replace(/^```[\s\S]*?^```/gm, "").matchAll(/^#{1,6} +(.+?) *#*$/gm)) {
    const a = head.replace(/\[([^\]]*)\]\([^)]*\)/g, "$1").replace(/<[^>]*>/g, "").toLowerCase().replace(/[^\p{L}\p{N}\p{M} _-]/gu, "").replace(/ /g, "-");
    out.add(seen[a] ? `${a}-${seen[a]}` : a); seen[a] = (seen[a] || 0) + 1;
  }
  return out;
}
let bad = 0; const web = new Set();
for (const page of pages) {
  const text = bare(fs.readFileSync(path.join(root, page), "utf8"));
  const links = [...text.matchAll(/\]\(\s*<?([^)\s>]+)>?[^)]*\)/g), ...text.matchAll(/(?:href|src|srcset)="([^"]+)"/g)].map((m) => m[1]);
  for (const link of links) {
    if (/^[a-z]+:/i.test(link)) { web.add(link); continue; }
    const [file, anchor] = decodeURIComponent(link).split("#"), at = file ? path.normalize(path.join(path.dirname(page), file)) : page, full = path.join(root, at);
    const why = !fs.existsSync(full) ? "is not there" : anchor && /\.md$/.test(at) && !anchors(fs.readFileSync(full, "utf8")).has(anchor) ? "has no such heading" : null;
    if (why) { console.error(`${page}: ${link} ${why}`); bad++; }
  }
}
if (process.argv.includes("--web")) console.log([...web].sort().join("\n"));
console.log(`${pages.length} pages looked at, ${bad} links lead nowhere.`);
process.exitCode = bad ? 1 : 0;
