# Development

How to build Ortu and work on it.

## Prerequisites

- A stable [Rust toolchain](https://www.rust-lang.org/tools/install). Nothing else is needed to build.
- Linux on Wayland, at runtime: `wtype`, which sends the paste and copy shortcuts.

## Get the code and build

```bash
git clone https://github.com/rafaelameijeiras/ortu-rune.git
cd ortu-rune
cargo build --release     # target/release/ortu
```

Run it with `./target/release/ortu`. Pass a directory to use another data folder, which
keeps your real history out of the way:

```bash
./target/release/ortu /tmp/ortu-dev
```

## Project layout

Run Cargo from the repository root. Both packages share `Cargo.lock`, `.cargo/config.toml` and `target/`. Use `cargo run -p ortu-app` to launch the `ortu` binary.

```
crates/ortu-core/        the shared core: database, capture, encryption
crates/ortu-app/         the app (the `ortu` binary)
assets/                  logo and icons the app and the installer use
docs/                    these guides
scripts/                 helper scripts (CopyQ export, backup opener)
install.sh, install.ps1  installers for Linux and macOS, and Windows
```

See [Architecture](ARCHITECTURE.md) for what each part does.

## Tests

```bash
cargo test --workspace --locked
```

The app's tests run the real windows without a display, and use a database of their own
in a temporary folder. They never press a key that copies or pastes, so they do not touch
your clipboard.

## Conventions

- Rust: `cargo fmt` and `cargo clippy` before a commit.
- Commits follow [Conventional Commits](https://www.conventionalcommits.org).
- A change that adds or changes a command, option or message updates the help text
  (`help.rs`) and the docs.
- Behavior changes come with a test that fails without them.
