# How it fits together

One program, `Meniscus.exe`, that is started several times with different arguments, and one small library. No service, no driver, nothing that runs as an
administrator, except a second copy for a single task in Tasks after Windows has asked you.

```mermaid
flowchart TB
  subgraph Meniscus.exe
    stay["--stay<br>watchdog"] <-->|look after each other| dock["--dock<br>dock, desktop, launcher,<br>control center, switcher"]
    dock --> ready["--files --ready<br>a window of files that waits"]
    dock --> replay["--replay<br>only while it is on"]
    dock --> index["--index<br>writes the names of files, then ends"]
    ready -->|is told what to open| windows["Files, Settings, Notepad,<br>Tasks, viewer, player"]
  end
  apps["other programs"] --> dll["meniscus_dialog.dll<br>only when switched on"] --> windows
  dock --- explorer["explorer.exe<br>runs on, its taskbar hidden"]
  setup["Meniscus-Setup.exe"] -->|installs, updates, removes| Meniscus.exe
```

**Why a window waits.** Starting a program and its graphics takes longer than opening a folder. So one hidden window is always ready. It loads the driver of the
graphics card only when the pointer comes near the dock, as that alone takes most of its memory.

**Why it hands memory back.** What an animation needs is several times what a panel at rest needs. Once everything stands still, `lean.rs` gives it back. What that does
to the numbers of a task manager stands in [how memory is measured](../benchmarks/methodology/memory.md).

## The crates

| Part | What it is |
|---|---|
| `meniscus` | the program itself. Each part has its file or folder: `window` and `scene` the dock and the control center, `files`, `tasks`, `settings`, `replay`, `snip`, `update`, `stay` the watchdog |
| `render` | the graphics device, the surface of a window, the glass, text, and the look that was chosen |
| `ui` | controls, shapes, icons and springs |
| `start` | what the launcher finds and starts: apps, settings pages, sums, and the power of the PC |
| `seek` | the index of file names, and the search in it |
| `switcher` | the windows of other programs, and Windows' desktops |
| `shelldata` | what Windows knows and Meniscus shows: pinned apps, open windows, icons, the wallpaper |
| `taskbar` | the corner of the dock from Windows' side: icons of programs, how loud it is, whether there is a network |
| `panels` | clipboard history and emoji |
| `notify` | which notifications may show a card |
| `menu` | what Windows and other programs offer for a file, a folder or the desktop |
| `dialog` | `meniscus_dialog.dll`, for Open and Save windows |
| `setup` | the setup, which carries the program inside |

```mermaid
flowchart LR
  dock[mouse, keys, clock] --> scene["scene<br>what is where"] --> ui[ui] --> render[render] --> dcomp["Windows' compositor"]
  desktop[what is behind] -->|copied by the card| render
```

A frame is only drawn when something changed. At rest nothing is.

## From the source to an update

```mermaid
flowchart LR
  src[source] -->|dev/release.ps1| setup[Meniscus-Setup.exe]
  setup -->|size and SHA-256| news[latest.json] -->|the owner's private key| sig[latest.json.sig]
  setup & news & sig -->|dev/publish.sh| github[GitHub release]
  github --> app["an installed Meniscus<br>checks the signature with release/key.pub,<br>then size and SHA-256"]
```

The private key never leaves the owner's PC. Without it a setup can be built, but no installed Meniscus takes it as an update.
