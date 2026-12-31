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

**Automating file selection.** An Open, Save or folder picker is a separate Meniscus window owned by the calling program. Windows UI Automation clients can find
the window by its AutomationId `MeniscusPicker`. Set the `FileName` edit with the Value pattern and invoke `Accept` or `Cancel`. An absolute path works from any
folder. While a question such as Replace is open, those controls are disabled. The picker uses the same validation and reply path as a manual selection.

The `MeniscusFiles` and `MeniscusPicker` windows also expose Back, Forward and Address. Set Address to an absolute folder path or invoke it to go up one level. SelectionItem selects a file or folder, including multiple items when allowed. Invoke enters a folder or selects a file. FileType accepts a displayed name or a one-based index. Reacquire rows after changing folders or filters. A retained row whose path changed cannot select the new occupant. MeniscusDock exposes Start, ControlCenter and the visible dock entries through Invoke. While Start is open, Search accepts text via Value.

**Keeping a search result.** Start and the dock share the same saved pins. For an app, the launch key keeps its AppsFolder ID or shortcut path.
The dock can use the target program to find a running window while still launching the original shortcut with its arguments.

**Dock layout.** Each screen groups apps locally, at its own scale, before filling the overflow menu. The saved order and launch targets are independent of the number of slots that fit. Unfold the collections when cloning a screen or changing its size. The left and right edges use a clock button to open Control Center. The bottom edge also has space for individual status buttons.

**Settings backups.** About exports a versioned JSON file containing preferences and appearance. The paths of pinned files and custom icons may be private. Icons remain on disk. The first change on a UTC day saves the previous preferences under `%LOCALAPPDATA%\Meniscus\Settings backups`. Seven daily copies are kept. Import asks for confirmation, writes a separate pre-import backup and preserves this PC's integration, recording and update switches.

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
