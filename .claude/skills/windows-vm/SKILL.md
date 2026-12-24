---
name: windows-vm
description: "Drive a real Windows 11 desktop in a disposable VM: run the Windows checks (focus, Explorer restarts, lock, sign-in, shutdown), run PowerShell, click, type and take screenshots. Use to test a change to Windows code, to reproduce a Windows bug by hand, to try an .exe, or to add a check to scripts/windows-vm."
---

# The Windows desktop

`mise run vm` works in a clone of a VM template: the user's PC and their other VMs stay out of it, so run it freely, also with input,
focus changes, autostart entries and shutdowns. `mise run vm -- --help` lists the commands, `mise run vm test --help` the checks.

Linux code and the looks of a widget need no VM: use the skill `linux-gui`, which is faster.

## Test a change to Windows code

1. Name only the checks that the change can break: `mise run vm test desktops lock`. Each run builds what its checks need: the first
   check starts after about 2 minutes, `suite` after about 7.
2. To run them again and again, keep a clone: `mise run vm open` once, then `mise run vm test --open desktops` after each edit. It copies
   the working tree and builds only what changed (seconds). Done when the checks are green in a fresh clone, without `--open`.
3. A failure prints its reason; the logs are in `target/windows-vm/test/`. Exit code 1 is a failed check, 2 a VM that couldn't be used: no
   statement about the code.

Crates with GPUI can't be built in there (they need Microsoft's SDK). CI builds them, see `scripts/windows-vm/README.md`.

## Try something by hand

1. `mise run vm open`: a fresh Windows in about 40 seconds. It replaces the open clone of this checkout.
2. `mise run vm put <file>...` copies programs to `C:\t\files`. <!-- path-ok -->
3. `mise run vm do '<powershell>'`: several lines at once if you know them, as each call takes about 7 seconds. Programs it starts go on running.
   The words for the desktop are the functions of `scripts/windows-vm/desktop.ps1`: `Front 'title'`, `See` (texts with their places),
   `Click x y`, `TypeText`, `Key '^s'`, `Scroll`, `Pump <ms>` (wait), `Shot 'name'`.
4. Each call ends with a picture, `target/windows-vm/open/last.png`. **Look at it** with the Read tool: its pixels are the places that `Click` takes.
   `See` finds nothing in an app that draws itself, such as GPUI.
5. `mise run vm close`. Done when `mise run vm list` shows no clone "(open here)".

PowerShell with quotes: on stdin (`mise run vm do <<'E'`). `--elevated` runs it as an administrator, `--timeout` allows more than 120 seconds.

## Add a check

1. Go through it by hand in an open clone, until each step and its outcome is known.
2. Write `check_<name>` in `run.py` and add it to `CHECKS`: its docstring's first line is its help. `check_desktops` is the pattern. It leaves the
   clone as it found it, so that it passes twice in a row with `--open`.
3. **See it red** with the behaviour taken out, then green in a fresh clone.

## When it doesn't start

- `max_clones`: other runs have them. `vm list` shows their age. Wait: only the run that made a clone knows if it still needs it.
- `the clone still reaches …`: the fence failed, and the clone is deleted already. Tell the user; there is no way around it on purpose.
- `refused, as it is no clone of this script's`: a bug in `run.py`, or a wrong `vm_ids` in the config. Fix that and leave the guard as it is.
