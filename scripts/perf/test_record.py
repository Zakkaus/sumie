import copy
import errno
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

from baseline import Trace, make_record, memory
from record import compare, write_record


CLI = Path(__file__).with_name('record.py')
CONTEXT = dict(host='test', os='Linux', cpu='cpu', gpu_driver='gpu/driver', clock='wall', date='2026-11-30',
               capture='none', capture_hz=None, workload='idle-v1', font='mono 15', power='performance',
               output='1600x1000@60/1.25', statistic='mean')


def example():
    trace = Trace()
    trace.drain(b'exec_us 0\n')
    for us, message in enumerate((
            ' -> xdg_wm_base#2.get_xdg_surface(new id xdg_surface#3, wl_surface#4)',
            ' -> xdg_surface#3.get_toplevel(new id xdg_toplevel#5)',
            ' -> xdg_toplevel#5.set_title("private: -> wl_surface#4.commit()")',
            ' -> xdg_surface#3.ack_configure(1)', ' -> wl_surface#4.attach(wl_buffer#6, 0, 0)',
            ' -> wl_surface#4.commit()', ' -> wp_presentation#7.feedback(wl_surface#4, new id wp_presentation_feedback#8)',
            'wp_presentation_feedback#8.presented(0, 5000, 1, 2, 0, 0, 0)')):
        trace.drain(f'[00:00:00.{us:06}] {{Default Queue}} {message}\n'.encode())
    assert trace.first_buffer == 5 and trace.presents == [7]
    sample = dict(startup=trace.first_buffer / 1000, first_present_ms=trace.presents[0] / 1000,
                  idle=0, cpu_khz=1000, load1=0.5, grid='80x24', sha256='a' * 64,
                  **memory('Rss: 96 kB\nPss: 32 kB\nPrivate_Dirty: 99 kB\n'))
    return make_record({k: [sample.copy() for _ in range(10)] for k in ('Ghostty', 'sumie')},
                       'buffered commit', CONTEXT)


class RecordTests(unittest.TestCase):
    def test_bounds_and_direction(self):
        ref = example()['Ghostty']['rss']
        ref.update(values=[10] * 6 + [7, 13, 7, 13], resolution=1)
        for direction, worse, better in [('lower', 'regression', 'improvement'),
                                         ('higher', 'improvement', 'regression')]:
            ref['direction'] = direction
            for delta, verdict in [(0, 'unchanged'), (3, 'unchanged'), (-3, 'unchanged'),
                                   (4, 'indeterminate'), (5, 'indeterminate'), (6, worse), (-6, better)]:
                with self.subTest(direction=direction, delta=delta):
                    self.assertEqual(compare(ref, dict(ref, values=[10 + delta] * 10)), (verdict, '±4.000'))

    def test_zero_is_absolute_per_round(self):
        ref = example()['Ghostty']['idle']
        ref['values'] = [1] * 10
        run = dict(ref, values=[0] * 9 + [10])  # Same mean as Ghostty, not zero every round.
        self.assertEqual(compare(ref, run)[0], 'above zero')
        self.assertEqual(compare(ref, dict(run, values=[0] * 10))[0], 'zero')

    def cli(self, reference, candidate):
        with tempfile.TemporaryDirectory() as directory:
            ref, run = (Path(directory) / name for name in ('ref.json', 'record.json'))
            write_record(ref, reference)
            write_record(run, candidate)
            self.assertNotIn('private:', run.read_text())
            return subprocess.run([sys.executable, '-B', CLI, ref, run], capture_output=True, text=True)

    def test_offline_trace_rollup_and_resolution(self):
        record = example()
        run = copy.deepcopy(record)
        for side in (record, run):
            for name in ('Ghostty', 'sumie'):
                side[name]['startup']['values'] = [10] * 6 + [7, 13, 7, 13]
        run['sumie']['startup']['values'] = [1] * 10
        result = self.cli(record, run)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn('10.000 | 1.000 | 2.000 | ±4.000 | improvement', result.stdout)
        self.assertIn('PSS (KiB) | 32.000 | 32.000', result.stdout)
        run['sumie']['startup']['resolution'] = 20
        result = self.cli(record, run)
        self.assertEqual(result.returncode, 2)
        self.assertIn('indeterminate', result.stdout)

    def test_reject_invalid_record(self):
        ref = example()
        for target, key, value in [('run', 'version', 2), ('run', 'status', 'aborted'),
                                   ('sample', 'unit', 's'), ('sample', 'values', [1] * 9),
                                   ('sample', 'direction', 'higher'), ('ctx', 'endpoint', 'presented'),
                                   ('ctx', 'cpu_khz', []), ('ctx', 'capture_hz', 60), ('ctx', 'load1', None)]:
            with self.subTest(key=key):
                run = copy.deepcopy(ref)
                sample = run['sumie']['startup']
                {'run': run, 'sample': sample, 'ctx': sample['context']}[target][key] = value
                result = self.cli(ref, run)
                self.assertEqual(result.returncode, 2, result.stdout)
                self.assertIn('invalid record', result.stderr)
                self.assertFalse(result.stdout)

    def test_failed_write_never_replaces_record(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / 'record.json'
            write_record(path, {'status': 'aborted'})
            with patch('record.os.fsync', side_effect=OSError(errno.ENOSPC, 'disk full')):
                with self.assertRaises(OSError):
                    write_record(path, example())
            self.assertEqual(json.loads(path.read_text()), {'status': 'aborted'})
            self.assertEqual(list(path.parent.iterdir()), [path])

    def test_truncated_trace_is_not_idle(self):
        trace = Trace()
        trace.drain(b'[00:00:00.000001]  -> wl_surface#4.comm')
        with self.assertRaises(ValueError):
            trace.drain(b'')
