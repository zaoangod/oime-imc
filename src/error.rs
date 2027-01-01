//! 解析错误及其原因。

use std::fmt;

/// 解析失败时返回的错误，包含出错原因和位置。
///
/// 行号和列号均从 1 开始。每个 Unicode 标量值占一列，列号不能直接用作
/// UTF-8 字节下标或终端显示宽度。解析器只返回首先检测到的错误。
///
/// 用 [`ErrorKind`] 匹配错误原因。[`fmt::Display`] 使用 `行:列 -> 原因` 格式，
/// 消息可能包含输入中的键名或非法裸值。若配置含敏感数据，记录日志时可只提取所需字段。
///
/// 通过 [`crate::from_str`] 或 [`crate::from_str_with_size_limit`] 直接转换时，
/// 可从 [`crate::FromImcErrorKind::Parse`] 取出此错误。字段类型或范围不符发生在
/// 解析之后，相关位置见 [`crate::FromImcError::path`]。
///
/// # 示例
///
/// ```
/// use oime_imc::{ErrorKind, parse};
///
/// let line = "a = '中😀' !";
/// let error = parse(&format!("# 注释\r\n{line}")).unwrap_err();
/// assert_eq!(error.kind, ErrorKind::TrailingCharacter('!'));
/// assert_eq!((error.line, error.column), (2, 10));
/// assert_eq!(line.find('!'), Some(14)); // 从行首算起的 UTF-8 字节偏移
/// assert!(error.to_string().starts_with("2:10 -> unexpected character '!'"));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    /// 解析器首先检测到的错误，可按变体匹配以取得相关的键、字符或限制值。
    pub kind: ErrorKind,
    /// 错误在输入中的行号，从 1 开始。LF、CRLF 和单独的 CR 各计一次换行。
    pub line: usize,
    /// 错误在该行中的列号，从 1 开始。每个 Unicode 标量值（包括制表符）占一列。
    pub column: usize,
}

/// 解析错误原因。
///
/// 通过 [`ParseError::kind`] 取得。重复键只报告当前对象中的键名，
/// 非法键字符定位到该字符。嵌套成员应写在 `{}` 内。
///
/// ```
/// use oime_imc::{ErrorKind, parse};
///
/// let duplicate = parse("app = { port = 80,\n  port = 81 }").unwrap_err();
/// assert_eq!(duplicate.kind, ErrorKind::DuplicateKey("port".into()));
/// assert_eq!((duplicate.line, duplicate.column), (2, 3));
///
/// let invalid = parse("app.port = 80").unwrap_err();
/// assert_eq!(invalid.kind, ErrorKind::InvalidKeyCharacter('.'));
/// assert_eq!((invalid.line, invalid.column), (1, 4));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorKind {
    /// 键为空，例如 `= "abc"`。
    EmptyKey,
    /// 键中包含非法字符，例如点号、引号、连字符或键名开头的数字。文件开头的 BOM 也会触发此错误。
    InvalidKeyCharacter(
        /// 违反键命名规则的原始字符。
        char,
    ),
    /// 键之后缺少 `=`，包括读完键就遇到注释、行尾或文件结尾。
    ExpectEqualSign,
    /// 需要一个值，例如 `=` 后直接换行或数组中出现连续逗号。
    ExpectValue,
    /// 裸值不符合整数、小数或布尔值的语法，或数值超出范围。
    ///
    /// 错误位置指向裸值的第一个字符。例如 `rate = -2.5E-2` 使用了指数写法，
    /// 错误位置在第 8 列的负号上，变体保留整个 `-2.5E-2`。
    /// [`fmt::Display`] 会根据原文提示格式问题或数值范围。程序应匹配此变体来判断错误类型。
    InvalidBareValue(
        /// 裸值在输入中的原文，例如溢出的整数字面量会保留全部数字。
        String,
    ),
    /// 一个对象成员或数组元素后出现了逗号和闭合符号以外的内容。
    /// 若直接到达输入末尾，则返回 [`Self::MissingClosingBrace`] 或 [`Self::MissingClosingBracket`]。
    ExpectComma,
    /// 数组或对象在可以结束的位置遇到另一种容器的闭合符号，位置指向写错的括号。
    /// 若对象成员仍缺少值，则先报告 [`Self::ExpectValue`]。
    ///
    /// ```
    /// use oime_imc::{ErrorKind, parse};
    ///
    /// let error = parse("items = [1,}").unwrap_err();
    /// assert_eq!(error.kind, ErrorKind::DelimiterMismatch { target: ']', actual: '}' });
    /// let error = parse("app = { port = ]").unwrap_err();
    /// assert_eq!(error.kind, ErrorKind::ExpectValue);
    /// ```
    DelimiterMismatch {
        /// 当前容器需要的闭合符号，即 `]` 或 `}`。
        target: char,
        /// 实际遇到的闭合符号。
        actual: char,
    },
    /// 顶层键值对之后出现意外字符，例如同一行的第二个键。
    TrailingCharacter(
        /// 完整的顶层键值对之后遇到的首个意外字符。
        char,
    ),
    /// 容器嵌套超过 [`crate::MAX_DEPTH`]。错误位置指向超限对象或数组的起始括号。
    NestingTooDeep,
    /// 输入字节数超过 [`crate::parse_with_size_limit`] 或 [`crate::from_str_with_size_limit`] 的上限。
    /// 此错误在解析前报告，位置固定为 `1:1`。
    InputTooLarge {
        /// 整份输入的 UTF-8 字节数。
        actual: usize,
        /// 调用方允许的最大 UTF-8 字节数，恰好等于上限时可继续解析。
        limit: usize,
    },
    /// 到达输入末尾时仍未找到闭合引号，错误位置指向起始引号。
    /// 转义序列之外的物理换行会先触发 [`Self::RawControlCharacter`]。
    MissingClosingQuote,
    /// 在允许注释的位置读到 `/*` 后找不到 `*/`，错误位置指向起始 `/*`。
    /// 键名后缺少 `=` 或 `=` 后缺少值时，遇到 `/*` 会先报告
    /// [`Self::ExpectEqualSign`] 或 [`Self::ExpectValue`]。
    MissingClosingBlockComment,
    /// 双引号字符串中的反斜杠位于输入末尾，没有后续转义字符。位置指向反斜杠。
    IncompleteEscape,
    /// 双引号字符串中出现不支持的转义，错误位置指向反斜杠。
    InvalidEscape(
        /// 紧跟在反斜杠后面的字符，例如 `\q` 中的 `q`。空白和控制字符在错误消息中显示为 Unicode 码点。
        char,
    ),
    /// Unicode 转义的位数、十六进制数字或标量值非法，错误位置指向反斜杠。
    InvalidUnicodeEscape,
    /// 字符串中直接出现了受限控制字符。要表示该字符，请在双引号中使用转义序列。
    /// 双引号中，反斜杠后紧跟控制字符会触发 [`Self::InvalidEscape`]，
    /// Unicode 转义的十六进制数字中出现控制字符会触发 [`Self::InvalidUnicodeEscape`]。
    RawControlCharacter(
        /// 字符串中直接出现的控制字符，错误消息以 Unicode 码点显示该字符。
        char,
    ),
    /// 对象未闭合，缺少 `}`。
    MissingClosingBrace,
    /// 数组未闭合，缺少 `]`。
    MissingClosingBracket,
    /// 同一作用域内的键重复。后一个值解析成功后，错误指向重复的键名开头。
    /// 如果该值本身不合法，解析器会先报告值的错误。
    DuplicateKey(
        /// 当前作用域内重复的键名。
        String,
    ),
    /// 数组的直接元素类型不一致，错误位置指向第一个类型不符的元素。
    /// 例如 `a = [1, 2.0]` 中 `target` 为 `"integer"`，`actual` 为 `"float"`。
    ArrayElementTypeMismatch {
        /// 首个与预期类型不符的元素的类型名，取自 [`crate::Value::type_name`]。
        actual: &'static str,
        /// 该数组首个直接元素的类型名，后续直接元素应与之相同。
        target: &'static str,
    },
}

impl fmt::Display for ParseError {
    /// 将文本位置和错误原因组合为 `行:列 -> 原因`。
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}:{} -> {}", self.line, self.column, self.kind)
    }
}

impl fmt::Display for ErrorKind {
    /// 将错误原因及相关的键、字符或类型格式化为英文诊断信息。
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ErrorKind::EmptyKey => write!(formatter, "key cannot be empty"),
            ErrorKind::InvalidKeyCharacter(character) => {
                write!(formatter, "key contains invalid character: {character:?}")
            }
            ErrorKind::ExpectEqualSign => write!(formatter, "expected `=` after key"),
            ErrorKind::ExpectValue => write!(formatter, "expected a string, number, boolean, object, or array"),
            ErrorKind::InvalidBareValue(value) => format_invalid_bare_value(value, formatter),
            ErrorKind::ExpectComma => write!(formatter, "expected `,` or a closing delimiter"),
            ErrorKind::DelimiterMismatch {
                target,
                actual,
            } => {
                write!(formatter, "mismatched closing delimiter: expected `{target}`, found `{actual}`")
            }
            ErrorKind::TrailingCharacter(character) => write!(
                formatter,
                "unexpected character {character:?} after key-value pair; expected a newline or end of input"
            ),
            ErrorKind::NestingTooDeep => write!(formatter, "nesting depth exceeds the maximum of {}", crate::MAX_DEPTH),
            ErrorKind::InputTooLarge {
                actual,
                limit,
            } => write!(formatter, "input size {actual} bytes exceeds the maximum of {limit} bytes"),
            ErrorKind::MissingClosingQuote => write!(formatter, "unterminated string"),
            ErrorKind::MissingClosingBlockComment => write!(formatter, "unterminated block comment; expected `*/`"),
            ErrorKind::IncompleteEscape => write!(formatter, "unterminated escape sequence"),
            ErrorKind::InvalidEscape(character) if character.is_control() || character.is_whitespace() => {
                write!(formatter, "unsupported escape sequence: backslash followed by U+{:04X}", *character as u32)
            }
            ErrorKind::InvalidEscape(character) => write!(formatter, "unsupported escape sequence: \\{character}"),
            ErrorKind::InvalidUnicodeEscape => {
                write!(formatter, "Unicode escape must be a valid `\\uXXXX` or `\\UXXXXXXXX` sequence")
            }
            ErrorKind::RawControlCharacter(character) => {
                write!(formatter, "control character U+{:04X} must be escaped", *character as u32)
            }
            ErrorKind::MissingClosingBrace => write!(formatter, "unterminated object; expected `}}`"),
            ErrorKind::MissingClosingBracket => write!(formatter, "unterminated array; expected `]`"),
            ErrorKind::DuplicateKey(key) => write!(formatter, "duplicate key: {key:?}"),
            ErrorKind::ArrayElementTypeMismatch {
                target,
                actual,
            } => write!(formatter, "array elements must have the same type: expected {target}, found {actual}"),
        }
    }
}

impl std::error::Error for ParseError {}

/// 只在显示错误时分析裸值。保留原文的调试转义，避免控制字符直接出现在消息中。
fn format_invalid_bare_value(value: &str, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(formatter, "invalid bare value {value:?}: ")?;
    let (sign, magnitude) = if value.starts_with(['+', '-']) {
        value.split_at(1)
    } else {
        ("", value)
    };

    if ["NaN", "inf", "infinity"]
        .iter()
        .any(|literal| magnitude.eq_ignore_ascii_case(literal))
    {
        return formatter.write_str("expected a finite number. NaN and infinity are not supported");
    }
    // 用标准库确认完整的指数写法，避免将 hello、1example 等文本误判为科学计数法。
    if magnitude.contains(['e', 'E']) && value.parse::<f64>().is_ok() {
        return formatter.write_str("scientific notation is not supported. Write the number without an exponent");
    }
    if !magnitude.bytes().all(|byte| byte.is_ascii_digit() || byte == b'.') {
        if matches!(magnitude.as_bytes(), [b'0'..=b'9', ..] | [b'.', b'0'..=b'9', ..]) {
            return formatter.write_str(
                "use ASCII decimal digits with an optional decimal point. Enclose strings in single or double quotes",
            );
        }
        return formatter
            .write_str("expected a number, `true`, or `false`. Enclose strings in single or double quotes");
    }
    if magnitude.is_empty() || magnitude == "." {
        return formatter.write_str("expected digits in the number");
    }
    if matches!(magnitude.as_bytes(), [b'0', b'0'..=b'9', ..]) {
        return formatter
            .write_str("leading zeros are not allowed in the integer part. Quote the value to preserve them");
    }

    match magnitude.split_once('.') {
        Some((_, fraction)) if fraction.contains('.') => formatter.write_str("multiple decimal points in one number"),
        Some(("", _)) => write!(formatter, "missing digits before the decimal point. Try `{sign}0{magnitude}`"),
        Some((_, "")) => {
            formatter.write_str("missing digits after the decimal point")?;
            // 原整数部分可能已经超出 f64 范围，此时补零也得不到合法小数。
            if value.parse::<f64>().is_ok_and(f64::is_finite) {
                write!(formatter, ". Try `{value}0`")?;
            }
            Ok(())
        }
        None if value.parse::<i64>().is_err() => {
            write!(formatter, "integer out of range for i64 ({} to {})", i64::MIN, i64::MAX)
        }
        Some(_) if value.parse::<f64>().is_ok_and(|number| !number.is_finite()) => {
            formatter.write_str("floating-point value out of range for f64. Use a finite value")
        }
        // 调用方也可以手动构造 InvalidBareValue，不能假定原文一定越界。
        _ => formatter.write_str("expected a number, `true`, or `false`"),
    }
}
