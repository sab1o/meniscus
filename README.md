<p align="center"><img src="media/logo.png" alt="" width="104"></p>
<h1 align="center">Meniscus</h1>

<p align="center"><b>Windows 11, remade in liquid glass.</b><br>
Dock, launcher, file manager, task manager and more: a native desktop shell in Rust.</p>

<p align="center"><sub>It runs on top of Windows 11. Explorer keeps running underneath, and <a href="docs/INSTALLATION.md#going-back">going back</a> is easy.</sub></p>

<p align="center">
  <a href="https://github.com/sab1o/meniscus/releases/latest/download/Meniscus-Setup.exe"><img src="https://img.shields.io/badge/Download_for_Windows_11-3987e5?style=for-the-badge" alt="Download for Windows 11"></a>
</p>

<p align="center">
  <a href="https://github.com/sab1o/meniscus/releases/latest"><img src="https://img.shields.io/github/v/release/sab1o/meniscus?label=version&color=3987e5&labelColor=151b22" alt="Version"></a>
  <img src="https://img.shields.io/badge/setup-5_MB-3987e5?labelColor=151b22" alt="A setup of 5 MB">
  <img src="https://img.shields.io/badge/built_with-Rust-3987e5?labelColor=151b22" alt="Built with Rust">
  <img src="https://img.shields.io/badge/no-.NET,_no_Electron-3987e5?labelColor=151b22" alt="No .NET, no Electron">
</p>

<p align="center"><a href="#a-look-around">A look around</a> · <a href="#install">Install</a> · <a href="#how-fast">How fast</a> · <a href="#next-to-others">Next to others</a> · <a href="#what-it-touches">What it touches</a> · <a href="#building-it">Build</a></p>

<img src="media/desktop.png" alt="The dock and the launcher, whose glass bends the lake and the trees behind it" width="100%">

<!-- measured: stats -->
<table align="center">
  <tr>
    <td align="center" width="25%"><h2>15×</h2>as fast as Windows at copying 5,000 small files<br><a href="BENCHMARKS.md#copying">how</a></td>
    <td align="center" width="25%"><h2>2.6 ms</h2>median, to look a name up among 2.5 million<br><a href="BENCHMARKS.md#search">how</a></td>
    <td align="center" width="25%"><h2>52×</h2>as fast as <code>Compress-Archive</code>, with a ZIP 52 % larger<br><a href="BENCHMARKS.md#zip">how</a></td>
    <td align="center" width="25%"><h2>5 MB</h2>to download, all of it<br><a href="https://github.com/sab1o/meniscus/releases/latest">release</a></td>
  </tr>
</table>

<p align="center"><sub>Medians from one PC, measured with the newest code of Meniscus. The setup you download is 1.0.0, from before it.</sub></p>
<!-- /measured -->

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
    <td width="42%"><h3>Files</h3>Tabs, two panes, a preview, and archives that open like folders. Switch it on in Settings, and other apps open and save with it too.</td>
  </tr>
  <tr>
    <td width="58%"><img src="media/tasks.png" alt="Tasks on its performance page" width="100%"></td>
    <td width="42%"><h3>Tasks</h3>Processes, performance, services, startup and users, with charts for every core, disk and graphics card.</td>
  </tr>
</table>

### And the rest of the shell

| Part | What it does |
|---|---|
| **Dock** | in place of the taskbar, with live previews of windows |
| **Switcher** | Alt+Tab and Win+Tab with live pictures, and desktops you can name |
| **Screenshots** | draw on them, or copy the text out of them |
| **Instant Replay** | a shortcut saves what just happened, like a game clip. Off until you switch it on |
| **Viewer and video player** | for the pictures and films you open in Files |
| **Notepad, Run, clipboard history, emoji panel** | one of our own for each |

## Install

1. [Download the setup](https://github.com/sab1o/meniscus/releases/latest/download/Meniscus-Setup.exe) and open it. No administrator is needed.
2. Windows warns of an unknown publisher, as the setup has no certificate yet. [Check that it is ours](docs/INSTALLATION.md#check-the-setup),
   then **More info** and **Run anyway**.

It needs Windows 11 on a 64-bit Intel or AMD processor. It starts when you sign in, keeps itself up to date from the releases here, and
takes only what is signed with our key. You can switch both off in Settings, About.

**To get back to plain Windows,** uninstall it in Windows' Settings, Apps. The taskbar, and everything that Meniscus stood in for, is there again.
To [quit it only for now](docs/INSTALLATION.md#quit-it-for-now), end it in its own Tasks.

## How fast

<!-- measured: windows -->
<img src="media/windows.svg" alt="Next to Windows. Copy 5,000 files of 32 KB: Windows' engine 10.4 s; robocopy /MT:16 1.05 s; Meniscus 0.68 s. Copy 10,000 files of 4 KB: Windows' engine 20.7 s; robocopy /MT:16 2.07 s; Meniscus 1.41 s. Pack 5,000 files into a ZIP: Compress-Archive 7.56 s, 54 MB; tar 4.53 s, 54 MB; Meniscus 0.15 s, 82 MB. Unpack 5,000 files: Windows' ZIP folder 21.0 s; Expand-Archive 5.74 s; tar 1.27 s; Meniscus 2.91 s." width="100%">
<!-- /measured -->

<!-- measured: folder -->
Opening a folder of 1,000 files: its names and pictures are there after 172 ms. Of 100,000 files: after 171 ms.
<!-- /measured -->

**Why believe it?** [BENCHMARKS.md](BENCHMARKS.md) says on which PC, how often and against what, where we are slower, and what is not known
yet. [Every run](benchmarks/results) is kept, and [one command](benchmarks/README.md#measure-it-yourself) measures it all on your PC.

<details>
<summary><b>All measurements</b></summary>

<!-- measured: figures -->
| | The other | Meniscus | The other takes | Runs |
|---|--:|--:|--:|--:|
| Copy 5,000 files, Windows' engine | 10.4 s | **0.68 s** | 15× | 10 / 10 |
| Copy 5,000 files, `robocopy /MT:16` | 1.05 s | **0.68 s** | 1.5× | 10 / 10 |
| Copy 10,000 files, Windows' engine | 20.7 s | **1.41 s** | 15× | 10 / 10 |
| Copy 10,000 files, `robocopy /MT:16` | 2.07 s | **1.41 s** | 1.5× | 10 / 10 |
| Copy one file of 1 GB, Windows' engine | 0.32 s | **0.24 s** | 1.3× | 10 / 10 |
| Copy one file of 1 GB, `robocopy /MT:16` | 0.27 s | **0.24 s** | 1.1× | 10 / 10 |
| Pack 5,000 files, `Compress-Archive` (its ZIP 54 MB, ours 82 MB) | 7.56 s | **0.15 s** | 52× | 5 / 5 |
| Pack 5,000 files, `tar` (its ZIP 54 MB) | 4.53 s | **0.15 s** | 31× | 5 / 5 |
| Unpack 5,000 files, `tar` | 1.27 s | **2.91 s** | 0.4× | 5 / 5 |
| Unpack 5,000 files, `Expand-Archive` | 5.74 s | **2.91 s** | 2.0× | 5 / 5 |
| Unpack 5,000 files, Windows' ZIP folder | 21.0 s | **2.91 s** | 7.2× | 5 / 5 |
<!-- /measured -->

Medians. Windows' engine is the one that Explorer copies with, called without a window. Runs: of the other, then of ours.

</details>

## Next to others

<!-- measured: winrust -->
<img src="media/winrust.svg" alt="Next to WinRust, on two different PCs. Copy 5,000 small files, 160 MB: on their PC Windows 16.3 s, WinRust 2.30 s; on ours Windows 10.4 s, Meniscus 0.68 s. Copy one file of 1 GB: on their PC Windows 0.58 s, WinRust 0.60 s; on ours Windows 0.32 s, Meniscus 0.24 s." width="100%">
<!-- /measured -->

Every project measures on its own PC, with its own files, and stops the clock at its own moment. So search, ZIP and memory
[stand side by side with their sources](BENCHMARKS.md#next-to-others) instead of in one chart. Here is what each of them can do, as of December 2026.

<details>
<summary><b>Files next to RustyFiles</b></summary>

[RustyFiles](https://github.com/gelenmedya/rustyfiles) is a file manager first, and does more there. Files is one part of a whole shell.

| | Files in Meniscus | RustyFiles |
|---|:-:|:-:|
| Tabs, two panes, preview pane | ✓ | ✓ |
| ZIP, 7z, RAR and tar open like folders | ✓ | ✓ |
| Rename many at once, undo, folder sizes | ✓ | ✓ |
| Open and Save windows of other apps | ✓ | ✓ |
| Live liquid glass that bends what is behind it | ✓ | a glass backdrop |
| The shell around it | dock, launcher, control center and more | dock, Start and desktop, partly experimental |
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
| Instant Replay | ✓ | – |
| Weather, to-do list, timer, AI plan limits on the bar | – | ✓ |
| Screen readers | – | ✓ |
| Download | 5.2 MB setup | **3.6 MB**, one file |
| Memory, [counted differently](BENCHMARKS.md#memory) | about 125 MB on two screens, with Files waiting | **25 to 36 MB** on one screen |
| Languages | English | English, Polish |
| Source | here, no licence chosen yet | GPL-3.0 |

</details>

## What it touches

- **Windows:** the taskbar is hidden while Meniscus runs. `explorer.exe` is neither stopped nor replaced, and nothing of Windows is patched.
  Files, Open and Save windows and archives of other apps stay with Windows until you switch ours on.
  [Everything it changes](docs/INSTALLATION.md).
- **The network:** GitHub for updates, and a table of exchange rates once you type a currency. A web search opens in your browser. There is no
  account and no telemetry. [Everything it keeps and sends](docs/PRIVACY.md).
- **If it crashes,** a watchdog starts it again, or gives you Windows' taskbar back. [When something is wrong](docs/TROUBLESHOOTING.md).

### What it cannot do yet

- It speaks English only, and screen readers cannot read it.
- The setup has no Windows certificate, so SmartScreen warns.
- It was built and measured on one PC. On another graphics card or driver it can look or run differently:
  [tell us](https://github.com/sab1o/meniscus/issues/new/choose).
- The file search knows drives with NTFS only.

## Building it

In Git Bash, with [Rust, MinGW and Git](CONTRIBUTING.md#what-you-need):

    cargo fetch --locked   # once
    . dev/env.sh
    build                  # the program, and the library for Open and Save windows
    bash dev/tests.sh      # all tests

[CONTRIBUTING.md](CONTRIBUTING.md) has the rest: how to try what you built, a setup of your own, and [how it all fits together](docs/ARCHITECTURE.md).
What changed when is in the [changelog](CHANGELOG.md), and a hole in its safety goes [here](SECURITY.md).

There is no licence yet. Until there is one, the source is here to be read, and all rights stay with its author.
