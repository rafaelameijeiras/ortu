# Build & Release

## Local build

```bash
cd experiments/rune-popup
cargo build --release
```

The binary is `target/release/ortu` (`ortu.exe` on Windows). It is self-contained: no
installer, no runtime to install. Each platform is built on its own OS, locally or in CI.

The release profile is tuned for a small, fast binary (`lto`, one codegen unit,
`panic = "abort"`, `strip`).

## CI

| Workflow | When | What |
|----------|------|------|
| `CI` | pushes and pull requests to `main` | Tests the core and the app on Linux |
| `native build` | pushes to `main` that touch the app or the core, or by hand | Tests and builds Linux, Windows and macOS, and attaches the binaries to a release |

On a push, `native build` replaces the files of the rolling **`native`** release, which is
where `install.sh` and `install.ps1` download from. By hand, give it a `release_tag` to
attach the files to that tag instead (it is created if missing), or clear it to keep them
only as workflow artifacts.

GitHub often has no free arm64 macOS runner and cancels that one job from the queue. The
other platforms still publish. Retry only that job with `gh run rerun <run-id> --failed`.

## Publishing a version

1. Bump `version` in `experiments/rune-popup/Cargo.toml` (and the matching entry in
   `Cargo.lock`).
2. In [../CHANGELOG.md](../CHANGELOG.md), turn `Unreleased` into the new version with its
   date.
3. Commit as `chore: release native vX.Y.Z` and push to `main`. That updates the `native`
   release.
4. Run the `native build` workflow by hand with `release_tag` set to `vX.Y.Z`.

Releases are marked pre-release. Ortu follows [Semantic Versioning](https://semver.org).

## Install scripts

`install.sh` (Linux x86_64, macOS Apple silicon) and `install.ps1` (Windows) download the
binary from the `native` release. On Linux, `install.sh` also writes the menu entry
(`ortu --main`) and downloads the icon from `assets/`.
