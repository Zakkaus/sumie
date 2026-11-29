"""Exercise gate verdicts without launching a compositor or a macOS runner."""
import contextlib
import io
import os
from pathlib import Path
import runpy
import signal
import subprocess
import sys
import tempfile
import time
import unittest
from unittest.mock import Mock, patch

sys.dont_write_bytecode = True
SCRIPTS = Path(__file__).resolve().parent
GATE = runpy.run_path(str(SCRIPTS / "check-gate.py"))["main"]


class GateTests(unittest.TestCase):
    def test_pasteboard_rejects_a_duplicate_in_the_final_record(self):
        pasteboard = runpy.run_path(str(SCRIPTS / "macos/pasteboard.py"))
        plain = pasteboard["CONTENT"].encode().hex()
        framed = pasteboard["framed"](pasteboard["CONTENT"])
        check = Mock()
        check.keys.await_recorded.side_effect = [plain, framed]
        check.keys.stop.side_effect = [plain, framed * 2]
        with contextlib.redirect_stdout(io.StringIO()):
            with self.assertRaisesRegex(pasteboard["Violation"], "pasteboard: framed: recorded"):
                pasteboard["case_paste"](check)

    def test_throughput_cannot_check_when_head_fails(self):
        frames = runpy.run_path(str(SCRIPTS / "macos/frames.py"))
        with tempfile.TemporaryDirectory() as home:
            runner = Mock(home=Path(home))

            def shell(_command):
                # head fails at once; base64 encodes what little it got, a second later.
                (runner.home / "throughput.start").touch()
                (runner.home / "throughput.head").write_text("1\n")
                done = runner.home / "throughput.done"
                done.touch()
                os.utime(done, (time.time() + 1, time.time() + 1))

            runner.send.side_effect = shell
            runner.wait_for_file.return_value = time.monotonic()
            with contextlib.redirect_stdout(io.StringIO()), \
                 self.assertRaisesRegex(frames["CannotCheck"], "head exited with 1"):
                frames["case_throughput"](runner, None, {})

    def test_lifetime_screen_hides_only_on_a_reading_that_shows_it(self):
        screen_class = runpy.run_path(str(SCRIPTS / "macos/lifetime.py"))["Screen"]
        on, off = (0, "0 0 640 480 1\n"), (0, "0 0 640 480 0\n")
        gone, crashed = (1, "none\n"), (-11, "")
        for minimized, readings, hidden in ((False, [on, crashed, on, off], 4),
                                            (True, [on, off, off, gone], 4)):
            with self.subTest(minimized=minimized):
                screen = object.__new__(screen_class)
                screen.tool, screen.pid, screen.offscreen, screen.polling = "cgtool", 42, None, True
                screen.minimized = minimized
                calls = iter(range(1, len(readings) + 1))
                count = 0

                def bounds(*_args, **_kwargs):
                    nonlocal count
                    count = next(calls)
                    screen.polling = count < len(readings)
                    code, stdout = readings[count - 1]
                    return subprocess.CompletedProcess([], code, stdout, "")

                with patch.object(subprocess, "run", bounds), patch.object(time, "sleep"), \
                     patch.object(time, "monotonic", lambda: count):
                    screen.poll()
                self.assertEqual(screen.offscreen, hidden)

    def test_a_timed_out_macos_check_stops_what_it_started(self):
        macos = sys.modules["gates.macos"]
        with tempfile.TemporaryDirectory() as root:
            script = Path(root) / "scripts/macos/keys.py"
            script.parent.mkdir(parents=True)
            # Like a check whose runner outlives it: a child that ignores the check's end.
            script.write_text("import pathlib, subprocess, sys, time\n"
                              "child = subprocess.Popen(['sleep', '60'])\n"
                              "pathlib.Path(sys.argv[1]).write_text(str(child.pid))\n"
                              "time.sleep(60)\n")
            pidfile = Path(root) / "child.pid"
            with patch.object(macos, "ROOT", Path(root)), patch.object(macos, "FRAME_TIMEOUT", 2), \
                 patch.object(macos, "runner_binary", return_value=str(pidfile)), \
                 patch.object(sys, "platform", "darwin"), contextlib.redirect_stderr(io.StringIO()):
                self.assertEqual(macos.check_macos_keys(), 1)
            pid = int(pidfile.read_text())
            end = time.monotonic() + 3
            try:
                while time.monotonic() < end:
                    os.kill(pid, 0)
                    time.sleep(0.05)
            except ProcessLookupError:
                return
            os.kill(pid, signal.SIGKILL)
            self.fail("the check's child outlived its timeout")

    def test_panes_cannot_check_without_kscreen_doctor(self):
        with patch.object(sys, "platform", "linux"), patch.object(sys, "argv", ["check-gate.py", "panes"]), \
             patch("gates.panes.shutil.which", side_effect=lambda tool: None if tool == "kscreen-doctor" else tool), \
             patch("gates.panes.built_binary", side_effect=AssertionError("fixture cannot run")), \
             contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()) as stderr:
            self.assertEqual(GATE(), 2)
        self.assertIn("kscreen-doctor", stderr.getvalue())

    def test_panes_distinguishes_setup_errors_from_stalls(self):
        for stdout, expected in (("", 2), ("FAIL: pane 7 starved: a line waited\n", 1)):
            with self.subTest(expected=expected), tempfile.TemporaryDirectory() as artifacts, \
                 patch.object(sys, "platform", "linux"), patch.object(sys, "argv", ["check-gate.py", "panes"]), \
                 patch("gates.panes.shutil.which", side_effect=lambda tool: tool), \
                 patch("gates.panes.built_binary", return_value="sumie"), \
                 patch("gates.panes.tempfile.mkdtemp", return_value=artifacts), \
                 patch("gates.panes.subprocess.run", return_value=subprocess.CompletedProcess([], 1, stdout)), \
                 contextlib.redirect_stdout(io.StringIO()) as output, contextlib.redirect_stderr(io.StringIO()):
                self.assertEqual(GATE(), expected)
                if stdout:
                    self.assertIn(stdout, output.getvalue())

    def test_macos_quit_preserves_fixture_exit_status(self):
        for script in ("check-gate.py", "negative-controls.py"):
            main = runpy.run_path(str(SCRIPTS / script))["main"]
            for status in (0, 1, 2):
                with self.subTest(script=script, status=status), \
                     patch.object(sys, "argv", [script, "macos-quit"]), \
                     patch.dict(os.environ, SUMIE_SPIKE_EVIDENCE="unused"), \
                     patch.object(subprocess, "call", return_value=status), contextlib.redirect_stdout(io.StringIO()):
                    self.assertEqual(main(), status)

    def test_darwin_file_drop_does_not_probe_linux_only_tests(self):
        from negative import input as probes

        with patch.object(sys, "platform", "darwin"), patch.object(probes, "probe") as probe:
            probes.file_drop_controls()
        names = {call.args[0] for call in probe.call_args_list}
        self.assertIn("a drop breaks out of POSIX quoting", names)
        self.assertIn("consecutive dropped files arrive as separate pastes", names)
        self.assertNotIn("a drop ignores bracketed paste", names)
        self.assertNotIn("a drop accepts a remote file URI", names)

    def test_darwin_fast_does_not_run_window_scenarios(self):
        with tempfile.TemporaryDirectory() as scratch:
            bin_dir = Path(scratch)
            for name, script in {
                "uname": "echo Darwin\n",
                "python3": 'case "${2-}" in macos-*) exit 2;; clippy-macos-ci) echo "$2";; esac\n',
            }.items():
                tool = bin_dir / name
                tool.write_text(f"#!/bin/sh\n{script}")
                tool.chmod(0o700)
            result = subprocess.run(["sh", SCRIPTS / "check-all.sh", "--fast"],
                                    env={**os.environ, "PATH": f"{scratch}{os.pathsep}{os.defpath}"},
                                    capture_output=True, text=True, check=False)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout.strip(), "clippy-macos-ci")


if __name__ == "__main__":
    unittest.main()
