# Native migration — Music Island Local

Upstream snapshot: e237e920f1004dd68fbabe0cf4f59b7170755e84 (release tag v1.9.0; checked-in nova-app Cargo version 1.8.7). The upstream native code is preserved, alongside the existing community source directories. These Electron extensions are NOT wired into the Rust runtime yet. This branch validates the upstream build only; it is not a distributable community release. The working Electron integration is on integration/upstream-electron-1.7.

## Required migration before publishing
- Local music: port file selection and allowlisted media serving, playback state, playlist persistence and prayer pause to the Rust services/router and WebView bridge; preserve explicit file selection.
- Productivity Hub: port the command center, magic drop, smart modes, live activities, phone connect and allowlisted automations. Preserve local consent, pairing limits, lifecycle and shutdown, and no arbitrary shell execution.
- Isolate product name, icons, app data, startup registry, single-instance identity, WebView data and update feed from the official app; do not use the upstream installer on this fork.
- Validate the Rust IPC contract, Windows runtime, media playback and pairing on a real PC/phone before release.

The old Electron modules are retained as implementation references, not loaded into the new app.

## Experimental local music port
Native file/folder selection, persistent library, search, shuffle, repeat, volume and prayer pause are connected to the island. The media resource is restricted to library IDs, with a 32 MiB per-track ceiling; the file picker currently adds one file at a time. Playback and seeking need manual Windows testing. Native profile, startup identity, WebView profile and official updater are separated. Hub still needs porting. Do not distribute as a stable release.

## Native Hub preview
Ports command search (including safe calculator), folder index, Magic Drop, modes with recovery journal, activities, download snapshots and allowlisted rules. Phone Connect is disabled until its LAN transport is ported and tested. GUI testing remains required.
