from negative.probe import probe, replace_once


RECORD = 'scripts/perf/record.py'
BASELINE = 'scripts/perf/baseline.py'


def controls():
    for name, file, old, new, test in (
        ('one-sided comparison', RECORD, "worse = (delta > 0) == (candidate['direction'] == 'lower')",
         'worse = True', 'test_bounds_and_direction'),
        ('exclusive inner bound', RECORD, 'abs(delta) + error <= bound', 'abs(delta) + error < bound',
         'test_bounds_and_direction'),
        ('population deviation', RECORD, 'statistics.stdev(ref)', 'statistics.pstdev(ref)',
         'test_bounds_and_direction'),
        ('coarse observations pass', RECORD, "verdict = 'indeterminate'", "verdict = 'unchanged'", 'test_cli'),
        ('average hides idle activity', RECORD, 'any(v != 0 for v in run)', 'right > left',
         'test_zero_is_absolute_per_round'),
        ('short run accepted', RECORD, 'len(series) == ROUNDS and ', '', 'test_cli'),
        ('aborted record admitted', RECORD, " and record['status'] == 'complete'", '', 'test_cli'),
        ('failed flush publishes record', RECORD, 'os.fsync(stream.fileno())', 'stream.flush()',
         'test_failed_write_never_replaces_record'),
        ('truncated trace discarded', BASELINE, 'not data and self.pending', 'False', 'test_trace'),
        ('mixed startup endpoints', BASELINE, 'endpoint=method if',
         "endpoint=('presented' if name == 'sumie' else method) if", 'test_cli'),
        ('mislabeled memory units', BASELINE, "'pss': ('KiB'", "'pss': ('MiB'", 'test_cli'),
        ('missing processor clocks', BASELINE, "cpu_khz=[r['cpu_khz'] for r in rounds]", 'cpu_khz=[]', 'test_cli'),
    ):
        probe(name, 'perf-records', file, replace_once(old, new), f'FAIL: {test}')
    probe('600-line helper', 'structure', RECORD,
          lambda text: text + '\n' * (601 - len(text.splitlines())), f'file length: {RECORD}')
