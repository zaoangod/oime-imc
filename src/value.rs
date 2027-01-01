//! Imc 值模型及读取方法。

/// Imc 文档中的标量、数组或对象。
///
/// [`crate::parse`] 将带引号的值解析为字符串，将裸写的 `true` 和 `false` 解析为
/// 布尔值。整数保存为 `i64`，十进制小数保存为有限的 `f64`。
/// 对象按成员出现的顺序保存，数组的直接元素同型。这些约束由解析器检查。
/// 手动构造枚举时，`Value::Object` 可以含同名键，`Value::Array` 也可以含不同类型的元素。
/// [`Self::get`] 遇到同名键时返回第一项。手动构造的浮点数还可能是无穷大或 NaN。
///
/// `as_*` 方法只在变体匹配时返回 `Some`，其中 [`Self::as_number`] 同时接受
/// 整数和浮点数。需要检查整数范围或取得包含字段路径的错误时，可用
/// [`crate::FromImc`] 和 [`crate::ObjectRef`] 转换。
///
/// # 示例
///
/// ```
/// use oime_imc::{Value, parse};
///
/// let document = parse("name = 'ice'\ncount = 3\nversion = '3'").unwrap();
/// assert_eq!(document.get("name").and_then(Value::as_str), Some("ice"));
/// assert_eq!(document.get("count").and_then(Value::as_integer), Some(3));
/// assert_eq!(document.get("version").and_then(Value::as_integer), None);
/// ```
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// 文本，例如 `"测试示例"` 或 `'C:\Users\node\docs'`。
    String(
        /// 去掉两端引号的 UTF-8 文本。只有双引号字符串会解码转义。
        String,
    ),
    /// 有序数组。
    Array(
        /// 按出现顺序保存的元素。解析器要求同一数组的直接元素具有相同的值类型。
        Vec<Value>,
    ),
    /// 64 位有符号整数。
    Integer(
        /// 解析后的有符号数值，例如 `+7` 与 `7` 均保存为 `7`。带前导零的 `+007` 不合法。
        i64,
    ),
    /// 64 位浮点数。解析后只保留数值，`+12.50` 和 `12.5` 得到相同的值。
    Float(
        /// 解析器只产生有限值。手动构造此变体时不会检查数值范围。
        f64,
    ),
    /// 有序对象。
    Object(
        /// 每项依次为当前层的键和值。解析器在各个对象内分别检查键名是否重复。
        Vec<(String, Value)>,
    ),
    /// 布尔值。
    Boolean(
        /// 裸写的 `true` 或 `false` 对应的真值。
        bool,
    ),
}

impl Value {
    /// 借用解析后的 UTF-8 文本，不分配新的字符串。其他类型返回 `None`。
    ///
    /// 单引号和双引号字符串都使用 [`Value::String`]。转义处理已在解析时完成。
    /// 要区分原来的引号形式或查看转义写法，请用 [`crate::parse_with_span_list`]。
    ///
    /// ```
    /// use oime_imc::{Value, parse};
    ///
    /// let document = parse(r#"messages = ['\n', "\n"]"#).unwrap();
    /// let message_list = document.get("messages").and_then(Value::as_array).unwrap();
    /// assert_eq!(message_list[0].as_str(), Some(r"\n"));
    /// assert_eq!(message_list[1].as_str(), Some("\n"));
    /// ```
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(text) => Some(text),
            _ => None,
        }
    }

    /// 读取布尔值。带引号的 `"true"` 和 `'false'` 都是字符串，返回 `None`。
    pub fn as_boolean(&self) -> Option<bool> {
        match self {
            Value::Boolean(boolean) => Some(*boolean),
            _ => None,
        }
    }

    /// 读取整数。`5.0` 的小数部分为零，但仍是浮点数，因此返回 `None`。
    pub fn as_integer(&self) -> Option<i64> {
        match self {
            Value::Integer(number) => Some(*number),
            _ => None,
        }
    }

    /// 只读取浮点数。若也接受整数，请使用 [`Self::as_number`]。
    ///
    /// 本方法直接返回存储的数值。对手动构造的 [`Value::Float`]，
    /// 可用 [`crate::FromImc`] 转换到 `f64` 来检查数值是否有限。
    ///
    /// ```
    /// use oime_imc::{Value, parse};
    ///
    /// let document = parse("count = 5\nrate = 5.0\nlabel = '5.0'").unwrap();
    /// assert_eq!(document.get("count").and_then(Value::as_float), None);
    /// assert_eq!(document.get("count").and_then(Value::as_number), Some(5.0));
    /// assert_eq!(document.get("rate").and_then(Value::as_float), Some(5.0));
    /// assert_eq!(document.get("label").and_then(Value::as_number), None);
    /// ```
    pub fn as_float(&self) -> Option<f64> {
        match self {
            Value::Float(number) => Some(*number),
            _ => None,
        }
    }

    /// 将整数或浮点数统一读作 `f64`。其他类型返回 `None`。
    ///
    /// 绝对值超过 `2^53` 的整数可能丢失精度。需要精确整数时请使用 [`Self::as_integer`]。
    ///
    /// ```
    /// use oime_imc::Value;
    ///
    /// let number = Value::Integer(9_007_199_254_740_993);
    /// assert_eq!(number.as_float(), None);
    /// assert_eq!(number.as_number(), Some(9_007_199_254_740_992.0));
    /// assert_eq!(number.as_integer(), Some(9_007_199_254_740_993));
    /// ```
    pub fn as_number(&self) -> Option<f64> {
        match self {
            Value::Integer(number) => Some(*number as f64),
            Value::Float(number) => Some(*number),
            _ => None,
        }
    }

    /// 借用当前对象的有序成员切片。其他类型返回 `None`。
    ///
    /// 遍历切片可以一次读完当前层的成员。需要指定字段类型或设置默认值时，
    /// 可以用 [`crate::ObjectRef::from_value`]。
    ///
    /// ```
    /// use oime_imc::{Value, parse};
    ///
    /// let document = parse("colors = { primary = 'blue', accent = 'red' }").unwrap();
    /// let palette = document.get("colors").and_then(Value::as_object).unwrap();
    /// let name_list: Vec<_> = palette.iter().map(|(name, _)| name.as_str()).collect();
    /// assert_eq!(name_list, ["primary", "accent"]);
    /// ```
    pub fn as_object(&self) -> Option<&[(String, Value)]> {
        match self {
            Value::Object(member_list) => Some(member_list),
            _ => None,
        }
    }

    /// 借用数组的元素切片。空数组返回空切片，其他类型返回 `None`。
    ///
    /// ```
    /// use oime_imc::{Value, parse};
    ///
    /// let document = parse("ports = [80, 443]").unwrap();
    /// let port_list = document.get("ports").and_then(Value::as_array).unwrap();
    /// assert_eq!(port_list.get(1).and_then(Value::as_integer), Some(443));
    /// assert_eq!(port_list.get(2), None);
    /// ```
    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Value::Array(item_list) => Some(item_list),
            _ => None,
        }
    }

    /// 按键查找当前对象的直接成员。非对象或键不存在时返回 `None`。
    ///
    /// 按成员出现顺序线性查找，返回第一个同名值。与 [`crate::ObjectRef::get`]
    /// 共用查找逻辑。键名区分大小写，嵌套对象需逐层读取。
    ///
    /// ```
    /// use oime_imc::{Value, parse};
    ///
    /// let document = parse("app = { window = { width = 1280 } }").unwrap();
    /// let application = document.get("app").unwrap();
    /// assert_eq!(application.get("width"), None);
    /// let window = application.get("window").unwrap();
    /// assert_eq!(window.get("width").and_then(Value::as_integer), Some(1280));
    /// ```
    pub fn get(&self, key: &str) -> Option<&Value> {
        find_member(self.as_object()?, key)
    }

    /// 值类型的英文名称，用于错误提示。
    ///
    /// 返回值为 `"string"`、`"integer"`、`"float"`、`"boolean"`、`"object"`
    /// 或 `"array"`。
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Array(_) => "array",
            Value::Integer(_) => "integer",
            Value::Float(_) => "float",
            Value::Object(_) => "object",
            Value::String(_) => "string",
            Value::Boolean(_) => "boolean",
        }
    }
}

/// 对象值和借用视图都按出现顺序查找第一个同名成员。
pub(crate) fn find_member<'a>(member_list: &'a [(String, Value)], key: &str) -> Option<&'a Value> {
    member_list.iter().find(|(name, _)| name == key).map(|(_, value)| value)
}
