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

### Change the database schema

Keep the public API on `ClipboardDB`. Its implementation is split across
`crates/ortu-core/src/db/`. For a schema change:

1. Build the previous schema directly in a temporary directory in `migration_tests.rs`.
   Opening it through the current app before seeding it would hide upgrade failures.
2. Add the upgrade to `schema.rs` on the primary connection. Keep it safe to run
   again. Transfer connections must not create tables or rerun migrations.
3. Check both the first open and a reopen, including memberships and edits made
   after the upgrade. Run `cargo test --locked -p ortu-core --lib migration_tests`.

When changing restore logic, keep the transaction in `transfer.rs`. Pass its
connection to helpers instead of locking the database again.

### Change a main window action

Keep shared dialog widgets in `crates/ortu-app/src/` and their main window
callbacks in `main_window/`. For example, `transfer.rs` draws the backup dialog;
`main_window/transfers.rs` handles chooser results, starts workers and applies
completion events. `main_window/render.rs` places the dialog over the history.

Exercise the whole interaction in `main_window/tests.rs` with the headless
`Windows` harness. Run `cargo test --locked -p ortu-app --bin ortu main_window::tests`.

## Tests

```bash
cargo test --workspace --locked
```

The app's tests run the real windows without a display, and use a database of their own
in a temporary folder. They never press a key that copies or pastes, so they do not touch
your clipboard.

### Large backups

Run the two opt-in tests from the workspace root. They use temporary on-disk databases,
not your clipboard. The fixture has short text, two overlapping groups, ungrouped
entries and one PNG reused under different labels in 1% of entries. Each test exports
plain JSON, replaces an empty database, then merges the same file into it.

```sh
cargo test --locked --release -p ortu-core --lib large_history_export_round_trips -- --ignored --nocapture --test-threads=1
```

For peak memory, use the test executable printed by Cargo instead of timing Cargo
itself. Run each size in a separate process, for example on macOS:

```sh
/usr/bin/time -l "$TEST_BIN" --ignored --nocapture large_history_export_round_trips_100k
```

Median of three runs on the same Apple silicon Mac. Baseline: `f3fdc28` with
only the benchmark added. Peak RSS covers the whole process including setup.
These measure storage operations, not UI responsiveness or password derivation.

| Entries | Build | Export | Replace | Merge | Peak RSS |
| ---: | --- | ---: | ---: | ---: | ---: |
| 10,000 | RC2 | 21 ms | 131 ms | 3,313 ms | 33.9 MiB |
| 10,000 | Bounded lookup | 15 ms | 131 ms | 45 ms | 30.8 MiB |
| 100,000 | RC2 | SQLite parameter limit | — | — | — |
| 100,000 | Bounded lookup | 92 ms | 1,334 ms | 764 ms | 205.8 MiB |

### Transfer responsiveness

Run `cargo test --locked -p ortu-app --bin ortu transfer_` to exercise the headless
window. One test deliberately blocks a worker, processes a UI event, tries a second
submission and a close request, then releases the worker. The other forces a write
error and retries. The core test `transfer_connection_keeps_ui_reads_live_and_hides_uncommitted_changes`
also checks that the UI can still read the previous history during a write transaction.

## Conventions

- Rust: `cargo fmt` and `cargo clippy` before a commit.
- Commits follow [Conventional Commits](https://www.conventionalcommits.org).
- A change that adds or changes a command, option or message updates the help text
  (`help.rs`) and the docs.
- Behavior changes come with a test that fails without them.
