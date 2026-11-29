"""Compare ten-round baseline records offline: Ghostty from REF, sumie from RUN."""
import argparse
import json
import math
import os
from pathlib import Path
import statistics
import sys


ROUNDS = 10
# Context that must match for two samples to be comparable.
METHOD = ('host', 'os', 'cpu', 'gpu_driver', 'clock', 'endpoint', 'workload', 'font',
          'grid', 'output', 'power', 'capture', 'statistic', 'resolution_source')
UNITS = {'startup': 'ms', 'idle': 'count', 'pss': 'KiB', 'rss': 'KiB'}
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
    require(all(isinstance(ctx[k], str) and ctx[k] for k in (*METHOD, 'date', 'sha256')), 'missing context')
    require((ctx['statistic'], ctx['capture'], ctx['capture_hz']) == ('mean', 'none', None),
            'unsupported measurement method')
    for series in (sample['values'], ctx['cpu_khz'], ctx['load1']):
        require(isinstance(series, list) and len(series) == ROUNDS and all(number(v) for v in series),
                f'expected {ROUNDS} finite observations')
    require(sample['direction'] in ('lower', 'higher') and sample['unit'] == UNITS[sample['metric']],
            'invalid metric, unit or direction')
    require(number(sample['resolution']) and (sample['resolution'] > 0) == (sample['metric'] != 'idle'),
            'invalid resolution')


def comparison(reference, candidate):
    for sample in (reference, candidate):
        validate(sample)
    require(all(reference[k] == candidate[k] for k in ('metric', 'unit', 'direction')) and
            all(reference['context'][k] == candidate['context'][k] for k in METHOD), 'method mismatch')
    ref, run = reference['values'], candidate['values']
    left, right, sd = statistics.mean(ref), statistics.mean(run), statistics.stdev(ref)
    if reference['metric'] == 'idle':
        # Zero is absolute per round; a mean could hide one busy round.
        return left, right, sd, '0 (exact)', 'above zero' if any(v != 0 for v in run) else 'zero'
    bound = max(2 * sd, reference['resolution'], candidate['resolution'])
    delta = right - left
    # Each mean can be off by half its resolution.
    error = (reference['resolution'] + candidate['resolution']) / 2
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
    temp = path.with_name(f'.{path.name}.tmp')
    try:
        with temp.open('w') as stream:
            json.dump(record, stream, allow_nan=False)
            stream.flush()
            os.fsync(stream.fileno())
        temp.replace(path)
    finally:
        temp.unlink(missing_ok=True)


def side(record, name):
    require(record['version'] == 1 and record['status'] == 'complete', 'unsupported or aborted record')
    return record[name]


def table(reference, candidate):
    ghostty, sumie = side(reference, 'Ghostty'), side(candidate, 'sumie')
    require(ghostty.keys() == sumie.keys() and set(ghostty) in ({'startup'}, set(UNITS)), 'incomplete metric set')
    lines = ['| Metric | Ghostty mean | sumie mean | Ghostty sample SD | Two-sided tolerance | Verdict |',
             '| --- | ---: | ---: | ---: | ---: | --- |']
    status = 0
    endpoint = ghostty['startup']['context']['endpoint']
    for metric in ghostty:
        left, right, sd, band, verdict = comparison(ghostty[metric], sumie[metric])
        event = endpoint if metric == 'startup' else 'presents' if endpoint == 'presented' else 'commits'
        lines.append(f'| {LABELS[metric].format(event)} | {left:.3f} | {right:.3f} | {sd:.3f} | {band} | {verdict} |')
        if verdict == 'indeterminate':
            status = 2
    if endpoint == 'buffered commit':
        means = [record['first_present_ms'][name] for record, name in ((reference, 'Ghostty'), (candidate, 'sumie'))]
        means = ['n/a' if None in values else f'{statistics.mean(values):.3f}' for values in means]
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
