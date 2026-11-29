from negative.probe import probe, replace_once


RECORD = 'scripts/perf/record.py'


def controls():
    for name, old, new, test in (
        ('one-sided comparison', "worse = (delta > 0) == (candidate['direction'] == 'lower')",
         'worse = True', 'test_bounds_and_direction'),
        ('exclusive inner bound', 'abs(delta) + error <= bound', 'abs(delta) + error < bound',
         'test_bounds_and_direction'),
        ('population deviation', 'statistics.stdev(ref)', 'statistics.pstdev(ref)', 'test_bounds_and_direction'),
        ('coarse observations pass', "verdict = 'indeterminate'", "verdict = 'unchanged'",
         'test_offline_trace_rollup_and_resolution'),
        ('average hides idle activity', 'any(v != 0 for v in run)', 'right > left', 'test_zero_is_absolute_per_round'),
        ('short run accepted', 'len(values) == ROUNDS and all(number(v)', 'all(number(v)',
         'test_reject_invalid_record'),
        ('aborted record admitted', "and record['status'] == 'complete'", '', 'test_reject_invalid_record'),
        ('truncated trace discarded', 'or (not data and self.pending)', '', 'test_truncated_trace_is_not_idle'),
        ('failed flush publishes record', 'os.fsync(stream.fileno())', 'stream.flush()',
         'test_failed_write_never_replaces_record'),
    ):
        file = 'scripts/perf/baseline.py' if test == 'test_truncated_trace_is_not_idle' else RECORD
        probe(name, 'perf-records', file, replace_once(old, new), f'FAIL: {test}')
    for name, old, new in (
        ('mixed startup endpoints', 'endpoint=method if', "endpoint=('presented' if name == 'sumie' else method) if"),
        ('mislabeled memory units', "'pss': ('KiB'", "'pss': ('MiB'"),
        ('missing processor clocks', "cpu_khz=[r['cpu_khz'] for r in rounds]", 'cpu_khz=[]'),
    ):
        probe(name, 'perf-records', 'scripts/perf/baseline.py', replace_once(old, new),
              'FAIL: test_offline_trace_rollup_and_resolution')
    probe('600-line helper', 'perf-records', RECORD,
          lambda text: text + '\n' * (600 - len(text.splitlines())), f'perf file length: {RECORD}')
