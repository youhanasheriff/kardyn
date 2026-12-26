use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};

fn mcp_session(requests: &[Value]) -> Vec<Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_kardyn"))
        .env("KARDYN_TELEMETRY", "0")
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn kardyn mcp");

    {
        let mut stdin = child.stdin.take().unwrap();
        for req in requests {
            writeln!(stdin, "{}", serde_json::to_string(req).unwrap()).unwrap();
        }
    }

    let stdout = child.stdout.take().unwrap();
    let responses: Vec<Value> = BufReader::new(stdout)
        .lines()
        .map(|line| serde_json::from_str(&line.unwrap()).unwrap())
        .collect();
    let status = child.wait().unwrap();
    assert!(status.success(), "kardyn mcp exited with {status}");
    responses
}

fn tool_payload(resp: &Value) -> Value {
    assert!(
        resp["result"].get("isError").and_then(Value::as_bool) != Some(true),
        "unexpected MCP tool error: {resp}"
    );
    let text = resp["result"]["content"][0]["text"]
        .as_str()
        .expect("tool content text");
    serde_json::from_str(text).expect("tool JSON payload")
}

#[test]
fn mcp_and_cli_entity_filtered_compact_inspect_and_step() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let scene = repo.join("examples/third-person-3d/scene.toml");
    let abilities = repo.join("examples/third-person-3d/abilities.json");
    let temp = tempfile::tempdir().unwrap();
    let capture_out = temp.path().join("tick-139.png");

    let responses = mcp_session(&[
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}}),
        // Full unfiltered snapshot for size baseline.
        json!({
            "jsonrpc": "2.0", "id": 3, "method": "tools/call",
            "params": {
                "name": "inspect",
                "arguments": {
                    "scene": scene,
                    "ticks": 139,
                    "replay": abilities
                }
            }
        }),
        // Compact entity-filtered inspect on the same tick/replay, including one missing name.
        json!({
            "jsonrpc": "2.0", "id": 4, "method": "tools/call",
            "params": {
                "name": "inspect",
                "arguments": {
                    "scene": scene,
                    "ticks": 139,
                    "replay": abilities,
                    "entities": ["courier", "drone", "nonexistent_prop"]
                }
            }
        }),
        // Tag-filtered inspect matches drone via tag "training".
        json!({
            "jsonrpc": "2.0", "id": 5, "method": "tools/call",
            "params": {
                "name": "inspect",
                "arguments": {
                    "scene": scene,
                    "ticks": 100,
                    "replay": abilities,
                    "tags": ["training"]
                }
            }
        }),
        // Persistent step with replay + entity filter.
        json!({
            "jsonrpc": "2.0", "id": 6, "method": "tools/call",
            "params": {
                "name": "step",
                "arguments": {
                    "scene": scene,
                    "ticks": 95,
                    "reset": true,
                    "replay": abilities,
                    "entities": ["courier", "drone"]
                }
            }
        }),
        // Invalid filter argument must fail atomically without advancing the session.
        json!({
            "jsonrpc": "2.0", "id": 7, "method": "tools/call",
            "params": {
                "name": "step",
                "arguments": {
                    "scene": scene,
                    "ticks": 10,
                    "entities": "courier"
                }
            }
        }),
        // Confirm session stayed at tick 95 after rejected step.
        json!({
            "jsonrpc": "2.0", "id": 8, "method": "tools/call",
            "params": {
                "name": "inspect",
                "arguments": {
                    "scene": scene,
                    "entities": ["drone"]
                }
            }
        }),
        // Ephemeral replay capture must not clobber the active tick-95 session.
        json!({
            "jsonrpc": "2.0", "id": 9, "method": "tools/call",
            "params": {
                "name": "capture",
                "arguments": {
                    "scene": scene,
                    "ticks": 139,
                    "replay": abilities,
                    "width": 320,
                    "height": 180,
                    "out": capture_out
                }
            }
        }),
        json!({
            "jsonrpc": "2.0", "id": 10, "method": "tools/call",
            "params": {
                "name": "inspect",
                "arguments": {
                    "scene": scene,
                    "entities": ["drone"]
                }
            }
        }),
    ]);

    // Verify tool schemas advertise entities, tags, compact, and replay.
    let tools = responses[1]["result"]["tools"].as_array().unwrap();
    let inspect_props =
        &tools.iter().find(|t| t["name"] == "inspect").unwrap()["inputSchema"]["properties"];
    for key in ["entities", "tags", "compact", "replay"] {
        assert!(inspect_props.get(key).is_some(), "inspect missing {key}");
    }

    let full_text = responses[2]["result"]["content"][0]["text"]
        .as_str()
        .unwrap();
    let filtered_text = responses[3]["result"]["content"][0]["text"]
        .as_str()
        .unwrap();
    let full = tool_payload(&responses[2]);
    let filtered = tool_payload(&responses[3]);

    assert_eq!(full["entities"].as_array().unwrap().len(), 79);
    assert_eq!(filtered["total_entities"], 79);
    assert_eq!(filtered["matched_entities"], 2);
    assert_eq!(filtered["missing_entities"], json!(["nonexistent_prop"]));
    assert!(
        filtered_text.len() * 4 < full_text.len(),
        "expected compact filtered payload ({} bytes) to be < 25% of full snapshot ({} bytes)",
        filtered_text.len(),
        full_text.len()
    );
    let filtered_entities = filtered["entities"].as_array().unwrap();
    assert_eq!(filtered_entities[0]["name"], "courier");
    assert_eq!(filtered_entities[1]["name"], "drone");
    assert_eq!(filtered_entities[1]["combat"]["health"], 0);
    assert!(
        filtered["audio_events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["clip"] == "shutdown"),
        "expected shutdown audio event at tick 139: {}",
        filtered["audio_events"]
    );

    // Tag filter matched drone only.
    let tagged = tool_payload(&responses[4]);
    assert_eq!(tagged["matched_entities"], 1);
    assert_eq!(tagged["entities"][0]["name"], "drone");
    assert_eq!(tagged["entities"][0]["combat"]["health"], 3);

    // Persistent step landed at tick 95 with armed drone (3 HP).
    let stepped = tool_payload(&responses[5]);
    assert_eq!(stepped["tick"], 95);
    assert_eq!(stepped["matched_entities"], 2);
    assert_eq!(stepped["entities"][1]["combat"]["health"], 3);

    // Rejected step returned isError=true and left session untouched at tick 95.
    assert_eq!(responses[6]["result"]["isError"], true);
    let after_reject = tool_payload(&responses[7]);
    assert_eq!(after_reject["tick"], 95);
    assert_eq!(after_reject["entities"][0]["combat"]["health"], 3);

    // Ephemeral capture succeeded at tick 139 without moving session past tick 95.
    let cap = tool_payload(&responses[8]);
    assert_eq!(cap["tick"], 139);
    assert!(capture_out.is_file());
    let after_cap = tool_payload(&responses[9]);
    assert_eq!(after_cap["tick"], 95);

    // CLI inspect --entity --compact produces identical filtered entity output.
    let cli_out = Command::new(env!("CARGO_BIN_EXE_kardyn"))
        .env("KARDYN_TELEMETRY", "0")
        .args([
            "inspect",
            scene.to_str().unwrap(),
            "--ticks",
            "139",
            "--replay",
            abilities.to_str().unwrap(),
            "--entity",
            "courier",
            "--entity",
            "drone",
            "--compact",
        ])
        .output()
        .unwrap();
    assert!(
        cli_out.status.success(),
        "{}",
        String::from_utf8_lossy(&cli_out.stderr)
    );
    let cli_json: Value = serde_json::from_slice(&cli_out.stdout).unwrap();
    assert_eq!(cli_json["total_entities"], 79);
    assert_eq!(cli_json["matched_entities"], 2);
    assert_eq!(cli_json["entities"][1]["combat"]["health"], 0);
}

#[test]
fn mcp_filter_edge_cases_union_compact_false_invalid_args_and_subsystems() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let beacon = repo.join("examples/third-person-3d/scene.toml");
    let abilities = repo.join("examples/third-person-3d/abilities.json");
    let equipment = repo.join("examples/third-person-3d/equipment.json");
    let impact = repo.join("examples/third-person-3d/impact.toml");
    let citadel = repo.join("examples/citadel-3d/scene.toml");

    let responses = mcp_session(&[
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}),
        // Union semantics (entity name + tag), deduplicated, missing_entities omitted when empty.
        json!({
            "jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": {
                "name": "inspect",
                "arguments": {
                    "scene": beacon,
                    "ticks": 95,
                    "replay": abilities,
                    "entities": ["courier", "courier"],
                    "tags": ["training", "training"]
                }
            }
        }),
        // Zero matches + deduplicated missing_entities.
        json!({
            "jsonrpc": "2.0", "id": 3, "method": "tools/call",
            "params": {
                "name": "inspect",
                "arguments": {
                    "scene": beacon,
                    "ticks": 1,
                    "entities": ["ghost_a", "ghost_a", "ghost_b"]
                }
            }
        }),
        // Empty arrays return full unfiltered snapshot (no compact counters).
        json!({
            "jsonrpc": "2.0", "id": 4, "method": "tools/call",
            "params": {
                "name": "inspect",
                "arguments": {
                    "scene": beacon,
                    "ticks": 1,
                    "entities": [],
                    "tags": []
                }
            }
        }),
        // compact: true without selectors returns all 79 entities in compact form.
        json!({
            "jsonrpc": "2.0", "id": 5, "method": "tools/call",
            "params": {
                "name": "inspect",
                "arguments": {
                    "scene": beacon,
                    "ticks": 1,
                    "compact": true
                }
            }
        }),
        // compact: false with selectors keeps full EntitySnapshot fields and omits compact counters.
        json!({
            "jsonrpc": "2.0", "id": 6, "method": "tools/call",
            "params": {
                "name": "inspect",
                "arguments": {
                    "scene": beacon,
                    "ticks": 1,
                    "entities": ["courier", "missing_one"],
                    "compact": false
                }
            }
        }),
        // Start a persistent replay session at tick 95, then step incrementally WITHOUT replay.
        json!({
            "jsonrpc": "2.0", "id": 7, "method": "tools/call",
            "params": {
                "name": "step",
                "arguments": {
                    "scene": beacon,
                    "ticks": 95,
                    "reset": true,
                    "replay": abilities,
                    "entities": ["drone"]
                }
            }
        }),
        json!({
            "jsonrpc": "2.0", "id": 8, "method": "tools/call",
            "params": {
                "name": "step",
                "arguments": {
                    "scene": beacon,
                    "ticks": 44,
                    "entities": ["drone"]
                }
            }
        }),
        // Invalid tags, compact, and replay must preserve the tick-139 active session.
        json!({
            "jsonrpc": "2.0", "id": 9, "method": "tools/call",
            "params": {
                "name": "step",
                "arguments": {
                    "scene": beacon,
                    "ticks": 5,
                    "tags": "training"
                }
            }
        }),
        json!({
            "jsonrpc": "2.0", "id": 10, "method": "tools/call",
            "params": {
                "name": "step",
                "arguments": {
                    "scene": beacon,
                    "ticks": 5,
                    "compact": "yes"
                }
            }
        }),
        json!({
            "jsonrpc": "2.0", "id": 11, "method": "tools/call",
            "params": {
                "name": "step",
                "arguments": {
                    "scene": beacon,
                    "ticks": 5,
                    "replay": "/nonexistent/replay.json"
                }
            }
        }),
        json!({
            "jsonrpc": "2.0", "id": 12, "method": "tools/call",
            "params": {
                "name": "inspect",
                "arguments": {
                    "scene": beacon,
                    "entities": ["drone"]
                }
            }
        }),
        // Passing replay again starts a fresh session from tick 0.
        json!({
            "jsonrpc": "2.0", "id": 13, "method": "tools/call",
            "params": {
                "name": "step",
                "arguments": {
                    "scene": beacon,
                    "ticks": 10,
                    "replay": abilities,
                    "entities": ["drone"]
                }
            }
        }),
        // Filtered inventories on equipment.json: only courier inventory kept, ground filtered out.
        json!({
            "jsonrpc": "2.0", "id": 14, "method": "tools/call",
            "params": {
                "name": "inspect",
                "arguments": {
                    "scene": beacon,
                    "ticks": 40,
                    "replay": equipment,
                    "entities": ["courier"]
                }
            }
        }),
        // Filtered impacts + collisions on impact.toml at tick 20.
        json!({
            "jsonrpc": "2.0", "id": 15, "method": "tools/call",
            "params": {
                "name": "inspect",
                "arguments": {
                    "scene": impact,
                    "ticks": 20,
                    "entities": ["courier"]
                }
            }
        }),
        json!({
            "jsonrpc": "2.0", "id": 16, "method": "tools/call",
            "params": {
                "name": "inspect",
                "arguments": {
                    "scene": impact,
                    "ticks": 20,
                    "entities": ["floor"]
                }
            }
        }),
        // Filtered components on citadel-3d: selecting relic_crystal keeps its component, selecting floor excludes it.
        json!({
            "jsonrpc": "2.0", "id": 17, "method": "tools/call",
            "params": {
                "name": "inspect",
                "arguments": {
                    "scene": citadel,
                    "ticks": 90,
                    "entities": ["relic_crystal"]
                }
            }
        }),
        json!({
            "jsonrpc": "2.0", "id": 18, "method": "tools/call",
            "params": {
                "name": "inspect",
                "arguments": {
                    "scene": citadel,
                    "ticks": 90,
                    "entities": ["floor"]
                }
            }
        }),
    ]);

    // 2: union semantics + missing_entities omitted when empty.
    let union = tool_payload(&responses[1]);
    assert_eq!(union["matched_entities"], 2);
    assert!(union.get("missing_entities").is_none());
    let union_names: Vec<&str> = union["entities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["name"].as_str().unwrap())
        .collect();
    assert_eq!(union_names, vec!["courier", "drone"]);

    // 3: zero matches + deduplicated missing_entities.
    let empty_match = tool_payload(&responses[2]);
    assert_eq!(empty_match["matched_entities"], 0);
    assert_eq!(empty_match["entities"], json!([]));
    assert_eq!(
        empty_match["missing_entities"],
        json!(["ghost_a", "ghost_b"])
    );

    // 4: empty arrays return unfiltered full WorldSnapshot.
    let unfiltered = tool_payload(&responses[3]);
    assert_eq!(unfiltered["entities"].as_array().unwrap().len(), 79);
    assert!(unfiltered.get("total_entities").is_none());
    assert!(unfiltered.get("lighting").is_some());

    // 5: compact: true without selectors returns all 79 compact entities.
    let compact_all = tool_payload(&responses[4]);
    assert_eq!(compact_all["total_entities"], 79);
    assert_eq!(compact_all["matched_entities"], 79);
    assert!(compact_all.get("lighting").is_none());

    // 6: compact: false with selectors keeps full EntitySnapshot fields and omits compact counters.
    let full_filtered = tool_payload(&responses[5]);
    assert_eq!(full_filtered["entities"].as_array().unwrap().len(), 1);
    assert_eq!(full_filtered["entities"][0]["name"], "courier");
    assert!(full_filtered["entities"][0].get("mesh_path").is_some());
    assert!(full_filtered.get("total_entities").is_none());
    assert!(full_filtered.get("missing_entities").is_none());

    // 7-8: incremental step without replay advances tick 95 -> 139 and defeats drone.
    let s1 = tool_payload(&responses[6]);
    assert_eq!(s1["tick"], 95);
    assert_eq!(s1["entities"][0]["combat"]["health"], 3);
    let s2 = tool_payload(&responses[7]);
    assert_eq!(s2["tick"], 139);
    assert_eq!(s2["entities"][0]["combat"]["health"], 0);

    // 9-12: invalid tags, compact, and replay all fail atomically without moving past tick 139.
    for idx in [8, 9, 10] {
        assert_eq!(
            responses[idx]["result"]["isError"], true,
            "expected error for response {idx}: {}",
            responses[idx]
        );
    }
    let preserved = tool_payload(&responses[11]);
    assert_eq!(preserved["tick"], 139);

    // 13: supplying replay again starts a fresh session at tick 10.
    let restarted = tool_payload(&responses[12]);
    assert_eq!(restarted["tick"], 10);

    // 14: filtered inventories keeps only courier.
    let inv = tool_payload(&responses[13]);
    let inv_map = inv["inventories"].as_object().expect("courier inventory");
    assert!(inv_map.contains_key("courier"));
    assert!(!inv_map.contains_key("ground"));

    // 15-16: filtered impacts and collisions keep courier's impact and exclude it when selecting floor.
    let imp_courier = tool_payload(&responses[14]);
    assert_eq!(
        imp_courier["impacts"]["courier"]["current"]["other"],
        json!("ball")
    );
    let imp_floor = tool_payload(&responses[15]);
    assert!(imp_floor.get("impacts").is_none());
    assert!(imp_floor.get("collisions").is_none());

    // 17-18: filtered components on citadel-3d keeps relic_crystal component and omits it when selecting floor.
    let cit_relic = tool_payload(&responses[16]);
    assert_eq!(cit_relic["matched_entities"], 1);
    assert!(
        cit_relic["components"]["relic_crystal"]["pickup"].is_object(),
        "expected relic_crystal pickup component: {}",
        cit_relic
    );
    let cit_floor = tool_payload(&responses[17]);
    assert_eq!(cit_floor["matched_entities"], 1);
    assert!(
        cit_floor.get("components").is_none(),
        "expected components omitted when selecting floor: {}",
        cit_floor
    );
}
