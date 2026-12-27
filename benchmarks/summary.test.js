// `node --test benchmarks`: that what is summed up is summed up rightly, and that every result kept here still says what its runs say.
const test = require("node:test"), assert = require("node:assert"), fs = require("fs"), path = require("path");
const { median, percentile, stats, sum, words, files, read } = require("./summary.js");
const run = (way, ms, more) => ({ kind: "run", bench: "copy", workload: "w", way, place: "same-drive", round: 1, warmup: false, ok: true, ms, ...more });

test("the middle and the edges", () => {
  assert.equal(median([3, 1, 2]), 2);
  assert.equal(median([4, 1, 2, 3]), 2.5);
  assert.equal(median([]), null);
  const all = Array.from({ length: 100 }, (_, i) => i + 1);
  assert.equal(percentile(all, 95), 95);
  assert.equal(percentile(all, 99), 99);
  assert.equal(percentile([5], 95), 5);
});

test("95 and 99 percent are only told where enough runs stand behind them", () => {
  assert.equal(stats(Array(19).fill(1)).p95, undefined);
  assert.equal(stats(Array(20).fill(1)).p95, 1);
  assert.equal(stats(Array(99).fill(1)).p99, undefined);
  assert.equal(stats(Array(100).fill(1)).p99, 1);
  assert.equal(stats([null, undefined, NaN]), null);
});

test("warm-ups and what went wrong count in no figure, and are told", () => {
  const s = sum([run("meniscus", 999, { warmup: true }), run("meniscus", 10), run("meniscus", 12), run("robocopy-mt16", 20), run("robocopy-mt16", 1, { ok: false, error: "missing: a" })]);
  const [ours, theirs] = s.copy[0].ways;
  assert.deepEqual(ours.all_ms, [10, 12]);
  assert.equal(ours.ms.median, 11);
  assert.deepEqual(theirs.all_ms, [20]);
  assert.equal(theirs.went_wrong, 1);
  assert.equal(theirs.times_ours, 20 / 11);
  assert.equal(s.bad, 1);
  const text = words(s, {}, "x");
  assert.match(text, /1 went wrong/);
  assert.match(text, /missing: a/);
  assert.match(text, /only 2 runs/);
});

test("dir /s stands next to the same words only, and its warm-up counts in nothing", () => {
  const ask = (asked, ms, first) => ({ kind: "run", bench: "search", drive: "real", asked, sort: "common word", first, ms, refresh_ms: 0, ok: true });
  const dir = (asked, ms, warmup) => ({ kind: "run", bench: "search-dir", drive: "real", asked, warmup, ms, ok: true });
  const s = sum([ask("readme", 50, true), ask("readme", 2), ask("readme", 4), ask("e", 90), dir("readme", 9000, true), dir("readme", 6000, false)]);
  assert.equal(s.search[0].dir.ours.median, 3);
  assert.equal(s.search[0].dir.ms.median, 6000);
  assert.match(words(s, {}, "x"), /2,000 times as long/);
});

test("memory is added up look by look, and nothing is made of a figure that is missing", () => {
  const holds = (look, part, n, card) => ({ kind: "holds", bench: "memory", phase: "p", look, part, private_working_set: n, private_commit: n * 2, gpu_dedicated: card, gpu_shared: 0, ok: true });
  const [p] = sum([holds(1, "dock and desktop", 100, 5), holds(1, "files, open", 10, null), holds(1, "files, open", 10, 1), holds(1, "Windows' compositor (dwm)", 7, 1), holds(2, "dock and desktop", 104, 5), holds(2, "files, open", 10, 1), holds(2, "files, open", 10, 1)]).memory;
  assert.equal(p.together.private_working_set, 122);
  assert.equal(p.together.gpu_dedicated, 7);
  assert.equal(p.parts.find((x) => x.part === "files, open").count, 2);
  assert.equal(p.parts.find((x) => x.part === "files, open").private_working_set, 20);
});

test("a disturbed look counts in nothing", () => {
  const s = sum([{ kind: "holds", phase: "p", look: 1, part: "watchdog", private_working_set: 1, ok: false }]);
  assert.equal(s.memory, undefined);
  assert.equal(s.bad, 1);
});

const results = path.join(__dirname, "results");
for (const name of fs.readdirSync(results).filter((n) => fs.existsSync(path.join(results, n, "runs.jsonl")))) {
  const folder = path.join(results, name);
  test(`${name} says what its runs say`, () => {
    for (const [file, text] of Object.entries(files(folder))) assert.equal(fs.readFileSync(path.join(folder, file), "utf8").replace(/\r\n/g, "\n"), text, `${file}: node benchmarks/summary.js benchmarks/results/${name}`);
  });
  test(`${name} names no user, no path and no try-out`, () => {
    const all = fs.readdirSync(folder, { recursive: true }).filter((f) => fs.statSync(path.join(folder, f)).isFile()).map((f) => fs.readFileSync(path.join(folder, f), "utf8")).join("\n");
    assert.doesNotMatch(all, /[A-Za-z]:\\{1,2}(Users|Benutzer)\\{1,2}(?!Public)/i);
    assert.doesNotMatch(all, /\bS-1-5-21-/);
    assert.notEqual((read(folder).environment.asked || {}).trial_run, true);
  });
}
