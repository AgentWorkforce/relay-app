#!/usr/bin/env python3
"""Find native Intel test evidence a release may reuse instead of running the suites again.

The macOS Swift and core suites take most of an hour on Intel hardware. The
Native Intel compatibility workflow (desktop-intel.yml) runs them on main, on
every push and nightly, so a release looks for one of its passing runs here
and runs the suites itself only when there is none.

A stable release accepts a run of its exact source commit only. A beta may
also accept a run of a recent ancestor of its source (--allow-ancestor,
within --max-age-hours): every commit's x64 tests still pass in Desktop CI,
translated or native, and the release smoke-tests the x64 image it ships on
Intel hardware. Evidence is never taken from a caller: the run, its commit
and its jobs are fetched here.

Prints the accepted evidence as JSON and exits 0, or exits 3 when there is
none (the caller then runs the native suites itself). With --wait-minutes it
first waits for a run of the exact source that is still going.
"""
import argparse
from datetime import datetime, timedelta, timezone
import json
import re
import subprocess
import sys
import time

REPOSITORY = 'AgentWorkforce/relay-app'
WORKFLOW = '.github/workflows/desktop-intel.yml'
WORKFLOW_FILE = 'desktop-intel.yml'
# The reusable Desktop CI call in desktop-intel.yml is the job `intel`.
PREFIX = 'intel / '
# Each suite proves it ran on Intel hardware: with Rosetta not allowed,
# ensure-macos-runtime.sh fails this step anywhere else.
NATIVE = 'Check this Mac runs x64 binaries'
REQUIRED = {
    'macOS core tests (x64)': (NATIVE, 'Test the desktop core'),
    'macOS Swift tests (x64)': (NATIVE, 'Test the Swift package', 'Test the shared session overview package',
                                'Test newly started threads in the native app'),
}
EVENTS = ('push', 'schedule', 'workflow_dispatch')
NONE = 3


def verify(run, jobs, source_sha, relation, allow_ancestor, max_age_hours, now=None):
    """Accept one run as evidence for source_sha, or raise ValueError saying why not.

    relation is how the run's commit relates to the source: 'identical', or
    'ancestor' when the source is ahead of it with nothing behind.
    """
    now = now or datetime.now(timezone.utc)
    if (run.get('repository', {}).get('full_name') != REPOSITORY
            or run.get('head_repository', {}).get('full_name') != REPOSITORY
            or run.get('path') != WORKFLOW or run.get('status') != 'completed'
            or run.get('conclusion') != 'success'):
        raise ValueError('evidence must be a successful Native Intel compatibility run in the source repository')
    if run.get('event') not in EVENTS:
        raise ValueError('pull request and reusable workflow runs are not release evidence')
    if relation == 'identical':
        if run.get('head_sha') != source_sha:
            raise ValueError('the run tested another commit')
    elif relation == 'ancestor':
        if not allow_ancestor:
            raise ValueError('this release needs evidence of its exact source')
        if run.get('head_branch') != 'main':
            raise ValueError('an ancestor is only evidence when it was tested on main')
    else:
        raise ValueError('the run tested a commit the source does not contain')
    created = datetime.fromisoformat(run['created_at'].replace('Z', '+00:00'))
    limit = timedelta(days=7) if relation == 'identical' else timedelta(hours=max_age_hours)
    if created > now + timedelta(minutes=5) or now - created > limit:
        raise ValueError('the evidence is too old')
    # The jobs endpoint defaults to the latest attempt. Never accept old green
    # jobs left over from a prior attempt, or one green duplicate beside a red.
    for name, steps in REQUIRED.items():
        matches = [job for job in jobs if job.get('name') == PREFIX + name]
        if len(matches) != 1 or matches[0].get('conclusion') != 'success':
            raise ValueError(f'the run did not pass the required suite: {name}')
        actual = {step['name']: step.get('conclusion') for step in matches[0].get('steps', [])}
        if any(actual.get(step) != 'success' for step in steps):
            raise ValueError(f'the run skipped a required step in {name}')
    return {'run_id': run['id'], 'tested_sha': run['head_sha'], 'source_sha': source_sha, 'relation': relation}


def api(path):
    return json.loads(subprocess.check_output(['gh', 'api', f'repos/{REPOSITORY}/{path}'], text=True))


def run_jobs(run_id):
    jobs = []
    page = 1
    while True:
        batch = api(f'actions/runs/{run_id}/jobs?filter=latest&per_page=100&page={page}')['jobs']
        jobs.extend(batch)
        if len(batch) < 100:
            return jobs
        page += 1


def relation_of(tested_sha, source_sha):
    if tested_sha == source_sha:
        return 'identical'
    compared = api(f'compare/{tested_sha}...{source_sha}')
    if compared.get('status') == 'ahead' and compared.get('behind_by') == 0:
        return 'ancestor'
    return 'unrelated'


def red(run):
    """Whether a run shows, or may be hiding, failed suites.

    A run cancelled after a job failed concludes cancelled, so its jobs
    decide; one replaced while it waited ran none. A re-run hides what its
    earlier attempt did, whether it is still going or was cancelled.
    """
    again = (run.get('run_attempt') or 1) > 1
    if run.get('status') != 'completed':
        return again
    if run.get('conclusion') == 'cancelled':
        return again or any(job.get('conclusion') in ('failure', 'timed_out') for job in run_jobs(run['id']))
    return run.get('conclusion') in ('failure', 'timed_out')


def find(source_sha, allow_ancestor, max_age_hours, wait_minutes=0, sleep=time.sleep, clock=time.monotonic):
    if not re.fullmatch(r'[0-9a-f]{40}', source_sha):
        raise ValueError('a full source SHA is required')
    deadline = clock() + wait_minutes * 60
    while True:
        exact = api(f'actions/workflows/{WORKFLOW_FILE}/runs?head_sha={source_sha}&per_page=20')['workflow_runs']
        candidates = [run for run in exact if run.get('conclusion') == 'success']
        # A run held behind another by the workflow's concurrency group
        # (pending) has an hour or more to go: not worth the wait.
        pending = [run for run in exact if run.get('status') not in ('completed', 'pending')]
        if candidates or not pending or clock() >= deadline:
            break
        print(f'Native Intel compatibility is still running for {source_sha}; checking again in a minute.',
              file=sys.stderr)
        sleep(60)
    refusals = []

    def first_accepted(runs):
        for run in runs:
            try:
                relation = relation_of(run['head_sha'], source_sha)
                return verify(run, run_jobs(run['id']), source_sha, relation, allow_ancestor, max_age_hours)
            except ValueError as error:
                refusals.append(f"run {run.get('id')}: {error}")
        return None

    def ancestor_evidence():
        # An ancestor never stands in for a source whose own suites failed.
        if any(red(run) for run in exact):
            refusals.append(f'native Intel compatibility failed, was cancelled or is being re-run on {source_sha} itself')
            return None
        seen = {run['id'] for run in candidates}
        recent = api(f'actions/workflows/{WORKFLOW_FILE}/runs?branch=main&per_page=30')['workflow_runs']
        accepted = first_accepted([run for run in recent
                                   if run.get('conclusion') == 'success' and run['id'] not in seen])
        if accepted is None:
            return None
        # Nor for a source that contains a commit, newer than the accepted
        # one, whose suites failed: the source carries whatever broke them.
        tested = accepted['tested_sha']
        checked = set()
        for run in recent:
            head = run.get('head_sha')
            if not red(run) or head == tested or head in checked:
                continue
            checked.add(head)
            if relation_of(head, source_sha) != 'unrelated' and relation_of(tested, head) == 'ancestor':
                refusals.append(f"run {run.get('id')}: native Intel compatibility failed, was cancelled or is being re-run on {head}, "
                                f'which the source contains and is newer than {tested}')
                return None
        return accepted

    # The exact source first; main's recent runs only when it has none.
    evidence = first_accepted(candidates)
    if evidence is None and allow_ancestor:
        evidence = ancestor_evidence()
    if evidence is None:
        for refusal in refusals:
            print(refusal, file=sys.stderr)
    return evidence


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--source-sha', required=True)
    parser.add_argument('--allow-ancestor', action='store_true')
    parser.add_argument('--max-age-hours', type=int, default=48)
    parser.add_argument('--wait-minutes', type=int, default=0)
    args = parser.parse_args()
    try:
        evidence = find(args.source_sha, args.allow_ancestor, args.max_age_hours, args.wait_minutes)
    except (ValueError, KeyError, subprocess.CalledProcessError) as error:
        raise SystemExit(f'native Intel evidence lookup failed: {error}') from error
    if evidence is None:
        print('No reusable native Intel evidence.', file=sys.stderr)
        raise SystemExit(NONE)
    print(json.dumps(evidence))
