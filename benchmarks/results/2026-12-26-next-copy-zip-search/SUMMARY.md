# 2026-12-26-next-copy-zip-search

Written by `benchmarks/summary.js` from `runs.jsonl`, where every single run is. What each figure means: [methodology](../../methodology/README.md).

## The PC

|  |  |
|---|---|
| Day | 2026-12-26 08:25 UTC |
| Processor | AMD Ryzen 7 9700X 8-Core Processor, 8 cores, 8 threads |
| Memory | 32 GiB in 2, 6000 MT/s |
| Graphics | NVIDIA GeForce RTX 5070, driver 32.0.16.3020<br>AMD Radeon(TM) Graphics, driver 32.0.21042.62 |
| Screens | 1920 x 1080 at 75 Hz, 100 % |
| Drive | MSI M450 1TB V1, NVMe, SSD, NTFS, 119 of 931 GiB free |
| Windows | 11 Core, 26H2, build 26340.10280 |
| Power | plan Balanced, mode Best performance, plugged in |
| Defender | real-time protection on |
| Built with | rustc 1.96.0 (ac68faa20 2026-05-25), GCC 16.1.0 |
| Meniscus | 1.0.0, commit `5c9d8c3c501a` |
| Copy, ZIP, search | shipping profile: opt-level 3, fat LTO, one codegen unit |
| Folders, memory, frames | not told, version null, SHA-256 `921d1f70efd6dbacb3df63f905d6e66dffccfd430ceaecdfd7dc0f9a8a9b334e` |

## Copying

### small-5000

5,000 files in 50 folders, 163,840,000 bytes.

|  | Median | Least to most | Runs | Next to ours | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 714 ms | 686 ms to 751 ms | 10 | – | 1.97 s | 9.6 |
| Windows' shell copy engine (`IFileOperation`) | 7.60 s | 7.55 s to 7.74 s | 10 | 10.6× | 6.97 s | 9.8 |
| `robocopy /E /MT:16` | 1.03 s | 999 ms to 1.09 s | 10 | 1.44× | 2.86 s | 7.8 |

### small-10000

10,000 files in 100 folders, 40,960,000 bytes.

|  | Median | Least to most | Runs | Next to ours | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 1.38 s | 1.36 s to 1.43 s | 10 | – | 3.83 s | 13.1 |
| Windows' shell copy engine (`IFileOperation`) | 14.98 s | 14.89 s to 15.08 s | 10 | 10.8× | 13.77 s | 11.8 |
| `robocopy /E /MT:16` | 2.05 s | 1.95 s to 2.19 s | 10 | 1.48× | 6.02 s | 10.6 |

### mixed

2,000 files in 50 folders, 153,638,780 bytes.

|  | Median | Least to most | Runs | Next to ours | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 293 ms | 283 ms to 341 ms | 10 | – | 828 ms | 6.7 |
| Windows' shell copy engine (`IFileOperation`) | 3.19 s | 3.16 s to 3.23 s | 10 | 10.9× | 2.89 s | 8.4 |
| `robocopy /E /MT:16` | 393 ms | 376 ms to 446 ms | 10 | 1.34× | 1.30 s | 6.2 |

### deep

2,000 files in 1,050 folders, 16,384,000 bytes.

|  | Median | Least to most | Runs | Next to ours | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 521 ms | 501 ms to 542 ms | 10 | – | 1.09 s | 8.2 |
| Windows' shell copy engine (`IFileOperation`) | 7.70 s | 7.63 s to 7.77 s | 10 | 14.8× | 6.86 s | 10.6 |
| `robocopy /E /MT:16` | 395 ms | 371 ms to 432 ms | 10 | 0.76× | 1.95 s | 6.1 |

### one-large

1 file, 1,073,741,824 bytes.

|  | Median | Least to most | Runs | Next to ours | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 228 ms | 227 ms to 230 ms | 10 | – | 141 ms | 5.1 |
| Windows' shell copy engine (`IFileOperation`) | 287 ms | 284 ms to 290 ms | 10 | 1.26× | 195 ms | 6.5 |
| `robocopy /E /MT:16` | 251 ms | 249 ms to 254 ms | 10 | 1.10× | 141 ms | 4.0 |

### several-large

8 files, 2,147,483,648 bytes.

|  | Median | Least to most | Runs | Next to ours | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 235 ms | 187 ms to 293 ms | 10 | – | 531 ms | 5.5 |
| Windows' shell copy engine (`IFileOperation`) | 531 ms | 527 ms to 536 ms | 10 | 2.25× | 305 ms | 6.6 |
| `robocopy /E /MT:16` | 331 ms | 261 ms to 464 ms | 10 | 1.40× | 539 ms | 4.4 |

## Packing a ZIP

### small-5000

5,000 files in 50 folders, 163,840,000 bytes.

|  | Median | Least to most | Runs | Next to ours | Size of the ZIP | Of the files | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 146 ms | 142 ms to 171 ms | 5 | – | 82,465,552 | 50.3 % | 969 ms | 18.2 |
| Windows' `tar` | 4.51 s | 4.48 s to 4.59 s | 5 | 31.0× | 54,479,661 | 33.3 % | 4.50 s | 5.0 |
| `Compress-Archive` | 7.48 s | 7.44 s to 7.49 s | 5 | 51.3× | 54,111,527 | 33.0 % | 7.78 s | 360.7 |
| Windows' `tar`, level 1 | 1.23 s | 1.22 s to 1.23 s | 5 | 8.41× | 59,176,988 | 36.1 % | 1.22 s | 5.0 |
| `Compress-Archive`, Fastest | 4.25 s | 4.24 s to 4.32 s | 5 | 29.2× | 63,058,038 | 38.5 % | 4.64 s | 358.5 |

### text

200 files in 10 folders, 104,857,600 bytes.

|  | Median | Least to most | Runs | Next to ours | Size of the ZIP | Of the files | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 49.5 ms | 48.9 ms to 53.4 ms | 5 | – | 56,902,957 | 54.3 % | 375 ms | 20.8 |
| Windows' `tar` | 4.50 s | 4.48 s to 4.51 s | 5 | 90.8× | 34,293,878 | 32.7 % | 4.48 s | 4.9 |
| `Compress-Archive` | 5.06 s | 5.04 s to 5.07 s | 5 | 102.2× | 34,278,166 | 32.7 % | 5.39 s | 230.4 |
| Windows' `tar`, level 1 | 687 ms | 679 ms to 691 ms | 5 | 13.9× | 38,593,032 | 36.8 % | 672 ms | 4.8 |
| `Compress-Archive`, Fastest | 1.37 s | 1.36 s to 1.38 s | 5 | 27.7× | 42,256,723 | 40.3 % | 1.67 s | 225.1 |

### documents

1,000 files in 20 folders, 188,015,200 bytes.

|  | Median | Least to most | Runs | Next to ours | Size of the ZIP | Of the files | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 92.7 ms | 88.8 ms to 94.4 ms | 5 | – | 179,404,281 | 95.4 % | 672 ms | 24.0 |
| Windows' `tar` | 3.30 s | 3.28 s to 3.32 s | 5 | 35.6× | 170,111,275 | 90.5 % | 3.28 s | 4.9 |
| `Compress-Archive` | 4.61 s | 4.59 s to 4.65 s | 5 | 49.7× | 170,036,236 | 90.4 % | 4.97 s | 383.1 |
| Windows' `tar`, level 1 | 2.47 s | 2.45 s to 2.49 s | 5 | 26.7× | 171,055,273 | 91.0 % | 2.44 s | 4.9 |
| `Compress-Archive`, Fastest | 3.80 s | 3.79 s to 3.85 s | 5 | 41.0× | 171,832,286 | 91.4 % | 4.11 s | 382.9 |

### source

2,248 files in 416 folders, 37,618,208 bytes.

|  | Median | Least to most | Runs | Next to ours | Size of the ZIP | Of the files | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 76.8 ms | 74.6 ms to 77.7 ms | 5 | – | 17,180,220 | 45.7 % | 438 ms | 14.6 |
| Windows' `tar` | 784 ms | 776 ms to 793 ms | 5 | 10.2× | 12,307,472 | 32.7 % | 781 ms | 4.9 |
| `Compress-Archive` | 2.16 s | 2.14 s to 2.17 s | 5 | 28.1× | 12,083,438 | 32.1 % | 2.50 s | 180.3 |
| Windows' `tar`, level 1 | 468 ms | 461 ms to 472 ms | 5 | 6.10× | 13,790,752 | 36.7 % | 469 ms | 5.0 |
| `Compress-Archive`, Fastest | 1.85 s | 1.84 s to 1.90 s | 5 | 24.1× | 13,881,990 | 36.9 % | 2.17 s | 181.9 |

### random

32 files, 134,217,728 bytes.

|  | Median | Least to most | Runs | Next to ours | Size of the ZIP | Of the files | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 123 ms | 122 ms to 131 ms | 5 | – | 141,562,734 | 105.5 % | 938 ms | 107.0 |
| Windows' `tar` | 1.94 s | 1.93 s to 1.95 s | 5 | 15.8× | 134,264,852 | 100.0 % | 1.92 s | 4.8 |
| `Compress-Archive` | 2.65 s | 2.63 s to 2.66 s | 5 | 21.6× | 134,262,402 | 100.0 % | 3.03 s | 266.7 |
| Windows' `tar`, level 1 | 1.86 s | 1.84 s to 1.86 s | 5 | 15.1× | 134,265,012 | 100.0 % | 1.84 s | 4.8 |
| `Compress-Archive`, Fastest | 2.60 s | 2.59 s to 2.60 s | 5 | 21.1× | 134,262,402 | 100.0 % | 2.89 s | 267.0 |

### packed

48 files, 150,994,944 bytes.

|  | Median | Least to most | Runs | Next to ours | Size of the ZIP | Of the files | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 39.3 ms | 38.1 ms to 41.1 ms | 5 | – | 151,002,360 | 100.0 % | 78.1 ms | 73.6 |
| Windows' `tar` | 2.17 s | 2.16 s to 2.18 s | 5 | 55.2× | 151,049,524 | 100.0 % | 2.16 s | 4.8 |
| `Compress-Archive` | 2.96 s | 2.95 s to 2.97 s | 5 | 75.3× | 151,045,922 | 100.0 % | 3.31 s | 351.5 |
| Windows' `tar`, level 1 | 2.08 s | 2.07 s to 2.09 s | 5 | 53.0× | 151,049,764 | 100.0 % | 2.06 s | 4.8 |
| `Compress-Archive`, Fastest | 2.90 s | 2.87 s to 2.91 s | 5 | 73.9× | 151,045,922 | 100.0 % | 3.19 s | 351.0 |

### few-large

3 files, 805,306,368 bytes.

|  | Median | Least to most | Runs | Next to ours | Size of the ZIP | Of the files | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 1.93 s | 1.92 s to 1.94 s | 5 | – | 392,997,822 | 48.8 % | 1.95 s | 6.6 |
| Windows' `tar` | 25.11 s | 25.03 s to 25.39 s | 5 | 13.0× | 250,073,222 | 31.1 % | 24.95 s | 4.8 |
| `Compress-Archive` | 27.81 s | 27.78 s to 27.86 s | 5 | 14.4× | 250,072,854 | 31.1 % | 27.92 s | 1103.4 |
| Windows' `tar`, level 1 | 4.07 s | 4.05 s to 4.34 s | 5 | 2.11× | 286,293,418 | 35.6 % | 4.08 s | 4.8 |
| `Compress-Archive`, Fastest | 6.42 s | 6.38 s to 6.44 s | 5 | 3.32× | 300,830,832 | 37.4 % | 6.70 s | 1103.6 |

## Unpacking a ZIP

### small-5000

5,000 files in 50 folders, 163,840,000 bytes, as a ZIP 54,479,661.

|  | Median | Least to most | Runs | Next to ours | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 2.95 s | 2.90 s to 3.01 s | 5 | – | 1.59 s | 10.0 |
| **Meniscus**, a downloaded ZIP | 3.66 s | 3.58 s to 3.72 s | 5 | 1.24× | 3.64 s | 10.7 |
| Windows' `tar` | 1.25 s | 1.23 s to 1.31 s | 5 | 0.42× | 1.20 s | 5.3 |
| `Expand-Archive` | 5.58 s | 5.58 s to 5.65 s | 5 | 1.89× | 5.81 s | 151.4 |
| Windows' ZIP folder (`IFileOperation`) | 15.48 s | 15.34 s to 15.54 s | 5 | 5.25× | 14.66 s | 12.7 |

### text

200 files in 10 folders, 104,857,600 bytes, as a ZIP 34,293,878.

|  | Median | Least to most | Runs | Next to ours | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 121 ms | 121 ms to 124 ms | 5 | – | 188 ms | 13.2 |
| **Meniscus**, a downloaded ZIP | 151 ms | 148 ms to 162 ms | 5 | 1.24× | 344 ms | 14.2 |
| Windows' `tar` | 194 ms | 193 ms to 202 ms | 5 | 1.60× | 188 ms | 4.4 |
| `Expand-Archive` | 867 ms | 861 ms to 877 ms | 5 | 7.15× | 1.22 s | 150.5 |
| Windows' ZIP folder (`IFileOperation`) | 1.21 s | 1.20 s to 1.22 s | 5 | 10.0× | 1.19 s | 7.4 |

### documents

1,000 files in 20 folders, 188,015,200 bytes, as a ZIP 170,111,275.

|  | Median | Least to most | Runs | Next to ours | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 511 ms | 499 ms to 541 ms | 5 | – | 531 ms | 35.7 |
| **Meniscus**, a downloaded ZIP | 665 ms | 661 ms to 676 ms | 5 | 1.30× | 1.00 s | 38.1 |
| Windows' `tar` | 360 ms | 358 ms to 402 ms | 5 | 0.70× | 359 ms | 4.5 |
| `Expand-Archive` | 1.40 s | 1.36 s to 1.42 s | 5 | 2.73× | 1.72 s | 150.5 |
| Windows' ZIP folder (`IFileOperation`) | 3.57 s | 3.55 s to 3.58 s | 5 | 6.99× | 3.39 s | 8.9 |

### source

2,248 files in 416 folders, 37,618,208 bytes, as a ZIP 12,307,472.

|  | Median | Least to most | Runs | Next to ours | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 1.28 s | 851 ms to 1.31 s | 5 | – | 797 ms | 13.4 |
| **Meniscus**, a downloaded ZIP | 1.56 s | 1.53 s to 1.58 s | 5 | 1.21× | 1.39 s | 13.6 |
| Windows' `tar` | 607 ms | 602 ms to 655 ms | 5 | 0.47× | 594 ms | 4.9 |
| `Expand-Archive` | 2.80 s | 2.77 s to 2.82 s | 5 | 2.18× | 3.11 s | 150.7 |
| Windows' ZIP folder (`IFileOperation`) | 6.14 s | 6.12 s to 6.14 s | 5 | 4.78× | 5.72 s | 11.0 |

### random

32 files, 134,217,728 bytes, as a ZIP 134,264,852.

|  | Median | Least to most | Runs | Next to ours | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 35.0 ms | 34.0 ms to 35.3 ms | 5 | – | 156 ms | 70.1 |
| **Meniscus**, a downloaded ZIP | 38.5 ms | 37.5 ms to 46.1 ms | 5 | 1.10× | 172 ms | 71.0 |
| Windows' `tar` | 84.9 ms | 84.1 ms to 87.1 ms | 5 | 2.43× | 78.1 ms | 4.4 |
| `Expand-Archive` | 272 ms | 270 ms to 279 ms | 5 | 7.77× | 578 ms | 122.4 |
| Windows' ZIP folder (`IFileOperation`) | 754 ms | 744 ms to 757 ms | 5 | 21.6× | 766 ms | 6.8 |

### packed

48 files, 150,994,944 bytes, as a ZIP 151,049,524.

|  | Median | Least to most | Runs | Next to ours | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 43.1 ms | 41.3 ms to 46.3 ms | 5 | – | 141 ms | 54.0 |
| **Meniscus**, a downloaded ZIP | 50.7 ms | 48.2 ms to 54.2 ms | 5 | 1.18× | 141 ms | 54.9 |
| Windows' `tar` | 95.7 ms | 94.8 ms to 97.5 ms | 5 | 2.22× | 93.8 ms | 4.4 |
| `Expand-Archive` | 297 ms | 297 ms to 299 ms | 5 | 6.89× | 641 ms | 131.7 |
| Windows' ZIP folder (`IFileOperation`) | 910 ms | 902 ms to 927 ms | 5 | 21.1× | 922 ms | 6.9 |

### few-large

3 files, 805,306,368 bytes, as a ZIP 250,073,222.

|  | Median | Least to most | Runs | Next to ours | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 274 ms | 274 ms to 308 ms | 5 | – | 1.14 s | 13.1 |
| **Meniscus**, a downloaded ZIP | 274 ms | 272 ms to 309 ms | 5 | 1.00× | 1.17 s | 13.3 |
| Windows' `tar` | 963 ms | 947 ms to 1.02 s | 5 | 3.51× | 938 ms | 4.4 |
| `Expand-Archive` | 3.35 s | 3.35 s to 3.39 s | 5 | 12.2× | 3.58 s | 106.4 |
| Windows' ZIP folder (`IFileOperation`) | 3.80 s | 3.79 s to 3.84 s | 5 | 13.9× | 3.81 s | 7.3 |

## Search

### A drive that is made up

2,400,000 names (2,100,000 files, 300,000 folders) in an index of 91,321,708 bytes, asked 30 different questions. Every answer was compared with a plain look at all names, and was right.

|  | Median | 95 % within | 99 % within | Slowest | Times |
|---|--:|--:|--:|--:|--:|
| One lookup in the index | 2.03 ms | 5.20 ms | 5.45 ms | 5.56 ms | 600 |
| &nbsp;&nbsp;nothing | 2.05 ms | 5.38 ms | – | 5.43 ms | 60 |
| &nbsp;&nbsp;mistake | 2.10 ms | 5.49 ms | – | 5.56 ms | 60 |
| &nbsp;&nbsp;several words | 4.05 ms | 4.41 ms | 4.55 ms | 4.57 ms | 100 |
| &nbsp;&nbsp;three letters | 1.63 ms | 1.80 ms | – | 1.83 ms | 40 |
| &nbsp;&nbsp;two letters | 1.73 ms | 1.94 ms | – | 1.98 ms | 40 |
| &nbsp;&nbsp;rare word | 1.98 ms | 2.20 ms | – | 2.33 ms | 40 |
| &nbsp;&nbsp;less common word | 1.45 ms | 1.72 ms | – | 1.85 ms | 60 |
| &nbsp;&nbsp;common word | 1.58 ms | 1.81 ms | – | 1.90 ms | 80 |
| &nbsp;&nbsp;one letter | 4.68 ms | 5.09 ms | – | 5.21 ms | 40 |
| &nbsp;&nbsp;ending | 3.49 ms | 4.21 ms | – | 4.56 ms | 60 |
| &nbsp;&nbsp;whole name | 2.14 ms | 2.27 ms | – | 2.32 ms | 20 |
| Seeing first what changed on the drive | 0.00 ms | 0.00 ms | 0.00 ms | 0.00 ms | 600 |
| The first time each question is asked | 2.17 ms | 5.37 ms | – | 6.17 ms | 30 |
| Opening the index, first | 3.07 ms | – | – | 3.07 ms | 1 |
| Opening it again | 2.17 ms | – | – | 2.21 ms | 10 |

### The drives of this PC

2,460,839 names (2,190,595 files, 270,244 folders) in an index of 116,162,780 bytes, asked 30 different questions.

|  | Median | 95 % within | 99 % within | Slowest | Times |
|---|--:|--:|--:|--:|--:|
| One lookup in the index | 2.99 ms | 5.17 ms | 5.35 ms | 5.47 ms | 600 |
| &nbsp;&nbsp;nothing | 2.99 ms | 4.41 ms | – | 4.71 ms | 60 |
| &nbsp;&nbsp;mistake | 3.60 ms | 5.30 ms | – | 5.47 ms | 60 |
| &nbsp;&nbsp;several words | 4.27 ms | 4.70 ms | 4.96 ms | 5.43 ms | 100 |
| &nbsp;&nbsp;three letters | 1.67 ms | 2.05 ms | – | 2.07 ms | 40 |
| &nbsp;&nbsp;two letters | 2.39 ms | 2.77 ms | – | 2.79 ms | 40 |
| &nbsp;&nbsp;rare word | 3.12 ms | 3.26 ms | – | 3.45 ms | 40 |
| &nbsp;&nbsp;less common word | 1.15 ms | 1.49 ms | – | 1.57 ms | 60 |
| &nbsp;&nbsp;common word | 1.43 ms | 1.80 ms | – | 1.87 ms | 80 |
| &nbsp;&nbsp;one letter | 4.63 ms | 5.35 ms | – | 5.40 ms | 40 |
| &nbsp;&nbsp;ending | 3.05 ms | 3.55 ms | – | 3.67 ms | 60 |
| &nbsp;&nbsp;whole name | 2.97 ms | 3.08 ms | – | 3.16 ms | 20 |
| Seeing first what changed on the drive | 0.05 ms | 0.08 ms | 0.10 ms | 0.14 ms | 600 |
| The first time each question is asked | 3.05 ms | 5.68 ms | – | 8.96 ms | 30 |
| Opening the index, first | 10.6 ms | – | – | 10.6 ms | 1 |
| Writing it, all folders read | 2.74 s | – | – | 7.90 s | 5 |
