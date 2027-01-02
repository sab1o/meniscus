# What it keeps and what it sends

Meniscus has no account, no telemetry and no server of its own. But a shell sees a lot of what you do, so here is what it does with it. All of this was
checked against the source.

## What stays on your PC

In `%LOCALAPPDATA%\Meniscus`, readable for you and for every program that runs as you. Nothing there is encrypted.

| File | What is in it |
|---|---|
| `meniscus.json` | your settings, with pinned apps and folders |
| `names` | the names of all files on your drives, for the search. Not what is in them |
| `learned.txt` | what you typed into the search and what you picked. **Settings, Start menu** switches that off and forgets it |
| `opened.txt`, `views.txt`, `picked.txt` | which apps you opened last, how folders are shown, what you opened folders with |
| `run.txt` | what you typed into the run box. **Settings, Start menu** clears it |
| `films.txt` | films you watched in the player, and where you stopped |
| `notepad.json` | open tabs of the notepad, **with text that you did not save** |
| `first`, `icons.bin`, `rates.json` | small pictures of windows and icons, and exchange rates |
| `meniscus.log` | errors. No text you typed |
| `update*` | what is known about the newest version |

**Clipboard history** is Windows' own. Meniscus shows it and keeps nothing of it.
**Notifications** are read from Windows and shown. Meniscus writes none of them down.
**Messages and questions of other apps** are read to be shown in glass, if you switch that on, and not kept.
**Text in screenshots** is read by Windows, on your PC.
**Screenshots** go to the clipboard, and to Pictures, Screenshots unless you switch that off.

## Instant Replay

It is off until you switch it on. Then it films your screen all the time, whatever is on it, and keeps the last 30 seconds, or as long as you set, in memory.
Nothing is written until you press the shortcut. That film goes to Videos, Replays.

It records the sound of the PC. **Your microphone is off** until you switch it on as well. Windows shows when it is in use.

## What goes over the network

| Where | When | What it learns |
|---|---|---|
| `github.com`, and the servers GitHub keeps its files on | every six hours or so, or only when you click, as you set it | that somebody at your address asks for the newest version. Sent as "Meniscus", with no number of your PC |
| `open.er-api.com` | once a day at most, and only after you typed a currency into the search | that somebody at your address wants a table of all rates. Not what you typed |

These are the two that a search of the source finds. Neither gets a cookie. As with every website, both see your internet address.

**A web search** happens in your browser, once you pick that row or press Enter where nothing else is found. What you typed then goes to Google, or
to whom you choose. **Settings, Start menu** switches both off.

Windows, your browser, and apps you open through Meniscus do on the network what they always do.

## Before you post a picture

Screenshots of a desktop show names, files and messages. Look at them before you put one into an issue here: anybody can see it.
