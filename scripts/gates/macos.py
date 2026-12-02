"""The macOS gates: wake, keys, typed shell, pasteboard, frame slot, close and Quit, and signing."""
import contextlib
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile

from gates.build import ROOT, CannotCheck, built_binary, runner_binary

WAKE_MODES = ("default", "event-tracking", "modal-panel")
WAKE_LIMIT_NS = 100_000_000
WAKE_TIMEOUT = 120
# The terminal driver's frame-slot checks; scripts/macos/frames.py runs one case per gate.
FRAME_GATES = {"macos-resize": "resize", "macos-idle": "idle", "macos-flood": "flood",
               "macos-timeout": "timeout", "macos-throughput": "throughput",
               "macos-loading": "loading"}
FRAME_TIMEOUT = 300
# The close and Quit contract; scripts/macos/lifetime.py runs each case in a fresh process.
# Hosted CI only records macos-cycles' counts (SUMIE_TIMING=record).
LIFETIME_GATES = {"macos-close": ("close", "two-close"),
                  "macos-repeat": ("repeat", "two-quit", "two-quit-cancel"),
                  "macos-fatal": ("fatal", "fatal-twice", "fatal-quit", "panic", "two-fatal", "closed-stderr"),
                  "macos-system": ("system", "system-fatal", "two-system"),
                  "macos-stuck": ("stuck", "stuck-system"), "macos-exit": ("exit", "cycle-quit", "two-exit"),
                  "macos-new-window": ("new-window", "new-twice", "new-close"), "macos-cycles": ("cycles", "cycles-kept")}
LIFETIME_TIMEOUT = 120
# scripts/macos/windows.py runs the rest, with a second window.
LIFETIME_CASES = {"close", "repeat", "closed-stderr", "fatal", "fatal-twice", "fatal-quit", "panic", "system",
                  "system-fatal", "stuck", "stuck-system", "exit", "cycle-quit", "cycles"}
# Close and Quit the way a person does; scripts/macos/routes.py needs Accessibility, so hosts
# without it set SUMIE_QUIT_ROUTES=skip.
ROUTE_CASES = ("close-button", "cmd-q", "menu-quit", "dock-quit", "minimized")
# 200 cycles, with repeated resource probes after each reap.
CYCLES_TIMEOUT = 900
MACOS = ROOT / "scripts/macos"
# The two Mach-Os the CI macOS job builds anyway; they differ, so their CDHashes do.
SIGNING_BUILDS = {"release": ("--release", "--features", "macos-ci"), "debug": ()}


def run_check(script, *args, timeout):
    """Run a check script in its own process group and return its exit status. The whole group
    goes when it returns or times out, so no runner, tool or window a probe started as its own
    process outlives the case or its HOME; an interrupt is passed on first, since the group is
    not the terminal's foreground group."""
    process = subprocess.Popen([sys.executable, ROOT / "scripts/macos" / script, *args], process_group=0)
    try:
        return process.wait(timeout=timeout)
    except KeyboardInterrupt:
        os.killpg(process.pid, signal.SIGINT)
        process.wait()
        raise
    finally:
        with contextlib.suppress(ProcessLookupError):
            os.killpg(process.pid, signal.SIGKILL)
        process.wait()


def check_macos_wake():
    """A pipe write during each AppKit run-loop mode reaches the handler within 100 ms."""
    if sys.platform != "darwin":
        raise CannotCheck("the wake scenario needs the macOS window server")
    binary = runner_binary()
    with tempfile.TemporaryDirectory(prefix="sumie-wake.") as home:
        env = {**os.environ, "SUMIE_MACOS_CI_RUNNER": "wake", "HOME": home,
               "XDG_CONFIG_HOME": str(Path(home) / "config")}
        try:
            result = subprocess.run([binary], env=env, stdin=subprocess.DEVNULL, capture_output=True,
                                    text=True, timeout=WAKE_TIMEOUT)
        except subprocess.TimeoutExpired:
            print("macos-wake: the scenario timed out", file=sys.stderr)
            return 1
    print(result.stderr, end="", file=sys.stderr)
    legs = {}
    for line in result.stdout.splitlines():
        fields = line.split()
        if fields[:2] == ["runner", "wake"] and len(fields) == 6:
            legs[fields[2]] = fields[3:]
    errors = []
    if result.returncode or "runner wake done" not in result.stdout:
        errors.append(f"macos-wake: the scenario exited {result.returncode} without finishing")
    for mode in WAKE_MODES:
        if mode not in legs:
            errors.append(f"macos-wake: {mode}: no report")
            continue
        latency, arrived, inside = legs[mode]
        if latency == "none" or inside != "true":
            errors.append(f"macos-wake: {mode}: no wake inside the 300 ms interval")
        elif arrived != mode:
            errors.append(f"macos-wake: {mode}: the wake ran in the {arrived} mode")
        elif int(latency) > WAKE_LIMIT_NS:
            errors.append(f"macos-wake: {mode}: {int(latency) / 1e6:.1f} ms exceeds 100 ms")
        else:
            print(f"macos-wake: {mode}: write to handler {int(latency) / 1e6:.3f} ms")
    for error in errors:
        print(error, file=sys.stderr)
    return int(bool(errors))


def check_macos_frames(case):
    """One frame-slot case on the terminal driver; see scripts/macos/frames.py."""
    if sys.platform != "darwin":
        raise CannotCheck("the frame-slot checks need the macOS window server")
    binary = runner_binary()
    try:
        return run_check("frames.py", case, binary, timeout=FRAME_TIMEOUT)
    except subprocess.TimeoutExpired:
        print(f"macos-{case}: the case timed out", file=sys.stderr)
        return 1


def check_macos_keys():
    """Keys and focus through the terminal driver to a recorder; see scripts/macos/keys.py."""
    if sys.platform != "darwin":
        raise CannotCheck("the keyboard check needs the macOS window server")
    binary = runner_binary()
    try:
        return run_check("keys.py", binary, timeout=FRAME_TIMEOUT)
    except subprocess.TimeoutExpired:
        print("macos-keys: the check timed out", file=sys.stderr)
        return 1


def check_macos_shell():
    """Typed commands in the account's login shell, against the VT and the presented frames; see
    scripts/macos/shell.py."""
    if sys.platform != "darwin":
        raise CannotCheck("the typed-shell check needs the macOS window server")
    binary = runner_binary()
    try:
        return run_check("shell.py", binary, timeout=FRAME_TIMEOUT)
    except subprocess.TimeoutExpired:
        print("macos-shell: the check timed out", file=sys.stderr)
        return 1


def check_macos_ime():
    """Input-method events and the real input method to a recorder; see scripts/macos/ime.py."""
    if sys.platform != "darwin":
        raise CannotCheck("the input-method check needs the macOS window server")
    binary = runner_binary()
    try:
        return run_check("ime.py", binary, timeout=FRAME_TIMEOUT)
    except subprocess.TimeoutExpired:
        print("macos-ime: the check timed out", file=sys.stderr)
        return 1


def check_macos_pasteboard():
    """Copy and paste through the helpers on a named board; see scripts/macos/pasteboard.py."""
    if sys.platform != "darwin":
        raise CannotCheck("the pasteboard check needs the macOS window server")
    binary = runner_binary()
    try:
        return run_check("pasteboard.py", binary, timeout=FRAME_TIMEOUT)
    except subprocess.TimeoutExpired:
        print("macos-pasteboard: the check timed out", file=sys.stderr)
        return 1


def check_macos_routes():
    """Close button, Cmd+Q, menu, Dock and repeated Quit while minimized; see scripts/macos/routes.py."""
    if sys.platform != "darwin":
        raise CannotCheck("the close and Quit routes need the macOS window server")
    if os.environ.get("SUMIE_QUIT_ROUTES") == "skip":
        print("macos-routes: skipped (SUMIE_QUIT_ROUTES=skip: no Accessibility on this host)")
        return 0
    binary = runner_binary()
    codes = []
    for case in ROUTE_CASES:
        try:
            codes.append(run_check("routes.py", case, binary, timeout=LIFETIME_TIMEOUT))
        except subprocess.TimeoutExpired:
            print(f"macos-routes: {case}: the case timed out", file=sys.stderr)
            codes.append(1)
    return 2 if 2 in codes else int(any(codes))


def check_macos_lifetime(cases):
    """Close and Quit cases on the terminal driver; see scripts/macos/lifetime.py and windows.py."""
    if sys.platform != "darwin":
        raise CannotCheck("the close and Quit checks need the macOS window server")
    binary = runner_binary()
    codes = []
    for case in cases:
        try:
            script = "lifetime.py" if case in LIFETIME_CASES else "windows.py"
            codes.append(run_check(script, case, binary,
                                   timeout=CYCLES_TIMEOUT if case.startswith("cycles") else LIFETIME_TIMEOUT))
        except subprocess.TimeoutExpired:
            print(f"macos-{case}: the case timed out", file=sys.stderr)
            codes.append(1)
    return 2 if 2 in codes else int(any(codes))


def certificate(directory, name):
    """A disposable code-signing certificate and its p12. `security import` does not read the AES
    and PBKDF2 that OpenSSL 3 and later default to; 3DES with a SHA-1 MAC it reads, and unlike
    -legacy's RC2 they need no legacy provider (the runner's openssl is OpenSSL 4)."""
    key, pem, p12 = (directory / f"{name}.{suffix}" for suffix in ("key", "pem", "p12"))
    subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-days", "1",
                    "-subj", f"/CN=sumie signing gate {name}", "-keyout", key, "-out", pem,
                    "-passout", "pass:gate", "-addext", "basicConstraints=critical,CA:false",
                    "-addext", "keyUsage=critical,digitalSignature",
                    "-addext", "extendedKeyUsage=critical,codeSigning"], check=True, capture_output=True)
    subprocess.run(["openssl", "pkcs12", "-export", "-inkey", key, "-in", pem, "-out", p12,
                    "-passin", "pass:gate", "-passout", "pass:gate", "-keypbe", "PBE-SHA1-3DES",
                    "-certpbe", "PBE-SHA1-3DES", "-macalg", "sha1"], check=True, capture_output=True)
    return pem, p12


def codesign_display(app, *flags):
    result = subprocess.run(["codesign", "-d", *flags, app], capture_output=True, text=True)
    return (result.stdout + result.stderr).splitlines()


def check_macos_signing():
    """The release signing path with a disposable certificate: keychain.sh, bundle.sh and the pin
    check that release.yml runs on the mounted app, on two different builds; each build also
    satisfies the other's designated requirement, as an update must."""
    if sys.platform != "darwin":
        raise CannotCheck("codesign and security exist only on macOS")
    binaries = {name: built_binary(*flags) for name, flags in SIGNING_BUILDS.items()}
    with tempfile.TemporaryDirectory(prefix="sumie-signing.") as directory:
        tmp = Path(directory)
        pinned = certificate(tmp, "pinned")
        pem, p12 = pinned
        keychain = tmp / "gate.keychain-db"
        licenses = tmp / "THIRD-PARTY-LICENSES"
        licenses.write_text("gate\n")
        env = {**os.environ, "SUMIE_SIGN_PEM": str(pem), "SUMIE_SIGN_P12_PASSWORD": "gate",
               "SUMIE_SIGN_KEYCHAIN": str(keychain)}
        try:
            subprocess.run([MACOS / "keychain.sh", "create", keychain, p12], env=env, check=True)
            apps = {name: subprocess.run([MACOS / "bundle.sh", binary, tmp / name, licenses], env=env,
                                         check=True, stdout=subprocess.PIPE, text=True).stdout.strip()
                    for name, binary in binaries.items()}
        finally:
            subprocess.run([MACOS / "keychain.sh", "delete", keychain], check=True)
        errors = signing_errors(apps, pinned[0])
    for error in errors:
        print(error, file=sys.stderr)
    return int(bool(errors))


def signing_errors(apps, pinned_pem):
    errors = []
    pinned_env = {**os.environ, "SUMIE_SIGN_PEM": str(pinned_pem)}
    for name, app in apps.items():
        if subprocess.run([MACOS / "signing.sh", "verify", app], env=pinned_env).returncode:
            errors.append(f"macos-signing: {name}: the app does not satisfy the pinned requirement")
    cdhashes = {line for app in apps.values() for line in codesign_display(app, "-vvv")
                if line.startswith("CDHash=")}
    if len(cdhashes) != len(apps):
        errors.append(f"macos-signing: expected {len(apps)} different CDHashes, got {sorted(cdhashes)}")
    designated = {name: [line.removeprefix("designated => ") for line in codesign_display(app, "-r-")
                         if line.startswith("designated => ")] for name, app in apps.items()}
    for name, app in apps.items():
        for other, requirement in designated.items():
            if other != name and (len(requirement) != 1 or subprocess.run(
                    ["codesign", "--verify", "--deep", "--strict", "-R", "=" + requirement[0], app]).returncode):
                errors.append(f"macos-signing: {name}: the app does not satisfy {other}'s explicit "
                              f"designated requirement {requirement}")
    if not errors:
        print(f"macos-signing: {' and '.join(apps)} satisfy the pinned requirement and each other's")
    return errors
