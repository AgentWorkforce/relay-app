# Beta features

Some features ship to beta releases before stable ones. A stable build never
shows them; a beta build, and every local or CI build, does.

| Key | Feature | Stable instead |
|---|---|---|
| `home-skip-dm` | Home's conversation is the person's direct messages with Skip on Agent Relay | Skip summarizes Home and answers questions about it (v2026.12.4's Home) |
| `home-skip-call` | The Skip call button on Home, and spoken questions marked for Cloud | No call button; Linux and Windows do not show their unavailable one either |
| `home-your-work` | Home's *Your work* section | No section, and `work_groups.read` is not called for it |

The key is lowercase letters, digits and hyphens, in backticks, and never
reused. Commits name it in their `Beta-only:` and `Beta-graduated:` trailers
(see [the release check](#the-release-check)).

## Which builds are beta

The build's own version decides, at build time. Nothing at run time, no
setting or environment variable, turns a beta feature on in a stable build.

| Build | Version | Beta features |
|---|---|---|
| Beta release | `YYYY.M.N-beta.K` | shown |
| Stable release | `YYYY.M.N` | never |
| Local or CI build | `X.Y.Z-dev+<rev>` (GTK), `0.0.0` or no bundle version (macOS) | shown |
| Anything else | | never |

The version is what a release is published under. `desktop-release.yml`
publishes `-beta.K` versions on the beta channel and plain versions on the
stable one (`scripts/release-version.py`). Desktop Promote publishes the exact
bytes Desktop Release prepared and cannot relabel a beta as stable. Shipping a
tested beta to everyone rebuilds it under the stable version, so the gate goes
off there too. A channel flag would need a second build input that could
disagree with the version, so the version is the only input.

- macOS: `BetaFeatures.isBeta(version:)` in
  `macos/Sources/RelayDesktopCore/BetaFeatures.swift`. The app's
  `BetaFeatures.enabled`, in `HomePageConversation.swift`, reads
  `AppInfo.version`, the bundle's `CFBundleShortVersionString`, which
  `scripts/build-app.sh --version` sets.
- Linux and Windows: `beta_features::enabled()` in `gtk/src/beta_features.rs`.
  It reads `agent_relay_node::VERSION`, which `scripts/build-gtk.sh` and
  `scripts/build-windows.sh` set from the release version.

Both check every case in `shared/beta-features/cases.json`
(`BetaFeaturesTests`, `beta_features::tests`). Change the rule in both files
and the cases together.

## Gating a feature

1. Check the gate where the feature enters the UI, not in models or the core.
   Models, the core and its RPCs stay the same in both channels, so beta keeps
   all of it and graduating changes only the UI.
   - macOS: check `BetaFeatures.enabled` in views and in `MainWindowView`'s
     wiring only. Under `swift test`, `Bundle.main` is the test runner, whose
     version says nothing about the channel, so model code must not read the
     gate.
   - GTK: check `crate::beta_features::enabled()` with one early return or
     branch per entry point. When a stable path needs more than a few lines,
     give it its own file, as `gtk/src/ui/skip_panel/ask.rs` and
     `macos/Sources/RelayDesktop/HomePageConversation.swift` do.
2. Give the stable path its own words when they differ, with a `_STABLE`
   (GTK) or `Stable` (macOS) suffix, and keep the words-match-the-Mac tests
   covering them.
3. Test both channels.
   - The GTK suite runs as a development build, so it is beta.
     `beta_features::StableForTests::start()` makes the process stable until
     the guard drops. The harness runs its cases one at a time, so the guard
     covers one test (`gtk/tests/linux_app_gtk/skip_panel_stable.rs`).
   - On macOS, test models in both modes with the model's own switch (for
     example `SkipPanelModel.summarizesPages`), not with the gate.
4. Add a row to the table above with a new key. Add an Unreleased note only
   if what stable users see changes.
5. End the commit message with the trailer `Beta-only: <key>`, one per
   feature. When the change is squashed onto `main`, the trailer must be in
   the squashed message.

## Graduating a feature

1. Delete the feature's checks: search for `BetaFeatures.enabled` and
   `beta_features::enabled` next to it.
2. Delete its stable path, its stable-only words and its stable tests (for
   Home's Skip: `HomePageConversation.swift`, `skip_panel/ask.rs`,
   `skip_panel_stable.rs`, `settingDetailStable` / `SKIP_SETTING_DETAIL_STABLE`,
   `pagePlaceholder` / `HOME_PLACEHOLDER_STABLE` and the like).
3. Remove its row above. When no row is left, the gate can stay for the next
   feature or go: `gtk/src/beta_features.rs`, `BetaFeatures.swift`, their
   tests and `shared/beta-features/`.
4. Add an Unreleased note saying stable now has the feature, on each platform
   that gets it.
5. End the commit message with the trailer `Beta-graduated: <key>`. Without
   it, the release check refuses stable while the feature's `Beta-only:`
   commit is still in the range it checks.

## The release check

`agent/release.sh` refuses a stable promote, before it publishes anything,
when a commit carries a `Beta-only:` trailer whose key has no row in this
file at the candidate's source commit. It names each such commit and key and
exits 1. The Cloud release flow (`flows/lib/release-worker.mjs`) runs the
same check when it resolves a stable publication. Beta is never checked.

- The commits checked are those after the newest stable `released-vYYYY.M.N`
  tag (no `-beta` suffix) that is an ancestor of the source, up to the
  source. A hotfix branched from a released tag is checked from that tag.
  With no such tag, the source's last 1000 commits are checked.
- A commit reverted in that range (`This reverts commit <sha>`, as
  `git revert` writes it) does not count, unless the revert is itself
  reverted.
- A `Beta-graduated: <key>` trailer clears the key for the `Beta-only:`
  commits before it.
