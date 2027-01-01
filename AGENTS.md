# 仓库指南

## 项目结构与模块组织

本项目是用于 Imc 配置格式的零依赖 Rust 库。包名为 `oime-imc`，代码中通过 `oime_imc` 引入。

- `src/lib.rs`：公开 API 导出、文档存储和解析入口。
- `src/parser.rs`：递归下降解析、同层重复键检查和容器深度检查。
- `src/value.rs`、`src/error.rs`、`src/from.rs`：值模型、解析错误和类型转换。
- `tests/`：解析、转换和健壮性集成测试。
- `examples/`：可运行的使用、转换和性能示例。
- `README.md`、`SYNTAX.md` 和 `SYNTAX.html`：API 使用指南、格式规则和离线语法手册。
- `target/`：生成的构建产物。

## 构建、测试与开发命令

使用 Rust 2024 Edition，最低支持 Rust 1.100.1。`rust-toolchain.toml` 已固定到该版本，请安装带有 rustfmt 和 Clippy 的 `1.100.1` 工具链。

- `cargo build`：编译库。
- `cargo test --all-targets`：运行集成测试并编译示例测试目标。
- `cargo test --doc`：验证公开 API 的文档示例。
- `cargo run --example usage`：运行基础使用示例。
- `cargo run --release --example benchmark`：比较解析、嵌套查询、宽对象和类型转换的性能。
- `cargo fmt --check`：检查代码格式。
- `cargo clippy --all-targets -- -D warnings`：运行静态检查，将警告视为失败。
- `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps`：生成 API 文档，将文档警告视为失败。

## 编码风格与命名约定

可读性的优先级最高。优先使用清晰的控制流程、含义明确的命名和小型辅助函数，避免过度精巧的抽象。保持零依赖设计和 `#![forbid(unsafe_code)]` 限制。

使用四个空格缩进；函数和模块采用 `snake_case`，类型采用 `PascalCase`，常量采用 `SCREAMING_SNAKE_CASE`。使用现有的 `rustfmt.toml` 配置运行 `cargo fmt`，并运行 `cargo clippy --all-targets -- -D warnings`。

新增或重命名标识符时，遵循以下约定。

- 避免使用过去式或过去分词。描述动作时使用动词原形，如 `parse_value`。描述结果时使用名词，如 `parse_result`。
- 名词使用单数形式。表示集合时，可用 `list`、`set`、`map` 等表达集合类型，如 `key_set`、`value_list`。
- 避免含义不明的缩写，优先拼写完整单词，如用 `position` 代替 `pos`。可沿用 Rust 惯用或项目已有明确约定的缩写，如 `len`、`str`、`kv`。

API 仍处于开发阶段，允许破坏性变更，不要为过时接口保留兼容别名。文档和对象视图的成员读取使用 `kv()`，数量查询使用 `len()`，字符串读取使用 `as_str()`。文档转换借用 `&Imc`。修改 API 时同步更新文档和示例，并沿用现有的中文说明风格。

## 测试指南

使用 Rust 内置的 `#[test]` 测试框架，并以描述行为的名称命名测试。针对行为变更添加回归测试，重点覆盖成员顺序、同层重复键、Unicode 位置、深度限制、数值边界和转换错误路径。生成的测试用例应保持确定性。项目未设置量化覆盖率目标；不要将基准耗时作为依赖机器性能的测试断言。

## 提交与 Pull Request 指南

现有提交标题均为 `init`，尚未形成固定的结构化约定。请使用简洁、以动作开头的标题描述变更，每次提交聚焦明确主题。PR 描述应说明所解决的问题、变更后的行为、API 调整和已执行的验证。有相关 issue 时附上链接；涉及性能提升时提供修改前后的测量结果。
