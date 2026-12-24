# Draft App Store metadata

These proposed en-US fields address the empty Review Notes and What's New fields observed for version 1.1 build 34 on October 17, 2026. They have not been uploaded.

- `review-notes.txt` describes the build 1.1 (77) flow, signing in with the App Review password route (`/cloud/device` → **App Review sign-in**), not Google. Before pasting it into App Store Connect, the release owner confirms the password in App Review Information matches the 1Password item **Agent Relay — Apple App Review demo** (the item the production hash comes from), and that the `review-demo` machine and agent are online in the App Review workspace. Keep credentials in ASC's dedicated fields, outside the repository.
- `whats-new.txt` describes the verified account/support/license additions. Confirm the text against the final binary and update it if safety changes require a replacement build.

Provider logos remain unchanged. Asset-rights evidence, iPad screenshots, device testing and the safety work remain required. Publishing these fields is a separate step after approval; this directory contains no upload automation.
