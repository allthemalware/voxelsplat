use std::process::Command;

fn cli(arg: &str) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_voxelsplat-cli"))
        .arg(arg)
        .output()
        .unwrap()
}

#[test]
fn version_flags_print_the_version() {
    for flag in ["--version", "-V"] {
        let out = cli(flag);
        assert!(out.status.success(), "{flag}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            format!("voxelsplat-cli {}\n", env!("CARGO_PKG_VERSION"))
        );
    }
}

#[test]
fn help_prints_usage_on_stdout() {
    for arg in ["--help", "-h", "help"] {
        let out = cli(arg);
        assert!(out.status.success(), "{arg}");
        assert!(String::from_utf8_lossy(&out.stdout).starts_with("usage:"));
    }
}
