"""Deletes from a target/ profile folder the compiled libraries sccache can give back, so that
rust-cache doesn't store them a second time. Usage: drop-sccache-libs.py target/debug

Cargo rebuilds everything that depends on a library that comes back. So the libraries that proc macros
and build scripts use stay: sccache can't cache build scripts, or proc macros on Windows, and all other
crates depend on them. `cargo check` output (.rmeta with no .rlib) stays too: it is small, and quicker
to restore in one piece.

Reads cargo's build-dir layout v2: build/<crate>/<hash>/{fingerprint,out}.
"""

import json
import shutil
import sys
from pathlib import Path

libs = {}  # fingerprint: folder
deps = {}  # fingerprint: fingerprints of what it was built from
keep = []  # fingerprints still to follow
for info in Path(sys.argv[1], "build").glob("*/*/fingerprint/*.json"):
    # Cargo writes a unit's own fingerprint as little-endian hex, and its dependencies' as numbers.
    unit = int.from_bytes(bytes.fromhex(info.with_suffix("").read_text()), "little")
    deps[unit] = [dep[3] for dep in json.loads(info.read_text())["deps"]]
    folder = info.parent.parent
    kinds = {file.suffix for file in folder.glob("out/*")}
    if info.name.startswith("build-script-") or kinds & {".so", ".dylib", ".dll"}:
        keep.append(unit)
    elif ".rlib" in kinds:
        libs[unit] = folder

if not libs:
    sys.exit("no compiled libraries found: has cargo's build-dir layout changed?")

found = len(libs)
while keep:
    unit = keep.pop()
    libs.pop(unit, None)
    keep += deps.pop(unit, [])

size = 0
for folder in libs.values():
    size += sum(file.stat().st_size for file in folder.rglob("*") if file.is_file())
    shutil.rmtree(folder)
print(f"dropped {len(libs)} of {found} compiled libraries, {size / 1e6:.0f} MB")
