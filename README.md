<p align="center"><img src="media/logo.png" alt="" width="104"></p>
<h1 align="center">Meniscus</h1>

<p align="center"><b>Windows 11, remade in liquid glass.</b><br>
Dock, launcher, file manager, task manager and more. Written from scratch in Rust.</p>

<p align="center">
  <a href="https://github.com/sab1o/meniscus/releases/latest/download/Meniscus-Setup.exe"><img src="https://img.shields.io/badge/Download_for_Windows_11-3987e5?style=for-the-badge" alt="Download for Windows 11"></a>
</p>

<p align="center">
  <a href="https://github.com/sab1o/meniscus/releases/latest"><img src="https://img.shields.io/github/v/release/sab1o/meniscus?label=version&color=3987e5&labelColor=151b22" alt="Version"></a>
  <img src="https://img.shields.io/badge/setup-5_MB-3987e5?labelColor=151b22" alt="A setup of 5 MB">
  <img src="https://img.shields.io/badge/built_with-Rust-3987e5?labelColor=151b22" alt="Built with Rust">
  <img src="https://img.shields.io/badge/no-.NET,_no_Electron-3987e5?labelColor=151b22" alt="No .NET, no Electron">
</p>

<p align="center"><a href="#a-look-around">A look around</a> · <a href="#how-fast">How fast</a> · <a href="#next-to-others">Next to others</a> · <a href="#install">Install</a> · <a href="#building-it">Build</a></p>

<img src="media/desktop.png" alt="The dock and the launcher, whose glass bends the lake and the trees behind it" width="100%">

<table align="center">
  <tr>
    <td align="center" width="25%"><h2>1.5 ms</h2>to search 2.4 million files by name</td>
    <td align="center" width="25%"><h2>15×</h2>faster than Windows at copying small files</td>
    <td align="center" width="25%"><h2>54×</h2>faster zipping than <code>Compress-Archive</code></td>
    <td align="center" width="25%"><h2>5 MB</h2>to download, all of it</td>
  </tr>
</table>

## A look around

The glass is real: it bends, blurs and lights whatever is behind it, live, while it moves.

<table>
  <tr>
    <td width="58%"><img src="media/launcher.gif" alt="The launcher grows out of the dock and turns 72 degrees Fahrenheit into Celsius" width="100%"></td>
    <td width="42%"><h3>Launcher</h3>One key finds your apps, files and settings. It also does sums, units and currencies while you type.</td>
  </tr>
  <tr>
    <td width="58%"><img src="media/control-center.gif" alt="The control center opens out of the clock" width="100%"></td>
    <td width="42%"><h3>Control center</h3>Wi-Fi, Bluetooth, sound, brightness, music, focus, notifications and the calendar, all in one place behind the clock.</td>
  </tr>
  <tr>
    <td width="58%"><img src="media/menu.png" alt="The menu of a right click in Files" width="100%"></td>
    <td width="42%"><h3>Files</h3>Tabs, two panes, a preview, and archives that open like folders. Other apps get it too when they open or save something.</td>
  </tr>
  <tr>
    <td width="58%"><img src="media/tasks.png" alt="Tasks on its performance page" width="100%"></td>
    <td width="42%"><h3>Tasks</h3>Processes, performance, services, startup and users, with charts for every core, disk and graphics card.</td>
  </tr>
</table>

### And the rest of the shell

| | |
|---|---|
| **Dock** | in place of the taskbar, with live previews of windows |
| **Switcher** | Alt+Tab and Win+Tab with live pictures, and desktops you can name |
| **Screenshots** | draw on them, or copy the text out of them |
| **Instant replay** | a shortcut saves what just happened, like a game clip |
| **Viewer and video player** | in place of Photos and Media Player |
| **Notepad, Run, clipboard history, emoji panel** | one of our own for each |

It runs on top of Windows: `explorer.exe` is neither stopped nor replaced, and uninstalling brings everything back.

## How fast

<img src="media/windows.svg" alt="Next to Windows. Copy 10,000 small files: Explorer 21.4 s, robocopy 2.1 s, Meniscus 1.4 s. Pack 5,000 files into a ZIP: Compress-Archive 7.6 s, tar 4.5 s, Meniscus 0.14 s." width="100%">

<details>
<summary><b>All measurements</b></summary>

| | Windows | Meniscus | |
|---|--:|--:|---|
| Copy 10,000 small files (40 MB) | 21.4 s | **1.4 s** | 15× faster; `robocopy /MT:16` takes 2.1 s |
| Copy 5,000 files (160 MB) | 10.6 s | **0.72 s** | 15× faster |
| Copy one file of 1 GB | 0.26 s | **0.24 s** | about the same |
| Pack those 5,000 into a ZIP | 7.6 s, one run | **0.14 s** | 54× faster than `Compress-Archive`; our ZIP is half as large again |
| Unpack 5,000 files | 21.8 s | **3.0 s** | 7× faster than Explorer's way; `tar` is about as fast as we are |

Opening a folder of 1,000 files in Files: the window is there after 33 ms, its names can be read after 115 ms, or after 240 ms when
nobody was near the dock before.

Measure it yourself: `dev/lists.ps1`, `dev/pack.ps1`, `dev/window.ps1`, and the tests `copying`, `small_ones`, `against_windows` and,
in `crates/seek`, `speed`.

</details>

## Next to others

<img src="media/winrust.svg" alt="Next to WinRust. Search all of C: 45 ms, Meniscus 1.5 ms. Copy 5,000 files: 2.3 s, Meniscus 0.72 s. Pack 5,000 files into a ZIP: 0.75 s, Meniscus 0.14 s. Copy one file of 1 GB: 0.60 s, Meniscus 0.24 s." width="100%">

Other PCs and other test files make other times, so here is each next to Windows on its own PC as well, with what they do better.

| | Meniscus | [WinRust](https://github.com/HuhDept/WinRust) | [RustyFiles](https://github.com/gelenmedya/rustyfiles) |
|---|--:|--:|--:|
| Search file names | **1.5 ms** ¹ | 45 ms | 380 ms ¹ |
| Copy 5,000 files, 160 MB | **0.72 s**, 15× Windows | 2.3 s, 7× Windows | |
| Copy 10,000 small files | 1.4 s, 15× Windows | | **1.0 s**, 17× Windows ² |
| Pack 5,000 files into a ZIP | **0.14 s**, 54× Windows | 0.75 s, **64×** Windows | |
| Open a folder | 115 ms ³ | 60 ms | **52 ms** |
| Memory | about 125 MB ⁴ | **46 MB**, 99 MB with its search index | 52 MB, one window |

<sub>¹ Ours is the search alone, RustyFiles' until the results on screen stopped changing, over 3.6 million names.
² Between two drives; ours on one. `robocopy /MT:16` takes 1.0 s on their PC and 2.1 s on ours.
³ Until the names can be read; the window is there after 33 ms. RustyFiles' until the list stands still; WinRust does not say.
⁴ The whole shell on two screens. Live glass keeps pictures of what it bends. Instant replay takes 100 MB more while it is on.</sub>

<details>
<summary><b>Files next to RustyFiles</b></summary>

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

</details>

<details>
<summary><b>Meniscus next to Smooth</b></summary>

[Smooth](https://github.com/fursonek/smooth) is a bar, Start, Alt+Tab and quick settings, also in Rust. Its numbers are the ones it
publishes for 0.5, from its author's own PC.

| | Meniscus | Smooth |
|---|:-:|:-:|
| Bar, Start, search, Alt+Tab, quick settings | ✓ | ✓ |
| Clipboard history, screenshots you can draw on | ✓ | ✓ |
| Glass | bends what is behind it, live | live blur, coloured by the wallpaper |
| File manager, Open and Save windows of other apps | ✓ | – |
| Task manager | ✓ | – |
| Photo viewer, video player, notepad | ✓ | – |
| Instant replay | ✓ | – |
| Weather, to-do list, timer, AI plan limits on the bar | – | ✓ |
| Screen readers | – | ✓ |
| Download | 5.2 MB setup | **3.6 MB**, one file |
| Memory | about 125 MB on two screens, with Files waiting | **25 to 36 MB** on one screen |
| Languages | English | English, Polish |
| Source | on GitHub, no licence chosen yet | GPL-3.0 |

</details>

## Install

1. [Download the setup](https://github.com/sab1o/meniscus/releases/latest/download/Meniscus-Setup.exe) and open it.
2. Windows warns of an unknown publisher, as the setup is not signed with a certificate yet. **More info**, then **Run anyway**.

It keeps itself up to date from the releases here, and takes only what is signed with our key. You can turn that off in Settings,
About.

## Building it

    . dev/env.sh        # Git Bash: what the build needs
    build               # the program and the library for Open and Save windows
    bash dev/tests.sh   # all tests

Install what you built, in a real terminal: `powershell -NoProfile -ExecutionPolicy Bypass -File dev\update.ps1`. `dev\install.ps1
-Remove` takes it away again.
