#!/usr/bin/env python3
"""release-build-cache.sh against a fake GitHub API and toolchain."""
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent / 'release-build-cache.sh'
TOOLS = ('zstd', 'zip', 'unzip', 'shasum', 'jq')


@unittest.skipUnless(all(shutil.which(tool) for tool in TOOLS), 'needs ' + ', '.join(TOOLS))
class BuildCacheTests(unittest.TestCase):
    def setUp(self):
        self.root = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.root, True)
        self.repo, self.home, self.store, bin_dir = (self.root / name for name in ('repo', 'home', 'store', 'bin'))
        for folder in (self.repo / 'scripts', self.repo / 'desktop-core', self.repo / 'macos', self.home, self.store,
                       bin_dir, self.root / 'tmp'):
            folder.mkdir(parents=True)
        shutil.copy(SCRIPT, self.repo / 'scripts')
        (self.repo / 'desktop-core/Cargo.lock').write_text('lock 1\n')
        fakes = {
            'rustc': 'echo rustc 1.0',
            'swift': 'echo swift 6',
            'xcrun': 'echo 15.2',
            'xcodebuild': 'echo Xcode 16',
            # The repository's artifacts are whatever the store lists, one
            # "id run name expired branch" per line, newest first; 111 and
            # 112 are the trusted runs. jq runs the script's own filters.
            'gh': f'''case "$2" in
  *workflows/desktop-release.yml/runs\\?branch=main*) printf '%s\\n' 111 112 ;;
  *actions/artifacts\\?*)
    asked="$(printf '%s' "$2" | sed -n 's/.*[?&]name=\\([^&]*\\).*/\\1/p')"
    case "$2" in *page=1) ;; *) echo '{{"artifacts":[]}}' | jq -r "$4"; exit ;; esac
    while read -r id run name expired branch; do
      [ -n "$id" ] || continue
      if [ -n "$asked" ] && [ "$asked" != "$name" ]; then continue; fi
      printf '{{"id":%s,"name":"%s","expired":%s,"workflow_run":{{"id":%s,"head_branch":"%s"}}}}\\n' \\
        "$id" "$name" "$expired" "$run" "$branch"
    done < "{self.store}/artifacts" | jq -s '{{artifacts: .}}' | jq -r "$4" ;;
  *artifacts/7/zip) cat "{self.store}/cache.zip" ;;
  *) exit 1 ;;
esac''',
        }
        (self.store / 'artifacts').write_text('')
        for name, body in fakes.items():
            (bin_dir / name).write_text('#!/bin/bash\n' + body + '\n')
            (bin_dir / name).chmod(0o755)
        self.env = dict(os.environ, PATH=f"{bin_dir}{os.pathsep}{os.environ['PATH']}", HOME=str(self.home),
                        CARGO_HOME=str(self.home / '.cargo'), RUNNER_TEMP=str(self.root / 'tmp'),
                        GITHUB_REPOSITORY='owner/repo', GITHUB_RUN_ID='999')
        self.parts = {self.repo / 'target/release/deps/dep': 'rust', self.repo / 'macos/.build/module': 'swift',
                      self.home / '.cargo/registry/index/entry': 'cargo'}

    def run_script(self, *args):
        done = subprocess.run(['bash', str(self.repo / 'scripts/release-build-cache.sh'), *args],
                              env=self.env, text=True, capture_output=True)
        return done.returncode, dict(line.split('=', 1) for line in done.stdout.splitlines() if '=' in line), done.stderr

    def build(self):
        for path, text in self.parts.items():
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text)
        scratch = self.repo / 'target/release/incremental/scratch'
        scratch.parent.mkdir(parents=True, exist_ok=True)
        scratch.write_text('never packed')

    def clear(self):
        for folder in (self.repo / 'target', self.repo / 'macos/.build', self.home / '.cargo'):
            shutil.rmtree(folder, True)

    def publish(self, name):
        packed = self.root / 'packed'
        shutil.rmtree(packed, True)
        self.assertEqual(self.run_script('pack', str(packed))[0], 0)
        (self.store / 'cache.zip').unlink(missing_ok=True)
        subprocess.run(['zip', '-q', '-0', str(self.store / 'cache.zip'), *sorted(p.name for p in packed.iterdir())],
                       cwd=packed, check=True)
        self.list((7, 111, name))

    def list(self, *artifacts):
        (self.store / 'artifacts').write_text(''.join(
            ' '.join(map(str, (*artifact, 'false', 'main')[:5])) + '\n' for artifact in artifacts))

    def test_a_first_run_builds_cold_and_asks_for_a_save(self):
        code, out, _ = self.run_script('restore', 'macos-x64')
        self.assertEqual((code, out['exact']), (0, 'false'))
        self.assertRegex(out['name'], r'^build-cache-macos-x64-[0-9a-f]{12}-[0-9a-f]{16}$')

    def test_an_exact_artifact_restores_every_part_and_needs_no_save(self):
        name = self.run_script('restore', 'macos-x64')[1]['name']
        self.build()
        self.publish(name)
        self.clear()
        code, out, _ = self.run_script('restore', 'macos-x64')
        self.assertEqual((code, out), (0, {'name': name, 'fresh': 'true', 'exact': 'true'}))
        for path, text in self.parts.items():
            self.assertEqual(path.read_text(), text)
        self.assertFalse((self.repo / 'target/release/incremental').exists())

    def test_another_dependency_set_restores_the_newest_artifact_and_asks_for_a_save(self):
        old = self.run_script('restore', 'macos-x64')[1]['name']
        self.build()
        self.publish(old)
        self.clear()
        (self.repo / 'desktop-core/Cargo.lock').write_text('lock 2\n')
        # What the Actions cache restored is kept as it is.
        kept = self.repo / 'macos/.build/module'
        kept.parent.mkdir(parents=True)
        kept.write_text('from the Actions cache')
        code, out, _ = self.run_script('restore', 'macos-x64')
        self.assertEqual((code, out['exact']), (0, 'false'))
        self.assertNotEqual(out['name'], old)
        self.assertEqual(kept.read_text(), 'from the Actions cache')
        # Only the Swift tree is shared across dependency sets: a Rust tree
        # built on another set's would be packed with it, and grow for ever.
        self.assertFalse((self.repo / 'target').exists())
        self.assertFalse((self.home / '.cargo').exists())
        shutil.rmtree(self.repo / 'macos/.build')
        self.assertEqual(self.run_script('restore', 'macos-x64')[1]['exact'], 'false')
        self.assertEqual(kept.read_text(), 'swift')
        self.assertFalse((self.repo / 'target').exists())

    def test_another_swift_toolchain_or_checkout_path_shares_nothing(self):
        self.build()
        self.publish(self.run_script('restore', 'macos-x64')[1]['name'])
        self.clear()
        (Path(self.env['PATH'].split(os.pathsep)[0]) / 'xcodebuild').write_text('#!/bin/bash\necho Xcode 17\n')
        code, out, _ = self.run_script('restore', 'macos-x64')
        self.assertEqual((code, out['exact']), (0, 'false'))
        self.assertFalse((self.repo / 'macos/.build').exists())

    def test_only_a_live_artifact_of_a_trusted_run_on_main_is_ever_restored(self):
        name = self.run_script('restore', 'macos-x64')[1]['name']
        self.build()
        self.publish(name)
        for refused in ((7, 222, name), (7, 111, name, 'true', 'main'), (7, 111, name, 'false', 'review/other'),
                        (7, 111, 'dmg-x64'), (7, 111, name.replace('macos-x64', 'macos-arm64'))):
            self.clear()
            self.list(refused)
            code, out, _ = self.run_script('restore', 'macos-x64')
            self.assertEqual((code, out['exact']), (0, 'false'), refused)
            self.assertFalse((self.repo / 'target').exists(), refused)
            self.assertFalse((self.repo / 'macos/.build').exists(), refused)
        # Found behind newer artifacts of other runs and lanes, in the second trusted run.
        self.clear()
        self.list((9, 222, name), (8, 111, 'dmg-x64'), (7, 112, name))
        self.assertEqual(self.run_script('restore', 'macos-x64')[1]['exact'], 'true')
        self.assertEqual((self.repo / 'target/release/deps/dep').read_text(), 'rust')

    def test_a_windows_lane_holds_only_its_exact_build_tree(self):
        self.env['BUILD_CACHE_TOOLCHAIN'] = 'toolchain 1'
        lane = 'windows-x64-core'
        name = self.run_script('restore', lane)[1]['name']
        self.assertRegex(name, r'^build-cache-windows-x64-core-[0-9a-f]{12}-[0-9a-f]{16}$')
        # Cargo's current layout keeps everything under build/; the older one
        # used deps/ and .fingerprint/ beside it. Both are held.
        dep = self.repo / 'target/release/build/dep/0a1b/out/libdep.rlib'
        product = self.repo / 'target/release/probe.exe'
        for path in (dep, product, self.repo / 'target/release/build/dep/0a1b/fingerprint/f'):
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text('windows')
        # A tree the Actions cache began is never saved, and nothing is unpacked over it.
        self.assertEqual(self.run_script('restore', lane)[1]['fresh'], 'false')
        packed = self.root / 'packed'
        self.assertEqual(self.run_script('pack', str(packed), lane)[0], 0)
        self.assertEqual([p.name for p in packed.iterdir()], ['rust.tar.zst'])
        subprocess.run(['zip', '-q', '-0', str(self.store / 'cache.zip'), 'rust.tar.zst'], cwd=packed, check=True)
        self.list((7, 111, name))
        dep.write_text('from the Actions cache')
        self.assertEqual(self.run_script('restore', lane)[1], {'name': name, 'fresh': 'false', 'exact': 'true'})
        self.assertEqual(dep.read_text(), 'from the Actions cache')
        self.clear()
        self.assertEqual(self.run_script('restore', lane)[:2], (0, {'name': name, 'fresh': 'true', 'exact': 'true'}))
        self.assertEqual(dep.read_text(), 'windows')
        self.assertTrue((self.repo / 'target/release/build/dep/0a1b/fingerprint/f').exists())
        self.assertFalse(product.exists())
        # An archive that stops half way leaves no tree behind.
        self.clear()
        whole = (packed / 'rust.tar.zst').read_bytes()
        (packed / 'rust.tar.zst').write_bytes(whole[:len(whole) // 2])
        (self.store / 'cache.zip').unlink()
        subprocess.run(['zip', '-q', '-0', str(self.store / 'cache.zip'), 'rust.tar.zst'], cwd=packed, check=True)
        code, out, _ = self.run_script('restore', lane)
        self.assertEqual((code, out['exact']), (0, 'false'))
        self.assertFalse((self.repo / 'target').exists())
        # Another dependency set, profile setting, toolchain or lane shares nothing.
        for change in ('lock', 'setting', 'toolchain', 'lane'):
            self.clear()
            env = dict(self.env)
            other = lane
            if change == 'lock':
                (self.repo / 'gtk').mkdir(exist_ok=True)
                (self.repo / 'gtk/Cargo.lock').write_text(change)
            elif change == 'setting':
                self.env['CARGO_PROFILE_RELEASE_LTO'] = 'fat'
            elif change == 'toolchain':
                self.env['BUILD_CACHE_TOOLCHAIN'] = 'toolchain 2'
            else:
                other = 'windows-x64-app'
            code, out, _ = self.run_script('restore', other)
            self.assertEqual((code, out['exact']), (0, 'false'), change)
            self.assertNotEqual(out['name'], name, change)
            self.assertFalse((self.repo / 'target').exists(), change)
            self.env = env
            shutil.rmtree(self.repo / 'gtk', True)
        # Without the toolchain's identity nothing is named, so nothing is saved.
        del self.env['BUILD_CACHE_TOOLCHAIN']
        code, out, _ = self.run_script('restore', lane)
        self.assertNotEqual(code, 0)
        self.assertNotIn('name', out)

    def test_another_lane_never_restores_this_one(self):
        self.build()
        self.publish(self.run_script('restore', 'macos-x64')[1]['name'])
        self.clear()
        self.assertEqual(self.run_script('restore', 'macos-arm64')[1]['exact'], 'false')
        self.assertFalse((self.repo / 'target').exists())

    def test_a_broken_artifact_or_api_is_a_cold_build_never_a_failure(self):
        name = self.run_script('restore', 'macos-x64')[1]['name']
        self.build()
        self.publish(name)
        self.clear()
        (self.store / 'cache.zip').write_text('not a zip')
        code, out, err = self.run_script('restore', 'macos-x64')
        self.assertEqual((code, out['exact']), (0, 'false'))
        self.assertIn('::warning::', err)
        self.assertFalse((self.repo / 'target').exists())
        self.assertEqual(list((self.root / 'tmp').iterdir()), [])
        # A part that does not unpack leaves nothing behind; the others restore.
        self.build()
        packed = self.root / 'packed'
        shutil.rmtree(packed, True)
        self.run_script('pack', str(packed))
        (packed / 'rust.tar.zst').write_text('not zstd')
        (self.store / 'cache.zip').unlink()
        subprocess.run(['zip', '-q', '-0', str(self.store / 'cache.zip'), *sorted(p.name for p in packed.iterdir())],
                       cwd=packed, check=True)
        self.clear()
        code, out, err = self.run_script('restore', 'macos-x64')
        # ...and this run's save replaces the broken artifact.
        self.assertEqual((code, out['exact']), (0, 'false'))
        self.assertIn('the rust build cache did not unpack', err)
        self.assertFalse((self.repo / 'target').exists())
        self.assertEqual((self.repo / 'macos/.build/module').read_text(), 'swift')
        (Path(self.env['PATH'].split(os.pathsep)[0]) / 'gh').write_text('#!/bin/bash\nexit 1\n')
        code, out, err = self.run_script('restore', 'macos-x64')
        self.assertEqual((code, out['exact']), (0, 'false'))


if __name__ == '__main__':
    unittest.main()
