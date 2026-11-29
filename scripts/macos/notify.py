#!/usr/bin/env python3
"""Check denial, reauthorization and delivery from a hidden tab in the same foreground app."""
from errno import ENXIO
import os
from pathlib import Path
import plistlib
import shlex
import shutil
import subprocess
import sys
import tempfile
import time
from uuid import uuid4

sys.dont_write_bytecode = True
from frames import CannotCheck, Runner, SCRIPTS  # noqa: E402

APP_NAME = "sumie notification test"


def bundle(scratch, binary):
    app = scratch / "sumie.app"
    executable = app / "Contents/MacOS/sumie"
    executable.parent.mkdir(parents=True)
    shutil.copy2(binary, executable)
    (app / "Contents/Info.plist").write_bytes(plistlib.dumps({
        "CFBundleExecutable": "sumie", "CFBundleName": APP_NAME,
        "CFBundleIdentifier": "io.github.zakkaus.sumie.notify-test", "CFBundlePackageType": "APPL",
        "CFBundleVersion": "1",
    }))
    subprocess.run(["codesign", "--force", "--sign", "-", app], check=True)
    return executable


def until(condition, timeout):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if condition():
            return True
        time.sleep(0.1)
    return False


def snapshot(runner, token):
    asked = time.monotonic()
    runner.poke(token + "\n")
    _, fields = runner.wait_for("notify", "snapshot", since=asked)
    status, foreground, matched = fields[2:]
    return status, foreground == "1", matched == "1"


def osc(writer, token):
    writer.write(f"\x1b]777;notify;title-{token};body-{token}\x1b\\".encode())


def check(runner, writer, log, tty):
    first, second = uuid4().hex, uuid4().hex
    status, foreground, _ = snapshot(runner, first)
    if status not in ("new", "denied"):
        print(f"Turn off Allow Notifications for {APP_NAME}, then refocus its window.", file=tty, flush=True)
        if not until(lambda: snapshot(runner, first)[:2] == ("denied", True), 45):
            raise CannotCheck("the test bundle must start with notifications off")
    elif not foreground:
        raise CannotCheck("the test window must be in front")
    if status == "new":
        print("Choose Don't Allow in the notification prompt.", file=tty, flush=True)
    osc(writer, first)
    if not until(lambda: "authorization denied or unavailable" in log.read_text(errors="replace"), 30):
        raise CannotCheck("the first notice did not receive a denial")
    print(f"Enable Allow Notifications and Show in Notification Center for {APP_NAME}, "
          "then refocus its window.", file=tty, flush=True)
    if not until(lambda: snapshot(runner, second)[:2] == ("enabled", True), 45):
        raise CannotCheck("the same app must be in front with Notification Center enabled")
    osc(writer, second)
    if not until(lambda: snapshot(runner, second) == ("enabled", True, True), 5):
        if snapshot(runner, second)[:2] != ("enabled", True):
            raise CannotCheck("the app lost focus or notification permission")
        print("macos-notify: Notification Center did not deliver the hidden tab's title and body", file=sys.stderr)
        return 1
    print("macos-notify: Notification Center delivered the hidden tab's title and body after reauthorization")
    return 0


def hidden_tab(runner, fifo):
    """Leave cat copying the fixture FIFO to the first tab's PTY, then show the second tab."""
    runner.report()
    runner.send(f"type cat {shlex.quote(str(fifo))}")
    deadline = time.monotonic() + 5
    while True:
        try:
            return os.fdopen(os.open(fifo, os.O_WRONLY | os.O_NONBLOCK), "wb", buffering=0)
        except OSError as error:
            if error.errno != ENXIO or time.monotonic() >= deadline:
                raise CannotCheck("the first tab did not open the fixture FIFO") from error
            time.sleep(0.05)


def show_second_tab(runner):
    runner.send("focus")
    if not until(lambda: snapshot(runner, "")[1], 5):
        raise CannotCheck("the test window did not take focus")
    asked = time.monotonic()
    runner.send("key 17 down command")  # Cmd+T
    _, fields = runner.wait_for("runner", "posted", "key", since=asked)
    if fields[-1] != "true":
        raise CannotCheck("cannot post Cmd+T; grant Accessibility and focus the test window")
    runner.send("key 17 up command")
    runner.wait_for("runner", "present", since=asked)
    marker = runner.home / "second-tab"
    runner.send(f"type touch {shlex.quote(str(marker))}")
    runner.wait_for_file(marker)


def main(binary):
    os.environ["RUST_LOG"] = "debug"
    with tempfile.TemporaryDirectory(prefix="sumie-notify.") as directory, open("/dev/tty", "w") as tty:
        scratch = Path(directory)
        hook = scratch / "notify-hook.dylib"
        subprocess.run(["xcrun", "clang", "-fobjc-arc", "-fblocks", "-Wall", "-Wextra", "-Werror",
                        "-dynamiclib", "-framework", "AppKit", "-framework", "UserNotifications",
                        "-framework", "Foundation",
                        SCRIPTS / "notify-hook.m", "-o", hook], check=True)
        log = scratch / "stderr.log"
        fifo = scratch / "notice"
        os.mkfifo(fifo)
        with log.open("w") as stderr:
            runner = Runner(bundle(scratch, binary), hook, str(scratch / "home"), stderr=stderr,
                            hook_fd="SUMIE_NOTIFY_HOOK_FD")
            try:
                if not runner.first.wait(30):
                    raise CannotCheck("no first frame")
                with hidden_tab(runner, fifo) as writer:
                    show_second_tab(runner)
                    status = check(runner, writer, log, tty)
            finally:
                exit_code = runner.close()
        if exit_code != 0:
            raise CannotCheck(f"the test bundle exited {exit_code}")
        return status


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1]))
    except (CannotCheck, OSError, subprocess.SubprocessError) as error:
        print(f"macos-notify: could not check: {error}", file=sys.stderr)
        sys.exit(2)
