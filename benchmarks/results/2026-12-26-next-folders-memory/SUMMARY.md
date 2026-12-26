# 2026-12-26-next-folders-memory

Written by `benchmarks/summary.js` from `runs.jsonl`, where every single run is. What each figure means: [methodology](../../methodology/README.md).

## The PC

|  |  |
|---|---|
| Day | 2026-12-26 09:50 UTC |
| Processor | AMD Ryzen 7 9700X 8-Core Processor, 8 cores, 8 threads |
| Memory | 32 GiB in 2, 6000 MT/s |
| Graphics | NVIDIA GeForce RTX 5070, driver 32.0.16.3020<br>AMD Radeon(TM) Graphics, driver 32.0.21042.62 |
| Screens | 1920 x 1080 at 75 Hz, 100 % |
| Drive | MSI M450 1TB V1, NVMe, SSD, NTFS, 119 of 931 GiB free |
| Windows | 11 Core, 26H2, build 26340.10280 |
| Power | plan Balanced, mode Best performance, plugged in |
| Defender | real-time protection on |
| Built with | rustc 1.96.0 (ac68faa20 2026-05-25), GCC 16.1.0 |
| Meniscus | 1.0.0, commit `066507aa0d61`, with changes that are not committed |
| Copy, ZIP, search | shipping profile: opt-level 3, fat LTO, one codegen unit |
| Folders, memory, frames | a setup of its own, built as a release is, version null, SHA-256 `13c8e00f7731370f02760e9d5e36bb679426fda6517ef9edf7592087da27e1ba` |

## Opening a folder

Milliseconds from asking for it, medians.

|  | asked | taken | window made | visible | answers | first of the list | names and pictures | faded in | still | Runs |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| 1,000 files, waiting | 2 | 31 | 31 | 31 | 39 | 79 | 172 | 232 | 345 | 10 |
| 1,000 files, from scratch | 2 | – | 31 | 31 | 47 | 84 | 176 | 232 | 347 | 10 |
| 1,000 files, waiting, pointer near | 2 | 31 | 31 | 46 | 48 | 95 | 199 | 247 | 231 | 10 |
| 10,000 files, waiting | 2 | 31 | 31 | 31 | 45 | 77 | 176 | 218 | 356 | 10 |
| 10,000 files, from scratch | 2 | – | 31 | 31 | 47 | 83 | 190 | 240 | 349 | 10 |
| 10,000 files, waiting, pointer near | 2 | 31 | 31 | 46 | 48 | 99 | 200 | 248 | 232 | 10 |
| 100,000 files, waiting | 2 | 31 | 31 | 31 | 69 | 109 | 171 | 233 | 349 | 10 |
| 100,000 files, from scratch | 2 | – | 31 | 31 | 57 | 115 | 172 | 232 | 346 | 10 |
| 100,000 files, waiting, pointer near | 2 | 31 | 31 | 77 | 79 | 149 | 269 | 278 | 513 | 10 |

Names and pictures, least to most:

- 1,000 files, waiting: 165 ms to 214 ms
- 1,000 files, from scratch: 163 ms to 229 ms
- 1,000 files, waiting, pointer near: 184 ms to 209 ms
- 10,000 files, waiting: 169 ms to 229 ms
- 10,000 files, from scratch: 166 ms to 230 ms
- 10,000 files, waiting, pointer near: 189 ms to 211 ms
- 100,000 files, waiting: 162 ms to 227 ms
- 100,000 files, from scratch: 161 ms to 228 ms
- 100,000 files, waiting, pointer near: 252 ms to 285 ms

## Memory

MiB, medians of the looks. Meniscus hands memory back that it does not need right now, so its private working set is small at rest; private commit is what it has asked Windows for.

### As it was found

|  | Private working set | Private commit | Graphics card | Shared with the card | Processor, of one core | Card in use |
|---|--:|--:|--:|--:|--:|--:|
| watchdog | 0.9 | 4.7 | 0.0 | 0.0 | 0.00 % | 0.00 % |
| dock and desktop | 1.0 | 105.1 | 44.8 | 1.4 | 0.14 % | 0.00 % |
| replay | 12.6 | 103.3 | 51.0 | 10.4 | 0.14 % | 0.00 % |
| files, waiting | 0.4 | 6.3 | 0.0 | 0.0 | 0.00 % | 0.00 % |
| Windows' compositor (dwm) | 69.8 | 263.1 | 1720.8 | 7.4 | – | – |
| **Meniscus together** | 14.9 | 219.4 | 95.8 | 11.9 | 0.14 % | 0.00 % |

### Three windows of files open

|  | Private working set | Private commit | Graphics card | Shared with the card | Processor, of one core | Card in use |
|---|--:|--:|--:|--:|--:|--:|
| watchdog | 0.9 | 4.8 | 0.0 | 0.0 | 0.00 % | 0.00 % |
| dock and desktop | 6.8 | 104.0 | 43.6 | 1.4 | 0.00 % | 0.00 % |
| replay | 12.6 | 103.2 | 51.0 | 10.4 | 0.00 % | 0.00 % |
| files, open | 2.0 | 72.8 | 32.4 | 2.1 | 0.00 % | 0.00 % |
| files, waiting | 0.4 | 6.3 | 0.0 | 0.0 | 0.00 % | 0.00 % |
| Windows' compositor (dwm) | 70.0 | 263.3 | 1743.1 | 7.2 | – | – |
| **Meniscus together** | 22.6 | 294.7 | 126.9 | 14.4 | 0.14 % | 0.00 % |
