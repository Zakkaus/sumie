"""Platform-independent regressions for the macOS cycle sampler."""
import subprocess
import unittest
from unittest.mock import patch

import cycles


class CycleResources(unittest.TestCase):
    def sample(self, baseline, readings, *, now=0.0):
        values = {key: iter(series) for key, series in readings.items()}

        def resources(_pid, pending, _deadline):
            for key in values:
                if key in pending:
                    yield key, next(values[key])

        def sleep(delay):
            nonlocal now
            now += delay

        with (patch.object(cycles, "COUNTS", tuple(values)),
              patch.object(cycles, "resources", resources),
              patch.object(cycles.time, "monotonic", lambda: now),
              patch.object(cycles.time, "sleep", sleep)):
            return cycles.settled(42, baseline, 0.0)

    def test_lsof_counts_only_numeric_fds_and_rejects_failed_output(self):
        command = ["lsof", "-n", "-P", "-p", "42", "-Ff"]
        output = "p42\nfcwd\nftxt\nfmem\nf0\nf3\n"
        with patch.object(cycles.subprocess, "run", side_effect=[
            subprocess.CompletedProcess(command, 1, output),
            subprocess.CompletedProcess(command, 0, output),
        ]) as run:
            deadline = cycles.time.monotonic() + 6
            self.assertEqual(dict(cycles.resources(42, {"fds"}, deadline)), {"fds": None})
            self.assertEqual(dict(cycles.resources(42, {"fds"}, deadline)), {"fds": {0, 3}})
        self.assertEqual(list(run.call_args.args[0]), command)

    def test_baseline_waits_for_each_metric_to_agree_not_its_minimum(self):
        sample, pending, _ = self.sample(None, {"fds": [None, {0}, {0}], "threads": [2, 3, 3]})
        self.assertEqual(sample, {"fds": 1, "threads": 3})
        self.assertFalse(pending)

    def test_fd_leak_does_not_get_a_new_deadline_after_reap(self):
        sample, pending, fds = self.sample({"fds": 1}, {"fds": [{0, 8}]}, now=5.75)
        self.assertEqual(pending, {"fds"})
        self.assertEqual(sample, {"fds": 2})
        self.assertEqual(fds, {0, 8})

    def test_vmmap_rows_count_each_region_type_and_a_missing_type_as_zero(self):
        command = ["vmmap", "-summary", "42"]
        output = ("IOSurface                   48K      0K      0K      0K      0K      0K      0K        3\n"
                  "IOAccelerator               64K     64K     64K      0K      0K      0K      0K        2\n")
        with patch.object(cycles.subprocess, "run", side_effect=[
            subprocess.CompletedProcess(command, 1, output),
            subprocess.CompletedProcess(command, 0, output),
        ]):
            deadline = cycles.time.monotonic() + 6
            self.assertIsNone(cycles.regions(42, deadline))
            self.assertEqual(cycles.regions(42, deadline), {"iosurface_regions": 3, "ioaccelerator_regions": 0})

    def test_regions_that_wander_above_the_peak_and_back_have_not_grown(self):
        peak = {"iosurface_regions": 3}
        cache = [5, 5, 4, 7, 5, 6, 5, 5, 5, 6]
        self.assertEqual(cycles.grown(peak, {"iosurface_regions": [9] * 20 + cache}), {})
        self.assertEqual(cycles.grown(peak, {"iosurface_regions": [9] * (cycles.WINDOW - 1)}), {})

    def test_a_region_left_by_each_close_grows_past_the_slack(self):
        peak = {"iosurface_regions": 3, "ioaccelerator_regions": 4}
        history = {"iosurface_regions": list(range(4, 20)), "ioaccelerator_regions": [4] * 16}
        self.assertEqual(cycles.grown(peak, history), {"iosurface_regions": 10})


if __name__ == "__main__":
    unittest.main()
