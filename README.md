# oime-imc

[![crates.io](https://img.shields.io/crates/v/oime-imc.svg)](https://crates.io/crates/oime-imc)
[![docs.rs](https://docs.rs/oime-imc/badge.svg)](https://docs.rs/oime-imc)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Rust Version](https://img.shields.io/badge/Rust-1.100.1%2B-orange.svg)](https://www.rust-lang.org/)

`oime-imc` 将 UTF-8 编码的 Imc 配置解析为有序文档。可以按键查询、按书写顺序遍历、截取值的原文，也可以通过 `FromImc` 将配置转换为 Rust 结构体或枚举。库只依赖 Rust 标准库，禁止 `unsafe` 代码。

[安装](#安装) · [快速开始](#快速开始) · [选择入口](#选择入口) · [格式速览](#格式速览) · [语法图解](SYNTAX-DIAGRAMS.html) · [完整语法](SYNTAX.md) · [离线手册](SYNTAX.html) · [更新日志](CHANGELOG.md)

[查询文档与值](#查询文档与值) · [获取值的原文位置](#获取值的原文位置) · [映射到结构体](#映射到结构体) · [错误处理](#错误处理) · [输入与资源限制](#输入与资源限制) · [开发与验证](#开发与验证)

## 安装

在项目目录中运行以下命令，从 [crates.io](https://crates.io/crates/oime-imc) 添加依赖。

```sh
cargo add oime-imc@0.0.1-alpha.1
```

也可以直接在 `Cargo.toml` 中添加依赖。

```toml
[dependencies]
oime-imc = "0.0.1-alpha.1"
```

本库使用 Rust 2024 Edition，最低支持 Rust 1.100.1。Cargo 包名是 `oime-imc`，Rust 代码中使用 `oime_imc`。完整 API 见 [docs.rs](https://docs.rs/oime-imc)。

## 快速开始

把整份配置文本传给 `parse()`。每次 `get()` 只查当前层，读取端口时先取出 `server` 对象，再查 `port`。

```rust
use oime_imc::{ParseError, Value, parse};

fn main() -> Result<(), ParseError> {
    let input = r#"
name = "ice"
data_dir = 'C:\temp\new'
server = { host = "127.0.0.1", port = 8080 }
"#;
    let document = parse(input)?;
    let port = document
        .get("server")
        .and_then(|server| server.get("port"))
        .and_then(Value::as_integer);

    assert_eq!(port, Some(8080));
    assert_eq!(document.get("port"), None);
    assert_eq!(document.get("data_dir").and_then(Value::as_str), Some(r"C:\temp\new"));
    assert_eq!(document.len(), 3);
    Ok(())
}
```

外层的 `r#"..."#` 让 Rust 原样传入配置文本。Imc 中的单引号保留反斜杠，适合写文件路径。

### 读取文件

`parse()` 接收 UTF-8 文本。返回的 `Imc` 拥有所有键和值，函数返回后可以释放文件内容。

```rust
use oime_imc::{Imc, parse};
use std::{error::Error, fs, path::Path};

fn load_config(path: &Path) -> Result<Imc, Box<dyn Error>> {
    let text = fs::read_to_string(path)?;
    Ok(parse(&text)?)
}
```

`read_to_string()` 会读完整个文件。文件大小未知时，参见[限制文件读取量](#限制文件读取量)。

## 选择入口

只查几个值时用 `parse()`。需要校验字段并构造应用配置时，为目标类型实现 [`FromImc`](#映射到结构体)。如果已经解析过文档，可以直接复用它。

| 使用场景 | 调用方式 | 返回类型 |
|---|---|---|
| 查询或遍历文档 | `parse(input)` | `Result<Imc, ParseError>` |
| 同时获取各值的原文位置 | `parse_with_span_list(input)` | `Result<DocumentWithSpanList, ParseError>` |
| 解析前检查输入字节数 | `parse_with_size_limit(input, byte_limit)` | `Result<Imc, ParseError>` |
| 直接转换为应用类型 | `from_str::<T>(input)` | `Result<T, FromImcError>` |
| 限制输入字节数后直接转换 | `from_str_with_size_limit::<T>(input, byte_limit)` | `Result<T, FromImcError>` |
| 转换已有文档的根对象 | `from_document::<T>(&document)` | `Result<T, FromImcError>` |
| 只转换某个字段或子对象 | `T::from_imc(value)`，其中 `value: &Value` | `Result<T, FromImcError>` |

`from_str()` 会先解析全部键值对，省去构建顶层查询索引的开销。`from_document()` 借用已有文档，转换成功或失败后都可以继续查询。两者都将**整个根对象**交给 `T::from_imc`，即使文档只有一个字段。

### 只转换一个字段

例如，`from_document::<u16>(&document)` 会尝试把根对象转换为整数。要读取端口，先取出 `port`，再调用 `u16::from_imc` 检查它的类型和取值范围。

```rust
use oime_imc::{FromImc, FromImcErrorKind, from_document, parse};

let document = parse("port = 8080\nbackup = 70000").unwrap();
let error = from_document::<u16>(&document).unwrap_err();
assert!(matches!(error.kind, FromImcErrorKind::TypeMismatch { actual: "object", .. }));

let port = document.get("port").unwrap();
assert_eq!(u16::from_imc(port).unwrap(), 8080);

let error = u16::from_imc(document.get("backup").unwrap()).unwrap_err();
assert!(matches!(error.kind, FromImcErrorKind::NumberOutOfRange { target: "u16", .. }));
assert!(error.path.is_empty());
assert_eq!(error.at_field("backup").to_string(), "at $.backup: number 70000 is out of range for u16");
```

直接转换单个值时，错误路径从该值开始，调用方可用 `at_field()` 补上字段名。在结构体实现中，`ObjectRef::require()` 会同时检查字段是否存在、转换类型并补上字段名。

## 格式速览

Imc 文件通常使用 `.imc` 扩展名，`FORMAT` 的值为 `"imc"`。顶层直接写键值对，用换行分隔，整份文档不能用花括号包裹。对象成员和数组元素用逗号分隔，可以跨行，也可以保留尾逗号。

```imc
# 顶层直接写键值对
name = "ice"
enabled = true
threshold = 0.75
pattern = '^\d{4}-\d{2}-\d{2}$'

server = {
    host = "127.0.0.1",
    port = 8080 /* HTTP 端口 */,
    tls = { enabled = true },
}
tables = [
    { name = "base", enabled = true },
    { name = "extra", enabled = false },
]
```

| 规则 | 合法写法 | 常见错误 |
|---|---|---|
| [键](SYNTAX.md#键)区分大小写，同层唯一。首字符可用 ASCII 字母、`_` 或 `$`，后续还可用 ASCII 数字 | `app2 = { port = 80 }` | `app2.port = 80` |
| 键、`=` 和值的开头必须在同一行，之间不能插入注释 | `port = 80 # HTTP` | `port = /* HTTP */ 80` |
| [注释](SYNTAX.md#注释和空白)支持 `#` 行注释和 `/* ... */` 块注释。块注释可跨行，不能嵌套或代替顶层换行 | `port = 80/* HTTP */` | `a = 1 /**/ b = 2` |
| [字符串](SYNTAX.md#字符串)只能写一行。双引号支持转义，单引号保留反斜杠 | `path = 'C:\Users'` | `path = "C:\Users"` |
| [整数](SYNTAX.md#整数)用十进制，范围为 `i64`，禁止前导零 | `count = +7` | `count = 007` |
| [小数](SYNTAX.md#浮点数)必须是有限的 `f64`，整数部分禁止前导零，小数点两侧都要有数字 | `rate = -0.5` | `-.5`、`5.`、`01.2`、`1e3` |
| [布尔值](SYNTAX.md#布尔)只接受小写的 `true` 和 `false` | `enabled = false` | `enabled = False` |
| 每个[数组](SYNTAX.md#数组)的直接元素必须同型 | `items = [[1], ["x"]]` | `items = [1, 2.0]` |

`'007'` 和 `"false"` 都是字符串。Imc 没有 `null`、日期或二进制字面量。可选字段可以直接省略。

用浏览器打开[语法图解](SYNTAX-DIAGRAMS.html)，可以对照轨道图和示例学习 Imc。完整规则见 [SYNTAX.md](SYNTAX.md)。下载 [SYNTAX.html](SYNTAX.html) 后，用浏览器从本地打开，按 `Ctrl+K` 或 `⌘K` 搜索语法、示例和错误名。

## 查询文档与值

`Imc::get()` 使用顶层哈希索引。`Value::get()` 和 `ObjectRef::get()` 按顺序查找当前对象的直接成员。`get("server.port")` 会把整段文本当作键名。要读取嵌套成员，请逐层调用 `get()`。

批量处理对象时，遍历 `value.as_object()` 返回的切片或 `object.kv()`，可以避免为每个键重复查找。`as_str()`、`as_object()` 和 `as_array()` 都借用文档中的数据。转换为 `String` 会复制文本，转换为 `Value` 会克隆当前值及其全部子节点。

`document.iter()` 依次给出 `(&str, &Value)`，`document.kv()` 借用整个顶层切片。`len()` 和 `is_empty()` 只统计当前层。文档相等性比较会检查每一层的成员顺序和值类型，忽略注释、排版和字符串的引号形式。

```rust
let document = oime_imc::parse("name = 'ice'\nserver = { port = 8080 }").unwrap();
let key_list: Vec<_> = document.iter().map(|(key, _)| key).collect();
assert_eq!(key_list, ["name", "server"]);
assert_eq!(document.kv()[1].0, "server");
```

更多遍历示例见 [examples/usage.rs](examples/usage.rs)。

| `Value` 方法   | 返回值                       | 用途                     |
|----------------|------------------------------|--------------------------|
| `as_str()`     | `Option<&str>`               | 借用解析后的字符串       |
| `as_integer()` | `Option<i64>`                | 精确读取整数             |
| `as_float()`   | `Option<f64>`                | 只读取浮点数             |
| `as_number()`  | `Option<f64>`                | 统一读取整数和浮点数     |
| `as_boolean()` | `Option<bool>`               | 读取布尔值               |
| `as_object()`  | `Option<&[(String, Value)]>` | 按出现顺序访问对象成员   |
| `as_array()`   | `Option<&[Value]>`           | 通过切片遍历或按下标访问 |
| `get(key)`     | `Option<&Value>`             | 查找对象的直接成员       |
| `type_name()`  | `&'static str`               | 取得用于诊断的英文类型名 |

类型不匹配时 `as_*()` 返回 `None`。例如，下面三种写法在解析时会得到不同的类型。

| 配置 | 值类型 | `as_integer()` | `as_float()` | `as_number()` |
|---|---|---|---|---|
| `rate = 5` | `Integer` | `Some(5)` | `None` | `Some(5.0)` |
| `rate = 5.0` | `Float` | `None` | `Some(5.0)` | `Some(5.0)` |
| `rate = '5.0'` | `String` | `None` | `None` | `None` |

需要同时接受整数和浮点数时可用 `as_number()`。绝对值超过 `2^53` 的整数转成 `f64` 时可能丢失精度。若要同时保留数值和原文中的末尾零，参见[获取值的原文位置](#获取值的原文位置)。

查询嵌套对象和数组时，可以用 `and_then` 逐层读取。

```rust
use oime_imc::{Value, parse};

let document = parse(r#"tables = [{ name = "base" }, { name = "extra" }]"#).unwrap();
let name = document
    .get("tables")
    .and_then(Value::as_array)
    .and_then(|table_list| table_list.get(1))
    .and_then(|table| table.get("name"))
    .and_then(Value::as_str);
assert_eq!(name, Some("extra"));
```

这种连续查询会把字段缺失、下标越界和类型不符都表示为 `None`。需要区分缺少字段和类型不符时，可以用 `ObjectRef::require()`。要区分下标越界，则应单独检查切片的 `get()` 结果。

### 获取值的原文位置

需要区分 `5.00` 和 `5.0`，或查看转义前的字符串时，使用 `parse_with_span_list()` 并保留输入文本。`document` 与 `parse()` 的结果相同，`span_list` 中的每个区间都能直接切取原文。

```rust
let input = r#"app = { name = "中文", rates = [5.00, +0.5] } # 备注"#;
let result = oime_imc::parse_with_span_list(input).unwrap();
let value_list: Vec<_> = result.span_list.iter().map(|span| &input[span.clone()]).collect();

assert_eq!(value_list, [
    r#"{ name = "中文", rates = [5.00, +0.5] }"#,
    r#""中文""#,
    "[5.00, +0.5]",
    "5.00",
    "+0.5",
]);
```

区间是从 0 开始的 UTF-8 字节范围 `start..end`，包含起点、排除终点。请用解析时的同一份输入切片。字符串的区间包含引号，容器的区间包含括号及内部的空白、注释和尾逗号。

`span_list` 先记录容器，再递归记录其中的值。空容器占一个区间，键和隐式根对象不占区间。上例只有一个顶层键 `app`，却有五个区间。`span_list[3]` 对应 `5.00`，其解析值为 `5.0`。遍历时应按值树的先序访问顺序取区间，不能直接把 `document.iter()` 和 `span_list` 一一配对。

## 映射到结构体

整份文档的根是对象。先让 `Config` 读取根下的 `server`，再让 `Server` 检查并转换其中的 `host`、`port` 等字段。每个结构体只处理自己这一层的键。

```rust
use oime_imc::{FromImc, FromImcError, ObjectRef, Value, from_document, parse};

struct Config {
    server: Server,
}

struct Server {
    host: String,
    port: u16,
    tls: bool,
    label: Option<String>,
}

impl FromImc for Config {
    fn from_imc(value: &Value) -> Result<Self, FromImcError> {
        let object = ObjectRef::from_value(value)?;
        object.reject_unknown_field(&["server"])?;
        Ok(Self {
            server: object.require("server")?,
        })
    }
}

impl FromImc for Server {
    fn from_imc(value: &Value) -> Result<Self, FromImcError> {
        let object = ObjectRef::from_value(value)?;
        object.reject_unknown_field(&["host", "port", "tls", "label"])?;
        Ok(Self {
            host: object.require("host")?,
            port: object.require("port")?,
            tls: object.value_or("tls", false)?,
            label: object.optional("label")?,
        })
    }
}

fn main() -> Result<(), FromImcError> {
    let input = "server = { host = 'localhost', port = 8080 }";
    let document = parse(input)?;
    let config: Config = from_document(&document)?;

    assert_eq!(config.server.host, "localhost");
    assert_eq!(config.server.port, 8080);
    assert!(!config.server.tls);
    assert_eq!(config.server.label, None);

    // 转换后仍可查询原文档，区分省略的 tls 和显式写入的 false。
    assert_eq!(document.get("server").unwrap().get("tls"), None);
    Ok(())
}
```

若只需要 `Config`，可以用 `oime_imc::from_str::<Config>(input)?` 一步完成解析和转换。若文件顶层直接写 `host` 和 `port`，目标类型就选 `Server`。

| `ObjectRef` 方法         | 字段缺失时          | 字段存在时                 |
|--------------------------|---------------------|----------------------------|
| `get(key)`               | `None`              | 借用原始 `Value`           |
| `require::<T>(key)`      | `MissingField` 错误 | 转换为 `T`                 |
| `optional::<T>(key)`     | `Ok(None)`          | 转换为 `T` 并包装为 `Some` |
| `value_or(key, default)` | 使用默认值          | 转换为默认值的类型         |

**默认值只用于缺失的字段。** 上例在 `server` 中省略了 `tls`，因此得到 `false`。若在该对象中写入 `tls = 'false'`，则会因类型不符而报错。可选字段也遵循同一规则。

默认情况下，未读取的字段会被忽略。`reject_unknown_field()` 只检查当前层，按书写顺序报告第一个未知字段。允许列表可以包含可选字段，必填要求由 `require()` 指定。

上例先检查未知字段，再读取必填字段。若把 `port` 误写为 `prot`，就会得到 `UnknownField`，路径为 `$.server.prot`。若先调用 `require("port")`，则会先得到 `MissingField`，路径为 `$.server.port`。

### 内置转换

- `String` 和 `bool` 分别只接受对应类型。`Value` 保留原值的类型和内容。
- 所有标准整数类型都从 `i64` 转换并检查目标范围。浮点数 `1.0` 不能直接转换为整数。即使目标为 `u128`，输入的整数字面量也必须在 `i64` 范围内。
- `f32` 和 `f64` 接受整数或有限浮点数。整数直接舍入到目标浮点类型。浮点数转为 `f32` 后若溢出为无穷大，转换会报错。
- `Vec<T>` 按顺序转换数组元素，`Box<T>` 包装转换结果。`require::<Option<T>>(key)` 仍要求字段存在。允许缺失时，使用 `optional::<T>(key)`。

完整的嵌套结构体、枚举及自定义错误示例见 [examples/from_imc.rs](examples/from_imc.rs)。

## 错误处理

| 需要定位的内容 | 从哪里读取 | 如何计数 |
|---|---|---|
| 输入中的语法错误 | `ParseError` 的 `line`、`column` | 行列从 1 开始，列按 Unicode 标量值计数 |
| 解析成功后某个值的原文 | `DocumentWithSpanList` 的 `span_list` | 字节偏移从 0 开始，区间不含终点 |
| 类型转换失败的字段或元素 | `FromImcError` 的 `path` | `$` 表示转换起点，数组下标从 0 开始 |

### 按行列定位解析错误

解析器只报告首先检测到的错误。用 `error.kind` 匹配错误类型，用行列号向用户指出位置。`中`、`😀` 和制表符各占一列，列号不能直接用于 UTF-8 字符串切片。

```rust
use oime_imc::{ErrorKind, parse};

let error = parse("server = { port = 80,\n    port = 81 }").unwrap_err();
assert_eq!(error.kind, ErrorKind::DuplicateKey("port".into()));
assert_eq!((error.line, error.column), (2, 5));
assert_eq!(error.to_string(), "2:5 -> duplicate key: \"port\"");

let error = parse("server.port = 80").unwrap_err();
assert_eq!(error.kind, ErrorKind::InvalidKeyCharacter('.'));
assert_eq!((error.line, error.column), (1, 7));
```

重复键错误指向同一对象中第二次出现的键名，非法键字符错误指向该字符本身。上例中的端口应写成 `server = { port = 80 }`。数组元素类型不一致时，错误位置指向第一个类型不符的元素开头。

对象和数组必须用对应的右括号闭合。`ErrorKind::DelimiterMismatch` 会给出当前容器需要的符号和实际读到的符号。

```rust
use oime_imc::{ErrorKind, parse};

let error = parse("ports = [80, 443}").unwrap_err();
assert_eq!(error.kind, ErrorKind::DelimiterMismatch { target: ']', actual: '}' });
assert_eq!((error.line, error.column), (1, 17));
```

非法数值会触发 `ErrorKind::InvalidBareValue`，位置指向裸值开头。具体例子见[常见错误与类型误用](SYNTAX.md#常见错误与类型误用)。程序中请匹配错误变体。错误消息可能包含配置中的键名或原文，记录日志时请留意敏感信息。

### 按字段路径定位转换错误

`FromImcError` 的 `kind` 描述失败原因，`path` 按从外到内的顺序保存 `PathSegment::Field` 和 `PathSegment::Index`。例如 `ports = [80, 70000]` 符合 Imc 的整数语法，转换到 `Vec<u16>` 时才会发现第二个端口越界。

```rust
use oime_imc::{FromImcErrorKind, ObjectRef, PathSegment, parse};

let document = parse("server = { ports = [80, 70000] }").unwrap();
let server = ObjectRef::from_value(document.get("server").unwrap()).unwrap();
let error = server.require::<Vec<u16>>("ports").unwrap_err();

assert!(matches!(error.kind, FromImcErrorKind::NumberOutOfRange { .. }));
assert_eq!(error.path, [PathSegment::Field("ports".into()), PathSegment::Index(1)]);
assert_eq!(error.to_string(), "at $.ports[1]: number 70000 is out of range for u16");
```

这里从 `server` 子对象开始转换。若从根对象通过 `require("server")` 逐层读取，路径会包含外层字段，显示为 `$.server.ports[1]`。

直接从文本转换时，匹配 `FromImcErrorKind::Parse` 可以取出原始行列号。根对象本身类型不符时，错误路径也可能为空，因此仅凭 `path.is_empty()` 无法判断是否为语法错误。

```rust
use oime_imc::{ErrorKind, FromImcErrorKind, Value, from_str};

let error = from_str::<Value>("name = 'ice'\nport =").unwrap_err();
match error.kind {
    FromImcErrorKind::Parse(source) => {
        assert_eq!(source.kind, ErrorKind::ExpectValue);
        assert_eq!((source.line, source.column), (2, 7));
    }
    other => panic!("预期得到解析错误，实际为 {other:?}"),
}
```

## 输入与资源限制

- 文档支持 LF、CRLF 和单独的 CR 换行。空文档、仅含空白或注释的文档都合法。文件开头的 UTF-8 BOM 会触发 `InvalidKeyCharacter` 错误。
- 文档根为第 0 层，容器最多嵌套 `MAX_DEPTH` 层，当前为 10。每进入一个对象或数组就增加一层，空容器也计入深度，标量不占层。
- `parse()`、`parse_with_span_list()` 和 `from_str()` 不设输入大小上限。带 `_with_size_limit` 的入口在解析前检查 `input.len()`，恰好等于上限时允许解析。此检查只约束已传入的 UTF-8 字节数，文件读取量、总内存和运行时间需要由调用方另行控制。

```rust
use oime_imc::{ErrorKind, parse_with_size_limit};

let input = "name = '中文'";
assert!(parse_with_size_limit(input, input.len()).is_ok());
let error = parse_with_size_limit(input, input.len() - 1).unwrap_err();
assert!(matches!(error.kind, ErrorKind::InputTooLarge { .. }));
assert_eq!((error.line, error.column), (1, 1));
```

### 限制文件读取量

如果文件大小未知，先读完整文件再检查长度，可能已经占用了大量内存。下面的应用代码将上限设为 64 KiB，多读 1 字节来识别超限输入，避免把截断后恰好合法的前缀当作完整配置。先检查字节数，再解码 UTF-8，也可以避免把截断的多字节字符误报为编码错误。

```rust
use oime_imc::{Imc, parse};
use std::error::Error;
use std::io::Read;

const LIMIT: usize = 64 * 1024;

fn read_config(reader: impl Read) -> Result<Imc, Box<dyn Error>> {
    let mut buffer = Vec::new();
    reader.take(LIMIT as u64 + 1).read_to_end(&mut buffer)?;
    if buffer.len() > LIMIT {
        return Err("配置文件超过 64 KiB".into());
    }
    let text = std::str::from_utf8(&buffer)?;
    Ok(parse(text)?)
}

fn main() -> Result<(), Box<dyn Error>> {
    let document = read_config("name = '中文'".as_bytes())?;
    assert_eq!(document.len(), 1);
    assert!(read_config(std::io::repeat(b' ').take(LIMIT as u64)).is_ok());
    assert!(read_config(std::io::repeat(b' ')).is_err());
    Ok(())
}
```

读取文件时可传入 `read_config(std::fs::File::open("app.imc")?)?`。`read_config` 和 64 KiB 上限都由示例应用定义。

## 开发与验证

[rust-toolchain.toml](rust-toolchain.toml) 固定了开发工具链版本。在仓库根目录执行 `cargo doc --no-deps --open` 查看本地 API 文档。以下命令用于构建和验证。

```sh
rustup toolchain install 1.100.1 --profile minimal --component rustfmt --component clippy
cargo build
cargo test --all-targets
cargo test --doc
cargo fmt --check
cargo clippy --all-targets -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps
```

`cargo test --all-targets` 会通过[文档集成测试](tests/documentation.rs)解析本文件和 `SYNTAX.md` 中的 `imc` 代码块，检查格式速览中的正反例，并核对语法手册中常见错误的类型和列号。测试还会解析语法图解中的示例，比对离线手册与 `SYNTAX.md` 中的 Imc 示例，并核对三份文档中的 EBNF 文法。`cargo test --doc` 同时验证源码和本文件中的 Rust 示例。

### 运行示例

```sh
cargo run --example usage
cargo run --example from_imc
cargo run --release --example benchmark
```

`usage` 演示查询、数值读取和遍历，最后会有意触发括号错配和重复键错误。`from_imc` 演示嵌套配置转换。

[基准示例](examples/benchmark.rs) 覆盖宽对象与嵌套对象的解析、文档比较、查询、字段检查、字符串、类型转换和错误路径。每个场景预热至单批耗时达到 1 毫秒，随后采样 9 批。计时包含结果释放，输入生成与断言校验在计时之外。

输出中的耗时是每批平均单次调用耗时的中位数。例如，`lookup 5000 keys` 表示一次调用查找全部 5,000 个顶层键。`keys/s` 统计每秒处理的键数，`nested lookup` 的 `paths/s` 统计每秒从顶层键经 `stats` 读到 `count` 的次数。解析场景的 `MiB/s` 按输入的 UTF-8 字节数计算。比较改动前后的结果时，请保持机器、构建方式和输入一致。

### 源码与测试

| 模块                                                 | 主要职责                                 | 相关测试                                                  |
|------------------------------------------------------|------------------------------------------|-----------------------------------------------------------|
| [lib.rs](src/lib.rs)、[value.rs](src/value.rs)       | 公开入口、文档存储、顶层索引和值读取     | [解析与查询](tests/parse.rs)                              |
| [parser.rs](src/parser.rs)、[error.rs](src/error.rs) | 递归下降解析、重复键检查、深度与错误定位 | [随机 UTF-8、截断、宽对象和深度边界](tests/robustness.rs) |
| [from.rs](src/from.rs)                               | 类型转换、字段检查和错误路径             | [数值边界、字段缺省与嵌套错误](tests/from_imc.rs)         |

## 许可证

[MIT](LICENSE)
