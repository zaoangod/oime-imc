//! 将解析后的 [`Value`] 转换为 Rust 类型。
//!
//! [`from_str`] 和 [`from_document`] 都将根对象借给 [`FromImc::from_imc`]。
//! 字段读取和数组转换在错误向外返回时，依次把字段名和下标加到路径开头。
//! 解析错误保留原始行列号，不参与路径拼接。

use crate::value::find_member;
use crate::{Imc, ParseError, Value};
use std::collections::HashSet;
use std::fmt;

/// 将 Imc 值转换为 Rust 类型。
///
/// [`from_str`] 和 [`from_document`] 转换整个文档的根对象。只需转换某个
/// 子树时，可直接对该值调用 `T::from_imc`。应用可以为结构体或枚举手动
/// 实现这个 trait，通过 [`ObjectRef`] 读取字段，用 [`FromImcError::message`]
/// 报告自定义校验错误。
///
/// 返回的 `Self` 不能借用本次传入的 `value`。只需临时读取文本时，
/// 直接使用 [`Value::as_str`] 可以省去构造 `String` 的开销。
///
/// # 内置转换
///
/// | 目标类型 | 转换规则 |
/// | --- | --- |
/// | `String`、`bool` | 分别只接受字符串和布尔值。`"true"` 始终是字符串。 |
/// | 标准整数类型 | 只接受 Imc 整数，并检查目标类型的范围。即使目标是 `u128`，输入的整数字面量也必须在 `i64` 范围内。 |
/// | `f32`、`f64` | 接受整数和浮点数，结果必须有限。舍入可能损失精度。 |
/// | `Vec<T>` | 按顺序转换数组，首个失败元素的下标会加入错误路径。 |
/// | `Option<T>` | 对已存在的值转换成功后返回 `Some`。允许字段缺失时使用 [`ObjectRef::optional`]。 |
/// | `Box<T>` | 将成功转换的 `T` 装箱。 |
/// | [`Value`] | 克隆当前值及其全部子节点。 |
///
/// 数值语法在类型转换前检查。即使字段的目标类型是 `f64`，`rate = 1e3` 也会在
/// 解析时触发 [`crate::ErrorKind::InvalidBareValue`]。写成 `rate = '1e3'` 会得到
/// 字符串，转换为 `f64` 时返回 [`FromImcErrorKind::TypeMismatch`]。可写成 `rate = 1000.0`。
///
/// # 示例
///
/// ```
/// use oime_imc::{FromImc, FromImcError, ObjectRef, Value};
///
/// struct Server {
///     host: String,
///     port: u16,
/// }
///
/// impl FromImc for Server {
///     fn from_imc(value: &Value) -> Result<Self, FromImcError> {
///         let object = ObjectRef::from_value(value)?;
///         Ok(Self {
///             host: object.require("host")?,
///             port: object.require("port")?,
///         })
///     }
/// }
///
/// let document = oime_imc::parse("server = { host = 'localhost', port = 8080 }").unwrap();
/// let server = Server::from_imc(document.get("server").unwrap()).unwrap();
/// assert_eq!(server.host, "localhost");
/// assert_eq!(server.port, 8080);
/// ```
pub trait FromImc: Sized {
    /// 借用 `value` 构造目标值。转换失败时返回相对于当前值的 [`FromImcError`]。
    ///
    /// 通过 [`from_str`] 或 [`from_document`] 调用时，`value` 始终是根对象。
    /// 直接调用时可传入任意子值。内置标量转换失败时，路径为空，`$` 表示该值本身。
    ///
    /// [`ObjectRef::require`] 等方法会自动在错误路径前补上字段名。
    /// 若在读取后自行校验字段，可用 [`FromImcError::at_field`] 标明出错字段。
    fn from_imc(value: &Value) -> Result<Self, FromImcError>;
}

/// Imc 对象的借用视图，用于手动实现 [`FromImc`]。
///
/// 视图借用原对象的有序成员，不复制键值对，也不建立额外的查询索引。
/// 读取方法只查找当前层的直接成员。需要拒绝多余字段时，在每层调用
/// [`reject_unknown_field`](Self::reject_unknown_field)。
/// 例如 `server = { port = 8080 }` 中，需先取得 `server` 的对象视图，再读取 `port`。
///
/// | 方法 | 字段缺失 | 字段存在但转换失败 |
/// | --- | --- | --- |
/// | [`require`](Self::require) | [`MissingField`](FromImcErrorKind::MissingField) | 返回错误 |
/// | [`optional`](Self::optional) | `Ok(None)` | 返回错误 |
/// | [`value_or`](Self::value_or) | `Ok(default)` | 返回错误 |
///
/// # 示例
///
/// ```
/// use oime_imc::ObjectRef;
///
/// let document = oime_imc::parse("server = { port = 8080, retries = '3' }").unwrap();
/// let server = ObjectRef::from_value(document.get("server").unwrap()).unwrap();
///
/// let port: u16 = server.require("port").unwrap();
/// assert_eq!(port, 8080);
/// assert_eq!(server.optional::<String>("host").unwrap(), None);
/// assert!(!server.value_or("tls", false).unwrap());
/// let error = server.value_or("retries", 3_u8).unwrap_err();
/// assert_eq!(error.to_string(), "at $.retries: expected integer, found string");
/// ```
#[derive(Debug, Clone, Copy)]
pub struct ObjectRef<'a> {
    /// 从原对象借用的有序成员切片，每项依次为字段名和字段值。
    kv: &'a [(String, Value)],
}

impl<'a> ObjectRef<'a> {
    /// 从 `value` 创建对象视图。对其他类型的值返回 [`FromImcErrorKind::TypeMismatch`]。
    pub fn from_value(value: &'a Value) -> Result<Self, FromImcError> {
        match value {
            Value::Object(kv) => Ok(Self {
                kv,
            }),
            other => Err(FromImcError::type_mismatch("object", other.type_name())),
        }
    }

    /// 借用字段的原始值。字段不存在时返回 `None`。
    ///
    /// 按成员出现顺序线性查找，返回第一个同名值，行为与 [`Value::get`] 一致。
    /// 返回的引用与原对象共享生命周期。
    /// 例如 `object.get("name").and_then(Value::as_str)` 可直接借用字符串。
    pub fn get(&self, key: &str) -> Option<&'a Value> {
        find_member(self.kv, key)
    }

    /// 读取并转换必填字段。
    ///
    /// 字段缺失时返回 [`FromImcErrorKind::MissingField`]，即使 `T` 是 `Option<U>`
    /// 也要求字段存在。允许省略该字段时，请用 [`Self::optional`]。
    /// 字段缺失或值转换失败时，对应的字段名会加入错误路径。
    ///
    /// ```
    /// use oime_imc::{FromImcErrorKind, ObjectRef, parse};
    ///
    /// let document = parse("server = { port = '80' }").unwrap();
    /// let server = ObjectRef::from_value(document.get("server").unwrap()).unwrap();
    /// let error = server.require::<Option<u8>>("retries").unwrap_err();
    /// assert_eq!(error.kind, FromImcErrorKind::MissingField("retries".into()));
    /// assert_eq!(server.optional::<u8>("retries").unwrap(), None);
    ///
    /// // port 存在，带引号的 '80' 不能转换为整数。
    /// let error = server.optional::<u16>("port").unwrap_err();
    /// assert!(matches!(error.kind, FromImcErrorKind::TypeMismatch { .. }));
    /// ```
    pub fn require<T: FromImc>(&self, key: &str) -> Result<T, FromImcError> {
        self.optional(key)?
            .ok_or_else(|| FromImcError::missing_field(key).at_field(key))
    }

    /// 读取并转换可选字段。字段不存在时返回 `Ok(None)`。
    ///
    /// 字段存在时调用 `T::from_imc`，成功返回 `Ok(Some(value))`，失败时保留转换错误并补上字段名。
    /// Imc 没有 `null`。若目标字段为 `Option<u16>`，调用 `optional::<u16>` 即可。
    ///
    /// ```
    /// use oime_imc::{FromImcError, ObjectRef, parse};
    ///
    /// let document = parse("server = { port = 0, retry = '3' }")?;
    /// let server = ObjectRef::from_value(document.get("server").unwrap())?;
    /// assert_eq!(server.optional::<u16>("port")?, Some(0));
    /// assert_eq!(server.optional::<u16>("timeout")?, None);
    /// assert!(server.optional::<u16>("retry").is_err());
    /// # Ok::<(), FromImcError>(())
    /// ```
    pub fn optional<T: FromImc>(&self, key: &str) -> Result<Option<T>, FromImcError> {
        self.get(key)
            .map(|value| T::from_imc(value).map_err(|error| error.at_field(key)))
            .transpose()
    }

    /// 读取并转换字段。字段不存在时返回 `default`。
    ///
    /// 字段存在但转换失败时仍返回错误，不会回退到默认值。
    /// 默认值在调用前就已求值。如果构造开销较大，可先用 [`Self::optional`]
    /// 读取字段，再用 [`Option::unwrap_or_else`] 在缺失时构造默认值。
    pub fn value_or<T: FromImc>(&self, key: &str, default: T) -> Result<T, FromImcError> {
        Ok(self.optional(key)?.unwrap_or(default))
    }

    /// 拒绝不在 `field_allow_list` 中的字段。
    ///
    /// 仅通过 `require` 等方法读取已知字段时，未读取的字段会被忽略。若希望
    /// 发现配置项拼写错误，可在手动实现 [`FromImc`] 时、读取字段前调用本方法。
    /// 本方法按出现顺序报告当前层的第一个未知字段，错误路径包含该字段名。
    /// 允许列表中的名称区分大小写。此检查允许缺少字段，也不会验证字段值或递归检查子对象。
    /// 例如检查 `server = { port = 8080 }` 时，根对象允许 `server`，再由 `server` 子对象
    /// 检查 `port`。允许列表中的字段是否必填由 [`Self::require`] 等读取方法决定。
    ///
    /// # 示例
    ///
    /// ```
    /// use oime_imc::ObjectRef;
    ///
    /// let document = oime_imc::parse("server = { port = 8080, prot = 8081 }\n").unwrap();
    /// let server = ObjectRef::from_value(document.get("server").unwrap()).unwrap();
    /// let error = server.reject_unknown_field(&["port"]).unwrap_err();
    ///
    /// assert_eq!(error.to_string(), "at $.prot: unknown field \"prot\"");
    /// ```
    pub fn reject_unknown_field(&self, field_allow_list: &[&str]) -> Result<(), FromImcError> {
        // 两边都较大时才为允许列表建立临时集合，避免为每个字段反复扫描列表。
        // 集合只用于判断名称是否存在，遍历对象的顺序决定先报告哪个未知字段。
        const INDEX_THRESHOLD: usize = 64;
        let mut key_iter = self.kv.iter().map(|(key, _)| key.as_str());
        let unknown = if self.len() >= INDEX_THRESHOLD && field_allow_list.len() >= INDEX_THRESHOLD {
            let field_set: HashSet<_> = field_allow_list.iter().copied().collect();
            key_iter.find(|key| !field_set.contains(*key))
        } else {
            key_iter.find(|key| !field_allow_list.contains(key))
        };
        if let Some(key) = unknown {
            return Err(FromImcError::unknown_field(key).at_field(key));
        }
        Ok(())
    }

    /// 按出现顺序借用当前层的全部键值对。需要遍历所有字段时可直接迭代此切片。
    pub fn kv(&self) -> &'a [(String, Value)] {
        self.kv
    }

    /// 当前层的直接成员数量。
    pub fn len(&self) -> usize {
        self.kv.len()
    }

    /// 对象是否没有成员。
    pub fn is_empty(&self) -> bool {
        self.kv.is_empty()
    }
}

/// 转换错误路径中的一个组成部分。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathSegment {
    /// 进入对象成员，显示为 `.field`。
    Field(
        /// 当前层的字段名，例如 `$.server.port` 的最后一段保存 `port`。
        String,
    ),
    /// 进入数组元素，显示为 `[index]`。
    Index(
        /// 元素在当前数组中从 0 开始的下标。
        usize,
    ),
}

/// Imc 值转换失败的原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FromImcErrorKind {
    /// 转换开始前解析输入失败。
    Parse(
        /// 解析器给出的错误，保留原有的错误类别、行号和列号。
        ParseError,
    ),
    /// 对象缺少必填字段。
    MissingField(
        /// 调用方要求读取的字段名。
        String,
    ),
    /// 对象包含调用方明确拒绝的未知字段。
    UnknownField(
        /// 被拒绝的字段名。[`ObjectRef::reject_unknown_field`] 记录按出现顺序遇到的第一个未知字段。
        String,
    ),
    /// Imc 值类型与转换所需的类型不匹配。
    TypeMismatch {
        /// 转换所需的值类型，例如整数转换要求 `integer`，浮点转换接受 `number`。
        target: &'static str,
        /// 实际值的类型名，内置转换取自 [`Value::type_name`]。
        actual: &'static str,
    },
    /// 数值超出目标整数类型的范围，或转换后的浮点数为无穷大或 NaN。
    NumberOutOfRange {
        /// 用于错误提示的数值文本，内置转换根据已解析的数值生成。
        value: String,
        /// 目标 Rust 类型名。
        target: &'static str,
    },
    /// 应用自定义的转换错误。
    Message(
        /// 调用方提供的说明，显示在转换错误路径之后。
        String,
    ),
}

/// Imc 内容解析或转换失败。
///
/// 可通过 [`kind`](Self::kind) 判断失败原因，通过 [`path`](Self::path) 获取
/// 从转换起点 `$` 到出错位置的字段和下标。若直接转换某个子对象，`$` 就指
/// 这个子对象。数组下标从 0 开始。
///
/// 解析失败时，路径为空，[`FromImcErrorKind::Parse`] 保留底层 [`ParseError`]
/// 的行列号，也可通过 [`std::error::Error::source`] 访问。根值本身转换失败时
/// 路径也为空，因此应通过错误种类区分两种情况。
///
/// # 示例
///
/// ```
/// use oime_imc::{FromImcError, PathSegment};
///
/// let error = FromImcError::message("port must be nonzero")
///     .at_field("port")
///     .at_index(1)
///     .at_field("servers");
///
/// assert_eq!(error.path[1], PathSegment::Index(1));
/// assert_eq!(error.to_string(), "at $.servers[1].port: port must be nonzero");
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FromImcError {
    /// 失败原因。
    pub kind: FromImcErrorKind,
    /// 从转换起点到出错位置的字段和下标。起点自身转换失败或输入解析失败时为空。
    pub path: Vec<PathSegment>,
}

impl FromImcError {
    /// 创建带自定义消息的转换错误，初始路径为空。
    ///
    /// 用于表达类型和范围检查之外的业务规则。若在字段所属的对象中校验，
    /// 请用 [`Self::at_field`] 指明字段。若在字段类型自己的 [`FromImc`] 实现中
    /// 报错，外层的 [`ObjectRef::require`] 会自动补上字段名。
    pub fn message(message: impl Into<String>) -> Self {
        Self {
            kind: FromImcErrorKind::Message(message.into()),
            path: Vec::new(),
        }
    }

    /// 创建类型不匹配错误，初始路径为空。
    ///
    /// `target` 表示可接受的 Imc 类型，如 `"integer"` 或 `"number"`。
    /// `actual` 通常由 [`Value::type_name`] 取得。类型正确但数值越界时，
    /// 请使用 [`Self::number_out_of_range`]。
    pub fn type_mismatch(target: &'static str, actual: &'static str) -> Self {
        Self {
            kind: FromImcErrorKind::TypeMismatch {
                target,
                actual,
            },
            path: Vec::new(),
        }
    }

    /// 创建缺少必填字段的错误，初始路径为空。
    pub fn missing_field(field: impl Into<String>) -> Self {
        Self {
            kind: FromImcErrorKind::MissingField(field.into()),
            path: Vec::new(),
        }
    }

    /// 创建未知字段错误，初始路径为空。
    pub fn unknown_field(field: impl Into<String>) -> Self {
        Self {
            kind: FromImcErrorKind::UnknownField(field.into()),
            path: Vec::new(),
        }
    }

    /// 创建数值越界错误，初始路径为空。
    ///
    /// `target` 是目标 Rust 类型名，如 `"u16"`。内置转换从数值生成 `value`，
    /// 因此错误中的 `"70000"` 也可能来自输入中的 `+70000`。
    pub fn number_out_of_range(value: impl Into<String>, target: &'static str) -> Self {
        Self {
            kind: FromImcErrorKind::NumberOutOfRange {
                value: value.into(),
                target,
            },
            path: Vec::new(),
        }
    }

    /// 在错误路径最前面插入对象字段。解析错误保留源文本位置，路径不变。
    ///
    /// [`ObjectRef::require`] 已经为读取失败的字段添加路径。若字段读取成功，
    /// 后续业务校验失败，需为新建的错误补上字段名。外层数组会自动补上下标。
    ///
    /// ```
    /// use oime_imc::{FromImc, FromImcError, ObjectRef, Value, parse};
    ///
    /// #[derive(Debug)]
    /// struct Server {
    ///     port: u16,
    /// }
    ///
    /// impl FromImc for Server {
    ///     fn from_imc(value: &Value) -> Result<Self, FromImcError> {
    ///         let server = ObjectRef::from_value(value)?;
    ///         let port = server.require("port")?;
    ///         if port == 0 {
    ///             return Err(FromImcError::message("port must be nonzero").at_field("port"));
    ///         }
    ///         Ok(Self { port })
    ///     }
    /// }
    ///
    /// let document = parse("servers = [{ port = 80 }, { port = 0 }]").unwrap();
    /// let error = Vec::<Server>::from_imc(document.get("servers").unwrap()).unwrap_err();
    /// assert_eq!(error.to_string(), "at $[1].port: port must be nonzero");
    /// ```
    pub fn at_field(mut self, field: impl Into<String>) -> Self {
        if !matches!(self.kind, FromImcErrorKind::Parse(_)) {
            self.path.insert(0, PathSegment::Field(field.into()));
        }
        self
    }

    /// 在错误路径最前面插入从 0 开始的数组下标。解析错误的路径不变。
    ///
    /// `Vec<T>` 的转换会自动补上下标。自行逐项校验时，从内到外依次补上各层位置。
    ///
    /// ```
    /// use oime_imc::FromImcError;
    ///
    /// let port_list = [80_u16, 0, 443];
    /// let index = port_list.iter().position(|&port| port == 0).unwrap();
    /// let error = FromImcError::message("port must be nonzero").at_index(index).at_field("ports");
    /// assert_eq!(error.to_string(), "at $.ports[1]: port must be nonzero");
    /// ```
    pub fn at_index(mut self, index: usize) -> Self {
        if !matches!(self.kind, FromImcErrorKind::Parse(_)) {
            self.path.insert(0, PathSegment::Index(index));
        }
        self
    }

    /// 写入根标记 `$`，再按顺序写入每一层的字段名或下标。
    fn format_path(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("$")?;
        for segment in &self.path {
            match segment {
                PathSegment::Field(field) => write!(formatter, ".{field}")?,
                PathSegment::Index(index) => write!(formatter, "[{index}]")?,
            }
        }
        Ok(())
    }
}

impl fmt::Display for FromImcError {
    /// 解析错误沿用源文本的行列号，转换错误显示值树中的路径和失败原因。
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let FromImcErrorKind::Parse(error) = &self.kind {
            return error.fmt(formatter);
        }

        write!(formatter, "at ")?;
        self.format_path(formatter)?;
        formatter.write_str(": ")?;
        match &self.kind {
            FromImcErrorKind::Parse(_) => unreachable!(),
            FromImcErrorKind::MissingField(field) => write!(formatter, "missing required field {field:?}"),
            FromImcErrorKind::UnknownField(field) => write!(formatter, "unknown field {field:?}"),
            FromImcErrorKind::TypeMismatch {
                target,
                actual,
            } => {
                write!(formatter, "expected {target}, found {actual}")
            }
            FromImcErrorKind::NumberOutOfRange {
                value,
                target,
            } => {
                write!(formatter, "number {value} is out of range for {target}")
            }
            FromImcErrorKind::Message(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for FromImcError {
    /// 解析失败时可沿错误链取得底层的 [`ParseError`]。
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match &self.kind {
            FromImcErrorKind::Parse(error) => Some(error),
            _ => None,
        }
    }
}

impl From<ParseError> for FromImcError {
    /// 保留解析错误的文本位置，此时尚无值树路径。
    fn from(error: ParseError) -> Self {
        Self {
            kind: FromImcErrorKind::Parse(error),
            path: Vec::new(),
        }
    }
}

/// 解析 Imc 内容，并将根对象转换为 `T`。
///
/// 先将全部输入解析为 [`Value::Object`]，再调用 `T::from_imc`。即使目标类型
/// 只使用部分字段，其他字段的语法也必须合法。直接转换省去文档的顶层查询索引，
/// 仍会构建完整的值树。需要限制输入字节数时，使用 [`from_str_with_size_limit`]。
///
/// # 错误
///
/// 语法错误以 [`FromImcErrorKind::Parse`] 形式返回，此时路径为空。
/// 字段或数组元素转换失败时，错误路径指向对应的字段或下标。
///
/// # 示例
///
/// ```
/// use oime_imc::{FromImc, FromImcError, ObjectRef, Value, from_str};
///
/// #[derive(Debug)]
/// struct Config {
///     port_list: Vec<u16>,
/// }
///
/// impl FromImc for Config {
///     fn from_imc(value: &Value) -> Result<Self, FromImcError> {
///         let object = ObjectRef::from_value(value)?;
///         Ok(Self { port_list: object.require("ports")? })
///     }
/// }
///
/// let config = from_str::<Config>("ports = [80, 443]").unwrap();
/// assert_eq!(config.port_list, [80, 443]);
///
/// let error = from_str::<Config>("ports = [80, 70000]").unwrap_err();
/// assert_eq!(error.to_string(), "at $.ports[1]: number 70000 is out of range for u16");
/// ```
pub fn from_str<T: FromImc>(input: &str) -> Result<T, FromImcError> {
    from_str_with_size_limit(input, usize::MAX)
}

/// 在指定 UTF-8 字节数上限内解析 Imc 内容，并将根对象转换为 `T`。
///
/// 与 [`crate::parse_with_size_limit`] 一样，在开始解析前比较 `input.len()`
/// 和 `byte_limit`。恰好等于上限时允许解析。上限只约束输入的字节数，
/// 值树和转换结果占用的内存取决于实际内容及目标类型。
///
/// # 错误
///
/// 超限时返回 [`FromImcErrorKind::Parse`] 包装的 [`crate::ErrorKind::InputTooLarge`]，
/// 错误位置固定为 `1:1`。输入未超限时，错误处理与 [`from_str`] 相同。
///
/// # 示例
///
/// ```
/// use oime_imc::{ErrorKind, FromImcErrorKind, ParseError, Value, from_str_with_size_limit};
///
/// let input = "name = '中'";
/// let value: Value = from_str_with_size_limit(input, input.len()).unwrap();
/// assert_eq!(value.get("name").unwrap().as_str(), Some("中"));
///
/// let error = from_str_with_size_limit::<Value>(input, input.len() - 1).unwrap_err();
/// assert!(matches!(error.kind, FromImcErrorKind::Parse(ParseError {
///     kind: ErrorKind::InputTooLarge { .. },
///     ..
/// })));
/// assert!(error.path.is_empty());
/// ```
pub fn from_str_with_size_limit<T: FromImc>(input: &str, byte_limit: usize) -> Result<T, FromImcError> {
    let member_list = crate::parser_with_size_limit(input, byte_limit)?.parse_member_list()?;
    T::from_imc(&Value::Object(member_list))
}

/// 借用已解析的文档并转换为 `T`，不会重新解析或预先克隆值树。
///
/// 将文档的根对象直接借给 [`FromImc`]，转换成功或失败后均可继续查询文档，
/// 或将其转换为其他类型。目标值仍由 `FromImc` 创建，例如 `String` 字段会
/// 被克隆。目标类型为 [`Value`] 时会克隆整棵值树。
///
/// # 错误
///
/// 返回 `T::from_imc` 的转换错误。文档已经解析成功，此处无需再检查输入语法。
///
/// # 示例
///
/// ```
/// use oime_imc::{Value, from_document, parse};
///
/// let document = parse("name = 'ice'").unwrap();
/// // 根值是对象。转换为 String 失败后，仍可转换为其他类型和查询原文档。
/// assert!(from_document::<String>(&document).is_err());
/// let value: Value = from_document(&document).unwrap();
///
/// assert_eq!(value.as_object().unwrap(), document.kv());
/// assert_eq!(document.get("name").unwrap().as_str(), Some("ice"));
/// ```
pub fn from_document<T: FromImc>(document: &Imc) -> Result<T, FromImcError> {
    T::from_imc(&document.root)
}

impl FromImc for Value {
    /// 克隆并返回原值。
    fn from_imc(value: &Value) -> Result<Self, FromImcError> {
        Ok(value.clone())
    }
}

impl FromImc for String {
    /// 只接受 Imc 字符串，数字或布尔值会触发类型不匹配错误。
    fn from_imc(value: &Value) -> Result<Self, FromImcError> {
        match value {
            Value::String(value) => Ok(value.clone()),
            other => Err(FromImcError::type_mismatch("string", other.type_name())),
        }
    }
}

impl FromImc for bool {
    /// 只接受 Imc 布尔值。
    fn from_imc(value: &Value) -> Result<Self, FromImcError> {
        match value {
            Value::Boolean(value) => Ok(*value),
            other => Err(FromImcError::type_mismatch("boolean", other.type_name())),
        }
    }
}

/// 为各整数类型生成带范围检查的转换，并在越界错误中记录具体的目标类型名。
macro_rules! impl_integer {
    ($($type:ty),+ $(,)?) => {
        $(
            impl FromImc for $type {
                /// 只接受 Imc 整数，并检查是否超出目标类型的范围。
                fn from_imc(value: &Value) -> Result<Self, FromImcError> {
                    let Value::Integer(value) = value else {
                        return Err(FromImcError::type_mismatch("integer", value.type_name()));
                    };
                    <$type>::try_from(*value)
                        .map_err(|_| FromImcError::number_out_of_range(value.to_string(), stringify!($type)))
                }
            }
        )+
    };
}

impl_integer!(i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize);

impl FromImc for f64 {
    /// 接受 Imc 整数或有限浮点数，整数直接舍入到 `f64`。
    ///
    /// 绝对值超过 `2^53` 的整数可能丢失精度。需要精确整数时请转换为目标整数类型。
    fn from_imc(value: &Value) -> Result<Self, FromImcError> {
        match value {
            Value::Integer(value) => Ok(*value as f64),
            Value::Float(value) if value.is_finite() => Ok(*value),
            Value::Float(value) => Err(FromImcError::number_out_of_range(value.to_string(), "f64")),
            other => Err(FromImcError::type_mismatch("number", other.type_name())),
        }
    }
}

impl FromImc for f32 {
    /// 接受 Imc 整数或浮点数，并检查转换后是否为有限 `f32`。
    ///
    /// 绝对值超过 `2^24` 的整数可能丢失精度。浮点数转换后若为无穷大或 NaN 则返回错误。
    fn from_imc(value: &Value) -> Result<Self, FromImcError> {
        match value {
            // 整数直接舍入到 f32，避免先转为 f64 后在舍入中点附近产生二次舍入误差。
            Value::Integer(number) => Ok(*number as f32),
            Value::Float(number) => {
                let float_value = *number as f32;
                if float_value.is_finite() {
                    Ok(float_value)
                } else {
                    Err(FromImcError::number_out_of_range(number.to_string(), "f32"))
                }
            }
            other => Err(FromImcError::type_mismatch("number", other.type_name())),
        }
    }
}

impl<T: FromImc> FromImc for Vec<T> {
    /// 按原顺序逐项转换数组，空数组得到空向量。遇到第一个转换错误就停止，
    /// 每层数组都将对应的下标加到路径开头，例如 `$.matrix[1][0]`。
    fn from_imc(value: &Value) -> Result<Self, FromImcError> {
        let Value::Array(item_list) = value else {
            return Err(FromImcError::type_mismatch("array", value.type_name()));
        };
        // 首项转换成功后再一次性分配结果数组，避免类型不匹配时为整个数组预留空间。
        let mut result_iter = item_list
            .iter()
            .enumerate()
            .map(|(index, item)| T::from_imc(item).map_err(|error| error.at_index(index)));
        let Some(first) = result_iter.next().transpose()? else {
            return Ok(Vec::new());
        };
        let mut result = Vec::with_capacity(item_list.len());
        result.push(first);
        for item in result_iter {
            result.push(item?);
        }
        Ok(result)
    }
}

impl<T: FromImc> FromImc for Option<T> {
    /// 将存在的 Imc 值转换为 `T`，成功时返回 `Some`，失败时保留原错误。
    ///
    /// Imc 没有 `null`，字段的可选性请使用 [`ObjectRef::optional`]。
    fn from_imc(value: &Value) -> Result<Self, FromImcError> {
        T::from_imc(value).map(Some)
    }
}

impl<T: FromImc> FromImc for Box<T> {
    /// 透传转换结果并装箱。
    fn from_imc(value: &Value) -> Result<Self, FromImcError> {
        T::from_imc(value).map(Box::new)
    }
}
