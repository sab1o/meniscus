// The charts and the figures of the README, from a measurement that is kept in benchmarks/results:
//   node dev/charts.js             writes the charts in media/, each for a light and a dark page, and the parts of README.md and BENCHMARKS.md between their marks
//   node dev/charts.js --check     writes nothing, and tells whether they are what the measurement says
// Which measurement is shown stands in benchmarks/shown.json: `result`, and `search`, `folders` and `memory` where those were measured apart from it. No figure of ours is typed in here. Those of others stand in
// benchmarks/others.json, with where each of them was published.
const fs = require("fs"), path = require("path");
const root = path.join(__dirname, ".."), { sum, read } = require("../benchmarks/summary.js");
const json = (at) => JSON.parse(fs.readFileSync(path.join(root, at), "utf8"));
const { result, side_by_side, ...apart } = json("benchmarks/shown.json"), others = json("benchmarks/others.json");
const { lines } = read(path.join(root, "benchmarks/results", result)), s = sum(lines);
for (const [part, from] of Object.entries(apart)) s[part] = sum(read(path.join(root, "benchmarks/results", from)).lines)[part];

// ---- the figures

const way = (bench, workload, name) => { const w = (s[bench] || []).find((x) => x.workload === workload && x.place !== "other-drive"), found = w && w.ways.find((x) => x.way === name); return found && found.ms ? found : null; };
const secs = (ms) => `${(ms / 1000).toFixed(ms >= 9995 ? 1 : 2)} s`;
const times = (a, b) => { const n = a.ms.median / b.ms.median; return n >= 9.95 ? `${n.toFixed(0)}×` : `${n.toFixed(1)}×`; };
const mb = (bytes) => `${Math.round(bytes / 1e6)} MB`;
const comma = (n) => String(n).replace(/\B(?=(\d{3})+(?!\d))/g, ",");
const copy = { ours: way("copy", "small-5000", "meniscus"), shell: way("copy", "small-5000", "windows-shell"), robo: way("copy", "small-5000", "robocopy-mt16") };
const many = { ours: way("copy", "small-10000", "meniscus"), shell: way("copy", "small-10000", "windows-shell"), robo: way("copy", "small-10000", "robocopy-mt16") };
const one = { ours: way("copy", "one-large", "meniscus"), shell: way("copy", "one-large", "windows-shell"), robo: way("copy", "one-large", "robocopy-mt16") };
const zip = { ours: way("pack", "small-5000", "meniscus"), tar: way("pack", "small-5000", "tar"), ps: way("pack", "small-5000", "compress-archive") };
const out = { ours: way("unpack", "small-5000", "meniscus"), tar: way("unpack", "small-5000", "tar"), ps: way("unpack", "small-5000", "expand-archive"), shell: way("unpack", "small-5000", "windows-zip-folder") };
const search = (s.search || []).find((d) => d.drive === "real");
const larger = (a, b) => `${Math.round((a.out_bytes / b.out_bytes - 1) * 100)} %`;

for (const [name, x] of Object.entries({ "copying next to Windows": copy.shell && copy.ours, "one large file next to Windows": one.shell && one.ours, packing: zip.ours && zip.tar && zip.ps, unpacking: out.ours, "the search of the real drives, also with dir /s": search && search.ms && search.dir, folders: s.folders }))
  if (!x) throw new Error(`benchmarks/results/${result} has no good runs of ${name}, and the README shows them. Measure that part again, or show another measurement.`);

// ---- the charts: no ground of their own, so they lie on the page, once for its light and once for its dark

const looks = { dark: { ink: "#f0f3f6", soft: "#949eaa", ours: "#22c3d8", grey: "#5f6b7a" }, light: { ink: "#1b2026", soft: "#5c6672", ours: "#0a8ea3", grey: "#8a95a1" } };
const W = 1000, GAP = 56, CW = (W - GAP) / 2, FONT = `'Segoe UI Variable Display','Segoe UI',-apple-system,BlinkMacSystemFont,Inter,Roboto,'Helvetica Neue',Arial,sans-serif`;
const safe = (t) => String(t).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/"/g, "&quot;");
const text = (x, y, size, fill, words, more = "") => `<text x="${x}" y="${y}" font-size="${size}" fill="${fill}" ${more}>${safe(words)}</text>`;
const sheet = (h, label, inside) => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${W} ${h}" width="${W}" height="${h}" role="img" aria-label="${safe(label)}" font-family="${FONT}">\n<title>${safe(label)}</title>${inside}</svg>\n`;

// `cards`: what it is, a line under it, and bars of [who, value, what is said]. Two in a row, each with a scale of its own.
function chart(look, cards, label, names = 150) {
  const { ink, soft, ours, grey } = looks[look], high = (c) => 70 + c.bars.length * 34, rows = [];
  for (let i = 0; i < cards.length; i += 2) rows.push(Math.max(...cards.slice(i, i + 2).map(high)));
  let o = "";
  cards.forEach((c, i) => {
    const x = (i % 2) * (CW + GAP), y = rows.slice(0, i >> 1).reduce((a, h) => a + h + 34, 0), from = x + names, room = CW - names - (c.said || 78), most = Math.max(...c.bars.map((b) => b[1]));
    o += text(x, y + 20, 19, ink, c.what, 'font-weight="600"') + text(x, y + 43, 15, soft, c.under);
    c.bars.forEach(([who, n, said], k) => {
      const us = who === "Meniscus", at = y + 64 + k * 34, long = Math.max(4, (room * n) / most), r = Math.min(4, long / 2), more = us ? 'font-weight="600"' : "";
      o += text(x, at + 17, 16, us ? ink : soft, who, more);
      // Round where the value ends, straight where it begins.
      o += `<path d="M${from} ${at + 3}h${(long - r).toFixed(1)}a${r} ${r} 0 0 1 ${r} ${r}v${18 - 2 * r}a${r} ${r} 0 0 1 -${r} ${r}h-${(long - r).toFixed(1)}z" fill="${us ? ours : grey}"/>` + text(+(from + long + 10).toFixed(1), at + 17, 16, us ? ink : soft, said, more);
    });
  });
  return sheet(rows.reduce((a, h) => a + h + 34, -34), label, o);
}
// Four figures in a row, each with two lines under it.
const strip = (look, figures, label) => sheet(128, label, figures.map(([big, one, two], i) => { const x = W / 8 + (i * W) / 4, { ink, soft } = looks[look], mid = 'text-anchor="middle"'; return text(x, 52, 50, ink, big, `${mid} font-weight="600" letter-spacing="-1"`) + text(x, 88, 16, soft, one, mid) + text(x, 111, 16, soft, two, mid); }).join(""));

const bar = (who, x, more = "") => x && [who, x.ms.median, secs(x.ms.median) + more], of = (...b) => b.filter(Boolean);
const sized = (x) => `, ${mb(x.out_bytes)}${x.ms.runs === 1 ? ", 1 run" : ""}`;
const windows = [
  { what: "Copy 5,000 small files", under: "32 KB each, on one drive", bars: of(bar("Meniscus", copy.ours), bar("robocopy /MT:16", copy.robo), bar("Windows' engine", copy.shell)) },
  { what: "Copy one file of 1 GB", under: "On one drive", bars: of(bar("Meniscus", one.ours), bar("robocopy /MT:16", one.robo), bar("Windows' engine", one.shell)) },
  { what: "Pack 5,000 files into a ZIP", under: `Ours is ${larger(zip.ours, zip.ps)} larger, but ${times(zip.ps, zip.ours)} quicker than PowerShell`, said: 130, bars: of(bar("Meniscus", zip.ours, sized(zip.ours)), bar("tar", zip.tar, sized(zip.tar)), bar("Compress-Archive", zip.ps, sized(zip.ps))) },
  { what: "Unpack 5,000 files", under: "Out of the same ZIP", bars: of(bar("Meniscus", out.ours), bar("tar", out.tar), bar("Expand-Archive", out.ps), bar("Windows' ZIP folder", out.shell)) },
];
const say = (cards) => cards.map((c) => `${c.what}: ${c.bars.map((b) => `${b[0]} ${b[2]}`).join("; ")}.`).join(" ");
const windowsLabel = `Next to what Windows has, shorter is better. ${say(windows)}`;

// All of them on this one PC: benchmarks/results/<side_by_side>. The first round of each is a warm-up.
const beside = {};
for (const file of ["engines.jsonl", "folders.jsonl"])
  for (const l of fs.readFileSync(path.join(root, "benchmarks/results", side_by_side, file), "utf8").trim().split(/\r?\n/).map((x) => JSON.parse(x)))
    if (l.round && !l.wrong) (((beside[`${l.op || l.way} ${l.set || l.files}`] ||= {})[l.op ? l.way : l.who] ||= []).push(l));
const mid = (all) => { const v = all.map((l) => l.ms ?? l.names).sort((a, b) => a - b); return (v[(v.length - 1) >> 1] + v[v.length >> 1]) / 2; };
const called = { new: "Meniscus", ours: "Meniscus", "rel-three": "Meniscus", rusty: "RustyFiles", winrust: "WinRust", robocopy: "robocopy", tar: "tar", "7zip": "7-Zip" };
const short = (ms) => (ms < 1000 ? `${Math.round(ms)} ms` : `${(ms / 1000).toFixed(2)} s`);
const raced = (what, only) => Object.entries(beside[what]).filter(([k]) => called[k] && (!only || only.includes(called[k]))).map(([k, all]) => { const ms = mid(all), size = all[0].bytes; return [called[k], ms, short(ms) + (size ? `, ${mb(size)}` : ""), all.length]; }).sort((a, b) => a[1] - b[1]);
const card = (what, under, key, said) => ({ what, under, said, bars: raced(key, ["Meniscus", "RustyFiles", "WinRust"]) });
const race = [
  card("Open a folder of 1,000 files", "Until the names can be read on the screen", "warm 1000"),
  card("Open a folder of 100,000 files", "Both programs run already", "warm 100000"),
  card("Copy 5,000 small files", "32 KB each, on one drive", "copy small-5000"),
  card("Copy a project", "3,080 files in 622 folders", "copy project"),
  card("Pack 5,000 files into a ZIP", "With the size of the ZIP", "pack small-5000", 130),
  card("Unpack 5,000 files", "Out of the same ZIP", "unpack small-5000"),
];
const raceLabel = `All on the same PC, shorter is better. ${say(race)}`;

// How many times as fast as Windows' engine each of them is, on its own PC.
const w = others.winrust, r = others.rustyfiles, ratio = (a, b) => a.ms.median / b.ms.median, n_times = (v) => `${v >= 1000 ? comma(Math.floor(v / 1000) * 1000) : v >= 9.95 ? v.toFixed(0) : v.toFixed(1)}×`;
const versus = (...b) => b.map(([who, v]) => [who, v, n_times(v)]).sort((x, y) => y[1] - x[1]);
const found = search.dir.ms.median / search.dir.ours.median, PC = "Times as fast as Windows on the same PC";
const cards = {
  search: { what: "Find a file by its name", under: "The lookup, times as fast as dir /s", bars: versus(["Meniscus", found], ["WinRust", w.search.windows_ms / w.search.ms]) },
  copy: { what: "Copy 5,000 small files", under: PC, bars: versus(["Meniscus", ratio(copy.shell, copy.ours)], ["WinRust", w.copy_5000.windows_ms / w.copy_5000.ms]) },
  many: { what: "Copy 10,000 small files", under: PC, bars: versus(["Meniscus", ratio(many.shell, many.ours)], ["RustyFiles", r.copy_10000_two_drives.windows_ms / r.copy_10000_two_drives.ms]) },
  one: { what: "Copy one large file", under: "1 GB, RustyFiles 4.3 GB", bars: versus(["Meniscus", ratio(one.shell, one.ours)], ["WinRust", w.copy_1gb.windows_ms / w.copy_1gb.ms], ["RustyFiles", r.copy_large_two_drives.windows_ms / r.copy_large_two_drives.ms]) },
  pack: { what: "Pack 5,000 files into a ZIP", under: "Times as fast as Compress-Archive", bars: versus(["Meniscus", ratio(zip.ps, zip.ours)], ["WinRust", w.pack_5000.windows_ms / w.pack_5000.ms]) },
  unpack: { what: "Unpack a ZIP", under: "5,000 files, RustyFiles 10,000", bars: versus(["Meniscus", ratio(out.shell, out.ours)], ["RustyFiles", r.unpack_10000.windows_ms / r.unpack_10000.ms]) },
};
const next = Object.values(cards), first = "How many times as fast as what Windows has, each program on its own PC, longer is better.";
const nextLabel = `${first} ${say(next)}`;

// ---- the words between the marks

const names = search && `${(search.index.names / 1e6).toFixed(1)} million`;
const opened = (many) => { const f = (s.folders || []).find((x) => x.workload === `${many} files` && x.way === "waiting"); if (!f || !f.steps.names) throw new Error(`No good runs of a folder of ${many} files.`); return `${f.steps.names.median.toFixed(0)} ms`; };
// Of all parts together, as they were found: at rest, without Instant Replay.
const rest = (what) => s.memory.find((m) => m.phase === "as it was found").parts.filter((p) => !/dwm|replay/.test(p.part)).reduce((a, p) => a + p[what], 0), mib = (bytes) => Math.round(bytes / 1048576);
const idle = `${Math.round(rest("cpu_percent_of_one_core"))} %`;
const figures = [
  [n_times(found), "as fast as dir /s at", "finding a file by its name"],
  [times(copy.shell, copy.ours), "as fast as Windows at", "copying 5,000 small files"],
  [times(zip.ps, zip.ours), "as fast as PowerShell at", "packing them into a ZIP"],
  [idle, "of the processor", "while nothing moves"],
];
const figuresLabel = figures.map((f) => f.join(" ")).join("; ");
const drawn = {
  figures: (look) => strip(look, figures, figuresLabel),
  windows: (look) => chart(look, windows, windowsLabel, 168),
  race: (look) => chart(look, race, raceLabel, 110),
  others: (look) => chart(look, next, nextLabel, 110),
};
// The page takes the one that goes with it.
const both = (name, label) => `<picture><source media="(prefers-color-scheme: dark)" srcset="media/${name}-dark.svg"><img src="media/${name}-light.svg" alt="${safe(label)}" width="100%"></picture>`;
const parts = {
  stats: `${both("figures", figuresLabel)}\n\n<p align="center"><sub>Measured on one PC with ${names} files and folders. Our ZIP is ${larger(zip.ours, zip.ps)} larger, but ${times(zip.ps, zip.ours)} quicker to make. <a href="BENCHMARKS.md">All figures, and where we are slower</a></sub></p>`,
  folder: `Opening a folder of 1,000 files: its names and pictures are there after ${opened(1000)}. Of 100,000 files: after ${opened(100000)}.`,
  windows: both("windows", windowsLabel),
  race: both("race", raceLabel),
  raced: ["| The same work, in turns | Meniscus | RustyFiles | WinRust | robocopy, tar | 7-Zip |", "|---|--:|--:|--:|--:|--:|",
    ...Object.entries({ "warm 1000": "Open a folder of 1,000 files", "warm 100000": "Open a folder of 100,000", "scratch 1000": "Open one of 1,000, the program not running yet", "scratch 100000": "Open one of 100,000, not running yet", "copy small-5000": "Copy 5,000 files", "copy small-10000": "Copy 10,000 files", "copy project": "Copy a project of 3,080 files", "copy deep": "Copy 501 folders inside one another", "pack small-5000": "Pack 5,000 files", "pack small-10000": "Pack 10,000 files", "pack large-lines": "Pack one file of 256 MB, numbered lines", "pack large-prose": "Pack one file of 256 MB, prose", "unpack small-5000": "Unpack 5,000 files", "unpack small-10000": "Unpack 10,000 files" }).map(([key, what]) => {
      const all = raced(key), cell = (...who) => { const b = all.find((x) => who.includes(x[0])); return b ? (b === all[0] ? `**${b[2]}**` : b[2]) : ""; };
      return `| ${what} | ${cell("Meniscus")} | ${cell("RustyFiles")} | ${cell("WinRust")} | ${cell("robocopy", "tar")} | ${cell("7-Zip")} |`;
    })].join("\n"),
  others: both("others", nextLabel),
  figures: (() => {
    const row = (what, them, us) => them && us && `| ${what} | ${secs(them.ms.median)} | **${secs(us.ms.median)}** | ${times(them, us)} | ${them.ms.runs} / ${us.ms.runs} |`;
    return ["| | The other | Meniscus | The other takes | Runs |", "|---|--:|--:|--:|--:|",
      row("Copy 5,000 files, Windows' engine", copy.shell, copy.ours), row("Copy 5,000 files, `robocopy /MT:16`", copy.robo, copy.ours), row("Copy 10,000 files, Windows' engine", many.shell, many.ours), row("Copy 10,000 files, `robocopy /MT:16`", many.robo, many.ours),
      row("Copy one file of 1 GB, Windows' engine", one.shell, one.ours), row("Copy one file of 1 GB, `robocopy /MT:16`", one.robo, one.ours),
      row(`Pack 5,000 files, \`Compress-Archive\` (its ZIP ${mb(zip.ps.out_bytes)}, ours ${mb(zip.ours.out_bytes)})`, zip.ps, zip.ours), row(`Pack 5,000 files, \`tar\` (its ZIP ${mb(zip.tar.out_bytes)})`, zip.tar, zip.ours),
      row("Unpack 5,000 files, `tar`", out.tar, out.ours), row("Unpack 5,000 files, `Expand-Archive`", out.ps, out.ours), row("Unpack 5,000 files, Windows' ZIP folder", out.shell, out.ours)].filter(Boolean).join("\n");
  })(),
};

{
  const { memory_mb: [from, to], cpu_percent_of_one_core: [low, high] } = others.smooth, cpu = `${rest("cpu_percent_of_one_core").toFixed(1)} %`, asked = `${mib(rest("private_commit"))} MB`;
  parts.rest = `**${mib(rest("private_working_set"))} MB** is what Task Manager shows for all of Meniscus while nothing moves: the dock, Start, the desktop, the watchdog, and Files ready to open.\nIt has asked Windows for ${asked} and hands back what it does not need right now, so the figure grows while you use it. Of the processor it takes ${idle}.`;
  parts.smooth = ["| At rest, each on its own PC | Meniscus, two screens | Smooth, one screen |", "|---|--:|--:|",
    `| Processor, of one core | ${parseFloat(cpu) < low ? `**${cpu}**` : cpu} | ${low} to ${high} %, reading the load for its bar |`,
    `| Private memory | ${asked}, with the desktop and Files | **${from} to ${to} MB** |`].join("\n");
}

const all = {};
for (const [name, draw] of Object.entries(drawn)) for (const look of ["dark", "light"]) all[`media/${name}-${look}.svg`] = draw(look);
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
