# Config file for Ortu native (feat/config-file)
Objective: ~/.config/ortu/config.toml fixes settings and every key; --default-conf prints the commented example. Branch feat/config-file, runner: `cargo test -p ortu-app` from the workspace root.

## Specs
S1 "poder configurar todo": every shortcut (global ones and every popup / main-window key) is configurable.
S2 The file always wins; what it fixes shows locked in Settings ("set in config.toml").
S3 Read once at startup; invalid values / unknown keys warn on stderr and are ignored.
S4 "la ayuda y los comentarios en ingles": help text and code comments in English.
S5 "en la docu siempre un conf de ejemplo con todos los valores que acepte comentados"; the binary generates it with --default-conf (single source, test keeps docs in sync).

## Tasks
T1 S1 inline: keymap table (keymap.rs) + browse::action/main_action use it + help shows real keys.
T2 S2,S3 inline: config.rs (toml), overrides, locking in Settings.
T3 S5 inline: --default-conf, docs/CONFIGURATION.md, README, CHANGELOG.

## Log
L1 (user) "no pero quiero poder cambiar tambien los que vienen a fuego como de cmd+, +. o abrir preview quiero poder configurar todo"
L2 (user) "vale todas estas y las de shortcut keys no que tenga todas ?" -> include Esc, Enter, paging, zoom too.
L3 (user) "la ayuda y los comentarios en ingles"
Scope note: the name fields of the group manager, the editor and the settings window keep their text-editing Esc/Enter.
