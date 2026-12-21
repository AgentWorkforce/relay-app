#!/usr/bin/env python3
import copy
from datetime import datetime, timezone
import importlib.util
from pathlib import Path
import unittest

spec = importlib.util.spec_from_file_location('evidence', Path(__file__).with_name('release-ci-evidence.py'))
evidence = importlib.util.module_from_spec(spec)
spec.loader.exec_module(evidence)
NOW = datetime(2026, 11, 11, tzinfo=timezone.utc)


class EvidenceTests(unittest.TestCase):
    def setUp(self):
        self.run = dict(id=42, repository={'full_name': evidence.REPOSITORY},
                        head_repository={'full_name': evidence.REPOSITORY}, path=evidence.WORKFLOW,
                        status='completed', conclusion='success', event='workflow_dispatch',
                        head_branch='ci/snapshot', head_sha='b' * 40, created_at='2026-11-10T00:00:00Z')
        self.source = {'sha': 'a' * 40, 'commit': {'tree': {'sha': 'c' * 40}}}
        self.tested = copy.deepcopy(self.source)
        self.tested['sha'] = self.run['head_sha']
        self.jobs = [dict(name=name, conclusion='success', steps=[dict(name=s, conclusion='success') for s in steps])
                     for name, steps in evidence.REQUIRED.items()]
        for job in self.jobs:
            if job['name'].startswith('Windows tests ('):
                job['steps'].append(dict(name='Check the Windows entrypoints', conclusion='success'))

    def check(self):
        return evidence.verify(self.run, self.source, self.tested, self.jobs, NOW)

    def test_snapshot_and_squash_with_identical_trees(self):
        self.assertEqual(self.check()['source_sha'], 'a' * 40)

    def test_refuses_wrong_tree_fork_workflow_and_old_run(self):
        for field, value in [('head_repository', {'full_name': 'attacker/fork'}),
                             ('path', '.github/workflows/other.yml'), ('conclusion', 'failure'),
                             ('status', 'in_progress'), ('event', 'pull_request'),
                             ('created_at', '2026-10-01T00:00:00Z')]:
            with self.subTest(field=field):
                before = self.run[field]
                self.run[field] = value
                with self.assertRaises(ValueError): self.check()
                self.run[field] = before
        self.tested['commit']['tree']['sha'] = 'd' * 40
        with self.assertRaises(ValueError): self.check()

    def test_skipped_architecture_or_step_never_counts_as_green(self):
        self.jobs[-1]['conclusion'] = 'skipped'
        with self.assertRaises(ValueError): self.check()
        self.jobs[-1]['conclusion'] = 'success'
        self.jobs[-1]['steps'][-1]['conclusion'] = 'skipped'
        with self.assertRaises(ValueError): self.check()

    def test_duplicate_or_missing_jobs_are_refused(self):
        self.jobs.append(copy.deepcopy(self.jobs[0]))
        with self.assertRaises(ValueError): self.check()
        self.jobs = self.jobs[2:]
        with self.assertRaises(ValueError): self.check()

    def package(self, arch):
        test_job = next(job for job in self.jobs if job['name'] == f'Windows tests ({arch})')
        test_job['steps'][-1]['conclusion'] = 'skipped'
        package = dict(name=f'Windows package ({arch})', conclusion='success',
                       steps=[dict(name='Build the Windows package', conclusion='success')])
        self.jobs.append(package)
        return package, test_job

    def test_packaging_can_supply_both_windows_entrypoint_builds(self):
        for arch in ('x64', 'arm64'):
            self.package(arch)
        self.assertEqual(self.check()['kind'], 'native-gate')

    def test_packaging_never_substitutes_for_windows_runtime_tests(self):
        _, test_job = self.package('x64')
        test_job['steps'][1]['conclusion'] = 'skipped'
        with self.assertRaises(ValueError): self.check()

    def test_missing_failed_or_other_arch_packages_do_not_supply_entrypoints(self):
        for arch in ('x64', 'arm64'):
            for change in ('missing', 'wrong-arch', 'failed-job', 'skipped-build', 'missing-build', 'duplicate'):
                with self.subTest(arch=arch, change=change):
                    self.setUp()
                    package, _ = self.package(arch)
                    if change == 'missing': self.jobs.remove(package)
                    elif change == 'wrong-arch': package['name'] = f'Windows package ({"arm64" if arch == "x64" else "x64"})'
                    elif change == 'failed-job': package['conclusion'] = 'failure'
                    elif change == 'skipped-build': package['steps'][0]['conclusion'] = 'skipped'
                    elif change == 'missing-build': package['steps'] = []
                    elif change == 'duplicate': self.jobs.append(copy.deepcopy(package))
                    with self.assertRaises(ValueError): self.check()

    def test_main_push_keeps_the_existing_conservative_baseline_contract(self):
        self.run.update(event='push', head_branch='main')
        self.jobs = []
        self.assertEqual(self.check()['kind'], 'main')



class DiscoveryTests(unittest.TestCase):
    """A release nobody gave a ci-run-id finds its gate itself, never trusting the listing."""
    SOURCE = 'a' * 40

    def setUp(self):
        self.trees = {self.SOURCE: 't' * 40, 'b' * 40: 't' * 40, 'd' * 40: 'x' * 40}
        self.exact, self.recent, self.verified, self.fetched = [], [], {}, []

    def run_(self, id, sha, **fields):
        return dict(dict(id=id, head_sha=sha, event='workflow_dispatch', path=evidence.WORKFLOW,
                         head_repository={'full_name': evidence.REPOSITORY}, status='completed',
                         conclusion='success', created_at='2026-11-10T00:00:00Z'), **fields)

    def get(self, path):
        if path.startswith('commits/'):
            self.fetched.append(path)
            return {'commit': {'tree': {'sha': self.trees[path.removeprefix('commits/')]}}}
        if 'head_sha=' in path:
            return {'workflow_runs': self.exact}
        return {'workflow_runs': self.recent}

    def verify(self, run_id, sha):
        self.assertEqual(sha, self.SOURCE)
        outcome = self.verified.get(run_id, ValueError('CI did not pass the required suite'))
        if isinstance(outcome, Exception): raise outcome
        return outcome

    def discover(self):
        return evidence.discover(self.SOURCE, self.get, self.verify, now=NOW)

    def test_exact_commit_gate_is_reused_only_after_full_verification(self):
        self.exact = [self.run_(1, self.SOURCE)]
        self.verified[1] = {'run_id': 1, 'kind': 'native-gate'}
        self.assertEqual(self.discover(), {'state': 'verified', 'run_id': 1, 'kind': 'native-gate'})

    def test_snapshot_of_the_same_tree_counts_and_other_trees_never_do(self):
        self.recent = [self.run_(2, 'd' * 40, created_at='2026-11-10T02:00:00Z'), self.run_(3, 'b' * 40)]
        self.verified.update({2: {'run_id': 2}, 3: {'run_id': 3}})
        self.assertEqual(self.discover()['run_id'], 3)

    def test_green_listing_that_fails_verification_is_refused(self):
        # A partial run (skipped lanes or architecture) is green in the listing.
        self.exact = [self.run_(4, self.SOURCE)]
        found = self.discover()
        self.assertEqual(found['state'], 'none')
        self.assertEqual(found['refused'][0]['run_id'], 4)

    def test_running_gate_of_the_tree_is_waited_for(self):
        self.exact = [self.run_(5, self.SOURCE, status='queued', conclusion=None),
                      self.run_(6, self.SOURCE, conclusion='cancelled')]
        self.assertEqual(self.discover()['state'], 'pending')
        self.recent = [self.run_(7, 'd' * 40, status='in_progress', conclusion=None)]
        self.exact = []
        self.assertEqual(self.discover()['state'], 'none')

    def test_forks_other_workflows_events_and_stale_runs_are_not_candidates(self):
        self.exact = [self.run_(8, self.SOURCE, head_repository={'full_name': 'attacker/fork'}),
                      self.run_(9, self.SOURCE, path='.github/workflows/desktop-release.yml'),
                      self.run_(10, self.SOURCE, event='pull_request'),
                      self.run_(11, self.SOURCE, created_at='2026-10-01T00:00:00Z')]
        self.verified.update({i: {'run_id': i} for i in (8, 9, 10, 11)})
        self.assertEqual(self.discover()['state'], 'none')

    def test_trees_are_cached_between_polls_and_duplicates_listed_once(self):
        self.exact = [self.run_(12, self.SOURCE)]
        self.recent = [self.run_(12, self.SOURCE), self.run_(13, 'b' * 40)]
        cache = {}
        for _ in range(2):
            evidence.discover(self.SOURCE, self.get, self.verify, trees=cache, now=NOW)
        self.assertEqual(sorted(self.fetched), ['commits/' + 'a' * 40, 'commits/' + 'b' * 40])

    def test_requires_a_full_source_sha(self):
        with self.assertRaises(ValueError): evidence.discover('a' * 12, self.get, self.verify, now=NOW)


if __name__ == '__main__': unittest.main()
