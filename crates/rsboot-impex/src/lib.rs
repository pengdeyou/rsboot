//! **导入导出**的跨语言统一抽象 ✓。
//!
//! 语义基准：家族规范 `gboot-core/docs/IMPEX-BEHAVIOR.md`（K01~K20 ✓）。
//!
//! 设计要点 ✓：
//!   - 核心只处理**表格数据**（表头 + 行）✓ —— CSV / Excel 由各语言库承担 ✓
//!   - 解析与导出都是**纯函数** ✓ —— 可逐字对照 ✓

use std::collections::{BTreeMap, HashSet};

/// **统一结果码** ✓（K20 ✓ —— 字符串值跨语言完全一致 ✓）。
pub type Code = &'static str;

/// 成功 ✓。
pub const CODE_OK: Code = "OK";
/// 行数超限 ✓。
pub const CODE_ROW_LIMIT_EXCEEDED: Code = "ROW_LIMIT_EXCEEDED";
/// 列数超限 ✓。
pub const CODE_COLUMN_LIMIT_EXCEEDED: Code = "COLUMN_LIMIT_EXCEEDED";
/// 类型转换失败 ✓。
pub const CODE_INVALID_TYPE: Code = "INVALID_TYPE";
/// 必填缺失 ✓。
pub const CODE_REQUIRED_MISSING: Code = "REQUIRED_MISSING";
/// 列数不一致 ✓。
pub const CODE_COLUMN_COUNT_MISMATCH: Code = "COLUMN_COUNT_MISMATCH";
/// 内部错误 ✓。
pub const CODE_INTERNAL: Code = "INTERNAL";

/// 数据行上限 ✓。
pub const MAX_ROWS: usize = 10000;
/// 列数上限 ✓。
pub const MAX_COLUMNS: usize = 256;
/// 导出日期格式 ✓。
pub const DATE_FORMAT: &str = "yyyy-MM-dd";
/// CSV 分隔符 ✓。
pub const CSV_SEPARATOR: &str = ",";
/// CSV 引号 ✓。
pub const CSV_QUOTE: &str = "\"";
/// 行分隔符 ✓。
pub const LINE_SEPARATOR: &str = "\n";

/// 敏感列集合 ✓（K19 ✓）。
pub const SENSITIVE_COLUMNS: [&str; 8] = [
    "password",
    "passwd",
    "secret",
    "token",
    "idcard",
    "id_card",
    "bankcard",
    "bank_card",
];

/// 判 **列是否敏感** ✓（K19 ✓）。
pub fn is_sensitive_column(name: &str) -> bool {
    let lower = name.trim().to_lowercase();
    SENSITIVE_COLUMNS.contains(&lower.as_str())
}

/// **选项** ✓。
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// 必填列 ✓（K04 ✓）。
    pub required: Vec<String>,
    /// 列类型映射 ✓（K03 ✓）。
    pub types: BTreeMap<String, String>,
    /// 行数上限 ✓ —— 0 表示用默认值 ✓。
    pub max_rows: usize,
    /// 列数上限 ✓ —— 0 表示用默认值 ✓。
    pub max_columns: usize,
    /// 为 true 时**保留原始空白** ✓（K17 ✓）。
    pub keep_whitespace: bool,
    /// 为 true 时**转小写** ✓（K18 ✓）。
    pub lowercase: bool,
    /// 额外敏感列 ✓（K19 ✓）。
    pub sensitive: Vec<String>,
}

/// **行错误** ✓（K05 ✓）。
#[derive(Debug, Clone)]
pub struct RowError {
    /// 行号 ✓ —— **从 2 开始** ✓。
    pub row: usize,
    /// 列名 ✓。
    pub column: String,
    /// 错误码 ✓。
    pub code: Code,
}

/// **导入结果** ✓（K06 ✓）。
#[derive(Debug, Clone, Default)]
pub struct ImportResult {
    /// 成功行 ✓。
    pub rows: Vec<Vec<String>>,
    /// 错误行 ✓。
    pub errors: Vec<RowError>,
    /// 整体结果码 ✓。
    pub code: Code,
}

impl ImportResult {
    /// 成功行数 ✓。
    pub fn total(&self) -> usize {
        self.rows.len()
    }
}

/// 转换**单个值** ✓（K03/K15/K16 ✓）。
pub fn convert(value: &str, kind: &str) -> (String, Code) {
    let trimmed = value.trim();
    match kind.trim().to_lowercase().as_str() {
        "int" => match trimmed.parse::<i64>() {
            Ok(number) => (number.to_string(), CODE_OK),
            Err(_) => (String::new(), CODE_INVALID_TYPE),
        },
        "float" => match trimmed.parse::<f64>() {
            Ok(number) => {
                if number == number.trunc() && number.is_finite() {
                    (format!("{}", number as i64), CODE_OK)
                } else {
                    (format!("{}", number), CODE_OK)
                }
            }
            Err(_) => (String::new(), CODE_INVALID_TYPE),
        },
        "bool" => match trimmed.to_lowercase().as_str() {
            "true" | "yes" | "1" => ("true".to_string(), CODE_OK),
            "false" | "no" | "0" => ("false".to_string(), CODE_OK),
            _ => (String::new(), CODE_INVALID_TYPE),
        },
        "date" => match normalize_date(trimmed) {
            Some(value) => (value, CODE_OK),
            None => (String::new(), CODE_INVALID_TYPE),
        },
        _ => (trimmed.to_string(), CODE_OK),
    }
}

/// 归一**日期** ✓（K15 ✓）。
fn normalize_date(raw: &str) -> Option<String> {
    if raw.chars().count() != 10 {
        return None;
    }
    let mut value = raw.to_string();
    let chars: Vec<char> = value.chars().collect();
    if chars[4] == '/' && chars[7] == '/' {
        value = format!("{}-{}-{}", &value[0..4], &value[5..7], &value[8..10]);
    }
    let chars: Vec<char> = value.chars().collect();
    if chars[4] != '-' || chars[7] != '-' {
        return None;
    }
    for index in [0usize, 1, 2, 3, 5, 6, 8, 9] {
        if !chars[index].is_ascii_digit() {
            return None;
        }
    }
    let month = &value[5..7];
    let day = &value[8..10];
    if month < "01" || month > "12" || day < "01" || day > "31" {
        return None;
    }
    Some(value)
}

/// 判**是否空行** ✓（K09 ✓）。
fn is_blank_row(row: &[String]) -> bool {
    row.iter().all(|item| item.trim().is_empty())
}

/// 判**列是否敏感** ✓（K19 ✓ —— 内置 + 额外 ✓）。
fn is_sensitive(name: &str, options: &Options) -> bool {
    if is_sensitive_column(name) {
        return true;
    }
    options
        .sensitive
        .iter()
        .any(|item| item.trim().eq_ignore_ascii_case(name.trim()))
}

/// 解析**表格** ✓（K01~K10/K17/K18 ✓）。
pub fn import_table(
    header: &[String],
    rows: &[Vec<String>],
    options: &Options,
) -> ImportResult {
    let mut result = ImportResult {
        code: CODE_OK,
        ..Default::default()
    };
    let max_rows = if options.max_rows > 0 {
        options.max_rows
    } else {
        MAX_ROWS
    };
    let max_columns = if options.max_columns > 0 {
        options.max_columns
    } else {
        MAX_COLUMNS
    };
    if header.len() > max_columns {
        result.code = CODE_COLUMN_LIMIT_EXCEEDED;
        return result;
    }
    if rows.len() > max_rows {
        result.code = CODE_ROW_LIMIT_EXCEEDED;
        return result;
    }
    let required: HashSet<&String> = options.required.iter().collect();
    for (index, row) in rows.iter().enumerate() {
        let row_number = index + 2;
        if is_blank_row(row) {
            continue;
        }
        if row.len() != header.len() {
            result.errors.push(RowError {
                row: row_number,
                column: String::new(),
                code: CODE_COLUMN_COUNT_MISMATCH,
            });
            continue;
        }
        let mut values: Vec<String> = Vec::with_capacity(header.len());
        let mut failed = false;
        for (column, name) in header.iter().enumerate() {
            let mut raw = row.get(column).cloned().unwrap_or_default();
            if !options.keep_whitespace {
                raw = raw.trim().to_string();
            }
            if options.lowercase {
                raw = raw.to_lowercase();
            }
            if let Some(kind) = options.types.get(name) {
                if !kind.is_empty() {
                    let (converted, code) = convert(&raw, kind);
                    if code != CODE_OK {
                        result.errors.push(RowError {
                            row: row_number,
                            column: name.clone(),
                            code: CODE_INVALID_TYPE,
                        });
                        failed = true;
                        break;
                    }
                    raw = converted;
                }
            }
            if required.contains(name) && raw.trim().is_empty() {
                result.errors.push(RowError {
                    row: row_number,
                    column: name.clone(),
                    code: CODE_REQUIRED_MISSING,
                });
                failed = true;
                break;
            }
            values.push(raw);
        }
        if !failed {
            result.rows.push(values);
        }
    }
    result
}

/// 转义 **CSV 值** ✓（K13 ✓）。
pub fn escape_csv(value: &str) -> String {
    if !value.contains([',', '"', '\n', '\r']) {
        return value.to_string();
    }
    format!(
        "{}{}{}",
        CSV_QUOTE,
        value.replace(CSV_QUOTE, &format!("{}{}", CSV_QUOTE, CSV_QUOTE)),
        CSV_QUOTE
    )
}

/// 导出 **CSV 文本** ✓（K11~K19 ✓）。
pub fn export_table(header: &[String], rows: &[Vec<String>], options: &Options) -> String {
    let mut lines: Vec<String> = Vec::with_capacity(rows.len() + 1);
    let head: Vec<String> = header.iter().map(|name| escape_csv(name)).collect();
    lines.push(head.join(CSV_SEPARATOR));
    for row in rows {
        let mut cells: Vec<String> = Vec::with_capacity(header.len());
        for (column, name) in header.iter().enumerate() {
            let mut value = row.get(column).cloned().unwrap_or_default();
            if !options.keep_whitespace {
                value = value.trim().to_string();
            }
            if is_sensitive(name, options) {
                value = "***".to_string();
            } else if let Some(kind) = options.types.get(name) {
                if !kind.is_empty() {
                    let (converted, code) = convert(&value, kind);
                    if code == CODE_OK {
                        value = converted;
                    }
                }
            }
            cells.push(escape_csv(&value));
        }
        lines.push(cells.join(CSV_SEPARATOR));
    }
    lines.join(LINE_SEPARATOR)
}
