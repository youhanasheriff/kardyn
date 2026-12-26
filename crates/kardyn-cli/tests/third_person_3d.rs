use kardyn_core::{InputLog, PhysicsMode, Scene};
use serde_json::{Value, json};
use std::path::Path;
use std::process::{Command, Output};

fn cli(cwd: &Path, home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kardyn"))
        .current_dir(cwd)
        .env("KARDYN_TELEMETRY", "0")
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_DATA_HOME", home.join(".local/share"))
        .args(args)
        .output()
        .expect("run kardyn cli")
}

fn success(cwd: &Path, home: &Path, args: &[&str]) -> String {
    let out = cli(cwd, home, args);
    assert!(
        out.status.success(),
        "{args:?}\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("utf8 stdout")
}

fn state_value(inspected: &Value, key: &str) -> Value {
    let raw = inspected["state"][key]
        .as_str()
        .unwrap_or_else(|| panic!("missing state key '{key}' in {}", inspected["state"]));
    serde_json::from_str(raw)
        .unwrap_or_else(|err| panic!("invalid JSON for state key '{key}' ({raw}): {err}"))
}

fn hud_texts(inspected: &Value) -> Vec<&str> {
    inspected["hud"]
        .as_array()
        .expect("hud array")
        .iter()
        .filter_map(|item| item["text"].as_str())
        .collect()
}

fn copy_dir_recursive(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for entry in std::fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        let target = dst.join(entry.file_name());
        if path.is_dir() {
            copy_dir_recursive(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

#[test]
fn third_person_3d_init_template_scaffolds_validates_tests_inspects_packages_and_exports() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("home");
    std::fs::create_dir_all(&home).unwrap();

    // 1. Reject --mode 2d clearly before creating any files.
    let invalid = temp.path().join("invalid-2d");
    let invalid_out = cli(
        temp.path(),
        &home,
        &[
            "init",
            invalid.to_str().unwrap(),
            "--template",
            "third-person-3d",
            "--mode",
            "2d",
        ],
    );
    assert!(!invalid_out.status.success());
    let invalid_err = String::from_utf8_lossy(&invalid_out.stderr);
    assert!(
        invalid_err.contains("--template third-person-3d requires --mode 3d (or omit --mode)"),
        "unexpected stderr: {invalid_err}"
    );
    assert!(!invalid.exists());

    // 2. Refuse partial overwrite when a target file already exists without --force.
    let guarded = temp.path().join("guarded");
    std::fs::create_dir_all(guarded.join("assets")).unwrap();
    std::fs::write(guarded.join("assets/courier.glb"), b"existing mesh").unwrap();
    let guarded_out = cli(
        temp.path(),
        &home,
        &[
            "init",
            guarded.to_str().unwrap(),
            "--template",
            "third-person-3d",
        ],
    );
    assert!(!guarded_out.status.success());
    assert_eq!(
        std::fs::read(guarded.join("assets/courier.glb")).unwrap(),
        b"existing mesh"
    );
    assert!(!guarded.join("scene.toml").exists());

    // 3. Scaffold standalone project omitting --mode and verify all generated files and bytes.
    success(
        temp.path(),
        &home,
        &["init", "my-game", "--template", "third-person-3d"],
    );
    let project = temp.path().join("my-game");
    for expected in [
        "scene.toml",
        "script.ts",
        "abilities.ts",
        "equipment.ts",
        "assets/courier.glb",
        "replay.json",
        "combat.json",
        "abilities.json",
        "equipment.json",
        "ability-drill.json",
        "README.md",
        "tsconfig.json",
        "sdk/kardyn.d.ts",
        "AGENTS.md",
        ".mcp.json",
        ".agents/skills/kardyn-game-dev/SKILL.md",
        ".agents/skills/kardyn-mcp-testing/SKILL.md",
    ] {
        assert!(
            project.join(expected).is_file(),
            "missing scaffolded file: {expected}"
        );
    }

    assert_eq!(
        std::fs::read(project.join("assets/courier.glb")).unwrap(),
        std::fs::read(repo.join("examples/third-person-3d/assets/courier.glb")).unwrap(),
        "assets/courier.glb must match examples/third-person-3d/assets/courier.glb byte-for-byte"
    );
    assert_eq!(
        std::fs::read(project.join("sdk/kardyn.d.ts")).unwrap(),
        std::fs::read(repo.join("sdk/kardyn.d.ts")).unwrap(),
        "sdk/kardyn.d.ts must match repo sdk/kardyn.d.ts byte-for-byte"
    );

    for script in ["script.ts", "abilities.ts", "equipment.ts"] {
        let src = std::fs::read_to_string(project.join(script)).unwrap();
        assert!(
            src.contains("from \"./sdk/kardyn\""),
            "expected standalone sdk import in {script}"
        );
        assert!(
            !src.contains("../../sdk/kardyn"),
            "unexpected repo-relative sdk import in {script}"
        );
    }

    let tsconfig: Value =
        serde_json::from_str(&std::fs::read_to_string(project.join("tsconfig.json")).unwrap())
            .unwrap();
    assert_eq!(
        tsconfig["compilerOptions"]["allowImportingTsExtensions"],
        json!(true),
        "generated tsconfig.json must enable allowImportingTsExtensions"
    );

    // If a local TypeScript compiler is present (e.g., docs/node_modules/.bin/tsc or PATH),
    // verify the freshly generated project compiles cleanly with its own tsconfig.json.
    let sibling_tsc = repo.join("../docs/node_modules/.bin/tsc");
    let tsc_bin = if sibling_tsc.is_file() {
        Some(sibling_tsc)
    } else {
        Command::new("tsc")
            .arg("--version")
            .output()
            .ok()
            .filter(|out| out.status.success())
            .map(|_| std::path::PathBuf::from("tsc"))
    };
    if let Some(tsc) = tsc_bin {
        let tsc_out = Command::new(&tsc)
            .current_dir(&project)
            .args(["-p", "tsconfig.json"])
            .output()
            .expect("run tsc -p tsconfig.json");
        assert!(
            tsc_out.status.success(),
            "generated third-person-3d project failed tsc -p tsconfig.json:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&tsc_out.stdout),
            String::from_utf8_lossy(&tsc_out.stderr)
        );
    }

    let scene = Scene::from_file(project.join("scene.toml")).unwrap();
    assert_eq!(scene.scene.name, "my-game");
    assert_eq!(scene.scene.mode, PhysicsMode::Mode3D);
    for replay in [
        "replay.json",
        "combat.json",
        "abilities.json",
        "equipment.json",
        "ability-drill.json",
    ] {
        let log = InputLog::from_file(project.join(replay)).unwrap();
        assert_eq!(log.scene, "my-game", "wrong scene name in {replay}");
    }

    // 4. Re-running without --force fails; --force succeeds.
    let rerun = cli(
        temp.path(),
        &home,
        &["init", "my-game", "--template", "third-person-3d"],
    );
    assert!(!rerun.status.success());
    success(
        temp.path(),
        &home,
        &[
            "init",
            "my-game",
            "--template",
            "third-person-3d",
            "--mode",
            "3d",
            "--force",
        ],
    );

    // 5. Validate dependency graph and affected-by abilities.ts.
    let val_report: Value = serde_json::from_str(&success(
        &project,
        &home,
        &["validate", ".", "--affected-by", "abilities.ts", "--json"],
    ))
    .unwrap();
    assert_eq!(val_report["schema_version"], 1);
    assert_eq!(val_report["entry_scene"], "scene.toml");
    assert!(val_report["files"].get("abilities.ts").is_some());
    assert!(val_report["files"].get("script.ts").is_some());
    assert!(val_report["files"].get("scene.toml").is_some());
    assert_eq!(val_report["affected"], json!(["scene.toml", "script.ts"]));

    // 6. All bundled replays pass deterministic headless tests.
    for args in [
        &["test", "--headless", "scene.toml"][..],
        &[
            "test",
            "--headless",
            "scene.toml",
            "--replay",
            "replay.json",
        ][..],
        &[
            "test",
            "--headless",
            "scene.toml",
            "--replay",
            "combat.json",
        ][..],
        &[
            "test",
            "--headless",
            "scene.toml",
            "--replay",
            "abilities.json",
        ][..],
        &[
            "test",
            "--headless",
            "scene.toml",
            "--replay",
            "equipment.json",
        ][..],
        &[
            "test",
            "--headless",
            "scene.toml",
            "--replay",
            "ability-drill.json",
            "--ticks",
            "390",
        ][..],
    ] {
        let out = success(&project, &home, args);
        assert!(out.contains("PASS"), "{args:?} stdout: {out}");
        assert!(out.contains("deterministic=true"), "{args:?} stdout: {out}");
    }

    // 7. Inspect abilities.json and combat.json for exact timings, structured state, and HUD.
    let abilities_snap: Value = serde_json::from_str(&success(
        &project,
        &home,
        &[
            "inspect",
            "scene.toml",
            "--ticks",
            "240",
            "--replay",
            "abilities.json",
        ],
    ))
    .unwrap();
    assert_eq!(state_value(&abilities_snap, "clear_ticks"), json!(44));
    assert_eq!(state_value(&abilities_snap, "defeat_tick"), json!(139));
    assert_eq!(state_value(&abilities_snap, "armed_tick"), json!(95));
    assert_eq!(state_value(&abilities_snap, "drone_hp"), json!(0));
    assert_eq!(state_value(&abilities_snap, "rounds_cleared"), json!(1));
    assert_eq!(state_value(&abilities_snap, "used_abilities"), json!(true));
    assert_eq!(
        state_value(&abilities_snap, "drill_status"),
        json!("cleared")
    );
    let abilities_hud = hud_texts(&abilities_snap);
    assert!(
        abilities_hud
            .iter()
            .any(|text| text.contains("MISSION CLEAR")),
        "expected MISSION CLEAR in abilities HUD: {abilities_hud:?}"
    );

    let combat_snap: Value = serde_json::from_str(&success(
        &project,
        &home,
        &[
            "inspect",
            "scene.toml",
            "--ticks",
            "240",
            "--replay",
            "combat.json",
        ],
    ))
    .unwrap();
    assert_eq!(state_value(&combat_snap, "clear_ticks"), json!(110));
    assert_eq!(state_value(&combat_snap, "defeat_tick"), json!(205));
    assert_eq!(state_value(&combat_snap, "armed_tick"), json!(95));
    assert_eq!(state_value(&combat_snap, "drone_hp"), json!(0));
    assert_eq!(state_value(&combat_snap, "rounds_cleared"), json!(1));
    assert_eq!(state_value(&combat_snap, "hits_landed"), json!(3));
    assert_eq!(state_value(&combat_snap, "round_hits"), json!(3));
    assert_eq!(state_value(&combat_snap, "last_clear_ticks"), json!(110));
    assert_eq!(state_value(&combat_snap, "used_abilities"), json!(false));
    assert_eq!(state_value(&combat_snap, "drill_status"), json!("cleared"));
    let combat_hud = hud_texts(&combat_snap);
    assert!(
        combat_hud.iter().any(|text| text.contains("MISSION CLEAR")),
        "expected MISSION CLEAR in combat HUD: {combat_hud:?}"
    );

    // 7b. Verify ability-drill.json resets current-round telemetry at tick 178 rearm
    // while preserving last_clear_ticks, then completes round 2 cleanly by tick 390.
    let rearm_snap: Value = serde_json::from_str(&success(
        &project,
        &home,
        &[
            "inspect",
            "scene.toml",
            "--ticks",
            "178",
            "--replay",
            "ability-drill.json",
            "--entity",
            "courier",
            "--entity",
            "drone",
            "--compact",
        ],
    ))
    .unwrap();
    assert_eq!(state_value(&rearm_snap, "drill_status"), json!("armed"));
    assert_eq!(state_value(&rearm_snap, "drone_hp"), json!(3));
    assert_eq!(state_value(&rearm_snap, "armed_tick"), json!(178));
    assert_eq!(state_value(&rearm_snap, "defeat_tick"), json!(0));
    assert_eq!(state_value(&rearm_snap, "clear_ticks"), json!(0));
    assert_eq!(state_value(&rearm_snap, "last_clear_ticks"), json!(44));
    assert_eq!(state_value(&rearm_snap, "rounds_cleared"), json!(1));
    assert_eq!(state_value(&rearm_snap, "round_hits"), json!(0));
    assert_eq!(state_value(&rearm_snap, "arm_attempts"), json!(2));
    assert_eq!(state_value(&rearm_snap, "arms_succeeded"), json!(2));

    let drill_end_snap: Value = serde_json::from_str(&success(
        &project,
        &home,
        &[
            "inspect",
            "scene.toml",
            "--ticks",
            "390",
            "--replay",
            "ability-drill.json",
            "--entity",
            "courier",
            "--entity",
            "drone",
            "--compact",
        ],
    ))
    .unwrap();
    assert_eq!(
        state_value(&drill_end_snap, "drill_status"),
        json!("cleared")
    );
    assert_eq!(state_value(&drill_end_snap, "drone_hp"), json!(0));
    assert_eq!(state_value(&drill_end_snap, "armed_tick"), json!(178));
    assert_eq!(state_value(&drill_end_snap, "defeat_tick"), json!(320));
    assert_eq!(state_value(&drill_end_snap, "clear_ticks"), json!(142));
    assert_eq!(state_value(&drill_end_snap, "last_clear_ticks"), json!(142));
    assert_eq!(state_value(&drill_end_snap, "rounds_cleared"), json!(2));
    assert_eq!(state_value(&drill_end_snap, "arm_attempts"), json!(2));
    assert_eq!(state_value(&drill_end_snap, "arms_succeeded"), json!(2));

    // 8. Regression-catch checks: broken melee damage, broken initial arming, and broken rearming all fail.
    let broken = temp.path().join("broken-combat");
    copy_dir_recursive(&project, &broken);
    let script_path = broken.join("script.ts");
    let original_script = std::fs::read_to_string(&script_path).unwrap();
    let broken_script = original_script.replace("damage, knockback: 4", "damage: 0, knockback: 4");
    assert_ne!(
        original_script, broken_script,
        "script.ts must contain melee damage config"
    );
    std::fs::write(&script_path, broken_script).unwrap();
    let broken_out = cli(
        &broken,
        &home,
        &[
            "test",
            "--headless",
            "scene.toml",
            "--replay",
            "combat.json",
        ],
    );
    assert!(
        !broken_out.status.success(),
        "broken combat must fail headless test assertions\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&broken_out.stdout),
        String::from_utf8_lossy(&broken_out.stderr)
    );

    let broken_arm = temp.path().join("broken-arm");
    copy_dir_recursive(&project, &broken_arm);
    let broken_arm_script = original_script.replace("range: 3.2", "range: 0.01");
    assert_ne!(original_script, broken_arm_script);
    std::fs::write(broken_arm.join("script.ts"), broken_arm_script).unwrap();
    let broken_arm_out = cli(
        &broken_arm,
        &home,
        &[
            "test",
            "--headless",
            "scene.toml",
            "--replay",
            "combat.json",
        ],
    );
    assert!(
        !broken_arm_out.status.success(),
        "broken initial arming must fail headless test assertions\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&broken_arm_out.stdout),
        String::from_utf8_lossy(&broken_arm_out.stderr)
    );

    let broken_rearm = temp.path().join("broken-rearm");
    copy_dir_recursive(&project, &broken_rearm);
    let broken_rearm_script =
        original_script.replace("if (target) {", "if (target && roundsCleared === 0) {");
    assert_ne!(original_script, broken_rearm_script);
    std::fs::write(broken_rearm.join("script.ts"), broken_rearm_script).unwrap();
    let broken_rearm_out = cli(
        &broken_rearm,
        &home,
        &[
            "test",
            "--headless",
            "scene.toml",
            "--replay",
            "ability-drill.json",
            "--ticks",
            "390",
        ],
    );
    assert!(
        !broken_rearm_out.status.success(),
        "broken second-round rearming must fail headless test assertions\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&broken_rearm_out.stdout),
        String::from_utf8_lossy(&broken_rearm_out.stderr)
    );

    // 9. Package with verification and verify bundle.
    let bundle = temp.path().join("bundle");
    success(
        &project,
        &home,
        &[
            "package",
            ".",
            "--out",
            bundle.to_str().unwrap(),
            "--replay",
            "abilities.json",
            "--verify",
        ],
    );
    success(&project, &home, &["verify", bundle.to_str().unwrap()]);

    // 10. Export standalone native binary and run headlessly with abilities.json.
    let native_dir = temp.path().join("native-dist");
    success(
        &project,
        &home,
        &[
            "export",
            "--native",
            ".",
            "--out",
            native_dir.to_str().unwrap(),
            "--name",
            "my-game",
        ],
    );
    let binary = native_dir.join(if cfg!(windows) {
        "my-game.exe"
    } else {
        "my-game"
    });
    let native_run = Command::new(&binary)
        .env("KARDYN_TELEMETRY", "0")
        .env("HOME", &home)
        .env("KARDYN_GAME_DATA_HOME", temp.path().join("data-home"))
        .args([
            "--headless",
            "--ticks",
            "240",
            "--replay",
            project.join("abilities.json").to_str().unwrap(),
        ])
        .output()
        .expect("run exported native binary");
    assert!(
        native_run.status.success(),
        "exported native binary failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&native_run.stdout),
        String::from_utf8_lossy(&native_run.stderr)
    );
}
