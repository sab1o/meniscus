# Memory

No single number says what a program costs. So there are four, in MiB, for each process:

| Figure | What it is |
|---|---|
| **private working set** | what it has in memory right now and shares with nobody. Task Manager's "Memory" |
| **private commit** | what it has asked Windows for, in memory or not. Task Manager's "Commit size" |
| **graphics card** | what it has in the memory of the card |
| **shared with the card** | what the card uses of the PC's memory for it |

**Meniscus hands memory back.** Whenever its windows stand still for a moment, it tells Windows to take the pages it does not need right
now (`SetProcessWorkingSetSize`, in `crates/meniscus/src/lean.rs`). They come back once they are touched. That is how the app always works,
the measurement does nothing of the kind itself. But it makes the private working set small at rest, and private commit does not get smaller by
it. So look at both.

Each part is told by itself: the dock with the desktop, the watchdog, the window of files that waits, open windows, Instant Replay. Windows' own
compositor stands beside them, because glass can move work into it. It is never added to ours, and never left out.

When it is looked at, five times over ten seconds each:

- as it was found, or with `-All`: without Meniscus, in its first seconds, after a minute, after five minutes
- with three windows of files open
- with `-All`: Instant Replay with 30 seconds in memory, in a process of its own
- with `-Soak 60`: every five minutes for an hour

A look during which somebody touched the PC does not count. Processor time is in percent of one core.

How much the graphics driver takes in each process depends on the card and its driver, so it differs from PC to PC.

`dev/benchmark-memory.ps1`, or `dev\benchmark.ps1 -Only memory`.
