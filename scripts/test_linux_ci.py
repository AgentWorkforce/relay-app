#!/usr/bin/env python3
"""Exercise Linux scheduling, completion gates and checked-artifact boundaries."""
import hashlib
import itertools
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

import yaml

from test_macos_ci import run_step
from test_release_workflow import Gate
from test_ci_reuse import reuse

ROOT = Path(__file__).resolve().parents[1]
WORKFLOW = yaml.safe_load((ROOT / '.github/workflows/desktop-ci.yml').read_text())
JOBS = WORKFLOW['jobs']
ARCHES = ('x64', 'arm64')
STATES = ('success', 'failure', 'cancelled', 'skipped')


def matrices(full):
    return run_step('matrices', FULL_MATRIX=str(full).lower(), INTEL_ONLY='false',
                    LINUX_RUNNER='core-x64', LINUX_ARM64_RUNNER='core-arm64',
                    LINUX_CHECKS_RUNNER='checks', LINUX_2204_RUNNER='gtk-x64',
                    LINUX_2204_ARM64_RUNNER='gtk-arm64', MACOS_HEAVY_RUNNER='mac-heavy',
                    MACOS_SECONDARY_RUNNER='mac-secondary', MACOS_X64_RUNNER='mac-intel',
                    MACOS_X64_CHECKS='', WINDOWS_RUNNER='windows', WINDOWS_ARM64_RUNNER='windows-arm')


def context(full=True, **flags):
    values = {'needs.changes.result': 'success', 'inputs.skip-packages': False}
    for flag in ('linux', 'linux_core', 'linux_integration', 'linux_package'):
        values[f'needs.changes.outputs.{flag}'] = str(flags.get(flag, True)).lower()
    for arch in ARCHES:
        rows = json.dumps([{'arch': arch}]) if full or arch == 'x64' else '[]'
        for kind in ('linux', 'linux-probe'):
            values[f'needs.changes.outputs.{kind}-{arch}-matrix'] = rows
        values[f'needs.linux-core-{arch}.result'] = 'success'
    return values


def runnable(job_id, values, cancelled=False):
    """Apply the job's actual condition and Actions' implicit success check."""
    job = JOBS[job_id]
    condition = job['if']
    needs = job['needs']
    needs = [needs] if isinstance(needs, str) else needs
    if 'always()' not in condition:
        if cancelled or any(values[f'needs.{need}.result'] != 'success' for need in needs):
            return False
    return Gate(condition)(values, cancelled=cancelled)


def shell(script, env, cwd=ROOT):
    return subprocess.run(['bash', '-eo', 'pipefail', '-c', script], cwd=cwd,
                          env=dict(os.environ, **env), text=True, capture_output=True)


class LinuxTopologyTests(unittest.TestCase):
    def test_native_matrices_are_exact_partitions_of_evidence_matrices(self):
        for full in (False, True):
            output = matrices(full)
            for kind, key in (('linux', 'linux'), ('linux-probe', 'linux_probe')):
                selected = json.loads(output[key])
                self.assertEqual([row['arch'] for row in selected], list(ARCHES) if full else ['x64'])
                for arch in ARCHES:
                    name = f'{kind}-{arch}-matrix'
                    self.assertEqual(JOBS['changes']['outputs'][name],
                                     '${{ steps.matrices.outputs.' + f'{key}_{arch}' + ' }}')
                    self.assertEqual(json.loads(output[f'{key}_{arch}']),
                                     [row for row in selected if row['arch'] == arch])

    def test_each_native_consumer_waits_only_for_its_own_checked_core(self):
        for arch in ARCHES:
            other = 'arm64' if arch == 'x64' else 'x64'
            self.assertEqual(JOBS[f'linux-core-{arch}']['needs'], 'changes')
            for lane in ('package', 'tests'):
                job_id = f'linux-{lane}-{arch}'
                self.assertEqual(JOBS[job_id]['needs'], ['changes', f'linux-core-{arch}'])
                # A slow, failed or skipped sibling must not delay a ready lane.
                for sibling in (*STATES, 'in_progress', 'queued'):
                    values = context()
                    values[f'needs.linux-core-{other}.result'] = sibling
                    self.assertTrue(runnable(job_id, values), (job_id, sibling))

    def test_native_conditions_cover_selection_failure_and_harness_only_paths(self):
        for full, arch, gtk, core, integration, package, skip in itertools.product(
                (False, True), ARCHES, *((False, True),) * 5):
            values = context(full, linux=gtk, linux_core=core,
                             linux_integration=integration, linux_package=package)
            values['inputs.skip-packages'] = skip
            selected = full or arch == 'x64'
            for changes, producer in itertools.product(STATES, repeat=2):
                values['needs.changes.result'] = changes
                values[f'needs.linux-core-{arch}.result'] = producer
                with self.subTest(full=full, arch=arch, flags=(gtk, core, integration, package, skip),
                                  changes=changes, producer=producer):
                    self.assertEqual(runnable(f'linux-core-{arch}', values),
                                     selected and core and changes == 'success')
                    self.assertEqual(runnable(f'linux-package-{arch}', values),
                                     selected and package and not skip and changes == producer == 'success')
                    allowed_core = ((core and producer == 'success') or
                                    (not core and producer == 'skipped' and not integration))
                    self.assertEqual(runnable(f'linux-tests-{arch}', values),
                                     selected and (gtk or integration) and changes == 'success' and allowed_core)
            for lane in ('core', 'package', 'tests'):
                self.assertFalse(runnable(f'linux-{lane}-{arch}', context(full), cancelled=True))

    def test_native_names_and_shared_steps_preserve_release_evidence(self):
        for lane in ('core', 'package', 'tests'):
            x64, arm = [JOBS[f'linux-{lane}-{arch}'] for arch in ARCHES]
            self.assertIs(x64['steps'], arm['steps'])
            self.assertIs(x64['env'], arm['env'])
            for arch in ARCHES:
                job = JOBS[f'linux-{lane}-{arch}']
                self.assertEqual(job['name'], f'Linux {lane} (${{{{ matrix.arch }}}})')
                self.assertFalse(job['strategy']['fail-fast'])
                kind = 'linux-probe' if lane == 'core' else 'linux'
                self.assertEqual(job['strategy']['matrix']['include'],
                                 '${{ fromJSON(needs.changes.outputs.' + f'{kind}-{arch}-matrix' + ') }}')
        # The evidence schema continues to receive the original aggregate IDs.
        self.assertEqual(set(JOBS['snapshot-evidence']['needs']),
                         reuse.REQUIRED_GATES | set(reuse.OPTIONAL_GATES))
        self.assertEqual(JOBS['linux']['needs'], ['changes', 'linux-core', 'linux-package', 'linux-tests'])
        self.assertEqual(JOBS['linux-probe-glibc']['needs'], ['changes', 'linux-core'])
        for job_id, name in (('linux', 'Linux ${{ matrix.arch }}'),
                             ('linux-probe-glibc', 'Linux probe glibc 2.34 (${{ matrix.arch }})')):
            self.assertEqual(JOBS[job_id]['name'], name)
            self.assertEqual(set(JOBS[job_id]['strategy']['matrix']['arch']), set(ARCHES))

    def test_artifacts_follow_validation_and_use_the_same_run(self):
        core = JOBS['linux-core-x64']['steps']
        names = [step['name'] for step in core]
        self.assertLess(names.index("Check the probe's glibc floor"), names.index('Upload the checked Linux core'))
        upload = next(step for step in core if step['name'] == 'Upload the checked Linux core')
        self.assertEqual(upload['with']['name'], 'ci-linux-core-${{ matrix.arch }}-${{ github.sha }}')
        restore = core[1]
        self.assertEqual(restore['if'], 'inputs.reuse-linux-core')
        for lane in ('package', 'tests'):
            step = next(step for step in JOBS[f'linux-{lane}-x64']['steps']
                        if step.get('uses') == './.github/actions/linux-core-artifact')
            self.assertEqual(step['with'], restore['with'])
            if lane == 'tests':
                self.assertEqual(step['if'], "needs.changes.outputs.linux_integration == 'true'")
        action = yaml.safe_load((ROOT / '.github/actions/linux-core-artifact/action.yml').read_text())
        download = action['runs']['steps'][0]
        self.assertEqual(download['with'], {
            'name': 'ci-linux-core-${{ inputs.arch }}-${{ inputs.source-sha }}', 'path': 'probe-build'})
        self.assertEqual(action['inputs']['source-sha']['default'], '${{ github.sha }}')
        # A wrong revision, target, version, checksum or architecture is refused.
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / 'probe-build'
            root.mkdir()
            payload = b'checked artifact fixture'
            files = {'source-revision.txt': 'a' * 40, 'rust-target.txt': 'x86_64-unknown-linux-gnu',
                     'probe-version.txt': '0.0.0', 'agent-relay-probe': payload.decode(),
                     'agent-relay-probe.sha256': hashlib.sha256(payload).hexdigest() + '  agent-relay-probe'}
            env = dict(EXPECTED_ARCH='x64', EXPECTED_TARGET=files['rust-target.txt'],
                       EXPECTED_VERSION='0.0.0', EXPECTED_REVISION='a' * 40)
            script = action['runs']['steps'][1]['run']
            for corrupt in (None, *files):
                for name, content in files.items():
                    (root / name).write_text('wrong' if name == corrupt else content)
                result = shell(script, env, tmp)
                self.assertEqual(result.returncode == 0, corrupt is None, (corrupt, result.stderr))
            for name, content in files.items():
                (root / name).write_text(content)
            self.assertNotEqual(shell(script, dict(env, EXPECTED_ARCH='arm64'), tmp).returncode, 0)


class LinuxCompletionTests(unittest.TestCase):
    def test_completion_selection_retains_deliberate_skips(self):
        for gtk, core, integration, package, skip in itertools.product((False, True), repeat=5):
            values = context(linux=gtk, linux_core=core, linux_integration=integration, linux_package=package)
            values['inputs.skip-packages'] = skip
            for lane, selected in (('core', core), ('package', package and not skip), ('tests', gtk or integration)):
                job = JOBS[f'linux-{lane}']
                self.assertEqual(job['needs'], ['changes', f'linux-{lane}-x64', f'linux-{lane}-arm64'])
                matrix = 'linux-probe' if lane == 'core' else 'linux'
                self.assertEqual(job['env'], {
                    'CHANGES_RESULT': '${{ needs.changes.result }}',
                    'SELECTED_MATRIX': '${{ needs.changes.outputs.' + matrix + '-matrix }}',
                    'X64_RESULT': '${{ needs.linux-' + lane + '-x64.result }}',
                    'ARM64_RESULT': '${{ needs.linux-' + lane + '-arm64.result }}',
                })
                # Selected aggregates run even after an unexpected native skip/failure.
                self.assertEqual(Gate(job['if'])(values), selected)
                self.assertFalse(Gate(job['if'])(values, cancelled=True))

    def test_completion_rejects_failed_cancelled_or_unexpectedly_skipped_architectures(self):
        script = JOBS['linux-core']['steps'][0]['run']
        for lane in ('package', 'tests'):
            self.assertIs(JOBS[f'linux-{lane}']['steps'], JOBS['linux-core']['steps'])
        for full, x64, arm64 in itertools.product((False, True), STATES, STATES):
            env = dict(CHANGES_RESULT='success', X64_RESULT=x64, ARM64_RESULT=arm64,
                       SELECTED_MATRIX=json.dumps([{'arch': arch} for arch in (ARCHES if full else ('x64',))]))
            expected = x64 == 'success' and arm64 == ('success' if full else 'skipped')
            result = shell(script, env)
            self.assertEqual(result.returncode == 0, expected, (env, result.stderr))
        env = dict(CHANGES_RESULT='success', X64_RESULT='success', ARM64_RESULT='success')
        for rows in ([], [{'arch': 'arm64'}], [{'arch': 'x64'}, {'arch': 'x64'}], [{'arch': 'unknown'}]):
            self.assertNotEqual(shell(script, dict(env, SELECTED_MATRIX=json.dumps(rows))).returncode, 0)
        for changes in ('failure', 'cancelled', 'skipped'):
            self.assertNotEqual(shell(script, dict(env, CHANGES_RESULT=changes,
                                SELECTED_MATRIX='[{"arch":"x64"},{"arch":"arm64"}]')).returncode, 0)

    def test_final_linux_gate_fails_if_any_selected_lane_does_not_pass(self):
        script = JOBS['linux']['steps'][0]['run']
        scenarios = ((False, False, False, False, False),  # prose, Intel-only or reused evidence
                     (True, False, False, False, False),  # harness-only
                     (False, True, False, False, False),  # core-only / uncached
                     (False, True, True, False, False),  # integration-only
                     (True, True, True, True, True),     # Release skips CI packaging
                     (True, True, True, True, False))
        with tempfile.TemporaryDirectory() as tmp:
            for gtk, core, integration, package, skip in scenarios:
                env = dict(CHANGES_RESULT='success', CHANGED=str(gtk).lower(), CORE_CHANGED=str(core).lower(),
                           INTEGRATION_CHANGED=str(integration).lower(), PACKAGE_CHANGED=str(package).lower(),
                           SKIP_PACKAGES=str(skip).lower(), SELECTED_ARCHITECTURES='arm64, x64',
                           DEFERRED_ARCHITECTURES='none', GITHUB_STEP_SUMMARY=str(Path(tmp) / 'summary'))
                expected = {'LINUX_CORE_RESULT': 'success' if core else 'skipped',
                            'LINUX_PACKAGE_RESULT': 'success' if package and not skip else 'skipped',
                            'LINUX_TESTS_RESULT': 'success' if gtk or integration else 'skipped'}
                env.update(expected)
                self.assertEqual(shell(script, env).returncode, 0)
                for key, wanted in expected.items():
                    for wrong in set(STATES) - {wanted}:
                        self.assertNotEqual(shell(script, dict(env, **{key: wrong})).returncode, 0)


if __name__ == '__main__':
    unittest.main()
