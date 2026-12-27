# 2026-12-27-release-1.0.0

Written by `benchmarks/summary.js` from `runs.jsonl`, where every single run is. What each figure means: [methodology](../../methodology/README.md).

## The PC

|  |  |
|---|---|
| Day | 2026-12-27 05:49 UTC |
| Processor | AMD Ryzen 7 9700X 8-Core Processor, 8 cores, 8 threads |
| Memory | 32 GiB in 2, 6000 MT/s |
| Graphics | NVIDIA GeForce RTX 5070, driver 32.0.16.3020<br>AMD Radeon(TM) Graphics, driver 32.0.21042.62 |
| Screens | 1920 x 1080 at 165 Hz, 100 %<br>1920 x 1080 at 75 Hz, 100 % |
| Drive | MSI M450 1TB V1, NVMe, SSD, NTFS, 88 of 931 GiB free |
| Windows | 11 Core, 26H2, build 26340.10280 |
| Power | plan Balanced, mode Best performance, plugged in |
| Defender | real-time protection on |
| Built with | rustc 1.96.0 (ac68faa20 2026-05-25), GCC 16.1.0 |
| Meniscus | 1.0.0, commit `43e7184ccfc9` |
| Copy, ZIP, search | shipping profile: opt-level 3, fat LTO, one codegen unit |
| Folders, memory, frames | the setup of release 1.0.0, version null, SHA-256 `c9610a550991f46748cbd6c1db5a3df8f75b965e6d8713acab4297d9b1803cf1` |

## Copying

### small-5000

5,000 files in 50 folders, 163,840,000 bytes.

|  | Median | Least to most | Runs | Next to ours | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 713 ms | 691 ms to 998 ms | 5 | – | 1.84 s | 9.5 |
| Windows' shell copy engine (`IFileOperation`) | 8.25 s | 8.21 s to 8.31 s | 5 | 11.6× | 7.41 s | 9.4 |
| `robocopy /E /MT:16` | 1.06 s | 1.03 s to 1.10 s | 5 | 1.49× | 2.91 s | 6.7 |

### small-10000

10,000 files in 100 folders, 40,960,000 bytes.

|  | Median | Least to most | Runs | Next to ours | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 1.45 s | 1.42 s to 1.48 s | 5 | – | 3.95 s | 12.6 |
| Windows' shell copy engine (`IFileOperation`) | 16.18 s | 16.13 s to 16.25 s | 5 | 11.2× | 14.59 s | 11.5 |
| `robocopy /E /MT:16` | 2.10 s | 2.04 s to 2.15 s | 5 | 1.45× | 5.89 s | 9.5 |

### one-large

1 file, 1,073,741,824 bytes.

|  | Median | Least to most | Runs | Next to ours | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 252 ms | 249 ms to 255 ms | 5 | – | 156 ms | 4.7 |
| Windows' shell copy engine (`IFileOperation`) | 314 ms | 309 ms to 317 ms | 5 | 1.25× | 219 ms | 6.1 |
| `robocopy /E /MT:16` | 271 ms | 265 ms to 348 ms | 5 | 1.07× | 141 ms | 3.0 |

## Packing a ZIP

### small-5000

5,000 files in 50 folders, 163,840,000 bytes.

|  | Median | Least to most | Runs | Next to ours | Size of the ZIP | Of the files | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 174 ms | 170 ms to 210 ms | 5 | – | 58,780,027 | 35.9 % | 1.23 s | 24.9 |
| Windows' `tar` | 4.65 s | 4.60 s to 4.67 s | 5 | 26.6× | 54,479,661 | 33.3 % | 4.48 s | 4.0 |
| `Compress-Archive` | 7.87 s | 7.85 s to 7.90 s | 5 | 45.1× | 54,111,527 | 33.0 % | 7.77 s | 359.2 |
| Windows' `tar`, level 1 | 1.27 s | 1.24 s to 1.28 s | 5 | 7.30× | 59,176,988 | 36.1 % | 1.25 s | 4.0 |
| `Compress-Archive`, Fastest | 4.52 s | 4.50 s to 4.57 s | 5 | 25.9× | 63,058,038 | 38.5 % | 4.59 s | 357.8 |
| 7-Zip | 1.86 s | 1.84 s to 1.87 s | 5 | 10.6× | 52,623,360 | 32.1 % | 13.22 s | 543.2 |
| 7-Zip, level 1 | 408 ms | 400 ms to 444 ms | 5 | 2.34× | 58,490,477 | 35.7 % | 2.45 s | 542.2 |

## Unpacking a ZIP

### small-5000

5,000 files in 50 folders, 163,840,000 bytes, as a ZIP 54,479,661.

|  | Median | Least to most | Runs | Next to ours | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 3.03 s | 2.54 s to 3.13 s | 5 | – | 1.97 s | 9.6 |
| **Meniscus**, a downloaded ZIP | 3.82 s | 3.50 s to 3.92 s | 5 | 1.26× | 3.58 s | 10.3 |
| Windows' `tar` | 1.40 s | 1.30 s to 1.43 s | 5 | 0.46× | 1.28 s | 4.3 |
| `Expand-Archive` | 6.07 s | 6.05 s to 6.68 s | 5 | 2.01× | 6.09 s | 150.3 |
| Windows' ZIP folder (`IFileOperation`) | 16.79 s | 16.74 s to 16.90 s | 5 | 5.55× | 15.42 s | 12.3 |
| 7-Zip | 2.46 s | 2.35 s to 2.48 s | 5 | 0.81× | 2.22 s | 6.5 |

## Search

### A drive that is made up

2,400,000 names (2,100,000 files, 300,000 folders) in an index of 91,321,708 bytes, asked 30 different questions. Every answer was compared with a plain look at all names, and was right.

|  | Median | 95 % within | 99 % within | Slowest | Times |
|---|--:|--:|--:|--:|--:|
| One lookup in the index | 2.07 ms | 5.01 ms | 5.79 ms | 6.30 ms | 600 |
| &nbsp;&nbsp;nothing | 2.06 ms | 4.94 ms | – | 5.08 ms | 60 |
| &nbsp;&nbsp;mistake | 2.23 ms | 5.87 ms | – | 6.30 ms | 60 |
| &nbsp;&nbsp;several words | 4.06 ms | 4.73 ms | 5.16 ms | 5.57 ms | 100 |
| &nbsp;&nbsp;three letters | 1.71 ms | 1.98 ms | – | 2.33 ms | 40 |
| &nbsp;&nbsp;two letters | 1.86 ms | 2.07 ms | – | 2.22 ms | 40 |
| &nbsp;&nbsp;rare word | 2.08 ms | 2.33 ms | – | 2.38 ms | 40 |
| &nbsp;&nbsp;less common word | 1.51 ms | 1.87 ms | – | 2.22 ms | 60 |
| &nbsp;&nbsp;common word | 1.62 ms | 1.86 ms | – | 2.00 ms | 80 |
| &nbsp;&nbsp;one letter | 4.84 ms | 5.11 ms | – | 5.22 ms | 40 |
| &nbsp;&nbsp;ending | 2.37 ms | 3.14 ms | – | 3.76 ms | 60 |
| &nbsp;&nbsp;whole name | 2.22 ms | 2.54 ms | – | 2.62 ms | 20 |
| Seeing first what changed on the drive | 0.00 ms | 0.00 ms | 0.00 ms | 0.00 ms | 600 |
| The first time each question is asked | 2.07 ms | 5.84 ms | – | 6.54 ms | 30 |
| Opening the index, first | 3.20 ms | – | – | 3.20 ms | 1 |
| Opening it again | 2.21 ms | – | – | 2.24 ms | 10 |

### The drives of this PC

2,494,535 names (2,221,075 files, 273,460 folders) in an index of 117,073,012 bytes, asked 30 different questions.

|  | Median | 95 % within | 99 % within | Slowest | Times |
|---|--:|--:|--:|--:|--:|
| One lookup in the index | 2.58 ms | 4.17 ms | 4.58 ms | 20.5 ms | 600 |
| &nbsp;&nbsp;nothing | 2.69 ms | 3.80 ms | – | 4.29 ms | 60 |
| &nbsp;&nbsp;mistake | 3.38 ms | 4.54 ms | – | 5.50 ms | 60 |
| &nbsp;&nbsp;several words | 3.43 ms | 4.22 ms | 4.88 ms | 5.02 ms | 100 |
| &nbsp;&nbsp;three letters | 1.60 ms | 1.85 ms | – | 2.37 ms | 40 |
| &nbsp;&nbsp;two letters | 1.93 ms | 2.35 ms | – | 2.81 ms | 40 |
| &nbsp;&nbsp;rare word | 2.92 ms | 3.18 ms | – | 3.51 ms | 40 |
| &nbsp;&nbsp;less common word | 1.12 ms | 1.48 ms | – | 1.63 ms | 60 |
| &nbsp;&nbsp;common word | 1.38 ms | 1.77 ms | – | 1.87 ms | 80 |
| &nbsp;&nbsp;one letter | 3.24 ms | 4.12 ms | – | 20.5 ms | 40 |
| &nbsp;&nbsp;ending | 1.89 ms | 2.53 ms | – | 2.84 ms | 60 |
| &nbsp;&nbsp;whole name | 2.79 ms | 2.88 ms | – | 3.04 ms | 20 |
| Seeing first what changed on the drive | 0.04 ms | 0.07 ms | 0.08 ms | 0.10 ms | 600 |
| The first time each question is asked | 2.67 ms | 4.88 ms | – | 8.25 ms | 30 |
| Opening the index, first | 4.40 ms | – | – | 4.40 ms | 1 |
| Writing it, all folders read | 3.38 s | – | – | 4.82 s | 5 |

The words `readme`, `invoice`, `screenshot` by themselves: 1.16 ms in the index, 17.04 s with `dir /s` (17.00 s to 17.25 s, 6 runs), which reads every folder each time: 14,647 times as long.

## Opening a folder

Milliseconds from asking for it, medians.

|  | asked | taken | window made | visible | answers | first of the list | names and pictures | faded in | still | Runs |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| 1,000 files, waiting | 2 | 17 | 20 | 31 | 46 | 99 | 239 | 46 | 288 | 5 |
| 1,000 files, from scratch | 2 | – | 20 | 39 | 54 | 113 | 252 | 54 | 294 | 5 |
| 1,000 files, waiting, pointer near | 2 | 17 | 17 | 29 | 43 | 101 | 242 | 43 | 283 | 5 |
| 100,000 files, waiting | 2 | 17 | 19 | 50 | 66 | 127 | 264 | 66 | 304 | 5 |
| 100,000 files, from scratch | 2 | – | 20 | 53 | 75 | 130 | 263 | 75 | 312 | 5 |
| 100,000 files, waiting, pointer near | 2 | 17 | 17 | 69 | 85 | 147 | 283 | 85 | 504 | 5 |

Names and pictures, least to most:

- 1,000 files, waiting: 236 ms to 246 ms
- 1,000 files, from scratch: 248 ms to 272 ms
- 1,000 files, waiting, pointer near: 232 ms to 242 ms
- 100,000 files, waiting: 259 ms to 267 ms
- 100,000 files, from scratch: 263 ms to 264 ms
- 100,000 files, waiting, pointer near: 282 ms to 288 ms

## Memory

MiB, medians of the looks. Meniscus hands memory back that it does not need right now, so its private working set is small at rest; private commit is what it has asked Windows for.

### As it was found

|  | Private working set | Private commit | Graphics card | Shared with the card | Processor, of one core | Card in use |
|---|--:|--:|--:|--:|--:|--:|
| watchdog | 0.7 | 4.4 | 0.0 | 0.0 | 0.00 % | 0.00 % |
| dock and desktop | 5.7 | 105.3 | 35.4 | 7.1 | 0.00 % | 0.00 % |
| files, waiting | 0.3 | 5.9 | 0.0 | 0.0 | 0.00 % | 0.00 % |
| Windows' compositor (dwm) | 45.3 | 210.7 | 2574.8 | 17.8 | – | – |
| **Meniscus together** | 6.8 | 115.7 | 35.4 | 7.1 | 0.00 % | 0.00 % |

### Three windows of files open

|  | Private working set | Private commit | Graphics card | Shared with the card | Processor, of one core | Card in use |
|---|--:|--:|--:|--:|--:|--:|
| watchdog | 0.7 | 4.4 | 0.0 | 0.0 | 0.00 % | 0.00 % |
| dock and desktop | 7.4 | 105.3 | 35.4 | 6.7 | 0.00 % | 0.00 % |
| files, open | 1.7 | 71.7 | 32.4 | 2.2 | 0.00 % | 0.00 % |
| files, waiting | 0.3 | 5.9 | 0.0 | 0.0 | 0.00 % | 0.00 % |
| Windows' compositor (dwm) | 45.4 | 210.9 | 2597.3 | 17.6 | – | – |
| **Meniscus together** | 10.2 | 187.3 | 67.8 | 8.9 | 0.00 % | 0.00 % |
