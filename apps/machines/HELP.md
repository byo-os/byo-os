<!-- org.byo.Machines | sf:pc fd:computer | virtual machine, VM, QEMU, Windows, Linux, emulator, snapshot, iso -->
# Virtual Machines

Run another operating system in a window. Virtual Machines uses QEMU, and offers to install it.

## Create a machine

1. Download the disc image (`.iso`) of the system that you want to install.
2. Press ⌘N, and choose the image.
3. Choose how much memory and disk space the machine gets.
4. Start the machine, and follow the installer.

A machine is fast if it has the same architecture as this computer. Others are emulated, which is slow.

## Work with a machine

| Keys | Action |
|---|---|
| ⌘R | Start |
| ⌘I | Show the settings of the machine |
| ⌘E | Eject the disc image |
| F11 | Full screen |

## Change the settings

Select the machine, and press ⌘I. If it’s running, changes take effect the next time it starts.

- **Processors** and **Memory** are taken from this computer while the machine runs. Leave enough for everything else.
- **Forwarded ports** let you reach a service in the machine from this computer. Enter the port on this computer, a colon, and the port in the machine. With `2222:22`, for example, `ssh -p 2222 localhost` connects to its SSH server. For UDP, add `/udp`, as in `5353:53/udp`. Press Return or type a comma after each. Entries that aren’t valid are red and aren’t saved.
- **Shared folder** makes a folder of this computer available in a Linux machine. It can only change files there if you turn on *Allow changes*.

## Go back to an earlier state

Take a snapshot before you change something important. Restoring it brings back the disk as it was then. Everything since is lost.

## Copy a machine

Each machine is a folder. Shut it down, choose Show in Files, and copy the folder.
