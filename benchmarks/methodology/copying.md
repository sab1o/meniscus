# Copying

The time until the copy is there for every program, with all its names, dates and contents.

| Files | |
|---|---|
| `small-5000` | 5,000 files of 32 KiB in 50 folders |
| `small-10000` | 10,000 files of 4 KiB in 100 folders |
| `mixed` | 2,000 files in 50 folders: 20 of 4 MiB, 180 of 300 KiB, the rest of 1 to 15 KB |
| `deep` | 2,000 files of 8 KiB, down to 21 folders deep |
| `one-large` | one file of 1 GiB that cannot be made smaller |
| `several-large` | eight files of 256 MiB |

| Program | Started as | Clock |
|---|---|---|
| Meniscus | the function that Files calls when you paste | around that call |
| Windows' engine | `IFileOperation`, a single `CopyItem`, without a window | around that call |
| robocopy | `/E /MT:16 /R:0 /W:0`, and nothing written to the screen | from its start to its end |

- **Windows' engine is not Explorer.** Explorer copies with it, but also draws a window. Nobody timed Explorer.
- robocopy's time includes starting it. The results also have the time of the whole process for all three.
- robocopy ends with 0 to 7 when it did its work and with 8 or more when it did not.
- From and to one drive, unless it says "to another drive".
- Processor time and memory are those of the program. What Defender and Windows itself do for it is not in there.

`crates/meniscus/src/measure.rs`, or `dev\benchmark.ps1 -Only copy`.
