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
SPREAD = [10] * 6 + [7, 13, 7, 13]  # Mean 10, sample SD 2.
TRACE = (' -> xdg_wm_base#2.get_xdg_surface(new id xdg_surface#3, wl_surface#4)',
         ' -> xdg_surface#3.get_toplevel(new id xdg_toplevel#5)', ' -> xdg_surface#3.ack_configure(1)',
         ' -> wl_surface#4.attach(wl_buffer#6, 0, 0)', ' -> wl_surface#4.commit()',
         ' -> wp_presentation#7.feedback(wl_surface#4, new id wp_presentation_feedback#8)',
         'wp_presentation_feedback#8.presented(0, 5000, 1, 2, 0, 0, 0)')


def parse(data):
    trace = Trace()
    trace.drain(b'exec_us 0\n' + data)
    trace.drain(b'')
    return trace


def example():
    trace = parse(''.join(f'[00:00:00.{us:06}] {{Default Queue}} {m}\n' for us, m in enumerate(TRACE)).encode())
    sample = dict(startup=trace.first_buffer / 1000, first_present_ms=trace.presents[0] / 1000,
                  idle=0, cpu_khz=1000, load1=0.5, grid='80x24', sha256='a' * 64,
                  **memory('Rss: 96 kB\nPss: 32 kB\nPrivate_Dirty: 99 kB\n'))
    record = make_record({k: [sample] * 10 for k in ('Ghostty', 'sumie')}, 'buffered commit', CONTEXT)
    record['Ghostty']['startup']['values'], record['sumie']['startup']['values'] = SPREAD, [1] * 10
    return record


class RecordTests(unittest.TestCase):
    def test_bounds_and_direction(self):
        ref = dict(example()['Ghostty']['rss'], values=SPREAD, resolution=1)
        for direction, worse, better in [('lower', 'regression', 'improvement'),
                                         ('higher', 'improvement', 'regression')]:
            ref['direction'] = direction
            for delta, verdict in [(0, 'unchanged'), (3, 'unchanged'), (-3, 'unchanged'),
                                   (4, 'indeterminate'), (5, 'indeterminate'), (6, worse), (-6, better)]:
                with self.subTest(direction=direction, delta=delta):
                    self.assertEqual(compare(ref, dict(ref, values=[10 + delta] * 10)), (verdict, '±4.000'))

    def test_zero_is_absolute_per_round(self):
        ref = dict(example()['Ghostty']['idle'], values=[1] * 10)
        run = dict(ref, values=[0] * 9 + [10])  # Same mean as Ghostty, not zero every round.
        self.assertEqual(compare(ref, run)[0], 'above zero')
        self.assertEqual(compare(ref, dict(run, values=[0] * 10))[0], 'zero')

    def test_cli(self):
        ref = example()
        invalid = (2, 'invalid record:')
        for target, key, value, (status, text) in [
                ('sample', 'values', [1] * 10, (0, '10.000 | 1.000 | 2.000 | ±4.000 | improvement')),
                ('sample', 'values', [1] * 10, (0, 'PSS (KiB) | 32.000 | 32.000')),
                ('sample', 'resolution', 20, (2, '| indeterminate |')),
                ('run', 'version', 2, invalid), ('run', 'status', 'aborted', invalid),
                ('sample', 'unit', 's', invalid), ('sample', 'values', [1] * 9, invalid),
                ('sample', 'direction', 'higher', invalid), ('ctx', 'endpoint', 'presented', invalid),
                ('ctx', 'cpu_khz', [], invalid), ('ctx', 'capture_hz', 60, invalid), ('ctx', 'load1', None, invalid)]:
            with self.subTest(key=key, value=value), tempfile.TemporaryDirectory() as directory:
                run = copy.deepcopy(ref)
                sample = run['sumie']['startup']
                {'run': run, 'sample': sample, 'ctx': sample['context']}[target][key] = value
                paths = [Path(directory) / name for name in ('ref.json', 'record.json')]
                for path, record in zip(paths, (ref, run)):
                    write_record(path, record)
                result = subprocess.run([sys.executable, '-B', CLI, *paths], capture_output=True, text=True)
                self.assertEqual(result.returncode, status, result.stderr)
                self.assertIn(text, result.stderr if text == invalid[1] else result.stdout)

    def test_failed_write_never_replaces_record(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / 'record.json'
            write_record(path, {'status': 'aborted'})
            with patch('record.os.fsync', side_effect=OSError(errno.ENOSPC, 'disk full')):
                with self.assertRaises(OSError):
                    write_record(path, example())
            self.assertEqual(json.loads(path.read_text()), {'status': 'aborted'})
            self.assertEqual(list(path.parent.iterdir()), [path])

    def test_trace(self):
        trace = parse(''.join(f'[00:00:00.{us:06}] {m}\n' for us, m in enumerate(TRACE)).encode())
        self.assertEqual((trace.first_buffer, trace.presents), (4, [6]))
        with self.assertRaises(ValueError):
            parse(b'[00:00:00.000001]  -> wl_surface#4.comm')
