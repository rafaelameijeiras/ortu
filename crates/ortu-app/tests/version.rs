use std::process::Command;

#[test]
fn version_flags_print_the_package_version_without_opening_a_database() {
    let dir = tempfile::tempdir().unwrap();
    for flag in ["--version", "-V"] {
        let output = Command::new(env!("CARGO_BIN_EXE_ortu"))
            .arg(flag)
            .current_dir(dir.path())
            .env("HOME", dir.path())
            .env("APPDATA", dir.path())
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(
            String::from_utf8(output.stdout).unwrap().trim(),
            concat!("Ortu v", env!("CARGO_PKG_VERSION"))
        );
        assert!(output.stderr.is_empty());
        assert_eq!(dir.path().read_dir().unwrap().count(), 0);
    }
}
