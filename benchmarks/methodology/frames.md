# Frames

How soon a panel answers a key, and how long each of its frames takes. This presses real keys, so it only runs when asked for, waits until
the PC was left alone for a minute, and stops when somebody comes back.

Meniscus itself writes down each frame when `MENISCUS_TIMES` names a file. For that it is started again, and afterwards once more without it.

- **First time** and **again** are told apart: the launcher, the control center and the menu of tools, once and then ten times. Typing three
  letters into the search as well.
- **From the key to the first frame** ends when that frame has been handed to Windows. The screen shows it up to two refreshes later.
- **Frame** is the time for making and showing one. Too late means longer than the screen waits: 16.7 ms at 60 Hz, and that of the screen it
  ran on. A frame in time can still come late to the eye, when Windows' compositor is busy.
- While it writes down its frames, Meniscus does not follow the pointer over the dock. So hovering is not measured.

`dev/benchmark-frames.ps1`, or `dev\benchmark.ps1 -Only frames`.
