# Benchmarks

What was measured is told in [BENCHMARKS.md](../BENCHMARKS.md). Here is everything behind it.

| Part | What it is |
|---|---|
| [methodology/](methodology/README.md) | how each part is measured, and what its figures do not say |
| [results/](results) | every run of every measurement that is shown, with a summary each |
| `summary.js` | sums a measurement up: `node benchmarks/summary.js benchmarks/results/<name>` |
| `summary.test.js` | checks that: `node --test benchmarks/summary.test.js` |
| `shown.json` | which measurement the README and the charts show |
| `others.json` | what others publish about their own programs, with the exact page |

## Measure it yourself

You need what [building](../CONTRIBUTING.md#what-you-need) needs, Node, 8 GB of free space, and a PC that you leave alone meanwhile. In
Windows PowerShell:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File dev\benchmark.ps1 -Quick
```

says in a few minutes whether everything works. Its numbers are no result. Then:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File dev\benchmark.ps1 -AppIs "the setup of release 1.0.0"
```

`-Only copy,search` measures some parts. `-All` also restarts Meniscus, runs Instant Replay for a minute and presses a few keys.
`-OtherDrive D:` copies to a second drive too.

It works in temporary folders that it makes and takes away. It changes no setting, and leaves your files, the Recycle Bin, the
clipboard and Defender alone. What comes out is in `target\benchmark`: every run, the PC it ran on without its name or yours, and a
summary.

## Show a new measurement

1. Read its `SUMMARY.md`. If something went wrong, find out why first.
2. Copy its folder to `benchmarks/results/`.
3. Put its name into `shown.json`, then `node dev/charts.js`. That writes the charts and the figures in the README and in BENCHMARKS.md.
