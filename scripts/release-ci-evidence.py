#!/usr/bin/env python3
"""Verify independently fetched CI evidence before a native release worker reuses it.

Main push runs retain the existing release contract. A review snapshot must
have the identical Git tree and positive evidence for every native test suite;
a green workflow with skipped lanes is not a substitute for release checks.

With --discover, nobody selected the run: the release looks for one itself
among Desktop CI runs of the exact source commit and recent dispatched gates
(`ci/<sha12>`, review snapshots) whose commit has the identical tree, and
accepts only a run that passes the same verification as --run-id.
"""
import argparse
from datetime import datetime, timedelta, timezone
import json
import os
import re
import subprocess

REPOSITORY = 'AgentWorkforce/relay-app'
WORKFLOW = '.github/workflows/desktop-ci.yml'
REQUIRED = {
    'Probe': ('Test the desktop core',),
    **{f'macOS core tests ({arch})': ('Test the desktop core',) for arch in ('x64', 'arm64')},
    **{f'macOS Swift tests ({arch})': ('Test the Swift package', 'Test the shared session overview package',
                                      'Test newly started threads in the native app') for arch in ('x64', 'arm64')},
    **{f'Windows tests ({arch})': ("Test the desktop core's platform paths and session discovery",
                                  "Test the app's wording and state", "Test the app's window",
                                  "Test the app's hosting of the core")
       for arch in ('x64', 'arm64')},
    **{f'Linux tests ({arch})': ('Build and test the native visibility host', "Test the app's wording and state",
                                "Test the app's window", 'Test the app against the real core',
                                "Smoke test the app's startup") for arch in ('x64', 'arm64')},
}


def verify(run, source, tested, jobs, now=None):
    now = now or datetime.now(timezone.utc)
    repo = {'full_name': REPOSITORY}
    if (run.get('repository', {}).get('full_name') != repo['full_name']
            or run.get('head_repository', {}).get('full_name') != repo['full_name']
            or run.get('path') != WORKFLOW or run.get('status') != 'completed'
            or run.get('conclusion') != 'success'):
        raise ValueError('CI must be a successful Desktop CI run in the source repository')
    if run.get('event') not in ('push', 'workflow_dispatch'):
        raise ValueError('pull request and reusable workflow runs are not release evidence')
    if run.get('head_sha') != tested.get('sha'):
        raise ValueError('tested commit does not match the CI run')
    tree = source.get('commit', {}).get('tree', {}).get('sha')
    if not tree or tree != tested.get('commit', {}).get('tree', {}).get('sha'):
        raise ValueError('CI tested a different source tree')
    created = datetime.fromisoformat(run['created_at'].replace('Z', '+00:00'))
    if created > now + timedelta(minutes=5) or now - created > timedelta(days=7):
        raise ValueError('CI evidence must be no more than seven days old')
    # Main already has a conservative last-green baseline selector and always
    # tests both architectures. Keep that existing contract unchanged.
    if run.get('event') == 'push' and run.get('head_branch') == 'main':
        return {'run_id': run['id'], 'source_sha': source['sha'], 'source_tree': tree, 'kind': 'main'}
    if run.get('event') != 'workflow_dispatch':
        raise ValueError('only main push or dispatched native gates may be reused')
    # The jobs endpoint defaults to the latest attempt. Never accept old green
    # jobs left over from a prior attempt, or one green duplicate beside a red.
    for name, steps in REQUIRED.items():
        matches = [job for job in jobs if job.get('name') == name]
        if len(matches) != 1 or matches[0].get('conclusion') != 'success':
            raise ValueError(f'CI did not pass the required suite: {name}')
        actual = {step['name']: step.get('conclusion') for step in matches[0].get('steps', [])}
        if any(actual.get(step) != 'success' for step in steps):
            raise ValueError(f'CI skipped a required test step in {name}')
        if name.startswith('Windows tests ('):
            entrypoints = actual.get('Check the Windows entrypoints')
            if entrypoints == 'success':
                continue
            # When packaging is selected, the workflow compiles/links these
            # entrypoints there instead. All runtime test steps above remain
            # mandatory, and only the same architecture's successful build
            # can replace the deliberately skipped standalone check.
            arch = name.removeprefix('Windows tests (').removesuffix(')')
            packages = [job for job in jobs if job.get('name') == f'Windows package ({arch})']
            if (entrypoints not in (None, 'skipped') or len(packages) != 1
                    or packages[0].get('conclusion') != 'success'
                    or not any(step.get('name') == 'Build the Windows package'
                               and step.get('conclusion') == 'success'
                               for step in packages[0].get('steps', []))):
                raise ValueError(f'CI did not compile the Windows entrypoints for {arch}')
    return {'run_id': run['id'], 'source_sha': source['sha'], 'source_tree': tree, 'kind': 'native-gate'}


def api(path):
    return json.loads(subprocess.check_output(['gh', 'api', f'repos/{REPOSITORY}/{path}'], text=True))


# How many recent dispatched gates discovery compares by tree. The exact
# commit's own runs are always listed in full.
RECENT_GATES = 50


def created_at(run):
    return datetime.fromisoformat(run['created_at'].replace('Z', '+00:00'))


def discover(sha, get=None, verify_run=None, trees=None, now=None):
    """Find a verified Desktop CI run of this exact source tree, or say one is still running.

    Every candidate goes through check(), which fetches the run, both commits
    and the latest attempt's jobs again: listing fields only narrow the search.
    """
    if not re.fullmatch(r'[0-9a-f]{40}', sha):
        raise ValueError('a full source SHA is required')
    get = get or api
    verify_run = verify_run or check
    trees = {} if trees is None else trees
    now = now or datetime.now(timezone.utc)

    def tree_of(commit):
        if commit not in trees:
            trees[commit] = get(f'commits/{commit}').get('commit', {}).get('tree', {}).get('sha')
        return trees[commit]

    tree = tree_of(sha)
    if not tree:
        raise ValueError('the source commit has no tree')
    runs = get(f'actions/workflows/desktop-ci.yml/runs?head_sha={sha}&per_page=100')['workflow_runs']
    runs += get(f'actions/workflows/desktop-ci.yml/runs?event=workflow_dispatch&per_page={RECENT_GATES}')['workflow_runs']
    seen, pending, refused = set(), [], []
    for run in sorted(runs, key=created_at, reverse=True):
        if run['id'] in seen:
            continue
        seen.add(run['id'])
        if (run.get('event') not in ('push', 'workflow_dispatch')
                or run.get('path') != WORKFLOW
                or run.get('head_repository', {}).get('full_name') != REPOSITORY
                or now - created_at(run) > timedelta(days=7)
                or not re.fullmatch(r'[0-9a-f]{40}', run.get('head_sha', ''))
                or tree_of(run['head_sha']) != tree):
            continue
        if run.get('status') != 'completed':
            pending.append(run['id'])
            continue
        if run.get('conclusion') != 'success':
            continue
        try:
            return {'state': 'verified', **verify_run(run['id'], sha)}
        except (ValueError, KeyError, subprocess.CalledProcessError) as error:
            refused.append({'run_id': run['id'], 'reason': str(error)})
    return {'state': 'pending' if pending else 'none', 'pending': pending, 'refused': refused}


def check(run_id, sha):
    if not re.fullmatch(r'[1-9][0-9]*', str(run_id)) or not re.fullmatch(r'[0-9a-f]{40}', sha):
        raise ValueError('a numeric run ID and full source SHA are required')
    run = api(f'actions/runs/{run_id}')
    source = api(f'commits/{sha}')
    tested = api(f'commits/{run["head_sha"]}')
    jobs = []
    page = 1
    while True:
        batch = api(f'actions/runs/{run_id}/jobs?filter=latest&per_page=100&page={page}')['jobs']
        jobs.extend(batch)
        if len(batch) < 100:
            break
        page += 1
    return verify(run, source, tested, jobs)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    choice = parser.add_mutually_exclusive_group(required=True)
    choice.add_argument('--run-id')
    choice.add_argument('--discover', action='store_true',
                        help='find and verify a run of this source tree instead of being given one')
    parser.add_argument('--source-sha', required=True)
    parser.add_argument('--tree-cache', help='JSON file remembering commit trees between discovery polls')
    args = parser.parse_args()
    try:
        if not args.discover:
            print(json.dumps(check(args.run_id, args.source_sha)))
            raise SystemExit(0)
        trees = {}
        if args.tree_cache and os.path.exists(args.tree_cache):
            with open(args.tree_cache) as cache:
                trees = json.load(cache)
        try:
            print(json.dumps(discover(args.source_sha, trees=trees)))
        finally:
            if args.tree_cache:
                with open(args.tree_cache, 'w') as cache:
                    json.dump(trees, cache)
    except (ValueError, KeyError, subprocess.CalledProcessError) as error:
        raise SystemExit(f'release CI evidence refused: {error}') from error
