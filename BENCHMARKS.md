# Benchmarks

What was measured, on which PC, and what it does not say. How: [benchmarks/methodology](benchmarks/methodology/README.md). Every run:
[benchmarks/results](benchmarks/results). Yourself: [`dev\benchmark.ps1`](benchmarks/README.md#measure-it-yourself).

> **These figures are of the newest code here, not of the 1.0.0 you download.** It is built as a release is. Every program ran equally often, ten
> times for copying and five for ZIP, and every file was compared afterwards. [Folders and memory](benchmarks/results/2026-12-26-next-folders-memory/SUMMARY.md)
> were measured a few hours before the rest.

One PC: Ryzen 7 9700X, 32 GB, one NVMe SSD with NTFS, Windows 11 build 26340, Defender on, balanced power plan.
[All of it](benchmarks/results/2026-12-26-newest-copy-zip-search/SUMMARY.md#the-pc).

<!-- measured: windows -->
<img src="media/windows.svg" alt="Next to Windows. Copy 5,000 files of 32 KB: Windows' engine 10.4 s; robocopy /MT:16 1.05 s; Meniscus 0.68 s. Copy 10,000 files of 4 KB: Windows' engine 20.7 s; robocopy /MT:16 2.07 s; Meniscus 1.41 s. Pack 5,000 files into a ZIP: Compress-Archive 7.56 s, 54 MB; tar 4.53 s, 54 MB; Meniscus 0.15 s, 82 MB. Unpack 5,000 files: Windows' ZIP folder 21.0 s; Expand-Archive 5.74 s; tar 1.27 s; Meniscus 2.91 s." width="100%">
<!-- /measured -->

<!-- measured: figures -->
| | The other | Meniscus | The other takes | Runs |
|---|--:|--:|--:|--:|
| Copy 5,000 files, Windows' engine | 10.4 s | **0.68 s** | 15× | 10 / 10 |
| Copy 5,000 files, `robocopy /MT:16` | 1.05 s | **0.68 s** | 1.5× | 10 / 10 |
| Copy 10,000 files, Windows' engine | 20.7 s | **1.41 s** | 15× | 10 / 10 |
| Copy 10,000 files, `robocopy /MT:16` | 2.07 s | **1.41 s** | 1.5× | 10 / 10 |
| Copy one file of 1 GB, Windows' engine | 0.32 s | **0.24 s** | 1.3× | 10 / 10 |
| Copy one file of 1 GB, `robocopy /MT:16` | 0.27 s | **0.24 s** | 1.1× | 10 / 10 |
| Pack 5,000 files, `Compress-Archive` (its ZIP 54 MB, ours 82 MB) | 7.56 s | **0.15 s** | 52× | 5 / 5 |
| Pack 5,000 files, `tar` (its ZIP 54 MB) | 4.53 s | **0.15 s** | 31× | 5 / 5 |
| Unpack 5,000 files, `tar` | 1.27 s | **2.91 s** | 0.4× | 5 / 5 |
| Unpack 5,000 files, `Expand-Archive` | 5.74 s | **2.91 s** | 2.0× | 5 / 5 |
| Unpack 5,000 files, Windows' ZIP folder | 21.0 s | **2.91 s** | 7.2× | 5 / 5 |
<!-- /measured -->

Medians. Runs: of the other, then of ours.

## Copying

- **Windows' engine** is `IFileOperation`, which Explorer copies with, called without a window. Explorer itself was not timed.
- **Windows' engine swings from one day to the next, ours hardly does.** The same measurement [some hours earlier](benchmarks/results/2026-12-26-next-copy-zip-search/SUMMARY.md)
  had it at 7.6 s for the 5,000 files instead of 10.4 s, and us at 0.71 s: 11× instead of 15×.
- **Next to robocopy** the lead is much smaller, and that is the harder comparison: with 10,000 files of 4 KB, 1.41 s against 2.07 s.
- **Where robocopy is quicker:** 2,000 files in 1,050 folders inside one another, 0.39 s against 0.42 s. And with eight large files,
  2 GB in all, the three of them swing so much, between 0.2 and 1 s, that none is ahead.
- **One large file** is about as fast everywhere: the drive decides.

## ZIP

- **Ours is quick because it packs lightly.** It always uses the lightest level of Deflate, on all cores. With these files, numbered lines of
  text, its ZIP has 82 MB where `Compress-Archive` makes 54 MB: 52 % more. With files that are packed already, as photos, there is no
  difference.
- **At their own lightest level** the others are quicker too: `tar` takes 1.25 s and makes 59 MB, `Compress-Archive` 4.38 s and 63 MB. Ours: 0.15 s.
- **Unpacking many small files, `tar` is more than twice as fast as we are**, 1.27 s against 2.91 s. Unpacking large ones we are: three files of
  268 MB take us 0.28 s and `tar` 0.96 s.
- A ZIP that was downloaded takes us up to a quarter longer: every file out of it is marked as downloaded, as Windows does it.

## Search

- **2.6 ms** is the median of 600 lookups: 30 fixed questions, twenty rounds, in an index of 2,470,873 names that was open already.
- **95 % took up to 4.0 ms, the slowest 4.6 ms.** The older measurement here asked 15 other questions, easier ones: a median of 1.4 ms, and 7.9 ms
  for the slowest.
- It is the lookup alone, together with seeing what changed on the drive. It is not the time from a key to the screen.
- Opening the index took 11 ms. Writing it from nothing took 2.8 s, all folders of the drive read, and it is 117 MB large.
- [Measured apart](benchmarks/results/2026-12-26-newest-search/SUMMARY.md) from copying and ZIP, minutes later. In the first run the search saw 1.1 million
  names only: it was started from an app that Windows shows an AppData of its own.

## Opening a folder

On an installed Meniscus, from asking for the folder until its names and pictures are all there. Ten runs each:

| | 1,000 files | 10,000 | 100,000 |
|---|--:|--:|--:|
| Release 1.0.0 | 251 ms | 249 ms | 297 ms |
| The newest code | **172 ms** | **176 ms** | **171 ms** |

The window itself is there after 31 ms, but is still fading in and has no names yet. These figures cannot be put next to the ones that stood here
before, which stopped at nine tenths of the names. [Before](benchmarks/results/2026-12-26-release-1.0.0-folders/SUMMARY.md),
[after](benchmarks/results/2026-12-26-next-folders-memory/SUMMARY.md).

## Memory

At rest, on one screen of 1920 × 1080, in MiB:

| | Private working set | Private commit | Graphics card |
|---|--:|--:|--:|
| Dock and desktop | 1.0 | 105 | 45 |
| The watchdog, and the window of files that waits | 1.3 | 11 | 0 |
| Instant Replay, if it is on | 12.6 | 103 | 51 |

- **Go by the private commit.** That is what Meniscus has asked Windows for. The private working set is Task Manager's "Memory", and so small
  because Meniscus hands back what it does not need whenever it rests. It is more as soon as you use it.
- Instant Replay films in the dock since then, which should take about 20 MiB off the card. That is not measured on a running shell yet.
- What the glass moves into Windows' own compositor is not in here: that cannot be told apart from what other windows take there.

## Not measured yet

How long frames take, how soon a panel answers a key, what the processor does at rest, and copies between two drives. There are parts of
the runner for all four, and no number is claimed until they have run.

## Next to others

They measured on their PCs, we on ours, with other files and other clocks. So this is no ranking.

<!-- measured: winrust -->
<img src="media/winrust.svg" alt="Next to WinRust, on two different PCs. Copy 5,000 small files, 160 MB: on their PC Windows 16.3 s, WinRust 2.30 s; on ours Windows 10.4 s, Meniscus 0.68 s. Copy one file of 1 GB: on their PC Windows 0.58 s, WinRust 0.60 s; on ours Windows 0.32 s, Meniscus 0.24 s." width="100%">
<!-- /measured -->

| Measured by them, on their PC | | Until when, and with what |
|---|--:|---|
| [WinRust](https://github.com/HuhDept/WinRust/blob/d1ccf226a3407f1a6f8c5e27cb175f7d9c777b5a/README.md#L308-L336) 0.8.9, copy 5,000 small files, 160 MB | 2.3 s | Windows' engine took 16.3 s there |
| WinRust, copy 1 GB | 0.60 s | Windows 0.58 s |
| WinRust, pack 5,000 files | 0.75 s | `Compress-Archive` 48.4 s. Files that shrink to 0.9 MB, ours only to 88 MB |
| WinRust, search all of C: | 45 ms | an index in memory; how many names is not said |
| WinRust, open a folder | 60 ms | until when is not said |
| WinRust, memory | 46 MB | 99 MB with its search index |
| [RustyFiles](https://github.com/gelenmedya/rustyfiles/blob/6719bdf08c334a9075b6f66750c884699fd2c145/README.md#L134-L240) 1.3.4, copy 10,000 small files | 1.0 s | between two drives; robocopy 1.0 s, Windows 17.0 s |
| RustyFiles, open a folder of 1,000 | 52 ms | until the list stands still, with version 1.1.5 in the background |
| RustyFiles, search | 0.38 s | until the screen stops changing, with version 0.4, over 3.6 million names |
| RustyFiles, memory | 52 MB | one window, private working set |
| [Smooth](https://github.com/fursonek/smooth/blob/54532c464760170e32c128003fa35e560bff170e/README.md) 0.5, memory | 25 to 36 MB | one screen; no file manager |

Read on 2026-12-26. We ran none of these programs, so none of it is confirmed by us. WinRust calls its own figures one-off measurements that
show orders of magnitude.

What can be compared, and what cannot:

- **With care:** each program with Windows on the same PC. Copying 5,000 small files, WinRust took a seventh of Windows' time on its PC, and Meniscus a
  fifteenth on ours. Both used Windows' engine, but not the same files, drives or builds.
- **Not:** the ZIPs, whose files were too different. The searches, which stop the clock at different moments. Folders, for the same
  reason. Memory, because each counts another set of parts.
