# 2026-12-27-release-1.0.0-replay

Written by `benchmarks/summary.js` from `runs.jsonl`, where every single run is. What each figure means: [methodology](../../methodology/README.md).

## The PC

|  |  |
|---|---|
| Day | 2026-12-27 06:24 UTC |
| Processor | AMD Ryzen 7 9700X 8-Core Processor, 8 cores, 8 threads |
| Memory | 32 GiB in 2, 6000 MT/s |
| Graphics | NVIDIA GeForce RTX 5070, driver 32.0.16.3020<br>AMD Radeon(TM) Graphics, driver 32.0.21042.62 |
| Screens | 1920 x 1080 at 165 Hz, 100 %<br>1920 x 1080 at 75 Hz, 100 % |
| Drive | MSI M450 1TB V1, NVMe, SSD, NTFS, 88 of 931 GiB free |
| Windows | 11 Core, 26H2, build 26340.10280 |
| Power | plan Balanced, mode Best performance, plugged in |
| Defender | real-time protection on |
| Built with | rustc 1.96.0 (ac68faa20 2026-05-25), GCC 16.1.0 |
| Meniscus | 1.0.0, commit `22ff4e3cd2c3` |
| Copy, ZIP, search | shipping profile: opt-level 3, fat LTO, one codegen unit |
| Folders, memory, frames | the setup of release 1.0.0, Instant Replay on, version null, SHA-256 `c9610a550991f46748cbd6c1db5a3df8f75b965e6d8713acab4297d9b1803cf1` |

## Memory

MiB, medians of the looks. Meniscus hands memory back that it does not need right now, so its private working set is small at rest; private commit is what it has asked Windows for.

### As it was found

|  | Private working set | Private commit | Graphics card | Shared with the card | Processor, of one core | Card in use |
|---|--:|--:|--:|--:|--:|--:|
| watchdog | 0.7 | 4.4 | 0.0 | 0.0 | 0.00 % | 0.00 % |
| dock and desktop | 11.8 | 151.0 | 69.0 | 15.1 | 0.27 % | 0.00 % |
| files, waiting | 0.5 | 5.9 | 0.0 | 0.0 | 0.00 % | 0.00 % |
| Windows' compositor (dwm) | 32.7 | 173.1 | 2561.9 | 4.8 | – | – |
| **Meniscus together** | 12.9 | 161.3 | 69.0 | 15.1 | 0.27 % | 0.00 % |

### Three windows of files open

|  | Private working set | Private commit | Graphics card | Shared with the card | Processor, of one core | Card in use |
|---|--:|--:|--:|--:|--:|--:|
| watchdog | 0.7 | 4.4 | 0.0 | 0.0 | 0.00 % | 0.00 % |
| dock and desktop | 11.9 | 152.8 | 73.8 | 15.6 | 0.28 % | 0.00 % |
| files, open | 1.8 | 72.0 | 32.4 | 1.7 | 0.00 % | 0.00 % |
| files, waiting | 0.3 | 5.9 | 0.0 | 0.0 | 0.00 % | 0.00 % |
| Windows' compositor (dwm) | 32.8 | 173.0 | 2588.0 | 4.8 | – | – |
| **Meniscus together** | 14.8 | 235.2 | 106.2 | 17.3 | 0.28 % | 0.00 % |
