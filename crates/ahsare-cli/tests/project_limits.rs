//! Exercise the maintenance benchmark on the GitHub-hosted Linux development
//! job. The only programs run here are fixed templates from this repository.
#[test]
fn shared_project_limits_on_github_linux() {
    if !cfg!(target_os = "linux")
        || std::env::var("GITHUB_ACTIONS").as_deref() != Ok("true")
        || std::env::var("GITHUB_WORKFLOW").as_deref() != Ok("Dev")
    {
        return;
    }
    let status = std::process::Command::new("python3")
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
        .args([
            "-B",
            "bench/edit/maintenance_verify.py",
            env!("CARGO_BIN_EXE_ahsare"),
        ])
        .status()
        .unwrap();
    assert!(status.success());
}
