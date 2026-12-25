use std::{
    path::Path,
    process::{Command, Output, Stdio},
};

use serde_json::Value;

fn frameever() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_frameever"));
    command.env(
        "FRAMEEVER_GPUI_APP_DATA_DIR",
        Path::new(env!("CARGO_TARGET_TMPDIR")).join("no-app-data"),
    );
    command
}

fn run(args: &[&str]) -> Output {
    frameever()
        .args(args)
        .output()
        .expect("failed to spawn frameever binary")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn parse_json(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|e| {
        panic!(
            "stdout was not valid JSON: {e}\n--- stdout ---\n{}\n--- stderr ---\n{}",
            stdout(output),
            stderr(output)
        )
    })
}

#[test]
fn export_refuses_network_output_before_opening_a_project() {
    for destination in ["rtmp://example.com/live", "http://example.com/output.mp4"] {
        for args in [
            vec!["export", "missing.ever", destination],
            vec!["export", "missing.ever", "--output", destination],
        ] {
            let output = run(&args);
            assert!(!output.status.success());
            assert!(stderr(&output).contains("Export output must be a local file path"));
        }
    }
}

#[test]
fn record_refuses_network_project_paths_before_selecting_a_target() {
    for destination in [
        "rtmp://example.com/live.ever",
        "http://example.com/recording.ever",
    ] {
        let output = run(&["record", "--path", destination, "--duration", "1"]);
        assert!(!output.status.success());
        assert!(stderr(&output).contains("Recording output must be a local file path"));
    }
}

#[test]
fn help_succeeds_and_lists_commands() {
    let output = run(&["--help"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let text = stdout(&output);
    for command in [
        "export",
        "export-preview",
        "project",
        "record",
        "screenshot",
        "recordings",
        "update",
        "open",
        "agents",
        "targets",
        "doctor",
        "selftest",
        "version",
        "desktop",
        "guide",
        "automations",
        "completions",
    ] {
        assert!(text.contains(command), "help missing '{command}':\n{text}");
    }
}

#[test]
fn no_args_prints_branded_intro() {
    let output = run(&[]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(stderr(&output).is_empty(), "stderr: {}", stderr(&output));
    let text = stdout(&output);
    assert!(text.contains("██████████████████"), "stdout: {text}");
    assert!(text.contains("FrameEver"), "stdout: {text}");
    assert!(!text.contains("/ ___|__ _ _ __"), "stdout: {text}");
    assert!(text.contains("frameever record start --screen <id> --detach"));
    assert!(text.contains("frameever --help"));
}

#[test]
fn no_args_json_is_parseable() {
    let output = run(&["--json"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let json = parse_json(&output);
    assert_eq!(json["name"], "frameever");
    assert!(json["commands"].is_array());
}

#[test]
fn subcommand_help_succeeds() {
    for command in [
        "export",
        "export-preview",
        "project",
        "record",
        "screenshot",
        "recordings",
        "update",
        "open",
        "agents",
        "targets",
        "doctor",
        "selftest",
        "version",
        "desktop",
        "guide",
        "automations",
        "completions",
    ] {
        let output = run(&[command, "--help"]);
        assert!(
            output.status.success(),
            "`frameever {command} --help` failed: {}",
            stderr(&output)
        );
    }
}

#[test]
fn unknown_command_fails() {
    let output = run(&["definitely-not-a-command"]);
    assert!(!output.status.success());
}

#[test]
fn version_json_is_parseable() {
    let output = run(&["version", "--format", "json"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let json = parse_json(&output);
    assert_eq!(json["name"], "frameever");
    assert!(json["version"].is_string());
    assert!(json["platform"]["os"].is_string());
    assert!(json["distribution"].is_string());
}

#[test]
fn doctor_json_is_parseable() {
    let output = run(&["doctor", "--format", "json"]);
    // doctor may report failing checks; it should still emit valid JSON and exit 0.
    let json = parse_json(&output);
    assert_eq!(json["version"]["name"], "frameever");
    assert!(json["checks"].is_array());
    assert!(json["ok"].is_boolean());
    assert!(json["permissions"].is_object());
}

#[test]
fn completions_generate_for_each_shell() {
    for shell in ["bash", "zsh", "fish", "powershell"] {
        let output = run(&["completions", shell]);
        assert!(
            output.status.success(),
            "completions for {shell} failed: {}",
            stderr(&output)
        );
        assert!(!output.stdout.is_empty(), "completions for {shell} empty");
    }
}

#[test]
fn targets_screens_json_is_parseable() {
    let output = run(&["targets", "screens", "--format", "json"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let json = parse_json(&output);
    assert!(json.is_array(), "expected a JSON array of screens");
}

#[test]
fn targets_all_json_is_parseable() {
    let output = run(&["targets", "--format", "json"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let json = parse_json(&output);
    assert!(json["screens"].is_array());
    assert!(json["windows"].is_array());
    assert!(json["cameras"].is_array());
}

#[test]
fn targets_format_before_subcommand_is_rejected() {
    // `--format` before the subcommand must not be silently ignored; clap rejects the conflict.
    let output = run(&["targets", "--format", "json", "screens"]);
    assert!(!output.status.success());
}

#[test]
fn record_requires_duration_when_non_interactive() {
    // The test harness gives the child a non-TTY stdin, so recording without --duration must error
    // rather than stop instantly on EOF.
    let output = run(&["record"]);
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("--duration") || stderr(&output).contains("interactive"),
        "stderr: {}",
        stderr(&output)
    );
}

#[test]
fn version_text_reports_distribution() {
    let output = run(&["version"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(stdout(&output).contains("distribution:"));
}

#[test]
fn desktop_status_json_is_parseable() {
    let output = run(&["desktop", "status", "--format", "json"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let json = parse_json(&output);
    assert!(json["installed"].is_boolean());
    assert!(json["onPath"].is_boolean());
    assert!(json["shimPath"].is_string());
}

#[test]
fn project_inspect_missing_fails() {
    let output = run(&[
        "project",
        "inspect",
        "/this/path/does/not/exist.ever",
        "--format",
        "json",
    ]);
    assert!(!output.status.success());
    assert!(stderr(&output).to_lowercase().contains("failed to load"));
}

#[test]
fn project_validate_missing_meta_reports_invalid() {
    let dir = tempfile::tempdir().unwrap();
    let output = run(&[
        "project",
        "validate",
        dir.path().to_str().unwrap(),
        "--format",
        "json",
    ]);
    assert!(!output.status.success());
    let json = parse_json(&output);
    assert_eq!(json["valid"], false);
    assert!(json["error"].is_string());
}

#[test]
fn project_validate_complete_project_is_valid() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("recording.ever");
    let content = project.join("content");
    std::fs::create_dir_all(&content).unwrap();
    std::fs::write(content.join("display.mp4"), b"fake").unwrap();
    write_single_segment_meta(&project);

    let output = run(&[
        "project",
        "validate",
        project.to_str().unwrap(),
        "--format",
        "json",
    ]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let json = parse_json(&output);
    assert_eq!(json["valid"], true);
    assert_eq!(json["recordingType"], "studio");
}

#[test]
fn a_project_with_an_interrupted_unused_media_cleanup_is_not_read() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("recording.ever");
    let content = project.join("content");
    std::fs::create_dir_all(&content).unwrap();
    std::fs::write(content.join("display.mp4"), b"fake").unwrap();
    write_single_segment_meta(&project);
    std::fs::write(project.join("project-config.json"), b"{}").unwrap();
    std::fs::write(project.join("unused-media-journal.json"), b"{}").unwrap();
    let path = project.to_str().unwrap();
    let output_file = dir.path().join("out.mp4");

    for args in [
        vec!["export", path, "--output", output_file.to_str().unwrap()],
        vec!["project", "inspect", path],
        vec!["project", "config", "get", path],
        vec!["project", "config", "set", path, "--settings-json", "{}"],
    ] {
        let output = run(&args);
        assert!(!output.status.success(), "{args:?} succeeded");
        assert!(
            stderr(&output).contains("Open the project in FrameEver"),
            "{args:?} stderr: {}",
            stderr(&output)
        );
    }
    assert_eq!(
        std::fs::read(project.join("project-config.json")).unwrap(),
        b"{}"
    );
    assert!(!output_file.exists());

    let output = run(&["project", "validate", path, "--format", "json"]);
    let json = parse_json(&output);
    assert_eq!(json["valid"], false);
    assert!(
        json["problems"]
            .as_array()
            .unwrap()
            .iter()
            .any(|problem| problem.as_str().unwrap().contains("clean-up")),
        "{json}"
    );
}

#[cfg(windows)]
#[test]
fn a_software_encoded_and_decoded_export_exits_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("synthetic.ever");
    let content = project.join("content");
    std::fs::create_dir_all(&content).unwrap();
    let made = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=640x360:rate=30:duration=2",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(content.join("display.mp4"))
        .output()
        .expect("ffmpeg from target/ffmpeg/bin is on PATH");
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    write_single_segment_meta(&project);
    std::fs::write(project.join("project-config.json"), b"{}").unwrap();

    for attempt in 0..8 {
        let output = dir.path().join(format!("out-{attempt}.mp4"));
        let result = run(&[
            "export",
            project.to_str().unwrap(),
            "--output",
            output.to_str().unwrap(),
            "--fps",
            "30",
            "--resolution",
            "320x180",
            "--optimize-filesize",
            "--force-ffmpeg-decoder",
        ]);
        assert_eq!(
            result.status.code(),
            Some(0),
            "attempt {attempt}: {}",
            stderr(&result)
        );
        assert!(output.is_file());
    }
}

#[test]
fn project_config_set_waits_while_the_app_cleans_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("recording.ever");
    std::fs::create_dir_all(project.join("content")).unwrap();
    std::fs::write(project.join("content").join("display.mp4"), b"fake").unwrap();
    write_single_segment_meta(&project);
    std::fs::write(project.join("project-config.json"), b"{}").unwrap();

    let cleanup = frameever_recording::project_lock::ProjectLock::acquire(&project).unwrap();
    let mut config_set = frameever()
        .args([
            "project",
            "config",
            "set",
            project.to_str().unwrap(),
            "--settings-json",
            "{}",
        ])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_secs(2));
    assert!(
        config_set.try_wait().unwrap().is_none(),
        "config set ran during the clean-up"
    );
    assert_eq!(
        std::fs::read(project.join("project-config.json")).unwrap(),
        b"{}"
    );

    drop(cleanup);
    assert!(config_set.wait().unwrap().success());
    assert_ne!(
        std::fs::read(project.join("project-config.json")).unwrap(),
        b"{}"
    );
}

#[test]
fn project_validate_detects_missing_media() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("recording.ever");
    std::fs::create_dir_all(&project).unwrap();
    write_single_segment_meta(&project);

    let output = run(&[
        "project",
        "validate",
        project.to_str().unwrap(),
        "--format",
        "json",
    ]);
    assert!(!output.status.success());
    let json = parse_json(&output);
    assert_eq!(json["valid"], false);
    let missing = json["missing"].as_array().unwrap();
    assert!(!missing.is_empty(), "expected missing media files");
}

#[test]
fn project_validate_rejects_in_progress_zero_segment_studio_project() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("recording.ever");
    std::fs::create_dir_all(&project).unwrap();
    let meta = serde_json::json!({
        "platform": "Linux",
        "pretty_name": "Broken Linux Recording",
        "segments": [],
        "status": { "status": "InProgress" }
    });
    std::fs::write(
        project.join("recording-meta.json"),
        serde_json::to_vec_pretty(&meta).unwrap(),
    )
    .unwrap();

    let output = run(&[
        "project",
        "validate",
        project.to_str().unwrap(),
        "--format",
        "json",
    ]);
    assert!(!output.status.success());
    let json = parse_json(&output);
    assert_eq!(json["valid"], false);
    assert!(json["error"].is_string());
    let problems = json["problems"].as_array().unwrap();
    assert!(
        problems.iter().any(|problem| problem
            .as_str()
            .is_some_and(|value| value.contains("no segments"))),
        "expected no-segments validation problem: {json}"
    );
}

#[test]
fn project_inspect_complete_project_succeeds() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("recording.ever");
    let content = project.join("content");
    std::fs::create_dir_all(&content).unwrap();
    std::fs::write(content.join("display.mp4"), b"fake").unwrap();
    write_single_segment_meta(&project);

    let output = run(&[
        "project",
        "inspect",
        project.to_str().unwrap(),
        "--format",
        "json",
    ]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let json = parse_json(&output);
    assert_eq!(json["meta"]["pretty_name"], "Test Project");
}

#[test]
fn record_rejects_non_positive_duration() {
    let output = run(&["record", "--duration", "0"]);
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("Duration") || stdout(&output).contains("Duration"),
        "stderr: {}",
        stderr(&output)
    );
}

#[test]
fn record_rejects_zero_fps() {
    let output = run(&["record", "--fps", "0", "--duration", "1"]);
    assert!(!output.status.success());
}

#[test]
fn record_validation_failures_emit_json_error_events() {
    for command in [
        &["record"][..],
        &["record", "start"][..],
        &["record", "start", "--detach"][..],
    ] {
        for json_flag in [&["--json"][..], &["--format", "json"][..]] {
            for (params, expected_error) in [
                (&["--duration", "0"][..], "Duration"),
                (&["--duration", "NaN"][..], "Duration"),
                (&["--duration", "inf"][..], "Duration"),
                (&["--fps", "0", "--duration", "1"][..], "--fps"),
                (&["--duration", "1"][..], "No target specified"),
            ] {
                let mut args = command.to_vec();
                args.extend_from_slice(json_flag);
                args.extend_from_slice(params);
                let output = run(&args);
                assert_eq!(output.status.code(), Some(1), "args: {args:?}");
                let json = parse_json(&output);
                assert_eq!(json["type"], "error", "args: {args:?}");
                let error = json["error"].as_str().expect("expected an error message");
                assert!(error.contains(expected_error), "args: {args:?}: {error}");
                assert!(stderr(&output).contains(error), "args: {args:?}");
            }
        }
    }
}

#[test]
fn export_rejects_settings_json_with_flags() {
    let output = run(&[
        "export",
        "/tmp/whatever.ever",
        "--settings-json",
        "{\"format\":\"Mp4\"}",
        "--fps",
        "30",
    ]);
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("cannot be combined"),
        "stderr: {}",
        stderr(&output)
    );
}

#[test]
fn export_rejects_quality_with_gif() {
    let output = run(&[
        "export",
        "/tmp/whatever.ever",
        "--format",
        "gif",
        "--quality",
        "web",
    ]);
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("only supported for"),
        "stderr: {}",
        stderr(&output)
    );
}

#[test]
fn export_rejects_bad_resolution() {
    let output = run(&[
        "export",
        "/tmp/whatever.ever",
        "--resolution",
        "not-a-resolution",
    ]);
    assert!(!output.status.success());
    assert!(
        stderr(&output).to_lowercase().contains("resolution"),
        "stderr: {}",
        stderr(&output)
    );
}

#[test]
fn export_rejects_duplicate_output() {
    let output = run(&[
        "export",
        "/tmp/whatever.ever",
        "/tmp/out1.mp4",
        "--output",
        "/tmp/out2.mp4",
    ]);
    assert!(!output.status.success());
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn export_succeeds_when_project_config_is_missing() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("recording.ever");
    write_test_media(&project.join("content/display.mp4"));
    write_single_segment_meta(&project);
    assert!(!project.join("project-config.json").exists());

    let validate = run(&[
        "project",
        "validate",
        project.to_str().unwrap(),
        "--format",
        "json",
    ]);
    assert!(validate.status.success(), "stderr: {}", stderr(&validate));
    assert_eq!(parse_json(&validate)["valid"], true);

    let output_path = dir.path().join("out.mp4");
    let export = run(&[
        "export",
        project.to_str().unwrap(),
        "--output",
        output_path.to_str().unwrap(),
        "--json",
    ]);
    assert!(
        export.status.success(),
        "export should fall back to a default config like validate/inspect/config-get do,          but failed with stderr: {}",
        stderr(&export)
    );
    assert!(
        output_path.exists(),
        "export reported success but wrote no file"
    );
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn export_succeeds_when_project_config_is_corrupted() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("recording.ever");
    write_test_media(&project.join("content/display.mp4"));
    write_single_segment_meta(&project);
    std::fs::write(project.join("project-config.json"), b"{not valid json").unwrap();

    let output_path = dir.path().join("out.mp4");
    let export = run(&[
        "export",
        project.to_str().unwrap(),
        "--output",
        output_path.to_str().unwrap(),
        "--json",
    ]);
    assert!(
        export.status.success(),
        "export should fall back to a default config on an unreadable project-config.json,          but failed with stderr: {}",
        stderr(&export)
    );
    assert!(
        output_path.exists(),
        "export reported success but wrote no file"
    );
    assert!(stderr(&export).contains("exporting with default settings"));
    assert_eq!(
        std::fs::read(project.join("project-config.json")).unwrap(),
        b"{not valid json"
    );
}

#[test]
fn targets_mics_json_is_parseable() {
    let output = run(&["targets", "mics", "--format", "json"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let json = parse_json(&output);
    assert!(json.is_array(), "expected a JSON array of mics");
}

#[test]
fn targets_all_json_includes_mics() {
    let output = run(&["targets", "--format", "json"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let json = parse_json(&output);
    assert!(json["mics"].is_array());
}

#[test]
fn recordings_list_empty_dir_is_empty_json() {
    let dir = tempfile::tempdir().unwrap();
    let output = run(&[
        "recordings",
        "list",
        "--dir",
        dir.path().to_str().unwrap(),
        "--format",
        "json",
    ]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let json = parse_json(&output);
    assert_eq!(json.as_array().map(|a| a.len()), Some(0));
}

#[test]
fn recordings_list_includes_the_custom_and_previous_folders_the_app_scans() {
    let root = tempfile::tempdir().unwrap();
    let app_data = root.path().join("app");
    let custom = root.path().join("custom");
    let previous = root.path().join("previous");
    write_named_meta(
        &app_data.join("FrameEver/Recordings/Default.ever"),
        "Default",
    );
    write_named_meta(&custom.join("Recordings/Custom.ever"), "Custom");
    write_named_meta(&previous.join("Recordings/Previous.ever"), "Previous");
    write_named_meta(&previous.join("Recordings/Older.cap"), "Older");
    write_named_meta(&previous.join("Recordings/Not a project"), "Not a project");
    write_named_meta(&previous.join("Screenshots/Shot.ever"), "Shot");
    std::fs::write(
        app_data.join("store"),
        serde_json::to_vec(&serde_json::json!({
            "general_settings": {
                "storagePath": custom,
                "previousStoragePaths": [previous]
            }
        }))
        .unwrap(),
    )
    .unwrap();

    let output = frameever()
        .args(["recordings", "list", "--format", "json"])
        .env("FRAMEEVER_GPUI_APP_DATA_DIR", &app_data)
        .env_remove("FRAMEEVER_GPUI_TAURI_STORE")
        .env_remove("FRAMEEVER_GPUI_STORAGE_DIR")
        .output()
        .unwrap();

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let mut names: Vec<String> = parse_json(&output)
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["name"].as_str().unwrap().to_string())
        .collect();
    names.sort();
    assert_eq!(names, ["Custom", "Default", "Previous"]);
}

#[test]
fn project_config_set_then_get_roundtrips() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("recording.ever");
    write_single_segment_meta(&project);

    let set = run(&[
        "project",
        "config",
        "set",
        project.to_str().unwrap(),
        "--settings-json",
        "{}",
    ]);
    assert!(set.status.success(), "stderr: {}", stderr(&set));
    assert!(project.join("project-config.json").exists());

    let get = run(&[
        "project",
        "config",
        "get",
        project.to_str().unwrap(),
        "--format",
        "json",
    ]);
    assert!(get.status.success(), "stderr: {}", stderr(&get));
    let json = parse_json(&get);
    assert!(json.is_object(), "expected a project config object");
}

#[test]
fn project_config_get_without_file_returns_default() {
    // Instant / un-edited projects have no project-config.json; `config get` should still succeed
    // with the effective default config rather than erroring.
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("recording.ever");
    write_single_segment_meta(&project);

    let output = run(&[
        "project",
        "config",
        "get",
        project.to_str().unwrap(),
        "--format",
        "json",
    ]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let json = parse_json(&output);
    assert!(json.is_object(), "expected a default project config object");
}

#[test]
fn export_missing_project_emits_json_error_event() {
    let output = run(&[
        "export",
        "/this/path/does/not/exist.ever",
        "--progress-json",
    ]);
    assert!(!output.status.success());
    // The NDJSON stream must end with a machine-readable terminal error rather than just stopping.
    // The `error` field is uniform across every JSON-emitting command (the `type` tag stays Error).
    let json = parse_json(&output);
    assert_eq!(json["type"], "Error");
    assert!(json["error"].is_string());
}

#[test]
fn export_global_json_implies_progress_stream() {
    // `--json` (global) must behave like --progress-json/--completion-json so the agent's universal
    // reflex works on export too; failure still ends with a terminal Error event.
    let output = run(&["export", "/this/path/does/not/exist.ever", "--json"]);
    assert!(!output.status.success());
    let json = parse_json(&output);
    assert_eq!(json["type"], "Error");
    assert!(json["error"].is_string());
}

#[test]
fn export_preview_missing_project_emits_json_error() {
    let output = run(&[
        "export-preview",
        "/this/path/does/not/exist.ever",
        "--frame-time",
        "0",
        "--settings-json",
        "{}",
    ]);
    assert!(!output.status.success());
    let json = parse_json(&output);
    assert!(json["error"].is_string());
}

#[test]
fn record_no_target_json_emits_error_event() {
    // --duration satisfies the non-interactive guard, so this fails on target resolution and must
    // report that failure as a JSON event on stdout.
    let output = run(&["record", "--duration", "1", "--format", "json"]);
    assert!(!output.status.success());
    let json = parse_json(&output);
    assert_eq!(json["type"], "error");
    assert!(json["error"].is_string());
}

#[test]
fn global_json_flag_works_before_subcommand() {
    // The order-insensitive global --json is the headline agent ergonomic: it must parse in front of
    // the verb and force JSON output the same as a trailing `--format json`.
    let output = run(&["--json", "version"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let json = parse_json(&output);
    assert_eq!(json["name"], "frameever");
}

#[test]
fn guide_json_is_parseable_and_self_describing() {
    let output = run(&["guide", "--json"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let json = parse_json(&output);
    assert_eq!(json["binary"], "frameever");
    assert_eq!(json["schemaVersion"], 6);
    assert!(json["commands"].is_array());
    assert!(json["env"].is_array());
    assert!(json["outputConvention"].is_object());
    let commands = serde_json::to_string(&json["commands"]).unwrap();
    for command in [
        "record start",
        "record stop",
        "export",
        "screenshot",
        "agents install",
        "agents remove",
        "agents list",
        "recordings list",
        "project validate",
        "automations list",
    ] {
        assert!(
            commands.contains(&format!("\"{command}\"")),
            "guide missing {command}"
        );
    }
    for removed in [
        "caps",
        "account",
        "organizations",
        "developers",
        "upload",
        "auth",
    ] {
        assert!(
            !commands.contains(&format!("\"{removed}")),
            "guide still lists {removed}"
        );
    }
}

#[test]
fn agent_installer_dry_run_is_machine_readable() {
    let home = tempfile::tempdir().unwrap();
    let output = frameever()
        .args([
            "agents",
            "install",
            "--target",
            "claude",
            "--dry-run",
            "--format",
            "json",
        ])
        .env("FRAMEEVER_AGENT_HOME", home.path())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let json = parse_json(&output);
    assert_eq!(json["target"], "claude");
    assert_eq!(json["dryRun"], true);
    assert_eq!(json["applied"], false);
    let changes = json["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0]["action"], "create");
    assert!(
        changes[0]["path"]
            .as_str()
            .unwrap()
            .replace('\\', "/")
            .ends_with(".claude/skills/frameever/SKILL.md")
    );
    assert!(!home.path().join(".claude").exists());
}

#[test]
fn agent_installer_installs_and_removes_one_skill_copy() {
    let home = tempfile::tempdir().unwrap();
    let skill = home.path().join(".claude/skills/frameever/SKILL.md");
    let agents = |command: &str| {
        frameever()
            .args(["agents", command, "--target", "claude", "--yes", "--json"])
            .env("FRAMEEVER_AGENT_HOME", home.path())
            .stdin(Stdio::null())
            .output()
            .unwrap()
    };
    let installed = agents("install");
    assert!(installed.status.success(), "stderr: {}", stderr(&installed));
    assert_eq!(parse_json(&installed)["applied"], true);
    assert!(
        std::fs::read_to_string(&skill)
            .unwrap()
            .starts_with("---\nname: frameever\n")
    );
    let removed = agents("remove");
    assert!(removed.status.success(), "stderr: {}", stderr(&removed));
    assert!(!skill.exists());
}

#[test]
fn agent_installer_emits_json_error_without_confirmation() {
    let home = tempfile::tempdir().unwrap();
    let installer_output = frameever()
        .args(["agents", "install", "--target", "codex", "--format", "json"])
        .env("FRAMEEVER_AGENT_HOME", home.path())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(installer_output.status.code(), Some(1));
    assert!(parse_json(&installer_output)["error"].is_string());
}

fn agents_in(home: &std::path::Path, args: &[&str]) -> std::process::Output {
    frameever()
        .arg("agents")
        .args(args)
        .env("FRAMEEVER_AGENT_HOME", home)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

#[test]
fn agent_installer_puts_an_agent_target_in_the_folder_it_reads() {
    let home = tempfile::tempdir().unwrap();
    let output = agents_in(
        home.path(),
        &["install", "--target", "codex", "--yes", "--json"],
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(parse_json(&output)["target"], "codex");
    assert!(
        home.path()
            .join(".agents/skills/frameever/SKILL.md")
            .exists()
    );
    assert!(!home.path().join(".codex").exists());
}

#[test]
fn agent_installer_rejects_an_unknown_target_and_names_the_valid_ones() {
    let home = tempfile::tempdir().unwrap();
    let output = agents_in(
        home.path(),
        &["install", "--target", "emacs", "--yes", "--format", "json"],
    );
    assert_eq!(output.status.code(), Some(1));
    let error = parse_json(&output)["error"].as_str().unwrap().to_string();
    for id in ["agents", "claude", "antigravity", "codex", "cursor"] {
        assert!(error.contains(id), "error missing {id}: {error}");
    }
    assert!(!home.path().join(".agents").exists());
}

#[test]
fn agent_installer_needs_exactly_one_of_target_and_folder() {
    let home = tempfile::tempdir().unwrap();
    let neither = agents_in(home.path(), &["install", "--yes"]);
    assert_eq!(neither.status.code(), Some(2));
    let both = agents_in(
        home.path(),
        &["install", "--target", "agents", "--folder", "x", "--yes"],
    );
    assert_eq!(both.status.code(), Some(2));
}

#[test]
fn agent_installer_remembers_a_custom_folder_and_remove_forgets_it() {
    let home = tempfile::tempdir().unwrap();
    let custom = home.path().join("work/skills");
    let custom_text = custom.to_str().unwrap();
    let installed = agents_in(
        home.path(),
        &["install", "--folder", custom_text, "--yes", "--json"],
    );
    assert!(installed.status.success(), "stderr: {}", stderr(&installed));
    assert_eq!(parse_json(&installed)["target"], "custom");
    assert!(custom.join("frameever/SKILL.md").exists());

    let listed = parse_json(&agents_in(home.path(), &["list", "--json"]));
    let folders = listed["folders"].as_array().unwrap();
    let entry = folders.iter().find(|f| f["id"] == "custom").unwrap();
    assert_eq!(entry["installed"], true);
    assert_eq!(entry["readers"].as_array().unwrap().len(), 0);

    let removed = agents_in(
        home.path(),
        &["remove", "--folder", custom_text, "--yes", "--json"],
    );
    assert!(removed.status.success(), "stderr: {}", stderr(&removed));
    assert!(!custom.join("frameever/SKILL.md").exists());
    let listed = parse_json(&agents_in(home.path(), &["list", "--json"]));
    assert!(
        listed["folders"]
            .as_array()
            .unwrap()
            .iter()
            .all(|f| f["id"] != "custom")
    );
}

#[test]
fn agent_remove_without_a_target_takes_every_copy() {
    let home = tempfile::tempdir().unwrap();
    let custom = home.path().join("work/skills");
    for args in [
        vec!["install", "--target", "agents", "--yes"],
        vec!["install", "--target", "claude", "--yes"],
        vec!["install", "--folder", custom.to_str().unwrap(), "--yes"],
    ] {
        assert!(agents_in(home.path(), &args).status.success());
    }
    let legacy = home.path().join(".codex/skills/frameever/SKILL.md");
    std::fs::create_dir_all(legacy.parent().unwrap()).unwrap();
    std::fs::write(&legacy, "---\nname: frameever\n---\nold\n").unwrap();

    let removed = agents_in(home.path(), &["remove", "--yes", "--json"]);
    assert!(removed.status.success(), "stderr: {}", stderr(&removed));
    assert_eq!(parse_json(&removed)["target"], "all");
    for path in [
        home.path().join(".agents/skills/frameever/SKILL.md"),
        home.path().join(".claude/skills/frameever/SKILL.md"),
        custom.join("frameever/SKILL.md"),
        legacy,
    ] {
        assert!(!path.exists(), "{}", path.display());
    }
    let listed = parse_json(&agents_in(home.path(), &["list", "--json"]));
    assert!(
        listed["folders"]
            .as_array()
            .unwrap()
            .iter()
            .all(|f| f["id"] != "custom")
    );
}

#[test]
fn agent_list_reports_folders_and_agents_as_json() {
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(home.path().join(".cursor")).unwrap();
    assert!(
        agents_in(home.path(), &["install", "--target", "cursor", "--yes"])
            .status
            .success()
    );
    let output = agents_in(home.path(), &["list", "--format", "json"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let json = parse_json(&output);

    let folders = json["folders"].as_array().unwrap();
    let ids: Vec<&str> = folders.iter().map(|f| f["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["agents", "claude", "antigravity"]);
    let shared = &folders[0];
    assert_eq!(shared["installed"], true);
    assert!(
        shared["path"]
            .as_str()
            .unwrap()
            .replace('\\', "/")
            .ends_with(".agents/skills")
    );
    let readers: Vec<&str> = shared["readers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r.as_str().unwrap())
        .collect();
    assert!(readers.contains(&"codex") && readers.contains(&"cursor"));
    assert_eq!(folders[1]["installed"], false);

    let agents = json["agents"].as_array().unwrap();
    let find = |id: &str| agents.iter().find(|a| a["id"] == id).unwrap();
    assert_eq!(find("cursor")["detected"], true);
    assert_eq!(find("cursor")["installedThrough"], "agents");
    assert_eq!(find("codex")["detected"], false);
    assert_eq!(find("codex")["installedThrough"], "agents");
    assert_eq!(find("claude")["installedThrough"], serde_json::Value::Null);
    assert_eq!(find("claude")["label"], "Claude Code");
}

#[test]
fn mcp_is_gone_from_the_cli() {
    let output = run(&["mcp", "serve"]);
    assert_eq!(output.status.code(), Some(2));
    let component = run(&[
        "agents",
        "install",
        "--target",
        "claude",
        "--component",
        "skill",
    ]);
    assert_eq!(component.status.code(), Some(2));
    let guide = stdout(&run(&["guide", "--json"])).to_lowercase();
    let help = stdout(&run(&["--help"])).to_lowercase();
    assert!(!guide.contains("mcp") && !help.contains("mcp"));
}

fn help_text(words: &[&str]) -> Option<String> {
    let mut arguments = words.to_vec();
    arguments.push("--help");
    let output = run(&arguments);
    output
        .status
        .success()
        .then(|| format!("{}{}", stdout(&output), stderr(&output)))
}

fn all_help_texts() -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut pending: Vec<Vec<String>> = vec![Vec::new()];
    while let Some(words) = pending.pop() {
        let refs: Vec<&str> = words.iter().map(String::as_str).collect();
        let text = help_text(&refs).expect("help renders");
        let mut in_commands = false;
        for line in text.lines() {
            if line.starts_with("Commands:") {
                in_commands = true;
                continue;
            }
            if in_commands && !line.starts_with("  ") {
                in_commands = false;
            }
            if in_commands
                && let Some(name) = line.split_whitespace().next()
                && name != "help"
            {
                let mut next = words.clone();
                next.push(name.to_string());
                pending.push(next);
            }
        }
        found.push((format!("frameever {}", words.join(" ")), text));
    }
    found
}

fn guide_commands() -> Vec<String> {
    let guide = parse_json(&run(&["guide", "--json"]));
    guide["commands"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|entry| {
            let command = entry["command"].as_str().unwrap();
            let mut words: Vec<&str> = command.split(' ').collect();
            let last = words.pop().unwrap();
            last.split('|')
                .map(|alternative| {
                    let mut all = words.clone();
                    all.push(alternative);
                    all.join(" ")
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn skill_names_only_commands_and_flags_the_cli_has() {
    let skill = concat!(
        include_str!("../skill/frameever/SKILL.md"),
        include_str!("../guide/record.md"),
        include_str!("../guide/edit.md"),
        include_str!("../guide/look.md"),
        include_str!("../guide/captions.md"),
        include_str!("../guide/export.md"),
        include_str!("../guide/settings.md"),
    );
    let listed = guide_commands();
    let mut checked = 0;
    let named_commands = skill.lines().flat_map(|line| {
        let starts: Vec<_> = line.match_indices("frameever ").map(|(at, _)| at).collect();
        let ends = starts.iter().copied().skip(1).chain([line.len()]);
        starts
            .iter()
            .copied()
            .zip(ends)
            .map(|(start, end)| &line[start..end])
            .collect::<Vec<_>>()
    });
    for command in named_commands {
        let tokens: Vec<&str> = command
            .split(|c: char| c.is_whitespace() || c == '`')
            .filter(|token| !token.is_empty())
            .collect();
        let command_words = match tokens.get(1..3) {
            Some(["guide", _]) => 1,
            Some(["presets", "default"]) => 2,
            _ => usize::MAX,
        };
        let words: Vec<&str> = tokens[1..]
            .iter()
            .copied()
            .take(command_words)
            .take_while(|token| {
                token.chars().all(|c| c.is_ascii_lowercase() || c == '-') && !token.starts_with('-')
            })
            .collect();
        if words.is_empty() {
            continue;
        }
        let joined = words.join(" ");
        let named = format!("frameever {joined}");
        let in_guide = listed
            .iter()
            .any(|command| *command == joined || command.starts_with(&format!("{joined} ")));
        assert!(
            in_guide,
            "skill names `{named}` which `frameever guide` does not list"
        );
        let help = help_text(&words).unwrap_or_else(|| panic!("`{named} --help` failed"));
        for flag in tokens.iter().filter(|token| token.starts_with("--")) {
            let flag = flag.trim_end_matches([',', '.', ';', ')']);
            assert!(
                help.contains(flag),
                "skill names {flag} which `{named}` lacks"
            );
        }
        checked += 1;
    }
    assert!(checked >= 8, "checked only {checked} commands");
    let everything: String = all_help_texts().into_iter().map(|(_, text)| text).collect();
    for span in skill.split('`').skip(1).step_by(2) {
        for flag in span
            .split_whitespace()
            .filter(|part| part.starts_with("--"))
        {
            assert!(
                everything.contains(flag),
                "skill names {flag} which no command has"
            );
        }
    }
}

#[test]
fn cli_text_has_no_cap_upload_or_sharing_wording() {
    let guide = stdout(&run(&["guide", "--json"]));
    let mut texts = vec![("guide --json".to_string(), guide)];
    texts.extend(all_help_texts());
    for (name, text) in texts {
        let lower = text.to_lowercase();
        for word in lower.split(|c: char| !c.is_alphanumeric() && c != '-') {
            let banned = word == "cap"
                || word.starts_with("cap-")
                || word.contains("upload")
                || word == "share"
                || word == "shared"
                || word == "sharing";
            assert!(!banned, "`{name}` contains \"{word}\"");
        }
    }
}

#[test]
fn record_status_empty_is_json_array() {
    let output = run(&["record", "status", "--json"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let json = parse_json(&output);
    assert!(json.is_array(), "expected a JSON array of sessions");
}

#[test]
fn record_stop_unknown_id_fails_with_json_error() {
    let output = run(&["record", "stop", "--id", "does-not-exist", "--json"]);
    assert!(!output.status.success());
    let json = parse_json(&output);
    assert_eq!(json["type"], "error");
    assert!(json["error"].is_string());
}

#[test]
fn doctor_exits_zero_even_when_checks_fail() {
    // doctor is a report, not a gate: agents branch on `ok`/`captureReady`, so it must exit 0.
    let output = run(&["doctor", "--json"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let json = parse_json(&output);
    assert!(json["ok"].is_boolean());
    assert!(json["captureReady"].is_boolean());
}

#[test]
fn doctor_check_ids_are_the_pinned_vocabulary() {
    let output = run(&["doctor", "--json"]);
    let json = parse_json(&output);
    let ids: Vec<&str> = json["checks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    #[cfg(target_os = "macos")]
    assert_eq!(
        ids,
        [
            "ffmpeg",
            "screenRecordingPermission",
            "screenCaptureKit",
            "cliInstall"
        ]
    );

    #[cfg(not(target_os = "macos"))]
    assert_eq!(ids, ["ffmpeg", "screenRecordingPermission", "cliInstall"]);
}

#[test]
fn clean_error_has_no_debug_quotes() {
    // main() must print `error: <message>` (not the default `Error: "debug-quoted"`); a leading
    // `Error: "` would mean agents scraping stderr get stray quotes/escapes.
    let output = run(&["record", "--duration", "1"]);
    assert!(!output.status.success());
    let err = stderr(&output);
    assert!(err.contains("error:"), "stderr: {err}");
    assert!(!err.contains("Error: \""), "stderr had debug quotes: {err}");
}

const TYPED_TEXT: &str = "hunter2";

fn write_project_with_input(project: &Path) {
    use frameever_project::{
        KeyPressEvent, KeyboardEvents,
        input_display::{InputEvent, InputEventKind, InputEvents},
    };

    let take = project.join("content/segments/segment-0");
    std::fs::create_dir_all(&take).unwrap();
    std::fs::write(take.join("display.mp4"), b"fake").unwrap();
    KeyboardEvents {
        presses: TYPED_TEXT
            .chars()
            .enumerate()
            .map(|(index, letter)| KeyPressEvent {
                key: letter.to_string(),
                key_code: letter.to_uppercase().to_string(),
                time_ms: 100.0 * index as f64,
                down: true,
            })
            .collect(),
    }
    .write_to_file(&take.join("keyboard.bin"))
    .unwrap();
    InputEvents {
        events: vec![
            InputEvent {
                time_ms: 40.0,
                kind: InputEventKind::MouseButton {
                    button: 4,
                    down: true,
                },
            },
            InputEvent {
                time_ms: 60.0,
                kind: InputEventKind::Wheel { up: true },
            },
        ],
    }
    .write_to_file(&take.join("input.bin"))
    .unwrap();
    std::fs::write(
        project.join("recording-meta.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "pretty_name": "Input Project",
            "segments": [{
                "display": { "path": "content/segments/segment-0/display.mp4", "fps": 30 },
                "keyboard": "content/segments/segment-0/keyboard.bin"
            }]
        }))
        .unwrap(),
    )
    .unwrap();
    std::fs::write(
        project.join("project-config.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "inputDisplay": { "enabled": true, "preset": "wasd-mouse" },
            "timeline": {
                "segments": [{ "recordingSegment": 0, "start": 0.0, "end": 4.0, "timescale": 1.0 }],
                "zoomSegments": [],
                "keyboardSegments": [{
                    "id": "kb-1",
                    "start": 0.5,
                    "end": 1.5,
                    "displayText": TYPED_TEXT,
                    "keys": [{ "key": "h", "timeOffset": 0.0 }]
                }]
            }
        }))
        .unwrap(),
    )
    .unwrap();
}

fn assert_carries_no_input(output: &Output) {
    assert!(output.status.success(), "stderr: {}", stderr(output));
    let printed = stdout(output).to_lowercase();
    for leaked in [
        TYPED_TEXT,
        "displaytext",
        "timeoffset",
        "presses",
        "key_code",
        "keycode",
        "time_ms",
        "timems",
        "mousebutton",
        "wheel",
    ] {
        assert!(
            !printed.contains(leaked),
            "{leaked} left through the CLI: {printed}"
        );
    }
}

#[test]
fn project_commands_return_no_input_events_or_typed_text() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("input.ever");
    write_project_with_input(&project);
    let path = project.to_str().unwrap();

    let inspect = run(&["project", "inspect", path, "--format", "json"]);
    assert_carries_no_input(&inspect);
    let inspected = parse_json(&inspect);
    assert_eq!(inspected["config"]["inputDisplay"]["enabled"], true);
    assert_eq!(
        inspected["config"]["timeline"]["keyboardSegments"][0]["id"],
        "kb-1"
    );

    let config = run(&["project", "config", "get", path]);
    assert_carries_no_input(&config);
    assert_eq!(
        parse_json(&config)["timeline"]["keyboardSegments"][0]["start"],
        0.5
    );

    assert_carries_no_input(&run(&["project", "validate", path, "--format", "json"]));
    assert_carries_no_input(&run(&["project", "inspect", path]));
}

#[test]
fn setting_the_config_it_got_keeps_the_typed_text_in_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("input.ever");
    write_project_with_input(&project);
    let path = project.to_str().unwrap();

    let mut config = parse_json(&run(&["project", "config", "get", path]));
    config["timeline"]["keyboardSegments"][0]["end"] = serde_json::json!(2.5);
    let set = run(&[
        "project",
        "config",
        "set",
        path,
        "--settings-json",
        &config.to_string(),
    ]);
    assert!(set.status.success(), "stderr: {}", stderr(&set));

    let saved: Value =
        serde_json::from_slice(&std::fs::read(project.join("project-config.json")).unwrap())
            .unwrap();
    let segment = &saved["timeline"]["keyboardSegments"][0];
    assert_eq!(segment["displayText"], TYPED_TEXT);
    assert_eq!(segment["keys"][0]["key"], "h");
    assert_eq!(segment["end"], 2.5);
}

fn write_test_media(path: &Path) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        path,
        include_bytes!("../../desktop-gpui/tests/fixtures/test-no-audio.mp4"),
    )
    .unwrap();
}

fn write_single_segment_meta(project: &Path) {
    std::fs::create_dir_all(project).unwrap();
    let meta = serde_json::json!({
        "pretty_name": "Test Project",
        "display": { "path": "content/display.mp4", "fps": 30 }
    });
    std::fs::write(
        project.join("recording-meta.json"),
        serde_json::to_vec_pretty(&meta).unwrap(),
    )
    .unwrap();
}

fn write_named_meta(project: &Path, name: &str) {
    std::fs::create_dir_all(project).unwrap();
    let meta = serde_json::json!({
        "pretty_name": name,
        "display": { "path": "content/display.mp4", "fps": 30 }
    });
    std::fs::write(
        project.join("recording-meta.json"),
        serde_json::to_vec_pretty(&meta).unwrap(),
    )
    .unwrap();
}

#[test]
fn compress_failures_are_reported_as_json_lines() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("gone.mp4");
    let output = run(&["compress", missing.to_str().unwrap(), "--json"]);
    assert_eq!(output.status.code(), Some(1));
    let events: Vec<Value> = stdout(&output)
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(events.len(), 2, "{events:?}");
    assert_eq!(events[0]["type"], "failed");
    assert_eq!(events[1]["type"], "error");
    assert!(events[1]["error"].is_string());
}

#[test]
fn open_refuses_a_path_that_does_not_exist() {
    let output = run(&["open", "missing-recording.ever", "--json"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(parse_json(&output)["error"].is_string());
}

fn desktop_stand_in(states: Vec<Value>) -> (tempfile::TempDir, std::thread::JoinHandle<Vec<u32>>) {
    use std::io::{Read, Write};

    let secret = 0x0123_4567_89ab_cdef_u64;
    let dir = tempfile::tempdir().unwrap();
    let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    std::fs::write(
        dir.path()
            .join(frameever_utils::update_request::ENDPOINT_FILE_NAME),
        format!(
            "{}:{}:{secret:016x}",
            std::process::id(),
            listener.local_addr().unwrap().port()
        ),
    )
    .unwrap();
    let server = std::thread::spawn(move || {
        states
            .into_iter()
            .map(|state| {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = [0_u8; 12];
                stream.read_exact(&mut request).unwrap();
                assert_eq!(request[..8], secret.to_be_bytes());
                stream.write_all(state.to_string().as_bytes()).unwrap();
                u32::from_be_bytes(request[8..].try_into().unwrap())
            })
            .collect()
    });
    (dir, server)
}

fn update_state(state: &str, error: Option<&str>) -> Value {
    serde_json::json!({
        "currentVersion": "1.0.0", "state": state, "version": "1.1.0",
        "percent": 50, "busy": false, "error": error,
    })
}

#[test]
fn update_drives_the_app_from_check_to_install_and_leaves_when_it_quits() {
    use frameever_utils::update_request::UpdateRequest;

    let (dir, server) = desktop_stand_in(vec![
        update_state("checking", None),
        update_state("available", None),
        update_state("downloading", None),
        update_state("downloading", None),
        update_state("ready", None),
        update_state("installing", None),
    ]);
    let shared = Path::new(env!("CARGO_BIN_EXE_frameever"));
    let own = shared.with_file_name(format!(
        "frameever-update-test-{}{}",
        std::process::id(),
        std::env::consts::EXE_SUFFIX
    ));
    std::fs::copy(shared, &own).unwrap();
    let output = Command::new(&own)
        .args(["update", "--json"])
        .env("FRAMEEVER_GPUI_APP_DATA_DIR", dir.path())
        .output();
    std::fs::remove_file(&own).unwrap();
    let output = output.unwrap();
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let kinds: Vec<Value> = stdout(&output)
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .collect();
    assert_eq!(kinds[0]["type"], "downloading");
    assert_eq!(kinds[1]["type"], "installing");
    assert_eq!(kinds[1]["currentVersion"], "1.0.0");
    assert_eq!(kinds[1]["version"], "1.1.0");
    assert_eq!(
        server.join().unwrap(),
        [
            UpdateRequest::Check,
            UpdateRequest::Status,
            UpdateRequest::Download,
            UpdateRequest::Status,
            UpdateRequest::Status,
            UpdateRequest::Install,
        ]
        .map(UpdateRequest::code)
    );
}

#[test]
fn update_check_reports_a_failure_with_its_code() {
    let (dir, server) = desktop_stand_in(vec![update_state("failed", Some("offline"))]);
    let output = frameever()
        .args(["update", "--check", "--json"])
        .env("FRAMEEVER_GPUI_APP_DATA_DIR", dir.path())
        .output()
        .unwrap();
    server.join().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let event = parse_json(&output);
    assert_eq!(event["type"], "error");
    assert_eq!(event["code"], "failed");
    assert_eq!(event["error"], "offline");
}

const SPOKEN: &str = "the secret launch date";

fn write_project_with_captions(project: &Path) {
    write_single_segment_meta(project);
    let segment = serde_json::json!({
        "id": "segment-0",
        "start": 0.5,
        "end": 2.0,
        "text": SPOKEN,
        "words": [{ "text": SPOKEN, "start": 0.5, "end": 2.0 }]
    });
    std::fs::write(
        project.join("project-config.json"),
        serde_json::json!({
            "timeline": {
                "segments": [{ "recordingSegment": 0, "start": 0.0, "end": 4.0, "timescale": 1.0 }],
                "zoomSegments": [],
                "captionSegments": [segment]
            },
            "captions": { "segments": [segment], "settings": { "enabled": true }, "sourceTimed": true }
        })
        .to_string(),
    )
    .unwrap();
}

#[test]
fn caption_text_stays_out_of_the_output_and_survives_a_patch() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("spoken.ever");
    write_project_with_captions(&project);
    let path = project.to_str().unwrap();

    for args in [
        ["project", "inspect", path, "--json"].as_slice(),
        ["project", "config", "get", path].as_slice(),
    ] {
        let output = run(args);
        assert!(output.status.success(), "stderr: {}", stderr(&output));
        assert!(!stdout(&output).contains(SPOKEN), "{}", stdout(&output));
        assert!(stdout(&output).contains("segment-0"));
    }

    let config = parse_json(&run(&["project", "config", "get", path]));
    let round_trip = run(&[
        "project",
        "config",
        "set",
        path,
        "--settings-json",
        &config.to_string(),
    ]);
    assert!(round_trip.status.success(), "{}", stderr(&round_trip));
    let patch = run(&[
        "project",
        "config",
        "patch",
        path,
        "--patch-json",
        r#"{"timeline":{"segments":[{"recordingSegment":0,"start":1,"end":3,"timescale":1}]},"background":{"padding":12}}"#,
        "--json",
    ]);
    assert!(patch.status.success(), "stderr: {}", stderr(&patch));

    let saved: Value =
        serde_json::from_slice(&std::fs::read(project.join("project-config.json")).unwrap())
            .unwrap();
    assert_eq!(saved["captions"]["segments"][0]["text"], SPOKEN);
    assert_eq!(saved["timeline"]["captionSegments"][0]["text"], SPOKEN);
    assert_eq!(saved["timeline"]["segments"][0]["start"], 1.0);
    assert_eq!(saved["background"]["padding"], 12.0);
    assert_eq!(saved["captions"]["settings"]["enabled"], true);
}

#[test]
fn a_patch_can_cut_a_project_that_was_never_edited() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("fresh.ever");
    write_single_segment_meta(&project);
    write_test_media(&project.join("content/display.mp4"));
    let path = project.to_str().unwrap();

    let before = parse_json(&run(&["project", "inspect", path, "--json"]));
    assert!((before["clips"][0]["durationSecs"].as_f64().unwrap() - 1.0).abs() < 0.1);
    let patch = run(&[
        "project",
        "config",
        "patch",
        path,
        "--patch-json",
        r#"{"timeline":{"segments":[{"recordingSegment":0,"start":0.25,"end":0.75,"timescale":1}]}}"#,
        "--json",
    ]);
    assert!(patch.status.success(), "stderr: {}", stderr(&patch));
    let after = parse_json(&run(&["project", "inspect", path, "--json"]));
    assert_eq!(after["durationSecs"], 0.5);
    let refused = run(&["project", "config", "patch", path, "--patch-json", "[]"]);
    assert!(!refused.status.success());
}

#[test]
fn captions_are_written_to_a_file_and_only_counted_in_the_output() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("spoken.ever");
    write_project_with_captions(&project);
    let output = dir.path().join("out.srt");
    let export = run(&[
        "captions",
        "export",
        project.to_str().unwrap(),
        "--output",
        output.to_str().unwrap(),
        "--json",
    ]);
    assert!(export.status.success(), "stderr: {}", stderr(&export));
    assert_eq!(parse_json(&export)["captions"], 1);
    assert!(!stdout(&export).contains(SPOKEN));
    assert!(std::fs::read_to_string(&output).unwrap().contains(SPOKEN));
    let refused = run(&[
        "captions",
        "export",
        project.to_str().unwrap(),
        "--output",
        dir.path().join("out.txt").to_str().unwrap(),
    ]);
    assert!(!refused.status.success());
}

#[test]
fn turning_content_protection_off_shows_caption_text_and_window_titles() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("spoken.ever");
    write_project_with_captions(&project);
    let path = project.to_str().unwrap();
    let app_data = dir.path().join("app-data");
    std::fs::create_dir(&app_data).unwrap();
    std::fs::write(
        app_data.join("store"),
        r#"{"general_settings":{"agentContentProtection":false}}"#,
    )
    .unwrap();
    let open = |args: &[&str]| {
        frameever()
            .args(args)
            .env("FRAMEEVER_GPUI_APP_DATA_DIR", &app_data)
            .output()
            .unwrap()
    };

    let config = open(&["project", "config", "get", path]);
    assert_eq!(
        parse_json(&config)["captions"]["segments"][0]["text"],
        SPOKEN
    );
    assert!(stdout(&open(&["project", "inspect", path, "--json"])).contains(SPOKEN));
    for window in parse_json(&open(&["targets", "windows", "--json"]))
        .as_array()
        .unwrap()
    {
        assert!(window["name"].is_string());
    }
    assert_eq!(
        parse_json(&open(&["guide", "--json"]))["contentProtection"],
        false
    );
    assert_eq!(
        parse_json(&run(&["guide", "--json"]))["contentProtection"],
        true
    );
}

#[test]
fn window_titles_are_only_listed_when_a_title_is_asked_for() {
    let windows = parse_json(&run(&["targets", "windows", "--json"]));
    for window in windows.as_array().unwrap() {
        assert!(window.get("name").is_none());
        assert!(window["ownerName"].is_string());
    }
    assert!(
        !run(&["targets", "windows", "--title", " ", "--json"])
            .status
            .success()
    );
}

#[test]
fn library_commands_report_a_missing_path_with_a_code() {
    for args in [
        ["recordings", "delete", "no-such.ever", "--json"].as_slice(),
        ["recordings", "rename", "no-such.ever", "Name", "--json"].as_slice(),
        ["recordings", "import", "no-such.mp4", "--json"].as_slice(),
        ["captions", "create", "no-such.ever", "--json"].as_slice(),
    ] {
        let output = run(args);
        assert_eq!(output.status.code(), Some(1));
        let event = parse_json(&output);
        assert_eq!(event["type"], "error");
        assert_eq!(event["code"], "notFound");
    }
}

#[test]
fn pausing_without_a_recording_fails_with_a_json_error() {
    for action in ["pause", "resume"] {
        let output = run(&["record", action, "--id", "no-such-recording", "--json"]);
        assert!(!output.status.success());
        assert_eq!(parse_json(&output)["type"], "error");
    }
}
