# When something is wrong

## The taskbar is gone

It is hidden while Meniscus runs, and comes back when Meniscus ends. When all of it was ended by force at the same moment, nobody was left to bring it back.

1. Press Win, or Ctrl+Shift+Esc and then "Run new task", and start `%USERPROFILE%\Meniscus\Meniscus.exe`. The dock is there again.
2. [Quit it](INSTALLATION.md#quit-it-for-now) if you want Windows' taskbar.

If Meniscus does not start any more: in Task Manager, choose **Windows Explorer** and **Restart**. It makes its taskbar anew.

## The dock does not come up, or comes and goes

After four crashes within two minutes Meniscus stops trying, and Windows' taskbar is back. What happened stands in `%LOCALAPPDATA%\Meniscus\meniscus.log`.

- Install the newest driver for your graphics card, from its maker.
- Start Meniscus again from the Start menu.
- If it still does not work, [tell us](https://github.com/sab1o/meniscus/issues/new/choose), with the last lines of that file. Read them first: a path can have
  your name in it.

## Something looks or runs badly

- Switch **Settings, Appearance, "Animations in Meniscus"** off and see whether that changes it.
- With two graphics cards, note which one your screen is plugged into. Tell us both, and the driver.
- A game or film in full screen has the dock out of the way by itself.

## The search finds nothing, or not everything

- After installing, the names of your files are read once. Give it a minute.
- It knows drives with NTFS. Network drives, and sticks with FAT or exFAT, are not in it.
- What belongs to programs comes last, and in some places only by its whole name.

## A program's Open window is still Windows'

Some programs add things of their own to that window. They keep Windows' one. With others, close the program and open it again.

## An update does not come

It goes in when you were away for ten minutes and no window of Meniscus is open. **Settings, About, Check now** says what the matter is.

## It will not install

- A setup that is not [ours](INSTALLATION.md#check-the-setup) should not be opened.
- A running program that uses the library for Open and Save windows does not stop it: the old library is put aside.
- If installing fails half way, what was there before is put back.

## Start over

Quit Meniscus, rename `%LOCALAPPDATA%\Meniscus`, and start it again. Your settings are then as on the first day. The renamed folder still has the old ones.
