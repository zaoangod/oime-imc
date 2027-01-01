//! 手写递归下降解析器。
//!
//! 按 ASCII 分隔符扫描 UTF-8 输入，无需回溯。解析时记录字节偏移，
//! 只在首次检测到错误时换算行列号并返回 [`ParseError`]。
//!
//! 文档根与每个花括号对象独立检查键名是否重复，成员按输入顺序保存。
//! 对象和数组共用 [`MAX_DEPTH`] 限制，每进入一层容器就检查一次深度。

use crate::error::{ErrorKind, ParseError};
use crate::value::Value;
use crate::{Imc, MAX_DEPTH};
use std::collections::{HashMap, HashSet, hash_map::Entry};

/// 小对象直接扫描已有成员查重，避免为每个数组元素中的小对象分配哈希表。
const LINEAR_SEARCH_LIMIT: usize = 16;

/// 收集嵌套对象或直接转换时的根成员。键名暂时借用输入，对象结束时再转为自有字符串。
/// 构建 `Imc` 时，根成员由 [`Parser::parse_document`] 收集，顶层索引同时负责查重。
#[derive(Default)]
struct ObjectBuilder<'a> {
    member_list: Vec<(&'a str, Value)>,
    /// 仅用于本层查重。建立后包含所有已插入的键，不影响成员顺序。
    key_set: Option<HashSet<&'a str>>,
}

impl<'a> ObjectBuilder<'a> {
    /// 达到线性扫描上限后，将此前读到的键一次性加入集合。
    #[inline]
    fn insert(&mut self, key: &'a str, value: Value) -> Result<(), ErrorKind> {
        let duplicate = if self.member_list.len() < LINEAR_SEARCH_LIMIT {
            self.member_list.iter().any(|&(name, _)| name == key)
        } else {
            let key_set = self
                .key_set
                .get_or_insert_with(|| self.member_list.iter().map(|&(name, _)| name).collect());
            !key_set.insert(key)
        };
        if duplicate {
            return Err(ErrorKind::DuplicateKey(key.to_owned()));
        }
        self.member_list.push((key, value));
        Ok(())
    }

    fn into_member_list(self) -> Vec<(String, Value)> {
        // 在为键名分配空间前释放查重集合。
        drop(self.key_set);
        self.member_list
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect()
    }
}

/// 解析器借用 UTF-8 输入，`position` 始终落在字符边界上。
///
/// 多字节字符的各个字节都大于 `0x7F`。按字节搜索 ASCII 分隔符时，
/// 可以直接用命中的位置或输入末尾截取原文。
pub struct Parser<'a> {
    /// 借用的完整 Imc 源文本，用于截取词法单元和定位错误。
    content: &'a str,
    /// 下一个待扫描字符在 `content` 中的 UTF-8 字节偏移，输入末尾为 `content.len()`。
    position: usize,
    /// 普通解析和直接转换使用 `None`。记录原文时，即使文档为空也返回一个列表。
    span_list: Option<Vec<std::ops::Range<usize>>>,
}

impl<'a> Parser<'a> {
    /// 基于输入内容创建解析器。
    pub fn new(input: &'a str) -> Self {
        Parser {
            content: input,
            position: 0,
            span_list: None,
        }
    }

    /// 使用与普通文档相同的解析流程。只有整份文档解析成功后才交出区间列表。
    pub(super) fn parse_with_span_list(mut self) -> Result<crate::DocumentWithSpanList, ParseError> {
        self.span_list = Some(Vec::new());
        let document = self.parse_document()?;
        Ok(crate::DocumentWithSpanList {
            document,
            span_list: self.span_list.unwrap(),
        })
    }

    /// 直接用文档的顶层索引查重，避免先构建临时集合再逐键建立索引。
    pub(super) fn parse_document(&mut self) -> Result<Imc, ParseError> {
        let mut member_list = Vec::new();
        let mut top_level_index = HashMap::new();
        self.parse_root(|key, value| {
            let name = key.to_owned();
            let Entry::Vacant(slot) = top_level_index.entry(name.clone()) else {
                return Err(ErrorKind::DuplicateKey(name));
            };
            slot.insert(member_list.len());
            member_list.push((name, value));
            Ok(())
        })?;
        Ok(Imc {
            root: Value::Object(member_list),
            top_level_index,
        })
    }

    /// 直接转换只需要有序成员，和嵌套对象共用查重逻辑。
    pub(super) fn parse_member_list(&mut self) -> Result<Vec<(String, Value)>, ParseError> {
        let mut root = ObjectBuilder::default();
        self.parse_root(|key, value| root.insert(key, value))?;
        Ok(root.into_member_list())
    }

    /// 相邻的顶层键值对之间必须有至少一次块注释外的换行。
    fn parse_root(
        &mut self,
        mut insert: impl FnMut(&'a str, Value) -> Result<(), ErrorKind>,
    ) -> Result<(), ParseError> {
        self.skip_trivia()?;
        while self.position < self.content.len() {
            self.parse_pair(0, &mut insert)?;
            let has_line_break = self.skip_trivia()?;
            if !has_line_break && let Some(character) = self.peek_char() {
                return Err(self.error(ErrorKind::TrailingCharacter(character)));
            }
        }
        Ok(())
    }

    /// 解析 `key = value` 并将其插入当前对象。
    ///
    /// 键、`=` 和值的开头必须在同一行，因此两处空白只跳过空格和制表符。
    #[inline]
    fn parse_pair(
        &mut self,
        container_depth: usize,
        insert: impl FnOnce(&'a str, Value) -> Result<(), ErrorKind>,
    ) -> Result<(), ParseError> {
        let pair_start = self.position;
        let key = self.parse_key()?;
        self.skip_inline_whitespace();
        if self.peek_byte() != Some(b'=') {
            return Err(self.error(ErrorKind::ExpectEqualSign));
        }
        self.position += 1;
        self.skip_inline_whitespace();

        // 先解析完整的值，再检查重复键。值合法时，重复键错误仍指向键名开头。
        let value = self.parse_value(container_depth + 1)?;
        insert(key, value).map_err(|kind| self.error_at(pair_start, kind))
    }

    /// 键首只接受 ASCII 字母、下划线和 `$`，后续还允许 ASCII 数字。
    #[inline]
    fn parse_key(&mut self) -> Result<&'a str, ParseError> {
        let start = self.position;
        match self.peek_byte() {
            Some(b'a'..=b'z' | b'A'..=b'Z' | b'_' | b'$') => self.position += 1,
            Some(b'=') | None => return Err(self.error(ErrorKind::EmptyKey)),
            Some(_) => return Err(self.invalid_key_character()),
        }
        while let Some(byte) = self.peek_byte() {
            match byte {
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_' | b'$' => self.position += 1,
                // 键后紧跟注释或分隔符时，由 parse_pair 报告缺少等号。
                b'=' | b' ' | b'\t' | b'\n' | b'\r' | b'#' | b',' | b'}' | b']' => break,
                b'/' if self.content[self.position..].starts_with("/*") => break,
                _ => return Err(self.invalid_key_character()),
            }
        }
        Ok(&self.content[start..self.position])
    }

    /// 键名只允许 ASCII，报错时再解码完整字符。
    #[cold]
    fn invalid_key_character(&self) -> ParseError {
        let character = self.peek_char().expect("the key cursor points to a character");
        self.error(ErrorKind::InvalidKeyCharacter(character))
    }

    /// 读取一个值，在启用原文记录时保存它的半开字节区间。
    ///
    /// `depth` 是该值若为容器时所在的层数。字符串和其他标量不增加深度。
    #[inline]
    fn parse_value(&mut self, depth: usize) -> Result<Value, ParseError> {
        let Some(span_list) = self.span_list.as_mut() else {
            return self.read_value(depth);
        };
        // 先给父值占位，递归读取时子值会依次追加。列表可能扩容，因此只保留下标。
        let index = span_list.len();
        span_list.push(self.position..self.position);
        let value = self.read_value(depth)?;
        self.span_list.as_mut().unwrap()[index].end = self.position;
        Ok(value)
    }

    /// 根据首字节选择字符串、对象、数组或裸值的解析方式。
    /// 容器内部的值仍由 [`Self::parse_value`] 读取，保证每层都能记录区间。
    fn read_value(&mut self, depth: usize) -> Result<Value, ParseError> {
        match self.peek_byte() {
            Some(quote @ (b'"' | b'\'')) => Ok(Value::String(self.parse_string(quote)?)),
            Some(b'{') => self.parse_object(depth),
            Some(b'[') => self.parse_array(depth),
            Some(_) => self.parse_bare_value(),
            None => Err(self.error(ErrorKind::ExpectValue)),
        }
    }

    /// 解析不带引号的整数、浮点数或布尔值。
    ///
    /// 值在空白、逗号、`}`、`]` 或注释开头处结束。分隔符留给外层处理。
    /// 非法裸值的错误位置指向值的起始字符。
    fn parse_bare_value(&mut self) -> Result<Value, ParseError> {
        let start = self.position;
        let byte_slice = &self.content.as_bytes()[start..];
        let end = byte_slice.iter().enumerate().position(|(index, &byte)| {
            matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | b',' | b'}' | b']' | b'#')
                || (byte == b'/' && byte_slice.get(index + 1) == Some(&b'*'))
        });
        self.position += end.unwrap_or(byte_slice.len());

        let value = &self.content[start..self.position];
        if value.is_empty() {
            return Err(self.error(ErrorKind::ExpectValue));
        }

        parse_bare_scalar(value).ok_or_else(|| self.error_at(start, ErrorKind::InvalidBareValue(value.to_owned())))
    }

    /// 双引号字符串解码转义，单引号原始字符串保留反斜杠。
    ///
    /// 每遇到一个转义序列，就把前面的原文片段和解码后的字符追加到 `text`。
    /// 未闭合的字符串定位到起始引号，非法转义定位到反斜杠。直接出现的受限
    /// 控制字符定位到该字符本身。
    fn parse_string(&mut self, quote: u8) -> Result<String, ParseError> {
        let start = self.position;
        self.position += 1; // 消耗起始引号
        let mut text = String::new();
        // position 指向待复制片段的开头。cursor 可以经过多字节字符内部，
        // 只有遇到闭合引号或双引号字符串中的反斜杠时才按它切分原文。
        let mut cursor = self.position;
        while let Some(&byte) = self.content.as_bytes().get(cursor) {
            // 引号、反斜杠和受限控制字符全都在 ASCII 范围内。
            if !byte.is_ascii() {
                cursor += 1;
                continue;
            }
            match byte {
                candidate if candidate == quote => {
                    let tail = &self.content[self.position..cursor];
                    self.position = cursor + 1;
                    // 每个合法转义都产生一个字符，故 text 为空时，tail 就是全部内容。
                    // 单引号字符串和无转义的双引号字符串都只需复制一次。
                    if text.is_empty() {
                        return Ok(tail.to_owned());
                    }
                    text.push_str(tail);
                    return Ok(text);
                }
                b'\\' if quote == b'"' => {
                    let chunk = &self.content[self.position..cursor];
                    self.position = cursor + 1;
                    // 先验证转义，失败时不必复制前面可能很长的文本。
                    let character = self.parse_escape(cursor)?;
                    text.reserve(chunk.len() + character.len_utf8());
                    text.push_str(chunk);
                    text.push(character);
                    cursor = self.position;
                }
                control if must_escape(control) => {
                    return Err(self.error_at(cursor, ErrorKind::RawControlCharacter(char::from(control))));
                }
                _ => cursor += 1,
            }
        }
        Err(self.error_at(start, ErrorKind::MissingClosingQuote))
    }

    /// 解析反斜杠之后的单个转义序列。`start` 指向反斜杠位置，用于报错。
    fn parse_escape(&mut self, start: usize) -> Result<char, ParseError> {
        match self.next() {
            Some('b') => Ok('\u{0008}'),
            Some('t') => Ok('\t'),
            Some('n') => Ok('\n'),
            Some('f') => Ok('\u{000C}'),
            Some('r') => Ok('\r'),
            Some('"') => Ok('"'),
            Some('\\') => Ok('\\'),
            Some('u') => self.parse_unicode_escape(start, 4),
            Some('U') => self.parse_unicode_escape(start, 8),
            Some(character) => Err(self.error_at(start, ErrorKind::InvalidEscape(character))),
            None => Err(self.error_at(start, ErrorKind::IncompleteEscape)),
        }
    }

    /// 解析固定长度的十六进制 Unicode 标量值。
    ///
    /// 合法的十六进制数字各占一个字节。`str::get` 也会拒绝输入不足或末端落在
    /// 多字节字符中的切片。代理项和大于 `U+10FFFF` 的值由 `char::from_u32` 拒绝。
    fn parse_unicode_escape(&mut self, start: usize, length: usize) -> Result<char, ParseError> {
        let end = self.position + length;
        let invalid = || self.error_at(start, ErrorKind::InvalidUnicodeEscape);
        let hex_text = self.content.get(self.position..end).ok_or_else(invalid)?;
        let mut value = 0u32;
        for byte in hex_text.bytes() {
            let digit = char::from(byte).to_digit(16).ok_or_else(invalid)?;
            value = (value << 4) | digit;
        }
        let scalar = char::from_u32(value).ok_or_else(invalid)?;
        self.position = end;
        Ok(scalar)
    }

    /// `{ key = value, ... }`，允许跨行与尾逗号。
    ///
    /// 对象成员与文档根共用 [`Self::parse_pair`]，每个对象独立查重。
    fn parse_object(&mut self, depth: usize) -> Result<Value, ParseError> {
        let mut object = ObjectBuilder::default();
        self.parse_container(depth, b'}', |parser| parser.parse_pair(depth, |key, value| object.insert(key, value)))?;
        Ok(Value::Object(object.into_member_list()))
    }

    /// `[ value, ... ]`，允许跨行与尾逗号。
    ///
    /// 每层只比较直接元素的 `Value` 变体。例如 `[[1], ["x"]]` 的两个直接元素
    /// 都是数组，内层各自检查元素类型。
    fn parse_array(&mut self, depth: usize) -> Result<Value, ParseError> {
        let mut item_list: Vec<Value> = Vec::new();
        self.parse_container(depth, b']', |parser| {
            let value_start = parser.position;
            let value = parser.parse_value(depth + 1)?;
            if let Some(first) = item_list.first()
                && std::mem::discriminant(first) != std::mem::discriminant(&value)
            {
                return Err(parser.error_at(
                    value_start,
                    ErrorKind::ArrayElementTypeMismatch {
                        target: first.type_name(),
                        actual: value.type_name(),
                    },
                ));
            }
            item_list.push(value);
            Ok(())
        })?;
        Ok(Value::Array(item_list))
    }

    /// 对象和数组共用深度、分隔符和闭合检查。调用时游标指向起始括号，
    /// `parse_item` 只读取一个成员或元素，把后续的逗号或闭合括号留给这里处理。
    ///
    /// 每轮开头遇到任一右括号或输入末尾，都退出循环，统一检查闭合符号。
    /// 因此空容器和尾逗号都合法，`[1,}` 会报告括号错配。
    /// 开头或连续的逗号交给 `parse_item` 报错，分别指出键或值的问题。
    fn parse_container(
        &mut self,
        depth: usize,
        closing: u8,
        mut parse_item: impl FnMut(&mut Self) -> Result<(), ParseError>,
    ) -> Result<(), ParseError> {
        if depth > MAX_DEPTH {
            return Err(self.error(ErrorKind::NestingTooDeep));
        }
        self.position += 1; // 消耗起始括号
        loop {
            self.skip_trivia()?;
            if matches!(self.peek_byte(), None | Some(b'}' | b']')) {
                break;
            }
            parse_item(self)?;
            self.skip_trivia()?;
            if self.peek_byte() != Some(b',') {
                break;
            }
            self.position += 1;
        }

        // 空容器、尾逗号和末项后的闭合检查共用此处。
        match self.peek_byte() {
            Some(byte) if byte == closing => {
                self.position += 1;
                Ok(())
            }
            Some(actual @ (b'}' | b']')) => Err(self.error(ErrorKind::DelimiterMismatch {
                target: char::from(closing),
                actual: char::from(actual),
            })),
            None if closing == b'}' => Err(self.error(ErrorKind::MissingClosingBrace)),
            None => Err(self.error(ErrorKind::MissingClosingBracket)),
            Some(_) => Err(self.error(ErrorKind::ExpectComma)),
        }
    }

    /// 跳过空白和注释，返回是否遇到块注释外的换行。
    /// 容器只关心解析错误，内联后可省去换行标记的维护。
    #[inline(always)]
    fn skip_trivia(&mut self) -> Result<bool, ParseError> {
        let mut has_line_break = false;
        loop {
            match self.peek_byte() {
                Some(b' ' | b'\t') => self.position += 1,
                Some(b'\n' | b'\r') => {
                    has_line_break = true;
                    self.position += 1;
                }
                Some(b'#') => self.skip_line_comment(),
                Some(b'/') if self.content[self.position..].starts_with("/*") => self.skip_block_comment()?,
                _ => return Ok(has_line_break),
            }
        }
    }

    /// 保留行尾换行符，交给 `skip_trivia` 判断顶层键值对的分隔。
    fn skip_line_comment(&mut self) {
        let comment = &self.content.as_bytes()[self.position..];
        self.position += comment
            .iter()
            .position(|byte| matches!(byte, b'\n' | b'\r'))
            .unwrap_or(comment.len());
    }

    /// 从 `/*` 之后找第一个闭合标记，避免把 `/*/` 误判为空注释。
    fn skip_block_comment(&mut self) -> Result<(), ParseError> {
        let body_start = self.position + 2;
        let Some(length) = self.content[body_start..].find("*/") else {
            return Err(self.error(ErrorKind::MissingClosingBlockComment));
        };
        self.position = body_start + length + 2;
        Ok(())
    }

    /// 只跳过行内空白（空格和制表符）。
    fn skip_inline_whitespace(&mut self) {
        while matches!(self.peek_byte(), Some(b' ' | b'\t')) {
            self.position += 1;
        }
    }

    /// 查看下一个字节，只用于识别 ASCII 语法字符。
    fn peek_byte(&self) -> Option<u8> {
        self.content.as_bytes().get(self.position).copied()
    }

    /// 查看当前字符但不消耗，到末尾时返回 `None`。
    fn peek_char(&self) -> Option<char> {
        self.content.get(self.position..)?.chars().next()
    }

    /// 取出当前字符并前进其 UTF-8 字节数，到末尾时返回 `None`。
    fn next(&mut self) -> Option<char> {
        let character = self.peek_char()?;
        self.position += character.len_utf8();
        Some(character)
    }

    /// 根据当前位置计算行列号并构造错误。
    fn error(&self, kind: ErrorKind) -> ParseError {
        self.error_at(self.position, kind)
    }

    /// 根据出错处的字节偏移 `position` 计算行列号。例如查出重复键时，游标已越过它的值。
    ///
    /// `position` 须位于 UTF-8 字符边界。行列从 1 开始，每个 Unicode 标量值占一列。
    /// 只在最后一行统计 Unicode 标量值，之前的行只需按字节寻找 CR 和 LF。
    #[cold]
    fn error_at(&self, position: usize, kind: ErrorKind) -> ParseError {
        let mut line = 1;
        let mut line_start = 0;
        let prefix = &self.content[..position];
        for (index, byte) in prefix.bytes().enumerate() {
            // CRLF 只在 LF 处计一次换行。
            if byte == b'\n' || (byte == b'\r' && prefix.as_bytes().get(index + 1) != Some(&b'\n')) {
                line += 1;
                line_start = index + 1;
            }
        }
        let column = prefix[line_start..].chars().count() + 1;
        ParseError {
            kind,
            line,
            column,
        }
    }
}

/// 是否为字符串中禁止直接出现的控制字符。
///
/// 制表符 `U+0009` 可以直接出现，其余 C0 控制字符和 `U+007F` 只能在双引号中转义表示。
fn must_escape(byte: u8) -> bool {
    matches!(byte, 0x00..=0x08 | 0x0A..=0x1F | 0x7F)
}

/// 把裸值文本解析为布尔、整数或浮点数，不合法时返回 `None`。
///
/// 带引号的内容不会经过此函数，因此 `"42"` 和 `'1e3'` 始终是字符串。
fn parse_bare_scalar(text: &str) -> Option<Value> {
    match text {
        "true" => Some(Value::Boolean(true)),
        "false" => Some(Value::Boolean(false)),
        _ => parse_number(text),
    }
}

/// 解析可带正负号的十进制整数或小数。两者的整数部分都不允许前导零。
fn parse_number(text: &str) -> Option<Value> {
    let magnitude = text.strip_prefix(['-', '+']).unwrap_or(text);
    // 仅当首位 0 后紧跟数字时才有前导零，保留 0、-0 和 0.005 等写法。
    if matches!(magnitude.as_bytes(), [b'0', b'0'..=b'9', ..]) {
        return None;
    }
    if let Ok(value) = text.parse::<i64>() {
        return Some(Value::Integer(value));
    }

    // 要求小数点两侧均为非空数字串，排除越界整数、5.、.5 和科学计数法。
    let (whole, fraction) = magnitude.split_once('.')?;
    let is_digit_sequence = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    if !is_digit_sequence(whole) || !is_digit_sequence(fraction) {
        return None;
    }
    let value: f64 = text.parse().ok()?;
    value.is_finite().then_some(Value::Float(value))
}

#[cfg(test)]
mod test {
    use super::{ErrorKind, LINEAR_SEARCH_LIMIT, ObjectBuilder, Value};

    #[test]
    fn reject_duplicate_key_after_switch_to_hash_set() {
        let key_list: Vec<_> = (0..=LINEAR_SEARCH_LIMIT).map(|index| format!("k{index}")).collect();
        let mut object = ObjectBuilder::default();
        for key in &key_list[..LINEAR_SEARCH_LIMIT] {
            object.insert(key, Value::Integer(1)).unwrap();
        }
        assert!(object.key_set.is_none());
        assert_eq!(object.insert(&key_list[0], Value::Integer(2)), Err(ErrorKind::DuplicateKey(key_list[0].clone())));

        let last = &key_list[LINEAR_SEARCH_LIMIT];
        object.insert(last, Value::Integer(3)).unwrap();
        assert_eq!(object.key_set.as_ref().unwrap().len(), key_list.len());
        assert_eq!(object.insert(last, Value::Integer(4)), Err(ErrorKind::DuplicateKey(last.clone())));
        assert_eq!(object.member_list.len(), key_list.len());
    }
}
