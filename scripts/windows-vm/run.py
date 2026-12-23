"""Tests this checkout on a real Windows desktop: clones a Proxmox template, runs the checks in the clone and deletes
it. README.md here says what it needs. Exits 1 if a check failed, 2 if the VM couldn't be used.

    run.py                                all checks but the optional ones, on the working tree as it is
    run.py suite live                     only these
    run.py --archives target/archives     tests built elsewhere, such as by cross-test.yml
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
from pathlib import Path

HERE = Path(__file__).parent
ROOT = HERE.parent.parent
MINGW = "20261215"
PREFIX = "beals-win-test-"
CANCEL = (signal.SIGTERM, signal.SIGINT)
STALE = 6 * 3600  # seconds after which a clone was left behind by a run that was killed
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


class Proxmox:
    def __init__(self, config):
        self.base = f"{config['url'].rstrip('/')}/api2/json"
        self.node = f"/nodes/{config['node']}"
        self.token = Path(config["token_file"]).expanduser().read_text().strip()
        self.tls = ssl.create_default_context(cafile=Path(config["ca_file"]).expanduser())

    def call(self, method, path, **data):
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
        return [vm for vm in listed if vm.get("name", "").startswith(PREFIX)]


class Vm:
    def __init__(self, host, config, out):
        self.host, self.config, self.out = host, config, out
        self.ip = self.id = None
        self.name = f"{PREFIX}{int(time.time())}-{os.getpid()}"

    @property
    def path(self):
        return f"{self.host.node}/qemu/{self.id}"

    def clone(self):
        first, last = self.config["vm_ids"]
        used = {vm["vmid"] for vm in self.host.call("GET", "/cluster/resources", type="vm")}
        for vm_id in (i for i in range(first, last + 1) if i not in used):
            clone = f"{self.host.node}/qemu/{self.config['template']}/clone"
            try:
                self.host.task("POST", clone, newid=vm_id, name=self.name, pool=self.config["pool"], full=0)
            except VmError as e:
                if "already exists" in str(e):  # another run was faster
                    continue
                raise
            self.id = vm_id
            return
        raise VmError(f"no free VM ID from {first} to {last}")

    def configure(self):
        size = {key: self.config[key] for key in ("memory", "cores") if key in self.config}
        if size:
            self.host.call("PUT", f"{self.path}/config", **size)

    def status(self):
        return self.host.call("GET", f"{self.path}/status/current")

    def start(self):
        """Until the user is signed in on the desktop."""
        self.host.task("POST", f"{self.path}/status/start")
        wait_for("Windows and its desktop", 240, self.signed_in)
        time.sleep(8)  # the desktop's own programs are still starting

    def signed_in(self):
        try:
            found = self.host.call("GET", f"{self.path}/agent/network-get-interfaces")
            addresses = [a["ip-address"] for i in found["result"] for a in i.get("ip-addresses", [])]
            addresses = [a for a in addresses if ":" not in a and not a.startswith(("127.", "169.254."))]
            if not addresses:
                return False
            self.ip = addresses[0]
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

    def put(self, *files, to):
        line = ["scp", "-q", *self.options(), *files, f"{self.config['user']}@{self.ip}:{to}"]
        done = subprocess.run(line, capture_output=True, text=True, timeout=600)
        if done.returncode:
            raise VmError(f"copying to {to}: {done.stderr.strip()}")

    def read(self, name):
        utf8 = "[Console]::OutputEncoding = [Text.Encoding]::UTF8"
        text = self.ssh(f"{utf8}; Get-Content C:\\t\\run\\{name} -ErrorAction Ignore", check=False)  # path-ok
        (self.out / name).write_text(text)
        return text

    def desktop(self, name, script, elevated=False, timeout=120, wait=True):
        """Runs `script` on the desktop. Gives its exit code and output."""
        with tempfile.TemporaryDirectory() as folder:
            file = Path(folder, f"{name}.ps1")
            file.write_text(f". C:\\t\\env.ps1\n{script}\n")  # path-ok
            self.put(file, to="C:/t/run/")  # path-ok
        task = f"C:\\t\\task.ps1 {name}{' -elevated' if elevated else ''}"  # path-ok
        self.ssh(f"powershell -NoProfile -ExecutionPolicy Bypass -File {task}")
        if not wait:
            return None
        ended = f"Get-Content C:\\t\\run\\{name}.rc -ErrorAction Ignore; 'read'"  # path-ok
        present = f"Test-Path C:\\t\\run\\{name}.rc"  # path-ok
        try:
            wait_for(name, timeout, lambda: "True" in self.ssh(present, check=False))
        except VmError:
            raise CheckFailed(f"{name} didn't end within {timeout} s\n{self.read(name + '.log')[-1500:]}") from None
        code = self.ssh(ended).split("read")[0].strip()
        return int(code or 0), self.read(f"{name}.log")

    def type_password(self):
        """On the lock or sign-in screen, as a keyboard would."""

        def press(key):
            self.host.call("PUT", f"{self.path}/sendkey", key=key)

        def name(char):
            return KEYS.get(char, char)

        press("spc")
        time.sleep(3)
        for char in Path(self.config["password_file"]).expanduser().read_text().strip("\r\n"):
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
    "lock": check_lock,
    "sign-in": check_sign_in,
    "log-off": check_log_off,
    "shutdown": check_shutdown,
}
OPTIONAL = {"sleep": check_sleep}


def prepare(vm, archives):
    vm.ssh("mkdir C:\\t\\run, C:\\t\\src, C:\\t\\archives | Out-Null")  # path-ok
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
    command = f"powershell -NoProfile -ExecutionPolicy Bypass -File C:\\t\\setup.ps1 {versions}"  # path-ok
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


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    listed = "; ".join(f"{name}: {check.__doc__.splitlines()[0]}" for name, check in (CHECKS | OPTIONAL).items())
    parser.add_argument("checks", nargs="*", metavar="CHECK", help=listed)
    parser.add_argument("--archives", type=Path, help="folder with workspace.tar.zst and beals.tar.zst for Windows")
    parser.add_argument("--out", type=Path, default=ROOT / "target/windows-vm", help="where the logs go (emptied first)")
    parser.add_argument("--keep", action="store_true", help="leave the clone running, to look at it")
    args = parser.parse_args()
    if unknown := set(args.checks) - set(CHECKS | OPTIONAL):
        parser.error(f"no such check: {', '.join(sorted(unknown))}")
    path = Path(os.environ.get("BEALS_WINDOWS_VM", "~/.config/beals-windows-vm.toml")).expanduser()
    if not path.exists():
        parser.error(f"{path} is missing; README.md in {HERE.name} says what goes in it")
    config = tomllib.loads(path.read_text())
    shutil.rmtree(args.out, ignore_errors=True)
    args.out.mkdir(parents=True)

    def cancel(*_):
        # Once: uv passes on a signal that this process often gets by itself too, and a second one would end the
        # cleaning up.
        for name in CANCEL:
            signal.signal(name, signal.SIG_IGN)
        sys.exit(2)  # through the `finally` below

    for name in CANCEL:
        signal.signal(name, cancel)

    vm = None
    try:
        host = Proxmox(config)
        for old in host.clones():
            if time.time() - int(old["name"].removeprefix(PREFIX).split("-")[0]) > STALE:
                print(f"deleting {old['name']}, left by an earlier run")
                if old["status"] != "stopped":
                    host.task("POST", f"{host.node}/qemu/{old['vmid']}/status/stop")
                host.task("DELETE", f"{host.node}/qemu/{old['vmid']}")
        start = time.monotonic()
        vm = Vm(host, config, args.out)
        # A clone can't be deleted while it is being made, so a cancel waits for those seconds.
        signal.pthread_sigmask(signal.SIG_BLOCK, CANCEL)
        try:
            vm.clone()
        finally:
            signal.pthread_sigmask(signal.SIG_UNBLOCK, CANCEL)
        vm.configure()
        vm.start()
        prepare(vm, args.archives)
        print(f"VM {vm.id} is ready ({time.monotonic() - start:.0f} s)", flush=True)
        failed = run_checks(vm, args.checks or list(CHECKS))
    except VmError as e:
        print(f"the VM can't be used: {e}", file=sys.stderr)
        return 2
    finally:
        if vm and vm.id and args.keep:
            print(f"VM {vm.id} is still running at {vm.ip}")
        elif vm and vm.id:
            try:
                vm.delete()
            except VmError:
                traceback.print_exc()
    print(f"{failed} failed; logs in {args.out}" if failed else "all passed")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
