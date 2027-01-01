//! 用确定性生成的输入覆盖文本截断、宽对象查重和容器深度边界。

use oime_imc::{ErrorKind, parse};
use std::fmt::Write as _;

/// 解析和格式化错误时都应能处理任意 UTF-8 文本。
#[test]
fn handle_random_utf8_input_without_panic() {
    const ALPHABET: &[char] = &[
        'a', 'b', 't', 'r', 'u', 'e', 'f', 'l', 's', '0', '1', '9', '_', '$', '.', '=', '"', '\'', '\\', '{', '}', '[',
        ']', ',', '#', '/', '*', ' ', '\t', '\n', '\r', '+', '-', 'e', 'E', '中', '😀', '\u{0000}', '\u{007f}',
    ];

    let mut state = 0x4f49_4d5f_5255_5354_u64;
    for _ in 0..2_000 {
        let length = next_random(&mut state) % 96;
        let mut input = String::new();
        for _ in 0..length {
            input.push(ALPHABET[next_random(&mut state) % ALPHABET.len()]);
        }
        let _ = parse(&input);
        // 随机文本常在键名处就解析失败，直接构造裸值错误以覆盖数值提示和字符转义。
        let message = ErrorKind::InvalidBareValue(input).to_string();
        assert!(!message.contains(['\r', '\n', '\t', '\0']));
    }
}

/// 对合法输入的每个字符边界截断，覆盖不完整的字符串、转义、块注释和容器。
#[test]
fn handle_each_input_prefix_without_panic() {
    let input_list = [
        "a = \"quote:\\\" unicode:\\u4E2D emoji:\\U0001F600\"\n",
        r"a = 'C:\中文😀\temp\'",
        "a = { b = [1, 2, 3], c = { d = true } }\n",
        "/*中文😀\r\n*/a=[1/*注释*/,2]/**/",
        "# comment\r\na = -0.025\r\n",
    ];

    for input in input_list {
        for (index, _) in input.char_indices() {
            let _ = parse(&input[..index]);
        }
        parse(input).unwrap();
    }
}

/// 顶层与子对象可以重用键名，各自保持声明顺序，查找结果与迭代结果一致。
#[test]
fn preserve_member_order_in_each_wide_scope() {
    const SIZE: usize = 2_000;
    let mut input = String::from("root = { branch = {\n");
    for index in (0..SIZE).rev() {
        writeln!(input, "  key{index} = {index},").unwrap();
    }
    input.push_str("} }\n");
    for index in 0..SIZE {
        writeln!(input, "key{index} = true").unwrap();
    }

    let document = parse(&input).unwrap();
    let branch = document
        .get("root")
        .unwrap()
        .get("branch")
        .unwrap()
        .as_object()
        .unwrap();
    assert_eq!(document.len(), SIZE + 1);
    assert_eq!(branch.len(), SIZE);
    for (index, (key, value)) in branch.iter().rev().enumerate() {
        assert_eq!(key, &format!("key{index}"));
        assert_eq!(value.as_integer(), Some(index as i64));
        assert_eq!(document.kv()[index + 1].0, *key);
        assert_eq!(document.get(key).unwrap().as_boolean(), Some(true));
    }
}

/// 从小对象到宽对象，重复键应始终定位到本层第二次声明的位置。
#[test]
fn detect_duplicate_key_across_lookup_threshold() {
    for width in [1, 15, 16, 17, 64, 512] {
        let mut root_input = String::new();
        let mut object_input = String::from("root = {\n");
        for index in 0..width {
            writeln!(root_input, "key{index} = {index}").unwrap();
            writeln!(object_input, "  key{index} = {{ value = {index} }},").unwrap();
        }
        for index in [0, width / 2, width - 1] {
            let key = format!("key{index}");
            let error = parse(&format!("{root_input}{key} = false")).unwrap_err();
            assert_eq!(error.kind, ErrorKind::DuplicateKey(key.clone()));
            assert_eq!((error.line, error.column), (width + 1, 1));

            let error = parse(&format!("{object_input}  {key} = {{ other = 1 }}\n}}")).unwrap_err();
            assert_eq!(error.kind, ErrorKind::DuplicateKey(key));
            assert_eq!((error.line, error.column), (width + 2, 3));
        }
    }
}

/// 数组中每个对象独立查重，后一个对象可复用前一个对象的全部成员名。
#[test]
fn isolate_key_set_for_each_object_in_array() {
    let mut input = String::from("items = [\n");
    for object_index in 0..32 {
        input.push('{');
        for key in 0..64 {
            write!(input, "key{key} = {object_index},").unwrap();
        }
        input.push_str("},\n");
    }
    input.push(']');

    let document = parse(&input).unwrap();
    let item_list = document.get("items").unwrap().as_array().unwrap();
    assert_eq!(item_list.len(), 32);
    for (object_index, object) in item_list.iter().enumerate() {
        assert_eq!(object.as_object().unwrap().len(), 64);
        assert_eq!(object.get("key63").unwrap().as_integer(), Some(object_index as i64));
    }
}

/// 交替嵌套对象和数组，两种容器都占一层，标量不占层数。
#[test]
fn apply_one_depth_limit_to_object_and_array() {
    let mut value = String::from("1");
    for depth in 1..=oime_imc::MAX_DEPTH + 1 {
        value = if depth % 2 == 0 {
            format!("{{ child = {value} }}")
        } else {
            format!("[{value}]")
        };
        let result = parse(&format!("root = {value}"));
        if depth <= oime_imc::MAX_DEPTH {
            assert!(result.is_ok(), "depth={depth}");
        } else {
            assert_eq!(result.unwrap_err().kind, ErrorKind::NestingTooDeep);
        }
    }
}

/// 推进一次 xorshift64 状态，使同一种架构上固定种子生成的用例可复现。
fn next_random(state: &mut u64) -> usize {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state as usize
}

#[test]
fn check_each_parse_entry_point_for_consistent_output() {
    use oime_imc::{Value, from_document, from_str, parse_with_span_list};

    let mut input = String::new();
    for width in 1..=512 {
        writeln!(input, "key{width} = {{ text = '中😀', list = [{width}, 2] }}").unwrap();
        if !matches!(width, 1 | 15 | 16 | 17 | 512) {
            continue;
        }
        let document = parse(&input).unwrap();
        assert_eq!(from_str::<Value>(&input), from_document::<Value>(&document));
        let result = parse_with_span_list(&input).unwrap();
        assert_eq!(result.document, document);
        assert_eq!(result.span_list.len(), 5 * width);
        for (key, value) in document.iter() {
            assert_eq!(document.get(key), Some(value));
            assert_eq!(result.document.get(key), Some(value));
        }
        for tail in ["key1 = 1", "key1 = [1,}", "key1 = # 没有值"] {
            let invalid = format!("{input}{tail}");
            let error = parse(&invalid).unwrap_err();
            assert_eq!(parse_with_span_list(&invalid).err(), Some(error.clone()));
            assert_eq!(from_str::<Value>(&invalid).unwrap_err(), error.into());
        }
    }
}
