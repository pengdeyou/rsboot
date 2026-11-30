//! 结果旁路（Scrapy 里叫 Pipeline）。
//!
//! handler 负责"下一步抓什么"，sink 负责"抓到的怎么落地"——两件事分开，
//! 是因为它们生命周期不同：handler 是纯函数式的决策，sink 往往带着文件句柄、
//! 数据库连接这类有状态的东西，而且多个 worker 要共享同一个。
//!
//! 自带一个 [`JsonlSink`]：一行一页 JSON，`jq` / DuckDB / 任何日志系统都能直接吃。
//! 这是零依赖能做到的最小可用落盘格式（CSV 会被正文里的逗号和换行毁掉，
//! 自定义分隔符又没人认）。

#[path = "Sink.rs"]
pub mod sink;
pub use sink::Sink;
#[path = "JsonlSink.rs"]
pub mod jsonl_sink;
pub use jsonl_sink::JsonlSink;
#[path = "CollectSink.rs"]
pub mod collect_sink;
pub use collect_sink::CollectSink;

use std::fs::File;

use std::io::Write;

use std::path::Path;

use std::sync::atomic::{AtomicUsize, Ordering};

use std::sync::Mutex;

use crate::url::Url;

use crate::Page;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::html::Document;

    fn page(url: &str, title: &str, text: &str) -> Page {
        Page {
            url: Url::parse(url).unwrap(),
            status: 200,
            depth: 1,
            title: title.to_string(),
            description: "d\"esc".to_string(),
            canonical: None,
            doc: Document {
                text: text.to_string(),
                ..Default::default()
            },
            body_len: 10,
            elapsed: std::time::Duration::from_millis(3),
        }
    }

    #[test]
    fn json_escapes_quotes_and_newlines() {
        let p = page("http://a.com/x?q=1", "标\"题", "第一行\n第二行\t制表");
        let j = p.to_json();
        assert!(j.starts_with("{\"url\":\"http://a.com/x?q=1\""), "{j}");
        assert!(j.contains("标\\\"题"), "{j}");
        assert!(j.contains("第一行\\n第二行\\t制表"), "{j}");
        assert!(j.contains("\"canonical\":null"), "{j}");
        assert!(j.ends_with('}'));
    }

    #[test]
    fn json_truncates_text() {
        let long = "a".repeat(Page::JSON_TEXT_LIMIT + 100);
        let j = page("http://a.com/", "", &long).to_json();
        assert!(j.contains(&"a".repeat(Page::JSON_TEXT_LIMIT)));
        assert!(!j.contains(&"a".repeat(Page::JSON_TEXT_LIMIT + 1)));
    }

    #[test]
    fn control_chars_become_u_escapes() {
        let j = crate::json_string("\u{1}\u{1f}");
        assert_eq!(j, "\"\\u0001\\u001f\"");
    }

    #[test]
    fn jsonl_sink_writes_one_line_per_row() {
        let dir = std::env::temp_dir().join(format!("claw-jsonl-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("out.jsonl");
        let sink = JsonlSink::create(&path).unwrap();
        sink.on_page(&page("http://a.com/1", "一", "正文"));
        sink.on_page(&page("http://a.com/2", "二", "正文"));
        sink.on_error(&Url::parse("http://a.com/3").unwrap(), "connect refused");
        assert_eq!(sink.rows(), 3);
        assert_eq!(sink.failed(), 0);
        let content = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = content.lines().collect();
        assert_eq!(lines.len(), 3);
        assert!(lines[0].contains("\"title\":\"一\""));
        assert!(lines[2].contains("\"error\":\"connect refused\""));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn collect_sink_keeps_pages() {
        let s = CollectSink::new();
        s.on_page(&page("http://a.com/", "t", "x"));
        s.on_error(&Url::parse("http://a.com/bad").unwrap(), "e");
        assert_eq!(s.pages().len(), 1);
        assert_eq!(s.errors().len(), 1);
    }
}
