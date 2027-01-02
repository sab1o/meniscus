# Installing, and going back

What Meniscus puts on your PC, what it changes while it runs, and how to undo all of it. Everything here was checked against the source.

[Check the setup](#check-the-setup) · [What it installs](#what-it-installs) · [What it changes while it runs](#what-it-changes-while-it-runs) ·
[Keys](#keys) · [What you can switch on](#what-you-can-switch-on) · [Updates](#updates) · [Going back](#going-back)

## Check the setup

It needs Windows 11 on a 64-bit Intel or AMD processor. It installs for you alone, without an administrator.

**Windows warns of an unknown publisher.** That is true: the setup has no code-signing certificate, which is what tells Windows who made a
program. Do not switch SmartScreen or Defender off for it. Check that you have the file that was published here instead, in PowerShell:

```powershell
Get-FileHash "$HOME\Downloads\Meniscus-Setup.exe"
```

| Version | Size | SHA-256 of `Meniscus-Setup.exe` |
|---|--:|---|
| [1.2.0](https://github.com/sab1o/meniscus/releases/tag/v1.2.0) | 4,977,152 bytes | `74011eac302b79a2bf4f2970184133f35ea5a16b4a12493597b0123ee0011ed7` |
| [1.1.5](https://github.com/sab1o/meniscus/releases/tag/v1.1.5) | 4,823,040 bytes | `ca09c038ba06abcece29fb960b3d255af41d3d73ecf140d0afe6224caf73671d` |
| [1.1.4](https://github.com/sab1o/meniscus/releases/tag/v1.1.4) | 4,832,768 bytes | `53e52e54a2352e78c4911192b4bbd5bae9c50fa6aaef27eb322da2b04ab36aae` |
| [1.1.3](https://github.com/sab1o/meniscus/releases/tag/v1.1.3) | 4,832,256 bytes | `a3afc1a5b6e5f1f423b107270f3e0d619b4ba76322317dbbf4681f6c4f0e5da9` |
| [1.1.2](https://github.com/sab1o/meniscus/releases/tag/v1.1.2) | 4,828,160 bytes | `46eb8e6bff8900f7ccca1213d7d877f13a73a90e612b66f4f92e1e23f0369ce7` |
| [1.1.1](https://github.com/sab1o/meniscus/releases/tag/v1.1.1) | 4,826,112 bytes | `f3d469841aa288d0a46ae76d3f8df779ac1d17fa8c2853a6602e7ab90e3c3267` |
| [1.1.0](https://github.com/sab1o/meniscus/releases/tag/v1.1.0) | 4,792,320 bytes | `b032e4962542666ed0c81baa9c16c3d953bed44f8eb430e5fd03acd55de57e88` |
| [1.0.3](https://github.com/sab1o/meniscus/releases/tag/v1.0.3) | 4,709,376 bytes | `61734f780819871da10512500ee1d9fa001ffe8283fb0431319c08afc6f09e0a` |
| [1.0.2](https://github.com/sab1o/meniscus/releases/tag/v1.0.2) | 4,702,208 bytes | `cc0a7eb886593fecf2fc6f1e8f5bef656b681ab9134a2957a02717b008faf3ae` |
| [1.0.1](https://github.com/sab1o/meniscus/releases/tag/v1.0.1) | 6,221,312 bytes | `6d27f0348382234f019ea9d8364babfba69c9d718b33db832776e86fe49e7663` |
| [1.0.0](https://github.com/sab1o/meniscus/releases/tag/v1.0.0) | 6,118,912 bytes | `37c5ed1eb92d42962c3738a1b42a82374913a164d7e7a902f72c573b2faef354` |

GitHub shows the same sum beside each file of a release. If yours differs, do not open it. The sum says that the file is the one from here. It does
not say who made it, which only a certificate could.

## What it installs

| Where | What |
|---|---|
| `%USERPROFILE%\Meniscus` | the program, the library for Open and Save windows, and the setup, which removes it later |
| `%LOCALAPPDATA%\Meniscus` | your settings and [what it remembers](PRIVACY.md#what-stays-on-your-pc) |
| Start menu | "Meniscus" |
| Windows' list of apps | an entry to uninstall it, for your account only |
| Task Scheduler | the task "Meniscus", which starts it when you sign in, with no more rights than you have. Where Windows refuses that, a shortcut in the Startup folder |

An update swaps the program in one go. If that fails, the old one stays.

## What it changes while it runs

- **The taskbar is hidden**, on all screens, and its place is free for windows. When Meniscus ends, it is back.
- **`explorer.exe` keeps running.** It is neither replaced nor changed, and the setting for Windows' shell is not touched.
- **Windows' own Start, search and quick settings** keep running, unseen. When they have done nothing for a while, Meniscus asks Windows to take back the
  memory that they hold.
- **Icons near the clock** are told to Windows' taskbar as always. Meniscus listens in, and passes everything on.
- **Notifications** come from the dock instead of from Windows. That can be switched off in Settings.
- Some switches in its Settings are Windows' own, as clipboard history, file name endings and window animations. They change Windows, and
  stay that way after Meniscus is gone.

Two processes look after each other: the dock, and a watchdog that looks at it every four seconds. When the dock crashes, or does not answer
three times, it is started again. After four ends within two minutes the watchdog gives up and brings Windows' taskbar back.

## Keys

While it runs, these open something of Meniscus. All others go to Windows as always.

| Keys | What they open |
|---|---|
| Win, Win+S, Win+Q | launcher and search |
| Alt+Tab, Win+Tab | switcher |
| Win+E | Files |
| Win+D | the desktop |
| Win+I | Settings |
| Win+A, Win+N | control center |
| Win+X | menu of tools |
| Win+V | clipboard history |
| Win+0 to 9, with Shift for a new window; Win+T; Win+B | apps in the dock, and the corner with the clock |
| Volume keys | our volume display |
| Win+R, Win+. and Win+; | run box, emoji. Can be switched off |
| Win+Shift+S, Print Screen | screenshots. Can be switched off |
| Ctrl+Shift+Esc | Tasks. Can be switched off |
| Win+Alt+G | saves a replay, only while Instant Replay is on |

Where a program runs as an administrator, Windows does not tell Meniscus about keys, and its own Start opens.

## What you can switch on

None of these is on after installing. **Settings, General** opens then and has most of them on one page.

- **Settings, Files, "Open folders and archives in Files":** folders that other programs open, and .zip, .7z, .rar, .tar, .gz, .tgz, .bz2, .xz, .zst and .cab.
  Meniscus remembers what they opened with and gives it back. Some kinds Windows then asks you about once.
- **Settings, Notepad, "Open text files in Notepad":** .txt, .log, .md, .ini, .cfg and .nfo, in the same way.
- **Settings, Files, "Use Files in Open and Save windows":** other programs then load a small library, `meniscus_dialog.dll`, that opens Files in
  place of Windows' window. Where a program adds something of its own to that window, or ours does not come up, it gets Windows' one.

These three are written for your account only, and undone when you switch them off or uninstall.

- **Settings, General, "Messages and questions of other apps":** the small windows in which other programs ask or tell something, in glass. Meniscus reads them
  from outside and presses on them what you choose on ours. What it cannot read whole stays as Windows shows it.
- **Settings, Clean up Windows:** ten switches of Windows itself, from tips and ads to error reports and Recall.
  Nothing changes until you click Apply. For those that belong to the whole PC Windows asks for an administrator. Meniscus remembers how it was, and
  puts it back when you uninstall it.

## Updates

Every six hours or so Meniscus asks GitHub whether there is a new version. It downloads one only from the releases of this project, and installs it
only when

1. the list that names it is signed with our key, whose public half is [in the source](../release/key.pub) and built into the program, and
2. the setup has exactly the size and the SHA-256 that the list says, looked at again right before it starts.

This is our own signature (ECDSA with P-256), not a certificate of Windows. It keeps a false update out once Meniscus is installed. It says nothing to
Windows about the first setup you download.

It goes in by itself once you were away for ten minutes with no window of Meniscus open. **Settings, About:** switch off "Install updates
while I'm away" and it only tells you, or "Check for updates automatically" and it asks GitHub only when you click.

## Going back

### Quit it for now

1. Press Ctrl+Shift+Esc for Tasks.
2. End Meniscus there and choose **Quit**.

The dock closes and Windows' taskbar is back. Start it again from Windows' Start menu. To keep it from starting when you sign in, switch
off **Settings, General, "Start when you sign in"**.

If you switched our Tasks off, end the programs called Meniscus in Windows' Task Manager. Ended by force and all at once, it cannot bring the
taskbar back: [what to do then](TROUBLESHOOTING.md#the-taskbar-is-gone).

### Uninstall it

Windows' Settings, Apps, Installed apps, Meniscus, **Uninstall**. Or:

```powershell
& "$HOME\Meniscus\Meniscus-Setup.exe" --remove
```

It ends Meniscus, brings the taskbar back, gives folders, archives, text files and Open and Save windows back, and takes away the program, the task, the
shortcuts and its index of file names.

**What stays:**

- `%LOCALAPPDATA%\Meniscus` with your settings, what it remembers, and text in its notepad that you did not save. Delete the folder and all of it is gone.
- Screenshots and replays that you kept.
- `%TEMP%\Meniscus-Remove.exe`, a copy of the setup that did the removing, and a library called `meniscus_dialog.dll.old-1` where a program still used
  it. Both can be deleted after the next start.
