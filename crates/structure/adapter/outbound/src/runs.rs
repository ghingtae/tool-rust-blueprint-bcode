//! 보고서에 없는 파일에 실행할 코드가 있는가. 구문을 다 읽지 않고, 설명과 문자열을 뺀 글에서 어림한다.
//! 타입 선언뿐임이 확실할 때만 거짓이다. 재지 않은 것을 통과시키는 것보다 묻는 것이 낫다.

use std::ops::RangeInclusive;

use core_types::Lang;
use structure_application::port::TestModule;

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
        Lang::Swift => path.rsplit('/').next() == Some("main.swift") || opens_code(&code, lang) || code.lines().any(is_set_property),
        // const 는 컴파일할 때 값으로 바뀐다.
        Lang::Kotlin => {
            makes_class(&code)
                || opens_code(&code, lang)
                || code.contains(" by ")
                || has_function(&code.replace("const val", "const"), &["fun", "get", "val", "var"], true)
        }
        // 남은 것은 interface 다. `Map M = Map.of();` 처럼 값을 불러서 넣는 필드는 실행된다.
        Lang::Java => makes_class(&code) || opens_code(&code, lang) || without_arguments(&code).split(';').any(is_called_field),
    }
}

/// `package com.shop.ordering;` 의 이름. 적지 않았으면 빈 글이다.
pub(crate) fn package(text: &str) -> String {
    let code = bare(Lang::Java, text);
    let declared = code
        .lines()
        .find_map(|line| line.trim().strip_prefix("package").filter(|name| name.starts_with([' ', '\t'])));
    let name = declared.and_then(|name| name.split(';').next()).unwrap_or("");
    name.trim().replace('`', "")
}

/// 소스 안에 함께 적은 테스트의 줄 번호. Rust 의 `#[cfg(test)]` 나 `#[test]` 가 붙은 것이다. rustfmt 가 맞춘 들여쓰기로 끝을 찾는다.
pub(crate) fn inline_tests(lang: Lang, text: &str) -> Vec<RangeInclusive<u64>> {
    if lang != Lang::Rust {
        return Vec::new();
    }
    if only_for_tests(text) {
        return std::iter::once(1..=u64::MAX).collect();
    }
    let mut found = Vec::new();
    let mut lines = (1_u64..).zip(text.lines());
    while let Some((start, line)) = lines.next() {
        let trimmed = line.trim_start();
        let mut end = start;
        // rustfmt 는 긴 조건을 여러 줄로 나눈다.
        let mut attribute = trimmed.to_owned();
        while attribute.starts_with("#[") && attribute.matches('[').count() > attribute.matches(']').count() {
            let Some((number, more)) = lines.next() else { break };
            end = number;
            attribute.push_str(more.trim());
        }
        let Some(same_line) = after_test_attribute(&attribute) else {
            continue;
        };
        let closing = format!("{}}}", line.get(..line.len() - trimmed.len()).unwrap_or(""));
        let said = |line: &str| line.split(" //").next().unwrap_or(line).trim_end().to_owned();
        let ends = |item: &str| [item.trim_end(), &said(item)].iter().any(|item| item.ends_with([';', '}']));
        if !ends(same_line) {
            let mut opened = same_line.trim_end().ends_with('{');
            for (number, line) in lines.by_ref() {
                end = number;
                if said(line).trim_end_matches(';') == closing || (!opened && !line.trim_start().starts_with("#[") && ends(line)) {
                    break;
                }
                opened |= line.trim_end().ends_with('{');
            }
        }
        found.push(start..=end);
    }
    found
}

/// 파일 전체가 테스트인가. `#![cfg(test)]` 는 다른 코드보다 먼저 온다.
fn only_for_tests(text: &str) -> bool {
    let conditions = text
        .match_indices("#![cfg(")
        .filter(|(at, _)| *at == 0 || text.get(..*at).is_some_and(|before| before.ends_with('\n')));
    conditions
        .filter_map(|(at, mark)| text.get(at + mark.len()..)?.split_once(")]"))
        .any(|(when, _)| needs_test(when))
}

/// `#[cfg(test)] mod support;` 로 따로 둔 파일.
pub(crate) fn test_modules(lang: Lang, text: &str) -> Vec<TestModule> {
    if lang == Lang::Rust && only_for_tests(text) {
        return text.lines().filter_map(module_in).collect();
    }
    let lines: Vec<&str> = text.lines().collect();
    let ranges = inline_tests(lang, text).into_iter();
    let named = ranges.filter_map(|range| {
        let index = |number: u64| usize::try_from(number).ok()?.checked_sub(1);
        module_in(&lines.get(index(*range.start())?..=index(*range.end())?)?.join(" "))
    });
    named.collect()
}

fn module_in(item: &str) -> Option<TestModule> {
    let (before, declared) = item.split_once("mod ")?;
    let (name, _) = declared.split_once(';')?;
    if !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
        return None;
    }
    // `#[path = "fake.rs"] mod store;` 의 파일은 store.rs 가 아니다.
    let told = before.split_once("#[path").and_then(|(_, path)| path.split('"').nth(1));
    Some(told.map_or_else(|| TestModule::Named(name.to_owned()), |path| TestModule::At(path.to_owned())))
}

/// 줄이 테스트에만 붙는 표시로 시작하면 그 뒤의 글. `#[tokio::test]` 처럼 도구마다 이름이 있다.
fn after_test_attribute(line: &str) -> Option<&str> {
    let inside = line.strip_prefix("#[")?;
    let name = inside.split(['(', ']', ' ', '=']).next()?;
    let only_in_tests = inside
        .strip_prefix("cfg(")
        .and_then(|rest| rest.split_once(")]"))
        .is_some_and(|(when, _)| needs_test(when));
    let marks_a_test = ["test", "rstest", "test_case"].contains(&name.rsplit("::").next()?);
    (only_in_tests || marks_a_test).then(|| inside.split_once(']').map_or("", |(_, rest)| rest))
}

/// 이 조건이 참이면 언제나 테스트인가. `all(unix, test)` 는 그렇고, `any(unix, test)` 는 제품에도 들어간다.
fn needs_test(when: &str) -> bool {
    // 여러 줄로 나눈 조건에는 끝에 `,` 가 붙는다.
    let when = when.trim().trim_end_matches(',').trim_end();
    let parts = |name: &str| {
        let list = when.strip_prefix(name)?.trim_start().strip_prefix('(')?.strip_suffix(')')?;
        let mut depth = 0_i32;
        let split = list.split(move |c| {
            depth += i32::from(c == '(') - i32::from(c == ')');
            c == ',' && depth == 0
        });
        Some(split.filter(|part| !part.trim().is_empty()).collect::<Vec<_>>())
    };
    match (parts("all"), parts("any")) {
        (Some(all), _) => all.into_iter().any(needs_test),
        (_, Some(any)) => !any.is_empty() && any.into_iter().all(needs_test),
        _ => when == "test",
    }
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
    let rest = described.map_or(whole, |(_, rest)| rest);
    rest.lines().map(str::trim).any(|line| !line.is_empty() && !line.starts_with('#'))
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
        statement.push('\n');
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

/// 실행되는 줄이 없는 class. 타입만 적은 필드, 추상 메서드, 속이 빈 메서드뿐이다. 도구도 줄을 세지 않는다.
fn is_bare_class(shared: &str) -> bool {
    let shared = shared.strip_prefix("default ").unwrap_or(shared);
    let shared = shared.strip_prefix("abstract ").unwrap_or(shared);
    let body = shared.strip_prefix("class").filter(|rest| rest.starts_with([' ', '{']));
    let Some((header, inside)) = body.and_then(|rest| rest.trim_end().strip_suffix('}')?.split_once('{')) else {
        return false;
    };
    let count = |c: char| header.replace("=>", "").matches(c).count();
    // `<T extends { a: 1 }>` 의 중괄호를 몸통으로 읽었다.
    if count('<') != count('>') || header.contains('(') || inside.contains('@') {
        return false;
    }
    let mut depth = 0_i32;
    let closes_early = inside.chars().any(|c| {
        depth += i32::from(c == '{') - i32::from(c == '}');
        depth < 0
    });
    !closes_early && statements(inside).iter().all(|member| is_bare_member(member))
}

fn is_bare_member(member: &str) -> bool {
    let types = member.replace("=>", "");
    if types.contains('=') {
        return false;
    }
    match types.find([':', '(', '{']).and_then(|at| types.get(at..)) {
        None => true,
        Some(rest) if rest.starts_with(':') => true,
        // `constructor(private a: string) {}` 은 값을 넣는 줄이 있다.
        Some(_) => {
            let mut words = types.split(|c: char| !c.is_alphanumeric());
            let mut arguments = types
                .split_once('(')
                .map_or("", |(_, rest)| rest)
                .split(|c: char| !c.is_alphanumeric());
            let sets = arguments.any(|word| ["public", "private", "protected", "readonly", "override"].contains(&word));
            words.any(|word| word == "abstract") || !types.contains('{') || (!sets && has_empty_body(&types))
        }
    }
}

/// 중괄호가 끝의 빈 몸통 하나뿐인가.
fn has_empty_body(declaration: &str) -> bool {
    let header = declaration
        .trim_end()
        .strip_suffix('}')
        .map(str::trim_end)
        .and_then(|rest| rest.strip_suffix('{'));
    header.is_some_and(|header| !header.contains(['{', '}']))
}

/// 타입 선언, 가져오기, 다시 내보내기, `"use client"`. 실행할 줄이 없다.
fn is_type_only(statement: &str) -> bool {
    let statement = statement.trim();
    let starts = |text: &str, words: &[&str]| words.iter().any(|word| text.starts_with(word));
    let exported = statement.strip_prefix("export").filter(|rest| rest.starts_with([' ', '{', '*']));
    let shared = exported.map_or(statement, str::trim_start);
    if let Some((_, inside)) = shared.strip_prefix("namespace ").and_then(|space| space.split_once('{')) {
        let inside = inside.rsplit_once('}').map_or(inside, |(inside, _)| inside);
        return statements(inside).iter().all(|statement| is_type_only(statement));
    }
    let function = shared.strip_prefix("default ").unwrap_or(shared);
    let function = function.strip_prefix("async ").unwrap_or(function);
    if is_bare_class(shared) || (function.starts_with("function") && !function.contains("=>") && has_empty_body(function)) {
        return true;
    }
    match exported.map(str::trim_start) {
        Some(shared) => starts(shared, &["interface ", "type ", "declare ", "default interface ", "{", "*"]),
        None if statement.is_empty() || statement == "\"\"" => true,
        None => {
            // `import ("./a").then(...)` 은 부르는 것이다.
            let imports = statement
                .strip_prefix("import")
                .is_some_and(|what| what.starts_with([' ', '{', '*', '"']) && !what.trim_start().starts_with('('));
            imports || starts(statement, &["interface ", "type ", "declare "])
        }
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
                let words = header
                    .split(|c: char| !c.is_alphanumeric() && c != '_')
                    .filter(|word| !word.is_empty());
                let mut before = words.rev().skip_while(|word| !TYPES.contains(word) && !RUN.contains(word));
                let opens_type = before.next().is_some_and(|word| TYPES.contains(&word));
                // `func record(...)` 의 record 는 이름이다.
                if !opens_type || before.next().is_some_and(|word| RUN.contains(&word)) {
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

/// Swift 의 `var a = true`. 인스턴스를 만들 때 넣는 값이라 줄로 세어진다. static 과 바깥의 것, 매크로가 대신 쓰는 것은 세어지지 않는다.
fn is_set_property(line: &str) -> bool {
    let words: Vec<&str> = line.split_whitespace().collect();
    let in_a_type = line.starts_with([' ', '\t']) || line.contains('{');
    in_a_type
        && !line.contains("@Entry")
        && !words.contains(&"static")
        && (words.contains(&"let") || words.contains(&"var"))
        && line.contains('=')
}

/// JVM 의 클래스는 적지 않아도 생성자가 있어 보고서에 줄이 나온다. 나오지 않았으면 재지 않은 것이다.
fn makes_class(code: &str) -> bool {
    let code = code.replace("annotation class", "").replace("::class", "").replace(".class", "");
    let words: Vec<&str> = code.split_whitespace().collect();
    words.windows(2).any(|pair| match pair {
        [word, name] => ["class", "enum", "record", "object"].contains(word) && name.starts_with(|c: char| c.is_alphabetic() || c == '{'),
        _ => false,
    })
}

/// 괄호의 속을 비운 글. 어노테이션의 `=` 가 필드의 것으로 보이지 않는다.
fn without_arguments(code: &str) -> String {
    let (mut out, mut depth) = (String::new(), 0_i32);
    for c in code.chars() {
        depth -= i32::from(c == ')');
        if depth <= 0 {
            out.push(c);
        }
        depth += i32::from(c == '(');
    }
    out
}

fn is_called_field(statement: &str) -> bool {
    // `Integer LIMIT = 25;` 는 Integer.valueOf 를 부른다. 원시 타입과 String 의 상수만 컴파일할 때 값이 된다.
    const BOXED: [&str; 10] = [
        "Integer",
        "Long",
        "Short",
        "Byte",
        "Character",
        "Boolean",
        "Double",
        "Float",
        "Object",
        "Number",
    ];
    statement.split_once('=').is_some_and(|(declared, value)| {
        let mut words = declared.split(|c: char| !c.is_alphanumeric());
        ["(", "::", "->", "{", "new "].iter().any(|made| value.contains(made)) || words.any(|word| BOXED.contains(&word))
    })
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
                "interface P {\n    fun f(a: Int): Int\n    val b: Int\n}\n@Uses(A::class)\nannotation class C(val a: Int)\nconst val A = 1\n",
            ),
            (
                Lang::Java,
                "@Tags({\"a\"})\npublic interface P {\n  int f(int a) throws E;\n  @Named(value = \"a\") int B = 1;\n}\n",
            ),
            (
                Lang::TypeScript,
                "export namespace E {\n  export type A = string\n  export type B = { c: number }\n}\n",
            ),
            (Lang::TypeScript, "// const a\nexport type A = { a: string }\nexport * from './b'\n"),
            (
                Lang::TypeScript,
                "'use client'\n/* const a */\nimport { B } from './b';\nexport type C =\n  | '{'\n  | 'b' // don't\nexport interface D<\n  T\n> extends B\n{\n  f: (a: T) => void;\n}\n",
            ),
            (Lang::Python, "\"\"\"설명\"\"\"\n# 설명\n"),
            (Lang::Python, "r\"\"\"설명\"\"\"\n"),
            (Lang::Python, "\"설명\"\n"),
            (Lang::Python, "\"\"\"설명\"\"\"  # 덧붙임\n"),
            (Lang::Swift, "enum T {\n  static let a = Color()\n  case b\n}\n"),
            (Lang::Python, ""),
            (Lang::Rust, "pub const A: u8 = B | C;\n"),
            // 아래는 Vitest 가 LF:0 으로 적는 것이다.
            (
                Lang::TypeScript,
                "export class E extends Error {}\nexport default class extends Error {\n}\n",
            ),
            (
                Lang::TypeScript,
                "export abstract class A<T extends Map<string, number>> {\n  a!: string\n  b?: { c(x: number): void };\n  static readonly d: () => void\n  e\n  abstract f(a: { x: string }): { y: number }\n  g(a: string): void\n  g() {}\n  constructor(a: string) {}\n}\n",
            ),
            (Lang::TypeScript, "import'./a'\nimport{A}from'./a'\nexport{A}\nexport*from'./b'\n"),
            (
                Lang::TypeScript,
                "export function noop() {}\nexport default async function () {\n}\n",
            ),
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
            (Lang::Kotlin, "class A : B(System.nanoTime())\n"),
            (Lang::Kotlin, "data class S(val a: Int)\n"),
            (Lang::Java, "class A {\n  private final long time =\n      System.nanoTime();\n}\n"),
            (Lang::Java, "public interface A {\n  @Deprecated long T =\n      now();\n}\n"),
            (Lang::Java, "public record C(int a) {}\n"),
            (Lang::Swift, "struct Flag {\n  var enabled = true\n}\n"),
            (Lang::Swift, "struct Recorder {\n  func record(_ event: String) {\n  }\n}\n"),
            (
                Lang::Java,
                "interface A {\n  Comparator<String> ORDER = String::compareToIgnoreCase;\n}\n",
            ),
            (
                Lang::TypeScript,
                "export namespace E {\n  export type A = string\n  export const b = 1\n}\n",
            ),
            (Lang::TypeScript, "import (\"./a\").then(() => 1)\n"),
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
            (Lang::TypeScript, "export class A { a = 1 }\n"),
            (Lang::TypeScript, "export class A { constructor(private readonly a: string) {} }\n"),
            (Lang::TypeScript, "export class A { get a(): number { return 1 } }\n"),
            (Lang::TypeScript, "export class A { static { run() } }\n"),
            (Lang::TypeScript, "export class A { @d a!: string }\n"),
            (Lang::TypeScript, "class A { a: string } if (x) { run() }\n"),
            (Lang::TypeScript, "class A<T extends { a: 1 }> { f() { run() } }\n"),
            (Lang::TypeScript, "export function f() { run() }\n"),
            (Lang::Java, "interface A {\n  Integer LIMIT = 25;\n}\n"),
            (Lang::Java, "interface A {\n  int[] SIZES = {1, 2};\n}\n"),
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
        assert_eq!(vec![TestModule::Named("tests".to_owned())], test_modules(Lang::Rust, text));
        let text = "#[cfg(all(unix, test))]\nmod a {\n}\n#[cfg(any(test, unix))]\nmod b {\n}\n#[cfg(feature = \"test\")]\nmod c {\n}\n";
        assert_eq!(vec![1..=3], inline_tests(Lang::Rust, text));
        let text = "#[cfg(test)]\nuse std::{\n    a,\n};\nfn b() {\n}\n#[cfg(all(test, not(windows)))]\nmod c {\n}\n#[cfg(not(test))]\nfn d() {\n}\n#[cfg(all(unix, any(test, windows)))]\nfn e() {\n}\n";
        assert_eq!(vec![1..=4, 7..=9], inline_tests(Lang::Rust, text));
        let text = "#[cfg(all(\n    test,\n    any(unix, windows),\n))]\nmod a {\n}\n#[cfg(any(\n    test,\n    unix,\n))]\nfn b() {\n}\n#[allow(\n    x,\n)]\nfn c() {\n}\n";
        assert_eq!(vec![1..=6], inline_tests(Lang::Rust, text));
    }

    #[test]
    fn a_file_that_is_all_test_and_the_files_it_names_are_found() {
        let all = 1..=u64::MAX;
        for text in [
            "//! 설명\n#![cfg(test)]\nmod inner;\nfn a() {}\n",
            "#![cfg(all(\n    test,\n    unix,\n))]\nmod inner;\n",
        ] {
            assert_eq!(vec![all.clone()], inline_tests(Lang::Rust, text));
            assert_eq!(vec![TestModule::Named("inner".to_owned())], test_modules(Lang::Rust, text));
        }
        assert!(inline_tests(Lang::Rust, "#![cfg(unix)]\nfn a() {}\n// #![cfg(test)]\n").is_empty());
        let text = "#[cfg(test)]\n#[path = \"fake.rs\"]\nmod store;\n#[cfg(not(test))]\nmod store;\n";
        assert_eq!(vec![TestModule::At("fake.rs".to_owned())], test_modules(Lang::Rust, text));
    }

    #[test]
    fn the_package_is_read_from_the_source() {
        for (text, name) in [
            (
                "/* package a */\n@file:JvmName(\"A\")\npackage com.`in`.shop\nclass A\n",
                "com.in.shop",
            ),
            ("package\tcom.shop; // 설명\nclass A {}\n", "com.shop"),
            ("class A {}\n", ""),
        ] {
            assert_eq!(name, package(text));
        }
    }
}
