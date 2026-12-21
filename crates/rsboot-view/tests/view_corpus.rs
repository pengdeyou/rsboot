//! 家族 View 规范 V01~V17 语料对照：同一模板 + 同一数据 → 字节一致。
//! 语料基准：gboot-core/testdata/view_corpus/view_corpus.json（本仓副本 view_corpus/corpus.json）。

use rsboot_view::{vrender, VOptions};
use serde_json::Value;

#[test]
fn all_cases_match_golden_output() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../view_corpus/corpus.json");
    let text = std::fs::read_to_string(path).expect("语料缺失 view_corpus/corpus.json");
    let doc: Value = serde_json::from_str(&text).expect("语料解析失败");
    let cases = doc.get("cases").and_then(Value::as_array).expect("cases 为空");
    assert!(!cases.is_empty(), "cases 为空");

    let mut failed = Vec::new();
    let mut passed = 0usize;
    for c in cases {
        let id = c["id"].as_str().unwrap_or("?");
        let covers = c["covers"].as_str().unwrap_or("?");
        let template = c["template"].as_str().unwrap_or("");
        let expect = c["expect"].as_str().unwrap_or("");
        let env = c.get("env").and_then(Value::as_str).unwrap_or("");
        let autoescape = env != "no_autoescape";

        let data = c.get("data").cloned().unwrap_or(Value::Null);
        let mut opts = VOptions {
            autoescape,
            ..Default::default()
        };
        if let Some(tpls) = c.get("templates").and_then(Value::as_object) {
            for (k, v) in tpls {
                opts.templates.insert(k.clone(), v.as_str().unwrap_or("").to_string());
            }
        }

        match vrender(template, &data, &opts) {
            Ok(got) if got == expect => passed += 1,
            Ok(got) => failed.push(format!(
                "{} [{}] {}: 期望 {:?} 实际 {:?}",
                id,
                covers,
                c["title"].as_str().unwrap_or(""),
                expect,
                got
            )),
            Err(e) => failed.push(format!("{} [{}] 渲染异常: {}", id, covers, e)),
        }
    }
    assert!(failed.is_empty(), "View 语料不一致:\n{}", failed.join("\n"));
    assert_eq!(cases.len(), passed, "View 语料通过数");
}
