// The charts and the figures of the README, from a measurement that is kept in benchmarks/results:
//   node dev/charts.js             writes media/windows.svg, media/winrust.svg and the parts of README.md and BENCHMARKS.md between their marks
//   node dev/charts.js --check     writes nothing, and tells whether they are what the measurement says
// Which measurement is shown stands in benchmarks/shown.json: `result`, and `folders` and `search` where those were measured apart from it. With
// `newer` it is of code that is not in the setup yet, and the pages say so. No figure of ours is typed in here. Those of others stand in
// benchmarks/others.json, with where each of them was published.
const fs = require("fs"), path = require("path");
const root = path.join(__dirname, ".."), { sum, read } = require("../benchmarks/summary.js");
const json = (at) => JSON.parse(fs.readFileSync(path.join(root, at), "utf8"));
const { result, folders, search: names_from, newer } = json("benchmarks/shown.json"), others = json("benchmarks/others.json");
const { lines, environment: pc } = read(path.join(root, "benchmarks/results", result)), s = sum(lines);
if (names_from) s.search = sum(read(path.join(root, "benchmarks/results", names_from)).lines).search;
if (folders) s.folders = sum(read(path.join(root, "benchmarks/results", folders)).lines).folders;

// ---- the figures

const way = (bench, workload, name) => { const w = (s[bench] || []).find((x) => x.workload === workload && x.place !== "other-drive"), found = w && w.ways.find((x) => x.way === name); return found && found.ms ? found : null; };
const secs = (ms) => `${(ms / 1000).toFixed(ms >= 9995 ? 1 : 2)} s`;
const times = (a, b) => { const n = a.ms.median / b.ms.median; return n >= 9.95 ? `${n.toFixed(0)}×` : `${n.toFixed(1)}×`; };
const mb = (bytes) => `${Math.round(bytes / 1e6)} MB`;
const comma = (n) => String(n).replace(/\B(?=(\d{3})+(?!\d))/g, ",");
const dev = !/shipping/.test(pc.meniscus.test_build);
const copy = { ours: way("copy", "small-5000", "meniscus"), shell: way("copy", "small-5000", "windows-shell"), robo: way("copy", "small-5000", "robocopy-mt16") };
const many = { ours: way("copy", "small-10000", "meniscus"), shell: way("copy", "small-10000", "windows-shell"), robo: way("copy", "small-10000", "robocopy-mt16") };
const one = { ours: way("copy", "one-large", "meniscus"), shell: way("copy", "one-large", "windows-shell"), robo: way("copy", "one-large", "robocopy-mt16") };
const zip = { ours: way("pack", "small-5000", "meniscus"), tar: way("pack", "small-5000", "tar"), ps: way("pack", "small-5000", "compress-archive") };
const out = { ours: way("unpack", "small-5000", "meniscus"), tar: way("unpack", "small-5000", "tar"), ps: way("unpack", "small-5000", "expand-archive"), shell: way("unpack", "small-5000", "windows-zip-folder") };
const search = (s.search || []).find((d) => d.drive === "real");
const larger = (a, b) => `${Math.round((a.out_bytes / b.out_bytes - 1) * 100)} %`;

for (const [name, x] of Object.entries({ "copying next to Windows": copy.shell && copy.ours, "one large file next to Windows": one.shell && one.ours, packing: zip.ours && zip.tar && zip.ps, unpacking: out.ours, "the search of the real drives": search && search.ms, folders: s.folders }))
  if (!x) throw new Error(`benchmarks/results/${result} has no good runs of ${name}, and the README shows them. Measure that part again, or show another measurement.`);

// ---- the charts

const [ground, card, line, ink, soft, blue, grey, dim] = ["#0e1217", "#151b22", "#262e38", "#f2f5f8", "#9aa5b1", "#3987e5", "#6b7682", "#4a545f"];
const W = 1200, PAD = 44, GAP = 20, CW = (W - 2 * PAD - GAP) / 2, FONT = `'Segoe UI Variable Display','Segoe UI',-apple-system,BlinkMacSystemFont,Inter,Roboto,'Helvetica Neue',Arial,sans-serif`;
const safe = (t) => String(t).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/"/g, "&quot;");
const text = (x, y, size, fill, words, more = "") => `<text x="${x}" y="${y}" font-size="${size}" fill="${fill}" ${more}>${safe(words)}</text>`;

// `cards`: what it is, a line under it, and bars of [who, value, what is said, colour]. A bar without a value is a heading.
function chart(title, under, foot, cards, label) {
  const high = (c) => 96 + c.bars.reduce((h, b) => h + (b.length === 1 ? 34 : 44), 0), rows = [];
  for (let i = 0; i < cards.length; i += 2) rows.push(Math.max(...cards.slice(i, i + 2).map(high)));
  const top = 134, H = top + rows.reduce((a, h) => a + h + GAP, 0) + foot.length * 23 + 12;
  let o = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${W} ${H}" width="${W}" height="${H}" role="img" aria-label="${safe(label)}" font-family="${FONT}">\n<title>${safe(label)}</title><rect width="${W}" height="${H}" rx="22" fill="${ground}"/>`;
  o += text(PAD, 70, 34, ink, title, 'font-weight="700"') + text(PAD, 104, 18, soft, under);
  cards.forEach((c, i) => {
    const row = i >> 1, x = PAD + (i % 2) * (CW + GAP), y = top + rows.slice(0, row).reduce((a, h) => a + h + GAP, 0), from = x + 188, room = CW - 188 - (c.said || 104), most = Math.max(...c.bars.map((b) => b[1] || 0));
    o += `<rect x="${x + 0.5}" y="${y + 0.5}" width="${CW - 1}" height="${rows[row] - 1}" rx="16" fill="${card}" stroke="${line}"/>` + text(x + 24, y + 40, 20, ink, c.what, 'font-weight="600"') + text(x + 24, y + 64, 15.5, soft, c.under);
    let at = y + 78;
    for (const [who, n, said, colour = grey] of c.bars) {
      if (n === undefined) { o += text(x + 24, at + 24, 15.5, soft, who, 'font-weight="600"'); at += 34; continue; }
      const ours = colour === blue, long = Math.max(4, (room * n) / most), r = Math.min(4, long / 2);
      o += text(from - 14, at + 22, 16.5, ours ? ink : soft, who, `text-anchor="end"${ours ? ' font-weight="600"' : ""}`);
      // Round where the value ends, straight where it begins.
      o += `<path d="M${from} ${at + 5}h${(long - r).toFixed(1)}a${r} ${r} 0 0 1 ${r} ${r}v${22 - 2 * r}a${r} ${r} 0 0 1 -${r} ${r}h-${(long - r).toFixed(1)}z" fill="${colour}"/>` + text(from + long + 12, at + 22, 16.5, ours ? ink : soft, said, ours ? 'font-weight="600"' : "");
      at += 44;
    }
  });
  foot.forEach((f, i) => { o += text(PAD, H - 22 - (foot.length - 1 - i) * 23, 16, soft, f); });
  return o + "</svg>\n";
}

const bar = (who, x, more = "") => x && [who, x.ms.median, secs(x.ms.median) + more, who === "Meniscus" ? blue : grey], of = (...b) => b.filter(Boolean);
const build = dev ? "a developer build of Meniscus" : newer ? "the newest code of Meniscus" : "Meniscus built as it is released";
const here = `${pc.processor.name.replace(/^AMD |^Intel\(R\) Core\(TM\) /, "")}, one ${pc.drive.interface === "NVMe" ? "NVMe SSD" : pc.drive.interface + " drive"}, Windows 11, Defender ${pc.defender.real_time_protection ? "on" : "off"}`;
const sized = (x) => `, ${mb(x.out_bytes)}${x.ms.runs === 1 ? ", 1 run" : ""}`;
const windows = [
  { what: "Copy 5,000 files of 32 KB", under: "Side by side, same drive", bars: of(bar("Windows' engine", copy.shell), bar("robocopy /MT:16", copy.robo), bar("Meniscus", copy.ours)) },
  { what: "Copy 10,000 files of 4 KB", under: "Side by side, same drive", bars: of(bar("Windows' engine", many.shell), bar("robocopy /MT:16", many.robo), bar("Meniscus", many.ours)) },
  { what: "Pack 5,000 files into a ZIP", under: `Time, and size of the ZIP: ours is ${larger(zip.ours, zip.ps)} larger`, said: 200, bars: of(bar("Compress-Archive", zip.ps, sized(zip.ps)), bar("tar", zip.tar, sized(zip.tar)), bar("Meniscus", zip.ours, sized(zip.ours))) },
  { what: "Unpack 5,000 files", under: "Out of the same ZIP", bars: of(bar("Windows' ZIP folder", out.shell), bar("Expand-Archive", out.ps), bar("tar", out.tar), bar("Meniscus", out.ours)) },
];
const say = (cards) => cards.map((c) => `${c.what}: ${c.bars.filter((b) => b.length > 1).map((b) => `${b[0]} ${b[2]}`).join("; ")}.`).join(" ");
const windowsLabel = `Next to Windows. ${say(windows)}`;

const w = others.winrust, theirs = (n) => [["Windows", n.windows_ms, secs(n.windows_ms), dim], ["WinRust", n.ms, secs(n.ms), grey]], mine = (x) => [["Windows", x.shell.ms.median, secs(x.shell.ms.median), dim], ["Meniscus", x.ours.ms.median, secs(x.ours.ms.median), blue]];
const winrust = [
  { what: "Copy 5,000 small files, 160 MB", under: "Seconds, each on its own PC", bars: [["Their PC, as they published it"], ...theirs(w.copy_5000), ["Our PC"], ...mine(copy)] },
  { what: "Copy one file of 1 GB", under: "Seconds, each on its own PC", bars: [["Their PC, as they published it"], ...theirs(w.copy_1gb), ["Our PC"], ...mine(one)] },
];
const winrustLabel = `Next to WinRust, on two different PCs. ${winrust.map((c) => `${c.what}: on their PC ${c.bars[1][0]} ${c.bars[1][2]}, WinRust ${c.bars[2][2]}; on ours Windows ${c.bars[4][2]}, Meniscus ${c.bars[5][2]}.`).join(" ")}`;

// ---- the words between the marks

const link = "BENCHMARKS.md", names = search && `${(search.index.names / 1e6).toFixed(1)} million`;
const cell = (big, small, at) => `    <td align="center" width="25%"><h2>${big}</h2>${small}<br><a href="${link}#${at}">how</a></td>`;
const parts = {
  stats: ["<table align=\"center\">", "  <tr>",
    cell(times(copy.shell, copy.ours), "as fast as Windows at copying 5,000 small files", "copying"),
    cell(`${Number(search.ms.median.toPrecision(2))} ms`, `median, to look a name up among ${names}`, "search"),
    cell(times(zip.ps, zip.ours), `as fast as <code>Compress-Archive</code>, with a ZIP ${larger(zip.ours, zip.ps)} larger`, "zip"),
    `    <td align="center" width="25%"><h2>5 MB</h2>to download, all of it<br><a href="https://github.com/sab1o/meniscus/releases/latest">release</a></td>`,
    "  </tr>", "</table>", "",
    `<p align="center"><sub>Medians from one PC, measured with ${build}${dev ? ", not yet with the one you download" : newer ? `. The setup you download is ${pc.meniscus.source_version}, from before it` : ""}.</sub></p>`].join("\n"),
  folder: (() => {
    const of = (many) => { const f = (s.folders || []).find((x) => x.workload === `${many} files` && x.way === "waiting"); if (!f || !f.steps.names) throw new Error(`No good runs of a folder of ${many} files.`); return `${f.steps.names.median.toFixed(0)} ms`; };
    return `Opening a folder of 1,000 files: its names and pictures are there after ${of(1000)}. Of 100,000 files: after ${of(100000)}.`;
  })(),
  windows: `<img src="media/windows.svg" alt="${safe(windowsLabel)}" width="100%">`,
  winrust: `<img src="media/winrust.svg" alt="${safe(winrustLabel)}" width="100%">`,
  figures: (() => {
    const row = (what, them, us) => them && us && `| ${what} | ${secs(them.ms.median)} | **${secs(us.ms.median)}** | ${times(them, us)} | ${them.ms.runs} / ${us.ms.runs} |`;
    return ["| | The other | Meniscus | The other takes | Runs |", "|---|--:|--:|--:|--:|",
      row("Copy 5,000 files, Windows' engine", copy.shell, copy.ours), row("Copy 5,000 files, `robocopy /MT:16`", copy.robo, copy.ours), row("Copy 10,000 files, Windows' engine", many.shell, many.ours), row("Copy 10,000 files, `robocopy /MT:16`", many.robo, many.ours),
      row("Copy one file of 1 GB, Windows' engine", one.shell, one.ours), row("Copy one file of 1 GB, `robocopy /MT:16`", one.robo, one.ours),
      row(`Pack 5,000 files, \`Compress-Archive\` (its ZIP ${mb(zip.ps.out_bytes)}, ours ${mb(zip.ours.out_bytes)})`, zip.ps, zip.ours), row(`Pack 5,000 files, \`tar\` (its ZIP ${mb(zip.tar.out_bytes)})`, zip.tar, zip.ours),
      row("Unpack 5,000 files, `tar`", out.tar, out.ours), row("Unpack 5,000 files, `Expand-Archive`", out.ps, out.ours), row("Unpack 5,000 files, Windows' ZIP folder", out.shell, out.ours)].filter(Boolean).join("\n");
  })(),
};

const all = {
  "media/windows.svg": chart("Next to what Windows has", `${here}, ${build}. Shorter is better.`, ["Medians. Windows' engine is the one Explorer copies with, called without a window. Every run: benchmarks/results."], windows, windowsLabel),
  "media/winrust.svg": chart("Next to WinRust", "Two different PCs and two different sets of files. Compare each with Windows on its own PC, not with the other.", [`WinRust: as published for ${w.pc}. We did not run it.`, `Meniscus: ${here}, ${build}.`], winrust, winrustLabel),
};
for (const file of ["README.md", "BENCHMARKS.md"]) {
  if (!fs.existsSync(path.join(root, file))) continue;
  all[file] = fs.readFileSync(path.join(root, file), "utf8").replace(/\r\n/g, "\n").replace(/(<!-- measured: (\w+) -->\n)[\s\S]*?(<!-- \/measured -->)/g, (_, a, name, b) => { if (!parts[name]) throw new Error(`${file}: nothing is called ${name}`); return `${a}${parts[name]}\n${b}`; });
}
const check = process.argv.includes("--check");
let bad = 0;
for (const [file, words] of Object.entries(all)) {
  const at = path.join(root, file);
  if (!check) fs.writeFileSync(at, words);
  else if (!fs.existsSync(at) || fs.readFileSync(at, "utf8").replace(/\r\n/g, "\n") !== words) { console.error(`${file} does not say what benchmarks/results/${result} says: node dev/charts.js`); bad++; }
}
process.exitCode = bad ? 1 : 0;
