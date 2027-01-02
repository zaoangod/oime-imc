//! 验证文档中的配置、错误类型及位置，并核对语法图解、离线手册与 Markdown 的内容。

use oime_imc::parse;

fn check_imc_example(file: &str, markdown: &str) {
    let mut line_iter = markdown.split_inclusive('\n').enumerate();
    let mut has_example = false;
    while let Some((index, line)) = line_iter.next() {
        if line.trim() != "```imc" {
            continue;
        }
        let opening_line = index + 1;
        let mut input = String::new();
        loop {
            let (_, line) = line_iter
                .next()
                .unwrap_or_else(|| panic!("{file}:{opening_line} 的 imc 代码块未闭合"));
            if line.trim() == "```" {
                break;
            }
            input.push_str(line);
        }
        // 将解析器在代码块内的行号换算为 Markdown 文件中的行号。
        if let Err(error) = parse(&input) {
            let line = opening_line + error.line;
            panic!("{file}:{line}:{} -> {}", error.column, error.kind);
        }
        has_example = true;
    }
    assert!(has_example, "{file} 中未找到 imc 代码块");
}

#[test]
fn parse_each_readme_example() {
    check_imc_example("README.md", include_str!("../README.md"));
}

#[test]
fn parse_each_syntax_example() {
    check_imc_example("SYNTAX.md", include_str!("../SYNTAX.md"));
}

/// 这两张表的单元格不含竖线，跳过表头和分隔行，逐行读取示例。
fn example_table<'a>(markdown: &'a str, header: &str) -> impl Iterator<Item = &'a str> {
    let mut line_iter = markdown.lines();
    line_iter
        .find(|line| line.starts_with(header))
        .unwrap_or_else(|| panic!("未找到表头 {header}"));
    assert!(line_iter.next().unwrap().starts_with("|---"));
    let mut row_iter = line_iter.take_while(|line| line.starts_with('|')).peekable();
    assert!(row_iter.peek().is_some(), "{header} 缺少示例");
    row_iter
}

#[test]
fn check_readme_syntax_table() {
    for row in example_table(include_str!("../README.md"), "| 规则 | 合法写法") {
        let mut cell = row.split('|').skip(2);
        let valid = cell.next().unwrap().split('`').nth(1).unwrap();
        parse(valid).unwrap_or_else(|error| panic!("{valid} 应当合法，实际为 {error}"));

        // 小数一行只列出非法字面量，需要补上键和等号。
        let invalid = cell.next().unwrap();
        assert!(invalid.contains('`'), "缺少非法写法 {row}");
        for example in invalid.split('`').skip(1).step_by(2) {
            let input = if example.contains('=') {
                example.to_owned()
            } else {
                format!("rate = {example}")
            };
            assert!(parse(&input).is_err(), "{input} 应当报错");
        }
    }
}

#[test]
fn check_manual_error_kind_and_position() {
    let html = include_str!("../SYNTAX.html");
    let mut html_row = html
        .lines()
        .filter(|line| line.starts_with(r#"<tr><td data-label="输入">"#));
    for row in example_table(include_str!("../SYNTAX.md"), "| 输入 ") {
        let mut cell = row.split('|').skip(1).map(str::trim);
        let source = cell.next().unwrap();
        let diagnostic = cell.next().unwrap();
        let column = cell.next().unwrap();
        let input = source.split('`').nth(1).unwrap();
        let kind = diagnostic.split('`').nth(1).unwrap();
        let error = parse(input).unwrap_err();
        // Debug 中变体名之后可能有元组或结构体字段，只比较表格给出的变体名。
        let detail = format!("{:?}", error.kind);
        assert_eq!(detail.split(['(', ' ']).next().unwrap(), kind, "{input}");
        assert_eq!((error.line, error.column), (1, column.parse().unwrap()), "{input}");

        let line = html_row.next().expect("离线手册缺少错误示例");
        let mut html_cell = line.split("</td>").map(sample_text);
        for text in [source, diagnostic, column] {
            assert_eq!(html_cell.next().unwrap(), text.replace('`', ""), "{input}");
        }
    }
    assert!(html_row.next().is_none(), "离线手册有多余的错误示例");
}

#[test]
fn match_document_version_to_package() {
    let version = env!("CARGO_PKG_VERSION");
    let readme = include_str!("../README.md");
    for example in [
        format!("cargo add oime-imc@{version}"),
        format!("oime-imc = \"{version}\""),
    ] {
        assert!(readme.lines().any(|line| line == example), "README 缺少安装示例 {example}");
    }
    assert!(include_str!("../SYNTAX.md").contains(&format!("仓库开发版 `{version}`")));
    for html in [include_str!("../SYNTAX.html"), include_str!("../SYNTAX-DIAGRAMS.html")] {
        assert!(html.contains(&format!(r#"<span class="version">v{version}</span>"#)));
    }
    assert!(include_str!("../SYNTAX.html").contains(&format!("oime-imc · v{version} &nbsp;")));
}

/// 去掉手册代码块或表格单元格中的标签，并还原 HTML 实体。
fn sample_text(code: &str) -> String {
    let mut part_iter = code.split('<');
    let mut text = part_iter.next().unwrap_or_default().to_owned();
    for part in part_iter {
        let (_, content) = part.split_once('>').expect("HTML 高亮标签未闭合");
        text.push_str(content);
    }
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

fn html_sample_list(html: &str, language: &str) -> Vec<String> {
    let tag = format!("<code class=\"language-{language}\">");
    html.split(&tag)
        .skip(1)
        .map(|sample| {
            let code = sample.split_once("</code>").expect("HTML 代码块未闭合").0;
            sample_text(code)
        })
        .collect()
}

#[test]
fn parse_each_diagram_example() {
    let sample_list = html_sample_list(include_str!("../SYNTAX-DIAGRAMS.html"), "imc");
    assert!(!sample_list.is_empty(), "语法图解缺少 Imc 示例");
    for input in sample_list {
        parse(&input).unwrap_or_else(|error| panic!("语法图解中的示例解析失败：{error}\n{input}"));
    }
}

#[test]
fn compare_manual_example_and_grammar_with_markdown() {
    let markdown = include_str!("../SYNTAX.md").replace("\r\n", "\n");
    let html = include_str!("../SYNTAX.html").replace("\r\n", "\n");
    for language in ["imc", "ebnf"] {
        let fence = format!("```{language}\n");
        let mut sample_iter = html_sample_list(&html, language).into_iter();
        for (index, block) in markdown.split(&fence).skip(1).enumerate() {
            let markdown_text = block.split_once("\n```").expect("Markdown 代码块未闭合").0;
            let sample = sample_iter.next().expect("HTML 缺少对应代码块");
            assert_eq!(sample, markdown_text, "第 {} 个 {language} 代码块不同", index + 1);
        }
        assert!(sample_iter.next().is_none(), "HTML 中有多余的 {language} 代码块");
    }
    let diagram = include_str!("../SYNTAX-DIAGRAMS.html").replace("\r\n", "\n");
    assert_eq!(html_sample_list(&diagram, "ebnf"), html_sample_list(&html, "ebnf"), "语法图解与手册的文法不同");
}
