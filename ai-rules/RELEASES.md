# Releases

Read this file before you change a version, a tag, or the release workflow.

## Contract

- The repository is public. The code license is MIT.
- v1 ships **Windows x64 and Linux x64** only.
- Windows artifact: NSIS installer. Linux artifacts: `.deb` and `.AppImage`.
- macOS is deferred until Apple Developer signing and notarization are funded.
- Windows builds are **unsigned** in v1. SmartScreen shows "Unknown publisher".
  The release notes and README must say this.
- WebView2 is preinstalled on current Windows 10 and Windows 11. The NSIS
  installer does not bundle it.
- v1 has **no auto-update**. Do not add updater keys or `latest.json`.
- GitHub Releases is the only distribution channel.
- A release starts from a tag on `main`. A release never starts from a branch.
- The tag version and `package.json` version must match. `src-tauri/tauri.conf.json`
  reads the version from `../package.json`.
- The workflow creates a draft. A human approves the publish job after the
  checksums and artifacts look correct. After publish, the release is immutable.
- Do not move a published tag. Ship a patch release.

## Version bump

Run these commands from the main checkout:

```bash
git switch main
git pull --ff-only
node scripts/version.mjs 0.2.0
cargo check --workspace
pnpm install --lockfile-only
git add package.json ui/package.json Cargo.toml Cargo.lock
git commit -m "chore(release): v0.2.0"
git push origin main
```

`scripts/version.mjs` updates `package.json`, `ui/package.json`, and the
`[workspace.package]` version in `Cargo.toml`. `cargo check` refreshes
`Cargo.lock`.

## Manual CI jobs before a release

The slow CI jobs have no schedule (D-119). Run them on the release commit of
`main`, before you tag, and wait for each one to pass:

```bash
gh workflow run mutants.yml      # cargo-mutants on swap-core and the scheduler
gh workflow run assurance.yml    # Miri --all, all Kani harnesses, fuzzing, Loom
gh workflow run formal.yml       # TLA+ deep models, Apalache wider roster, Verus
gh workflow run endgame.yml      # the full endgame matrix (sizes up to 40)
gh workflow run audit.yml        # cargo audit of the dependency tree
gh run list --limit 10
```

A failed job blocks the release. Fix it on `main` and run the job again.

## Release

```bash
git switch main
git pull --ff-only
test -z "$(git status --porcelain)"
git tag -s v0.2.0 -m "v0.2.0"
git push origin v0.2.0
gh run list --workflow=release.yml --limit 1
```

Open the run. The `prepare` job creates a draft. The Windows and Linux jobs
upload assets. `finalize` adds `SHA256SUMS`. The `publish` job waits for the
`release` environment approval.

Before you approve, download the draft and install it on a clean machine:

```bash
gh release download v0.2.0 --dir /tmp/msw-v0.2.0
(cd /tmp/msw-v0.2.0 && sha256sum -c SHA256SUMS)
```

Windows: run the NSIS installer. SmartScreen warns. Continue only for a
trusted build. Linux: install the `.deb` and run the AppImage. Check that the
window opens and the health check works.

Then approve the `release` environment.

## Verify

```bash
gh release view v0.2.0 --json isDraft,isPrerelease,assets
gh release download v0.2.0 --pattern SHA256SUMS --dir /tmp/msw-release
(cd /tmp/msw-release && sha256sum -c SHA256SUMS)
gh attestation verify ./Monsquaz\ Swap_0.2.0_x64-setup.exe --repo RAMPKORV/monsquaz-swap
```

## Failure

- If the draft fails, fix the cause and re-run the workflow.
- Delete a draft and its tag only when the release was never published:

```bash
gh release delete v0.2.0 --yes --cleanup-tag
git tag -d v0.2.0
```

- If the release is published, do not delete it. Create `v0.2.1`.
- Do not use `--clobber` on a published release.
- A re-run may replace assets in a draft.

## Signing status

| Platform | v1 status | User effect |
|---|---|---|
| Windows | Unsigned | SmartScreen warning; Smart App Control can block the app. |
| Linux | SHA-256 checksums + GitHub attestations | No OS prompt. The user verifies the sum or attestation. |
| macOS | Not shipped | Not applicable. |

The owner chose "never sign" for v1. If this changes, use SignPath Foundation
(free for eligible OSS) or a Certum Open Source certificate. A signed Windows
build needs a two-pass flow: sign the app and sidecar, bundle, then sign the
installer. Do not add signing secrets to pull request jobs.

## Windows runtime and smoke

Windows 10 and Windows 11 include the WebView2 Evergreen runtime. The NSIS
installer does not bundle WebView2 and does not download it. The app does not
start on a machine without WebView2. Record the runtime version in the release
issue when a user reports a start failure.

The Windows CI job runs `scripts/app-smoke.ps1`. The script starts
`tauri-driver` with the msedgedriver that matches the installed WebView2
version. It uses the same steps as the Linux smoke in `scripts/app-smoke.mjs`:
first launch, every view, the sidebar while the page scrolls, the bot dialog,
the setup gate on a clean profile, and a restart. The native file-dialog check
is skipped on Windows because WebView2 has no window automation. The run prints
`skipped: native dialog check (no window automation on Windows)` and asserts
every other step. CI runs this smoke in the Tauri smoke job and in the release
`windows-smoke` job, which `build-windows` needs.

## Updater

The updater is off in v1. Do not set `createUpdaterArtifacts`, do not add
`latest.json`, and do not create a Tauri signing key yet.

When it is enabled later:

1. Generate one Tauri updater key pair. Back it up offline. Losing it locks
   installed users out of future updates.
2. Put the public key in `tauri.conf.json`.
3. Store the private key and password in the `release` environment.
4. Set `createUpdaterArtifacts: true` and `requireSignedVersion: true`.
5. Publish one manual updater-capable release first.
6. Generate `latest.json` once in `finalize`, not in each matrix job.
7. Test update and restart on Windows and the Linux AppImage.

The Tauri updater signature is not a Windows Authenticode or Apple Developer
signature. It proves update payload integrity, not publisher identity.

## Sidecar

The installer ships a static `openmpt123` as a Tauri sidecar (D-091). Tauri
bundles the file from `bundle.externalBin` in `src-tauri/tauri.conf.json`.
The app uses this copy before PATH, so a clean install can preview modules and
run the A/B audio check.

`scripts/openmpt-sidecar.sh` builds the sidecar. It downloads the pinned
libopenmpt and libsndfile source tarballs, checks their SHA-256, builds both
statically, and writes `src-tauri/binaries/openmpt123-<target-triple>`. The
release workflow runs it for each target before `tauri build`, caches
`target/openmpt-sidecar`, and verifies that the binary is inside the installer.
The release notes record the openmpt123 version.

Change the pinned version in that script only. Then run the script once, run
`scripts/ui-fixtures.sh` (the review fixtures show the bundled version), and
commit both. On Linux the build needs `build-essential autoconf automake
libtool pkg-config`. On Windows the job uses the MSYS2 MINGW64 toolchain
(`mingw-w64-x86_64-toolchain`, `autoconf`, `automake`, `libtool`, `pkgconf`).

The binary is not committed. `src-tauri/binaries/` is ignored. A developer who
runs `pnpm tauri build` must run the script first; `pnpm tauri dev` and
`--no-bundle` builds use the copy next to the app or PATH.

If `openmpt123` is absent anyway, the bot still starts. Module delivery works,
the A/B audio check is recorded as unverified, and Settings and mission control
show what is lost. The reveal preview panel asks the host to install it.

## Required checks before publish

- [ ] `ci-gate` is green on `main`.
- [ ] The manual jobs in "Manual CI jobs before a release" passed on the
      release commit.
- [ ] Tag is on `main`; version matches `package.json`.
- [ ] Windows NSIS and Linux `.deb`/`.AppImage` are in the draft.
- [ ] `SHA256SUMS` is present and verifies.
- [ ] The installed-app smoke passes on a clean Windows 11 and a clean
      Ubuntu 22.04 or 24.04 profile, with the installer from the draft
      (MSW-177, MSW-180). Record each step in the release issue:
  - [ ] The first launch shows the first-run guidance, with no error.
  - [ ] Connect the bot opens the Discord Developer Portal in the browser.
  - [ ] A test event can be created with the defaults.
  - [ ] Upload the starter pack opens a file picker, and the pack loads.
  - [ ] Export reveal ZIP opens a save dialog and writes the file.
  - [ ] Choose a backup folder opens a folder picker.
  - [ ] A restart keeps the event and shows no error.
- [ ] `scripts/app-smoke.sh` passes on Linux. It drives the built app with
      tauri-driver from empty data folders: the first launch, every view, the
      sidebar while the page scrolls, the bot dialog, the setup gate, the
      native file dialogs, and a restart. CI runs it in the Tauri smoke job.
- [ ] `scripts/app-smoke.ps1` passes on Windows in CI. It runs the same
      `scripts/app-smoke.mjs` steps with the msedgedriver that matches the
      installed WebView2. It asserts every step except the native file-dialog
      check, which says that it is skipped. The CI artifact
      `app-smoke-windows` keeps the screenshots. No manual Windows smoke is
      needed after that, but keep the checks above for the installer.
- [ ] `node --test scripts/tests/` passes; it includes the check that every
      native call in the UI has a Tauri capability.
- [ ] The health check returns `ok`.
- [ ] The README still says Windows is unsigned.
- [ ] No secrets or updater keys are in the repository.

## Release notes

The release notes state whether the owner ran one real event with the
community on this version. That event is the comprehension test for the
product. It is a note, not a gate (D-119); an agent cannot do it.
