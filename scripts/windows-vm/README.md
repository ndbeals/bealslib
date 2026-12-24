# A real Windows desktop

`mise run vm` (`run.py`) clones a Proxmox template and works in the clone. How to use it is in the skill
[windows-vm](../../.claude/skills/windows-vm/SKILL.md) and in `mise run vm -- --help`. Here is what it needs, and what keeps it safe.

Without `--archives` the tests are built in the clone, with Rust's `gnullvm` toolchain and llvm-mingw, so nothing of
Microsoft's is needed. Then the crates that use GPUI are left out, because it needs the Windows SDK. CI's archives
(artifact `tests-x86_64-pc-windows-msvc`, kept for a day) have them, and are the real `msvc` build:
`mise run vm test --archives <folder> suite`, with `workspace.tar.zst` and `beals.tar.zst` in the folder.

## What keeps it safe

| What could go wrong | What stops it |
|---|---|
| It changes or deletes another VM | `Proxmox.guard`: every change to the host passes it. It allows the template to be cloned, and changes to a VM only if its ID is in `vm_ids` and the host says that it has this script's name and is no template. The token sees no other VMs anyway |
| What runs in a clone reaches your network | `fence.ps1` and Proxmox's firewall block private addresses. A clone that still reaches the Proxmox host is deleted before anything runs in it |
| Clones pile up, or use up the host's memory | At most `max_clones` at once. A clone is deleted when its run ends, also a cancelled one; it shuts itself down after 6 hours, and the next command deletes it |
| Logs replace a folder of yours | They go to `target/windows-vm`, and there is no option for another place |
| Secrets leak | Files that others can read are refused. `.claude/settings.json` keeps agents from reading them |

`test_guard.py` (`mise run guard-test`, part of `mise run test`) covers the first and third row without a host. A new safeguard gets a test there.

**Turn on the firewall of the Proxmox datacenter** (Datacenter > Firewall > Options, once, by hand). Until then only Windows' own firewall
keeps a clone off your network, and an elevated program in the clone can turn that off; `vm` prints a note about it. Before you turn it on,
allow what you need to reach the host itself (8006 and 22), as Proxmox then blocks the rest.

## What it needs

`~/.config/beals-windows-vm.toml`, or the file that `BEALS_WINDOWS_VM` names:

```toml
url = "https://proxmox.example:8006"
node = "pve"
template = 9100
vm_ids = [9101, 9119]           # for clones only: the first free one is taken
max_clones = 2                  # optional: how many at once, for the host's memory
pool = "windows-tests"
memory = 8192                   # optional, as cores: else the template's
cores = 8
user = "tester"
token_file = "~/.config/beals-pve-token"        # one line: user@pve!name=secret
ca_file = "~/.config/beals-pve-ca.pem"
password_file = "~/.config/beals-win-password"
ssh_key = "~/.config/beals-win-ssh-key"
```

Keep these names for the secret files: they are the ones that agents can't read.

- **The token** needs `PVEVMAdmin` on the pool, `PVETemplateUser` on the template, `PVEDatastoreUser` on its storage and
  `PVESDNUser` on its bridge. Nothing else: it then sees no other VM.
- **The template:** Windows 11 with the QEMU guest agent, OpenSSH Server with PowerShell as its shell, Git, and a local
  administrator who is signed in at every start. UAC stays on. Its DNS server is a public one, as clones reach no private address.
- **Here:** `uv`, `git`, `tar` and an SSH client.

## As a CI runner

A runner on the Proxmox host's network calls it as above, with `--archives` from the job that built them. It needs the
config file and the four secret files, and nothing on the runner itself runs Windows.

- **Only for code you trust:** never for pull requests from forks. Turn on the datacenter's firewall first.
- A cancelled job deletes its clone. One that is killed can't: see the table.
- An evaluation copy of Windows ends after 90 days; then the template has to be made again.

## Known limits

- `sleep` isn't in the default run, because it fails now and then: Windows sometimes sleeps before a hold is released.
  The VM also often doesn't wake up, so waking isn't tested.
- Give a clone no more memory than the host has free: it kills a VM it has no memory for, and the run ends with 2.
- Two runs of `vm test` at once in one checkout overwrite each other's logs.
- Not here: the old Windows console, Windows 10, several screens.
