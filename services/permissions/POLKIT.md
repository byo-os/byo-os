# When polkit asks for a password

On Linux, programs that want to change the system ask [polkit](https://github.com/polkit-org/polkit) whether they may, such as
PackageKit before it installs something, or `pkexec` before it runs a command as root. If that needs a password, polkit asks
an *authentication agent* in the session of whoever is there. `byo-permissions` is that agent.

It shows, above everything else:

- What it is about, in the words of whoever has made the action, and who that is
- The command, if it is `pkexec`
- The program that asks. polkit knows its process, and `/proc/<pid>/exe` which file that runs. What a program says about itself isn't
  shown. For those of other users, such as `pkexec` itself, only the process is known.
- Whose password is needed. If there are several, one can choose. Whoever is logged in comes first.

## What happens with the password

polkit doesn't believe the agent, but its own program `polkit-agent-helper-1`, which runs as root, asks PAM, and tells polkit who it was.
It is started when someone presses “Authenticate” or Enter, never before, also not for people without a password. We look for it where
distributions have it, and only take it if nobody but root can write there. Newer versions of polkit have a socket for it,
`/run/polkit/agent-helper.socket`, which we use if it is there.

- It gets the cookie, which says what this is about, and the password over its stdin.
- The field has `purpose=password`, so what is in it can't be copied, isn't saved in a `state` object, and isn't told to others who listen.
- We overwrite our copy as soon as the program has it. The memory of the process isn't written to a file if it crashes, and other programs
  of the same person can't look into it (`PR_SET_DUMPABLE`). The buffers of the pipe that it came through aren't overwritten.
- It is never kept for the next time. Some actions say that polkit itself should remember for some minutes that it was them.

If it was wrong, that is said, and one can try again. PAM can also ask for more, such as a code, or say that one should touch a sensor.

## What it does not do

- It has no rules of its own, writes none for polkit, and answers nothing without someone pressing a button.
- Only polkit can ask: calls from others on the bus get `NotAuthorized`.
- If there is an agent in the session already, such as that of the desktop that BYO/OS is a window of, it leaves that alone. It tries again
  when polkit starts again.
- Buttons and Enter don't work for the first 0.8 seconds, and Enter does nothing in an empty field. There is only one question
  at a time, also with those of [apps](../../system/orchestrator/PERMISSIONS.md#questions). The flag `only-people` keeps programs away.

Actions without anyone at the computer, such as over SSH, have the agent of that terminal instead.

## Trying it

```
pkexec --disable-internal-agent /usr/bin/id
```

It needs polkit, and a session of logind, which `loginctl` shows. `RUST_LOG=info` says so if polkit can't ask here.
