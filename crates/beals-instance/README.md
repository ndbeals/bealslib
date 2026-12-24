# beals-instance

Per-app instances, config and data folders, and who owns them. One `App` value describes an app;
everything else follows from it.

```rust,no_run
use beals_instance::{
    ActFor, App, Home, Instance, MacLayout, WindowsLayout, acquire, acquire_as, probe,
};

# fn main() -> Result<(), Box<dyn std::error::Error>> {
// PCPanel-rs
const PCPANEL: App = App { name: "pcpanel-rs", endpoint_prefix: "pcpanel", env_prefix: "PCPANEL",
    protected: &["profiles"], mac_layout: MacLayout::Xdg, windows_layout: WindowsLayout::Split,
    act_for: ActFor::Me };
// lghub-rs: a daemon that root may start for the user who ran `sudo`
const LGHUB: App = App { name: "lghub-rs", endpoint_prefix: "lghub", env_prefix: "LGHUB",
    protected: &[], mac_layout: MacLayout::Xdg, windows_layout: WindowsLayout::Split,
    act_for: ActFor::Invoker };

let home = Home::new(LGHUB)?;                       // the account's folders, resolved once
let instance = Instance::from_env(&LGHUB)?;         // LGHUB_INSTANCE, else `default`
let paths = home.paths(&instance)?;                 // creates the instance folder (instance_dir doesn't)
let config = home.config_dir(&instance, &paths, None)?; // flag, LGHUB_CONFIG_DIR, or the default
let endpoint = home.endpoint_name(&instance);       // lghub-<user id>-<instance>
let lock = acquire(&paths, "lghubd")?;              // one daemon per instance; drop to release
let tray = acquire_as(&paths, "lghub-tray", "tray")?; // same, and the error says "another tray is already running"
let running = probe(&paths, "lghubd")?;             // is anyone holding it? (never takes it)
# let _ = (PCPANEL, config, endpoint, lock, tray, running);
# Ok(())
# }
```

- `acquire` takes an exclusive lock and records the PID in a separate `.pid` file; `probe` takes
  a shared lock for an instant, so probes never block each other or a daemon.
- The lock error reads "another instance is already running (pid …)"; `acquire_as` takes a short
  noun for it (`daemon`, `tray`, `window`).
- `ConfigDirError` messages come from the app's parameters: `NoHome` names `<PREFIX>_CONFIG_DIR`
  (`LGHUB_CONFIG_DIR`), and `ProtectedDir` lists the app's `protected` names ("its profiles
  folder", "its a and b folders").
- An elevated process (an administrator, or root on Unix) ignores `<PREFIX>_CONFIG_DIR`, since the user's
  other programs can set it: give it a `--config-dir` flag to use another folder.
- A non-default instance keeps its config inside its own folder and refuses a `--config-dir` that
  is, or contains a protected folder of, the real config.

- A lock that an elevated process of the same user holds is held for a normal one too, also when the elevated one made
  the file and its folder. Any error from `acquire` or `probe` means "don't start": `PermissionDenied` can well be an
  elevated process's (or root's) file that this user may not open.
- For one lock per login session, put the session ID in the stem: `acquire(&paths, &format!("appd-{session}"))`.

## Folders on Windows

`App::windows_layout` picks them; `App::new` gives `Split`.

| | config | data |
|---|---|---|
| `WindowsLayout::Split` | `%APPDATA%\<name>\config` | `%LOCALAPPDATA%\<name>\data` |
| `WindowsLayout::Flat` | `%APPDATA%\<name>` | `%LOCALAPPDATA%\<name>` |

`Flat` is for an app whose files are already there. A named instance is in `<data>\instances\<instance>`
either way, with its config in its own folder.

```rust
use beals_instance::{App, WindowsLayout};

let app = App { windows_layout: WindowsLayout::Flat, ..App::new("myapp", "myapp", "MYAPP") };
# let _ = app;
```

## `ActFor` (Unix)

- `Me` (default): files belong to the user the process runs as. Where `sudo` keeps `HOME`, as on
  macOS by default, root's files then end up in the user's own folders: an app that people start with
  `sudo` needs `Invoker`.
- `Invoker`: when running as root, use the home of the user in `SUDO_UID` or `PKEXEC_UID`. With
  neither set, `Home::new` fails with `PermissionDenied`.
- `Uid(n)`: when running as root, use user `n`.

Only root acts for someone else; for any other process the setting is ignored. When acting for
another user, root's `XDG_*` variables and `<PREFIX>_CONFIG_DIR` are ignored, and the folders
and lock files the library creates are handed to that user (`Home::owner` gives the uid and gid
to pass to `RealFs::with_owner`). Root then follows none of that user's symlinks, on the way to
the instance folder or as the folder or lock file, and refuses (`PermissionDenied`) instead.
Only root's own symlinks in root's own folders, such as `/home -> /usr/home`, are followed. The
cost: a user whose data folder is a symlink they made (a dotfile manager, say) is refused.

Root writes or gives away only files that already belong to the user, or that it made itself a
moment before. The PID file is always made new: a link or file the user left under its name is
removed, not written through. A lock file that is someone else's, or has a second name (a hard
link), is refused (`PermissionDenied`); if no daemon is running, delete it (an older version's
interrupted start can leave a root-owned one; the folder is the user's, so they can). Don't delete
one a daemon started as plain root holds, or a second daemon starts beside it.
`Paths::hand_over` takes folders only, and a relative path, a symlink or a file is refused: pass
only a folder the app has just made itself.

Prefer not to run as root at all: a udev rule that gives the logged-in user access to the device
(for example `TAG+="uaccess"`) lets the daemon run unprivileged, so `ActFor::Me` is enough.
