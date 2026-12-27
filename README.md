<picture><source media="(prefers-reduced-motion: reduce)" srcset="media/desktop-dark.webp"><img src="media/banner.webp" alt="Thirteen seconds of Meniscus: Start bursts out of its button, words of glass bend a lake, menus, the control center in light and dark, Alt+Tab and the dock" width="100%"></picture>
<h1 align="center">Meniscus</h1>

<p align="center">A new desktop for Windows 11, made of liquid glass.<br>
Dock, Start, control center, files, tasks and more, in one small Rust program.</p>

<p align="center"><a href="https://github.com/sab1o/meniscus/releases/latest/download/Meniscus-Setup.exe"><picture><source media="(prefers-color-scheme: dark)" srcset="media/download-dark.svg"><img src="media/download-light.svg" alt="Download for Windows 11" height="48"></picture></a></p>

<p align="center"><sub><a href="https://github.com/sab1o/meniscus/releases/latest">Version 1.0.1</a> &nbsp;·&nbsp; 64-bit Intel and AMD &nbsp;·&nbsp; <a href="docs/INSTALLATION.md#going-back">Easy to remove</a></sub></p>

<br>

<picture><source media="(prefers-color-scheme: dark)" srcset="media/desktop-dark.webp"><img src="media/desktop-light.webp" alt="A desktop with Meniscus: Files, Notepad and the video player over a lake, the dock below them" width="100%"></picture>

<br><br>

<!-- measured: stats -->
<picture><source media="(prefers-color-scheme: dark)" srcset="media/figures-dark.svg"><img src="media/figures-light.svg" alt="14,000× as fast as dir /s at finding a file by its name; 12× as fast as Windows at copying 5,000 small files; 45× as fast as PowerShell at packing them into a ZIP; 0 % of the processor while nothing moves" width="100%"></picture>

<p align="center"><sub>Measured on one PC with 2.5 million files and folders. Our ZIP is 9 % larger, but 45× quicker to make. <a href="BENCHMARKS.md">All figures, and where we are slower</a></sub></p>
<!-- /measured -->

<br>

## Start

Press the Windows key and type. It finds your apps, files and settings, and works out sums, units and currencies on the way.

<img src="media/start.webp" alt="Start flows out of its button, turns 72 degrees Fahrenheit into 22.2 Celsius, and flows back" width="100%">

## Dock

Your apps and open windows, with live previews. Every menu grows out of the thing you clicked, and goes back into it.

<img src="media/dock.webp" alt="Icons in the dock rise under the mouse, and the menu of Calculator grows out of its icon" width="100%">

## Control center and clipboard

Wi-Fi, Bluetooth, sound, the brightness of every screen, music, focus, notifications and the calendar sit behind the clock. Win+V has everything you copied.

<p align="center">
<img src="media/control-center.webp" alt="The control center opens out of the clock and changes from dark to light and back" width="40%">
&nbsp;&nbsp;&nbsp;
<img src="media/clipboard.webp" alt="The clipboard history with texts, a picture, a link and a colour" width="40%">
</p>

## Copy the text out of a photo

As on your phone: drag over the words in any photo or screenshot and copy them. Read on your PC, nothing is sent anywhere.

<img src="media/words.webp" alt="A photo of a sign in a café: the Wi-Fi password on it is selected and copied, then all of its text lights up" width="100%">

## Files

Tabs, two panes, a preview, and archives that open like folders. Other apps can open and save with it too.

<img src="media/files.webp" alt="Files with a folder of photos: the menu of one of them opens under the mouse and closes again, its preview beside it" width="100%">

## Alt+Tab

<img src="media/switcher.webp" alt="Alt+Tab goes through four windows, each with its live picture" width="100%">

## Tasks

Processes, services, startup and users, and a chart for every core, disk and graphics card.

<img src="media/tasks.webp" alt="Tasks on its performance page" width="100%">

## And the small things

<p align="center">
<img src="media/notepad.webp" alt="Notepad with the emoji panel" width="49%">
<img src="media/player.webp" alt="The video player" width="49%">
<img src="media/edit.webp" alt="Drawing on a picture" width="49%">
<img src="media/replay.webp" alt="The settings of Instant Replay" width="49%">
</p>

- **Notepad** has tabs and keeps what you did not save. Win+. brings every emoji, there and everywhere.
- **The player** and **the viewer** open your films and photos.
- **Screenshots** can be drawn on, and the text in them copied.
- **51 languages**, the one of your Windows at first. Change it in Settings, under Look.
- **Instant Replay** keeps the last moments of your screen, and a key saves them. It is off until you want it.

<br>

## How fast

<!-- measured: windows -->
<picture><source media="(prefers-color-scheme: dark)" srcset="media/windows-dark.svg"><img src="media/windows-light.svg" alt="Next to what Windows has, shorter is better. Copy 5,000 small files: Meniscus 0.71 s; robocopy /MT:16 1.06 s; Windows' engine 8.25 s. Copy one file of 1 GB: Meniscus 0.25 s; robocopy /MT:16 0.27 s; Windows' engine 0.31 s. Pack 5,000 files into a ZIP: Meniscus 0.17 s, 59 MB; tar 4.65 s, 54 MB; Compress-Archive 7.87 s, 54 MB. Unpack 5,000 files: Meniscus 3.03 s; tar 1.40 s; Expand-Archive 6.07 s; Windows' ZIP folder 16.8 s." width="100%"></picture>
<!-- /measured -->

<br>

<sub>Medians of five runs on one PC, shorter is better. [How it was measured, every run, and where we are slower](BENCHMARKS.md).</sub>

### Next to others

How many times as fast as Windows each one is, on its own PC. The figures of [WinRust](https://github.com/HuhDept/WinRust) and
[RustyFiles](https://github.com/gelenmedya/rustyfiles) are the ones they publish.

<!-- measured: ahead -->
<picture><source media="(prefers-color-scheme: dark)" srcset="media/ahead-dark.svg"><img src="media/ahead-light.svg" alt="How many times as fast as what Windows has, each program on its own PC, longer is better. Find a file by its name: Meniscus 14,000×; WinRust 185×. Copy 5,000 small files: Meniscus 12×; WinRust 7.1×." width="100%"></picture>
<!-- /measured -->

<br>

<!-- measured: behind -->
RustyFiles is ahead at copying 10,000 files, 17× to our 11×, and unpacking a ZIP, 8.2× to our 5.5×. WinRust is ahead at packing one, 65× to our 45×. What the 45 ms of its search include, WinRust does not say.
<!-- /measured -->
[Every comparison, what each of them can do, and where the figures come from](BENCHMARKS.md#next-to-others).

### At rest

<!-- measured: rest -->
**7 MB** is what Task Manager shows for all of Meniscus while nothing moves: the dock, Start, the desktop, the watchdog, and Files ready to open.
It has asked Windows for 116 MB and hands back what it does not need right now, so the figure grows while you use it. Of the processor it takes 0 %.
<!-- /measured -->
[All of its memory](BENCHMARKS.md#memory).

## Install

1. [Download the setup](https://github.com/sab1o/meniscus/releases/latest/download/Meniscus-Setup.exe) and open it. It needs no administrator.
2. Windows warns of an unknown publisher, because the setup has no certificate yet. [Check that it is ours](docs/INSTALLATION.md#check-the-setup),
   then **More info** and **Run anyway**.

Meniscus starts when you sign in and updates itself from the releases here. You can switch both off.

To get plain Windows back, uninstall it in Windows' Settings, Apps. The taskbar and everything else is there again.

## What it touches

- **Windows.** The taskbar is hidden while Meniscus runs. `explorer.exe` keeps running, and nothing of Windows is patched. [Everything it changes](docs/INSTALLATION.md)
- **The network.** GitHub for updates, and exchange rates once you type a currency. No account, no telemetry. [Everything it keeps and sends](docs/PRIVACY.md)
- **A crash.** A watchdog starts it again, or gives you Windows' taskbar back. [When something is wrong](docs/TROUBLESHOOTING.md)

## Not there yet

- No support for screen readers.
- In Arabic, Hebrew, Persian and Urdu the windows are mirrored, but the dock, the launcher and the control center are not.
- No Windows certificate, so SmartScreen warns.
- Built and tested on one PC. If it looks wrong on yours, [tell us](https://github.com/sab1o/meniscus/issues/new/choose).
- The file search knows NTFS drives only.

## Build it

In Git Bash, with [Rust, MinGW and Git](CONTRIBUTING.md#what-you-need):

```bash
cargo fetch --locked
. dev/env.sh
build
bash dev/tests.sh
```

[Contributing](CONTRIBUTING.md) &nbsp;·&nbsp; [How it fits together](docs/ARCHITECTURE.md) &nbsp;·&nbsp; [Changes](CHANGELOG.md) &nbsp;·&nbsp; [Security](SECURITY.md) · [MIT license](LICENSE)
