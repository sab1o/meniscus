# Side by side

Meniscus, RustyFiles and WinRust on one PC, 27 December 2026. The PC is that of [the other results](../2026-12-27-release-1.0.0/SUMMARY.md#the-pc),
with Defender on.

| | What was run |
|---|---|
| Meniscus | 1.0.2, built as a release is a few hours before it |
| [RustyFiles](https://github.com/gelenmedya/rustyfiles) | folders: the 1.3.4 that can be downloaded. Copying and ZIP: its own code of revision `f93bce69`, called without a window |
| [WinRust](https://github.com/HuhDept/WinRust) | copying and ZIP: its own code of revision `9f0f3f6e`, called without a window. Its app was not run |
| robocopy, tar | those of Windows. robocopy with `/MT:16` |
| 7-Zip | the installed one, as it comes: `a -tzip` and `x` |

## engines.jsonl

One line for each run of copying, packing and unpacking. They take turns, and each round begins with another. Round 0 is a warm-up and does not
count. After every run each file is compared by its SHA-256. Times are in ms, sizes in bytes.

| Set | |
|---|---|
| small-5000 | 5,000 files of 32 KB, 160 MB |
| small-10000 | 10,000 files of 4 KB |
| project | 3,080 files in 622 folders, 19 MB: a program's source |
| deep | 2,000 files in 501 folders inside one another, 18 MB |
| large-lines, large-prose | one text file each of 256 MB: numbered lines, and prose |

RustyFiles, WinRust and we tell the time of the work alone. robocopy, tar and 7-Zip are timed with their start, some hundredths of a second.

## folders.jsonl

Opening a folder of empty files, each program with a window of its own. Zero is just before the program is started with the folder. The same
look at the screen is used for both, every 6 ms: `names` is when nine tenths of the letters in the middle of the window are there as they stay,
`still` when nothing changes any more.

- **warm:** both run already and have a window waiting, as each does by itself.
- **scratch:** neither runs.

RustyFiles had a settings folder of its own, without its update check, its dock and its tips. It showed its list, we our icons: each as it
comes.
