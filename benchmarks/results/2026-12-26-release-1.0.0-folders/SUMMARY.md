# 2026-12-26-release-1.0.0-folders

Written by `benchmarks/summary.js` from `runs.jsonl`, where every single run is. What each figure means: [methodology](../../methodology/README.md).

## The PC

|  |  |
|---|---|
| Day | 2026-12-26 09:26 UTC |
| Processor | AMD Ryzen 7 9700X 8-Core Processor, 8 cores, 8 threads |
| Memory | 32 GiB in 2, 6000 MT/s |
| Graphics | NVIDIA GeForce RTX 5070, driver 32.0.16.3020<br>AMD Radeon(TM) Graphics, driver 32.0.21042.62 |
| Screens | 1920 x 1080 at 75 Hz, 100 % |
| Drive | MSI M450 1TB V1, NVMe, SSD, NTFS, 119 of 931 GiB free |
| Windows | 11 Core, 26H2, build 26340.10280 |
| Power | plan Balanced, mode Best performance, plugged in |
| Defender | real-time protection on |
| Built with | rustc 1.96.0 (ac68faa20 2026-05-25), GCC 16.1.0 |
| Meniscus | 1.0.0, commit `5c9d8c3c501a`, with changes that are not committed |
| Copy, ZIP, search | shipping profile: opt-level 3, fat LTO, one codegen unit |
| Folders, memory, frames | the setup of release 1.0.0, version null, SHA-256 `a3a76c4ee36c9012f9865739ee881139fc2ab46cecb692a776b3968c1ffea5e4` |

## Opening a folder

Milliseconds from asking for it, medians.

|  | asked | taken | window made | visible | answers | first of the list | names and pictures | faded in | still | Runs |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| 1,000 files, waiting | 2 | 31 | 31 | 31 | 35 | 251 | 251 | 232 | 356 | 10 |
| 1,000 files, from scratch | 2 | – | 31 | 31 | 44 | 244 | 244 | 233 | 344 | 10 |
| 1,000 files, waiting, pointer near | 2 | 31 | 31 | 46 | 65 | 116 | 229 | 248 | 469 | 10 |
| 10,000 files, waiting | 2 | 31 | 31 | 31 | 49 | 249 | 249 | 232 | 343 | 10 |
| 10,000 files, from scratch | 2 | – | 31 | 31 | 52 | 247 | 247 | 233 | 348 | 10 |
| 10,000 files, waiting, pointer near | 2 | 31 | 31 | 46 | 53 | 125 | 244 | 263 | 489 | 10 |
| 100,000 files, waiting | 2 | 31 | 31 | 31 | 70 | 297 | 297 | 240 | 384 | 10 |
| 100,000 files, from scratch | 2 | – | 31 | 31 | 56 | 292 | 292 | 233 | 383 | 10 |
| 100,000 files, waiting, pointer near | 2 | 31 | 31 | 77 | 78 | 297 | 297 | 279 | 514 | 10 |

Names and pictures, least to most:

- 1,000 files, waiting: 241 ms to 267 ms
- 1,000 files, from scratch: 231 ms to 258 ms
- 1,000 files, waiting, pointer near: 220 ms to 237 ms
- 10,000 files, waiting: 240 ms to 264 ms
- 10,000 files, from scratch: 243 ms to 264 ms
- 10,000 files, waiting, pointer near: 232 ms to 251 ms
- 100,000 files, waiting: 278 ms to 305 ms
- 100,000 files, from scratch: 276 ms to 301 ms
- 100,000 files, waiting, pointer near: 271 ms to 304 ms
