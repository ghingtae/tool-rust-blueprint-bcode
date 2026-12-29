//! 보고서에 없는 파일에 실행할 코드가 있는가. 구문을 다 읽지 않고 어림한다.
//! 없음이 확실할 때만 거짓이다. 재지 않은 것을 통과시키는 것보다 묻는 것이 낫다.

use core_types::Lang;

pub(crate) fn runs(lang: Lang, text: &str) -> bool {
    let code = without_comments(lang, text);
    match lang {
        // 테스트가 부르지 않은 파일을 도구가 빼놓는 언어다.
        Lang::Python => !code.trim().is_empty(),
        Lang::TypeScript => statements(&code).iter().any(|statement| !is_type_only(statement)),
        Lang::Rust => bodies(&code.replace('\n', " "), &["fn"], false),
        Lang::Swift => bodies(&code, &["func", "init", "var", "subscript", "deinit"], false) || code.lines().any(is_top_level_call),
        // const 는 컴파일할 때 값으로 바뀐다.
        Lang::Kotlin => bodies(&code.replace("const val", "const"), &["fun", "init", "get", "val", "var"], true) || code.contains(" by "),
        Lang::Java => {
            // `static final Map M = Map.of();` 처럼 값을 불러서 넣는 필드.
            let called =
                |line: &str| !line.trim_start().starts_with('@') && line.split_once(" = ").is_some_and(|(_, value)| value.contains('('));
            code.lines().any(called)
                || code.split(')').skip(1).any(|after| {
                    let after = after.trim_start();
                    // 몸통이 `;` 보다 먼저 나오면 선언만 있는 것이 아니다.
                    after.starts_with('{') || (after.starts_with("throws ") && after.chars().find(|c| ['{', ';'].contains(c)) == Some('{'))
                })
        }
    }
}

/// 줄 앞의 설명과 `/* */` 를 뺀 글. Python 은 맨 앞의 설명 글도 뺀다.
fn without_comments(lang: Lang, text: &str) -> String {
    if lang == Lang::Python {
        let kept = text
            .lines()
            .filter(|line| !line.trim_start().starts_with('#'))
            .collect::<Vec<_>>()
            .join("\n");
        let start = kept.trim_start();
        for quote in ["\"\"\"", "'''"] {
            if let Some((_, rest)) = start.strip_prefix(quote).and_then(|rest| rest.split_once(quote)) {
                return rest.to_owned();
            }
        }
        return kept;
    }
    // 줄 앞에서 시작한 것만 뗀다. `"src/**"` 처럼 글 안에 든 것을 설명으로 보면 그 뒤의 코드가 사라진다.
    let (mut kept, mut skipped, mut inside) = (Vec::new(), Vec::new(), false);
    for line in text.lines() {
        let start = line.trim_start();
        if !inside && start.starts_with("//") {
            continue;
        }
        if !inside && !start.starts_with("/*") {
            kept.push(line);
            continue;
        }
        let comment = if inside { line } else { start.get(2..).unwrap_or("") };
        inside = !comment.contains("*/");
        skipped.push(line);
        if let Some((_, after)) = comment.split_once("*/") {
            kept.push(after);
            skipped.clear();
        }
    }
    // 닫히지 않았으면 설명이 아닐 수 있다.
    kept.append(&mut skipped);
    kept.join("\n")
}

/// 괄호 밖의 줄바꿈으로 나눈 문장. 다음 줄로 이어지는 타입(`| "a"`)은 한 문장이다.
fn statements(code: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let (mut depth, mut goes_on) = (0_i32, false);
    for line in code.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let joined = depth > 0 || goes_on || line.starts_with(['|', '&', '?', ':', '=', '>', '{']) || line.starts_with("extends ");
        match found.last_mut().filter(|_| joined) {
            Some(last) => {
                last.push(' ');
                last.push_str(line);
            }
            None => found.push(line.to_owned()),
        }
        for c in line.chars() {
            match c {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth -= 1,
                _ => {}
            }
        }
        goes_on = line.ends_with(['=', '|', '&', '?', ':', ',', '<']) || line.ends_with("=>") || line.ends_with("extends");
    }
    found
}

/// 타입 선언, 가져오기, 다시 내보내기. 실행할 줄이 없다. 한 줄에 다른 문장이 이어지면 아니다.
fn is_type_only(statement: &str) -> bool {
    // 한 줄에 다른 문장이 이어지면 그 문장은 실행될 수 있다.
    if statement.contains("; export ") || statement.contains("; const ") {
        return false;
    }
    let starts = |text: &str, words: &[&str]| words.iter().any(|word| text.starts_with(word));
    match statement.strip_prefix("export ") {
        Some(shared) => starts(shared, &["interface ", "type ", "declare ", "default interface ", "{", "*"]),
        None => starts(statement, &["interface ", "type ", "declare ", "import ", ";", "\"use ", "'use "]),
    }
}

/// `main.swift` 처럼 파일의 맨 바깥에서 바로 부르는 줄. 들여 쓴 줄은 선언의 안쪽이다.
fn is_top_level_call(line: &str) -> bool {
    let words = ["try ", "await ", "if ", "for ", "while ", "do ", "guard ", "switch ", "_ ="];
    let name = line.split('(').next().unwrap_or("");
    let called = name.len() < line.len()
        && name.starts_with(|c: char| c.is_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '.');
    called || words.iter().any(|word| line.starts_with(word))
}

/// `keywords` 로 시작한 선언에 몸통이 있는가. `assigned` 면 `fun a() = b` 도 몸통이다. Swift 의 `var a = b` 는 매크로가 대신 쓰는 것일 수 있어 세지 않는다.
/// 몸통 없는 선언(trait, protocol, interface)은 실행되지 않는다.
fn bodies(code: &str, keywords: &[&str], assigned: bool) -> bool {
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
            // `var x: Int { get }` 은 protocol 의 요구다.
            '{' => {
                let accessor = rest.split('}').next().unwrap_or("").trim();
                return !accessor
                    .split_whitespace()
                    .all(|word| ["get", "set", "async", "throws"].contains(&word))
                    || accessor.is_empty();
            }
            '=' if assigned && !rest.starts_with(['=', '>']) => return true,
            ';' => return false,
            // Rust 는 부르기 전에 줄을 이어 붙인다. 다음 줄에서 이어지는 선언(`where`, `->`, `{`)이 아니면 몸통이 없다.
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
                "public protocol P {\n  var x: Int { get }\n  var y: Int { get async throws }\n  func f(_ a: Int) -> Int\n}\nstruct S { let a: Int }\n",
            ),
            (
                Lang::Rust,
                "/// fn x() { }\npub trait P {\n    fn f(\n        &self,\n    ) -> Result<(), E>;\n}\npub struct S(fn(u8) -> u8);\n",
            ),
            (Lang::Kotlin, "interface P {\n    fun f(a: Int): Int\n}\ndata class S(val a: Int)\n"),
            (Lang::Java, "interface P {\n  int f(int a) throws E;\n}\n"),
            (Lang::TypeScript, "// const a\nexport type A = { a: string }\nexport * from './b'\n"),
            (
                Lang::TypeScript,
                "/* const a */\nimport { B } from './b'\nexport type C =\n  | 'a'\n  | 'b'\nexport interface D<\n  T\n> extends B {\n  f: (a: T) => void\n}\n",
            ),
            (Lang::Kotlin, "const val A = 1\n"),
            (Lang::Java, "class A {\n  static final int B = 1;\n}\n"),
            (Lang::Python, "\"\"\"설명\"\"\"\n# 설명\n"),
        ];
        for (lang, text) in only_types {
            assert!(!runs(lang, text), "{lang:?}");
        }
    }

    #[test]
    fn a_file_with_a_body_has_something_to_run() {
        let with_code = [
            (Lang::Swift, "struct V: View {\n  var body: some View {\n    Text(\"a\")\n  }\n}\n"),
            (Lang::Swift, "func f()\n{\n}\n"),
            (Lang::Rust, "impl A {\n    fn f(&self)\n    where\n        A: B,\n    {\n    }\n}\n"),
            (Lang::Kotlin, "fun f(a: Int) = a\n"),
            (Lang::Java, "class A {\n  int f() throws E {\n    return 1;\n  }\n}\n"),
            (Lang::TypeScript, "export const f = () => 1\n"),
            (Lang::TypeScript, "app.listen(3000)\n"),
            (Lang::TypeScript, "export default { a: 1 }\n"),
            (Lang::TypeScript, "// /api/* 를 받는다\napp.get('/')\n"),
            (Lang::TypeScript, "/* 닫지 않았다\nrun()\n"),
            (Lang::TypeScript, "type A = string\nrun()\n"),
            (Lang::Swift, "import App\nApp.main()\n"),
            (Lang::Kotlin, "val x = load()\n"),
            (Lang::Java, "class A {\n  static final Map M = Map.of();\n}\n"),
            (Lang::Python, "\"\"\"설명\"\"\"\nx = 1\n"),
        ];
        for (lang, text) in with_code {
            assert!(runs(lang, text), "{lang:?} {text}");
        }
    }
}
