//! Runs the real binary, because the sandbox can't be undone within a test.
#![cfg(target_os = "linux")]

use std::{
    io::{Read, Write},
    process::{Command, Stdio},
};

const SERVER: &str = env!("CARGO_BIN_EXE_mapf-server");

/// Prebuilt `solvers/mapf-test-component`: every agent waits at its start.
const TEST_COMPONENT: &[u8] = include_bytes!("../../solvers/mapf-test-component/component.wasm");

#[test]
fn sandbox_blocks_access_to_the_system() {
    let output = Command::new(SERVER).arg("check-sandbox").output().unwrap();
    assert!(output.status.success(), "{output:?}");
}

fn run_one(wasm: &[u8]) -> (serde_json::Value, Vec<u8>) {
    let request = r#"{"map":{"width":4,"height":4,"tiles":[1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1]},
        "starts":[{"x":1,"y":2}],"goals":[{"x":1,"y":2}],
        "timeout_secs":30,"instruction_limit":1000000000,"memory_mb":64}"#;
    let mut child = Command::new(SERVER)
        .arg("run-one")
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    for part in [request.as_bytes(), wasm] {
        stdin.write_all(&(part.len() as u64).to_le_bytes()).unwrap();
        stdin.write_all(part).unwrap();
    }
    let mut answer = Vec::new();
    child
        .stdout
        .take()
        .unwrap()
        .read_to_end(&mut answer)
        .unwrap();
    assert!(child.wait().unwrap().success());

    let length = u64::from_le_bytes(answer[..8].try_into().unwrap()) as usize;
    let header = serde_json::from_slice(&answer[8..8 + length]).unwrap();
    (header, answer[8 + length..].to_vec())
}

#[test]
fn runs_a_solver_inside_the_sandbox() {
    let (header, steps) = run_one(TEST_COMPONENT);
    assert_eq!(header["error"], serde_json::Value::Null);
    assert_eq!(header["path_lengths"], serde_json::json!([2]));
    assert_eq!(steps, [1, 0, 0, 0, 2, 0, 0, 0].repeat(2));
}

#[test]
fn reports_an_invalid_solver() {
    let (header, _) = run_one(b"not a solver");
    let error = header["error"].as_str().unwrap();
    assert!(error.contains("Failed to load WASM component"), "{error}");
}
