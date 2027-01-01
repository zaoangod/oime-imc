//! `oime_imc` 使用示例，演示 README 中的解析、查询和错误处理用法。
//!
//! 使用 `cargo run --example usage` 运行。示例输入固定，成功路径用 `unwrap()` 验证预期。
//! 处理用户文件时，可以用 `?` 将解析错误交给调用方，并用 `and_then` 查询可能缺失的字段。
//! 末尾的括号错配和重复键错误都是刻意构造的示例。

use oime_imc::{ErrorKind, Value, parse};

fn main() {
    basic_lookup();
    iterate_document();
    read_object_and_array();
    match_on_value();
    error_handling();
    println!("所有示例运行通过");
}

/// 按键查找文本、整数和浮点数。
fn basic_lookup() {
    // 外层的 r#"..."# 让 Rust 原样传入配置文本，内层的引号由 Imc 解析器处理。
    let document = parse(
        r#"
name = "ice"
version = "20260712"
path = 'C:\temp\new'
pattern = '^\d{4}-\d{2}-\d{2}$'
max_items = 5
threshold = 0.25
"#,
    )
    .unwrap();

    assert_eq!(document.get("name").unwrap().as_str().unwrap(), "ice");
    assert_eq!(document.get("version").unwrap().as_str().unwrap(), "20260712");
    // 单引号原始字符串保留反斜杠，适合书写 Windows 路径和正则表达式。
    assert_eq!(document.get("path").unwrap().as_str(), Some(r"C:\temp\new"));
    assert_eq!(document.get("pattern").unwrap().as_str(), Some(r"^\d{4}-\d{2}-\d{2}$"));
    // as_float 只接受浮点值。若字段允许写成整数或小数，用 as_number 统一读取。
    assert_eq!(document.get("threshold").and_then(Value::as_float), Some(0.25));
    assert_eq!(document.get("max_items").and_then(Value::as_float), None);
    assert_eq!(document.get("max_items").and_then(Value::as_number), Some(5.0));
    // get 返回 None 表示键不存在。先取出 Value，便能进一步判断是否类型不符。
    assert!(document.get("missing").is_none());
}

/// 遍历全部顶层键值对（保持出现顺序）。
fn iterate_document() {
    let document = parse(
        r#"
# Rime dictionary
# encoding: utf-8
name = "ice"
version = "20260712"
sort = "by_weight"
column = [ "text", "code", "weight" ]
import_table = [ "base" ]
style = {
    color = "rabbit"
}
"#,
    )
    .unwrap();

    for (key, value) in document.iter() {
        println!("{key} = {value:?}");
    }

    let key_list: Vec<&str> = document.iter().map(|(key, _)| key).collect();
    assert_eq!(key_list, vec!["name", "version", "sort", "column", "import_table", "style"]);
    assert_eq!(document.len(), 6);
}

/// 读取嵌套对象与数组。
fn read_object_and_array() {
    let document = parse(
        r#"
lib = {
    version = "v1.0",
    path = "/home/lib",
}
list = ["item8848", "item1234"]
table = [
    { name = "base" },
    /* 暂时停用以下两张表
    { name = "test" },
    { name = "debug" },
    */
    { name = "ext" },
]
"#,
    )
    .unwrap();

    // 每次 get 只查询当前层。先取出 lib 对象，再读取它的直接成员。
    let library = document.get("lib").unwrap();
    assert_eq!(library.get("version").and_then(Value::as_str), Some("v1.0"));
    assert_eq!(library.get("path").and_then(Value::as_str), Some("/home/lib"));

    // 此处已知数组非空。长度不确定时可用 list.first().and_then(Value::as_str)。
    let list = document.get("list").unwrap().as_array().unwrap();
    assert_eq!(list[0].as_str().unwrap(), "item8848");

    // 遍历对象数组，按原顺序收集各个对象的 name。
    let table = document.get("table").unwrap().as_array().unwrap();
    let name_list: Vec<&str> = table
        .iter()
        .map(|value| value.get("name").unwrap().as_str().unwrap())
        .collect();
    assert_eq!(name_list, vec!["base", "ext"]);
}

/// 用 match 遍历六种值。版本号保留为文本，偏移量按小数读取。
fn match_on_value() {
    let document = parse(
        r#"
version = '5.00'
max_items = 5
offset = -0.2
enabled = true
server = { port = 8080 }
columns = ["text", "code"]
"#,
    )
    .unwrap();

    for (_, value) in document.iter() {
        match value {
            Value::String(text) => println!("字符串：{text}"),
            Value::Integer(number) => println!("整数：{number}"),
            Value::Float(number) => println!("浮点数：{number}"),
            Value::Boolean(boolean) => println!("布尔：{boolean}"),
            Value::Object(member_list) => println!("对象，{} 个键", member_list.len()),
            Value::Array(item_list) => println!("数组，{} 个元素", item_list.len()),
        }
    }
}

/// 解析失败时通过行列号和 ErrorKind 定位问题。
fn error_handling() {
    let error = parse("ports = [80, 443}").unwrap_err();
    assert_eq!(
        error.kind,
        ErrorKind::DelimiterMismatch {
            target: ']',
            actual: '}'
        }
    );
    assert_eq!((error.line, error.column), (1, 17));
    eprintln!("{error}");

    let error = parse("a = \"1\"\na = \"2\"\n").unwrap_err();
    assert_eq!(error.kind, ErrorKind::DuplicateKey("a".to_string()));
    assert_eq!(error.line, 2);
    // 用 kind 判断原因，Display 则给出可读的行列和消息。
    eprintln!("{error}");
}
