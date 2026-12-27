// Sums up a measurement: `node benchmarks/summary.js benchmarks/results/<name>` reads runs.jsonl and environment.json in that
// folder and writes summary.json, runs.csv and SUMMARY.md beside them. With --check it writes nothing and tells whether
// what is there is what it would write. No numbers are typed in here, or in what it writes.
const fs = require("fs"), path = require("path");

const sorted = (all) => [...all].sort((a, b) => a - b);
const median = (all) => { const s = sorted(all), m = s.length >> 1; return s.length ? (s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2) : null; };
// The value that so many percent are not above (nearest rank). Only told where enough runs stand behind it.
const percentile = (all, p) => sorted(all)[Math.max(0, Math.ceil((p / 100) * all.length) - 1)];
const enough = { 95: 20, 99: 100 };
const round = (n, to = 3) => (n === null || n === undefined ? null : Number(n.toPrecision(Math.max(to, 1 + Math.floor(Math.log10(Math.abs(n) || 1))))));

function stats(all) {
  const v = all.filter((n) => typeof n === "number" && Number.isFinite(n));
  if (!v.length) return null;
  const s = sorted(v), out = { runs: v.length, median: median(v), least: s[0], most: s[s.length - 1] };
  for (const p of [95, 99]) if (v.length >= enough[p]) out["p" + p] = percentile(v, p);
  return out;
}

function group(all, key) {
  const out = new Map();
  for (const x of all) { const k = key(x); out.has(k) ? out.get(k).push(x) : out.set(k, [x]); }
  return out;
}

// The things that only some runs have, as memory and processor time: null where a system does not tell them.
const each = (runs, name) => { const s = stats(runs.map((r) => (r[name] > 0 ? r[name] : null))); return s && s.median; };

function sum(lines) {
  const runs = lines.filter((l) => l.kind === "run"), bad = lines.filter((l) => l.ok === false);
  const counts = (r) => r.ok && !r.warmup;
  const out = { bad: bad.length, wrong: bad.map((l) => ({ what: [l.bench || l.part, l.workload, l.way, l.phase].filter(Boolean).join(", "), round: l.round, why: l.error || "it went wrong" })) };

  // Copying, packing, unpacking: every way of one workload next to each other, and how it stands to ours.
  for (const bench of ["copy", "pack", "unpack"]) {
    const all = runs.filter((r) => r.bench === bench);
    if (!all.length) continue;
    out[bench] = [...group(all, (r) => `${r.workload}|${r.place || ""}`)].map(([key, of]) => {
      const [workload, place] = key.split("|"), files = lines.find((l) => l.kind === "files" && l.bench === bench && l.workload === workload) || {};
      const ways = [...group(of, (r) => r.way)].map(([way, r]) => {
        const good = r.filter(counts), ms = stats(good.map((x) => x.ms));
        return { way, went_wrong: r.filter((x) => !x.ok).length, ms, cpu_ms: each(good, "cpu_ms"), peak_commit: each(good, "peak_commit"), out_bytes: bench === "pack" ? each(good, "out_bytes") : null, all_ms: good.map((x) => x.ms) };
      });
      const ours = ways.find((w) => w.way === "meniscus");
      for (const w of ways) w.times_ours = ours && ours.ms && w.ms ? w.ms.median / ours.ms.median : null;
      const zip = bench === "unpack" && lines.find((l) => l.kind === "archive" && l.workload === workload);
      return { workload, place: place || null, files: files.files, folders: files.folders, bytes: files.bytes, archive_bytes: zip ? zip.bytes : undefined, ways };
    });
  }

  const search = runs.filter((r) => r.bench === "search" && r.ok);
  const drives = new Set(runs.filter((r) => r.drive).map((r) => r.drive));
  if (drives.size) {
    out.search = [...drives].map((drive) => {
      const mine = search.filter((r) => r.drive === drive), warm = mine.filter((r) => !r.first), of = (bench, f = () => true) => stats(runs.filter((r) => r.bench === bench && r.drive === drive && r.ok && f(r)).map((r) => r.ms));
      const check = lines.find((l) => l.kind === "check" && l.drive === drive);
      // The words that `dir /s` was given too.
      const dir = runs.filter((r) => r.bench === "search-dir" && r.drive === drive && counts(r)), asked = new Set(dir.map((r) => r.asked)), same = warm.filter((r) => asked.has(r.asked));
      // Of an older measurement only what it said in the end was kept, not every single look.
      const { median: middle, p95, most, runs: n } = lines.find((l) => l.kind === "told" && l.bench === "search" && l.drive === drive) || {}, told = n ? { runs: n, median: middle, p95, most } : null;
      return {
        drive, index: lines.find((l) => l.kind === "index" && l.drive === drive) || null, checked: check ? check.ok : null,
        build_ms: of("search-build"), open_first_ms: of("search-open", (r) => r.first), open_again_ms: of("search-open", (r) => !r.first),
        first_ms: stats(mine.filter((r) => r.first).map((r) => r.ms)), ms: stats(warm.map((r) => r.ms)) || told, only_told: !warm.length && !!told, refresh_ms: stats(warm.map((r) => r.refresh_ms)),
        ...(dir.length && same.length ? { dir: { words: [...asked], ms: stats(dir.map((r) => r.ms)), ours: stats(same.map((r) => r.ms)) } } : {}),
        kinds: [...group(warm, (r) => r.sort)].map(([sort, r]) => ({ sort, ms: stats(r.map((x) => x.ms)) })),
      };
    });
  }

  const folder = runs.filter((r) => r.bench === "folder");
  const steps = ["started", "taken", "window", "visible", "answers", "first", "names", "opaque", "still"];
  if (folder.length) out.folders = [...group(folder, (r) => `${r.workload}|${r.way}`)].map(([key, all]) => {
    const good = all.filter(counts), [workload, way] = key.split("|");
    return { workload, way, went_wrong: all.filter((r) => !r.ok).length, look_ms: each(good, "look_ms"), steps: Object.fromEntries(steps.map((s) => [s, stats(good.map((r) => r[s + "_ms"]))]).filter((s) => s[1])) };
  });

  const holds = lines.filter((l) => l.kind === "holds" && l.ok !== false);
  if (holds.length) out.memory = [...group(holds, (h) => h.phase)].map(([phase, all]) => {
    const names = ["private_working_set", "private_commit", "gpu_dedicated", "gpu_shared", "cpu_percent_of_one_core", "gpu_percent"];
    // Added up look by look: three windows of files are one part, and count three times.
    const looks = [...group(all, (h) => h.look).values()];
    const add = (part, name) => median(looks.map((l) => l.filter((h) => part(h.part))).filter((l) => l.length).map((l) => (l.some((h) => typeof h[name] !== "number") ? null : l.reduce((a, h) => a + h[name], 0))).filter((n) => n !== null));
    const row = (part) => Object.fromEntries(names.map((n) => [n, add(part, n)]));
    const ours = (p) => !p.startsWith("Windows'");
    return { phase, looks: looks.length, parts: [...new Set(all.map((h) => h.part))].map((part) => ({ part, count: Math.round(median(looks.map((l) => l.filter((h) => h.part === part).length))), ...row((p) => p === part) })), together: all.some((h) => ours(h.part)) ? row(ours) : null };
  });

  const frames = runs.filter((r) => r.bench === "frames" && r.ok);
  if (frames.length) out.frames = [...group(frames, (r) => r.workload)].map(([panel, all]) => {
    const again = all.filter((r) => !r.first);
    return { panel, first_ms: stats(all.filter((r) => r.first).map((r) => r.ms)), again_ms: stats(again.map((r) => r.ms)), took_ms: stats(again.flatMap((r) => r.took_ms)), apart_ms: stats(again.flatMap((r) => r.apart_ms)), all_took_ms: again.flatMap((r) => r.took_ms) };
  });
  return out;
}

// ---- as words

const time = (ms) => (ms === null || ms === undefined ? "–" : ms >= 1000 ? `${(ms / 1000).toFixed(2)} s` : ms >= 100 ? `${ms.toFixed(0)} ms` : ms >= 10 ? `${ms.toFixed(1)} ms` : `${ms.toFixed(2)} ms`);
const mib = (n) => (typeof n !== "number" ? "–" : (n / 1048576).toFixed(1));
const count = (n) => (n === null || n === undefined ? "–" : String(n).replace(/\B(?=(\d{3})+(?!\d))/g, ","));
const span = (s) => (s ? `${time(s.least)} to ${time(s.most)}` : "–");
const table = (head, rows) => [`| ${head.join(" | ")} |`, `|${head.map((_, i) => (i ? "--:" : "---")).join("|")}|`, ...rows.map((r) => `| ${r.join(" | ")} |`)].join("\n");
const WAYS = {
  meniscus: "**Meniscus**", "windows-shell": "Windows' shell copy engine (`IFileOperation`)", "robocopy-mt16": "`robocopy /E /MT:16`", tar: "Windows' `tar`", "tar-level1": "Windows' `tar`, level 1", "compress-archive": "`Compress-Archive`",
  "compress-archive-fastest": "`Compress-Archive`, Fastest", "meniscus-marked": "**Meniscus**, a downloaded ZIP", "expand-archive": "`Expand-Archive`", "windows-zip-folder": "Windows' ZIP folder (`IFileOperation`)", "7-zip": "7-Zip", "7-zip-fastest": "7-Zip, level 1",
};
const STEPS = { started: "asked", taken: "taken", window: "window made", visible: "visible", answers: "answers", first: "first of the list", names: "names and pictures", opaque: "faded in", still: "still" };

function environment(e) {
  const rows = [], add = (name, v) => v && rows.push([name, v]), drive = (d) => d && [d.model, d.interface, d.kind, d.file_system, d.size_gb && `${d.free_gb} of ${d.size_gb} GiB free`].filter(Boolean).join(", ");
  add("Day", e.when_utc && `${e.when_utc} UTC`);
  add("Processor", e.processor && `${e.processor.name}, ${e.processor.cores} cores, ${e.processor.threads} threads`);
  add("Memory", e.memory && `${e.memory.gb} GiB in ${e.memory.modules}, ${e.memory.mt_per_second} MT/s`);
  add("Graphics", e.graphics && e.graphics.map((g) => `${g.name}, driver ${g.driver}`).join("<br>"));
  add("Screens", e.screens && e.screens.map((s) => `${s.size}${s.hz ? ` at ${s.hz} Hz` : ""}, ${s.scaling_percent} %`).join("<br>"));
  add("Drive", drive(e.drive)); add("Second drive", drive(e.other_drive));
  add("Windows", e.windows && `11 ${e.windows.edition}, ${e.windows.version}, build ${e.windows.build}`);
  add("Power", e.power && [`plan ${e.power.plan}`, e.power.mode && `mode ${e.power.mode}`, e.power.source === "Offline" ? "on battery" : e.power.source === "Online" ? "plugged in" : null].filter(Boolean).join(", "));
  add("Defender", e.defender && `real-time protection ${e.defender.real_time_protection === true ? "on" : e.defender.real_time_protection === false ? "**off**" : "not known"}${e.defender.others && e.defender.others.length ? `; also ${e.defender.others.join(", ")}` : ""}`);
  add("Built with", e.tools && [e.tools.rust, e.tools.gcc && `GCC ${e.tools.gcc}`].filter(Boolean).join(", "));
  const m = e.meniscus;
  if (m) {
    add("Meniscus", `${m.source_version}${m.source_commit ? `, commit \`${m.source_commit.slice(0, 12)}\`` : ""}${m.source_changed ? ", with changes that are not committed" : ""}`);
    add("Copy, ZIP, search", m.test_build);
    add("Folders, memory, frames", m.installed && `${m.installed.is}, version ${m.installed.version}${m.installed.sha256 ? `, SHA-256 \`${m.installed.sha256}\`` : ""}`);
  }
  return table(["", ""], rows).replace("|---|--:|", "|---|---|");
}

function words(s, e, name) {
  const o = [`# ${name}`, "", "Written by `benchmarks/summary.js` from `runs.jsonl`, where every single run is. What each figure means: [methodology](../../methodology/README.md).", ""];
  if (e.about) o.push(e.about, "");
  if (e.asked && e.asked.trial_run) o.push("**A try-out with small files and few runs. None of these numbers is a result.**", "");
  o.push("## The PC", "", environment(e), "");
  if (s.bad) o.push("## What went wrong", "", `${s.bad} went wrong. They count in no figure below.`, "", ...[...group(s.wrong, (w) => w.what)].map(([what, all]) => `- ${what}: ${all.length} times, first "${String(all[0].why).split("\n")[0].slice(0, 200)}"`), "");
  const few = (w) => (w.ms && w.ms.runs < 5 ? ` (only ${w.ms.runs} ${w.ms.runs === 1 ? "run" : "runs"})` : "");
  const title = { copy: "Copying", pack: "Packing a ZIP", unpack: "Unpacking a ZIP" };
  for (const bench of ["copy", "pack", "unpack"]) {
    if (!s[bench]) continue;
    o.push(`## ${title[bench]}`, "");
    for (const w of s[bench]) {
      o.push(`### ${w.workload}${w.place === "other-drive" ? ", to another drive" : ""}`, "", `${count(w.files)} ${w.files === 1 ? "file" : "files"}${w.folders ? ` in ${count(w.folders)} ${w.folders === 1 ? "folder" : "folders"}` : ""}${w.bytes ? `, ${count(w.bytes)} bytes` : ", their exact size was not kept"}${w.archive_bytes ? `, as a ZIP ${count(w.archive_bytes)}` : ""}.`, "");
      const pack = bench === "pack", any = (n) => w.ways.some((x) => x[n]);
      const head = ["", "Median", "Least to most", "Runs", "Next to ours"]; if (pack) { head.push("Size of the ZIP"); if (w.bytes) head.push("Of the files"); }; if (any("cpu_ms")) head.push("Processor time"); if (any("peak_commit")) head.push("Most memory, MiB");
      o.push(table(head, w.ways.map((x) => {
        const r = [(WAYS[x.way] || x.way) + few(x), x.ms ? time(x.ms.median) : "–", span(x.ms), x.ms ? x.ms.runs : 0, x.way === "meniscus" || !x.times_ours ? "–" : `${x.times_ours.toFixed(x.times_ours < 10 ? 2 : 1)}×`];
        if (pack) r.push(count(x.out_bytes)); if (pack && w.bytes) r.push(x.out_bytes ? `${((x.out_bytes / w.bytes) * 100).toFixed(1)} %` : "–"); if (any("cpu_ms")) r.push(time(x.cpu_ms)); if (any("peak_commit")) r.push(mib(x.peak_commit));
        return r;
      })), "");
    }
  }
  if (s.search) {
    o.push("## Search", "");
    for (const d of s.search) {
      const i = d.index;
      o.push(`### ${d.drive === "made" ? "A drive that is made up" : "The drives of this PC"}`, "");
      if (i) o.push(`${count(i.names)} names${i.files ? ` (${count(i.files)} files, ${count(i.folders)} folders)` : ""}${i.bytes ? ` in an index of ${count(i.bytes)} bytes` : ""}${i.questions ? `, asked ${i.questions} different questions` : ""}.` + (d.checked === true ? " Every answer was compared with a plain look at all names, and was right." : d.checked === false ? " **Some answers were wrong.**" : ""), "");
      const rows = [], add = (what, m) => m && rows.push([what, time(m.median), time(m.p95), time(m.p99), time(m.most), count(m.runs)]);
      add(d.only_told ? "One lookup, with seeing first what changed" : "One lookup in the index", d.ms); for (const k of d.kinds) add(`&nbsp;&nbsp;${k.sort}`, k.ms); add("Seeing first what changed on the drive", d.refresh_ms); add("The first time each question is asked", d.first_ms); add("Opening the index, first", d.open_first_ms); add("Opening it again", d.open_again_ms); add("Writing it, all folders read", d.build_ms);
      o.push(table(["", "Median", "95 % within", "99 % within", "Slowest", "Times"], rows), "");
      if (d.dir) o.push(`The words ${d.dir.words.map((w) => `\`${w}\``).join(", ")} by themselves: ${time(d.dir.ours.median)} in the index, ${time(d.dir.ms.median)} with \`dir /s\` (${span(d.dir.ms)}, ${d.dir.ms.runs} runs), which reads every folder each time: ${count(Math.round(d.dir.ms.median / d.dir.ours.median))} times as long.`, "");
      if (d.only_told) o.push("Of the lookups only these three figures were kept, not every single one.", "");
    }
  }
  if (s.folders) {
    const has = Object.keys(STEPS).filter((k) => s.folders.some((f) => f.steps[k]));
    o.push("## Opening a folder", "", "Milliseconds from asking for it, medians.", "", table(["", ...has.map((k) => STEPS[k]), "Runs"], s.folders.map((f) => [`${f.workload.replace(/\d+/, (n) => count(n))}, ${f.way}`, ...has.map((k) => (f.steps[k] ? f.steps[k].median.toFixed(0) : "–")), f.steps.names ? f.steps.names.runs : 0])), "");
    o.push("Names and pictures, least to most:", "", ...s.folders.filter((f) => f.steps.names).map((f) => `- ${f.workload.replace(/\d+/, (n) => count(n))}, ${f.way}: ${span(f.steps.names)}`), "");
  }
  if (s.memory) {
    o.push("## Memory", "", "MiB, medians of the looks. Meniscus hands memory back that it does not need right now, so its private working set is small at rest; private commit is what it has asked Windows for.", "");
    for (const p of s.memory) {
      const row = (name, r) => [name, mib(r.private_working_set), mib(r.private_commit), mib(r.gpu_dedicated), mib(r.gpu_shared), typeof r.cpu_percent_of_one_core === "number" ? `${r.cpu_percent_of_one_core.toFixed(2)} %` : "–", typeof r.gpu_percent === "number" ? `${r.gpu_percent.toFixed(2)} %` : "–"];
      o.push(`### ${p.phase[0].toUpperCase() + p.phase.slice(1)}`, "", table(["", "Private working set", "Private commit", "Graphics card", "Shared with the card", "Processor, of one core", "Card in use"], [...p.parts.map((x) => row(x.part + (x.count > 1 ? ` (${x.count})` : ""), x)), ...(p.together ? [row("**Meniscus together**", p.together)] : [])]), "");
    }
  }
  if (s.frames) {
    const hz = ((e.screens || []).find((x) => x.main) || {}).hz;
    const budgets = [...new Set([60, hz].filter(Boolean))];
    o.push("## Panels and frames", "", "From the key to the first frame drawn, and how long making and showing one frame took. Without the way through the screen.", "",
      table(["", "First time", "Again", "Frame, median", "95 %", "99 %", "Slowest", ...budgets.map((h) => `Too late at ${h} Hz`), "Frames"], s.frames.map((f) => [f.panel, time(f.first_ms && f.first_ms.median), time(f.again_ms && f.again_ms.median), time(f.took_ms && f.took_ms.median), time(f.took_ms && f.took_ms.p95), time(f.took_ms && f.took_ms.p99), time(f.took_ms && f.took_ms.most), ...budgets.map((h) => `${((f.all_took_ms.filter((t) => t > 1000 / h).length / Math.max(1, f.all_took_ms.length)) * 100).toFixed(1)} %`), count(f.took_ms && f.took_ms.runs)])), "");
  }
  return o.join("\n").replace(/\n{3,}/g, "\n\n").trimEnd() + "\n";
}

function csv(lines) {
  const cols = ["bench", "workload", "drive", "asked", "way", "place", "round", "turn", "warmup", "first", "ok", "ms", "process_ms", "cpu_ms", "peak_working_set", "peak_commit", "out_bytes", "refresh_ms", "hits", "error"];
  const cell = (v) => (v === undefined || v === null ? "" : /[",\n]/.test(String(v)) ? `"${String(v).replace(/"/g, '""').replace(/\r?\n/g, " ")}"` : String(v));
  return [cols.join(","), ...lines.filter((l) => l.kind === "run").map((l) => cols.map((c) => cell(l[c])).join(","))].join("\n") + "\n";
}

const read = (folder) => ({
  lines: fs.readFileSync(path.join(folder, "runs.jsonl"), "utf8").split(/\r?\n/).filter((l) => l.trim()).map((l, i) => { try { return JSON.parse(l); } catch { throw new Error(`runs.jsonl, line ${i + 1} is no JSON`); } }),
  environment: JSON.parse(fs.readFileSync(path.join(folder, "environment.json"), "utf8").replace(/^\uFEFF/, "")),
});

function files(folder) {
  const { lines, environment: e } = read(folder), s = sum(lines);
  const short = JSON.parse(JSON.stringify(s, (k, v) => (k === "all_took_ms" ? undefined : typeof v === "number" && !Number.isInteger(v) ? round(v, 5) : v)));
  return { "summary.json": JSON.stringify(short, null, 1) + "\n", "runs.csv": csv(lines), "SUMMARY.md": words(s, e, path.basename(path.resolve(folder))) };
}

module.exports = { median, percentile, stats, sum, words, files, read };

if (require.main === module) {
  const check = process.argv.includes("--check"), folders = process.argv.slice(2).filter((a) => a !== "--check");
  if (!folders.length) { console.error("node benchmarks/summary.js [--check] <folder with runs.jsonl> ..."); process.exit(2); }
  let bad = 0;
  for (const folder of folders) for (const [name, text] of Object.entries(files(folder))) {
    const at = path.join(folder, name);
    if (!check) fs.writeFileSync(at, text);
    else if (!fs.existsSync(at) || fs.readFileSync(at, "utf8").replace(/\r\n/g, "\n") !== text) { console.error(`${at} is not what comes out of runs.jsonl.`); bad++; }
  }
  if (!check) console.log(`Summed up: ${folders.map((f) => path.join(f, "SUMMARY.md")).join(", ")}`);
  process.exit(bad ? 1 : 0);
}
