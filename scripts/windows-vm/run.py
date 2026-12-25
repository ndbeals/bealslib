# /// script
# requires-python = ">=3.11"
# ///
"""A real Windows desktop in a clone of a Proxmox template (`mise run vm`). README.md here says what it needs.

    vm test [check...]        checks in a fresh clone that is deleted afterwards: all but the optional ones, or those named
    vm test --open [check...] the same in the clone that is open, which is faster the second time
    vm open                   a clone that stays, to use by hand; replaces the one of this checkout
    vm do '<powershell>'      acts on its desktop and takes a picture (or give the PowerShell on stdin)
    vm put <file>...          copies files into it
    vm close                  deletes it
    vm list                   the clones there are

Exits 1 if a check or a `do` failed, 2 if the VM couldn't be used.
"""

import argparse
import json
import os
import re
import shutil
import signal
import ssl
import subprocess
import sys
import tempfile
import time
import tomllib
import traceback
import urllib.error
import urllib.parse
import urllib.request
import zlib
from pathlib import Path

HERE = Path(__file__).parent
ROOT = HERE.parent.parent
MINGW = "20261215"
PREFIX = "beals-win-test-"
CANCEL = (signal.SIGTERM, signal.SIGINT)
HOURS = 6  # A clone shuts itself down after these, and the next run deletes it.
# Where the owner's own machines are. A clone reaches the internet, but none of these.
PRIVATE = ("10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16", "100.64.0.0/10", "fc00::/7", "fe80::/10")
OUT = ROOT / "target/windows-vm"
# One open clone for each checkout.
OPEN = f"-open-{zlib.crc32(str(ROOT).encode()):08x}"
KEYS = {"-": "minus", "=": "equal", "[": "bracket_left", "]": "bracket_right", ";": "semicolon", "'": "apostrophe"}
KEYS |= {",": "comma", ".": "dot", "/": "slash", "\\": "backslash", "`": "grave_accent", " ": "spc"}
SHIFTED = dict(zip('!@#$%^&*()_+{}:"<>?|~', "1234567890-=[];',./\\`"))


class VmError(Exception):
    """The VM or the host didn't do what the checks need."""


class CheckFailed(Exception):
    pass


def expect(ok, why):
    if not ok:
        raise CheckFailed(why)


def wait_for(what, seconds, ready):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if value := ready():
            return value
        time.sleep(2)
    raise VmError(f"{what}: not within {seconds} s")


def secret(path):
    path = Path(path).expanduser()
    if path.stat().st_mode & 0o077:
        raise VmError(f"others can read {path}: chmod 600 it")
    return path.read_text().strip("\r\n")


class Proxmox:
    def __init__(self, config):
        first, last = config["vm_ids"]
        self.ids, self.template, self.pool = range(first, last + 1), config["template"], config["pool"]
        if self.template in self.ids:
            raise VmError("vm_ids has the template in it")
        self.base = f"{config['url'].rstrip('/')}/api2/json"
        self.node = f"/nodes/{config['node']}"
        self.token = secret(config["token_file"])
        self.tls = ssl.create_default_context(cafile=Path(config["ca_file"]).expanduser())

    def call(self, method, path, **data):
        if method != "GET":
            self.guard(method, path, data)
        return self.send(method, path, **data)

    def guard(self, method, path, data):
        """The one gate for whatever changes something on the host: a new clone of the template, or a clone that this
        script made. It asks the host each time, so a wrong ID in a file or a variable can't reach another VM."""
        if (method, path) == ("POST", f"{self.node}/qemu/{self.template}/clone"):
            if data["newid"] in self.ids and data["name"].startswith(PREFIX) and data["pool"] == self.pool:
                return
        elif found := re.fullmatch(rf"{re.escape(self.node)}/qemu/([0-9]+)(/[a-z0-9/-]+)?", path):
            vm_id = int(found[1])
            if vm_id in self.ids:
                vm = self.send("GET", f"{self.node}/qemu/{vm_id}/config")
                if vm.get("name", "").startswith(PREFIX) and not vm.get("template"):
                    return
        raise VmError(f"refused, as it is no clone of this script's: {method} {path}")

    def send(self, method, path, **data):
        body = urllib.parse.urlencode(data)
        url = self.base + path + (f"?{body}" if method == "GET" and body else "")
        request = urllib.request.Request(url, None if method == "GET" else body.encode(), method=method)
        request.add_header("Authorization", f"PVEAPIToken={self.token}")
        try:
            with urllib.request.urlopen(request, context=self.tls, timeout=60) as answer:
                return json.load(answer)["data"]
        except urllib.error.HTTPError as e:
            raise VmError(f"{method} {path}: {e.code} {e.read().decode(errors='replace')[:300]}") from None
        except OSError as e:
            raise VmError(f"{method} {path}: {e}") from None

    def task(self, method, path, **data):
        """A call that starts a task on the host, until it has ended."""
        task = urllib.parse.quote(self.call(method, path, **data), safe="")

        def ended():
            status = self.call("GET", f"{self.node}/tasks/{task}/status")
            return status["status"] == "stopped" and status["exitstatus"]

        if (result := wait_for(f"{method} {path}", 300, ended)) != "OK":
            raise VmError(f"{method} {path}: {result}")

    def clones(self):
        """What runs of this script left. A new VM is listed without its name at first."""
        listed = self.call("GET", "/cluster/resources", type="vm")
        return [vm for vm in listed if vm["vmid"] in self.ids and vm.get("name", "").startswith(PREFIX)]


def age(clone):
    """In seconds, from its name."""
    return time.time() - int(re.match(rf"{PREFIX}(\d+)", clone["name"])[1])


class Vm:
    def __init__(self, host, config, out, listed=None):
        """A clone to make, or one that the host listed."""
        self.host, self.config, self.out = host, config, out
        self.ip, self.id = None, listed and listed["vmid"]
        self.name = listed["name"] if listed else f"{PREFIX}{int(time.time())}{OPEN if out.name == 'open' else ''}"

    @property
    def path(self):
        return f"{self.host.node}/qemu/{self.id}"

    def clone(self):
        used = {vm["vmid"] for vm in self.host.call("GET", "/cluster/resources", type="vm")}
        # shortcut: two runs that start in the same second can both pass, a lock on the host if that ever matters
        if len(used & set(self.host.ids)) >= (most := self.config.get("max_clones", 2)):
            raise VmError(f"{most} clones are there already (max_clones), and the host's memory is shared: see `vm list`")
        for vm_id in (i for i in self.host.ids if i not in used):
            clone = f"{self.host.node}/qemu/{self.config['template']}/clone"
            try:
                self.host.task("POST", clone, newid=vm_id, name=self.name, pool=self.config["pool"], full=0)
            except VmError as e:
                if "already exists" in str(e):  # another run was faster
                    continue
                raise
            self.id = vm_id
            return
        raise VmError(f"no free VM ID in {self.config['vm_ids']}")

    def configure(self):
        size = {key: self.config[key] for key in ("memory", "cores") if key in self.config}
        # Proxmox's firewall, which nothing in the clone can turn off. It works only if it is on for the datacenter.
        net = self.host.call("GET", f"{self.path}/config")["net0"]
        net = re.sub(r",firewall=\d", "", net) + ",firewall=1"
        self.host.call("PUT", f"{self.path}/config", net0=net, **size)
        for network in PRIVATE:
            self.host.call("POST", f"{self.path}/firewall/rules", type="out", action="DROP", dest=network, enable=1)
        self.host.call("PUT", f"{self.path}/firewall/options", enable=1, dhcp=1, policy_in="ACCEPT", policy_out="ACCEPT")

    def boot(self):
        # A clone can't be deleted while it is being made, so a cancel waits for those seconds.
        signal.pthread_sigmask(signal.SIG_BLOCK, CANCEL)
        try:
            self.clone()
        finally:
            signal.pthread_sigmask(signal.SIG_UNBLOCK, CANCEL)
        self.configure()
        self.start()
        self.ssh("mkdir C:\\t\\run, C:\\t\\src, C:\\t\\archives, C:\\t\\files | Out-Null")  # path-ok
        self.put(*HERE.glob("*.ps1"), to="C:/t/")  # path-ok
        host = urllib.parse.urlsplit(self.config["url"])
        fence = f"C:\\t\\fence.ps1 {host.hostname} {host.port or 443} {HOURS} {','.join(PRIVATE)}"  # path-ok
        if "windows only" in self.ssh(f"powershell -NoProfile -ExecutionPolicy Bypass -File {fence}"):
            print("note: Proxmox's firewall is off, so only Windows' own keeps the clone off your network (README.md)")

    def status(self):
        return self.host.call("GET", f"{self.path}/status/current")

    def start(self):
        """Until the user is signed in on the desktop."""
        self.host.task("POST", f"{self.path}/status/start")
        wait_for("Windows and its desktop", 240, self.signed_in)
        time.sleep(8)  # the desktop's own programs are still starting

    def address(self):
        found = self.host.call("GET", f"{self.path}/agent/network-get-interfaces")
        addresses = [a["ip-address"] for i in found["result"] for a in i.get("ip-addresses", [])]
        addresses = [a for a in addresses if ":" not in a and not a.startswith(("127.", "169.254."))]
        self.ip = addresses[0] if addresses else None
        return self.ip

    def signed_in(self):
        try:
            if not self.address():
                return False
            users = self.ssh("query user", check=False, timeout=20)
        except VmError:
            return False  # Windows is still starting
        return re.search(r"console +\d+ +Active", users) is not None

    def stop(self):
        if self.status()["status"] != "stopped":
            self.host.task("POST", f"{self.path}/status/stop")

    def wait_off(self):
        wait_for("the shutdown", 120, lambda: self.status()["status"] == "stopped")

    def restart(self):
        """Through a real shutdown: after hard stops Windows can end up in its repair screen."""
        self.ssh("shutdown /s /t 0", check=False)
        self.wait_off()
        self.start()

    def delete(self):
        def deleted():
            try:
                self.stop()
                self.host.task("DELETE", self.path)
            except VmError as e:
                print(f"trying again: {e}", file=sys.stderr)
                return False
            return True

        wait_for(f"deleting VM {self.id}", 180, deleted)

    def options(self):
        key = Path(self.config["ssh_key"]).expanduser()
        # A clone lives for minutes at an address that others had before.
        trust = ["-oStrictHostKeyChecking=no", "-oUserKnownHostsFile=/dev/null", "-oLogLevel=ERROR"]
        # Not the caller's ssh-agent or settings: a hung agent stopped every call once.
        own = ["-F/dev/null", "-oIdentityAgent=none", "-oIdentitiesOnly=yes"]
        return ["-i", key, *own, *trust, "-oBatchMode=yes", "-oConnectTimeout=10", "-oServerAliveInterval=15"]

    def ssh(self, command, check=True, timeout=120):
        """PowerShell, in SSH's session: elevated and without a desktop."""
        line = ["ssh", *self.options(), f"{self.config['user']}@{self.ip}", command]
        try:
            done = subprocess.run(line, capture_output=True, text=True, errors="replace", timeout=timeout)
        except subprocess.TimeoutExpired:
            raise VmError(f"not done within {timeout} s: {command[:80]}") from None
        if check and done.returncode:
            raise VmError(f"exit code {done.returncode} from {command[:80]}: {(done.stdout + done.stderr)[-3000:]}")
        return done.stdout

    def copy(self, *files, to):
        line = ["scp", "-q", *self.options(), *files, to]
        done = subprocess.run(line, capture_output=True, text=True, timeout=600)
        if done.returncode:
            raise VmError(f"copying to {to}: {done.stderr.strip()}")

    def put(self, *files, to):
        self.copy(*files, to=f"{self.config['user']}@{self.ip}:{to}")

    def get(self, name):
        self.copy(f"{self.config['user']}@{self.ip}:C:/t/run/{name}", to=self.out)  # path-ok

    def read(self, name):
        utf8 = "[Console]::OutputEncoding = [Text.Encoding]::UTF8"
        text = self.ssh(f"{utf8}; Get-Content C:\\t\\run\\{name} -ErrorAction Ignore", check=False)  # path-ok
        (self.out / name).write_text(text)
        return text

    def desktop(self, name, script, elevated=False, timeout=120, wait=True):
        """Runs `script` on the desktop. Gives its exit code and output."""
        with tempfile.TemporaryDirectory() as folder:
            file = Path(folder, f"{name}.ps1")
            # With a BOM, or Windows PowerShell takes it for the old code page.
            file.write_text(f". C:\\t\\env.ps1\n{script}\n", encoding="utf-8-sig")  # path-ok
            self.put(file, to="C:/t/run/")  # path-ok
        task = f"C:\\t\\task.ps1 {name} {timeout if wait else 0}{' -elevated' if elevated else ''}"  # path-ok
        ended = self.ssh(f"powershell -NoProfile -ExecutionPolicy Bypass -File {task}", timeout=timeout + 60)
        if not wait:
            return None
        if not (found := re.match(r"ended (-?\d+)\n", ended)):
            raise CheckFailed(f"{name} didn't end within {timeout} s\n{self.read(name + '.log')[-1500:]}")
        (self.out / f"{name}.log").write_text(log := ended[found.end() :])
        return int(found[1]), log

    def type_password(self):
        """On the lock or sign-in screen, as a keyboard would."""

        def press(key):
            self.host.call("PUT", f"{self.path}/sendkey", key=key)

        def name(char):
            return KEYS.get(char, char)

        press("spc")
        time.sleep(3)
        for char in secret(self.config["password_file"]):
            if char in SHIFTED or char.isupper():
                press(f"shift-{name(SHIFTED.get(char, char.lower()))}")
            else:
                press(name(char))
            time.sleep(0.05)
        press("ret")

    def watch_session(self, name, hold_ms):
        """Starts the probe's session watch, and gives a call that reads what it wrote."""
        self.ssh("Stop-Process -Name probe -Force -ErrorAction Ignore", check=False)
        log = f"{name}.txt"
        self.desktop(name, f"C:\\t\\probe.exe session C:\\t\\run\\{log} 900 {hold_ms}", wait=False)  # path-ok
        wait_for("the session watch", 30, lambda: "start" in self.read(log))
        return lambda: self.read(log)


def nextest(vm, name, archives, arguments, elevated=False, variable=None, timeout=900):
    # Windows PowerShell takes what a program writes to stderr for errors, so cmd joins the two.
    lines = ["$failed = 0", "Set-Location C:\\t\\src"]  # path-ok
    lines += [f"$env:{variable} = '1'"] if variable else []
    for archive in archives:
        command = f"cargo-nextest nextest run --archive-file ..\\archives\\{archive}.tar.zst --workspace-remap ."
        lines.append(f"cmd /c '{command} --no-fail-fast {arguments} 2>&1'; if ($LASTEXITCODE) {{ $failed = 1 }}")
    code, log = vm.desktop(name, "\n".join([*lines, "exit $failed"]), elevated=elevated, timeout=timeout)
    summaries = re.findall(r"Summary .*?\] +(.*)", log)
    failed = sorted(set(re.findall(r"(?:FAIL|TIMEOUT|SIGABRT|ABORT) \[.*?\] +(?:\(.*?\) +)?(.*)", log)))
    expect(code == 0, "\n".join([*summaries, *failed]) or log[-1500:])
    expect(len(summaries) == len(archives), "nextest gave no summary")
    return "; ".join(summaries)


def check_suite(vm):
    """The ordinary tests."""
    # As in cross-test.yml: it compiles a project.
    return nextest(vm, "suite", ["workspace", "beals"], '-E "not test(=listed_crates_build)"')


def check_live(vm):
    """The live_* tests, with their opt-in variables: this is a clone that is deleted."""
    only = '--run-ignored only -E "{}"'
    autostart = only.format("test(live_each_kind_of_entry_replaces_the_other)")
    done = [
        nextest(vm, "live", ["workspace"], only.format("package(beals-platform)"), variable="BEALS_LIVE_FOCUS"),
        nextest(vm, "live-autostart", ["workspace"], autostart, variable="BEALS_LIVE_AUTOSTART"),
        nextest(vm, "live-autostart-elevated", ["workspace"], autostart, True, "BEALS_LIVE_AUTOSTART"),
    ]
    return "; ".join(done)


def events(text):
    lines = (line.split(" ", 1) for line in text.splitlines())
    return [(int(at), what.strip()) for at, what in (line for line in lines if len(line) == 2) if at.isdigit()]


def explorer(vm, name, elevated):
    log = f"{name}-probe.txt"
    script = f". C:\\t\\desktop.ps1; Test-Explorer C:\\t\\run\\{log}"  # path-ok
    code, output = vm.desktop(name, script, elevated=elevated)
    expect(code == 0, output[-1500:])
    did, saw = events(output), events(vm.read(log))
    a, b, pid = next(what.split()[1:] for _, what in did if what.startswith("windows"))
    starts = [at for at, what in did if what.startswith("round")]
    ends = [at for at, what in did if what == "done"]
    expect(len(starts) == len(ends) == 3, output)
    for number, (start, end) in enumerate(zip(starts, ends)):
        seen = [what for at, what in saw if start <= at < end]
        when = f"after restart {number} of Explorer" if number else "before a restart"
        for window in (a, b):
            expect(f"focus Some(WindowId({window}))" in seen, f"{when}: no focus event for a window")
        expect(f"flash Some({pid})" in seen, f"{when}: no flash")
        desktops = [what for at, what in saw if at < end and what.startswith("desktops")]
        expect(desktops and desktops[-1] == "desktops [Some(true), Some(true)]", f"{when}: {desktops[-1:]}")
    return "focus, flashes and desktops, before and after 2 restarts"


def check_explorer(vm):
    """The watches across restarts of Explorer."""
    return explorer(vm, "explorer", elevated=False)


def check_explorer_elevated(vm):
    """The same in an elevated app."""
    return explorer(vm, "explorer-elevated", elevated=True)


def check_desktops(vm):
    """A window on another virtual desktop."""
    log = "desktops-probe.txt"
    code, output = vm.desktop("desktops", f". C:\\t\\desktop.ps1; Test-Desktops C:\\t\\run\\{log}")  # path-ok
    expect(code == 0, output[-1500:])
    seen = [what for _, what in events(vm.read(log)) if what.startswith("desktops")]
    seen = [what for what in seen if "None" not in what]
    expect(seen == [f"desktops [Some({on})]" for on in ("true", "false", "true")], str(seen))
    return "there, away and back"


def on_desktop(vm, name, function, elevated=False):
    """Runs a function of desktop.ps1. Gives what it said and what the probe wrote."""
    log = f"{name}-probe.txt"
    script = f"Remove-Item C:\\t\\run\\{log} -ErrorAction Ignore; . C:\\t\\desktop.ps1; {function} C:\\t\\run\\{log}"  # path-ok
    code, output = vm.desktop(name, script, elevated)
    expect(code == 0, output[-1500:])
    return events(output), events(vm.read(log))


def check_activate(vm):
    """Another app's window to the front, one that hangs, and closing one."""
    said, wrote = on_desktop(vm, "activate", "Test-Activate")
    said, wrote = [what for _, what in said], [what for _, what in wrote]
    a, hung, other = said[0].split()[1:]
    results = [re.sub(r" after \d+$", "", what) for what in wrote]
    tap = f"activate tap {a}: Ok(())"
    gone = [f"activate tap {hung}: Err({why})" for why in ("Hung", "Closed")]
    wanted = [f"activate plain {a}: Err(NotInFront)", tap, tap, tap, *gone, tap, f"close {other}: Ok(())"]
    expect(results == wanted, f"{results}, not {wanted}")
    took = [int(what.split()[-1]) for what in wrote if "Err(Hung)" in what]
    expect(took[0] < 100, f"it waited {took[0]} ms for the hung window")
    covered = "tap Normal True Normal"
    there = ["plain Normal False Normal", covered, covered, "tap Minimized True Normal"]
    expect(said[1:] == [*there, "closed True, menus opened 0"], str(said))
    return "from the background only with the tap; hung and closed ones refused; no menu opened"


def check_typing(vm):
    """Keys, text, clicks and the wheel that arrive in another app."""
    said, wrote = on_desktop(vm, "typing", "Test-Typing")
    expect([what for _, what in wrote] == ["type: Ok(())"], str(wrote))
    text = " ".join(f"{unit:x}" for unit in (0xDF, 0xD83C, 0xDF9B, 0x0D, 0x0A, *b"1\t2bA"))
    wanted = ["button Left", "button XButton1", "wheel -240", f"text {text}"]
    expect([what for _, what in said] == wanted, f"{said}, not {wanted}")
    return "text, scan codes, virtual keys, buttons and the wheel"


def check_unelevated(vm):
    """A program without admin rights from an elevated one, and with UAC off."""
    child = 'child ran, elevated false, ["two words", "a\\"quote", "", "end\\\\"]'
    started = ["Ok", child, "in C:\\WINDOWS"]  # path-ok
    none, admin = "NotConnected", "PermissionDenied"

    def outcome():
        said, wrote = on_desktop(vm, "unelevated", "Test-Unelevated", elevated=True)
        gone = said[1][0]
        # Without the process ID, and of an error only its kind.
        short = [(at, re.sub(r"unelevated (?:(Ok).*|.*kind: (\w+).*)", r"\1\2", what)) for at, what in wrote]
        return [what for at, what in short if at < gone], [what for at, what in short if at >= gone]

    def uac(on):
        key = "HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Policies\\System"
        vm.ssh(f"Set-ItemProperty {key} EnableLUA {int(on)}")
        vm.restart()

    there, gone = outcome()
    expect((there, gone) == (started, [none, *started]), f"{there}, {gone}")
    uac(False)
    try:
        there, gone = outcome()
    finally:
        uac(True)
    expect((there, gone) == ([admin], [none, admin]), f"UAC off: {there}, {gone}")
    return "with its arguments and folder; again once Explorer was back; refused with UAC off"


def check_monitors(vm):
    """The monitors, as Windows Forms sees them."""
    said, wrote = on_desktop(vm, "monitors", "Test-Monitors")
    expect(said and [what for _, what in said] == [re.sub(r"id: .*?\), ", "", what) for _, what in wrote], f"{said}, {wrote}")
    return f"{len(said)} the same"


def check_lock(vm):
    """A real lock and unlock."""
    read = vm.watch_session("lock", 0)
    vm.desktop("lock-now", "rundll32.exe user32.dll,LockWorkStation", wait=False)
    wait_for("Locked(true)", 30, lambda: "Locked(true)" in read())
    time.sleep(3)
    vm.type_password()
    wait_for("Locked(false)", 30, lambda: "Locked(false)" in read().split("Locked(true)")[-1])
    return "locked and unlocked"


def check_sign_in(vm):
    """Autostart entries at a real sign-in."""
    probe = "& \"$env:ProgramFiles\\beals-probe\\probe.exe\""
    log = "autostart.txt"

    def entry(what, name, elevated=False):
        script = f"{probe} autostart C:\\t\\run\\{log} {what} {name}"  # path-ok
        code, output = vm.desktop("autostart", script, elevated=elevated)
        expect(code == 0, output)
        return re.findall(f"{what} {name}: (.*)", vm.read(log))[-1]

    def ran():
        return re.findall(r"(beals-\w+) ran, elevated (\w+), (.*)", vm.read(log))

    expect(entry("plain", "beals-plain") == "Ok(())", "registering a plain entry failed")
    refused = "Err(PermissionDenied)"
    expect(entry("elevated", "beals-elevated") == refused, "an elevated entry took no elevated process")
    expect(entry("elevated", "beals-elevated", True) == "Ok(())", "registering an elevated entry failed")
    expect(entry("start", "beals-elevated") == "Ok(())", "start failed")
    args = '["two words", "a\\"quote"]'
    first = ("beals-elevated", "true", args)
    wait_for("the entry that was started", 30, lambda: ran() == [first])
    vm.restart()
    both = [first, first, ("beals-plain", "false", args)]
    try:
        wait_for("the entries", 90, lambda: sorted(ran()) == both)
    except VmError:
        raise CheckFailed(f"after signing in: {ran()}") from None
    expect(entry("unregister", "beals-elevated", True) == "Ok(())", "unregister failed")
    expect(entry("unregister", "beals-plain") == "Ok(())", "unregister failed")
    return "a plain and an elevated entry ran"


def ending(vm, name, command, after):
    for hold_ms, kept in ((1000, False), (9000, True)):
        read = vm.watch_session(f"{name}-{hold_ms}", hold_ms)
        vm.desktop(f"{name}-now", command, wait=False)
        after()
        log = read()
        held = [int(ms) for ms in re.findall(r"holding (\d+)", log)]
        expect("Ending" in log and held, f"no Ending: {log}")
        if kept:
            expect(3900 <= held[-1] <= 5000, f"a kept hold lasted {held[-1]} ms, not about 4500")
        else:
            expect("released" in log, f"Windows didn't wait for a hold of 1 s, only {held[-1]} ms")
    return "a hold of 1 s was waited for, a kept one ended at its limit"


def check_log_off(vm):
    """The holds at a real log-off."""

    def after():
        time.sleep(15)
        vm.restart()

    return ending(vm, "log-off", "shutdown /l", after)


def check_shutdown(vm):
    """The holds at a real shutdown."""

    def after():
        vm.wait_off()
        vm.start()

    return ending(vm, "shutdown", "shutdown /s /t 0", after)


def check_sleep(vm):
    """The hold before a real sleep. Optional: it fails now and then, see README.md."""
    read = vm.watch_session("sleep", 1000)
    script = "Add-Type -AssemblyName System.Windows.Forms; [Windows.Forms.Application]::SetSuspendState('Suspend', $false, $false)"
    vm.desktop("sleep-now", script, wait=False)
    wait_for("the sleep", 60, lambda: vm.status().get("qmpstatus") == "suspended")
    # The VM often doesn't wake up. What the probe wrote is on its disk.
    vm.stop()
    vm.start()
    held = [int(ms) for ms in re.findall(r"holding (\d+)", read())]
    expect("released" in read(), f"Windows slept after {held[-1:]} ms of a hold of 1 s")
    return "a hold of 1 s was waited for"


CHECKS = {
    "suite": check_suite,
    "live": check_live,
    "explorer": check_explorer,
    "explorer-elevated": check_explorer_elevated,
    "desktops": check_desktops,
    "activate": check_activate,
    "typing": check_typing,
    "unelevated": check_unelevated,
    "monitors": check_monitors,
    "lock": check_lock,
    "sign-in": check_sign_in,
    "log-off": check_log_off,
    "shutdown": check_shutdown,
}
OPTIONAL = {"sleep": check_sleep}


def prepare(vm, names, archives):
    """Copies the working tree and builds what these checks need, and no more. In an open clone it builds only what changed."""
    # What an earlier run in this clone left would look like this one's.
    clean = "Stop-Process -Name probe -Force -ErrorAction Ignore; Remove-Item C:\\t\\run\\*, C:\\t\\archives\\*"  # path-ok
    vm.ssh(clean, check=False)
    with tempfile.TemporaryDirectory() as folder:
        tree = Path(folder, "tree.tar")
        # The working tree as it is, with new files, without ignored and deleted ones.
        files = subprocess.run(["git", "ls-files", "-coz", "--exclude-standard"], cwd=ROOT, capture_output=True, check=True)
        there = [name for name in files.stdout.split(b"\0") if name and (ROOT / os.fsdecode(name)).exists()]
        subprocess.run(["tar", "--null", "-T", "-", "-cf", tree], cwd=ROOT, input=b"\0".join(there), check=True)
        vm.put(tree, *HERE.glob("*.ps1"), to="C:/t/")  # path-ok
    if archives:
        vm.put(*(archives / f"{name}.tar.zst" for name in ("workspace", "beals")), to="C:/t/archives/")  # path-ok
    tools = tomllib.loads((ROOT / "mise.toml").read_text())["tools"]
    rust = tomllib.loads((ROOT / "rust-toolchain.toml").read_text())["toolchain"]["channel"]
    versions = f"{rust} {tools['aqua:nextest-rs/nextest/cargo-nextest']} {tools['uv']} {MINGW}"
    build = " -probe" if set(names) - {"suite", "live"} else ""
    if not archives:
        build += " -suite" if "suite" in names else " -live" if "live" in names else ""
    command = f"powershell -NoProfile -ExecutionPolicy Bypass -File C:\\t\\setup.ps1 {versions}{build}"  # path-ok
    (vm.out / "setup.log").write_text(vm.ssh(command, timeout=2400))


def run_checks(vm, names):
    failed = 0
    for name in names:
        start = time.monotonic()
        try:
            result, note = "ok", (CHECKS | OPTIONAL)[name](vm)
        except CheckFailed as e:
            result, note = "FAILED", str(e)
        except VmError as e:
            result, note = "ERROR", str(e)
        except Exception:  # a bug here: the other checks can still tell something
            result, note = "ERROR", traceback.format_exc()
        failed += result != "ok"
        line = f"{result:6} {name} ({time.monotonic() - start:.0f} s): {note}"
        print(line, flush=True)
        with (vm.out / "summary.txt").open("a") as summary:
            summary.write(line + "\n")
        if result != "ok" and name != names[-1]:
            try:  # so that what one check left behind doesn't fail the next one
                vm.stop()
                vm.start()
            except VmError as e:
                print(f"the VM didn't come back: {e}", file=sys.stderr)
                break
    return failed


def on_cancel():
    def cancel(*_):
        # Once: uv passes on a signal that this process often gets by itself too, and a second one would end the
        # cleaning up.
        for name in CANCEL:
            signal.signal(name, signal.SIG_IGN)
        sys.exit(2)  # through the cleaning up of the callers

    for name in CANCEL:
        signal.signal(name, cancel)


def delete_old(host, config):
    for old in host.clones():
        if age(old) > HOURS * 3600:
            print(f"deleting {old['name']}, left by an earlier run")
            Vm(host, config, OUT, old).delete()


def opened(host, config, running=True):
    """The open clone of this checkout, or None."""
    for listed in host.clones():
        if listed["name"].endswith(OPEN):
            vm = Vm(host, config, OUT / "open", listed)
            if running and not (listed["status"] == "running" and vm.address()):
                raise VmError(f"the open clone is off, as after {HOURS} hours: `vm open` makes a new one")
            return vm
    if running:
        raise VmError("no clone is open: `mise run vm open`")
    return None


def empty(folder):
    """Only ever a folder below OUT."""
    shutil.rmtree(OUT / folder, ignore_errors=True)
    (OUT / folder).mkdir(parents=True)
    return OUT / folder


def test(host, config, args):
    names = args.checks or list(CHECKS)
    start = time.monotonic()
    vm = None
    try:
        if args.open:
            vm = opened(host, config)
            vm.out = empty("test")
        else:
            vm = Vm(host, config, empty("test"))
            vm.boot()
        prepare(vm, names, args.archives)
        print(f"VM {vm.id} is ready ({time.monotonic() - start:.0f} s)", flush=True)
        failed = run_checks(vm, names)
    finally:
        if vm and vm.id and not args.open:
            try:
                vm.delete()
            except VmError:
                traceback.print_exc()
    print(f"{failed} failed; logs in {vm.out.relative_to(ROOT)}" if failed else "all passed")
    return 1 if failed else 0


def open_clone(host, config, _):
    if old := opened(host, config, running=False):
        old.delete()
    vm = Vm(host, config, empty("open"))
    try:
        vm.boot()
    except BaseException:
        if vm.id:
            vm.delete()
        raise
    print(f"VM {vm.id} is open, for {HOURS} hours at most. Pictures go to {vm.out.relative_to(ROOT)}/")
    return 0


def do(host, config, args):
    vm = opened(host, config)
    vm.out.mkdir(parents=True, exist_ok=True)
    script = " ".join(args.script) or sys.stdin.read()
    code, log = vm.desktop("do", f". C:\\t\\desktop.ps1\nInvoke-Do {{\n{script}\n}}", args.elevated, args.timeout)  # path-ok
    print(log, end="")
    if re.search("^picture: ", log, re.MULTILINE):
        vm.get("*.png")
    return 1 if code else 0


def put(host, config, args):
    opened(host, config).put(*args.files, to="C:/t/files/")  # path-ok
    print("copied to C:\\t\\files")  # path-ok
    return 0


def close(host, config, _):
    if vm := opened(host, config, running=False):
        vm.delete()
    return 0


def list_clones(host, config, _):
    for listed in host.clones():
        own = "  (open here)" if listed["name"].endswith(OPEN) else ""
        print(f"{listed['vmid']}  {listed['status']}  {age(listed) / 60:.0f} minutes  {listed['name']}{own}")
    return 0


def main():
    parser = argparse.ArgumentParser(prog="vm", description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(required=True, metavar="COMMAND")

    def command(name, run, **kwargs):
        added = commands.add_parser(name, **kwargs)
        added.set_defaults(run=run)
        return added

    listed = "\n".join(f"  {name:18} {check.__doc__.splitlines()[0]}" for name, check in (CHECKS | OPTIONAL).items())
    tests = command("test", test, epilog=f"checks:\n{listed}", formatter_class=argparse.RawDescriptionHelpFormatter)
    tests.add_argument("checks", nargs="*", metavar="CHECK")
    tests.add_argument("--open", action="store_true", help="in the open clone, which stays")
    tests.add_argument("--archives", type=Path, help="folder with workspace.tar.zst and beals.tar.zst for Windows")
    command("open", open_clone)
    acts = command("do", do)
    acts.add_argument("script", nargs="*")
    acts.add_argument("--elevated", action="store_true", help="as an administrator")
    acts.add_argument("--timeout", type=int, default=120, metavar="SECONDS")
    command("put", put).add_argument("files", nargs="+", type=Path)
    command("close", close)
    command("list", list_clones)
    args = parser.parse_args()
    if unknown := set(getattr(args, "checks", [])) - set(CHECKS | OPTIONAL):
        parser.error(f"no such check: {', '.join(sorted(unknown))}")
    path = Path(os.environ.get("BEALS_WINDOWS_VM", "~/.config/beals-windows-vm.toml")).expanduser()
    if not path.exists():
        parser.error(f"{path} is missing; README.md in {HERE.name} says what goes in it")
    config = tomllib.loads(path.read_text())
    on_cancel()
    try:
        host = Proxmox(config)
        delete_old(host, config)
        return args.run(host, config, args)
    except VmError as e:
        print(f"the VM can't be used: {e}", file=sys.stderr)
        return 2
    except CheckFailed as e:
        print(e)
        return 1


if __name__ == "__main__":
    sys.exit(main())
