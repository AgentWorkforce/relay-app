#!/usr/bin/env python3
import copy
from datetime import datetime, timezone
import importlib.util
from pathlib import Path
import unittest

spec = importlib.util.spec_from_file_location('intel', Path(__file__).with_name('release-intel-evidence.py'))
intel = importlib.util.module_from_spec(spec)
spec.loader.exec_module(intel)
NOW = datetime(2026, 11, 11, tzinfo=timezone.utc)
SOURCE = 'a' * 40
ANCESTOR = 'b' * 40


def passing_jobs():
    return [dict(name=intel.PREFIX + name, conclusion='success',
                 steps=[dict(name=step, conclusion='success') for step in steps])
            for name, steps in intel.REQUIRED.items()]


def passing_run(run_id=42, sha=SOURCE, **changes):
    run = dict(id=run_id, repository={'full_name': intel.REPOSITORY},
               head_repository={'full_name': intel.REPOSITORY}, path=intel.WORKFLOW,
               status='completed', conclusion='success', event='push',
               head_branch='main', head_sha=sha, created_at='2026-11-10T12:00:00Z')
    run.update(changes)
    return run


class VerifyTests(unittest.TestCase):
    def setUp(self):
        self.run = passing_run()
        self.jobs = passing_jobs()

    def check(self, relation='identical', allow_ancestor=False, max_age_hours=48):
        return intel.verify(self.run, self.jobs, SOURCE, relation, allow_ancestor, max_age_hours, NOW)

    def test_accepts_a_passing_run_of_the_exact_source(self):
        self.assertEqual(self.check(), {'run_id': 42, 'tested_sha': SOURCE, 'source_sha': SOURCE,
                                        'relation': 'identical'})
        for event in ('schedule', 'workflow_dispatch'):
            self.run['event'] = event
            self.assertEqual(self.check()['run_id'], 42)

    def test_refuses_fork_other_workflow_unfinished_failed_and_pull_request_runs(self):
        for field, value in [('repository', {'full_name': 'attacker/fork'}),
                             ('head_repository', {'full_name': 'attacker/fork'}),
                             ('path', '.github/workflows/desktop-ci.yml'), ('conclusion', 'failure'),
                             ('status', 'in_progress'), ('event', 'pull_request'), ('event', 'workflow_call')]:
            with self.subTest(field=field, value=value):
                self.run = passing_run(**{field: value})
                with self.assertRaises(ValueError):
                    self.check()

    def test_exact_relation_must_match_the_run_commit(self):
        self.run['head_sha'] = ANCESTOR
        with self.assertRaisesRegex(ValueError, 'another commit'):
            self.check('identical')

    def test_an_ancestor_is_refused_unless_allowed_recent_and_tested_on_main(self):
        self.run = passing_run(sha=ANCESTOR)
        with self.assertRaisesRegex(ValueError, 'exact source'):
            self.check('ancestor')
        self.assertEqual(self.check('ancestor', allow_ancestor=True)['relation'], 'ancestor')
        self.run['head_branch'] = 'review/someone'
        with self.assertRaisesRegex(ValueError, 'tested on main'):
            self.check('ancestor', allow_ancestor=True)
        self.run = passing_run(sha=ANCESTOR, created_at='2026-11-08T23:00:00Z')
        with self.assertRaisesRegex(ValueError, 'too old'):
            self.check('ancestor', allow_ancestor=True)
        # A longer window is the caller's decision.
        self.assertEqual(self.check('ancestor', allow_ancestor=True, max_age_hours=72)['run_id'], 42)

    def test_an_unrelated_commit_is_never_evidence(self):
        self.run = passing_run(sha=ANCESTOR)
        for relation in ('unrelated', 'behind', 'diverged', ''):
            with self.subTest(relation=relation), self.assertRaisesRegex(ValueError, 'does not contain'):
                self.check(relation, allow_ancestor=True)

    def test_exact_evidence_expires_after_seven_days_and_is_never_from_the_future(self):
        self.run['created_at'] = '2026-11-05T00:00:00Z'
        self.assertEqual(self.check()['run_id'], 42)
        for created in ('2026-11-03T23:00:00Z', '2026-11-11T00:06:00Z'):
            self.run['created_at'] = created
            with self.subTest(created=created), self.assertRaisesRegex(ValueError, 'too old'):
                self.check()

    def test_every_suite_and_step_must_have_passed_once_on_intel_hardware(self):
        for name, steps in intel.REQUIRED.items():
            self.assertIn(intel.NATIVE, steps)
            for step in steps:
                for conclusion in ('skipped', 'failure', None):
                    with self.subTest(name=name, step=step, conclusion=conclusion):
                        self.jobs = passing_jobs()
                        job = next(job for job in self.jobs if job['name'] == intel.PREFIX + name)
                        if conclusion is None:
                            job['steps'] = [s for s in job['steps'] if s['name'] != step]
                        else:
                            next(s for s in job['steps'] if s['name'] == step)['conclusion'] = conclusion
                        with self.assertRaisesRegex(ValueError, 'skipped a required step'):
                            self.check()
            with self.subTest(name=name, case='missing'):
                self.jobs = [job for job in passing_jobs() if job['name'] != intel.PREFIX + name]
                with self.assertRaisesRegex(ValueError, 'did not pass the required suite'):
                    self.check()
            with self.subTest(name=name, case='failed'):
                self.jobs = passing_jobs()
                next(job for job in self.jobs if job['name'] == intel.PREFIX + name)['conclusion'] = 'failure'
                with self.assertRaisesRegex(ValueError, 'did not pass the required suite'):
                    self.check()
            with self.subTest(name=name, case='duplicate'):
                self.jobs = passing_jobs()
                duplicate = copy.deepcopy(next(job for job in self.jobs if job['name'] == intel.PREFIX + name))
                duplicate['conclusion'] = 'failure'
                self.jobs.append(duplicate)
                with self.assertRaisesRegex(ValueError, 'did not pass the required suite'):
                    self.check()
            with self.subTest(name=name, case='not the reusable call'):
                self.jobs = passing_jobs()
                next(job for job in self.jobs if job['name'] == intel.PREFIX + name)['name'] = name
                with self.assertRaisesRegex(ValueError, 'did not pass the required suite'):
                    self.check()


class FindTests(unittest.TestCase):
    """find() against a fake API: which runs it lists, waits for and accepts."""

    def setUp(self):
        self.exact = []
        self.recent = []
        self.relations = {}
        self.jobs = {}
        self.calls = []
        self.slept = 0
        self.now = 0.0
        self.original_api = intel.api
        self.original_now = intel.datetime
        intel.api = self.api
        self.addCleanup(setattr, intel, 'api', self.original_api)

        class Fixed(datetime):
            @classmethod
            def now(cls, tz=None):
                return NOW
        intel.datetime = Fixed
        self.addCleanup(setattr, intel, 'datetime', self.original_now)

    def api(self, path):
        self.calls.append(path)
        if path.startswith(f'actions/workflows/{intel.WORKFLOW_FILE}/runs?head_sha='):
            runs = self.exact.pop(0) if self.exact and isinstance(self.exact[0], list) else self.exact
            return {'workflow_runs': runs}
        if path.startswith(f'actions/workflows/{intel.WORKFLOW_FILE}/runs?branch=main&per_page='):
            return {'workflow_runs': self.recent}
        if path.startswith('compare/'):
            return self.relations[path.removeprefix('compare/')]
        if path.startswith('actions/runs/'):
            return {'jobs': self.jobs.get(int(path.split('/')[2]), passing_jobs())}
        raise AssertionError(path)

    def find(self, allow_ancestor=False, wait_minutes=0):
        def sleep(seconds):
            self.slept += seconds
            self.now += seconds
        return intel.find(SOURCE, allow_ancestor, 48, wait_minutes, sleep=sleep, clock=lambda: self.now)

    def test_exact_evidence_is_found_without_looking_at_ancestors(self):
        self.exact = [passing_run()]
        self.assertEqual(self.find(allow_ancestor=True)['relation'], 'identical')
        self.assertFalse(any('compare/' in call or 'branch=main' in call for call in self.calls))

    def test_none_without_evidence_and_a_stable_never_lists_ancestors(self):
        self.recent = [passing_run(7, ANCESTOR)]
        self.assertIsNone(self.find())
        self.assertFalse(any('branch=main' in call for call in self.calls))

    def test_a_beta_accepts_the_newest_recent_ancestor_and_skips_unrelated_or_failed_evidence(self):
        other = 'c' * 40
        self.recent = [passing_run(9, other), passing_run(8, ANCESTOR), passing_run(7, ANCESTOR)]
        self.relations = {f'{other}...{SOURCE}': {'status': 'diverged', 'behind_by': 1},
                          f'{ANCESTOR}...{SOURCE}': {'status': 'ahead', 'behind_by': 0}}
        failed = passing_jobs()
        failed[0]['conclusion'] = 'failure'
        self.jobs = {8: failed}
        self.assertEqual(self.find(allow_ancestor=True),
                         {'run_id': 7, 'tested_sha': ANCESTOR, 'source_sha': SOURCE, 'relation': 'ancestor'})

    def test_an_ancestor_never_stands_in_for_a_source_whose_own_suites_failed(self):
        self.exact = [passing_run(5, conclusion='failure')]
        self.recent = [passing_run(7, ANCESTOR)]
        self.relations = {f'{ANCESTOR}...{SOURCE}': {'status': 'ahead', 'behind_by': 0}}
        self.assertIsNone(self.find(allow_ancestor=True))
        self.assertFalse(any('branch=main' in call for call in self.calls))
        # A run cancelled after a suite failed concludes cancelled, and a
        # failed run being re-run has no conclusion: neither is clean.
        failed = passing_jobs()
        failed[0]['conclusion'] = 'failure'
        self.jobs = {5: failed}
        for hidden in (dict(conclusion='cancelled'), dict(status='in_progress', conclusion=None, run_attempt=2)):
            self.exact = [passing_run(5, **hidden)]
            self.assertIsNone(self.find(allow_ancestor=True), hidden)
        # A run replaced while it waited ran no suite: it hides nothing.
        self.jobs = {5: []}
        self.exact = [passing_run(5, conclusion='cancelled')]
        self.assertEqual(self.find(allow_ancestor=True)['run_id'], 7)
        # A cancelled re-run shows nothing of the attempt before it.
        self.exact = [passing_run(5, conclusion='cancelled', run_attempt=2)]
        self.assertIsNone(self.find(allow_ancestor=True))
        self.jobs = {}
        # A first attempt still going does not refuse the ancestor.
        self.exact = [passing_run(5, status='in_progress', conclusion=None, run_attempt=1)]
        self.assertEqual(self.find(allow_ancestor=True)['run_id'], 7)
        # A later passing rerun of the exact source is still its evidence.
        self.exact = [passing_run(6), passing_run(5, conclusion='failure')]
        self.assertEqual(self.find(allow_ancestor=True)['relation'], 'identical')

    def test_an_ancestor_is_refused_when_the_source_contains_a_newer_commit_that_failed(self):
        broken, later = 'd' * 40, 'e' * 40
        ahead = {'status': 'ahead', 'behind_by': 0}
        self.relations = {f'{ANCESTOR}...{SOURCE}': ahead, f'{broken}...{SOURCE}': ahead,
                          f'{ANCESTOR}...{broken}': ahead,
                          f'{later}...{SOURCE}': {'status': 'behind', 'behind_by': 1}}
        failed = passing_jobs()
        failed[1]['conclusion'] = 'timed_out'
        self.jobs = {9: failed}
        for conclusion in ('failure', 'timed_out', 'cancelled'):
            self.recent = [passing_run(9, broken, conclusion=conclusion), passing_run(7, ANCESTOR)]
            self.assertIsNone(self.find(allow_ancestor=True), conclusion)
        # Replaced while it waited behind another run: no suite ran.
        self.jobs = {9: []}
        self.recent = [passing_run(9, broken, conclusion='cancelled'), passing_run(7, ANCESTOR)]
        self.assertEqual(self.find(allow_ancestor=True)['run_id'], 7)
        self.recent = [passing_run(9, broken, conclusion='cancelled', run_attempt=3), passing_run(7, ANCESTOR)]
        self.assertIsNone(self.find(allow_ancestor=True))
        self.jobs = {}
        self.recent = [passing_run(9, broken, status='queued', conclusion=None, run_attempt=2), passing_run(7, ANCESTOR)]
        self.assertIsNone(self.find(allow_ancestor=True))
        # A first attempt still going, a failure the source does not contain, and a
        # failure older than the accepted commit do not refuse it.
        self.relations[f'{ANCESTOR}...{broken}'] = {'status': 'behind', 'behind_by': 3}
        self.recent = [passing_run(11, later, conclusion='failure'), passing_run(10, broken, status='in_progress', conclusion=None),
                       passing_run(7, ANCESTOR), passing_run(6, broken, conclusion='failure')]
        self.assertEqual(self.find(allow_ancestor=True)['run_id'], 7)

    def test_a_commit_ahead_of_the_source_is_not_an_ancestor(self):
        self.recent = [passing_run(9, ANCESTOR)]
        self.relations = {f'{ANCESTOR}...{SOURCE}': {'status': 'behind', 'behind_by': 2}}
        self.assertIsNone(self.find(allow_ancestor=True))

    def test_waits_for_a_run_of_the_exact_source_that_is_still_going(self):
        going = passing_run(status='in_progress', conclusion=None)
        self.exact = [[going], [going], [passing_run()]]
        self.assertEqual(self.find(wait_minutes=30)['relation'], 'identical')
        self.assertEqual(self.slept, 120)

    def test_the_wait_is_bounded_and_then_reports_none(self):
        self.exact = [passing_run(status='in_progress', conclusion=None)]
        self.assertIsNone(self.find(wait_minutes=3))
        self.assertEqual(self.slept, 180)

    def test_no_wait_for_a_run_held_behind_another(self):
        self.exact = [passing_run(status='pending', conclusion=None)]
        self.assertIsNone(self.find(wait_minutes=30))
        self.assertEqual(self.slept, 0)

    def test_no_wait_unless_asked(self):
        self.exact = [passing_run(status='in_progress', conclusion=None)]
        self.assertIsNone(self.find())
        self.assertEqual(self.slept, 0)

    def test_refuses_a_short_or_malformed_source(self):
        for sha in ('abc123', 'A' * 40, ''):
            with self.subTest(sha=sha), self.assertRaises(ValueError):
                intel.find(sha, False, 48)


if __name__ == '__main__':
    unittest.main()
