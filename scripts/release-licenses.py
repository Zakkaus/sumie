import json
import os
import re
import subprocess
import sys
from pathlib import Path

build, report = map(Path, sys.argv[1:])
about = json.loads(report.read_text(encoding="utf-8"))
licenses = about["licenses"]
covered = set()
for entry in licenses:
    crates = [use["crate"] for use in entry["used_by"]]
    names = ", ".join(crate["name"] for crate in crates)
    if not (entry["text"] or "").strip():
        sys.exit(f"Empty {entry['id']} license text: {names}")
    if entry["source_path"] is None and any((crate["source"] or "").startswith("git+") for crate in crates):
        sys.exit(f"Missing checkout license: {names}")
    covered.update(crate["id"] for crate in crates)
for item in about["crates"]:
    if item["package"]["id"] not in covered:
        sys.exit(f"Missing license text: {item['package']['id']}")

package = subprocess.check_output(["cargo", "pkgid", "--locked", "-p", "sumie-vt"], text=True).strip()
with build.open(encoding="utf-8") as lines:
    for message in map(json.loads, lines):
        if message["reason"] == "build-script-executed" and message["package_id"] == package:
            source = Path(dict(message["env"])["SUMIE_GHOSTTY_SOURCE"])
            break
    else:
        sys.exit("No sumie-vt build output in Cargo messages")

print("Third-party licenses")
for entry in licenses:
    print(f"\n{entry['name']}")
    for use in entry["used_by"]:
        crate = use["crate"]
        print(f"- {crate['name']} {crate['version']}")
    print(entry["text"])

# libghostty-vt.a also holds the packages Ghostty reports as linked, the oniguruma
# that build.rs enables, and Zig's compiler_rt and standard library.
packages = json.loads((source / "deps/libghostty-vt-third-party.json").read_text(encoding="utf-8"))
oniguruma = (source / "pkg/oniguruma/build.zig.zon").read_text(encoding="utf-8")
zig = subprocess.check_output([os.environ.get("ZIG", "zig"), "env"], text=True)
notices = [
    ("libghostty-vt (Ghostty)", source, ["LICENSE"]),
    ("libghostty-rs bindings", Path("crates/sumie-vt"), ["LICENSE.bindings"]),
    ("Dracula and Solarized Light color schemes", Path("third_party/licenses"), ["colors-MIT.txt"]),
]
linked = [package for package in packages["third_party"] if package["use"] == "linked"]
linked.append({
    "name": "oniguruma",
    "kind": "zig-package",
    "version": re.search(r'\.version = "([^"]+)"', oniguruma)[1],
    "hash": re.search(r'\.hash = "([^"]+)"', oniguruma)[1],
})
for package in linked:
    vendored = package["kind"] == "vendored"
    root = source / package["path"] if vendored else source / "zig-pkg" / package["hash"]
    notices.append((f"{package['name']} {package['version']}", root, ["LICENSE*", "COPYING*"]))
zig_root = Path(re.search(r'\.lib_dir = "([^"]+)"', zig)[1]).parent
notices.append(("Zig compiler_rt and standard library", zig_root, ["LICENSE"]))
# uucode's LICENSE.md points to two files its release archive leaves out.
notices.append(("uucode Unicode data and UTF-8 decoder", Path("third_party/licenses"), ["uucode-LICENSE_*"]))
for title, root, patterns in notices:
    paths = sorted(path for pattern in patterns for path in root.glob(pattern))
    if not paths:
        sys.exit(f"Missing {title} license: {root}")
    print(f"\n{title}")
    for path in paths:
        text = path.read_text(encoding="utf-8")
        if not text.strip():
            sys.exit(f"Empty license file: {path}")
        print(text)
