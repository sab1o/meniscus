# Changes

## Not released yet

- Pages about [installing and going back](docs/INSTALLATION.md), [what it keeps and sends](docs/PRIVACY.md), [when something is wrong](docs/TROUBLESHOOTING.md),
  [how it fits together](docs/ARCHITECTURE.md) and [working on it](CONTRIBUTING.md)
- A [benchmark runner](benchmarks/README.md) that compares every file it copies and packs, with its method and every result in the open
- Taken back: "15× faster" for 10,000 files, which put two measurements from different runs together. Next to `robocopy` it is 1.5×, side by side
- Opening a folder: names and pictures of 1,000 files are there after 172 ms instead of 251, of 100,000 after 171 instead of 297
  ([before](benchmarks/results/2026-12-26-release-1.0.0-folders/SUMMARY.md), [after](benchmarks/results/2026-12-26-next-folders-memory/SUMMARY.md))
- All windows of Files share one process: with four of them open 87 MB instead of 288 of private commit, and 39 MB instead of 78 on the
  graphics card. Should it crash, their folders are opened again
- The glass of the dock takes about 17 MB less of the graphics card per screen while the dock is used
- A folder of new photos shows its pictures four times as fast: 40 of 12 megapixels in 0.24 s instead of 1.03 s
- Searching all files: one letter, several words or an ending like `.dll` is answered up to twice as fast, in 2 to 9 ms among
  2.5 million names
- Searching with a word typed wrong finds all there is: names close to it in several places pushed others out of a long list
- Screenshots and other PNGs have their pictures up to ten times as fast, from the top of the page down
- Pictures of half-clear files are no longer too bright
- The wallpaper is on the graphics card once, not twice, on Windows 11: about 3 MB less at rest with one screen, 8 MB with two
- Copying many folders in folders takes a fifth less time, and a folder moved to another drive keeps its date
- Instant Replay films in the dock, with the graphics device that is there already, and sees the screen in a lighter way: about
  29 MB of the graphics card instead of 51. Should the dock ever crash, it films in a process of its own again
- Emoji from the panel go only into the window it was opened from, letters typed with AltGr no longer run shortcuts, and a
  network drive that is switched off no longer stops the window of Files
- A new wallpaper in Windows is seen at once, without a restart, and it lies as Windows is set to lay it: filled, fitted, stretched,
  in the middle or in tiles, with the colour of the desktop beside it
- Searching inside files: a word at the end of one line of 4 MB is found in 1.6 ms instead of 24, with next to no memory for it
- Instant Replay gives back the 30 MB of the graphics card that a busy moment takes
- Windows fade in without a stop while they still load
- Settings for the speed of animations, for icons that keep still, and for the dock, the launcher and Alt+Tab on the main screen only
- "Copy as path" in the first menu of a file, and "Edit" of a script opens our Notepad
- The benchmark of folders took a wrong dot for the ground of the list. It is mended, and says what it measures: names and pictures

## [1.0.0](https://github.com/sab1o/meniscus/releases/tag/v1.0.0), 26 December 2026

The first public version, for Windows 11 on 64-bit Intel and AMD processors.

- Dock, launcher, control center, switcher, notifications, volume display and desktop, in live liquid glass
- Files, with tabs, two panes, a preview, archives that open like folders, and Open and Save windows for other apps
- Tasks, Settings, Notepad, a viewer for pictures and a player for films
- Screenshots with text recognition, clipboard history, run box, emoji and Instant Replay
- A setup without an administrator, updates that are signed, and a watchdog

`Meniscus-Setup.exe`: 5,213,184 bytes, SHA-256 `ebe60f858087760d0b81016c480a381b8b36f8d417cb6e6887042c47bb5cc1df`. It has no Windows certificate, so Windows warns of an
unknown publisher.
