# Benchmarks

What was measured, on which PC, and what it does not say. How: [benchmarks/methodology](benchmarks/methodology/README.md). Every run:
[benchmarks/results](benchmarks/results). Yourself: [`dev\benchmark.ps1`](benchmarks/README.md#measure-it-yourself).

**[The race with RustyFiles and WinRust](#next-to-others) is of what comes after 1.0.1.** Everything else is of 1.0.0, measured on 27 December 2026 with its build from two hours before the download, which since got its 51 languages. Five runs of each, every file compared afterwards.

One PC: Ryzen 7 9700X, 32 GB, one NVMe SSD with NTFS, Windows 11 build 26340, Defender on, balanced power plan.
[All of it](benchmarks/results/2026-12-27-release-1.0.0/SUMMARY.md#the-pc).

<!-- measured: windows -->
<picture><source media="(prefers-color-scheme: dark)" srcset="media/windows-dark.svg"><img src="media/windows-light.svg" alt="Next to what Windows has, shorter is better. Copy 5,000 small files: Meniscus 0.71 s; robocopy /MT:16 1.06 s; Windows' engine 8.25 s. Copy one file of 1 GB: Meniscus 0.25 s; robocopy /MT:16 0.27 s; Windows' engine 0.31 s. Pack 5,000 files into a ZIP: Meniscus 0.17 s, 59 MB; tar 4.65 s, 54 MB; Compress-Archive 7.87 s, 54 MB. Unpack 5,000 files: Meniscus 3.03 s; tar 1.40 s; Expand-Archive 6.07 s; Windows' ZIP folder 16.8 s." width="100%"></picture>
<!-- /measured -->

<!-- measured: figures -->
| | The other | Meniscus | The other takes | Runs |
|---|--:|--:|--:|--:|
| Copy 5,000 files, Windows' engine | 8.25 s | **0.71 s** | 12× | 5 / 5 |
| Copy 5,000 files, `robocopy /MT:16` | 1.06 s | **0.71 s** | 1.5× | 5 / 5 |
| Copy 10,000 files, Windows' engine | 16.2 s | **1.45 s** | 11× | 5 / 5 |
| Copy 10,000 files, `robocopy /MT:16` | 2.10 s | **1.45 s** | 1.5× | 5 / 5 |
| Copy one file of 1 GB, Windows' engine | 0.31 s | **0.25 s** | 1.2× | 5 / 5 |
| Copy one file of 1 GB, `robocopy /MT:16` | 0.27 s | **0.25 s** | 1.1× | 5 / 5 |
| Pack 5,000 files, `Compress-Archive` (its ZIP 54 MB, ours 59 MB) | 7.87 s | **0.17 s** | 45× | 5 / 5 |
| Pack 5,000 files, `tar` (its ZIP 54 MB) | 4.65 s | **0.17 s** | 27× | 5 / 5 |
| Unpack 5,000 files, `tar` | 1.40 s | **3.03 s** | 0.5× | 5 / 5 |
| Unpack 5,000 files, `Expand-Archive` | 6.07 s | **3.03 s** | 2.0× | 5 / 5 |
| Unpack 5,000 files, Windows' ZIP folder | 16.8 s | **3.03 s** | 5.5× | 5 / 5 |
<!-- /measured -->

Medians. Runs: of the other, then of ours.

## Copying

- **Windows' engine** is `IFileOperation`, which Explorer copies with, called without a window. Explorer itself was not timed.
- **Windows' engine swings from one day to the next, ours hardly does.** With the 5,000 files it took 7.6 s, 10.4 s and now 8.3 s, and we took 0.71 s,
  0.68 s and 0.71 s. So the lead was anything from 11× to 15×: [one day before](benchmarks/results/2026-12-26-newest-copy-zip-search/SUMMARY.md),
  [hours before that](benchmarks/results/2026-12-26-next-copy-zip-search/SUMMARY.md).
- **Next to robocopy** the lead is much smaller, and that is the harder comparison: with 10,000 files of 4 KB, 1.45 s against 2.10 s.
- **Where robocopy is quicker:** 2,000 files in 1,050 folders inside one another, 0.39 s against 0.42 s, the day before. And with eight large files,
  2 GB in all, the three of them swing so much, between 0.2 and 1 s, that none is ahead.
- **One large file** is about as fast everywhere: the drive decides.

## ZIP

- **Ours is quick because it packs lightly, and on all cores.** With these files, numbered lines of text, its ZIP has 58.8 MB where `Compress-Archive`
  makes 54.1 MB: 9 % more. With files that are packed already, as photos, there is no difference.
- **At their own lightest level** the others are quicker too: `tar` takes 1.27 s and makes 59.2 MB, `Compress-Archive` 4.52 s and 63.1 MB, 7-Zip 0.41 s and
  58.5 MB. Ours: 0.17 s.
- **Unpacking many small files, `tar` is more than twice as fast as we are**, 1.40 s against 3.03 s, and 7-Zip is quicker as well, 2.46 s. Unpacking large
  ones we are: three files of 268 MB took us 0.28 s and `tar` 0.96 s, [the day before](benchmarks/results/2026-12-26-newest-copy-zip-search/SUMMARY.md).
- A ZIP that was downloaded takes us up to a quarter longer: every file out of it is marked as downloaded, as Windows does it.

## Search

- **1.2 ms against 17 s:** three words, `readme`, `invoice` and `screenshot`, in our index and with `dir /s`, which every Windows has. That is the
  comparison others make, so it is here too. But the two do not do the same: `dir` reads every folder each time, an index did so beforehand.
- **2.6 ms** is the median of 600 lookups: 30 fixed questions, twenty rounds, among 2,494,535 names, in an index that was open already. 95 % took up to
  4.2 ms, the slowest 20.5 ms.
- It is the lookup alone. It is not the time from a key to the screen.
- Opening the index took 4.4 ms. Writing it from nothing took 3.4 s, all folders of the drive read, and it is 117 MB large.

## Opening a folder

On an installed Meniscus, from asking for the folder until it is all there:

| | 1,000 files | 100,000 |
|---|--:|--:|
| The window is there and answers | 46 ms | 66 ms |
| All names and pictures | 239 ms | 264 ms |
| Nothing moves any more | 288 ms | 304 ms |

**Not our best:** [a build of the day before](benchmarks/results/2026-12-26-next-folders-memory/SUMMARY.md) had all names and pictures after 172 ms, but its
window took 232 ms to fade in. The [first 1.0.0](benchmarks/results/2026-12-26-release-1.0.0-folders/SUMMARY.md) took 251 ms, and 297 ms for 100,000 files.

## Memory

At rest, on two screens of 1920 × 1080, in MiB:

| | Private working set | Private commit | Graphics card |
|---|--:|--:|--:|
| Dock and desktop | 5.7 | 105 | 35 |
| The watchdog, and the window of files that waits | 1.0 | 10 | 0 |
| **Together** | **6.8** | **116** | **35** |
| Three windows of files as well | 10.2 | 187 | 68 |
| All of it at rest, with [Instant Replay on](benchmarks/results/2026-12-27-release-1.0.0-replay/SUMMARY.md) | 12.9 | 161 | 69 |

- **The private working set** is Task Manager's "Memory". It is so small because Meniscus hands back what it does not need whenever it rests, and it is more as
  soon as you use it. **The private commit** is what it has asked Windows for. Look at both.
- **Of the processor** it takes 0.0 % of one core at rest, and 0.3 % while Instant Replay films a screen on which nothing moves.
- **Explorer keeps running** below Meniscus, so its memory is not saved.
- What the glass moves into Windows' own compositor is not in here: that cannot be told apart from what other windows take there.

## Not measured yet

How long frames take, how soon a panel answers a key, and copies between two drives. There are parts of the runner for all three, and no
number is claimed until they have run.

## Next to others

All of them on our PC, with the same files, in turns, and every file compared afterwards. Medians of five to seven runs, after a warm-up.
[Every run, and how each of them was started](benchmarks/results/2026-12-27-side-by-side/README.md).

<!-- measured: race -->
<picture><source media="(prefers-color-scheme: dark)" srcset="media/race-dark.svg"><img src="media/race-light.svg" alt="All on the same PC, shorter is better. Open a folder of 1,000 files: Meniscus 158 ms; RustyFiles 259 ms. Open a folder of 100,000 files: Meniscus 160 ms; RustyFiles 263 ms. Copy 5,000 small files: Meniscus 755 ms; RustyFiles 783 ms; WinRust 1.52 s. Copy a project: Meniscus 495 ms; RustyFiles 572 ms; WinRust 812 ms. Pack 5,000 files into a ZIP: Meniscus 218 ms, 52 MB; RustyFiles 485 ms, 54 MB; WinRust 653 ms, 55 MB. Unpack 5,000 files: Meniscus 2.92 s; RustyFiles 3.06 s; WinRust 3.32 s." width="100%"></picture>
<!-- /measured -->

<!-- measured: raced -->
| The same work, in turns | Meniscus | RustyFiles | WinRust | robocopy, tar | 7-Zip |
|---|--:|--:|--:|--:|--:|
| Open a folder of 1,000 files | **158 ms** | 259 ms |  |  |  |
| Open a folder of 100,000 | **160 ms** | 263 ms |  |  |  |
| Open one of 1,000, the program not running yet | **160 ms** | 298 ms |  |  |  |
| Open one of 100,000, not running yet | **161 ms** | 295 ms |  |  |  |
| Copy 5,000 files | **755 ms** | 783 ms | 1.52 s | 1.10 s |  |
| Copy 10,000 files | **1.50 s** | 1.58 s | 3.07 s | 2.15 s |  |
| Copy a project of 3,080 files | **495 ms** | 572 ms | 812 ms | 517 ms |  |
| Copy 501 folders inside one another | 363 ms | 395 ms | 601 ms | **347 ms** |  |
| Pack 5,000 files | **218 ms, 52 MB** | 485 ms, 54 MB | 653 ms, 55 MB |  | 1.81 s, 53 MB |
| Pack 10,000 files | **137 ms, 15 MB** | 477 ms, 15 MB | 661 ms, 15 MB |  | 482 ms, 15 MB |
| Pack one file of 256 MB, numbered lines | **430 ms, 101 MB** | 490 ms, 104 MB |  |  |  |
| Pack one file of 256 MB, prose | **316 ms, 75 MB** | 652 ms, 73 MB |  |  |  |
| Unpack 5,000 files | 2.92 s | 3.06 s | 3.32 s | **1.31 s** | 2.35 s |
| Unpack 10,000 files | 5.03 s | 4.49 s | 5.17 s | **2.12 s** | 3.56 s |
<!-- /measured -->

- **Opening a folder** is timed on the screen: from starting the program with the folder until nine tenths of the names' letters are there as they
  stay. Meniscus fades its window in, RustyFiles leaves that to Windows, and that is most of the difference.
- **Copying and ZIP** are the engines of RustyFiles and WinRust, built from their sources and called without a window. WinRust's app was not run,
  so its folders are not here.
- **Where another is ahead:** `tar` and 7-Zip unpack many small files sooner than any of the three. RustyFiles unpacks 10,000 tiny ones a tenth sooner than we
  do, and makes a smaller ZIP of a large file of prose. robocopy is a little ahead with folders inside one another.

### What they publish themselves

They measured on their PCs, we on ours, with other files and other clocks. So this is no ranking.

<!-- measured: others -->
<picture><source media="(prefers-color-scheme: dark)" srcset="media/others-dark.svg"><img src="media/others-light.svg" alt="How many times as fast as what Windows has, each program on its own PC, longer is better. Find a file by its name: Meniscus 14,000×; WinRust 185×. Copy 5,000 small files: Meniscus 12×; WinRust 7.1×. Copy 10,000 small files: RustyFiles 17×; Meniscus 11×. Copy one large file: RustyFiles 1.3×; Meniscus 1.2×; WinRust 1.0×. Pack 5,000 files into a ZIP: WinRust 65×; Meniscus 45×. Unpack a ZIP: RustyFiles 8.2×; Meniscus 5.5×." width="100%"></picture>
<!-- /measured -->

RustyFiles copied from one drive to another, WinRust and Meniscus on one and the same.

<!-- measured: smooth -->
| At rest, each on its own PC | Meniscus, two screens | Smooth, one screen |
|---|--:|--:|
| Processor, of one core | **0.0 %** | 0.4 to 0.9 %, reading the load for its bar |
| Private memory | 116 MB, with the desktop and Files | **25 to 36 MB** |
<!-- /measured -->

Smooth has no file manager, so there is no copying, ZIP or folder to compare.

| Measured by them, on their PC | | Until when, and with what |
|---|--:|---|
| [WinRust](https://github.com/HuhDept/WinRust/blob/d1ccf226a3407f1a6f8c5e27cb175f7d9c777b5a/README.md#L308-L336) 0.8.9, copy 5,000 small files, 160 MB | 2.3 s | Windows' engine took 16.3 s there |
| WinRust, copy 1 GB | 0.60 s | Windows 0.58 s |
| WinRust, pack 5,000 files | 0.75 s | `Compress-Archive` 48.4 s. Files that shrink to 0.9 MB, ours only to 59 MB |
| WinRust, search all of C: | 45 ms | an index in memory; how many names is not said |
| WinRust, open a folder | 60 ms | until when is not said |
| WinRust, memory | 46 MB | 99 MB with its search index |
| [RustyFiles](https://github.com/gelenmedya/rustyfiles/blob/6719bdf08c334a9075b6f66750c884699fd2c145/README.md#L134-L240) 1.3.4, copy 10,000 small files | 1.0 s | between two drives; robocopy 1.0 s, Windows 17.0 s |
| [RustyFiles](https://github.com/gelenmedya/rustyfiles/blob/7cdec182fe6048b9af208c92ac8c037f2c7962b0/README.md), unpack a ZIP of 10,000 files | 3.2 s | Windows' engine 26.2 s |
| RustyFiles, copy one file of 4.3 GB | 1.53 s | between two drives; Windows 1.92 s, robocopy 1.66 s |
| RustyFiles, open a folder of 1,000 | 52 ms | until the list stands still, with version 1.1.5 in the background. On our PC the names could be read after 0.26 s |
| RustyFiles, search | 0.38 s | until the screen stops changing, with version 0.4, over 3.6 million names |
| RustyFiles, memory | 52 MB | one window, private working set |
| [Smooth](https://github.com/fursonek/smooth/blob/54532c464760170e32c128003fa35e560bff170e/README.md) 0.5, memory | 25 to 36 MB | one screen; no file manager |
| Smooth, processor at rest | 0.4 to 0.9 % of one core | with its readings of memory, processor and disks on the bar |

Read on 2026-12-26. These are their figures, not ours. WinRust calls its own figures one-off measurements that
show orders of magnitude.

What can be compared, and what cannot:

- **With care:** each program with Windows on the same PC. Copying 5,000 small files, WinRust took a seventh of Windows' time on its PC, and Meniscus a
  twelfth on ours. Both used Windows' engine, but not the same files, drives or builds.
- **Not:** the ZIPs, whose files were too different. The searches, which stop the clock at different moments. Folders, for the same
  reason. Memory, because each counts another set of parts.

### What each can do

[RustyFiles](https://github.com/gelenmedya/rustyfiles) is a file manager first, and does more there. Files is one part of a whole shell.

| | Files in Meniscus | RustyFiles |
|---|:-:|:-:|
| Tabs, two panes, preview pane | ✓ | ✓ |
| ZIP, 7z, RAR and tar open like folders | ✓ | ✓ |
| Rename many at once, undo, folder sizes | ✓ | ✓ |
| Open and Save windows of other apps | ✓ | ✓ |
| Live liquid glass that bends what is behind it | ✓ | a glass backdrop |
| The shell around it | dock, launcher, control center and more | dock, Start and desktop, partly experimental |
| Colour tags, FTP and SFTP, treemap, format conversion | – | ✓ |
| macOS and Linux | – | ✓ |
| Languages | 51 | 49 |

[Smooth](https://github.com/fursonek/smooth) is a bar, Start, Alt+Tab and quick settings, also in Rust.

| | Meniscus | Smooth |
|---|:-:|:-:|
| Bar, Start, search, Alt+Tab, quick settings | ✓ | ✓ |
| Clipboard history, screenshots you can draw on | ✓ | ✓ |
| Glass | bends what is behind it, live | live blur, coloured by the wallpaper |
| File manager, Open and Save windows of other apps | ✓ | – |
| Task manager | ✓ | – |
| Photo viewer, video player, notepad | ✓ | – |
| Instant Replay | ✓ | – |
| Weather, to-do list, timer, AI plan limits on the bar | – | ✓ |
| Screen readers | – | ✓ |
| Download | 6.2 MB setup | **3.6 MB**, one file |
| Languages | 51 | English, Polish |
