# Building and releasing Teff

Two GitHub Actions workflows build the desktop application:

- `.github/workflows/ci.yml` runs Rust and frontend checks. It also builds
  Linux and macOS bundles without publishing them on every pull request,
  push to `main`, and manual run.
- `.github/workflows/release.yml` builds the installer bundles and publishes
  a GitHub Release when a `v*` tag is pushed.

The workflows pin the Rust toolchain (`1.99.1`), Node.js (`24.22.3`), pnpm
(`12.9.0`), and every GitHub Action to a commit.

## Continuous integration

Pull requests and pushes to `main` run three job groups:

| Job | Checks |
|---|---|
| Rust checks | `cargo fmt --check`, `cargo clippy -- -D warnings`, workspace tests, workspace build, and `teff check --strict` |
| Frontend checks | `pnpm install --frozen-lockfile`, `pnpm typecheck`, `pnpm test`, and `pnpm build` |
| Desktop bundle | Linux `.deb`, `.rpm`, and `.AppImage` on Ubuntu 22.04; universal macOS `.dmg` on macOS 15 |

The bundle job uploads temporary workflow artifacts for 7 days. It does not
publish a release. CI uses ad hoc signing on macOS. Both workflows mount the
DMG and check the app signature and the Intel and Apple Silicon architectures.

## Browser demo

For `main` in `nilp0inter/teff`, CI publishes the [browser demo](https://nilp0inter.github.io/teff/)
to GitHub Pages after the frontend checks pass. Pull requests do not deploy.
The repository uses **Settings → Pages → Source → GitHub Actions**.

The frontend job runs `pnpm build --base=./` so assets load under `/teff/`.
Only `crates/teff-desktop/ui/dist` goes to Pages. Desktop builds use the
default Vite base path.

## Release artifacts

A release tag builds and publishes:

- Linux x86_64: `.deb`, `.rpm`, and `.AppImage`
- macOS universal (Apple Silicon and Intel): `.dmg`
- `SHA256SUMS` for every uploaded installer

Linux builds run on Ubuntu 22.04 so the binaries use an older glibc baseline.
macOS builds install both `aarch64-apple-darwin` and `x86_64-apple-darwin`
and use the `universal-apple-darwin` target.

## Publishing a release

The release version must match in three files:

1. `Cargo.toml` under `[workspace.package]` (`version`).
2. `crates/teff-desktop/tauri.conf.json` (`version`).
3. `crates/teff-desktop/ui/package.json` (`version`).

Update all three, commit the change, create a signed tag, and push it:

```bash
git tag -s v0.1.0 -m "Teff v0.1.0"
git push origin v0.1.0
```

The workflow rejects a tag that does not match all three versions. Tags with
a hyphenated prerelease suffix, such as `v0.2.0-rc.1`, publish as a GitHub
prerelease.

## macOS signing and notarization

Public macOS releases should be signed with a Developer ID Application
certificate and notarized. Add these repository secrets under
**Settings → Secrets and variables → Actions**:

| Secret | Purpose |
|---|---|
| `APPLE_CERTIFICATE` | Base64-encoded Developer ID Application `.p12` certificate |
| `APPLE_CERTIFICATE_PASSWORD` | Password for the `.p12` file |
| `APPLE_SIGNING_IDENTITY` | Certificate identity, e.g. `Developer ID Application: Name (TEAMID)` |
| `APPLE_ID` | Apple ID for notarization |
| `APPLE_PASSWORD` | App-specific password for that Apple ID |
| `APPLE_TEAM_ID` | Apple Developer team ID |

If `APPLE_CERTIFICATE` is absent, Tauri uses an ad hoc signature (`-`).
This signature does not identify the developer. Apple does not notarize this
build. Gatekeeper can block the first launch. The release notes link to
[Apple’s instructions](https://support.apple.com/guide/mac-help/mh40616/mac).
If `APPLE_CERTIFICATE` is present, the workflow requires all five companion secrets.

Linux builds need no repository secrets. The workflow uses the automatic
`GITHUB_TOKEN` with `contents: write` only in the `publish` job.

## Reproducing a bundle locally

Inside the Nix devshell, from the repository root:

```bash
cd crates/teff-desktop/ui
pnpm install --frozen-lockfile
cd ..
ui/node_modules/.bin/tauri build --ci --bundles deb,rpm,appimage
```

On macOS, with both targets installed:

```bash
rustup target add aarch64-apple-darwin x86_64-apple-darwin
cd crates/teff-desktop
ui/node_modules/.bin/tauri build --ci --target universal-apple-darwin --bundles dmg
```

The Linux bundle outputs are under `target/release/bundle/`; the universal
macOS bundle is under `target/universal-apple-darwin/release/bundle/`.
