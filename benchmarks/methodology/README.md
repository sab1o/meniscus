# How it is measured

[Copying](copying.md) · [ZIP](zip.md) · [Search](search.md) · [Folders](folders.md) · [Memory](memory.md) · [Frames](frames.md)

These hold for all of them:

- **The same files every time.** They are made from a seed, 7 unless told otherwise. The same seed makes the same bytes on every PC, and
  the results have a SHA-256 of all of them. They are made before the clock starts.
- **Every run counts.** Each one is a line in `runs.jsonl`, the bad ones too. A median is made of all runs that went right, and the
  slowest and the fastest stand beside it. 95 % is told from 20 runs on, 99 % from 100 on.
- **One warm-up**, which is written down and does not count. Then ten runs of copying, folders and panels, and five of packing and
  unpacking.
- **In turn.** Each round starts with another program, so that none always comes first, or right after a slow one.
- **What comes out is checked.** Every file of every copy and every ZIP is read back and compared by its SHA-256, after the clock has
  stopped. A run with a wrong file is no run.
- **Defender stays on**, and nothing is set differently from how the PC was. The results say how that was.

## Two builds

Copying, ZIP and search run in the project's own test program, built as a release is: optimisation 3, fat LTO, one unit. It has a
counter in its memory allocator that the app does not have, which costs a little time, never saves any.

Folders, memory and frames are those of the Meniscus that is installed.

`dev/env.sh` builds in seconds instead of minutes, for working on Meniscus. Its numbers are no result. The one measurement so far
that was made with it says so.

## What none of it says

- How it is on another PC, another drive or with another virus scanner.
- How it is right after the PC started. All files were read once before, so Windows has them in memory. Emptying that takes an
  administrator, and is not done.
- When what was copied is safely on the drive. Windows writes it out a little later, for every program alike.
