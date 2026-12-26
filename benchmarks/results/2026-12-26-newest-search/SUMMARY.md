# 2026-12-26-newest-search

Written by `benchmarks/summary.js` from `runs.jsonl`, where every single run is. What each figure means: [methodology](../../methodology/README.md).

## The PC

|  |  |
|---|---|
| Day | 2026-12-26 18:28 UTC |
| Processor | AMD Ryzen 7 9700X 8-Core Processor, 8 cores, 8 threads |
| Memory | 32 GiB in 2, 6000 MT/s |
| Graphics | NVIDIA GeForce RTX 5070, driver 32.0.16.3020<br>AMD Radeon(TM) Graphics, driver 32.0.21042.62 |
| Screens | 1920 x 1080 at 165 Hz, 100 %<br>1920 x 1080 at 75 Hz, 100 % |
| Drive | MSI M450 1TB V1, NVMe, SSD, NTFS, 110 of 931 GiB free |
| Windows | 11 Core, 26H2, build 26340.10280 |
| Power | plan Balanced, mode Best performance, plugged in |
| Defender | real-time protection on |
| Built with | rustc 1.96.0 (ac68faa20 2026-05-25), GCC 16.1.0 |
| Meniscus | 1.0.0, commit `74fd7abf3e35` |
| Copy, ZIP, search | shipping profile: opt-level 3, fat LTO, one codegen unit |

## Search

### A drive that is made up

2,400,000 names (2,100,000 files, 300,000 folders) in an index of 91,321,708 bytes, asked 30 different questions. Every answer was compared with a plain look at all names, and was right.

|  | Median | 95 % within | 99 % within | Slowest | Times |
|---|--:|--:|--:|--:|--:|
| One lookup in the index | 2.25 ms | 5.58 ms | 6.40 ms | 7.08 ms | 600 |
| &nbsp;&nbsp;nothing | 2.27 ms | 5.61 ms | – | 6.27 ms | 60 |
| &nbsp;&nbsp;mistake | 2.41 ms | 6.69 ms | – | 7.08 ms | 60 |
| &nbsp;&nbsp;several words | 4.28 ms | 5.51 ms | 5.81 ms | 6.00 ms | 100 |
| &nbsp;&nbsp;three letters | 1.85 ms | 2.34 ms | – | 2.82 ms | 40 |
| &nbsp;&nbsp;two letters | 1.97 ms | 2.27 ms | – | 2.50 ms | 40 |
| &nbsp;&nbsp;rare word | 2.24 ms | 2.76 ms | – | 3.37 ms | 40 |
| &nbsp;&nbsp;less common word | 1.58 ms | 2.11 ms | – | 2.25 ms | 60 |
| &nbsp;&nbsp;common word | 1.80 ms | 2.22 ms | – | 2.31 ms | 80 |
| &nbsp;&nbsp;one letter | 4.81 ms | 5.77 ms | – | 6.40 ms | 40 |
| &nbsp;&nbsp;ending | 2.43 ms | 3.20 ms | – | 3.50 ms | 60 |
| &nbsp;&nbsp;whole name | 2.31 ms | 2.61 ms | – | 2.80 ms | 20 |
| Seeing first what changed on the drive | 0.00 ms | 0.00 ms | 0.00 ms | 0.01 ms | 600 |
| The first time each question is asked | 2.20 ms | 6.22 ms | – | 6.26 ms | 30 |
| Opening the index, first | 3.22 ms | – | – | 3.22 ms | 1 |
| Opening it again | 2.24 ms | – | – | 2.52 ms | 10 |

### The drives of this PC

2,470,873 names (2,199,616 files, 271,257 folders) in an index of 116,561,136 bytes, asked 30 different questions.

|  | Median | 95 % within | 99 % within | Slowest | Times |
|---|--:|--:|--:|--:|--:|
| One lookup in the index | 2.62 ms | 3.99 ms | 4.52 ms | 4.62 ms | 600 |
| &nbsp;&nbsp;nothing | 2.72 ms | 3.77 ms | – | 3.88 ms | 60 |
| &nbsp;&nbsp;mistake | 3.38 ms | 4.55 ms | – | 4.62 ms | 60 |
| &nbsp;&nbsp;several words | 3.41 ms | 3.99 ms | 4.45 ms | 4.54 ms | 100 |
| &nbsp;&nbsp;three letters | 1.58 ms | 1.83 ms | – | 2.26 ms | 40 |
| &nbsp;&nbsp;two letters | 2.06 ms | 2.38 ms | – | 2.72 ms | 40 |
| &nbsp;&nbsp;rare word | 2.86 ms | 3.17 ms | – | 3.40 ms | 40 |
| &nbsp;&nbsp;less common word | 1.12 ms | 1.44 ms | – | 1.60 ms | 60 |
| &nbsp;&nbsp;common word | 1.39 ms | 1.84 ms | – | 2.04 ms | 80 |
| &nbsp;&nbsp;one letter | 3.39 ms | 4.11 ms | – | 4.53 ms | 40 |
| &nbsp;&nbsp;ending | 1.88 ms | 2.74 ms | – | 2.95 ms | 60 |
| &nbsp;&nbsp;whole name | 2.72 ms | 3.04 ms | – | 3.29 ms | 20 |
| Seeing first what changed on the drive | 0.04 ms | 0.08 ms | 0.09 ms | 0.32 ms | 600 |
| The first time each question is asked | 2.78 ms | 4.65 ms | – | 8.53 ms | 30 |
| Opening the index, first | 11.0 ms | – | – | 11.0 ms | 1 |
| Writing it, all folders read | 2.83 s | – | – | 3.25 s | 5 |
