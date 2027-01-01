#![forbid(unsafe_code)]
#![warn(missing_docs)]

//! 解析 Imc 配置文件，按键读取有序文档，或将配置转换为 Rust 类型。
//!
//! Cargo 包名为 `oime-imc`，Rust 代码中的 crate 名为 `oime_imc`。库只依赖标准库。
//!
//! 用 [`parse`] 解析整份 UTF-8 文本，再通过 [`Imc::get`] 和 [`Value::get`] 逐层读取字段。
//! 需要校验字段并构造应用类型时，实现 [`FromImc`]，用 [`ObjectRef`] 读取当前对象。
//!
//! | 目的 | 入口 | 错误类型 |
//! | --- | --- | --- |
//! | 查询或遍历文档 | [`parse`]、[`parse_with_size_limit`] | [`ParseError`] |
//! | 获取文档及各值的原文位置 | [`parse_with_span_list`] | [`ParseError`] |
//! | 从文本直接转换 | [`from_str`]、[`from_str_with_size_limit`] | [`FromImcError`] |
//! | 转换已有文档的根对象 | [`from_document`] | [`FromImcError`] |
//! | 只转换某个值 | [`FromImc::from_imc`] | [`FromImcError`] |
//!
//! 所有文本入口都接收 `&str`。文件读取与 UTF-8 解码由调用方完成。
//! 带 `_with_size_limit` 的入口在解析前检查文本的字节数。解析文本时，
//! 对象和数组的嵌套深度受 [`MAX_DEPTH`] 限制。
//!
//! # 快速开始
//!
//! ```
//! let document = oime_imc::parse(r#"
//! name = "ice"
//! path = 'C:\temp\new'
//! enabled = true
//! threshold = 0.25
//! columns = ["text", "code"]
//! server = {
//!     host = "127.0.0.1",
//!     port = 8080,
//! }
//! "#).unwrap();
//!
//! assert_eq!(document.get("name").unwrap().as_str(), Some("ice"));
//! assert_eq!(document.get("path").unwrap().as_str(), Some(r"C:\temp\new"));
//! assert_eq!(document.get("enabled").unwrap().as_boolean(), Some(true));
//! assert_eq!(document.get("threshold").unwrap().as_float(), Some(0.25));
//! assert_eq!(document.get("port"), None);
//!
//! let server = document.get("server").unwrap();
//! assert_eq!(server.get("host").unwrap().as_str(), Some("127.0.0.1"));
//! assert_eq!(server.get("port").unwrap().as_integer(), Some(8080));
//! ```
//!
//! `port` 属于 `server` 对象。先用 [`Imc::get`] 查找顶层键 `server`，
//! 再用 [`Value::get`] 读取 `port`。用 [`Imc::iter`] 按出现顺序遍历所有顶层成员。
//!
//! # 查询与转换
//!
//! 查询返回的引用借用文档。需要检查字段类型和范围时，可以把对应的 [`Value`]
//! 直接转换为目标类型。下例只把 `port` 转为 `u16`，`host` 仍借用原文档的字符串。
//!
//! ```
//! use oime_imc::{FromImcError, ObjectRef, Value, parse};
//!
//! let document = parse("server = { host = 'localhost', port = 8080 }")?;
//! let server = ObjectRef::from_value(document.get("server").unwrap())?;
//! let host = server.get("host").and_then(Value::as_str);
//! let port: u16 = server.require("port")?;
//! assert_eq!((host, port), (Some("localhost"), 8080));
//! # Ok::<(), FromImcError>(())
//! ```
//!
//! [`from_str`] 和 [`from_document`] 都从根对象开始转换。若只需要单个值，
//! 可以对它调用 `T::from_imc`。例如，下面只检查数组元素是否在 `u16` 范围内。
//!
//! ```
//! use oime_imc::{FromImc, PathSegment, parse};
//!
//! let document = parse("ports = [80, 70000]").unwrap();
//! let port_list = document.get("ports").unwrap();
//! let error = Vec::<u16>::from_imc(port_list).unwrap_err();
//! assert_eq!(error.path, [PathSegment::Index(1)]);
//! ```
//!
//! # 定位错误和原文
//!
//! 解析错误用 [`ParseError::line`] 和 [`ParseError::column`] 指出文本位置。
//! 转换错误用 [`FromImcError::path`] 记录字段和数组下标，例如 `$.servers[0].port`。
//! 上例的转换起点是数组，因此错误路径是 `$[1]`。从文本直接转换时，
//! 解析错误保存在 [`FromImcErrorKind::Parse`] 中。
//!
//! 若解析成功后需要查看某个值的原始写法，可用 [`parse_with_span_list`]。
//! [`DocumentWithSpanList::span_list`] 中的区间可以直接用于切取输入字符串。
//!
//! # 语法摘要
//!
//! - 键值对写作 `key = value`，顶层键值对以换行分隔。
//! - 键、`=` 和值的开头必须位于同一行，之间不能插入注释。对象和数组内部可以跨行。
//! - 键区分大小写，以 ASCII 字母、`_` 或 `$` 开头，后续还允许 ASCII 数字。键中不能包含点号。
//! - 对象写在 `{}` 中，例如 `server = { port = 8080 }`。顶层和每个对象内的键名分别唯一。
//! - 值支持字符串、整数、浮点数、布尔、对象和数组，没有 `null`。
//! - 双引号字符串支持转义，单引号原始字符串保留反斜杠。数字和布尔值必须裸写。
//! - 整数和小数均为十进制，开头可带一个 `+` 或 `-`。整数部分禁止前导零，`007` 和 `-01.2` 不合法。
//!   小数点两侧各至少有一位 ASCII 数字，例如 `0.25`、`-0.2`。`5.`、`.5` 和 `1e3` 会触发 [`ErrorKind::InvalidBareValue`]。
//! - 对象成员和数组元素使用逗号分隔，并允许尾逗号。
//! - 每个数组的直接元素必须属于同一类型。整数和浮点数属于不同类型。
//! - `#` 开始行注释，`/* ... */` 表示可跨行的块注释。块注释不嵌套，内部换行不能分隔顶层键值对。
//! - 对象和数组合计最多嵌套 [`MAX_DEPTH`] 层。
//!
//! 输入支持 LF、CRLF 和单独的 CR 换行，不会自动移除 BOM。双引号字符串支持
//! `\b`、`\t`、`\n`、`\f`、`\r`、`\"`、`\\`、`\uXXXX` 和 `\UXXXXXXXX`
//! 转义。单引号原始字符串在下一个单引号处结束，内容中若有单引号，请改用
//! 双引号字符串。两种字符串都不能包含物理换行。
//!
//! 完整规则见 [Imc 语法说明](https://github.com/zaoangod/oime-imc/blob/main/SYNTAX.md)。

use std::collections::HashMap;
use std::fmt;

mod error;
mod from;
mod parser;
mod value;

// 让 cargo test --doc 同时检查 README 中的 Rust 示例，不重复展示在 API 文档中。
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
mod readme {}

pub use error::{ErrorKind, ParseError};
pub use from::{
    FromImc, FromImcError, FromImcErrorKind, ObjectRef, PathSegment, from_document, from_str, from_str_with_size_limit,
};
pub use value::Value;

/// 格式名称 `"imc"`，不含扩展名前的点号。解析器只接收文本，不检查文件名。
pub const FORMAT: &str = "imc";

/// 解析器允许的最大嵌套深度（对象/数组层数）。
///
/// 文档根为第 0 层。每进入一个对象或数组就增加一层，包括空容器。
/// 标量不增加深度。例如 `a = { b = [1] }` 中的 `a` 是第 1 层，
/// 数组是第 2 层。超过上限时 [`parse`] 返回 [`ErrorKind::NestingTooDeep`]。
///
/// # 示例
///
/// ```
/// use oime_imc::{ErrorKind, MAX_DEPTH, parse};
///
/// // 最深一层可以包含标量，继续嵌套空数组也会超过上限。
/// let open = "a = { ".repeat(MAX_DEPTH);
/// let close = " }".repeat(MAX_DEPTH);
/// assert!(parse(&format!("{open}value = 1{close}")).is_ok());
/// let error = parse(&format!("{open}value = []{close}")).unwrap_err();
/// assert_eq!(error.kind, ErrorKind::NestingTooDeep);
/// ```
pub const MAX_DEPTH: usize = 10;

/// 解析后的 `.imc` 文档，按输入顺序保存顶层键值对。
///
/// 文档拥有所有键和值，不借用输入。注释、字符串外的空白和引号形式不会保留。
/// [`Imc::get`] 使用哈希索引查找顶层键，嵌套对象保存在 [`Value::Object`] 中。
/// [`Imc::kv`] 和 [`Imc::iter`] 都按成员出现的顺序读取。可用
/// [`from_document`] 借用整份文档进行类型转换，无需重新解析。
///
/// # 示例
///
/// ```
/// let document = oime_imc::parse("server = { port = 80, host = 'local' }\nname = 'ice'").unwrap();
///
/// assert_eq!(document.len(), 2);
/// let key_list: Vec<_> = document.iter().map(|(key, _)| key).collect();
/// assert_eq!(key_list, ["server", "name"]);
/// assert_eq!(document.kv()[0].0, "server");
/// ```
///
/// # 相等性
///
/// 文档比较使用解析后的值树。不同的排版、引号或注释可以得到相同的文档。
/// 每一层的成员顺序和值类型都会参与比较。
///
/// ```
/// use oime_imc::parse;
///
/// let document = parse("a = { x = 1, y = 'v', }").unwrap();
/// assert_eq!(document, parse(r#"a = { x = 1, y = "v" } # 示例"#).unwrap());
/// assert_ne!(document, parse("a = { y = 'v', x = 1 }").unwrap());
/// assert_ne!(document, parse("a = { x = 1.0, y = 'v' }").unwrap());
/// ```
#[derive(Clone)]
pub struct Imc {
    /// 整份文档的根对象，始终为 [`Value::Object`]。[`from_document`] 直接借用这个值。
    root: Value,
    /// 顶层键到根对象成员下标的映射。下标从 0 开始，对应 [`Imc::kv`] 中的位置。
    top_level_index: HashMap<String, usize>,
}

impl PartialEq for Imc {
    fn eq(&self, other: &Self) -> bool {
        // 顶层索引完全由有序根对象生成，比较根对象已涵盖键、值和成员顺序。
        self.root == other.root
    }
}

impl Imc {
    /// 按键查找顶层值。键不存在时返回 `None`。
    ///
    /// 键名区分大小写。按顶层成员数量计算，哈希查找平均为 O(1)。
    /// 键名按原样匹配，`get("server.port")` 不会拆分路径。
    /// 嵌套成员请通过 [`Value::get`] 逐层查找。
    #[inline]
    pub fn get(&self, key: &str) -> Option<&Value> {
        let position = self.top_level_index.get(key).copied()?;
        self.kv().get(position).map(|(_, value)| value)
    }

    /// 借用全部顶层键值对。切片顺序与 [`Self::iter`] 一致，不复制键和值。
    /// 需要按位置读取时可用 `document.kv().get(index)`，下标从 0 开始。
    pub fn kv(&self) -> &[(String, Value)] {
        self.root.as_object().expect("Imc root is always an object")
    }

    /// 按出现顺序遍历顶层键值对。每项是借用的 `(&str, &Value)`。
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.kv().iter().map(|(key, value)| (key.as_str(), value))
    }

    /// 顶层键的数量。嵌套对象的成员和数组元素不单独计数。
    ///
    /// ```
    /// let document = oime_imc::parse("server = { host = 'local', ports = [80, 443] }").unwrap();
    /// assert_eq!(document.len(), 1);
    /// assert_eq!(document.get("server").unwrap().as_object().unwrap().len(), 2);
    /// ```
    pub fn len(&self) -> usize {
        self.kv().len()
    }

    /// 文档是否没有顶层成员。只有空白或注释的文档也为空。
    pub fn is_empty(&self) -> bool {
        self.kv().is_empty()
    }
}

impl fmt::Debug for Imc {
    /// 调试输出包含全部键和值，省略内部索引。输出格式不保证能被 [`parse`] 重新解析。
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Imc").field("kv", &self.kv()).finish()
    }
}

/// 解析 `.imc` 格式的文本，整个输入就是一个文档。
///
/// `input` 是配置文本。若要解析文件，可先用 [`std::fs::read_to_string`] 读取。
/// 空文档合法。解析成功后，可以释放输入并继续查询返回的 [`Imc`]。
/// 该函数不限制输入大小，可通过 [`parse_with_size_limit`] 设置字节数上限。
/// 若要从输入中截取各值的原文，请使用 [`parse_with_span_list`]。
/// 如果只需要转换为某个实现了 [`FromImc`] 的类型，可直接调用 [`from_str`]。
///
/// # 错误
///
/// 输入不符合语法或嵌套深度超过 [`MAX_DEPTH`] 时返回 [`ParseError`]。解析器
/// 只报告首先检测到的错误。行号和列号从 1 开始，列按 Unicode 标量值计数。
///
/// # 示例
///
/// ```
/// use oime_imc::{parse, Value};
///
/// let document = parse("host = 'localhost'\nport = 8080").unwrap();
/// assert_eq!(document.get("port").and_then(Value::as_integer), Some(8080));
/// assert!(parse("# 仅有注释").unwrap().is_empty());
/// assert!(parse("/* 第一行\n第二行 */").unwrap().is_empty());
/// ```
pub fn parse(input: &str) -> Result<Imc, ParseError> {
    parse_with_size_limit(input, usize::MAX)
}

/// 在指定输入字节数上限内解析 `.imc` 文本。
///
/// 若 `input.len()` 大于 `byte_limit`，在创建解析器和值树之前返回
/// [`ErrorKind::InputTooLarge`]，位置固定为 `1:1`。上限按 UTF-8 字节数计算，
/// 恰好等于上限时允许解析。此检查只针对调用方已经传入的文本，文件读取量
/// 和解析时分配的内存不受该参数限制。
///
/// # 错误
///
/// 输入超过 `byte_limit` 或不符合语法时返回 [`ParseError`]。
///
/// # 示例
///
/// ```
/// let input = "name = \"中\"";
/// assert!(oime_imc::parse_with_size_limit(input, input.len()).is_ok());
///
/// let error = oime_imc::parse_with_size_limit(input, input.len() - 1).unwrap_err();
/// assert_eq!(
///     error.kind,
///     oime_imc::ErrorKind::InputTooLarge {
///         actual: input.len(),
///         limit: input.len() - 1,
///     }
/// );
/// assert_eq!((error.line, error.column), (1, 1));
/// ```
pub fn parse_with_size_limit(input: &str, byte_limit: usize) -> Result<Imc, ParseError> {
    parser_with_size_limit(input, byte_limit)?.parse_document()
}

/// 解析文档和直接转换都先检查输入大小，再分配解析结果。
fn parser_with_size_limit(input: &str, byte_limit: usize) -> Result<parser::Parser<'_>, ParseError> {
    if input.len() > byte_limit {
        return Err(ParseError {
            kind: ErrorKind::InputTooLarge {
                actual: input.len(),
                limit: byte_limit,
            },
            line: 1,
            column: 1,
        });
    }
    Ok(parser::Parser::new(input))
}

/// [`parse_with_span_list`] 返回的文档和各值在输入中的 UTF-8 字节区间。
///
/// 结果不保存输入文本。需要截取原文时，请保留解析时传入的文本。
/// 字节偏移从 0 开始计数。区间包含起点、排除终点，可直接用于字符串切片。
///
/// # 区间顺序
///
/// 每个值占一个区间。遍历完一个容器及其所有子值后，才轮到下一个同层成员。
/// 因此 [`Imc::len`] 只计顶层键，而 `span_list.len()` 还计入嵌套值。
///
/// ```
/// let input = "name = '中'\nport = [80, 443]\nrate = +5.00";
/// let result = oime_imc::parse_with_span_list(input).unwrap();
/// assert_eq!(result.document.len(), 3);
/// assert_eq!(result.span_list.len(), 5);
/// let source = |index: usize| &input[result.span_list[index].clone()];
/// assert_eq!(source(0), "'中'");
/// assert_eq!(source(1), "[80, 443]");
/// assert_eq!(source(2), "80");
/// assert_eq!(source(3), "443");
/// assert_eq!(source(4), "+5.00");
/// assert_eq!(result.document.get("rate").unwrap().as_float(), Some(5.0));
/// ```
pub struct DocumentWithSpanList {
    /// 与 [`parse`] 解析同一输入得到的有序文档相同。
    pub document: Imc,
    /// 按值树先序排列。先记录容器，再按出现顺序递归记录成员值或数组元素。
    /// 空容器也占一个区间。隐式根对象和键名没有区间，空文档的列表为空。
    pub span_list: Vec<std::ops::Range<usize>>,
}

/// 解析整份配置，同时记录各值的原文位置。
///
/// 字符串区间包含引号和原始转义序列。容器区间从左括号到右括号，
/// 包含内部的空白、注释和尾逗号。值前后的空白和注释不计入该值的区间。
/// 若只需要解析后的值，使用 [`parse`] 可省去区间列表。
///
/// # 错误
///
/// 与 [`parse`] 相同，语法错误或嵌套超限时返回 [`ParseError`]。
/// 该函数不限制输入大小，如需限制，请在调用前检查 `input.len()`。
///
/// # 示例
///
/// ```
/// let input = "items = [ # 备注\n  '你好',\n] # 行尾";
/// let result = oime_imc::parse_with_span_list(input).unwrap();
/// let value_list: Vec<_> = result.span_list.into_iter().map(|span| &input[span]).collect();
/// assert_eq!(value_list, ["[ # 备注\n  '你好',\n]", "'你好'"]);
/// ```
pub fn parse_with_span_list(input: &str) -> Result<DocumentWithSpanList, ParseError> {
    parser::Parser::new(input).parse_with_span_list()
}
