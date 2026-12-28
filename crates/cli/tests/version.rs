use std::process::Command;

#[test]
fn version_flag_prints_name_and_version() {
    let output = Command::new(env!("CARGO_BIN_EXE_mcb"))
        .arg("--version")
        .output()
        .expect("failed to run mcb");

    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("mcb {}\n", env!("CARGO_PKG_VERSION"))
    );
}
