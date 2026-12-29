<!-- org.byo.RemoteDesktop | sf:display | screen sharing, VNC, remote control, SSH, computer -->
# Remote Desktop

See and control the screen of another computer.

## Add a computer

Press ⌘N, enter the address, and choose a type:

| Type | What you see | What the other computer requires |
|---|---|---|
| Separate session | A desktop of your own, which keeps running after you disconnect | BYO/OS and an SSH server |
| Shared screen | The screen that people see there. Someone there has to allow it | BYO/OS and an SSH server |
| VNC | The screen of a Mac or another computer | A VNC server |

## Use your linked devices

Devices that you’ve linked in Devices are in the list by themselves. Select one, then choose from the Computer menu:

- *Connect* shows its screen. You may have to allow it there.
- *Open Separate Session* starts a desktop of your own on it.
- *Show My Screen There* mirrors your screen.
- *Use as Second Display* gives you more room for windows.

To stop, choose the command again, or choose *Stop* on either device.

If someone else’s device only lets you look, choose *Connection > Request Control*.

## If a device hasn’t confirmed this one

New devices can’t view or control others until they’re confirmed. Enter the passphrase for remote access when you’re asked, or confirm this device in Devices on the other one. Then choose *Try Again*.

## Choose a screen

If the other computer has several screens, choose one from the Screen menu.

## Connect to a Mac

On the Mac, open *System Settings › General › Sharing › Screen Sharing*, and allow VNC viewers to control the screen with a password.

## Fit the window

The View menu has Match Window Size, Zoom to Fit and Actual Size. To look without controlling anything, choose View Only.

To open only single apps of another computer, use [Remote Apps](help:remote-apps).
