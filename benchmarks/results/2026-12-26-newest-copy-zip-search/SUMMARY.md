# 2026-12-26-newest-copy-zip-search

Written by `benchmarks/summary.js` from `runs.jsonl`, where every single run is. What each figure means: [methodology](../../methodology/README.md).

## The PC

|  |  |
|---|---|
| Day | 2026-12-26 17:24 UTC |
| Processor | AMD Ryzen 7 9700X 8-Core Processor, 8 cores, 8 threads |
| Memory | 32 GiB in 2, 6000 MT/s |
| Graphics | NVIDIA GeForce RTX 5070, driver 32.0.16.3020<br>AMD Radeon(TM) Graphics, driver 32.0.21042.62 |
| Screens | 1920 x 1080 at 165 Hz, 100 %<br>1920 x 1080 at 75 Hz, 100 % |
| Drive | MSI M450 1TB V1, NVMe, SSD, NTFS, 111 of 931 GiB free |
| Windows | 11 Core, 26H2, build 26340.10280 |
| Power | plan Balanced, mode Best performance, plugged in |
| Defender | real-time protection on |
| Built with | rustc 1.96.0 (ac68faa20 2026-05-25), GCC 16.1.0 |
| Meniscus | 1.0.0, commit `a3134d4a6451` |
| Copy, ZIP, search | shipping profile: opt-level 3, fat LTO, one codegen unit |

## Copying

### small-5000

5,000 files in 50 folders, 163,840,000 bytes.

|  | Median | Least to most | Runs | Next to ours | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 680 ms | 657 ms to 704 ms | 10 | – | 2.00 s | 9.7 |
| Windows' shell copy engine (`IFileOperation`) | 10.40 s | 10.39 s to 10.44 s | 10 | 15.3× | 9.62 s | 9.7 |
| `robocopy /E /MT:16` | 1.05 s | 999 ms to 1.07 s | 10 | 1.55× | 3.06 s | 7.9 |

### small-10000

10,000 files in 100 folders, 40,960,000 bytes.

|  | Median | Least to most | Runs | Next to ours | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 1.41 s | 1.34 s to 1.81 s | 10 | – | 3.95 s | 13.8 |
| Windows' shell copy engine (`IFileOperation`) | 20.70 s | 20.61 s to 21.28 s | 10 | 14.7× | 19.22 s | 12.0 |
| `robocopy /E /MT:16` | 2.07 s | 2.01 s to 2.50 s | 10 | 1.46× | 5.84 s | 10.5 |

### mixed

2,000 files in 50 folders, 153,638,780 bytes.

|  | Median | Least to most | Runs | Next to ours | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 286 ms | 277 ms to 314 ms | 10 | – | 867 ms | 6.7 |
| Windows' shell copy engine (`IFileOperation`) | 4.36 s | 4.34 s to 4.38 s | 10 | 15.2× | 4.06 s | 8.4 |
| `robocopy /E /MT:16` | 399 ms | 383 ms to 434 ms | 10 | 1.39× | 1.29 s | 6.2 |

### deep

2,000 files in 1,050 folders, 16,384,000 bytes.

|  | Median | Least to most | Runs | Next to ours | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 421 ms | 408 ms to 440 ms | 10 | – | 1.18 s | 7.9 |
| Windows' shell copy engine (`IFileOperation`) | 10.13 s | 10.09 s to 10.19 s | 10 | 24.1× | 9.30 s | 10.7 |
| `robocopy /E /MT:16` | 390 ms | 366 ms to 400 ms | 10 | 0.93× | 1.90 s | 6.1 |

### one-large

1 file, 1,073,741,824 bytes.

|  | Median | Least to most | Runs | Next to ours | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 243 ms | 242 ms to 247 ms | 10 | – | 156 ms | 5.1 |
| Windows' shell copy engine (`IFileOperation`) | 319 ms | 313 ms to 325 ms | 10 | 1.31× | 258 ms | 6.5 |
| `robocopy /E /MT:16` | 267 ms | 263 ms to 274 ms | 10 | 1.10× | 172 ms | 4.1 |

### several-large

8 files, 2,147,483,648 bytes.

|  | Median | Least to most | Runs | Next to ours | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 612 ms | 228 ms to 941 ms | 10 | – | 445 ms | 5.5 |
| Windows' shell copy engine (`IFileOperation`) | 602 ms | 577 ms to 987 ms | 10 | 0.98× | 391 ms | 6.6 |
| `robocopy /E /MT:16` | 533 ms | 353 ms to 942 ms | 10 | 0.87× | 438 ms | 4.4 |

## Packing a ZIP

### small-5000

5,000 files in 50 folders, 163,840,000 bytes.

|  | Median | Least to most | Runs | Next to ours | Size of the ZIP | Of the files | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 145 ms | 140 ms to 156 ms | 5 | – | 82,465,552 | 50.3 % | 922 ms | 26.5 |
| Windows' `tar` | 4.53 s | 4.49 s to 4.55 s | 5 | 31.2× | 54,479,661 | 33.3 % | 4.47 s | 5.1 |
| `Compress-Archive` | 7.56 s | 7.53 s to 7.59 s | 5 | 52.1× | 54,111,527 | 33.0 % | 7.84 s | 360.6 |
| Windows' `tar`, level 1 | 1.25 s | 1.25 s to 1.26 s | 5 | 8.65× | 59,176,988 | 36.1 % | 1.25 s | 5.0 |
| `Compress-Archive`, Fastest | 4.38 s | 4.35 s to 4.46 s | 5 | 30.2× | 63,058,038 | 38.5 % | 4.70 s | 358.4 |

### text

200 files in 10 folders, 104,857,600 bytes.

|  | Median | Least to most | Runs | Next to ours | Size of the ZIP | Of the files | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 49.6 ms | 48.8 ms to 49.9 ms | 5 | – | 56,902,957 | 54.3 % | 391 ms | 76.4 |
| Windows' `tar` | 4.48 s | 4.47 s to 4.49 s | 5 | 90.3× | 34,293,878 | 32.7 % | 4.44 s | 4.9 |
| `Compress-Archive` | 5.06 s | 5.05 s to 5.07 s | 5 | 102.0× | 34,278,166 | 32.7 % | 5.38 s | 224.5 |
| Windows' `tar`, level 1 | 690 ms | 687 ms to 692 ms | 5 | 13.9× | 38,593,032 | 36.8 % | 688 ms | 4.9 |
| `Compress-Archive`, Fastest | 1.38 s | 1.38 s to 1.39 s | 5 | 27.9× | 42,256,723 | 40.3 % | 1.70 s | 225.2 |

### documents

1,000 files in 20 folders, 188,015,200 bytes.

|  | Median | Least to most | Runs | Next to ours | Size of the ZIP | Of the files | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 94.2 ms | 86.4 ms to 105 ms | 5 | – | 179,404,281 | 95.4 % | 625 ms | 70.9 |
| Windows' `tar` | 3.32 s | 3.30 s to 3.34 s | 5 | 35.3× | 170,111,275 | 90.5 % | 3.30 s | 5.0 |
| `Compress-Archive` | 4.68 s | 4.63 s to 4.70 s | 5 | 49.7× | 170,036,236 | 90.4 % | 4.95 s | 379.3 |
| Windows' `tar`, level 1 | 2.48 s | 2.47 s to 2.50 s | 5 | 26.3× | 171,055,273 | 91.0 % | 2.45 s | 5.0 |
| `Compress-Archive`, Fastest | 3.84 s | 3.84 s to 3.86 s | 5 | 40.8× | 171,832,286 | 91.4 % | 4.17 s | 379.6 |

### source

2,280 files in 416 folders, 38,553,232 bytes.

|  | Median | Least to most | Runs | Next to ours | Size of the ZIP | Of the files | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 75.6 ms | 73.1 ms to 77.6 ms | 5 | – | 17,565,788 | 45.6 % | 375 ms | 17.4 |
| Windows' `tar` | 803 ms | 797 ms to 815 ms | 5 | 10.6× | 12,578,112 | 32.6 % | 797 ms | 4.9 |
| `Compress-Archive` | 2.24 s | 2.23 s to 2.27 s | 5 | 29.7× | 12,352,086 | 32.0 % | 2.56 s | 193.3 |
| Windows' `tar`, level 1 | 490 ms | 483 ms to 493 ms | 5 | 6.49× | 14,102,600 | 36.6 % | 484 ms | 4.9 |
| `Compress-Archive`, Fastest | 1.94 s | 1.93 s to 1.95 s | 5 | 25.7× | 14,198,446 | 36.8 % | 2.30 s | 195.3 |

### random

32 files, 134,217,728 bytes.

|  | Median | Least to most | Runs | Next to ours | Size of the ZIP | Of the files | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 122 ms | 121 ms to 134 ms | 5 | – | 141,562,734 | 105.5 % | 922 ms | 108.0 |
| Windows' `tar` | 1.93 s | 1.92 s to 1.93 s | 5 | 15.8× | 134,264,852 | 100.0 % | 1.92 s | 4.9 |
| `Compress-Archive` | 2.66 s | 2.65 s to 2.68 s | 5 | 21.8× | 134,262,402 | 100.0 % | 2.98 s | 269.1 |
| Windows' `tar`, level 1 | 1.85 s | 1.85 s to 1.86 s | 5 | 15.2× | 134,265,012 | 100.0 % | 1.84 s | 4.9 |
| `Compress-Archive`, Fastest | 2.59 s | 2.58 s to 2.61 s | 5 | 21.2× | 134,262,402 | 100.0 % | 2.92 s | 268.2 |

### packed

48 files, 150,994,944 bytes.

|  | Median | Least to most | Runs | Next to ours | Size of the ZIP | Of the files | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 40.9 ms | 40.3 ms to 44.8 ms | 5 | – | 151,002,360 | 100.0 % | 125 ms | 73.7 |
| Windows' `tar` | 2.17 s | 2.17 s to 2.18 s | 5 | 53.1× | 151,049,524 | 100.0 % | 2.14 s | 4.9 |
| `Compress-Archive` | 2.98 s | 2.98 s to 3.00 s | 5 | 73.0× | 151,045,922 | 100.0 % | 3.33 s | 354.5 |
| Windows' `tar`, level 1 | 2.09 s | 2.09 s to 2.10 s | 5 | 51.2× | 151,049,764 | 100.0 % | 2.06 s | 4.9 |
| `Compress-Archive`, Fastest | 2.91 s | 2.90 s to 2.91 s | 5 | 71.1× | 151,045,922 | 100.0 % | 3.25 s | 354.8 |

### few-large

3 files, 805,306,368 bytes.

|  | Median | Least to most | Runs | Next to ours | Size of the ZIP | Of the files | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 1.95 s | 1.94 s to 1.96 s | 5 | – | 392,997,822 | 48.8 % | 1.97 s | 6.6 |
| Windows' `tar` | 25.23 s | 25.21 s to 25.35 s | 5 | 12.9× | 250,073,222 | 31.1 % | 24.95 s | 4.9 |
| `Compress-Archive` | 27.90 s | 27.87 s to 28.13 s | 5 | 14.3× | 250,072,854 | 31.1 % | 27.95 s | 1103.4 |
| Windows' `tar`, level 1 | 4.10 s | 4.10 s to 4.16 s | 5 | 2.10× | 286,293,418 | 35.6 % | 4.06 s | 4.9 |
| `Compress-Archive`, Fastest | 6.44 s | 6.41 s to 6.45 s | 5 | 3.29× | 300,830,832 | 37.4 % | 6.69 s | 1104.0 |

## Unpacking a ZIP

### small-5000

5,000 files in 50 folders, 163,840,000 bytes, as a ZIP 54,479,661.

|  | Median | Least to most | Runs | Next to ours | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 2.91 s | 2.88 s to 2.94 s | 5 | – | 1.91 s | 10.0 |
| **Meniscus**, a downloaded ZIP | 3.62 s | 3.60 s to 3.63 s | 5 | 1.24× | 3.47 s | 10.7 |
| Windows' `tar` | 1.27 s | 1.24 s to 1.33 s | 5 | 0.44× | 1.20 s | 5.3 |
| `Expand-Archive` | 5.74 s | 5.70 s to 5.76 s | 5 | 1.97× | 5.97 s | 150.9 |
| Windows' ZIP folder (`IFileOperation`) | 21.00 s | 20.98 s to 21.10 s | 5 | 7.21× | 20.02 s | 12.6 |

### text

200 files in 10 folders, 104,857,600 bytes, as a ZIP 34,293,878.

|  | Median | Least to most | Runs | Next to ours | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 121 ms | 117 ms to 125 ms | 5 | – | 250 ms | 13.3 |
| **Meniscus**, a downloaded ZIP | 152 ms | 151 ms to 166 ms | 5 | 1.26× | 328 ms | 14.2 |
| Windows' `tar` | 197 ms | 196 ms to 199 ms | 5 | 1.63× | 203 ms | 4.4 |
| `Expand-Archive` | 878 ms | 868 ms to 891 ms | 5 | 7.27× | 1.19 s | 150.6 |
| Windows' ZIP folder (`IFileOperation`) | 1.46 s | 1.44 s to 1.47 s | 5 | 12.1× | 1.45 s | 7.2 |

### documents

1,000 files in 20 folders, 188,015,200 bytes, as a ZIP 170,111,275.

|  | Median | Least to most | Runs | Next to ours | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 538 ms | 513 ms to 543 ms | 5 | – | 531 ms | 37.2 |
| **Meniscus**, a downloaded ZIP | 676 ms | 661 ms to 732 ms | 5 | 1.26× | 1.03 s | 38.1 |
| Windows' `tar` | 371 ms | 364 ms to 409 ms | 5 | 0.69× | 359 ms | 4.6 |
| `Expand-Archive` | 1.41 s | 1.40 s to 1.45 s | 5 | 2.62× | 1.73 s | 150.4 |
| Windows' ZIP folder (`IFileOperation`) | 4.48 s | 4.44 s to 4.88 s | 5 | 8.33× | 4.28 s | 8.8 |

### source

2,280 files in 416 folders, 38,553,232 bytes, as a ZIP 12,578,112.

|  | Median | Least to most | Runs | Next to ours | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 1.31 s | 891 ms to 1.32 s | 5 | – | 750 ms | 13.0 |
| **Meniscus**, a downloaded ZIP | 1.62 s | 1.55 s to 1.66 s | 5 | 1.24× | 1.70 s | 13.4 |
| Windows' `tar` | 673 ms | 646 ms to 792 ms | 5 | 0.51× | 641 ms | 4.9 |
| `Expand-Archive` | 2.99 s | 2.98 s to 3.11 s | 5 | 2.29× | 3.28 s | 150.7 |
| Windows' ZIP folder (`IFileOperation`) | 7.77 s | 7.76 s to 8.20 s | 5 | 5.94× | 7.14 s | 11.0 |

### random

32 files, 134,217,728 bytes, as a ZIP 134,264,852.

|  | Median | Least to most | Runs | Next to ours | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 35.7 ms | 35.0 ms to 39.3 ms | 5 | – | 141 ms | 70.1 |
| **Meniscus**, a downloaded ZIP | 38.0 ms | 37.5 ms to 40.0 ms | 5 | 1.07× | 219 ms | 71.1 |
| Windows' `tar` | 86.9 ms | 83.8 ms to 90.3 ms | 5 | 2.43× | 78.1 ms | 4.4 |
| `Expand-Archive` | 283 ms | 279 ms to 286 ms | 5 | 7.94× | 641 ms | 123.2 |
| Windows' ZIP folder (`IFileOperation`) | 806 ms | 794 ms to 821 ms | 5 | 22.6× | 828 ms | 6.9 |

### packed

48 files, 150,994,944 bytes, as a ZIP 151,049,524.

|  | Median | Least to most | Runs | Next to ours | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 43.8 ms | 43.1 ms to 44.7 ms | 5 | – | 188 ms | 54.1 |
| **Meniscus**, a downloaded ZIP | 50.4 ms | 48.4 ms to 53.5 ms | 5 | 1.15× | 234 ms | 55.0 |
| Windows' `tar` | 98.5 ms | 96.5 ms to 100 ms | 5 | 2.25× | 93.8 ms | 4.4 |
| `Expand-Archive` | 313 ms | 310 ms to 333 ms | 5 | 7.14× | 688 ms | 129.7 |
| Windows' ZIP folder (`IFileOperation`) | 1.01 s | 1.01 s to 1.02 s | 5 | 23.2× | 1.00 s | 6.9 |

### few-large

3 files, 805,306,368 bytes, as a ZIP 250,073,222.

|  | Median | Least to most | Runs | Next to ours | Processor time | Most memory, MiB |
|---|--:|--:|--:|--:|--:|--:|
| **Meniscus** | 283 ms | 280 ms to 312 ms | 5 | – | 1.16 s | 13.1 |
| **Meniscus**, a downloaded ZIP | 280 ms | 278 ms to 282 ms | 5 | 0.99× | 1.19 s | 13.3 |
| Windows' `tar` | 956 ms | 948 ms to 961 ms | 5 | 3.37× | 953 ms | 4.4 |
| `Expand-Archive` | 3.43 s | 3.39 s to 3.46 s | 5 | 12.1× | 3.63 s | 106.1 |
| Windows' ZIP folder (`IFileOperation`) | 3.98 s | 3.91 s to 4.22 s | 5 | 14.0× | 3.89 s | 7.3 |

## Search

### A drive that is made up

2,400,000 names (2,100,000 files, 300,000 folders) in an index of 91,321,708 bytes, asked 30 different questions. Every answer was compared with a plain look at all names, and was right.

|  | Median | 95 % within | 99 % within | Slowest | Times |
|---|--:|--:|--:|--:|--:|
| One lookup in the index | 2.07 ms | 4.90 ms | 5.89 ms | 6.05 ms | 600 |
| &nbsp;&nbsp;nothing | 2.07 ms | 4.78 ms | – | 4.95 ms | 60 |
| &nbsp;&nbsp;mistake | 2.20 ms | 6.01 ms | – | 6.05 ms | 60 |
| &nbsp;&nbsp;several words | 3.96 ms | 4.39 ms | 4.54 ms | 4.64 ms | 100 |
| &nbsp;&nbsp;three letters | 1.72 ms | 1.89 ms | – | 2.02 ms | 40 |
| &nbsp;&nbsp;two letters | 1.80 ms | 2.02 ms | – | 2.13 ms | 40 |
| &nbsp;&nbsp;rare word | 2.08 ms | 2.31 ms | – | 2.70 ms | 40 |
| &nbsp;&nbsp;less common word | 1.50 ms | 1.73 ms | – | 1.89 ms | 60 |
| &nbsp;&nbsp;common word | 1.65 ms | 1.91 ms | – | 2.09 ms | 80 |
| &nbsp;&nbsp;one letter | 4.77 ms | 5.23 ms | – | 5.39 ms | 40 |
| &nbsp;&nbsp;ending | 2.40 ms | 3.00 ms | – | 3.07 ms | 60 |
| &nbsp;&nbsp;whole name | 2.21 ms | 2.28 ms | – | 2.37 ms | 20 |
| Seeing first what changed on the drive | 0.00 ms | 0.00 ms | 0.00 ms | 0.00 ms | 600 |
| The first time each question is asked | 2.09 ms | 5.69 ms | – | 6.47 ms | 30 |
| Opening the index, first | 3.14 ms | – | – | 3.14 ms | 1 |
| Opening it again | 2.18 ms | – | – | 2.75 ms | 10 |

### The drives of this PC

1,083,317 names (924,533 files, 158,784 folders) in an index of 56,709,300 bytes, asked 30 different questions.

|  | Median | 95 % within | 99 % within | Slowest | Times |
|---|--:|--:|--:|--:|--:|
| One lookup in the index | 1.18 ms | 2.26 ms | 2.51 ms | 2.70 ms | 600 |
| &nbsp;&nbsp;nothing | 1.09 ms | 1.73 ms | – | 1.85 ms | 60 |
| &nbsp;&nbsp;mistake | 1.41 ms | 2.28 ms | – | 2.69 ms | 60 |
| &nbsp;&nbsp;several words | 1.71 ms | 2.11 ms | 2.51 ms | 2.70 ms | 100 |
| &nbsp;&nbsp;three letters | 0.82 ms | 1.01 ms | – | 1.16 ms | 40 |
| &nbsp;&nbsp;two letters | 1.20 ms | 1.39 ms | – | 1.47 ms | 40 |
| &nbsp;&nbsp;rare word | 1.17 ms | 1.35 ms | – | 1.49 ms | 40 |
| &nbsp;&nbsp;less common word | 0.56 ms | 1.75 ms | – | 2.17 ms | 60 |
| &nbsp;&nbsp;common word | 0.70 ms | 0.94 ms | – | 1.02 ms | 80 |
| &nbsp;&nbsp;one letter | 2.25 ms | 2.57 ms | – | 2.70 ms | 40 |
| &nbsp;&nbsp;ending | 0.93 ms | 1.38 ms | – | 1.62 ms | 60 |
| &nbsp;&nbsp;whole name | 1.18 ms | 1.33 ms | – | 1.41 ms | 20 |
| Seeing first what changed on the drive | 0.05 ms | 0.08 ms | 0.09 ms | 0.56 ms | 600 |
| The first time each question is asked | 1.28 ms | 2.50 ms | – | 4.61 ms | 30 |
| Opening the index, first | 9.80 ms | – | – | 9.80 ms | 1 |
| Writing it, all folders read | 1.57 s | – | – | 6.69 s | 5 |
