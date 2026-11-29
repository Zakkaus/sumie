"""Offline comparison of paired, ten-round Linux baseline records."""
import argparse
import json
import math
import os
from pathlib import Path
import re
import statistics
import sys
import tempfile


ROUNDS = 10
METHOD = ('host', 'os', 'cpu', 'gpu_driver', 'clock', 'endpoint', 'workload', 'font',
          'grid', 'output', 'power', 'capture', 'statistic', 'resolution_source')
LABELS = {'startup': 'Startup to first {} (ms)', 'idle': 'Idle {} / 60 s',
          'pss': 'PSS (KiB)', 'rss': 'RSS (KiB)'}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def number(value):
    return type(value) in (int, float) and math.isfinite(value) and value >= 0


def sample_record(metric: str, unit: str, direction: str, values: list[float],
                  resolution: float, context: dict) -> dict:
    return dict(metric=metric, unit=unit, direction=direction, values=values,
                resolution=resolution, context=context)


def validate(sample):
    ctx = sample['context']
    require(all(isinstance(ctx[k], str) and ctx[k].strip() for k in METHOD), 'missing method')
    require(ctx['statistic'] == 'mean' and ctx['capture'] == 'none' and ctx['capture_hz'] is None,
            'unsupported measurement method')
    require(isinstance(ctx['date'], str) and ctx['date'] and re.fullmatch('[a-f0-9]{64}', ctx['sha256']),
            'missing provenance')
    for key in ('cpu_khz', 'load1'):
        observations = ctx[key]
        require(isinstance(observations, list) and len(observations) == ROUNDS
                and all(number(v) and (key != 'cpu_khz' or v > 0) for v in observations), key)
    require(number(ctx['clock_error']) and number(sample['resolution']), 'invalid resolution')
    require(sample['direction'] in ('lower', 'higher'), 'invalid direction')
    values = sample['values']
    require(isinstance(values, list) and len(values) == ROUNDS and all(number(v) for v in values),
            'expected ten finite samples')
    require(sample['metric'] in LABELS and sample['unit'] == {
        'startup': 'ms', 'idle': 'count', 'pss': 'KiB', 'rss': 'KiB'}[sample['metric']], 'metric/unit')
    if sample['metric'] == 'idle':
        require(all(type(v) is int for v in values) and sample['resolution'] == 0, 'inexact count')
    else:
        require(sample['resolution'] > 0, 'missing resolution')


def check_pair(reference, candidate):
    for sample in (reference, candidate):
        validate(sample)
    require(all(reference[k] == candidate[k] for k in ('metric', 'unit', 'direction')) and
            all(reference['context'][k] == candidate['context'][k] for k in METHOD), 'method mismatch')


def comparison(reference, candidate):
    check_pair(reference, candidate)
    ref, run = reference['values'], candidate['values']
    left, right, sd = statistics.mean(ref), statistics.mean(run), statistics.stdev(ref)
    if reference['metric'] == 'idle':
        verdict = 'above zero' if any(v != 0 for v in run) else 'zero'
        return left, right, sd, '0 (exact)', verdict
    resolution = max(reference['resolution'], candidate['resolution'])
    bound = max(2 * sd, resolution)
    delta = right - left
    # Each rounded mean can be off by half a quantum; clock errors are per endpoint interval.
    error = sum(s['resolution'] / 2 + s['context']['clock_error'] for s in (reference, candidate))
    if abs(delta) + error <= bound and not 0 < abs(delta) <= error:
        verdict = 'unchanged'
    elif abs(delta) - error > bound:
        worse = (delta > 0) == (candidate['direction'] == 'lower')
        verdict = 'regression' if worse else 'improvement'
    else:
        verdict = 'indeterminate'
    return left, right, sd, f'±{bound:.3f}', verdict


def compare(reference: dict, candidate: dict) -> tuple[str, str]:
    *_, band, verdict = comparison(reference, candidate)
    return verdict, band


def write_record(path: Path, record: dict) -> None:
    with tempfile.NamedTemporaryFile('w', dir=path.parent, delete=False) as stream:
        temp = Path(stream.name)
        try:
            json.dump(record, stream, allow_nan=False, separators=(',', ':'))
            stream.write('\n')
            stream.flush()
            os.fsync(stream.fileno())
            stream.close()
            temp.replace(path)
        finally:
            temp.unlink(missing_ok=True)


def rows(record):
    require(type(record['version']) is int and record['version'] == 1 and record['status'] == 'complete',
            'unsupported or aborted record')
    ghostty, sumie = record['Ghostty'], record['sumie']
    require(ghostty.keys() == sumie.keys() and set(ghostty) in ({'startup'}, set(LABELS)),
            'incomplete metric set')
    for metric in ghostty:
        check_pair(ghostty[metric], sumie[metric])
        for sample in (ghostty[metric], sumie[metric]):
            require(sample['metric'] == metric and sample['direction'] == 'lower', 'wrong baseline metric')
            endpoint = sample['context']['endpoint']
            require(endpoint in (('presented', 'buffered commit') if metric in ('startup', 'idle')
                                 else ('smaps_rollup',)), 'invalid endpoint')
    for name in ('Ghostty', 'sumie'):
        side = record[name]
        endpoint = side['startup']['context']['endpoint']
        if 'idle' in side:
            require(side['idle']['context']['endpoint'] == endpoint, 'inconsistent idle endpoint')
        if endpoint == 'buffered commit':
            values = record['first_present_ms'][name]
            require(isinstance(values, list) and len(values) == ROUNDS and
                    all(v is None or number(v) for v in values), 'invalid presentation observations')
    return ghostty, sumie


def table(reference, candidate):
    ghostty, _ = rows(reference)
    _, sumie = rows(candidate)
    require(ghostty.keys() == sumie.keys(), 'different metric sets')
    lines = ['| Metric | Ghostty mean | sumie mean | Ghostty sample SD | Two-sided tolerance | Verdict |',
             '| --- | ---: | ---: | ---: | ---: | --- |']
    status = 0
    for metric, label in LABELS.items():
        if metric not in ghostty:
            continue
        endpoint = ghostty[metric]['context']['endpoint']
        if metric == 'idle':
            endpoint = 'presents' if endpoint == 'presented' else 'commits'
        left, right, sd, band, verdict = comparison(ghostty[metric], sumie[metric])
        lines.append(f'| {label.format(endpoint)} | {left:.3f} | {right:.3f} | {sd:.3f} | {band} | {verdict} |')
        if verdict == 'indeterminate':
            status = 2
    if ghostty['startup']['context']['endpoint'] == 'buffered commit':
        means = []
        for record, name in ((reference, 'Ghostty'), (candidate, 'sumie')):
            values = record['first_present_ms'][name]
            means.append('n/a' if None in values else f'{statistics.mean(values):.3f}')
        lines.append(f'| Startup to first presented (ms; not comparable) | {means[0]} | {means[1]} | n/a | n/a | observation |')
    return '\n'.join(lines), status


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('reference', type=Path)
    parser.add_argument('candidate', type=Path)
    args = parser.parse_args()
    try:
        text, status = table(*(json.loads(p.read_text()) for p in (args.reference, args.candidate)))
    except (OSError, ValueError, KeyError, TypeError, AttributeError, OverflowError) as error:
        print(f'invalid record: {error}', file=sys.stderr)
        return 2
    print(text)
    return status


if __name__ == '__main__':
    sys.exit(main())
