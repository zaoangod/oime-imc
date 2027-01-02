# Imc 语法说明

Imc 是一种面向配置文件的文本格式，配置文件通常使用 `.imc` 扩展名。文档由有序键值对组成，支持字符串、整数、浮点数、布尔、对象和数组。

本文描述 `oime-imc` 仓库开发版 `0.0.1-alpha.1` 接受的语法。可用浏览器打开[单页语法图解](SYNTAX-DIAGRAMS.html)或[离线 HTML 手册](SYNTAX.html)。Rust 中的解析、查询和类型转换用法见 [README](README.md)。

[完整示例](#完整示例) · [文档结构](#文档结构) · [键](#键) · [作用域与顺序](#作用域与顺序) · [嵌套深度限制](#嵌套深度限制) · [注释和空白](#注释和空白) · [语法摘要](#语法摘要) · [常见错误](#常见错误与类型误用)

[值类型](#值类型) · [字符串](#字符串) · [转义表](#双引号普通字符串) · [原始字符串](#单引号原始字符串) · [整数](#整数) · [浮点数](#浮点数) · [布尔](#布尔) · [对象](#对象) · [数组](#数组)

文件请使用不带 BOM 的 UTF-8 编码。解析器会把文件开头的 BOM（U+FEFF）当作非法键字符，报错位置为第 1 行第 1 列。

## 完整示例

```imc
# 应用基本信息
name = "demo"
data_dir = 'C:\Users\demo\data'
version = "2026.08"
enabled = true
max_items = 100
threshold = 0.75

# 数组的直接元素必须属于同一种类型
columns = ["text", "code", "weight"]

# 用花括号定义对象，成员的值也可以是对象
server = {
    host = "127.0.0.1",
    port = 8080,
    tls = { enabled = true },
}

# 对象和数组可以跨行，并允许尾逗号
window = {
    width = 1280,
    height = 720,
}

tables = [
    { name = "base", enabled = true },
    { name = "extra", enabled = false },
]
```

## 文档结构

顶层直接写 `key = value`，不能用花括号包裹整个文档。每个顶层键值对从新的一行开始，值为对象或数组时可以跨行。空文档和只包含空白或注释的文档也合法。

```imc
name = "demo" # 行尾注释
count = 10
```

键、`=` 和值的第一个字符必须在同一行。`=` 两侧的空格或制表符可以省略，`name="demo"` 与 `name = "demo"` 等价。不能在 `name =` 后换行再写 `"demo"`。最后一行可以没有换行符。

| 位置     | 相邻项的分隔方式       | 允许尾逗号 |
|----------|------------------------|------------|
| 文档顶层 | 换行                   | 否         |
| 对象内部 | 逗号，换行不能代替逗号 | 是         |
| 数组内部 | 逗号，换行不能代替逗号 | 是         |

非空对象和数组的最后一项后面最多允许一个逗号。开头或连续出现的逗号表示缺项。数组缺少元素时（如 `[,1]`、`[1,,2]`）报 `ExpectValue`，对象缺少成员时（如 `{a=1,,}`）报 `InvalidKeyCharacter`，都指向多余的逗号。

嵌套时先闭合最内层容器。若在可以结束容器的位置写错右括号，解析器会在该字符处报告 `DelimiterMismatch`。例如 `items = [{ id = 1 ]` 需要先用 `}` 闭合对象，再用 `]` 闭合数组。字符串和注释内的括号不参与配对。

## 键

键名的首字符只允许 ASCII 字母 `a-z`、`A-Z`、下划线 `_` 或美元符号 `$`。后续字符还可以使用 ASCII 数字 `0-9`。键区分大小写，`Name` 和 `name` 是两个不同的键。

```imc
name = "demo"
app_name = "demo"
_private = true
$schema = "demo"
key2 = "demo"
```

键名不能加引号、使用转义或包含点号和连字符。`1name`、`app-name` 和 `app.name` 都不合法。要在 `app` 中定义成员 `name`，应写成 `app = { name = "demo" }`。这条规则适用于文档顶层和所有嵌套对象。

### 作用域与顺序

**同一作用域内的键名必须唯一。** 文档顶层和每个对象都有各自的作用域。不同对象可以使用相同的键名，成员按各自在源文本中的出现顺序保存。

```imc
name = "demo"
primary = { name = "main", port = 8080 }
backup = { name = "standby", port = 8081 }
```

顶层成员依次为 `name`、`primary`、`backup`。`primary` 和 `backup` 内的成员顺序都是 `name`、`port`。在 Rust 中用 `document.get("primary").and_then(|server| server.get("port"))` 逐层读取主服务器端口。

同一个键只能赋值一次，即使两次的值相同或都是对象。先写 `app = {}`，下一行再写 `app = { name = "demo" }` 会在第二个 `app` 处报告 `DuplicateKey("app")`。请把对象的全部成员写在同一对花括号内。

## 值类型

Imc 的六种值对应 Rust 的 `Value` 枚举。

| 类型   | 示例                | Rust 表示                             |
|--------|---------------------|---------------------------------------|
| 字符串 | `"hello"` 或 `'hi'` | `Value::String(String)`               |
| 整数   | `42`                | `Value::Integer(i64)`                 |
| 浮点数 | `3.14`              | `Value::Float(f64)`                   |
| 布尔   | `true`              | `Value::Boolean(bool)`                |
| 对象   | `{ name = "demo" }` | `Value::Object(Vec<(String, Value)>)` |
| 数组   | `["a", "b"]`        | `Value::Array(Vec<Value>)`            |

不带引号的标量称为裸值，只允许整数、浮点数和布尔值。Imc 没有 `null`、日期或二进制字面量。

裸值在空格、制表符、换行、逗号、`}`、`]`、`#`、`/*` 或文件结尾处结束。例如 `timeout = 80/*毫秒*/` 中的值是整数 `80`，而 `timeout = 80ms` 会把整个 `80ms` 当作非法裸值。带单位的文本请写成 `'80ms'`。

### 字符串

字符串必须用双引号或单引号包裹。双引号普通字符串和单引号原始字符串都解析为 `Value::String`，可以在同一个数组中混用。解析器不会将引号内的内容推断为数字或布尔值。

```imc
text_true = "true"
text_number = '42'
leading_zero = "001"
version = "1.0"
empty = ''
names = ["base", 'extra']
```

两种字符串都只能写在一行内。制表符 U+0009 可以直接出现。要在值中保留换行，用双引号写成 `"第一行\n第二行"`。

在转义序列之外直接写入 U+0000 至 U+0008、U+000A 至 U+001F 或 U+007F，解析器会在该字符处报告 `RawControlCharacter`。双引号中，反斜杠后紧跟控制字符会触发 `InvalidEscape`，而 `\u` 或 `\U` 所需的十六进制数字中出现控制字符会触发 `InvalidUnicodeEscape`。这两种转义错误都指向反斜杠。

#### 双引号普通字符串

双引号字符串只支持下表中的转义。单引号可以直接写入双引号字符串，写成 `\'` 会触发 `InvalidEscape`。

| 转义         | 结果                        |
|--------------|-----------------------------|
| `\b`         | 退格 U+0008                 |
| `\t`         | 制表符 U+0009               |
| `\n`         | 换行 U+000A                 |
| `\f`         | 换页 U+000C                 |
| `\r`         | 回车 U+000D                 |
| `\"`         | 双引号                      |
| `\\`         | 反斜杠                      |
| `\uXXXX`     | 4 位十六进制 Unicode 标量值 |
| `\UXXXXXXXX` | 8 位十六进制 Unicode 标量值 |

```imc
message = "line 1\nline 2"
path = "C:\\Users\\demo"
unicode = "\u4E2D\U0001F600"
```

`\u` 和 `\U` 转义必须表示合法的 Unicode 标量值。代理项 `U+D800` 至 `U+DFFF` 以及大于 `U+10FFFF` 的值非法。补充平面字符应使用例如 `\U0001F600` 的 8 位形式，不能使用 UTF-16 代理项对。

#### 单引号原始字符串

原始字符串从单引号开始，遇到下一个单引号就结束。反斜杠没有转义作用，即使紧挨着结束引号也会保留。双引号和 `#` 可以直接写在其中。

```imc
path = 'C:\Users\demo\'    # 保留末尾的反斜杠
pattern = '^\d{4}-\d{2}$'
message = '他说 "你好" #1'
literal = '\n'             # 反斜杠和字母 n
newline = "\n"             # 一个换行字符
```

原始字符串中不能用 `\'` 或连续两个单引号表示单引号。内容包含单引号时，请改用双引号字符串，例如 `message = "it's ok"`。

### 整数

整数由可选的正负号和至少一位 ASCII 数字（`0` 至 `9`）组成。`1_000`、`0xFF` 和 `0b101` 均不合法。

```imc
zero = 0
positive = 42
explicit_positive = +42
negative = -3
```

整数范围为 `-9223372036854775808` 至 `9223372036854775807`，含两端。超出 `i64` 范围的整数字面量会触发 `InvalidBareValue`，解析器不会自动将它转为浮点数。

整数禁止前导零。忽略可选的正负号后，多位整数的首位必须是 `1` 至 `9`。`0`、`+0` 和 `-0` 合法，`00`、`007` 和 `-003` 会触发 `InvalidBareValue`。要完整保留前导零或超大整数的原文，请使用字符串。

```imc
employee_id = '007'
large_id = "18446744073709551615"
```

### 浮点数

浮点数用十进制小数表示。开头可以带一个 `+` 或 `-`，小数点 `.` 两侧都必须至少有一位 ASCII 数字（`0` 至 `9`）。不支持科学计数法（`e` 或 `E`）。

```imc
ratio = 0.25
offset = -0.2
gain = +12.50
whole_float = 5.0
```

以下写法都会触发 `InvalidBareValue`。错误位置指向数值开头，包括开头的正负号。

| 非法写法  | 原因             | 改为浮点数 |
|-----------|------------------|------------|
| `5.`      | 缺少小数部分     | `5.0`      |
| `.5`      | 缺少整数部分     | `0.5`      |
| `-.5`     | 缺少整数部分     | `-0.5`     |
| `-01.25`  | 整数部分有前导零 | `-1.25`    |
| `1e3`     | 使用了指数       | `1000.0`   |
| `-2.5E-2` | 使用了指数       | `-0.025`   |

小数的整数部分同样禁止前导零。`00.5` 和 `005.00` 不合法。小数点后的零不受限制，`0.005`、`0.00` 和 `5.00` 都合法。

版本号等需要保留前导零的文本应写成字符串，例如 `version = '005.00'`。需要同时取得数值和原始写法时，可用 `parse_with_span_list()` 解析 `rate = +5.00`。读取浮点值得到 `5.0`，按第一个区间截取输入可得到 `+5.00`。

解析结果必须是有限的 `f64`。`NaN`、`inf` 和溢出为无穷大的小数都会触发 `InvalidBareValue`。浮点数按 `f64` 的精度舍入，极小的值可能舍入为零。

`5` 是整数，`5.0` 是浮点数。将旧配置中的 `1e3` 改写为 `1000.0` 可以保留浮点类型。例如，浮点数[数组](#数组)应写成 `[0.25, 1000.0]`，写成 `[0.25, 1000]` 会触发 `ArrayElementTypeMismatch`。

### 布尔

布尔值只接受全小写的 `true` 和 `false`。

```imc
enabled = true
visible = false
```

`True`、`FALSE` 等形式是非法裸值。`"true"` 则是字符串。

### 对象

对象使用 `{` 和 `}` 包裹，每个成员写成 `key = value`。对象可以为空、嵌套或跨行书写。成员之间必须用逗号分隔，末尾允许保留逗号。

```imc
empty = {}
server = { host = "127.0.0.1", port = 8080 }
app = {
    name = "demo",
    window = {
        width = 1280,
        height = 720,
    },
}
```

上例中 `app` 有两个直接成员 `name` 和 `window`。`width` 和 `height` 都属于 `window` 对象。嵌套对象的键名和顺序也遵循[作用域与顺序](#作用域与顺序)一节的规则。

### 数组

数组使用 `[` 和 `]` 包裹，元素之间用逗号分隔。数组可以为空、嵌套或跨行书写，末尾允许保留逗号。

```imc
empty = []
ports = [8080, 8081, 8082]
names = [
    "base",
    "extra",
]
```

**同一数组的直接元素必须属于同一种类型。** 第一个元素决定当前数组接受的类型。每个内层数组独立检查，对象数组中的各个对象也可以有不同的字段。

```imc
floats = [1.0, 2.5, 300.0]
flags = [true, false]
objects = [{ name = "a" }, { enabled = true }]
arrays = [[1, 2], ["a", "b"], []]
```

`[1, "2"]`、`[1, 2.0]` 和 `[true, {}]` 都会在第二个元素处触发 `ArrayElementTypeMismatch`。以 `[1, 2.0]` 为例，首项决定 `target` 为 `"integer"`，第二项的 `actual` 为 `"float"`。即使应用要读取 `Vec<f64>`，解析时也需要把数组写成 `[1.0, 2.0]` 或 `[1, 2]`。

## 嵌套深度限制

文档根为第 0 层，沿同一路径每进入一个对象或数组就增加一层。上限为 `MAX_DEPTH`（10 层）。空对象和空数组也占一层，标量不占层数。

| 赋值                                       | 最深层数 | 说明                                     |
|--------------------------------------------|----------|------------------------------------------|
| `port = 80`                                | 0        | 顶层标量不增加深度                       |
| `server = { port = 80 }`                   | 1        | `server` 对象占一层                        |
| `servers = [{ port = 80 }, { port = 81 }]` | 2        | 数组占一层，两个对象各自位于第 2 层     |
| `app = { server = { ports = [80, 443] } }` | 3        | `app` 和 `server` 各占一层，数组再占一层 |

第 10 层容器可以为空，也可以包含标量。下例的两个数组都恰好嵌套 10 层。若再嵌套一层，解析器会在第 11 层容器的起始符号 `{` 或 `[` 处报告 `NestingTooDeep`。

```imc
a = [[[[[[[[[[]]]]]]]]]]
b = [[[[[[[[[[1]]]]]]]]]]
```

## 注释和空白

行注释以 `#` 开始，持续到行尾或文件结尾。块注释以 `/*` 开始，到其后的第一个 `*/` 结束。块注释可以跨行，也可以为空（`/**/`），但不能嵌套。

字符串中的注释标记按普通文本保留。行注释中的 `/*` 不会开启块注释，块注释中的 `#` 也不会开启行注释。注释可以连续出现，也可以紧跟在值或逗号后面。

```imc
/* 服务配置
   下列端口按优先级排列。 */
fragment = "section#name" # 行尾注释
ports = [
    80, # 默认端口
    8080/* 备用端口 */,
]
```

对象和数组的分隔逗号前后都可以出现注释和换行。上例中若将逗号移到 `# 默认端口` 后面，逗号就成了注释的一部分，解析器会在 `8080` 处报告 `ExpectComma`。

语法中的空白只包括 ASCII 空格、水平制表符和换行。LF、CRLF 和单独的 CR 都表示一次换行。相邻的顶层键值对必须用块注释外的换行分隔。`a = 1 /* 说明 */ b = 2` 会在 `b` 处报告 `TrailingCharacter`，即使把注释内容分成多行也一样。

键、`=` 和值的开头之间不能出现注释或换行。例如 `port = /* HTTP */ 80` 会在 `/*` 处报告 `ExpectValue`。可以写成 `port = 80 /* HTTP */`。

键名后紧跟注释、逗号或右括号时，解析器会报告 `ExpectEqualSign`。例如 `port#HTTP` 和 `port #HTTP` 都缺少 `=` 和值。写成 `port = 80#HTTP` 即可。

只有在允许注释的位置，解析器才会查找块注释的结束标记。若到文件结尾仍未找到 `*/`，则在起始 `/*` 处报告 `MissingClosingBlockComment`。若 `/*` 出现在键名与 `=` 之间或 `=` 与值之间，解析器会先报告 `ExpectEqualSign` 或 `ExpectValue`，无论注释是否闭合。

## 语法摘要

以下 EBNF 描述文档结构。逗号表示连接，`|` 表示任选其一，`-` 表示排除。方括号表示可选，花括号表示重复零次或多次，引号内是字面字符。`\t`、`\n`、`\r` 和 `\\` 分别表示制表符、换行符、回车符和反斜杠。

```ebnf
document    = trivia, [ pair, { pair_end, trivia, pair }, trivia ], end_of_input ;
pair_end    = pair_space, { block, pair_space }, [ comment ], line_break ;
pair        = key, pair_space, "=", pair_space, value ;
key         = key_start, { key_start | digit } ;
key_start   = ascii_letter | "_" | "$" ;

value       = string | integer | float | boolean | object | array ;
string      = '"', { string_char | escape }, '"'
            | "'", { raw_char }, "'" ;
escape      = "\\", ( "b" | "t" | "n" | "f" | "r" | '"' | "\\"
                    | "u", hex4 | "U", hex4, hex4 ) ;
hex4        = hex_digit, hex_digit, hex_digit, hex_digit ;
whole_part  = "0" | ( digit - "0" ), { digit } ;
integer     = [ sign ], whole_part ;
float       = [ sign ], whole_part, ".", digit, { digit } ;
boolean     = "true" | "false" ;
sign        = "+" | "-" ;

object      = "{", trivia,
              [ pair, { trivia, ",", trivia, pair }, [ trivia, "," ] ],
              trivia, "}" ;
array       = "[", trivia,
              [ value, { trivia, ",", trivia, value }, [ trivia, "," ] ],
              trivia, "]" ;

pair_space  = { " " | "\t" } ;
comment     = "#", comment_text ;
block       = "/*", block_text, "*/" ;
line_break  = "\n" | "\r\n" | "\r" ;
trivia      = { " " | "\t" | line_break | comment | block } ;
```

- `ascii_letter` 匹配 `A-Z` 或 `a-z`，`digit` 匹配 `0-9`，`hex_digit` 匹配 `0-9`、`A-F` 或 `a-f`。
- `string_char` 和 `raw_char` 都遵循[字符串](#字符串)一节的控制字符限制。`string_char` 还排除双引号和反斜杠，`raw_char` 还排除单引号。
- `comment_text` 匹配直到换行或文件结尾的全部字符，不含换行符。`block_text` 匹配起始标记之后、第一个 `*/` 之前的全部字符。
- `line_break` 优先匹配 `\r\n`。`end_of_input` 表示文件结尾。

键名唯一性、Unicode 转义范围、数值范围、数组类型和嵌套深度还须符合前文的规则。

## 常见错误与类型误用

解析器只报告首先检测到的错误。`ParseError` 的行号和列号从 1 开始。列按 Unicode 标量值计数，`中`、`😀` 和制表符各占一列。例如 `a = '中😀' !` 中的 `!` 位于第 10 列，在 UTF-8 输入中的字节偏移为 14。

下表每行都是独立的单行输入，错误名对应 `ErrorKind` 变体。若错误指向文件结尾，列号为最后一个字符的列号加一。

| 输入                                        | 错误及定位                               | 列号 | 修改建议                            |
|---------------------------------------------|------------------------------------------|------|-------------------------------------|
| `= 80`                                      | `EmptyKey`，指向 `=`                     | 1    | 在等号前补上键名，如 `port`         |
| `key`（行尾或文件结尾）                     | `ExpectEqualSign`，缺少 `=`              | 4    | 在同一行补上 `=` 和值               |
| `key =`                                     | `ExpectValue`，缺少值                    | 6    | 在同一行补上值                      |
| `1name = "demo"`                            | `InvalidKeyCharacter`，指向 `1`          | 1    | 改用 `name1` 等合法键名             |
| `server.port = 80`                          | `InvalidKeyCharacter`，指向 `.`          | 7    | 写成 `server = { port = 80 }`       |
| `a = 1, b = 2`                              | `TrailingCharacter`，指向逗号            | 6    | 顶层键值对用换行分隔                |
| `name = demo`                               | `InvalidBareValue`，指向 `demo`          | 8    | 给文本加引号                        |
| `rate = -2.5E-2`                            | `InvalidBareValue`，指向负号             | 8    | 改用[十进制小数](#浮点数) `-0.025`  |
| `app = { port = 80, port = 81 }`            | `DuplicateKey`，指向第二个 `port`        | 20   | 保留一个 `port` 成员                |
| `server = { host = "localhost" port = 80 }` | `ExpectComma`，指向 `port`               | 31   | 在两个成员之间加逗号                |
| `ports = [80, 443}`                         | `DelimiterMismatch`，指向 `}`            | 17   | 将 `}` 改为 `]`                     |
| `items = [1,,2]`                            | `ExpectValue`，指向第二个逗号            | 12   | 删除多余的逗号                      |
| `items = [1, "2"]`                          | `ArrayElementTypeMismatch`，指向 `"2"`   | 13   | 统一直接元素的类型                  |
| `text = "\q"`                               | `InvalidEscape`，指向反斜杠              | 9    | 要保留反斜杠，写成 `'\q'`           |
| `path = "C:\Users\demo"`                    | `InvalidUnicodeEscape`，指向第一个反斜杠 | 11   | 改用单引号或将每个反斜杠写成 `\\`   |
| `message = 'it\'s ok'`                      | `TrailingCharacter`，指向 `s`            | 16   | 改用双引号                          |
| `app = { port = 80`                         | `MissingClosingBrace`，指向文件结尾      | 18   | 补上 `}`                            |
| `items = [1, 2`                             | `MissingClosingBracket`，指向文件结尾    | 14   | 补上 `]`                            |
| `name = 'demo`（文件到此结束）              | `MissingClosingQuote`，指向起始引号      | 8    | 补上同类引号                        |
| `port = 80 /* HTTP`                         | `MissingClosingBlockComment`，指向 `/*`  | 11   | 补上 `*/`                           |
| `port /*`                                   | `ExpectEqualSign`，指向 `/*`             | 6    | 在键名后先写 `=` 和值，再写完整注释 |
| `port = /*`                                 | `ExpectValue`，指向 `/*`                 | 8    | 在 `=` 后先写值，再写完整注释       |
| `a = 1 /**/ b = 2`                          | `TrailingCharacter`，指向 `b`            | 12   | 在块注释外换行后再写 `b`            |

`InvalidBareValue` 保留整个裸值，错误消息会说明具体原因。例如 `rate = -.5` 会提示小数点前缺少数字，并建议改成 `-0.5`。以下提示也使用同一个错误变体。

| 消息片段 | 原因 | 修改建议 |
|---|---|---|
| `leading zeros` | 整数部分有前导零 | 将 `007` 改为 `7`。若是编号，写成 `'007'` |
| `multiple decimal points` | 一个裸值中有多个小数点 | 检查小数点位置。版本号可写成 `'1.2.3'` |
| `scientific notation` | 使用了指数 | 将 `1e3` 写成 `1000.0` |
| `out of range for i64` | 整数超出有符号 64 位范围 | 检查[整数范围](#整数)。超长标识符可用字符串 |
| `out of range for f64` | 小数溢出为无穷大 | 检查整数部分的位数和小数点位置 |
| `expected a finite number` | 使用了 `NaN` 或无穷大 | 改用有限数值 |

解析器读完一个值后才检查重复键和数组元素类型。例如 `app = { port = 80, port = }` 先报 `ExpectValue`。补上第二个值后，才会在第二个 `port` 处报告 `DuplicateKey("port")`。

遇到右括号时，要看当前位置是否允许结束容器。`items = [1,}` 允许尾逗号，此时可以结束数组，但需要 `]`，因此报 `DelimiterMismatch`。`app = { port = ]` 仍缺少值，因此先报 `ExpectValue`。

双引号字符串中的反斜杠后若直接出现空白或控制字符，解析器会在反斜杠处报告 `InvalidEscape`，消息中会显示该字符的 Unicode 码点，例如 LF 为 `U+000A`。若反斜杠后文件就结束，则报 `IncompleteEscape`。若已读到 `\u` 或 `\U` 但缺少十六进制数字，则报 `InvalidUnicodeEscape`。

语法正确的值也可能不符合应用要求。例如 `count = '42'` 转为整数时会报 `TypeMismatch`，`port = 70000` 转为 `u16` 时会报 `NumberOutOfRange`。这类[转换错误用字段路径定位](README.md#按字段路径定位转换错误)。下面是一份修正后的配置。

```imc
name = "demo"
count = 42
rate = -0.025
enabled = true
server = {
    host = "127.0.0.1",
    port = 8080,
}
items = [1, 2]
path = 'C:\Users\demo'
message = "it's ok"
```
