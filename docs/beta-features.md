# Beta features

Some features ship to beta releases before stable ones. A stable build never
shows them; a beta build, and every local or CI build, does.

| Key | Feature | Stable instead |
|---|---|---|
| `header-chat-tab` | The **Chat** tab in the window's header (macOS) | No tab. Opening a session from the Sessions table still opens its conversation |
| `agents-page` | The **Agents** tab in the window's header and the page it opens (macOS, Linux and Windows) | No tab, so the page is never opened |

The key is lowercase letters, digits and hyphens, in backticks, and never
reused.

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
  `BetaFeatures.enabled`, in `AppInfo.swift`, reads `AppInfo.version`, the
  bundle's `CFBundleShortVersionString`, which `scripts/build-app.sh
  --version` sets.
- Linux and Windows: `beta_features::enabled()` in `gtk/src/beta_features.rs`.
  It reads `agent_relay_node::VERSION`, which `scripts/build-gtk.sh` and
  `scripts/build-windows.sh` set from the release version.

Both check every case in `shared/beta-features/cases.json`
(`BetaFeaturesTests`, `beta_features::tests`). Change the rule in both files
and the cases together.

## Gating a feature

A feature that is not ready for everyone lands on `main` behind the gate. It
is not enough to land it on `main` and leave it out of the next stable by
hand: stable releases are built from `main`.

1. Check the gate where the feature enters the UI, not in models or the core.
   Models, the core and its RPCs stay the same in both channels, so beta keeps
   all of it and graduating changes only the UI.
   - macOS: check `BetaFeatures.enabled` in views only. Under `swift test`,
     `Bundle.main` is the test runner, whose version says nothing about the
     channel, so model code must not read the gate.
   - GTK: check `crate::beta_features::enabled()` with one early return or
     branch per entry point.
2. Give the stable path its own words when they differ, and keep the
   words-match-the-Mac tests covering them.
3. Test both channels.
   - The GTK suite runs as a development build, so it is beta.
     `beta_features::StableForTests::start()` makes the process stable until
     the guard drops. The harness runs its cases one at a time, so the guard
     covers one test (`gtk/tests/linux_app_gtk/beta_features.rs`).
   - On macOS, test models in both modes with the model's own switch, not
     with the gate.
4. Add a row to the table above. Add an Unreleased note only if what stable
   users see changes.

## Graduating a feature

1. Delete the feature's checks: search for `BetaFeatures.enabled` and
   `beta_features::enabled` next to it.
2. Delete its stable path, its stable-only words and its stable tests.
3. Remove its row above. When no row is left, the gate can stay for the next
   feature or go: `gtk/src/beta_features.rs`, `BetaFeatures.swift`, their
   tests and `shared/beta-features/`.
4. Add an Unreleased note saying stable now has the feature, on each platform
   that gets it.
