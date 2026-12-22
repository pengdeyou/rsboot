//! **IMPEX 语料对照** ✓（K01~K20 ✓）。

use rsboot_impex::{
    convert, escape_csv, export_table, import_table, is_sensitive_column, Code, ImportResult,
    Options, CODE_COLUMN_COUNT_MISMATCH, CODE_COLUMN_LIMIT_EXCEEDED, CODE_INTERNAL,
    CODE_INVALID_TYPE, CODE_OK, CODE_REQUIRED_MISSING, CODE_ROW_LIMIT_EXCEEDED, CSV_QUOTE,
    CSV_SEPARATOR, DATE_FORMAT, LINE_SEPARATOR, MAX_COLUMNS, MAX_ROWS,
};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;

/// 读语料 ✓。
fn corpus() -> Value {
    let raw = fs::read_to_string("testdata/impex_corpus/impex_corpus.json")
        .expect("读不到语料 impex_corpus.json");
    serde_json::from_str(&raw).expect("语料不是合法 JSON")
}

/// 取段落 ✓。
fn items(data: &Value, section: &str) -> Vec<Value> {
    data.get(section)
        .and_then(|node| node.as_array())
        .cloned()
        .unwrap_or_default()
}

/// 取字符串 ✓。
fn str(item: &Value, key: &str) -> String {
    item.get(key).and_then(|node| node.as_str()).unwrap_or("").to_string()
}

/// 取布尔 ✓。
fn flag(item: &Value, key: &str) -> bool {
    item.get(key).and_then(|node| node.as_bool()).unwrap_or(false)
}

/// 取数字 ✓。
fn number(item: &Value, key: &str) -> i64 {
    item.get(key).and_then(|node| node.as_i64()).unwrap_or(0)
}

/// 取字符串列表 ✓。
fn text_list(item: &Value, key: &str) -> Vec<String> {
    item.get(key)
        .and_then(|node| node.as_array())
        .map(|list| {
            list.iter()
                .map(|entry| entry.as_str().unwrap_or("").to_string())
                .collect()
        })
        .unwrap_or_default()
}

/// 取二维行 ✓。
fn row_list(item: &Value, key: &str) -> Vec<Vec<String>> {
    item.get(key)
        .and_then(|node| node.as_array())
        .map(|list| {
            list.iter()
                .map(|row| {
                    row.as_array()
                        .map(|cells| {
                            cells
                                .iter()
                                .map(|cell| cell.as_str().unwrap_or("").to_string())
                                .collect()
                        })
                        .unwrap_or_default()
                })
                .collect()
        })
        .unwrap_or_default()
}

/// 按语料造**选项** ✓。
fn options(item: &Value) -> Options {
    let mut options = Options {
        required: text_list(item, "required"),
        types: BTreeMap::new(),
        max_rows: number(item, "max_rows").max(0) as usize,
        max_columns: number(item, "max_columns").max(0) as usize,
        keep_whitespace: flag(item, "keep_whitespace"),
        lowercase: flag(item, "lowercase"),
        sensitive: text_list(item, "sensitive"),
    };
    if let Some(object) = item.get("types").and_then(|node| node.as_object()) {
        for (key, value) in object {
            options
                .types
                .insert(key.clone(), value.as_str().unwrap_or("").to_string());
        }
    }
    options
}

/// 核对**类型转换** ✓（K03/K15/K16 ✓）。
#[test]
fn corpus_convert() {
    let data = corpus();
    for item in items(&data, "convert_cases") {
        let id = str(&item, "id");
        let (value, code) = convert(&str(&item, "value"), &str(&item, "kind"));
        assert_eq!(code == CODE_OK, flag(&item, "expect_valid"), "{} 转换", id);
        if item.get("expect_value").is_some() {
            assert_eq!(value, str(&item, "expect_value"), "{} 值", id);
        }
    }
}

/// 核对**导入** ✓（K01~K10/K17/K18 ✓）。
#[test]
fn corpus_import() {
    let data = corpus();
    for item in items(&data, "import_cases") {
        let id = str(&item, "id");
        let result: ImportResult = import_table(
            &text_list(&item, "header"),
            &row_list(&item, "rows"),
            &options(&item),
        );
        if item.get("expect_code").is_some() {
            assert_eq!(result.code, str(&item, "expect_code"), "{} 码", id);
            continue;
        }
        let expected = row_list(&item, "expect_rows");
        assert_eq!(result.rows.len(), expected.len(), "{} 行数", id);
        for (index, row) in expected.iter().enumerate() {
            assert_eq!(result.rows[index], *row, "{} 第 {} 行", id, index);
        }
        assert_eq!(result.total() as i64, number(&item, "expect_total"), "{} 总数", id);
        assert_eq!(
            result.errors.len() as i64,
            number(&item, "expect_errors"),
            "{} 错误数",
            id
        );
        if item.get("expect_error_row").is_some() && !result.errors.is_empty() {
            assert_eq!(
                result.errors[0].row as i64,
                number(&item, "expect_error_row"),
                "{} 错误行号",
                id
            );
        }
        if item.get("expect_error_column").is_some() && !result.errors.is_empty() {
            assert_eq!(
                result.errors[0].column,
                str(&item, "expect_error_column"),
                "{} 错误列",
                id
            );
        }
    }
}

/// 核对**导出** ✓（K11~K19 ✓）。
#[test]
fn corpus_export() {
    let data = corpus();
    for item in items(&data, "export_cases") {
        let id = str(&item, "id");
        let got = export_table(
            &text_list(&item, "header"),
            &row_list(&item, "rows"),
            &options(&item),
        );
        assert_eq!(got, str(&item, "expect"), "{} 导出", id);
    }
}

/// 核对**转义** ✓（K13 ✓）。
#[test]
fn corpus_escape() {
    assert_eq!(escape_csv("xy"), "xy");
    assert_eq!(escape_csv("x,y"), "\"x,y\"");
    assert_eq!(escape_csv("x\"y"), "\"x\"\"y\"");
}

/// 核对**默认值与常量** ✓（K05/K07/K08/K11/K15/K19/K20 ✓）。
#[test]
fn corpus_defaults() {
    let data = corpus();
    let node = data.get("defaults_case").expect("语料缺 defaults_case");
    assert_eq!(number(node, "max_rows"), MAX_ROWS as i64, "行数上限");
    assert_eq!(number(node, "max_columns"), MAX_COLUMNS as i64, "列数上限");
    assert_eq!(node.get("date_format").and_then(|node| node.as_str()).unwrap_or(""), DATE_FORMAT, "日期格式");
    assert_eq!(node.get("csv_separator").and_then(|node| node.as_str()).unwrap_or(""), CSV_SEPARATOR, "CSV 分隔符");
    assert_eq!(node.get("csv_quote").and_then(|node| node.as_str()).unwrap_or(""), CSV_QUOTE, "CSV 引号");
    assert_eq!(
        node.get("csv_line_separator").and_then(|node| node.as_str()).unwrap_or(""),
        LINE_SEPARATOR,
        "行分隔符"
    );
    if let Some(list) = node.get("sensitive_columns").and_then(|node| node.as_array()) {
        for key in list {
            assert!(is_sensitive_column(key.as_str().unwrap_or("")), "应判为敏感");
        }
    }
    let codes: Vec<Code> = vec![
        CODE_OK,
        CODE_ROW_LIMIT_EXCEEDED,
        CODE_COLUMN_LIMIT_EXCEEDED,
        CODE_INVALID_TYPE,
        CODE_REQUIRED_MISSING,
        CODE_COLUMN_COUNT_MISMATCH,
        CODE_INTERNAL,
    ];
    if let Some(list) = node.get("expect_codes").and_then(|node| node.as_array()) {
        for code in list {
            assert!(codes.contains(&code.as_str().unwrap_or("")), "缺错误码");
        }
    }
}
