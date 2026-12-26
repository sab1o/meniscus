<h1 align="center">Meniscus</h1>

<p align="center"><b>A new face for Windows 11, made of liquid glass.</b><br>
Dock, launcher, file manager, task manager and more, written from scratch in Rust. One setup of 12 MB, no .NET, no Electron.</p>

<p align="center"><a href="https://github.com/sab1o/meniscus/releases/latest/download/Meniscus-Setup.exe"><b>Download for Windows 11 (64-bit)</b></a></p>

<img src="media/desktop.png" alt="The dock and the launcher over a wallpaper of hills, which their glass bends" width="100%">

<table align="center">
  <tr>
    <td align="center" width="25%"><h3>1.4 ms</h3>to search 2.4 million file names</td>
    <td align="center" width="25%"><h3>50×</h3>faster zipping than <code>Compress-Archive</code></td>
    <td align="center" width="25%"><h3>9×</h3>faster copying of small files than Windows</td>
    <td align="center" width="25%"><h3>62 ms</h3>until a folder of 10,000 files is on screen</td>
  </tr>
</table>

<sub>Measured on one PC, with everything that speaks against us too: [see below](#how-fast).</sub>

<table>
  <tr>
    <td width="60%" valign="top"><img src="media/launcher.gif" alt="The pointer runs along the dock, the launcher grows out of it and turns 5 ft 11 in into centimetres" width="100%"></td>
    <td width="40%" valign="top"><img src="media/control-center.gif" alt="The control center opens out of the clock" width="100%"></td>
  </tr>
</table>

## What it replaces

| In Windows | In Meniscus |
|---|---|
| Taskbar | A glass **dock** with previews of windows |
| Start and Search | A **launcher** that finds apps, files and settings, and does sums, units and currencies |
| Quick settings, notifications, calendar | One **control center**: Wi-Fi, Bluetooth, sound, brightness, music, focus |
| File Explorer | **Files**: tabs, two panes, archives that open like folders |
| Task Manager | **Tasks**: processes, performance, services, startup |
| Alt+Tab and Win+Tab | A **switcher** with live pictures, and desktops you can name |
| Snipping Tool | **Screenshots** you can draw on and copy text out of |
| Photos and Media Player | A **viewer** and a **video player** |
| Notepad, Run, clipboard history, emoji panel | One of our own for each |
| Game Bar clips | **Instant replay**: a shortcut saves what just happened |
| Open and Save windows of other apps | Files, in the same glass |

It runs on top of Windows. `explorer.exe` is neither stopped nor replaced, and uninstalling brings everything back.

<img src="media/files.png" alt="Files on a made-up folder of a trip to Lisbon" width="100%">
<img src="media/tasks.png" alt="Tasks on its performance page, with made-up numbers" width="100%">

## How fast

Ryzen 7 9700X, SSD, Windows 11, Defender on. Medians, except where it says so.

| | Windows | Meniscus | |
|---|--:|--:|---|
| Copy 10,000 small files (40 MB) | 22.4 s | **2.4 s** | 9× faster |
| Copy 5,000 files (160 MB) | 10.7 s | **1.1 s** | 9× faster |
| Pack those 5,000 into a ZIP | 7.8 s, one run | **0.15 s** | 50× faster than `Compress-Archive`; our ZIP is half as large again |
| Unpack 5,000 files | 21.8 s | **3.0 s** | 7× faster than Explorer's way; `tar` is about as fast as we are |

### Next to other shells and file managers

Their numbers are the ones they publish, from **their own PCs and with their own test files**; we have not run them here. Read it as a
rough picture and not as a race.

| | Meniscus | [RustyFiles](https://github.com/gelenmedya/rustyfiles) | [WinRust](https://github.com/HuhDept/WinRust) |
|---|--:|--:|--:|
| Search file names | **1.4 ms** ¹ | 380 ms ¹ | 45 ms |
| Open a folder (1,000 files; WinRust does not say) | 62 ms ² | **52 ms** ² | 60 ms |
| Open a folder of 100,000 files | **93 ms** ² | 101 ms ² | |
| Copy 10,000 small files (40 MB) | 2.4 s, one drive | **1.0 s**, between two | |
| Pack 5,000 files into a ZIP | **0.15 s** | | 0.75 s |
| Memory | about 200 MB ³ | 52 MB ³ | **46 MB** |

<sub>¹ Ours is the search alone, theirs (RustyFiles) until the results on screen stopped changing, over 3.6 million names.
² With the app waiting in the background. Ours until the window is on screen; its opening animation is over after about half a second.
Theirs until the list stands still.
³ Ours is all of the shell, and 100 MB more with instant replay on: live glass keeps pictures of what it bends. RustyFiles is
one window of its file manager.</sub>

### Files next to RustyFiles

RustyFiles is a file manager first, and does more there. Files is one part of a whole shell.

| | Files in Meniscus | RustyFiles |
|---|:-:|:-:|
| Tabs, two panes, preview pane | ✓ | ✓ |
| ZIP, 7z, RAR and tar open like folders | ✓ | ✓ |
| Rename many at once, undo, folder sizes | ✓ | ✓ |
| Open and Save windows of other apps | ✓ | ✓ |
| Live liquid glass that bends what is behind it | ✓ | a glass backdrop |
| Control center, notifications, instant replay | ✓ | – |
| Colour tags, FTP and SFTP, treemap, format conversion | – | ✓ |
| macOS and Linux | – | ✓ |
| Languages | English | 49 |

Measure it yourself: `dev/lists.ps1`, `dev/pack.ps1`, `dev/window.ps1`, and the tests `copying`, `against_windows` and, in
`crates/seek`, `speed`.

## Good to know

- The setup is not signed with a certificate yet, so Windows warns of an unknown publisher.
- Installed copies update themselves from the releases here, and take only what is signed with our key. That can be turned off in
  Settings, About.
- Every picture on this page is drawn by Meniscus itself, with made-up apps and files.

## Building it

    . dev/env.sh        # Git Bash: what the build needs
    build               # the program and the library for Open and Save windows
    bash dev/tests.sh   # all tests
    bash dev/media.sh   # the pictures on this page

Install what you built, in a real terminal: `powershell -NoProfile -ExecutionPolicy Bypass -File dev\update.ps1`. `dev\install.ps1
-Remove` takes it away again.
