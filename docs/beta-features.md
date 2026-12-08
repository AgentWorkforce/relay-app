# Beta features

Some features ship to beta releases before stable ones. A stable build never
shows them; a beta build, and every local or CI build, does.

| Feature | Stable instead |
|---|---|
| Home's conversation is the person's direct messages with Skip on Agent Relay | Skip summarizes Home and answers questions about it (v2026.12.4's Home) |
| The Skip call button on Home, and spoken questions marked for Cloud | No call button; Linux and Windows do not show their unavailable one either |
| Home's *Your work* section | No section, and `work_groups.read` is not called for it |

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
  `scripts/build-app.sh --version` sets. Home's decisions (which
  conversation, the call button, Your work, page summaries) are one value,
  `BetaFeatures.home(version:)`, which the app reads as `BetaHome.thisBuild`
  and `BetaFeaturesTests` checks for a stable and a beta version.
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
   - macOS: check `BetaFeatures.enabled`, or a decision in
     `BetaHome.thisBuild`, in views and in `MainWindowView`'s wiring only. Under `swift test`, `Bundle.main` is the test runner, whose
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
4. Add a row to the table above. Add an Unreleased note only if what stable
   users see changes.

## Graduating a feature

1. Delete the feature's checks: search for `BetaFeatures.enabled`,
   `BetaHome` and `beta_features::enabled` next to it.
2. Delete its stable path, its stable-only words and its stable tests (for
   Home's Skip: `HomePageConversation.swift`, `skip_panel/ask.rs`,
   `skip_panel_stable.rs`, `settingDetailStable` / `SKIP_SETTING_DETAIL_STABLE`,
   `pagePlaceholder` / `HOME_PLACEHOLDER_STABLE` and the like).
3. Remove its row above. When no row is left, the gate can stay for the next
   feature or go: `gtk/src/beta_features.rs`, `BetaFeatures.swift`, their
   tests and `shared/beta-features/`.
4. Add an Unreleased note saying stable now has the feature, on each platform
   that gets it.
