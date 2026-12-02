"""The terminal runner process the close and Quit checks drive, and the process groups they clean up."""
import os
from pathlib import Path
import re
import signal
import subprocess
import threading
import time

CONFIG = '[font]\nfamily = "Menlo"\n\n[cursor]\nblink = false\n\n[window]\nconfirm-close = {confirm}\n'
PHASE = re.compile(r"winit::quit: (\w+)")


class Runner:
    def __init__(self, binary, home, confirm_close, stderr_closed=False):
        self.home = Path(home)
        config = self.home / "config"
        (config / "sumie").mkdir(parents=True)
        state = Path(home) / "Library/Application Support/sumie"  # the first-run hint takes a key
        state.mkdir(parents=True)
        (state / "first-run").touch()
        (config / "sumie/sumie.toml").write_text(CONFIG.format(confirm=str(confirm_close).lower()))
        env = {**os.environ, "SUMIE_MACOS_CI_RUNNER": "terminal", "HOME": home, "XDG_CONFIG_HOME": str(config),
               "SHELL": "/bin/sh", "RUST_LOG": "debug"}
        self.binary = binary
        # A pipe without a reader: every write to it fails.
        read, write = os.pipe() if stderr_closed else (None, subprocess.PIPE)
        if read is not None:
            os.close(read)
        self.process = subprocess.Popen([binary], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                        stderr=write, bufsize=0, env=env)
        if read is not None:
            os.close(write)
        self.lock = threading.Lock()
        self.out, self.err = [], []
        self.exited = None
        self.child = None
        self.children = []
        for stream, lines in ((self.process.stdout, self.out), (self.process.stderr, self.err)):
            if stream is not None:
                threading.Thread(target=self.read, args=(stream, lines), daemon=True).start()
        self.waiter = threading.Thread(target=self.wait, daemon=True)
        self.waiter.start()

    def wait(self):
        self.process.wait()
        self.exited = time.monotonic()

    def read(self, stream, lines):
        for raw in stream:
            with self.lock:
                lines.append((time.monotonic(), raw.decode(errors="replace").rstrip("\n")))

    def send(self, command):
        try:
            self.process.stdin.write((command + "\n").encode())
        except BrokenPipeError:
            pass

    def lines(self, which, needle, since=0.0):
        with self.lock:
            return [(at, line) for at, line in (self.out if which == "out" else self.err)
                    if at >= since and needle in line]

    def first(self, which, needle, since=0.0):
        found = self.lines(which, needle, since)
        return found[0][0] if found else None

    def wait_for(self, which, needle, timeout, since=0.0):
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            at = self.first(which, needle, since)
            if at is not None:
                return at
            if self.process.poll() is not None:
                time.sleep(0.05)
                return self.first(which, needle, since)
            time.sleep(0.01)
        return None

    def phases(self):
        with self.lock:
            return [match[1] for _, line in self.err if (match := PHASE.search(line))]

    def wait_exit(self, timeout):
        self.waiter.join(max(timeout, 0.1))
        # Let the readers take the last lines.
        time.sleep(0.1)
        return None if self.waiter.is_alive() else self.process.returncode

    def stop(self):
        if self.process.poll() is None:
            self.process.kill()
        self.process.wait()
        for child in self.children:
            kill_group(child)
        kill_strays(self.binary)


def kill_strays(binary):
    """Kill the sumie processes left in this process group, such as a window that a probe started as
    its own process: none may outlive the case, its HOME, or show a crash dialog."""
    out = subprocess.run(["ps", "-A", "-o", "pid=,pgid=,args="], capture_output=True, text=True).stdout
    for line in out.splitlines():
        fields = line.split(None, 2)
        if (len(fields) == 3 and int(fields[1]) == os.getpgrp() and int(fields[0]) != os.getpid()
                and fields[2].startswith(binary)):
            try:
                os.kill(int(fields[0]), signal.SIGKILL)
            except ProcessLookupError:
                pass


def group_alive(pgid):
    out = subprocess.run(["ps", "-A", "-o", "pgid=,pid="], capture_output=True, text=True).stdout.split("\n")
    return [int(f[1]) for line in out if len(f := line.split()) == 2 and int(f[0]) == pgid]


def kill_group(pgid):
    if group_alive(pgid):
        os.killpg(pgid, signal.SIGKILL)
