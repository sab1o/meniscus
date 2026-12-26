# 2026-12-26-developer-build

Written by `benchmarks/summary.js` from `runs.jsonl`, where every single run is. What each figure means: [methodology](../../methodology/README.md).

An older measurement, kept because the README stood on it. It was made by hand with the scripts and tests of that day, before `dev/benchmark.ps1`: three or five runs each, in one case one, no warm-up, and nobody compared what came out byte for byte. Each number is taken from the text files in `raw`; which one stands in `runs.jsonl`. Copying, ZIP and search ran in the quick developer build, not in the one people download. The copier got faster in the course of that evening: the slower runs from before are in `raw` only.

## The PC

|  |  |
|---|---|
| Day | 2026-12-26 03:00 to 04:56 UTC |
| Processor | AMD Ryzen 7 9700X, 8 cores, 8 threads |
| Memory | 32 GiB in 2, 6000 MT/s |
| Graphics | NVIDIA GeForce RTX 5070, driver 32.0.16.3020<br>AMD Radeon Graphics, driver 32.0.21042.62 |
| Screens | 1920 x 1080 at 165 Hz, 100 %<br>1920 x 1080, 100 % |
| Drive | MSI M450 1 TB, NVMe, SSD, NTFS, 126 of 931 GiB free |
| Windows | 11 Home, 26H2, build 26340.10280 |
| Power | plan Balanced |
| Defender | real-time protection on |
| Built with | rustc 1.96.0 (ac68faa20 2026-05-25), GCC 16.1.0 |
| Meniscus | 1.0.0 |
| Copy, ZIP, search | quick developer build: opt-level 2, no LTO, 16 codegen units |
| Folders, memory, frames | the installed Meniscus of that evening, version 1.0.0 |

## Copying

### small-5000

5,000 files in 50 folders, their exact size was not kept.

|  | Median | Least to most | Runs | Next to ours |
|---|--:|--:|--:|--:|
| **Meniscus** | 688 ms | 668 ms to 763 ms | 6 | – |
| Windows' shell copy engine (`IFileOperation`) | 10.57 s | 10.50 s to 11.49 s | 6 | 15.4× |

### small-10000

10,000 files in 100 folders, their exact size was not kept.

|  | Median | Least to most | Runs | Next to ours |
|---|--:|--:|--:|--:|
| **Meniscus** (only 3 runs) | 1.42 s | 1.40 s to 1.50 s | 3 | – |
| `robocopy /E /MT:16` (only 3 runs) | 2.07 s | 2.03 s to 2.13 s | 3 | 1.46× |

### one-large

1 file, 1,073,741,824 bytes.

|  | Median | Least to most | Runs | Next to ours |
|---|--:|--:|--:|--:|
| **Meniscus** | 237 ms | 233 ms to 239 ms | 6 | – |
| Windows' shell copy engine (`IFileOperation`) | 260 ms | 255 ms to 393 ms | 6 | 1.10× |

## Packing a ZIP

### small-5000

5,000 files in 50 folders, their exact size was not kept.

|  | Median | Least to most | Runs | Next to ours | Size of the ZIP |
|---|--:|--:|--:|--:|--:|
| **Meniscus** | 140 ms | 138 ms to 144 ms | 5 | – | 88,080,527 |
| Windows' `tar` (only 1 run) | 4.48 s | 4.48 s to 4.48 s | 1 | 32.0× | 58,670,420 |
| `Compress-Archive` (only 1 run) | 7.58 s | 7.58 s to 7.58 s | 1 | 54.1× | 58,302,796 |

## Unpacking a ZIP

### small-5000

5,000 files in 50 folders, their exact size was not kept.

|  | Median | Least to most | Runs | Next to ours |
|---|--:|--:|--:|--:|
| **Meniscus** | 3.04 s | 2.79 s to 3.44 s | 5 | – |
| **Meniscus**, a downloaded ZIP | 4.01 s | 3.90 s to 4.11 s | 5 | 1.32× |
| Windows' `tar` | 2.65 s | 1.34 s to 2.97 s | 5 | 0.87× |
| `Expand-Archive` | 6.09 s | 6.03 s to 6.55 s | 5 | 2.00× |
| Windows' ZIP folder (`IFileOperation`) | 21.83 s | 21.55 s to 24.25 s | 5 | 7.18× |

## Search

### The drives of this PC

2,429,908 names in an index of 115,168,436 bytes, asked 15 different questions.

|  | Median | 95 % within | 99 % within | Slowest | Times |
|---|--:|--:|--:|--:|--:|
| One lookup, with seeing first what changed | 1.40 ms | 7.40 ms | – | 7.90 ms | 60 |
| Opening the index, first | 4.75 ms | – | – | 4.75 ms | 1 |
| Writing it, all folders read | 578 ms | – | – | 903 ms | 3 |

Of the lookups only these three figures were kept, not every single one.

## Opening a folder

Milliseconds from asking for it, medians.

|  | names and pictures | Runs |
|---|--:|--:|
| 1,000 files, waiting, pointer near | 113 | 6 |
| 10,000 files, waiting, pointer near | 120 | 6 |
| 100,000 files, waiting, pointer near | 300 | 6 |
| 1,000 files, waiting | 240 | 6 |
| 10,000 files, waiting | 240 | 6 |
| 100,000 files, waiting | 282 | 6 |

Names and pictures, least to most:

- 1,000 files, waiting, pointer near: 108 ms to 116 ms
- 10,000 files, waiting, pointer near: 115 ms to 125 ms
- 100,000 files, waiting, pointer near: 286 ms to 314 ms
- 1,000 files, waiting: 234 ms to 251 ms
- 10,000 files, waiting: 34.0 ms to 246 ms
- 100,000 files, waiting: 34.0 ms to 300 ms
