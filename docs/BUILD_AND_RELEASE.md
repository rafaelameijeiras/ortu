# Build & Release

## Local build

```bash
cargo build --release --locked
```

The binary is `target/release/ortu` (`ortu.exe` on Windows). It is self-contained: no
installer, no runtime to install. Each platform is built on its own OS, locally or in CI.

The release profile is tuned for a small, fast binary (`lto`, one codegen unit, `strip`).

## CI

| Workflow | When | What |
|----------|------|------|
| `CI` | pushes and pull requests to `main` | Tests the core and the app on Linux |
| `native build` | pushes to `main` that touch the app or the core, or by hand | Tests and builds Linux, Windows and macOS, and attaches the binaries to a release |

Changes to the root `Cargo.toml`, `Cargo.lock`, `.cargo/` or [native.yml](../.github/workflows/native.yml) on `main` also trigger a build.
Pushes update only the rolling `native` release. Pushing a tag does **not** start a build.

GitHub often has no free arm64 macOS runner and cancels that one job from the queue. The
other platforms can still publish to `native` and prereleases. A new stable release
requires all three binaries. If a build is missing, rerun the workflow for the same
commit and verify the assets before announcing the release.

## Publishing a version

The workflow sets GitHub's prerelease flag **when creating a release**. GitHub does
not infer it from the tag. Choose `release_tag` before running the workflow:

| `release_tag` | Result |
| --- | --- |
| `v2.7.0` | Stable. Use `vMAJOR.MINOR.PATCH` with no leading zeros. Optional `+build.1` metadata is still stable. |
| `v2.7.0-alpha.1`, `v2.7.0-beta.1`, `v2.7.0-rc.1` | Versioned prerelease. Other nonstandard tags also default to prerelease. |
| `native` (default) | Rolling prerelease, excluded from `ORTU_VERSION=prerelease`. |
| Empty | Workflow artifacts only. No release. |

### Release checklist for maintainers and agents

1. Confirm the requested version and channel. For a new release, check that the tag
   and release are unused. **Do not pre-create the release.** Rerunning against an
   existing release replaces matching binaries but preserves its classification.
2. Set `version` in `crates/ortu-app/Cargo.toml` and the matching root `Cargo.lock`
   entry **without** the `v` prefix. Date the new section in [CHANGELOG.md](../CHANGELOG.md).
3. Test, commit as `chore: release native vX.Y.Z` (include any prerelease suffix),
   and push to `main` with approval. Verify the intended commit is on `main`.
4. With publication approval, use **Actions → native build → Run workflow** on `main`
   or run the following from the repository root. Replace the example tag first:

   ```sh
   tag=v2.7.0-rc.1
   gh workflow run native.yml --ref main -f release_tag="$tag"
   gh run list --workflow native.yml --event workflow_dispatch --limit 5
   ```

5. Match the run to the commit, then substitute its ID for `RUN_ID`:

   ```sh
   gh run watch RUN_ID --exit-status
   gh release view "$tag" --json tagName,isPrerelease,assets,url
   ```

   Verify the flag against the table and check all three binaries (Linux x86_64,
   macOS arm64, Windows x86_64). Report missing assets even if the run succeeded.
   For a new latest stable release, also check `gh release view --json tagName`.

## Install scripts

`install.sh` (Linux x86_64, macOS Apple silicon) and `install.ps1` (Windows) download the
latest stable binary by default. See [Choose a version](INSTALL_NATIVE.md#choose-a-version)
for `ORTU_VERSION` overrides.
