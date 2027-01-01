//! 通过手写的配置类型验证字段映射、数值范围和转换失败时的完整路径。

use oime_imc::{
    ErrorKind, FromImc, FromImcError, FromImcErrorKind, ObjectRef, PathSegment, Value, from_document, from_str,
    from_str_with_size_limit, parse,
};

/// 同时包含必填字段、可选字段和默认值的测试配置。
#[derive(Debug, PartialEq)]
struct Config {
    /// 必填的应用名称，按字符串读取。
    name: String,
    /// 必填的服务器对象，其成员错误应保留 `server` 路径前缀。
    server: Server,
    /// 逐项转换的端口数组，失败时路径应包含出错元素的下标。
    port_list: Vec<u16>,
    /// 可选的描述文本，字段缺失时应得到 `None`。
    description: Option<String>,
    /// 重试次数，字段缺失时应得到默认值 3。
    retry_count: u8,
}

/// 用于检验嵌套字段读取和错误定位的服务器配置。
#[derive(Debug, PartialEq)]
struct Server {
    /// 必填的服务器主机名或地址。
    host: String,
    /// 必填的端口整数，转换失败应定位到 `$.server.port`。
    port: u16,
}

impl FromImc for Config {
    fn from_imc(value: &oime_imc::Value) -> Result<Self, FromImcError> {
        let object = ObjectRef::from_value(value)?;
        object.reject_unknown_field(&["name", "server", "ports", "description", "retries"])?;
        Ok(Self {
            name: object.require("name")?,
            server: object.require("server")?,
            port_list: object.require("ports")?,
            description: object.optional("description")?,
            retry_count: object.value_or("retries", 3)?,
        })
    }
}

impl FromImc for Server {
    fn from_imc(value: &oime_imc::Value) -> Result<Self, FromImcError> {
        let object = ObjectRef::from_value(value)?;
        object.reject_unknown_field(&["host", "port"])?;
        Ok(Self {
            host: object.require("host")?,
            port: object.require("port")?,
        })
    }
}

#[test]
fn map_document_to_struct() {
    let config: Config = from_str(
        r#"
name = "demo"
server = { host = "127.0.0.1", port = 8080 }
ports = [8080, 8081]
"#,
    )
    .unwrap();

    assert_eq!(
        config,
        Config {
            name: "demo".to_owned(),
            server: Server {
                host: "127.0.0.1".to_owned(),
                port: 8080
            },
            port_list: vec![8080, 8081],
            description: None,
            retry_count: 3,
        }
    );
}

#[test]
fn reuse_document_for_conversion() {
    let document = parse("name = \"demo\"\nserver = { host = \"localhost\", port = 80 }\nports = []\ndescription = \"local\"\nretries = 5\n").unwrap();
    let config: Config = from_document(&document).unwrap();

    assert_eq!(config.description.as_deref(), Some("local"));
    assert_eq!(config.retry_count, 5);
    assert_eq!(document.get("name").unwrap().as_str(), Some("demo"));

    // 失败的转换不会消耗文档，之后仍可转换为其他类型或再次读取同一类型。
    assert_eq!(from_document::<bool>(&document).unwrap_err(), FromImcError::type_mismatch("boolean", "object"));
    assert_eq!(from_document::<Config>(&document).unwrap(), config);
    let value: Value = from_document(&document).unwrap();
    assert_eq!(value.as_object().unwrap(), document.kv());
}

#[test]
fn compare_text_and_document_conversion_for_success_and_error() {
    let base = "name = '示例'\nserver = { host = 'localhost', port = 80 }\n";
    for (suffix, valid) in [
        ("ports = [80, 443]", true),
        ("ports = [80, 70000]", false),
        ("server = { port = 81 }", false),
        ("ports = [", false),
    ] {
        let input = format!("{base}{suffix}");
        let document_result = parse(&input)
            .map_err(FromImcError::from)
            .and_then(|document| from_document::<Config>(&document));
        assert_eq!(document_result.is_ok(), valid, "{input}");
        assert_eq!(from_str::<Config>(&input), document_result, "{suffix}");
        assert_eq!(from_str_with_size_limit::<Config>(&input, input.len()), document_result, "{suffix}");
    }
}

#[test]
fn borrow_document_storage_during_conversion() {
    /// 记录转换入口收到的存储地址，用于和原文档比较。
    struct InputStorage(
        /// 根对象成员切片的起始指针，测试只比较地址。
        *const (String, Value),
    );

    impl FromImc for InputStorage {
        fn from_imc(value: &Value) -> Result<Self, FromImcError> {
            let object = ObjectRef::from_value(value)?;
            Ok(Self(object.kv().as_ptr()))
        }
    }

    let document = parse("name = \"demo\"\nserver = { port = 80 }\n").unwrap();
    let storage: InputStorage = from_document(&document).unwrap();
    assert_eq!(storage.0, document.kv().as_ptr());
}

#[test]
fn preserve_member_order_in_object_view() {
    let document = parse("server = { port = 80, host = \"localhost\" }").unwrap();
    let value = document.get("server").unwrap();
    let object = ObjectRef::from_value(value).unwrap();

    let key_list: Vec<&str> = object.kv().iter().map(|(key, _)| key.as_str()).collect();
    assert_eq!(key_list, ["port", "host"]);
    assert!(std::ptr::eq(object.kv(), value.as_object().unwrap()));
    assert_eq!(object.kv().len(), object.len());
}

#[test]
fn borrow_first_match_in_object_and_view() {
    // 手工构建的对象可以含同名键，两种查询都应返回第一项。
    let value = Value::Object(vec![
        ("port".into(), Value::Integer(80)),
        ("port".into(), Value::Integer(443)),
    ]);
    let view = ObjectRef::from_value(&value).unwrap();
    let port = value.get("port").unwrap();
    assert_eq!(port.as_integer(), Some(80));
    assert!(std::ptr::eq(port, view.get("port").unwrap()));
    assert_eq!(view.get("PORT"), None);
}

#[test]
fn include_full_field_path_in_type_error() {
    let error = from_str::<Config>("name = \"demo\"\nserver = { host = \"localhost\", port = \"80\" }\nports = []\n")
        .unwrap_err();

    assert_eq!(error.path, vec![PathSegment::Field("server".into()), PathSegment::Field("port".into())]);
    assert_eq!(
        error.kind,
        FromImcErrorKind::TypeMismatch {
            target: "integer",
            actual: "string"
        }
    );
    assert_eq!(error.to_string(), "at $.server.port: expected integer, found string");
}

#[test]
fn report_path_for_missing_field_and_invalid_array_item() {
    let error = from_str::<Config>("name = \"demo\"\nserver = { host = \"localhost\" }\nports = []\n").unwrap_err();
    assert_eq!(error.path, vec![PathSegment::Field("server".into()), PathSegment::Field("port".into())]);
    assert_eq!(error.kind, FromImcErrorKind::MissingField("port".into()));

    let error =
        from_str::<Config>("name = \"demo\"\nserver = { host = \"localhost\", port = 80 }\nports = [80, 70000]\n")
            .unwrap_err();
    assert_eq!(error.path, vec![PathSegment::Field("ports".into()), PathSegment::Index(1)]);
    assert_eq!(
        error.kind,
        FromImcErrorKind::NumberOutOfRange {
            value: "70000".into(),
            target: "u16"
        }
    );
}

#[test]
fn report_full_path_for_unknown_field() {
    let error =
        from_str::<Config>("name = \"demo\"\nserver = { host = \"localhost\", port = 80, prot = 81 }\nports = []\n")
            .unwrap_err();

    assert_eq!(error.kind, FromImcErrorKind::UnknownField("prot".into()));
    assert_eq!(error.path, vec![PathSegment::Field("server".into()), PathSegment::Field("prot".into())]);
    assert_eq!(error.to_string(), "at $.server.prot: unknown field \"prot\"");

    let error =
        from_str::<Config>("name = \"demo\"\nserver = { host = \"localhost\", port = 80 }\nports = []\nextra = true\n")
            .unwrap_err();
    assert_eq!(error.kind, FromImcErrorKind::UnknownField("extra".into()));
    assert_eq!(error.to_string(), "at $.extra: unknown field \"extra\"");
}

#[test]
fn report_first_unknown_field_in_wide_object() {
    let name_list: Vec<_> = (0..128).map(|index| format!("field{index}")).collect();
    let value = Value::Object(
        name_list
            .iter()
            .rev()
            .map(|name| (name.clone(), Value::Boolean(true)))
            .collect(),
    );
    let object = ObjectRef::from_value(&value).unwrap();
    let mut field_allow_list: Vec<_> = name_list.iter().map(String::as_str).collect();
    object.reject_unknown_field(&field_allow_list).unwrap();

    // 允许列表中的重复项不影响判断，field100 在对象中先于 field10 出现。
    field_allow_list[10] = "field0";
    field_allow_list[100] = "field0";
    let error = object.reject_unknown_field(&field_allow_list).unwrap_err();
    assert_eq!(error, FromImcError::unknown_field("field100").at_field("field100"));
}

#[test]
fn preserve_parse_error_during_conversion() {
    for (input, kind, line, column) in [
        ("name \"demo\"\n", ErrorKind::ExpectEqualSign, 1, 6),
        ("name = 'demo'\nserver.port = 80", ErrorKind::InvalidKeyCharacter('.'), 2, 7),
    ] {
        let error = from_str::<Config>(input).unwrap_err();
        assert!(error.path.is_empty());
        match error.kind {
            FromImcErrorKind::Parse(error) => {
                assert_eq!(error.kind, kind);
                assert_eq!((error.line, error.column), (line, column));
            }
            other => panic!("expected parse error, got {other:?}"),
        }
    }
}

#[test]
fn preserve_number_diagnostic_during_text_conversion() {
    let input = "name = 'demo'\nrate = -.5";
    let error = from_str::<Value>(input).unwrap_err();
    assert_eq!(error.to_string(), parse(input).unwrap_err().to_string());
    assert_eq!(
        error.to_string(),
        "2:8 -> invalid bare value \"-.5\": missing digits before the decimal point. Try `-0.5`"
    );
}

#[test]
fn report_domain_error_in_custom_conversion() {
    /// 仅接受指定字符串，用来触发应用自定义的转换错误。
    #[derive(Debug, PartialEq)]
    enum Mode {
        /// 配置字符串 `"fast"` 对应的模式。
        Fast,
        /// 配置字符串 `"safe"` 对应的模式。
        Safe,
    }

    impl FromImc for Mode {
        fn from_imc(value: &oime_imc::Value) -> Result<Self, FromImcError> {
            match value.as_str() {
                Some("fast") => Ok(Self::Fast),
                Some("safe") => Ok(Self::Safe),
                Some(mode) => Err(FromImcError::message(format!("unknown mode {mode:?}"))),
                None => Err(FromImcError::type_mismatch("string", value.type_name())),
            }
        }
    }

    /// 将自定义模式放在对象中，以便检查错误的字段路径。
    #[derive(Debug)]
    struct Application {
        /// 必填模式，未知名称的转换错误应定位到 `$.mode`。
        mode: Mode,
    }

    impl FromImc for Application {
        fn from_imc(value: &oime_imc::Value) -> Result<Self, FromImcError> {
            let object = ObjectRef::from_value(value)?;
            Ok(Self {
                mode: object.require("mode")?,
            })
        }
    }

    let application: Application = from_str("mode = \"safe\"\n").unwrap();
    assert_eq!(application.mode, Mode::Safe);

    let error = from_str::<Application>("mode = \"turbo\"\n").unwrap_err();
    assert_eq!(error.path, vec![PathSegment::Field("mode".into())]);
    assert_eq!(error.kind, FromImcErrorKind::Message("unknown mode \"turbo\"".into()));

    let error = from_str::<Application>("mode = 1").unwrap_err();
    assert_eq!(error, FromImcError::type_mismatch("string", "integer").at_field("mode"));
}

#[test]
fn check_integer_range_for_each_target_type() {
    for number in [i8::MIN, 0, i8::MAX] {
        assert_eq!(i8::from_imc(&Value::Integer(i64::from(number))).unwrap(), number);
    }
    for number in [0, u8::MAX] {
        assert_eq!(u8::from_imc(&Value::Integer(i64::from(number))).unwrap(), number);
    }
    for number in [-129, 128] {
        assert_eq!(
            i8::from_imc(&Value::Integer(number)).unwrap_err().kind,
            FromImcErrorKind::NumberOutOfRange {
                value: number.to_string(),
                target: "i8",
            }
        );
    }
    for number in [-1, 256] {
        assert_eq!(
            u8::from_imc(&Value::Integer(number)).unwrap_err().kind,
            FromImcErrorKind::NumberOutOfRange {
                value: number.to_string(),
                target: "u8",
            }
        );
    }
    for number in [i64::MIN, i64::MAX] {
        let value = Value::Integer(number);
        assert_eq!(i64::from_imc(&value).unwrap(), number);
        assert_eq!(i128::from_imc(&value).unwrap(), i128::from(number));
    }
    assert_eq!(u64::from_imc(&Value::Integer(i64::MAX)).unwrap(), i64::MAX as u64);
    assert!(u64::from_imc(&Value::Integer(-1)).is_err());
    assert_eq!(
        i64::from_imc(&Value::Float(1.0)).unwrap_err().kind,
        FromImcErrorKind::TypeMismatch {
            target: "integer",
            actual: "float",
        }
    );
}

#[test]
fn reject_non_finite_number_and_f32_overflow() {
    for number in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let value = Value::Float(number);
        assert_eq!(
            f64::from_imc(&value).unwrap_err().kind,
            FromImcErrorKind::NumberOutOfRange {
                value: number.to_string(),
                target: "f64",
            }
        );
        assert_eq!(
            f32::from_imc(&value).unwrap_err().kind,
            FromImcErrorKind::NumberOutOfRange {
                value: number.to_string(),
                target: "f32",
            }
        );
    }
    for number in [f32::MIN, 0.0, f32::MAX] {
        assert_eq!(f32::from_imc(&Value::Float(f64::from(number))).unwrap(), number);
    }
    for number in [-f64::MAX, f64::MAX] {
        assert!(f64::from_imc(&Value::Float(number)).is_ok());
        assert_eq!(
            f32::from_imc(&Value::Float(number)).unwrap_err().kind,
            FromImcErrorKind::NumberOutOfRange {
                value: number.to_string(),
                target: "f32",
            }
        );
    }
    assert_eq!(f32::from_imc(&Value::Integer(42)).unwrap(), 42.0);
    assert_eq!(
        f32::from_imc(&Value::Boolean(true)).unwrap_err().kind,
        FromImcErrorKind::TypeMismatch {
            target: "number",
            actual: "boolean",
        }
    );
}

#[test]
fn round_integer_to_f32_once_near_midpoint() {
    // 2^53 与下一个更大的 f32 相差 2^30，中点就在 2^53 + 2^29。
    // 若先转为 f64，中点两侧相差 1 的整数都会舍入到中点，掩盖直接转为 f32 时的差异。
    let midpoint = (1_i64 << 53) + (1_i64 << 29);
    for (number, bit_pattern) in [
        (midpoint - 1, 0x5a00_0000),
        (midpoint, 0x5a00_0000),
        (midpoint + 1, 0x5a00_0001),
    ] {
        for (integer, target_pattern) in [(number, bit_pattern), (-number, bit_pattern | 0x8000_0000)] {
            let document = parse(&format!("n = {integer}")).unwrap();
            let result = f32::from_imc(document.get("n").unwrap()).unwrap();
            assert_eq!(result.to_bits(), target_pattern, "{integer}");
        }
    }
}

#[test]
fn propagate_conversion_error_for_optional_and_default_field() {
    let document = parse("valid = 42\ninvalid = \"42\"\n").unwrap();
    let value = Value::Object(document.kv().to_vec());
    let object = ObjectRef::from_value(&value).unwrap();

    assert_eq!(object.optional::<u8>("missing").unwrap(), None);
    assert_eq!(object.optional::<u8>("valid").unwrap(), Some(42));
    assert_eq!(object.value_or("missing", 7_u8).unwrap(), 7);
    assert_eq!(object.value_or("valid", 7_u8).unwrap(), 42);
    let type_error = FromImcError::type_mismatch("integer", "string").at_field("invalid");
    assert_eq!(object.optional::<u8>("invalid").unwrap_err(), type_error);
    assert_eq!(object.value_or("invalid", 7_u8).unwrap_err(), type_error);
    assert_eq!(Option::<u8>::from_imc(&Value::Integer(42)).unwrap(), Some(42));
    assert!(Option::<u8>::from_imc(&Value::String("42".into())).is_err());
}

#[test]
fn preserve_array_order_and_first_error_index() {
    let empty = Value::Array(Vec::new());
    assert!(Vec::<u8>::from_imc(&empty).unwrap().is_empty());
    let value_list = Value::Array((0..=255).map(Value::Integer).collect());
    assert_eq!(Vec::<u8>::from_imc(&value_list).unwrap(), (0..=255).collect::<Vec<_>>());

    let invalid = Value::Array(vec![Value::Integer(-1); 256]);
    let error = Vec::<u8>::from_imc(&invalid).unwrap_err();
    assert_eq!(error, FromImcError::number_out_of_range("-1", "u8").at_index(0));
}

#[test]
fn keep_each_index_in_multidimensional_array_error() {
    let document = parse("matrix = [[1, 2], [3, 256]]").unwrap();
    let value = Value::Object(document.kv().to_vec());
    let object = ObjectRef::from_value(&value).unwrap();
    let error = object.require::<Vec<Vec<u8>>>("matrix").unwrap_err();
    assert_eq!(
        error.path,
        vec![
            PathSegment::Field("matrix".into()),
            PathSegment::Index(1),
            PathSegment::Index(1)
        ]
    );
    assert_eq!(error.to_string(), "at $.matrix[1][1]: number 256 is out of range for u8");
}

#[test]
fn check_byte_limit_before_parse_and_conversion() {
    let input = "name = \"中\"";
    assert_eq!(from_str_with_size_limit::<Value>(input, input.len()).unwrap(), from_str::<Value>(input).unwrap());
    let error = from_str_with_size_limit::<Value>(input, input.len() - 1).unwrap_err();
    assert!(error.path.is_empty());
    assert_eq!(error, FromImcError::from(oime_imc::parse_with_size_limit(input, input.len() - 1).unwrap_err()));

    // 超限必须先于语法解析和目标类型转换被报告。
    let error = from_str_with_size_limit::<bool>("invalid", 0).unwrap_err();
    assert!(matches!(
        error.kind,
        FromImcErrorKind::Parse(oime_imc::ParseError {
            kind: ErrorKind::InputTooLarge { .. },
            ..
        })
    ));
    assert!(matches!(
        from_str_with_size_limit::<Value>("invalid", 7).unwrap_err().kind,
        FromImcErrorKind::Parse(_)
    ));
    assert_eq!(
        from_str_with_size_limit::<bool>("", 0).unwrap_err(),
        FromImcError::type_mismatch("boolean", "object")
    );
}
