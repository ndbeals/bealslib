# Tests on a real Windows desktop

`run.py` clones a Proxmox template, runs the checks in the clone, copies the logs to `target/windows-vm` and deletes the
clone, also when it is interrupted. `mise run test-windows-vm` runs it.

```sh
mise run test-windows-vm                          # all checks, on the working tree as it is
mise run test-windows-vm explorer lock            # only these
mise run test-windows-vm --archives <folder>      # tests that CI built: workspace.tar.zst and beals.tar.zst
mise run test-windows-vm --keep                   # leaves the clone running, to look at it
```

It exits 1 if a check failed and 2 if the VM couldn't be used. `--help` lists the checks.

Without `--archives` the tests are built in the clone, with Rust's `gnullvm` toolchain and llvm-mingw, so nothing of
Microsoft's is needed. Then the crates that use GPUI are left out, because it needs the Windows SDK. CI's archives
(artifact `tests-x86_64-pc-windows-msvc`, kept for a day) have them, and are the real `msvc` build.

The clone gets the opt-in variables of the `live_*` tests that take focus and register autostart entries. They act on the
clone only.

## What it needs

`~/.config/beals-windows-vm.toml`, or the file that `BEALS_WINDOWS_VM` names:

```toml
url = "https://proxmox.example:8006"
node = "pve"
template = 9100
vm_ids = [9101, 9119]           # for clones: the first free one is taken, so runs can overlap
pool = "windows-tests"
memory = 8192                   # optional, as cores: else the template's
cores = 8
user = "tester"
token_file = "~/.config/pve-token"      # one line: user@pve!name=secret
ca_file = "~/.config/pve-ca.pem"
password_file = "~/.config/win-password"
ssh_key = "~/.config/win-ssh-key"
```

- **The token** needs `PVEVMAdmin` on the pool, `PVETemplateUser` on the template, `PVEDatastoreUser` on its storage and
  `PVESDNUser` on its bridge. Nothing else: it then sees no other VM.
- **The template:** Windows 11 with the QEMU guest agent, OpenSSH Server with PowerShell as its shell, Git, and a local
  administrator who is signed in at every start. UAC stays on.
- **Here:** `uv`, `git`, `tar` and an SSH client.

## As a CI runner

A runner on the Proxmox host's network calls it as above, with `--archives` from the job that built them. It needs the
config file and the four secret files, and nothing on the runner itself runs Windows.

- **Only for code you trust.** A clone is on the bridge of its template, so what runs in it reaches that network. Never run
  it for pull requests from forks, and give the clones a network of their own first.
- A cancelled job deletes its clone. One that is killed can't: the next run deletes clones older than 6 hours.
- An evaluation copy of Windows ends after 90 days; then the template has to be made again.

## Known limits

- `sleep` isn't in the default run, because it fails now and then: Windows sometimes sleeps before a hold is released.
  The VM also often doesn't wake up, so waking isn't tested.
- Give a clone no more memory than the host has free: it kills a VM it has no memory for, and the run ends with 2.
- Not here: the old Windows console, Windows 10, several screens.
