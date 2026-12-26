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
    for script in [
        "bench/edit/maintenance_verify.py",
        "bench/edit/maintenance_replay.py",
        "bench/edit/request_edges.py",
        "bench/edit/request_replay.py",
        "bench/edit/local_matrix.py",
        "bench/edit/local_edits.py",
        "bench/edit/ai_config_trial.py",
        "bench/edit/local_replay.py",
    ] {
        let status = std::process::Command::new("python3")
            .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
            .args(["-B", script, env!("CARGO_BIN_EXE_ahsare")])
            .status()
            .unwrap();
        assert!(status.success(), "{script}");
    }
}

#[cfg(unix)]
#[test]
fn ahsare_ai_examples() {
    let status = std::process::Command::new("bash")
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
        .args(["scripts/check_ai_examples.sh", env!("CARGO_BIN_EXE_ahsare")])
        .status()
        .unwrap();
    assert!(status.success());
}
