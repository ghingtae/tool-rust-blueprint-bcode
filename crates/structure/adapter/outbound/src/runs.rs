//! 보고서에 없는 파일에 실행할 코드가 있는가. 구문을 다 읽지 않고, 설명과 문자열을 뺀 글에서 어림한다.
//! 타입 선언뿐임이 확실할 때만 거짓이다. 재지 않은 것을 통과시키는 것보다 묻는 것이 낫다.

use std::ops::RangeInclusive;

use core_types::Lang;

pub(crate) fn runs(lang: Lang, path: &str, text: &str) -> bool {
    if lang == Lang::Python {
        return python_runs(text);
    }
    let code = bare(lang, text);
    match lang {
        Lang::Python => true,
        Lang::TypeScript => statements(&code).iter().any(|statement| !is_type_only(statement)),
        // 함수 밖에서 실행되는 것은 `LazyLock::new(|| ...)` 같은 클로저뿐이다.
        Lang::Rust => has_function(&code.replace('\n', " "), &["fn"], false) || has_closure(&code),
        // 맨 바깥의 글이 그대로 실행되는 파일은 main.swift 하나다.
        Lang::Swift => path.rsplit('/').next() == Some("main.swift") || opens_code(&code, lang) || code.lines().any(is_called_property),
        // const 는 컴파일할 때 값으로 바뀐다.
        Lang::Kotlin => {
            opens_code(&code, lang)
                || code.contains(" by ")
                || has_function(&code.replace("const val", "const"), &["fun", "get", "val", "var"], true)
        }
        // `static final Map M = Map.of();` 처럼 값을 불러서 넣는 필드.
        Lang::Java => opens_code(&code, lang) || code.lines().any(is_called_field),
    }
}

/// `package com.shop.ordering;` 의 이름. 적지 않았으면 빈 글이다.
pub(crate) fn package(text: &str) -> String {
    let code = bare(Lang::Java, text);
    let declared = code.lines().find_map(|line| line.trim().strip_prefix("package "));
    let name = declared.and_then(|name| name.split(';').next()).unwrap_or("");
    name.trim().replace('`', "")
}

/// 소스 안에 함께 적은 테스트의 줄 번호. Rust 의 `#[cfg(test)]` 나 `#[test]` 가 붙은 것이다. rustfmt 가 맞춘 들여쓰기로 끝을 찾는다.
pub(crate) fn inline_tests(lang: Lang, text: &str) -> Vec<RangeInclusive<u64>> {
    if lang != Lang::Rust {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut lines = (1_u64..).zip(text.lines());
    while let Some((start, line)) = lines.next() {
        let trimmed = line.trim_start();
        let Some(same_line) = after_test_attribute(trimmed) else {
            continue;
        };
        let closing = format!("{}}}", line.get(..line.len() - trimmed.len()).unwrap_or(""));
        let said = |line: &str| line.split(" //").next().unwrap_or(line).trim_end().to_owned();
        let ends = |item: &str| [item.trim_end(), &said(item)].iter().any(|item| item.ends_with([';', '}']));
        let mut end = start;
        if !ends(same_line) {
            let mut opened = same_line.trim_end().ends_with('{');
            for (number, line) in lines.by_ref() {
                end = number;
                if said(line) == closing || (!opened && !line.trim_start().starts_with("#[") && ends(line)) {
                    break;
                }
                opened |= line.trim_end().ends_with('{');
            }
        }
        found.push(start..=end);
    }
    found
}

/// 줄이 테스트에만 붙는 표시로 시작하면 그 뒤의 글. `#[tokio::test]` 처럼 도구마다 이름이 있다.
fn after_test_attribute(line: &str) -> Option<&str> {
    let inside = line.strip_prefix("#[")?;
    let name = inside.split(['(', ']', ' ', '=']).next()?;
    let only_in_tests = ["cfg(test)", "cfg(all(test,"].iter().any(|start| inside.starts_with(start));
    let marks_a_test = ["test", "rstest", "test_case"].contains(&name.rsplit("::").next()?);
    (only_in_tests || marks_a_test).then(|| inside.split_once(']').map_or("", |(_, rest)| rest))
}

/// 설명 글과 `#` 줄뿐이면 실행할 것이 없다.
fn python_runs(text: &str) -> bool {
    let lines = text.lines().filter(|line| !line.trim_start().starts_with('#'));
    let kept = lines.collect::<Vec<_>>().join("\n");
    // r"""...""" 도 설명 글이다.
    let whole = kept.trim_start();
    let start = whole.trim_start_matches(['r', 'R', 'u', 'U']);
    let described = ["\"\"\"", "'''", "\"", "'"]
        .iter()
        .find_map(|quote| start.strip_prefix(quote)?.split_once(quote));
    !described.map_or(whole, |(_, rest)| rest).trim().is_empty()
}

/// 설명을 빼고 문자열의 속을 비운 글. 줄은 그대로 나뉜다. 닫히지 않은 것은 설명이나 문자열이 아닐 수 있어 남긴다.
fn bare(lang: Lang, text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if rest.starts_with("//") {
            rest = rest.find('\n').and_then(|at| rest.get(at..)).unwrap_or("");
            continue;
        }
        if let Some((comment, after)) = rest.strip_prefix("/*").and_then(|inside| inside.split_once("*/")) {
            out.push(if comment.contains('\n') { '\n' } else { ' ' });
            rest = after;
            continue;
        }
        if let Some(after) = after_string(lang, rest) {
            out.push_str("\"\"");
            rest = after;
            continue;
        }
        out.push(c);
        rest = rest.get(c.len_utf8()..).unwrap_or("");
    }
    out
}

/// `text` 가 문자열로 시작하면 그 뒤의 글.
fn after_string(lang: Lang, text: &str) -> Option<&str> {
    if let Some(inside) = text.strip_prefix("\"\"\"") {
        return inside.split_once("\"\"\"").map(|(_, after)| after);
    }
    let quote = text.chars().next().filter(|c| match c {
        '"' => true,
        // Rust 의 `'` 는 수명이기도 하다.
        '\'' => matches!(lang, Lang::TypeScript | Lang::Java | Lang::Kotlin),
        '`' => lang == Lang::TypeScript,
        _ => false,
    })?;
    let many_lines = quote == '`' || lang == Lang::Rust;
    let mut escaped = false;
    for (at, c) in text.char_indices().skip(1) {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '\n' if !many_lines => return None,
            _ if c == quote => return text.get(at + 1..),
            _ => {}
        }
    }
    None
}

/// 괄호 밖의 `;` 와 줄바꿈으로 나눈 문장. 다음 줄로 이어지는 타입(`| "a"`)은 한 문장이다.
fn statements(code: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let (mut depth, mut goes_on) = (0_i32, false);
    for line in code.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let after_header = line.starts_with('{') && found.last().is_some_and(|last| last.contains("interface ") && !last.contains('{'));
        let joined =
            depth > 0 || goes_on || after_header || line.starts_with(['|', '&', '?', ':', '=', '>']) || line.starts_with("extends ");
        let mut statement = if joined { found.pop().unwrap_or_default() } else { String::new() };
        statement.push(' ');
        for c in line.chars() {
            match c {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => {
                    depth -= 1;
                    // interface 는 `}` 에서 끝난다. 같은 줄에 다음 문장이 올 수 있다.
                    if c == '}' && depth <= 0 && is_type_only(&statement) && opened_by_interface(&statement) {
                        found.push(std::mem::take(&mut statement));
                        continue;
                    }
                }
                ';' if depth <= 0 => {
                    found.push(std::mem::take(&mut statement));
                    continue;
                }
                _ => {}
            }
            statement.push(c);
        }
        found.push(statement);
        goes_on = line.ends_with(['=', '|', '&', '?', ':', ',', '<']) || line.ends_with("=>") || line.ends_with("extends");
    }
    found
}

fn opened_by_interface(statement: &str) -> bool {
    statement.split('{').next().is_some_and(|header| header.contains("interface "))
}

/// 타입 선언, 가져오기, 다시 내보내기, `"use client"`. 실행할 줄이 없다.
fn is_type_only(statement: &str) -> bool {
    let statement = statement.trim();
    let starts = |text: &str, words: &[&str]| words.iter().any(|word| text.starts_with(word));
    match statement.strip_prefix("export ") {
        Some(shared) => starts(shared, &["interface ", "type ", "declare ", "default interface ", "{", "*"]),
        None => statement.is_empty() || statement == "\"\"" || starts(statement, &["interface ", "type ", "declare ", "import "]),
    }
}

/// 타입을 여는 중괄호가 아닌 것이 있는가. 함수, 클로저, 초기화 블록의 중괄호다.
fn opens_code(code: &str, lang: Lang) -> bool {
    const TYPES: [&str; 11] = [
        "class",
        "struct",
        "enum",
        "protocol",
        "extension",
        "actor",
        "interface",
        "record",
        "object",
        "module",
        "precedencegroup",
    ];
    const RUN: [&str; 9] = ["func", "init", "deinit", "subscript", "var", "let", "fun", "val", "constructor"];
    let (mut header, mut depth, mut rest) = (String::new(), 0_i32, code);
    while let Some(c) = rest.chars().next() {
        rest = rest.get(c.len_utf8()..).unwrap_or("");
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            // Java 의 `@Tags({"a"})` 는 값이다. 다른 언어에서 괄호 안의 중괄호는 클로저다.
            '{' if depth > 0 && lang == Lang::Java => {}
            '{' if depth > 0 => return true,
            _ if depth > 0 => {}
            '{' => {
                let inside = rest.split('}').next().unwrap_or("");
                // `var x: Int { get }` 은 protocol 의 요구다.
                let mut asked = inside.split_whitespace().peekable();
                if lang == Lang::Swift && asked.peek().is_some() && asked.all(|word| ["get", "set", "async", "throws"].contains(&word)) {
                    rest = rest.split_once('}').map_or("", |(_, after)| after);
                    continue;
                }
                let words = header.split(|c: char| !c.is_alphanumeric() && c != '_');
                let opener = words.rev().find(|word| TYPES.contains(word) || RUN.contains(word));
                if !opener.is_some_and(|word| TYPES.contains(&word)) {
                    return true;
                }
                header.clear();
            }
            '}' | ';' => header.clear(),
            _ => header.push(c),
        }
    }
    false
}

/// Swift 의 `let a = load()`. 인스턴스를 만들 때 불려 줄로 세어진다. static 과 바깥의 것, 매크로가 대신 쓰는 것은 세어지지 않는다.
fn is_called_property(line: &str) -> bool {
    let words: Vec<&str> = line.split_whitespace().collect();
    let in_a_type = line.starts_with([' ', '\t']) || line.contains('{');
    in_a_type
        && !line.contains("@Entry")
        && !words.contains(&"static")
        && (words.contains(&"let") || words.contains(&"var"))
        && line.split_once(" = ").is_some_and(|(_, value)| value.contains('('))
}

fn is_called_field(line: &str) -> bool {
    !line.trim_start().starts_with('@') && line.split_once('=').is_some_and(|(_, value)| value.contains('('))
}

/// 값의 자리에 온 `|`. 패턴과 비트 연산의 `|` 앞에는 다른 값이 있다.
fn has_closure(code: &str) -> bool {
    code.match_indices('|').any(|(at, _)| {
        let before = code.get(..at).unwrap_or("").trim_end();
        before.ends_with(['(', ',', '=', '[', '{', ':']) || before.ends_with("move")
    })
}

/// `keywords` 로 시작한 선언에 몸통이 있는가. `assigned` 면 `fun a() = b` 도 몸통이다.
/// 몸통 없는 선언(trait, interface)은 실행되지 않는다.
fn has_function(code: &str, keywords: &[&str], assigned: bool) -> bool {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    keywords.iter().any(|keyword| {
        code.match_indices(keyword).any(|(at, _)| {
            let before = code.get(..at).and_then(|text| text.chars().next_back());
            let after = code.get(at + keyword.len()..).unwrap_or("");
            !before.is_some_and(is_word) && !after.starts_with(is_word) && has_body(after, assigned)
        })
    })
}

fn has_body(declaration: &str, assigned: bool) -> bool {
    let mut depth = 0_i32;
    for (at, c) in declaration.char_indices() {
        let rest = declaration.get(at + c.len_utf8()..).unwrap_or("").trim_start();
        match c {
            '(' | '[' => depth += 1,
            // 감싼 괄호가 먼저 닫혔다. `class S(val a: Int)` 의 `a` 에는 몸통이 없다.
            ')' | ']' if depth == 0 => return false,
            ')' | ']' => depth -= 1,
            _ if depth > 0 => {}
            '{' => return true,
            '=' if assigned && !rest.starts_with(['=', '>']) => return true,
            ';' | '}' => return false,
            // Rust 는 부르기 전에 줄을 이어 붙인다. 다음 줄에서 이어지는 선언이 아니면 몸통이 없다.
            '\n' if !rest.starts_with(['{', '-', ':', '=']) && !rest.starts_with("where") => return false,
            _ => {}
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_with_only_types_has_nothing_to_run() {
        let only_types = [
            (
                Lang::Swift,
                "public protocol P {\n  var x: Int { get }\n  var y: Int { get async throws }\n  func f(_ a: Int) -> Int\n}\nstruct S { let a: Int }\nextension S: P where A: B {}\nenum E { case a(b: Int) }\n",
            ),
            (Lang::Swift, "extension EnvironmentValues {\n  @Entry var a = Theme()\n}\n"),
            (
                Lang::Rust,
                "/// fn x() { }\npub trait P {\n    fn f(\n        &self,\n    ) -> Result<(), E>;\n}\n#[error(\"fn {0} {\")]\npub struct S(fn(u8) -> u8);\n",
            ),
            (
                Lang::Kotlin,
                "interface P {\n    fun f(a: Int): Int\n    val b: Int\n}\ndata class S(val a: Int)\nenum class E(val a: Int) {\n}\nconst val A = 1\n",
            ),
            (
                Lang::Java,
                "@Tags({\"a\"})\npublic interface P {\n  int f(int a) throws E;\n}\nclass A {\n  static final int B = 1;\n  record C(int a) {}\n}\n",
            ),
            (Lang::TypeScript, "// const a\nexport type A = { a: string }\nexport * from './b'\n"),
            (
                Lang::TypeScript,
                "'use client'\n/* const a */\nimport { B } from './b';\nexport type C =\n  | '{'\n  | 'b' // don't\nexport interface D<\n  T\n> extends B\n{\n  f: (a: T) => void;\n}\n",
            ),
            (Lang::Python, "\"\"\"설명\"\"\"\n# 설명\n"),
            (Lang::Python, "r\"\"\"설명\"\"\"\n"),
            (Lang::Python, "\"설명\"\n"),
            (Lang::Python, ""),
            (Lang::Rust, "pub const A: u8 = B | C;\n"),
        ];
        for (lang, text) in only_types {
            assert!(!runs(lang, "a", text), "{lang:?} {text}");
        }
    }

    #[test]
    fn a_file_with_a_body_has_something_to_run() {
        let with_code = [
            (Lang::Swift, "struct V: View {\n  var body: some View {\n    Text(\"a\")\n  }\n}\n"),
            (Lang::Swift, "func f()\n{\n}\n"),
            (Lang::Swift, "class A {\n  class func f() {}\n}\n"),
            (Lang::Swift, "public let makeID: () -> Int = { return Int.random(in: 1...100) }\n"),
            (Lang::Swift, "struct S {\n  let a = load()\n}\n"),
            (Lang::Swift, "struct S { let a = Int.random(in: 1...9) }\n"),
            (Lang::Rust, "impl A {\n    fn f(&self)\n    where\n        A: B,\n    {\n    }\n}\n"),
            (Lang::Rust, "static A: LazyLock<u8> = LazyLock::new(|| 1);\n"),
            (Lang::Rust, "pub static A: fn(i32) -> i32 = |x| x * 2;\n"),
            (Lang::Kotlin, "fun f(a: Int) = a\n"),
            (Lang::Kotlin, "class A {\n  init {\n    f()\n  }\n}\n"),
            (Lang::Kotlin, "val x = load()\n"),
            (Lang::Java, "class A {\n  int f() throws E {\n    return 1;\n  }\n}\n"),
            (Lang::Java, "class A {\n  static { System.out.println(\"a\"); }\n}\n"),
            (Lang::Java, "class A {\n  static final Map M = Map.of();\n}\n"),
            (Lang::Java, "class A {\n  private final long time=System.nanoTime();\n}\n"),
            (
                Lang::TypeScript,
                "export interface A { x: string } export const f = (x: number) => x\n",
            ),
            (Lang::TypeScript, "export const f = () => 1\n"),
            (Lang::TypeScript, "app.listen(3000)\n"),
            (Lang::TypeScript, "export default { a: 1 }\n"),
            (Lang::TypeScript, ";(async () => { console.log(42) })()\n"),
            (Lang::TypeScript, "type A = '{'; run()\n"),
            (Lang::TypeScript, "// /api/* 를 받는다\napp.get('/')\n"),
            (Lang::TypeScript, "import x from 'src/**'\nrun() /* 끝 */\n"),
            (Lang::TypeScript, "/* 닫지 않았다\nrun()\n"),
            (Lang::Python, "\"\"\"설명\"\"\"\nx = 1\n"),
            (Lang::Python, "run()\n"),
            (Lang::Python, "\"a\".join(load())\n"),
        ];
        for (lang, text) in with_code {
            assert!(runs(lang, "a", text), "{lang:?} {text}");
        }
        assert!(runs(Lang::Swift, "src/app/main.swift", "let id = UUID()\n"));
    }

    #[test]
    fn tests_written_beside_the_code_are_found_by_line() {
        let text = "fn a() {}\n#[cfg(test)]\nuse x;\nfn b() {}\nimpl A {\n    #[cfg(test)]\n    fn c() {\n        if x {\n        }\n    }\n    fn d() {}\n}\n#[cfg(test)]\n#[allow(x)]\nmod tests {\n    fn e() {}\n}\nfn f() {}\n";
        assert_eq!(vec![2..=3, 6..=10, 13..=17], inline_tests(Lang::Rust, text));
        assert!(inline_tests(Lang::Swift, text).is_empty());
        let text = "#[cfg(test)]\nmod tests; // 설명\nfn a() {\n}\n#[test]\nfn b() {\n} // b\n#[tokio::test(flavor = \"x\")]\nasync fn c() {\n}\nfn d() {}\n#[cfg(not(test))]\nfn e() {}\n";
        assert_eq!(vec![1..=2, 5..=7, 8..=10], inline_tests(Lang::Rust, text));
    }

    #[test]
    fn the_package_is_read_from_the_source() {
        for (text, name) in [
            (
                "/* package a */\n@file:JvmName(\"A\")\npackage com.`in`.shop\nclass A\n",
                "com.in.shop",
            ),
            ("package com.shop; // 설명\nclass A {}\n", "com.shop"),
            ("class A {}\n", ""),
        ] {
            assert_eq!(name, package(text));
        }
    }
}
