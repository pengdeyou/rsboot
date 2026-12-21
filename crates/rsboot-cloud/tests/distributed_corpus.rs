//! 分布式事务 / 锁语料对照 ✓（D01~D20 ✓）。
//!
//! 与 Go / Java / PHP / Python 跑**同一份语料** ✓ ——
//! 同一操作序列必须产生**同样的阶段序列** ✓。

use std::sync::Arc;
use std::time::Duration;

use rsboot_cloud::distributed::{
    LockHandle, MemoryLock, MemoryTxLog, Saga, SagaState, SagaStep, Tcc, TccParticipant, TccResult,
    TxLog,
};
use serde_json::Value;

/// 语料文件路径 ✓。
const CORPUS_PATH: &str = "testdata/distributed_corpus/distributed_corpus.json";

/// 读语料 ✓。
fn corpus() -> Value {
    let raw = std::fs::read_to_string(CORPUS_PATH)
        .unwrap_or_else(|e| panic!("读不到语料 {CORPUS_PATH}: {e}"));
    serde_json::from_str(&raw).expect("语料不是合法 JSON")
}

/// 把日志映射成**阶段序列** ✓（各语言格式不同 ✓ 阶段语义相同 ✓）。
fn map_phases(log: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in log {
        if line.starts_with("try-failed:") {
            out.push("try-failed".to_string());
        } else if line.starts_with("confirm-failed:") {
            out.push("confirm-failed".to_string());
        } else if line.starts_with("try:") {
            out.push("try".to_string());
        } else if line.starts_with("confirm:") {
            out.push("confirm".to_string());
        } else if line.starts_with("cancel:") {
            out.push("cancel".to_string());
        } else if line.starts_with("compensate-failed:") {
            out.push("compensate-failed".to_string());
        } else if line.starts_with("compensated:") {
            out.push("compensated".to_string());
        } else if line.starts_with("done:") {
            out.push("done".to_string());
        } else if line.starts_with("failed:") {
            out.push("failed".to_string());
        } else if line == "committed" {
            out.push("committed".to_string());
        } else if line == "rolled-back" {
            out.push("rolled-back".to_string());
        } else if line == "compensated" {
            out.push("compensated".to_string());
        } else if line == "partial" {
            out.push("partial".to_string());
        } else if line == "done" {
            out.push("done".to_string());
        }
    }
    out
}

/// 语料里的期望阶段序列 ✓。
fn expect_phases(item: &Value) -> Vec<String> {
    item["expect_phases"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .map(|v| v.as_str().unwrap_or_default().to_string())
                .collect()
        })
        .unwrap_or_default()
}

/// 把语料的 ok/fail 转成回调 ✓。
fn outcome(value: Option<&str>) -> Option<Box<dyn Fn() -> Result<(), String> + Send + Sync>> {
    match value {
        None => None,
        Some("fail") => Some(Box::new(|| Err("failed".to_string()))),
        Some(_) => Some(Box::new(|| Ok(()))),
    }
}

/// 逐条核对锁行为 ✓（D01~D06 ✓）。
#[test]
fn corpus_lock() {
    let file = corpus();
    for item in file["lock_cases"].as_array().expect("lock_cases") {
        let id = item["id"].as_str().unwrap_or_default();
        let lock = Arc::new(MemoryLock::new(Duration::from_millis(500)));
        let mut acquired: Vec<bool> = Vec::new();
        let mut locked: Vec<bool> = Vec::new();
        let mut handle: Option<LockHandle> = None;

        for operation in item["operations"].as_array().expect("operations") {
            let text = operation.as_str().unwrap_or_default();
            let (kind, key) = match text.split_once(':') {
                Some((k, v)) => (k, v.to_string()),
                None => (text, "k".to_string()),
            };
            match kind {
                "try" => {
                    let taken = lock.try_lock(&key);
                    acquired.push(taken.is_some());
                    handle = taken;
                }
                "release" => {
                    if let Some(h) = handle.take() {
                        h.unlock();
                    }
                }
                "expire" => {
                    // D03：手动推进租约到已过期 ✓
                    lock.expire(&key);
                }
                "locked" => {
                    locked.push(lock.locked(&key));
                }
                _ => {}
            }
        }

        if let Some(expected) = item.get("expect_acquired").and_then(|v| v.as_array()) {
            let want: Vec<bool> = expected.iter().map(|v| v.as_bool().unwrap_or(false)).collect();
            assert_eq!(want, acquired, "{id} 放行结果");
        }
        if let Some(expected) = item.get("expect_locked").and_then(|v| v.as_array()) {
            let want: Vec<bool> = expected.iter().map(|v| v.as_bool().unwrap_or(false)).collect();
            assert_eq!(want, locked, "{id} 锁可见性");
        }
    }
}

/// 逐条核对 TCC 行为 ✓（D07~D12 ✓）。
#[test]
fn corpus_tcc() {
    let file = corpus();
    for item in file["tcc_cases"].as_array().expect("tcc_cases") {
        let id = item["id"].as_str().unwrap_or_default();
        let log = Arc::new(MemoryTxLog::new());
        let mut tcc = Tcc::new("corpus").log(log.clone());
        for participant in item["participants"].as_array().expect("participants") {
            let name = participant["name"].as_str().unwrap_or_default().to_string();
            let try_fn = outcome(participant.get("try").and_then(|v| v.as_str()));
            let confirm_fn = outcome(participant.get("confirm").and_then(|v| v.as_str()));
            let cancel_fn = outcome(participant.get("cancel").and_then(|v| v.as_str()));
            tcc = tcc.participant(TccParticipant {
                name,
                try_fn,
                confirm_fn,
                cancel_fn,
            });
        }
        let (state, _error) = tcc.execute("tx-1");
        let expected_state = item["expect_state"].as_str().unwrap_or_default();
        let actual = match state {
            TccResult::Committed => "committed",
            TccResult::RolledBack => "rolled-back",
        };
        assert_eq!(expected_state, actual, "{id} 终态");
        assert_eq!(
            expect_phases(item),
            map_phases(&log.entries("tx-1")),
            "{id} 阶段序列"
        );
    }
}

/// 逐条核对 Saga 行为 ✓（D13~D17 ✓）。
#[test]
fn corpus_saga() {
    let file = corpus();
    for item in file["saga_cases"].as_array().expect("saga_cases") {
        let id = item["id"].as_str().unwrap_or_default();
        let log = Arc::new(MemoryTxLog::new());
        let mut saga = Saga::new("corpus").log(log.clone());
        if item["idempotent_compensation"].as_bool().unwrap_or(false) {
            saga = saga.idempotent_compensation(true);
        }
        for step in item["steps"].as_array().expect("steps") {
            let name = step["name"].as_str().unwrap_or_default().to_string();
            let action = outcome(step.get("action").and_then(|v| v.as_str()))
                .expect("Saga 步骤必须有动作 ✓");
            let compensation = outcome(step.get("compensation").and_then(|v| v.as_str()))
                .expect("Saga 步骤必须有补偿 ✓");
            saga = saga.step(SagaStep {
                name,
                action,
                compensation,
            });
        }
        let (state, _error) = saga.run("corpus");
        let actual = match state {
            SagaState::Done => "done",
            SagaState::Compensated => "compensated",
            SagaState::Partial => "partial",
        };
        assert_eq!(
            item["expect_state"].as_str().unwrap_or_default(),
            actual,
            "{id} 终态"
        );
        assert_eq!(
            expect_phases(item),
            map_phases(&log.entries("corpus")),
            "{id} 阶段序列"
        );
    }
}

/// 逐条核对失败信息 ✓（D20 ✓）。
#[test]
fn corpus_error() {
    let file = corpus();
    for item in file["error_cases"].as_array().expect("error_cases") {
        let id = item["id"].as_str().unwrap_or_default();
        let message = if item["kind"].as_str().unwrap_or_default() == "tcc" {
            let mut tcc = Tcc::new("corpus");
            for participant in item["participants"].as_array().expect("participants") {
                let name = participant["name"].as_str().unwrap_or_default().to_string();
                let try_fn = outcome(participant.get("try").and_then(|v| v.as_str()));
                let confirm_fn = outcome(participant.get("confirm").and_then(|v| v.as_str()));
                let cancel_fn = outcome(participant.get("cancel").and_then(|v| v.as_str()));
                tcc = tcc.participant(TccParticipant {
                    name,
                    try_fn,
                    confirm_fn,
                    cancel_fn,
                });
            }
            let (_state, error) = tcc.execute("tx-err");
            error.unwrap_or_default()
        } else {
            let mut saga = Saga::new("corpus");
            for step in item["steps"].as_array().expect("steps") {
                let name = step["name"].as_str().unwrap_or_default().to_string();
                let action = outcome(step.get("action").and_then(|v| v.as_str()))
                    .expect("Saga 步骤必须有动作 ✓");
                let compensation = outcome(step.get("compensation").and_then(|v| v.as_str()))
                    .expect("Saga 步骤必须有补偿 ✓");
                saga = saga.step(SagaStep {
                    name,
                    action,
                    compensation,
                });
            }
            let (_state, error) = saga.run("corpus");
            error.unwrap_or_default()
        };
        assert!(!message.is_empty(), "{id} 应有错误信息");
        for want in item["expect_error_contains"]
            .as_array()
            .expect("expect_error_contains")
        {
            let needle = want.as_str().unwrap_or_default();
            assert!(
                message.contains(needle),
                "{id}：错误信息应含 {needle}，实际 {message}"
            );
        }
    }
}
