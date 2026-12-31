# Beta features

Some features ship to beta releases before stable ones. A stable build never
shows them; a beta build, and every local or CI build, does.

| Key | Feature | Stable instead |
|---|---|---|
| `header-chat-tab` | The **Chat** tab in the window's header (macOS) | No tab. Opening a session from the Sessions table still opens its conversation |
| `agents-page` | The **Agents** tab in the window's header and the page it opens (macOS, Linux and Windows) | No tab, so the page is never opened |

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
  `BetaFeatures.enabled`, in `AppInfo.swift`, reads `AppInfo.version`, the
  bundle's `CFBundleShortVersionString`, which `scripts/build-app.sh
  --version` sets.
- Linux and Windows: `beta_features::enabled()` in `gtk/src/beta_features.rs`.
  It reads `agent_relay_node::version()`, which `scripts/build-gtk.sh` and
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
4. Add a row to the table above with a new key. Add an Unreleased note only
   if what stable users see changes.
5. End the commit message with the trailer `Beta-only: <key>`, one per
   feature. When the change is squashed onto `main`, the trailer must be in
   the squashed message.

## Graduating a feature

1. Delete the feature's checks: search for `BetaFeatures.enabled` and
   `beta_features::enabled` next to it.
2. Delete its stable path, its stable-only words and its stable tests.
3. Remove its row above. When no row is left, the gate can stay for the next
   feature or go: `gtk/src/beta_features.rs`, `BetaFeatures.swift`, their
   tests and `shared/beta-features/`.
4. Add an Unreleased note saying stable now has the feature, on each platform
   that gets it.
5. End the commit message with the trailer `Beta-graduated: <key>`. Without
   it, the release check refuses stable while the feature's `Beta-only:`
   commit is still in the range it checks.

## Declaring every change

Every change a user can see says which channel it is for. A commit that adds
a bullet to `CHANGELOG.md` ends its message with one of these trailers, and
so does the squashed message that lands:

- `Stable: yes`: the change is ready for everyone.
- `Beta-only: <key>`: it is behind the gate, with a row above.
- `Beta-graduated: <key>`: stable now has the feature.

The trailer has to be in the squashed message on `main`: one that is dropped
in the squash leaves the commit undeclared. Nobody adds the trailer for the author. Writing `Stable: yes` is the author
saying the change is ready for stable, and the review checks that claim.

A commit already on `main` without its trailer is declared by a later commit
whose message ends with `Stable: <sha>`, the earlier commit's hash (7 to 40
hex digits), once someone has checked that the change is ready for stable.
If it is not ready, gate it instead, in a commit with `Beta-only: <key>`, and
then declare the earlier commit the same way.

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
- A commit that adds a bullet to `CHANGELOG.md` with none of the trailers in
  [declaring every change](#declaring-every-change), and that no later
  `Stable: <sha>` names, refuses stable the same way. A `Stable: <sha>`
  prefix that names more than one commit declares none, and a
  `Beta-only:` or `Beta-graduated:` value that is not a key declares nothing.
- That check holds commits committed on or after 2027-01-15 UTC (the
  committer date). It does not depend on this file, so a hotfix on an older
  release is held to it for its new commits.
- A bullet is a line starting `- ` or `* `, as the release notes read them.
  A commit's new bullets are the ones its `CHANGELOG.md` has that its
  parent's did not, counted one for one, so a bullet moved within the file
  is not new.
- Deleting or rewording the bullet later does not clear the commit, and
  neither does reverting it: what the commit shipped may still be there.
  Only a declaration clears it. After a revert, end the revert's message, or
  a later one, with `Stable: <sha>` naming the reverted commit.
- A revert counts only as the line `git revert` writes, alone on its line
  with the full hash. A reverted commit's trailers no longer count, so
  reverting a `Stable: <sha>` commit undoes that declaration.
- The promoted changelog after a stable release moves bullets, which needs
  no trailer. It can also restore a released wording or bring a hotfix's
  note to `main`, which adds a bullet: the lead ends that commit with
  `Stable: yes` after checking the notes against the released changelog.

The check reads commit messages and the changelog. It does not see a
user-visible change that has no note, a `Stable: yes` that is wrong, or a
`Beta-only` feature whose row exists but whose gate is missing: the review
checks those. It runs when a stable is promoted through `agent/release.sh` or
the Cloud release flow, not in the Desktop Release workflow itself. The Cloud
flow asks GitHub once or more for each commit in the range.
