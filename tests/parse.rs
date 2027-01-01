//! 从公开解析入口验证值类型、对象作用域、成员顺序和语法错误位置。

use oime_imc::{ErrorKind, Value, parse};

/// 解析一行键值对，返回第一个值。
fn first_value(body: &str) -> Value {
    let document = parse(body).unwrap();
    document.kv()[0].1.clone()
}

#[test]
fn use_english_for_value_type_name() {
    assert_eq!(Value::Array(vec![]).type_name(), "array");
    assert_eq!(Value::Integer(1).type_name(), "integer");
    assert_eq!(Value::Float(1.0).type_name(), "float");
    assert_eq!(Value::Object(vec![]).type_name(), "object");
    assert_eq!(Value::String(String::new()).type_name(), "string");
    assert_eq!(Value::Boolean(true).type_name(), "boolean");
}

#[test]
fn display_error_message_in_english() {
    #[rustfmt::skip]
    let case_list = [
        (ErrorKind::EmptyKey, "key cannot be empty"),
        (ErrorKind::InvalidKeyCharacter('#'), "key contains invalid character: '#'"),
        (ErrorKind::ExpectEqualSign, "expected `=` after key"),
        (ErrorKind::ExpectValue, "expected a string, number, boolean, object, or array"),
        (ErrorKind::InvalidBareValue("text".to_owned()), "invalid bare value \"text\": expected a number, `true`, or `false`. Enclose strings in single or double quotes"),
        (ErrorKind::ExpectComma, "expected `,` or a closing delimiter"),
        (ErrorKind::TrailingCharacter('x'), "unexpected character 'x' after key-value pair; expected a newline or end of input"),
        (ErrorKind::NestingTooDeep, "nesting depth exceeds the maximum of 10"),
        (ErrorKind::InputTooLarge { actual: 100, limit: 99 }, "input size 100 bytes exceeds the maximum of 99 bytes"),
        (ErrorKind::MissingClosingQuote, "unterminated string"),
        (ErrorKind::MissingClosingBlockComment, "unterminated block comment; expected `*/`"),
        (ErrorKind::IncompleteEscape, "unterminated escape sequence"),
        (ErrorKind::InvalidEscape('x'), "unsupported escape sequence: \\x"),
        (ErrorKind::InvalidUnicodeEscape, "Unicode escape must be a valid `\\uXXXX` or `\\UXXXXXXXX` sequence"),
        (ErrorKind::RawControlCharacter('\n'), "control character U+000A must be escaped"),
        (ErrorKind::MissingClosingBrace, "unterminated object; expected `}`"),
        (ErrorKind::MissingClosingBracket, "unterminated array; expected `]`"),
        (ErrorKind::DuplicateKey("name".to_owned()), "duplicate key: \"name\""),
        (ErrorKind::ArrayElementTypeMismatch { target: "integer", actual: "string" }, "array elements must have the same type: expected integer, found string"),
    ];

    for (kind, message) in case_list {
        assert_eq!(kind.to_string(), message);
    }
}

#[test]
fn skip_comment_and_blank_line() {
    let document = parse("# 这是注释\n\n  # 缩进注释\ntitle = \"abc\" # 行尾注释\n").unwrap();
    assert_eq!(document.len(), 1);
    assert_eq!(document.get("title").unwrap().as_str().unwrap(), "abc");
}

#[test]
fn skip_block_comment_at_document_and_container_boundary() {
    assert!(parse("/**//* # [ } ' 中文\n */ # /*").unwrap().is_empty());
    let input = r"
        /*配置*/port = 80/* HTTP *//**/ # /*
        app = {
            /* */on = true/*开关*/,
            /*注释*/list = [1.5/*,2.5*/, /**/3.5, /*尾*/]
        }/*完*/";
    let plain = "port=80\napp={on=true,list=[1.5,3.5]}";
    assert_eq!(parse(input).unwrap(), parse(plain).unwrap());
    assert_eq!(oime_imc::from_str::<Value>(input).unwrap(), oime_imc::from_str::<Value>(plain).unwrap());
}

#[test]
fn end_block_comment_at_first_closing_marker() {
    assert_eq!(first_value("/* outer /* inner */a=1"), Value::Integer(1));
    assert_eq!(first_value("a='/* # */'"), Value::String("/* # */".into()));
    assert_eq!(first_value(r#"a="/*""#), Value::String("/*".into()));
}

#[test]
fn require_line_break_outside_block_comment_before_next_root_pair() {
    for ending in ["\n", "\r\n", "\r"] {
        let input = format!("a=1/*行{ending}中😀*/ b=2");
        let error = parse(&input).unwrap_err();
        assert_eq!(error.kind, ErrorKind::TrailingCharacter('b'));
        assert_eq!((error.line, error.column), (2, 6));
        for gap in [format!("/*注释*/{ending}"), format!("{ending}/*注释*/")] {
            assert_eq!(parse(&format!("a=1{gap}b=2")).unwrap().len(), 2);
        }
    }
    assert_eq!(parse("a=1/**/b=2").unwrap_err().kind, ErrorKind::TrailingCharacter('b'));
}

#[test]
fn reject_block_comment_in_place_of_value_or_comma() {
    for input in ["a=/**/1", "a = /*注释*/ 1", "x={a=/*\n*/1}"] {
        assert_eq!(parse(input).unwrap_err().kind, ErrorKind::ExpectValue, "{input}");
    }
    for input in ["a=[1/**/2]", "a={x=1/*,*/y=2}"] {
        assert_eq!(parse(input).unwrap_err().kind, ErrorKind::ExpectComma, "{input}");
    }
}

#[test]
fn preserve_slash_outside_block_comment() {
    for text in ["1/", "80/2", "true//", "中/文"] {
        let error = parse(&format!("x={text}")).unwrap_err();
        assert_eq!(error.kind, ErrorKind::InvalidBareValue(text.into()));
    }
    assert_eq!(parse("a/b=1").unwrap_err().kind, ErrorKind::InvalidKeyCharacter('/'));
}

#[test]
fn locate_missing_block_comment_end_at_opening_marker() {
    for (input, line, column) in [
        ("/*", 1, 1),
        ("/*/", 1, 1),
        ("a=1/*\n注释", 1, 4),
        ("# /*\r\na='中😀' /**/ /*", 2, 13),
        ("x=[/*]", 1, 4),
        ("x={a=1/*}", 1, 7),
    ] {
        let error = parse(input).unwrap_err();
        assert_eq!(error.kind, ErrorKind::MissingClosingBlockComment, "{input}");
        assert_eq!((error.line, error.column), (line, column), "{input}");
        assert_eq!(oime_imc::parse_with_span_list(input).err(), Some(error.clone()));
        assert_eq!(oime_imc::from_str::<Value>(input).unwrap_err(), error.into());
    }
}

#[test]
fn include_only_inner_block_comment_in_value_span() {
    let input = "/*外*/a=[/*中😀*/42/*单位*/]/*尾*/";
    let result = oime_imc::parse_with_span_list(input).unwrap();
    let slice_list: Vec<_> = result.span_list.into_iter().map(|range| &input[range]).collect();
    assert_eq!(slice_list, ["[/*中😀*/42/*单位*/]", "42"]);
}

#[test]
fn accept_either_quote_and_reject_bare_text() {
    assert_eq!(first_value("a = \"hello\"").as_str(), Some("hello"));
    assert_eq!(first_value("b = 'world'").as_str(), Some("world"));
    assert_eq!(first_value("empty = \"\"").as_str(), Some(""));
    assert_eq!(first_value("empty = ''").as_str(), Some(""));

    assert_eq!(parse("b = world\n").unwrap_err().kind, ErrorKind::InvalidBareValue("world".to_owned()));
}

#[test]
fn allow_opposite_quote_in_string() {
    assert_eq!(first_value("a = \"it's ok\"").as_str().unwrap(), "it's ok");
    assert_eq!(first_value(r#"a = '他说 "你好"'"#).as_str(), Some(r#"他说 "你好""#));
    assert_eq!(first_value("a = \"中文😀é\"").as_str(), Some("中文😀é"));
}

#[test]
fn preserve_backslash_and_delimiter_in_raw_string() {
    for text in [r"C:\temp\new\", r"\n\t\\\x\u4E2D\U0001F600", "中文😀 #,]}"] {
        let value = first_value(&format!("a = '{text}' # comment"));
        assert_eq!(value.as_str(), Some(text));
    }
}

#[test]
fn end_raw_string_at_next_single_quote() {
    assert_eq!(parse(r"a = 'it\'s'").unwrap_err().kind, ErrorKind::TrailingCharacter('s'));
    assert_eq!(parse("a = 'it''s'").unwrap_err().kind, ErrorKind::TrailingCharacter('\''));
}

#[test]
fn allow_string_escape_and_raw_string_in_one_array() {
    let application = first_value(r#"app = { names = ['\n', "\n", '42', 'true'] }"#);
    let name_list = application.get("names").unwrap().as_array().unwrap();
    assert_eq!(
        name_list
            .iter()
            .map(|value| value.as_str().unwrap())
            .collect::<Vec<_>>(),
        [r"\n", "\n", "42", "true"]
    );
}

#[test]
fn infer_bare_integer_and_float() {
    assert_eq!(first_value("a = 42").as_integer(), Some(42));
    assert_eq!(first_value("a = -3").as_integer(), Some(-3));
    assert_eq!(first_value("a = -3.5").as_float(), Some(-3.5));
    assert_eq!(first_value("a = 0.25").as_float(), Some(0.25));
    assert_eq!(first_value("a = -0.2").as_float(), Some(-0.2));
    assert_eq!(first_value("a = +12.50").as_float(), Some(12.5));
    assert_eq!(first_value("a = 42").as_number(), Some(42.0));
    assert!(matches!(first_value("a = 42"), Value::Integer(42)));
    assert!(matches!(first_value("a = 1.0"), Value::Float(n) if n == 1.0));
}

#[test]
fn explain_invalid_number_at_literal_start() {
    let case_list = [
        ("5.", "missing digits after the decimal point. Try `5.0`"),
        ("-12.", "missing digits after the decimal point. Try `-12.0`"),
        (".5", "missing digits before the decimal point. Try `0.5`"),
        ("-.25", "missing digits before the decimal point. Try `-0.25`"),
        ("+.5", "missing digits before the decimal point. Try `+0.5`"),
        ("1.2.3", "multiple decimal points"),
        ("1..", "multiple decimal points"),
        ("1e3", "scientific notation is not supported"),
        ("-2.5E-2", "scientific notation is not supported"),
        ("1e999", "scientific notation is not supported"),
        ("+007", "leading zeros are not allowed"),
        ("-01.25", "leading zeros are not allowed"),
        ("1_000", "use ASCII decimal digits"),
        ("0xFF", "use ASCII decimal digits"),
        ("NaN", "expected a finite number"),
        ("-inf", "expected a finite number"),
    ];
    for (number, reason) in case_list {
        let error = parse(&format!("rates = [0.5,\r\n  {number}]")).unwrap_err();
        assert_eq!(error.kind, ErrorKind::InvalidBareValue(number.to_owned()));
        let message = error.to_string();
        assert!(message.starts_with(&format!("2:3 -> invalid bare value {number:?}: {reason}")), "{message}");
    }
}

#[test]
fn suggest_quote_for_text_with_dot_or_letter_e() {
    for value in ["hello", "example.com", "1example", "1.2beta", "中文.版本", "😀"] {
        let message = parse(&format!("name = {value}")).unwrap_err().to_string();
        assert!(message.contains("single or double quotes"), "{message}");
    }
}

#[test]
fn reject_leading_zero_in_integer_part() {
    for number in ["00", "007", "+01", "-003", "00.0", "01.25", "+001.5", "-003.50"] {
        let error = parse(&format!("a = [\n  {number}]")).unwrap_err();
        assert_eq!(error.kind, ErrorKind::InvalidBareValue(number.to_owned()));
        assert_eq!((error.line, error.column), (2, 3));
    }
}

#[test]
fn accept_single_zero_and_fractional_zero() {
    for number in ["0", "+0", "-0"] {
        assert_eq!(first_value(&format!("a = {number}")).as_integer(), Some(0));
    }
    assert_eq!(first_value("a = 0.00").as_float(), Some(0.0));
    assert_eq!(first_value("a = 0.005").as_float(), Some(0.005));
    assert_eq!(first_value("a = 1.00").as_float(), Some(1.0));
}

#[test]
fn require_digit_before_and_after_decimal_point_and_reject_exponent() {
    for number in ["5.", ".5", "-.5", "+5.", "1e3", "1.0e3", "-2.5E-2", "1.2.3", "1.２"] {
        let error = parse(&format!("a = [1.0,\n  {number}]")).unwrap_err();
        assert_eq!(error.kind, ErrorKind::InvalidBareValue(number.to_owned()));
        assert_eq!((error.line, error.column), (2, 3));
    }
}

#[test]
fn require_finite_f64_for_decimal_literal() {
    let whole = format!("1{}", "0".repeat(309));
    let number = format!("{whole}.0");
    let error = parse(&format!("a = {number}")).unwrap_err();
    assert_eq!(error.kind, ErrorKind::InvalidBareValue(number));
    assert_eq!((error.line, error.column), (1, 5));
    assert!(error.to_string().contains("out of range for f64"));

    let message = parse(&format!("a = {whole}.")).unwrap_err().to_string();
    assert!(message.contains("missing digits after the decimal point"));
    assert!(!message.contains("Try"));
}

#[test]
fn require_i64_range_for_integer_literal() {
    for number in [i64::MIN, i64::MAX] {
        assert_eq!(first_value(&format!("n = {number}")).as_integer(), Some(number));
    }
    for number in ["-9223372036854775809", "9223372036854775808"] {
        let error = parse(&format!("n = {number} # 越界整数")).unwrap_err();
        assert_eq!(error.kind, ErrorKind::InvalidBareValue(number.to_owned()));
        assert_eq!((error.line, error.column), (1, 5));
        assert!(error.to_string().contains("out of range for i64"));
    }
}

#[test]
fn parse_scalar_with_either_quote_as_string() {
    assert_eq!(first_value("a = \"42\"").as_str(), Some("42"));
    assert_eq!(first_value("a = \"001\"").as_str(), Some("001"));
    assert_eq!(first_value("a = '005.00'").as_str(), Some("005.00"));
    assert_eq!(first_value("a = \"1.0\"").as_str(), Some("1.0"));
    assert_eq!(first_value("a = \"true\"").as_str(), Some("true"));
    assert_eq!(first_value("a = \"12a\"").as_str().unwrap(), "12a");
    assert_eq!(first_value("a = \"inf\"").as_str().unwrap(), "inf");
    assert_eq!(first_value("a = \"NaN\"").as_str().unwrap(), "NaN");
    assert_eq!(first_value("a = \".5\"").as_str().unwrap(), ".5");
    assert_eq!(first_value("a = '1e3'").as_str(), Some("1e3"));
    assert_eq!(first_value("a = \"1e999\"").as_str().unwrap(), "1e999");
}

#[test]
fn reject_invalid_bare_scalar() {
    for value in ["text", "12a", "inf", "NaN", "1e999", "中文", "😀"] {
        let error = parse(&format!("a = {value}\n")).unwrap_err();
        assert_eq!(error.kind, ErrorKind::InvalidBareValue(value.to_owned()));
    }
}

#[test]
fn parse_number_array() {
    let document = parse("nums = [1, 2, -3]\n").unwrap();
    let array = document.get("nums").unwrap().as_array().unwrap();
    assert_eq!(
        array
            .iter()
            .map(|value| value.as_integer().unwrap())
            .collect::<Vec<_>>(),
        vec![1, 2, -3]
    );

    let document = parse("nums = [1.0, 2.5, -300.0]\n").unwrap();
    let array = document.get("nums").unwrap().as_array().unwrap();
    assert_eq!(array.iter().map(|value| value.as_float().unwrap()).collect::<Vec<_>>(), vec![1.0, 2.5, -300.0]);

    // 整数与字符串混排报错
    let error = parse("a = [1, \"x\"]\n").unwrap_err();
    assert_eq!(
        error.kind,
        ErrorKind::ArrayElementTypeMismatch {
            target: "integer",
            actual: "string"
        }
    );

    let error = parse("a = [1, 2.0]\n").unwrap_err();
    assert_eq!(
        error.kind,
        ErrorKind::ArrayElementTypeMismatch {
            target: "integer",
            actual: "float"
        }
    );
}

#[test]
fn parse_bare_true_and_false_as_boolean() {
    assert!(first_value("a = true").as_boolean().unwrap());
    assert!(!first_value("a = false").as_boolean().unwrap());
    assert_eq!(first_value("a = true").as_str(), None);
    assert!(matches!(first_value("a = true"), Value::Boolean(true)));
}

#[test]
fn require_lowercase_boolean() {
    // 引号内容始终是字符串；大写裸值不是合法布尔值。
    assert_eq!(first_value("a = \"True\"").as_str().unwrap(), "True");
    assert_eq!(first_value("a = \"FALSE\"").as_str().unwrap(), "FALSE");
    assert_eq!(parse("a = True\n").unwrap_err().kind, ErrorKind::InvalidBareValue("True".to_owned()));
}

#[test]
fn parse_boolean_array() {
    let document = parse("flags = [true, false, true]\n").unwrap();
    let array = document.get("flags").unwrap().as_array().unwrap();
    assert_eq!(
        array
            .iter()
            .map(|value| value.as_boolean().unwrap())
            .collect::<Vec<_>>(),
        vec![true, false, true]
    );
    // 布尔与字符串混排报错
    let error = parse("a = [true, \"x\"]\n").unwrap_err();
    assert_eq!(
        error.kind,
        ErrorKind::ArrayElementTypeMismatch {
            target: "boolean",
            actual: "string"
        }
    );
}

#[test]
fn parse_boolean_in_object() {
    let document = parse("o = { enabled = true, name = \"x\" }\n").unwrap();
    let object = document.get("o").unwrap();
    assert!(object.get("enabled").unwrap().as_boolean().unwrap());
    assert_eq!(object.get("name").unwrap().as_str().unwrap(), "x");
}

#[test]
fn decode_escape_sequence() {
    let value = first_value(
        r#"value = "quote:\" slash:\\ tab:\t newline:\n backspace:\b form:\f return:\r unicode:\u4E2D\U0001F600""#,
    );
    assert_eq!(
        value.as_str(),
        Some("quote:\" slash:\\ tab:\t newline:\n backspace:\u{0008} form:\u{000C} return:\r unicode:中😀")
    );

    assert_eq!(first_value(r#"value = "tr\u0075e""#).as_str(), Some("true"));
}

#[test]
fn preserve_utf8_text_next_to_escape_and_comment() {
    let text = "中😀é#".repeat(256);
    let input = format!("# 注释\r\nname = \"{text}\\n\\u4E2D\\U0001F600{text}\"#行尾\rpath = '{text}\\'");
    let document = parse(&input).unwrap();
    let name = format!("{text}\n中😀{text}");
    assert_eq!(document.get("name").unwrap().as_str(), Some(name.as_str()));
    let path = format!("{text}\\");
    assert_eq!(document.get("path").unwrap().as_str(), Some(path.as_str()));
}

#[test]
fn locate_invalid_unicode_escape_at_backslash_in_utf8_input() {
    for escape in [r"\u12😀", r"\u中1", r"\U0001é00", r"\u+123", r"\U0001F"] {
        let error = parse(&format!("a = \"中😀{escape}")).unwrap_err();
        assert_eq!(error.kind, ErrorKind::InvalidUnicodeEscape, "{escape}");
        assert_eq!((error.line, error.column), (1, 8));
    }
}

#[test]
fn require_backslash_escape_in_double_quote_string() {
    let document = parse("path = \"C:\\\\Users\\\\node\\\\docs\"\n").unwrap();
    assert_eq!(document.get("path").unwrap().as_str().unwrap(), r"C:\Users\node\docs");

    let error = parse("path = \"C:\\Users\"\n").unwrap_err();
    assert_eq!(error.kind, ErrorKind::InvalidUnicodeEscape);
}

#[test]
fn reject_raw_control_character_except_tab() {
    for quote in ['"', '\''] {
        assert_eq!(first_value(&format!("a = {quote}left\tright{quote}")).as_str(), Some("left\tright"));

        for character in ['\u{0000}', '\u{0008}', '\n', '\r', '\u{001F}', '\u{007F}'] {
            let input = format!("# comment\r\na = {quote}中😀{character}right{quote}\n");
            let error = parse(&input).unwrap_err();
            assert_eq!(error.kind, ErrorKind::RawControlCharacter(character));
            assert_eq!((error.line, error.column), (2, 8));
        }
    }
}

#[test]
fn reject_invalid_escape_sequence() {
    assert_eq!(parse(r#"a = "\x""#).unwrap_err().kind, ErrorKind::InvalidEscape('x'));
    assert_eq!(parse("a = \"abc\\").unwrap_err().kind, ErrorKind::IncompleteEscape);

    for input in [r#"a = "\u12xz""#, r#"a = "\uD800""#, r#"a = "\U00110000""#] {
        assert_eq!(parse(input).unwrap_err().kind, ErrorKind::InvalidUnicodeEscape);
    }
}

#[test]
fn report_control_character_in_unicode_escape_at_backslash() {
    for prefix in [r"\u12", r"\U0001"] {
        for character in ['\n', '\r', '\0', '\u{7f}'] {
            let input = format!("a = \"中{prefix}{character}0000\"");
            let error = parse(&input).unwrap_err();
            assert_eq!(error.kind, ErrorKind::InvalidUnicodeEscape);
            assert_eq!((error.line, error.column), (1, 7));
        }
    }
}

#[test]
fn display_invisible_escape_character_on_one_line() {
    for character in ['\n', '\r', '\t', '\0', '\u{7f}', '\u{2028}'] {
        let error = parse(&format!("x = \"中\\{character}\"")).unwrap_err();
        assert_eq!(error.kind, ErrorKind::InvalidEscape(character));
        assert_eq!((error.line, error.column), (1, 7));
        assert_eq!(
            error.to_string(),
            format!("1:7 -> unsupported escape sequence: backslash followed by U+{:04X}", character as u32)
        );
    }
}

#[test]
fn allow_whitespace_around_equal_sign() {
    let document = parse("  a \t= \t1 \t\nb =\t\"x\"\n").unwrap();
    assert_eq!(document.get("a").unwrap().as_number().unwrap(), 1.0);
    assert_eq!(document.get("b").unwrap().as_str().unwrap(), "x");
}

#[test]
fn parse_object() {
    let document = parse("qwer = { version = \"v1.0\", features = \"qwer\" }\n").unwrap();
    let object = document.get("qwer").unwrap();
    assert_eq!(object.get("version").unwrap().as_str().unwrap(), "v1.0");
    assert_eq!(object.get("features").unwrap().as_str().unwrap(), "qwer");
}

#[test]
fn parse_object_with_array() {
    let input = r#"app = {
    name = "demo",
    server = { host = "127.0.0.1", port = 8080 },
    tags = ["a", "b"],
}
"#;
    let document = parse(input).unwrap();
    let application = document.get("app").unwrap();
    assert_eq!(application.get("name").unwrap().as_str().unwrap(), "demo");
    assert_eq!(
        application
            .get("server")
            .unwrap()
            .get("port")
            .unwrap()
            .as_number()
            .unwrap(),
        8080.0
    );
    assert_eq!(application.get("tags").unwrap().as_array().unwrap().len(), 2);
}

#[test]
fn parse_string_array() {
    let document = parse("title = [\"qwer\",\"1234\"]\n").unwrap();
    let array = document.get("title").unwrap().as_array().unwrap();
    assert_eq!(array.iter().map(|value| value.as_str().unwrap()).collect::<Vec<_>>(), vec!["qwer", "1234"]);
}

#[test]
fn parse_object_array() {
    let input =
        "title = [{ version = \"v1.0\", features = \"qwer\" },{ version = \"v2.0\", features = \"value213\" }]\n";
    let document = parse(input).unwrap();
    let array = document.get("title").unwrap().as_array().unwrap();
    assert_eq!(array.len(), 2);
    assert_eq!(array[0].get("features").unwrap().as_str().unwrap(), "qwer");
    assert_eq!(array[1].get("version").unwrap().as_str().unwrap(), "v2.0");
}

#[test]
fn parse_empty_object_and_array() {
    let document = parse("a = {}\nb = []\n").unwrap();
    assert_eq!(document.get("a").unwrap().as_object().unwrap().len(), 0);
    assert_eq!(document.get("b").unwrap().as_array().unwrap().len(), 0);
}

#[test]
fn allow_multiline_array_with_trailing_comma() {
    let document = parse("list = [\n  \"a\",\n  \"b\",\n]\n").unwrap();
    assert_eq!(document.get("list").unwrap().as_array().unwrap().len(), 2);
}

#[test]
fn require_container_separator_and_allow_one_trailing_comma() {
    let input = "x = { a = [1 # first\n, 2, # last\n], # member\n b = true, # end\n}";
    assert_eq!(parse(input).unwrap(), parse("x = {a = [1, 2], b = true}").unwrap());

    for (body, kind, column) in [
        ("[1 2]", ErrorKind::ExpectComma, 4),
        ("{a=1 b=2}", ErrorKind::ExpectComma, 6),
        ("[1,,]", ErrorKind::ExpectValue, 4),
        ("{a=1,,}", ErrorKind::InvalidKeyCharacter(','), 6),
        ("[1,", ErrorKind::MissingClosingBracket, 4),
        ("{a=1,", ErrorKind::MissingClosingBrace, 6),
    ] {
        let error = parse(&format!("x={body}")).unwrap_err();
        assert_eq!(error.kind, kind, "{body}");
        assert_eq!((error.line, error.column), (1, column + 2), "{body}");
    }
}

#[test]
fn reject_first_dot_in_key() {
    for (key, column) in [
        (".", 1),
        (".app", 1),
        ("app.", 4),
        ("app..name", 4),
        ("app.1name", 4),
        ("app.window.width", 4),
    ] {
        for suffix in [" = 1", ""] {
            let error = parse(&format!("# 中文\r\n  {key}{suffix}")).unwrap_err();
            assert_eq!(error.kind, ErrorKind::InvalidKeyCharacter('.'), "{key}");
            assert_eq!((error.line, error.column), (2, column + 2), "{key}");
        }
    }
}

#[test]
fn reject_dot_in_key_after_valid_object() {
    for (input, line, column) in [
        ("app = {}\napp.name = 'demo'", 2, 4),
        ("app = { server.host = 'localhost' }", 1, 15),
        ("apps = [{\n  name = '中😀', server.host = 'localhost'\n}]", 2, 22),
    ] {
        let error = parse(input).unwrap_err();
        assert_eq!(error.kind, ErrorKind::InvalidKeyCharacter('.'), "{input}");
        assert_eq!((error.line, error.column), (line, column), "{input}");
    }
}

#[test]
fn look_up_member_one_level_at_a_time() {
    let document = parse(r#"app = { server = { host = "127.0.0.1", ratio = 0.25 } } # app.server"#).unwrap();
    let application = document.get("app").unwrap();
    let server = application.get("server").unwrap();
    assert_eq!(server.get("host").unwrap().as_str(), Some("127.0.0.1"));
    assert_eq!(server.get("ratio").unwrap().as_float(), Some(0.25));
    assert!(document.get("app.server").is_none());
    assert!(application.get("server.host").is_none());
}

#[test]
fn preserve_order_and_key_uniqueness_per_object() {
    fn key_list(object: &Value) -> Vec<&str> {
        object
            .as_object()
            .unwrap()
            .iter()
            .map(|(key, _)| key.as_str())
            .collect()
    }

    let document = parse(
        r#"app = {
    window = { width = 1280, height = 720 },
    name = "demo",
    preview = { height = 180, width = 320 },
}
name = 'root'
"#,
    )
    .unwrap();

    let top_level_key_list: Vec<_> = document.iter().map(|(key, _)| key).collect();
    assert_eq!(top_level_key_list, ["app", "name"]);
    let application = document.get("app").unwrap();
    assert_eq!(key_list(application), ["window", "name", "preview"]);
    assert_eq!(key_list(application.get("window").unwrap()), ["width", "height"]);
    assert_eq!(key_list(application.get("preview").unwrap()), ["height", "width"]);
    assert_eq!(application.get("name").unwrap().as_str(), Some("demo"));
    assert_eq!(document.get("name").unwrap().as_str(), Some("root"));
}

#[test]
fn reject_duplicate_object_key_even_with_distinct_content() {
    for (input, key, line, column) in [
        ("app = { name = 'demo' }\napp = { enabled = true }", "app", 2, 1),
        ("app = {}\napp = {}", "app", 2, 1),
        ("app = {\n  window = { width = 10 },\n  window = { height = 20 },\n}", "window", 3, 3),
    ] {
        let error = parse(input).unwrap_err();
        assert_eq!(error.kind, ErrorKind::DuplicateKey(key.into()), "{input}");
        assert_eq!((error.line, error.column), (line, column), "{input}");
    }
}

#[test]
fn locate_duplicate_object_key_after_unicode_text() {
    for line_ending in ["\n", "\r\n", "\r"] {
        let duplicate = ["app = {", "  port = 80,", "  label = \"中😀\", port = 81,", "}"].join(line_ending);
        let error = parse(&duplicate).unwrap_err();
        assert_eq!(error.kind, ErrorKind::DuplicateKey("port".into()));
        assert_eq!((error.line, error.column), (3, 17));
    }
}

#[test]
fn accept_container_at_depth_ten() {
    assert_eq!(oime_imc::MAX_DEPTH, 10);
    for body in ["", "1"] {
        assert!(parse(&build_array_tree(10, body)).is_ok());
    }
    for body in ["", "b = 1"] {
        assert!(parse(&build_object_tree(10, body)).is_ok());
    }
}

#[test]
fn report_depth_error_at_eleventh_container() {
    // 对象和数组共用层数上限，空容器也计入深度。
    for (input, column) in [
        (build_array_tree(11, ""), 15),
        (build_array_tree(10, "{}"), 15),
        (build_object_tree(11, "b = 1"), 65),
        (build_object_tree(10, "b = []"), 65),
    ] {
        let error = parse(&input).unwrap_err();
        assert_eq!(error.kind, ErrorKind::NestingTooDeep);
        assert_eq!((error.line, error.column), (1, column), "{input}");
    }
}

/// 构造 `depth` 层嵌套数组，`leaf` 放在最内层。
fn build_array_tree(depth: usize, leaf: &str) -> String {
    format!("a = {}{leaf}{}\n", "[".repeat(depth), "]".repeat(depth))
}

/// 构造 `depth` 层嵌套对象，最内层对象包含 `body`。
fn build_object_tree(depth: usize, body: &str) -> String {
    format!("{}{body}{}\n", "a = { ".repeat(depth), " }".repeat(depth))
}

#[test]
fn accept_ascii_letter_dollar_underscore_and_digit_in_key() {
    let document = parse("_private = 1\n$schema = \"x\"\napp2 = 2\nName = 3\n").unwrap();
    assert_eq!(document.get("_private").unwrap().as_integer(), Some(1));
    assert_eq!(document.get("$schema").unwrap().as_str(), Some("x"));
    assert_eq!(document.get("app2").unwrap().as_integer(), Some(2));
    assert_eq!(document.get("Name").unwrap().as_integer(), Some(3));
}

#[test]
fn reject_invalid_character_and_leading_digit_in_key() {
    let case_list = [
        ("'name'", '\''),
        ("app-name", '-'),
        ("1name", '1'),
        ("a!", '!'),
        ("中文键", '中'),
        ("_私有", '私'),
        ("a²", '²'),
        ("a１", '１'),
        ("aⅫ", 'Ⅻ'),
        ("a\u{0345}", '\u{0345}'),
    ];
    for (key, invalid) in case_list {
        let error = parse(&format!("{key} = 1\n")).unwrap_err();
        assert_eq!(error.kind, ErrorKind::InvalidKeyCharacter(invalid), "key: {key:?}");
    }
}

#[test]
fn reject_array_element_type_mismatch() {
    let error = parse("a = [\"x\", { k = \"1\" }]\n").unwrap_err();
    assert_eq!(
        error.kind,
        ErrorKind::ArrayElementTypeMismatch {
            target: "string",
            actual: "object"
        }
    );
}

#[test]
fn locate_array_type_error_at_first_mismatch() {
    let error = parse("a = [1,\n  \"x\"]\n").unwrap_err();

    assert_eq!(
        error.kind,
        ErrorKind::ArrayElementTypeMismatch {
            target: "integer",
            actual: "string"
        }
    );
    assert_eq!((error.line, error.column), (2, 3));
}

#[test]
fn reject_duplicate_top_level_key() {
    let error = parse("a = \"1\"\na = \"2\"\n").unwrap_err();
    assert_eq!(error.kind, ErrorKind::DuplicateKey("a".to_string()));
    assert_eq!((error.line, error.column), (2, 1));
}

#[test]
fn reject_duplicate_key_in_object() {
    let error = parse("o = { a = \"1\", a = \"2\" }\n").unwrap_err();
    assert_eq!(error.kind, ErrorKind::DuplicateKey("a".to_string()));

    let error = parse("o = {\n  a = 1,\n  a = 2,\n}\n").unwrap_err();
    assert_eq!(error.kind, ErrorKind::DuplicateKey("a".to_string()));
    assert_eq!((error.line, error.column), (3, 3));
}

#[test]
fn locate_missing_closing_quote_at_string_start() {
    for input in ["a = \"abc", "a = 'abc", r"a = '中😀\"] {
        let error = parse(input).unwrap_err();
        assert_eq!(error.kind, ErrorKind::MissingClosingQuote);
        assert_eq!((error.line, error.column), (1, 5));
    }
}

#[test]
fn reject_container_without_closing_delimiter() {
    assert_eq!(parse("a = { b = \"1\"\n").unwrap_err().kind, ErrorKind::MissingClosingBrace);
    assert_eq!(parse("a = [\"1\", \"2\"\n").unwrap_err().kind, ErrorKind::MissingClosingBracket);
}

#[test]
fn reject_missing_equal_sign() {
    let error = parse("a \"x\"\n").unwrap_err();
    assert_eq!(error.kind, ErrorKind::ExpectEqualSign);
}

#[test]
fn report_missing_equal_sign_at_line_or_input_end() {
    for suffix in ["", "\n", "\r", "\r\n", "\n= 1"] {
        for (prefix, column) in [("name", 5), ("name ", 6), ("a = { key", 10)] {
            let error = parse(&format!("{prefix}{suffix}")).unwrap_err();
            assert_eq!(error.kind, ErrorKind::ExpectEqualSign, "{prefix}{suffix:?}");
            assert_eq!((error.line, error.column), (1, column));
        }
    }
}

#[test]
fn reject_empty_key() {
    let error = parse("= \"x\"\n").unwrap_err();
    assert_eq!(error.kind, ErrorKind::EmptyKey);
}

#[test]
fn reject_missing_value() {
    let error = parse("a =\n").unwrap_err();
    assert_eq!(error.kind, ErrorKind::ExpectValue);

    let error = parse("key = # 没有值\n").unwrap_err();
    assert_eq!(error.kind, ErrorKind::ExpectValue);
}

#[test]
fn reject_trailing_text_after_value() {
    let error = parse("a = \"x\" b\n").unwrap_err();
    assert_eq!(error.kind, ErrorKind::TrailingCharacter('b'));

    let error = parse("first = \"Tom\" last = \"Preston-Werner\"\n").unwrap_err();
    assert_eq!(error.kind, ErrorKind::TrailingCharacter('l'));
}

#[test]
fn reject_string_without_quote() {
    let error = parse("name = Tom Preston-Werner\n").unwrap_err();
    assert_eq!(error.kind, ErrorKind::InvalidBareValue("Tom".to_owned()));

    assert_eq!(first_value("name = \"Tom Preston-Werner\"").as_str().unwrap(), "Tom Preston-Werner");
}

#[test]
fn check_input_byte_limit_before_parse() {
    let input = "name = \"中\"";
    assert!(oime_imc::parse_with_size_limit(input, input.len()).is_ok());
    assert!(oime_imc::parse_with_size_limit("", 0).unwrap().is_empty());

    let error = oime_imc::parse_with_size_limit(input, input.len() - 1).unwrap_err();
    assert_eq!(
        error.kind,
        ErrorKind::InputTooLarge {
            actual: input.len(),
            limit: input.len() - 1,
        }
    );
    assert_eq!((error.line, error.column), (1, 1));

    // 超限错误优先于语法错误，且不需要扫描输入。
    let error = oime_imc::parse_with_size_limit("not valid", 3).unwrap_err();
    assert_eq!(
        error.kind,
        ErrorKind::InputTooLarge {
            actual: 9,
            limit: 3
        }
    );
}

#[test]
fn parse_empty_document() {
    assert!(parse("").unwrap().is_empty());
    assert!(parse("  \n# 只有注释\n").unwrap().is_empty());
}

#[test]
fn check_document_length_at_root_only() {
    for (input, length) in [("", 0), ("a = { b = 1, c = 2 }", 1), ("a = 1\nb = 2", 2)] {
        let document = parse(input).unwrap();
        assert_eq!(document.len(), length);
        assert_eq!(document.is_empty(), length == 0);
    }
}

#[test]
fn report_error_line_and_column() {
    let error = parse("a = \"1\"\nb = \"x\nc = \"3\"\n").unwrap_err();
    assert_eq!(error.kind, ErrorKind::RawControlCharacter('\n'));
    assert_eq!(error.line, 2);
}

#[test]
fn report_unicode_column_from_byte_offset() {
    let error = parse("# 中文😀\r\na = \"中😀\" x\r\n").unwrap_err();

    assert_eq!(error.kind, ErrorKind::TrailingCharacter('x'));
    // “中”和“😀”在 UTF-8 中分别占三个和四个字节，计算列号时各占一列。
    assert_eq!((error.line, error.column), (2, 10));
}

#[test]
fn compare_value_and_order_at_each_level() {
    let document = parse("app = {\n  x = 1,\n  y = 2,\n}\nz = 3").unwrap();
    assert_eq!(document, parse("app = { x = 1, y = 2 }\nz = 3").unwrap());
    assert_ne!(document, parse("z = 3\napp = { x = 1, y = 2 }").unwrap());
    assert_ne!(document, parse("app = { y = 2, x = 1 }\nz = 3").unwrap());
    assert_ne!(document, parse("app = { x = 1, y = 4 }\nz = 3").unwrap());
}

#[test]
fn preserve_insertion_order() {
    let document = parse("z = \"1\"\na = \"2\"\nm = \"3\"\n").unwrap();
    let key_list: Vec<&str> = document.iter().map(|(key, _)| key).collect();
    assert_eq!(key_list, vec!["z", "a", "m"]);
}

#[test]
fn accept_crlf_line_ending() {
    let document = parse("a = 1\r\nb = 2\r\n").unwrap();
    assert_eq!(document.get("a").unwrap().as_number().unwrap(), 1.0);
    assert_eq!(document.get("b").unwrap().as_number().unwrap(), 2.0);
}

#[test]
fn end_comment_at_each_line_ending() {
    for ending in ["\n", "\r\n", "\r"] {
        let input = format!("# first{ending}a = 1 # inline{ending}b = 2{ending}");
        let document = parse(&input).unwrap();
        assert_eq!(document.get("a").unwrap().as_integer(), Some(1), "ending: {ending:?}");
        assert_eq!(document.get("b").unwrap().as_integer(), Some(2), "ending: {ending:?}");
    }
}

#[test]
fn locate_error_for_each_line_ending() {
    for ending in ["\n", "\r\n", "\r"] {
        let error = parse(&format!("a = 1{ending}b =")).unwrap_err();
        assert_eq!(error.kind, ErrorKind::ExpectValue);
        assert_eq!((error.line, error.column), (2, 4), "ending: {ending:?}");
    }
}

#[test]
fn preserve_source_order_and_utf8_boundary_in_span_list() {
    let input = "# 中文\r\nitems = [{name = '你好'}, {}] # 注释\r\nother = \"a\\nb\"  \nempty = []";
    let result = oime_imc::parse_with_span_list(input).unwrap();
    assert_eq!(result.document, parse(input).unwrap());
    let slice_list: Vec<_> = result.span_list.into_iter().map(|range| &input[range]).collect();
    assert_eq!(
        slice_list,
        [
            "[{name = '你好'}, {}]",
            "{name = '你好'}",
            "'你好'",
            "{}",
            "\"a\\nb\"",
            "[]"
        ]
    );
    assert!(oime_imc::parse_with_span_list("# 空文档").unwrap().span_list.is_empty());
}

#[test]
fn compare_parse_error_with_and_without_span_list() {
    for input in ["a = ['中文', 2]", "x = {a = 1, a = 2}", "x = [[[[[[[[[[[]]]]]]]]]]]"] {
        assert_eq!(oime_imc::parse_with_span_list(input).err(), Some(parse(input).unwrap_err()));
    }
}

#[test]
fn report_delimiter_mismatch_for_innermost_container() {
    for (input, target, actual, line, column) in [
        ("x=[}", ']', '}', 1, 4),
        ("x={]", '}', ']', 1, 4),
        ("x=[1}", ']', '}', 1, 5),
        ("x={a=1]", '}', ']', 1, 7),
        ("x=[{a='中😀',]", '}', ']', 1, 12),
        ("x={a=[1, # ]\r\n  }", ']', '}', 2, 3),
    ] {
        let error = parse(input).unwrap_err();
        assert_eq!(
            error.kind,
            ErrorKind::DelimiterMismatch {
                target,
                actual
            },
            "{input}"
        );
        assert_eq!((error.line, error.column), (line, column), "{input}");
        assert_eq!(
            error.kind.to_string(),
            format!("mismatched closing delimiter: expected `{target}`, found `{actual}`")
        );
        assert_eq!(oime_imc::parse_with_span_list(input).err(), Some(error.clone()));
        assert_eq!(oime_imc::from_str::<Value>(input).unwrap_err(), error.into());
    }
}

#[test]
fn require_equal_sign_before_comment_or_separator() {
    for suffix in ["#注释", "/*注释*/=1", ",", "}", "]"] {
        for gap in ["", " ", "\t"] {
            let input = format!("x={{key{gap}{suffix}");
            let error = parse(&input).unwrap_err();
            assert_eq!(error.kind, ErrorKind::ExpectEqualSign, "{input}");
            assert_eq!((error.line, error.column), (1, 7 + gap.len()));
        }
    }
    assert_eq!(parse("key# comment").unwrap_err().kind, ErrorKind::ExpectEqualSign);
    assert_eq!(parse("key.name=0").unwrap_err().kind, ErrorKind::InvalidKeyCharacter('.'));
    assert_eq!(parse("x={,}").unwrap_err().kind, ErrorKind::InvalidKeyCharacter(','));
}

#[test]
fn count_unicode_scalar_after_line_ending_change() {
    let prefix = "# 中😀\r\n\n\r# 注释\r\r\n";
    let error = parse(&format!("{prefix}x = ['中😀',\t}}")).unwrap_err();
    assert_eq!((error.line, error.column), (6, 12));
    let error = parse(&format!("{prefix}x = '中😀'\r\nx = [\n  1,\n]")).unwrap_err();
    assert_eq!(error.kind, ErrorKind::DuplicateKey("x".into()));
    assert_eq!((error.line, error.column), (7, 1));
}
