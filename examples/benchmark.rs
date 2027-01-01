//! 运行 `cargo run --release --example benchmark`，用同一组输入对比本机的不同实现。
//!
//! 预热时逐步增加每批操作次数，随后取多批平均耗时的中位数。计时包含结果的释放，
//! 输入生成和结果校验在计时之外。解析场景还按 UTF-8 输入字节数报告吞吐量。

use oime_imc::{ErrorKind, FromImc, FromImcError, Imc, ObjectRef, PathSegment, Value, from_document, parse};
use std::fmt::Write as _;
use std::hint::black_box;
use std::time::{Duration, Instant};

const SAMPLE_COUNT: usize = 9;
const MIN_BATCH: Duration = Duration::from_millis(1);

fn main() {
    println!("预热至单批耗时达到 {MIN_BATCH:?}，再取 {SAMPLE_COUNT} 批平均耗时的中位数");
    for size in [100, 1_000, 5_000] {
        benchmark_key_lookup(size);
    }
    for size in [100, 1_000, 5_000, 10_000, 20_000, 40_000] {
        benchmark_wide_object(size);
    }
    benchmark_object_array();
    benchmark_string();
    benchmark_conversion();
}

/// 计时单位是完整调用一次 `run`。`count` 是这一次处理的键、元素或文档数量，
/// 用来换算每秒处理量。`byte_count` 为 0 的场景不显示输入字节吞吐量。
/// 计时结束后额外调用一次，把结果交给调用方校验。
fn measure<T>(name: &str, count: usize, unit: &str, byte_count: usize, run: impl Fn() -> T) -> T {
    let batch = |iteration_count| {
        let start = Instant::now();
        for _ in 0..iteration_count {
            drop(black_box(run()));
        }
        start.elapsed()
    };
    // 快速操作合并成批次计时，让计时器本身的开销占比更小。
    let mut iteration_count = 1;
    while batch(iteration_count) < MIN_BATCH {
        iteration_count *= 2;
    }

    let mut sample_list = [Duration::ZERO; SAMPLE_COUNT];
    for duration in &mut sample_list {
        *duration = batch(iteration_count);
    }
    sample_list.sort_unstable();
    let time_per_call = sample_list[SAMPLE_COUNT / 2].as_secs_f64() / f64::from(iteration_count);
    let median = Duration::from_secs_f64(time_per_call);
    let rate = count as f64 / time_per_call;
    print!("{name:<18} {count:>7} {unit:<8} {median:>12.2?} {rate:>12.0} {unit}/s");
    if byte_count > 0 {
        let mebibyte_count = byte_count as f64 / (1024.0 * 1024.0);
        print!("  {:>8.2} MiB/s", mebibyte_count / time_per_call);
    }
    println!();
    run()
}

fn measure_parse(name: &str, size: usize, input: &str) -> Imc {
    measure(name, size, "keys", input.len(), || parse(black_box(input)).unwrap())
}

fn benchmark_key_lookup(size: usize) {
    let mut flat = String::new();
    let mut tree_input = String::new();
    let mut key_list = Vec::with_capacity(size);
    for index in 0..size {
        writeln!(&mut flat, "key{index} = {index}").unwrap();
        writeln!(&mut tree_input, "key{index} = {{ stats = {{ count = {index} }} }}").unwrap();
        key_list.push(format!("key{index}"));
    }

    let document = measure_parse("flat", size, &flat);
    assert_eq!(document.len(), size);
    // 独立解析两份相等文档，比较时需要检查到末尾，计时不包含解析。
    let other = parse(&flat).unwrap();
    assert!(measure("equal", size, "keys", 0, || black_box(&document) == black_box(&other)));

    let target_sum = (size * (size - 1) / 2) as i64;
    let sum = measure("lookup", size, "keys", 0, || {
        let view = black_box(&document);
        key_list
            .iter()
            .map(|key| view.get(key).unwrap().as_integer().unwrap())
            .sum::<i64>()
    });
    assert_eq!(sum, target_sum);

    // 解析时每组计入 keyN、stats 和 count 三个键，查询时一次完整的逐层读取算一条路径。
    let document = measure_parse("nested", size * 3, &tree_input);
    assert_eq!(document.len(), size);
    let sum = measure("nested lookup", size, "paths", 0, || {
        let view = black_box(&document);
        key_list
            .iter()
            .map(|key| {
                let entry = view.get(key).unwrap();
                let summary = entry.get("stats").unwrap();
                summary.get("count").unwrap().as_integer().unwrap()
            })
            .sum::<i64>()
    });
    assert_eq!(sum, target_sum);
}

fn format_member_list(size: usize) -> String {
    let mut text = String::new();
    for index in 0..size {
        write!(&mut text, "key{index} = {index},").unwrap();
    }
    text
}

fn benchmark_wide_object(size: usize) {
    // 所有字段都在同一个对象内。统计解析的键数时还需计入顶层的 root。
    let input = format!("root = {{ {} }}", format_member_list(size));
    let document = measure_parse("wide object", size + 1, &input);
    let root = document.get("root").unwrap();
    let view = ObjectRef::from_value(root).unwrap();
    assert_eq!(view.len(), size);
    let key_list: Vec<_> = (0..size).map(|index| format!("key{index}")).collect();

    // 每次查询都从首个成员开始线性查找，限制遍历规模以控制整轮基准的耗时。
    if size <= 5_000 {
        let sum = measure("member lookup", size, "keys", 0, || {
            let object = black_box(root);
            key_list
                .iter()
                .map(|key| object.get(key).unwrap().as_integer().unwrap())
                .sum::<i64>()
        });
        assert_eq!(sum, (size * (size - 1) / 2) as i64);
    }

    // 所有字段均合法，校验会遍历整个对象。建立临时集合的成本也包含在计时内。
    let field_allow_list: Vec<_> = key_list.iter().map(String::as_str).collect();
    measure("validate fields", size, "keys", 0, || view.reject_unknown_field(black_box(&field_allow_list))).unwrap();
}

fn benchmark_object_array() {
    // 固定对象数量，改变每个对象的成员数，观察同层查重的开销。
    const COUNT: usize = 10_000;
    for width in [2, 4, 8, 16, 32] {
        let object = format!("{{{}}},", format_member_list(width));
        let input = format!("items = [{}]", object.repeat(COUNT));
        let name = format!("objects x{width}");
        let document = measure(&name, COUNT, "objects", input.len(), || parse(black_box(&input)).unwrap());
        let item_list = document.get("items").unwrap().as_array().unwrap();
        assert_eq!(item_list.len(), COUNT);
        assert_eq!(item_list[0].as_object().unwrap().len(), width);
    }
}

fn benchmark_string() {
    const COUNT: usize = 4_096;
    for (name, text, plain_text) in [
        ("raw", r"'C:\temp\new'", r"C:\temp\new"),
        ("escaped", r#""C:\\temp\\new""#, r"C:\temp\new"),
        ("unicode", r#""中文😀\u4E2D""#, "中文😀中"),
    ] {
        let input = format!("items = [{}]", format!("{text},").repeat(COUNT));
        let document = measure(name, COUNT, "strings", input.len(), || parse(black_box(&input)).unwrap());
        let item_list = document.get("items").unwrap().as_array().unwrap();
        assert_eq!(item_list.len(), COUNT);
        assert_eq!(item_list[0].as_str(), Some(plain_text));
    }

    // 对比长文本正常解析和末尾非法转义，后者还会计算 Unicode 行列号。
    let text = "中文😀".repeat(COUNT);
    let input = format!("text = \"{text}\"");
    let document = measure("long unicode", 1, "docs", input.len(), || parse(black_box(&input)).unwrap());
    assert_eq!(document.get("text").unwrap().as_str(), Some(text.as_str()));
    let input = format!("text = \"{text}\\x\"");
    let error = measure("invalid escape", 1, "docs", input.len(), || parse(black_box(&input)).unwrap_err());
    assert_eq!(error.kind, ErrorKind::InvalidEscape('x'));
}

struct Server {
    host: String,
    port: u16,
}

impl FromImc for Server {
    fn from_imc(value: &Value) -> Result<Self, FromImcError> {
        let object = ObjectRef::from_value(value)?;
        Ok(Self {
            host: object.require("host")?,
            port: object.require("port")?,
        })
    }
}

fn benchmark_conversion() {
    // 预先构造文档和数组，单独测量转换及结果释放的成本。
    let document = parse("host = 'localhost'\nport = 8080").unwrap();
    let server = measure("from_document", 1, "docs", 0, || from_document::<Server>(black_box(&document)).unwrap());
    assert_eq!(server.host, "localhost");
    assert_eq!(server.port, 8080);

    for count in [10, 1_000, 10_000] {
        let array = Value::Array(vec![Value::Integer(42); count]);
        let value_list = measure("Vec<i64>", count, "items", 0, || Vec::<i64>::from_imc(black_box(&array)).unwrap());
        assert_eq!(value_list, vec![42; count]);
    }

    // 错误场景只访问首个元素，吞吐量按转换尝试次数计算。
    let invalid = Value::Array(vec![Value::Boolean(false); 10_000]);
    let error = measure("Vec<i64> error", 1, "attempts", 0, || Vec::<i64>::from_imc(black_box(&invalid)).unwrap_err());
    assert_eq!(error.path, [PathSegment::Index(0)]);
}
