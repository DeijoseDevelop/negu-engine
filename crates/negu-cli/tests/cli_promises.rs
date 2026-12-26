use std::fs;
use std::process::Command;

#[test]
fn cli_run_drains_pending_promise_microtasks_before_exit() {
    let dir = std::env::temp_dir().join(format!("negu-cli-jobs-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let script = dir.join("promise.js");
    fs::write(&script, "Promise.resolve(42).then(v => print(v));\n").unwrap();

    let bin = env!("CARGO_BIN_EXE_negu");
    let out = Command::new(bin).arg("run").arg(&script).output().unwrap();
    let _ = fs::remove_dir_all(&dir);

    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), "42\n");
}
