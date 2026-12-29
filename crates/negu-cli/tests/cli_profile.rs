use std::fs;
use std::process::Command;

#[test]
fn cli_profile_json_emits_schema_v2_with_backcompat_fields() {
    let bin = env!("CARGO_BIN_EXE_negu");
    let tmp = std::env::temp_dir().join(format!("negu_cli_prof_{}", std::process::id()));
    fs::create_dir_all(&tmp).expect("mkdir");
    let script = tmp.join("work.js");
    let out_json = tmp.join("profile.json");
    fs::write(
        &script,
        "function acc(n) { var s = 0; for (var i = 0; i < n; i++) { s += i; } return s; }\nprint(acc(200));\n",
    )
    .expect("write script");

    let status = Command::new(bin)
        .args([
            "run",
            script.to_str().unwrap(),
            "--tier",
            "t1",
            "--profile-json",
            out_json.to_str().unwrap(),
        ])
        .status()
        .expect("run negu");
    assert!(status.success());

    let raw = fs::read_to_string(&out_json).expect("read profile");
    for needle in [
        "\"schema_version\": 2",
        "\"heap\":",
        "\"gc_cycles\":",
        "\"samples\":",
        "\"pc_samples\":",
        "\"sampling\":",
        "\"sample_kind\":\"instruction_counter\"",
        "\"timing_kind\":\"monotonic_wall_ms\"",
        "\"memory_profile\":",
        "\"pressure_ratio_pct\":",
        "\"total_gc_pause_us\":",
        "\"categories\":",
        "\"tier1\":",
        "\"gen_line\":",
    ] {
        assert!(raw.contains(needle), "falta {needle} en:\n{raw}");
    }

    assert!(
        !raw.contains("\"instructions_executed\":0,"),
        "instructions_executed no debe resetearse a 0 tras poll_jobs vacío:\n{raw}"
    );

    #[cfg(feature = "full")]
    {
        let map_file = tmp.join("work.map");
        let mapped_json = tmp.join("profile_mapped.json");
        fs::write(
            &map_file,
            r#"{"version":3,"sources":["orig.ts"],"names":["acc"],"mappings":"AAAAA;AACA"}"#,
        )
        .expect("write map");
        let st2 = Command::new(bin)
            .args([
                "run",
                script.to_str().unwrap(),
                "--source-map",
                map_file.to_str().unwrap(),
                "--profile-json",
                mapped_json.to_str().unwrap(),
            ])
            .status()
            .expect("run negu mapped");
        assert!(st2.success());
        let raw2 = fs::read_to_string(&mapped_json).expect("read mapped");
        assert!(raw2.contains("\"orig_source\":\"orig.ts\""), "{raw2}");
    }

    let _ = fs::remove_dir_all(&tmp);
}
