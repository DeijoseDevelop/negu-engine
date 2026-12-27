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

#[test]
fn cli_run_completes_5000_promise_burst_fifo_and_respects_max_jobs() {
    let dir = std::env::temp_dir().join(format!("negu-cli-burst-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let script = dir.join("burst.js");
    fs::write(
        &script,
        r#"
var orderOk = true;
var count = 0;
for (var i = 0; i < 5000; i++) {
    (function(expected) {
        Promise.resolve().then(function() {
            if (count !== expected) orderOk = false;
            count++;
        });
    })(i);
}
Promise.resolve().then(function() { print(count, orderOk); });
print("top");
"#,
    )
    .unwrap();

    let bin = env!("CARGO_BIN_EXE_negu");
    let ok = Command::new(bin).arg("run").arg(&script).output().unwrap();
    assert!(
        ok.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&ok.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&ok.stdout), "top\n5000 true\n");

    let limited = Command::new(bin)
        .args(["run"])
        .arg(&script)
        .args(["--max-jobs", "4096"])
        .output()
        .unwrap();
    let _ = fs::remove_dir_all(&dir);
    assert!(!limited.status.success());
    assert!(
        String::from_utf8_lossy(&limited.stderr).contains("Cola de trabajos llena"),
        "stderr: {}",
        String::from_utf8_lossy(&limited.stderr)
    );
}
