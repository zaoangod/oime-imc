//! 手动实现 `FromImc`，将配置映射到嵌套结构体和枚举。
//!
//! 使用 `cargo run --example from_imc` 运行。`Config` 对应文档根，`Server` 对应
//! `server` 子对象，`Mode` 负责解释 `mode` 字符串。每层实现只处理当前值。

use oime_imc::{FromImc, FromImcError, ObjectRef, Value, from_str};

/// 由配置字符串选择的运行模式。
#[derive(Debug, PartialEq)]
enum Mode {
    /// 配置值 `"development"` 对应开发模式。
    Development,
    /// 配置值 `"production"` 对应生产模式。
    Production,
}

impl FromImc for Mode {
    /// 直接借用配置中的字符串，未知的模式名称使用应用自己的错误消息。
    fn from_imc(value: &Value) -> Result<Self, FromImcError> {
        // 调用方的 require("mode") 会补上 $.mode，这里只描述值本身的问题。
        match value.as_str() {
            Some("development") => Ok(Self::Development),
            Some("production") => Ok(Self::Production),
            Some(mode) => Err(FromImcError::message(format!("unknown mode {mode:?}"))),
            None => Err(FromImcError::type_mismatch("string", value.type_name())),
        }
    }
}

/// 对应 `server` 对象，包含必填的 `host` 和 `port` 字段。
#[derive(Debug, PartialEq)]
struct Server {
    /// 服务器的主机名或 IP 地址，按字符串读取。
    host: String,
    /// 服务器端口，输入整数须在 `u16` 范围内。
    port: u16,
}

impl FromImc for Server {
    /// 在嵌套对象内检查允许的键，再读取两个必填字段。
    fn from_imc(value: &Value) -> Result<Self, FromImcError> {
        let object = ObjectRef::from_value(value)?;
        object.reject_unknown_field(&["host", "port"])?;
        Ok(Self {
            host: object.require("host")?,
            port: object.require("port")?,
        })
    }
}

/// 与 Imc 文档根对象对应的应用配置。
#[derive(Debug, PartialEq)]
struct Config {
    /// 应用名称，必须提供字符串。
    name: String,
    /// 运行模式，由 `Mode` 解释配置中的字符串。
    mode: Mode,
    /// 必填的服务器对象，由 `Server` 读取其成员。
    server: Server,
    /// 读取配置键 `allowed_ports`，数组元素依次转换为 `u16`。
    port_allow_list: Vec<u16>,
    /// 可选的应用说明，省略时为 `None`。
    description: Option<String>,
    /// 读取配置键 `retries`，省略时取 3。类型错误或超出 `u8` 范围时仍会报错。
    retry_count: u8,
}

impl FromImc for Config {
    /// 拒绝根对象中的未知字段，并按各字段的缺省规则读取配置。
    fn from_imc(value: &Value) -> Result<Self, FromImcError> {
        let object = ObjectRef::from_value(value)?;
        // 允许列表使用配置中的键名。server 内的 host 和 port 由 Server 自己检查。
        object.reject_unknown_field(&["name", "mode", "server", "allowed_ports", "description", "retries"])?;
        Ok(Self {
            name: object.require("name")?,
            mode: object.require("mode")?,
            server: object.require("server")?,
            // 字段类型 Vec<u16> 决定每项的范围。第二个端口越界时路径为 $.allowed_ports[1]。
            port_allow_list: object.require("allowed_ports")?,
            description: object.optional("description")?,
            retry_count: object.value_or("retries", 3)?,
        })
    }
}

fn main() -> Result<(), FromImcError> {
    let config: Config = from_str(
        r#"
name = "demo"
mode = "development"
server = {
    host = "127.0.0.1",
    port = 8080,
}
allowed_ports = [8080, 8081]
"#,
    )?;

    assert_eq!(config.name, "demo");
    assert_eq!(config.mode, Mode::Development);
    assert_eq!(config.server.host, "127.0.0.1");
    assert_eq!(config.server.port, 8080);
    assert_eq!(config.port_allow_list, vec![8080, 8081]);
    assert_eq!(config.description, None);
    assert_eq!(config.retry_count, 3);

    println!("{config:#?}");
    Ok(())
}
