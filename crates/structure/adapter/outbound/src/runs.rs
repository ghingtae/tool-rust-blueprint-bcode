//! 보고서에 없는 파일에 실행할 코드가 있는가. 구문을 다 읽지 않고, 설명과 문자열을 뺀 글에서 어림한다.
//! 타입 선언뿐임이 확실할 때만 거짓이다. 재지 않은 것을 통과시키는 것보다 묻는 것이 낫다.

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
        Lang::Swift => {
            let code = without_previews(&code);
            path.rsplit('/').next() == Some("main.swift")
                || opens_code(&code, lang)
                || has_set_property(&code)
                || has_late_operand(&code)
                || has_function_value(&code)
        }
        // const 는 컴파일할 때 값으로 바뀐다.
        Lang::Kotlin => {
            let code = code.replace("fun interface", "interface");
            makes_class(&code)
                || opens_code(&code, lang)
                || code.contains(" by ")
                || has_function(
                    &without_annotation_values(&code).replace("const val", "const"),
                    &["fun", "get", "val", "var"],
                    true,
                )
        }
        // 남은 것은 interface 다. `Map M = Map.of();` 처럼 값을 불러서 넣는 필드는 실행된다.
        Lang::Java => makes_class(&code) || opens_code(&code, lang) || without_annotation_arguments(&code).split(';').any(is_called_field),
    }
}

/// TypeScript 의 도구가 줄도 함수도 분기도 적지 않는데 모듈을 부를 때 실행되는 것. `export default load()` 와 `class A extends mixin() {}` 다.
pub(crate) fn runs_unseen(path: &str, text: &str) -> bool {
    let is_name = |c: char| c.is_alphanumeric() || "_$".contains(c);
    // `${...}` 의 속은 비워 두었으므로 부르는 것으로 본다.
    let calls = |text: &str| {
        let text = &without_type_arguments(text);
        // `mix!()` 의 `!` 는 타입이다.
        let before_a_call = |c: char| c.is_alphanumeric() || "_$)>].}!".contains(c);
        let called = text
            .match_indices('(')
            .any(|(at, _)| text.get(..at).is_some_and(|before| before.trim_end().ends_with(before_a_call)));
        // `{ new: "..." }` 와 `a.new` 는 이름이다.
        let operates = ["new", "await"].iter().any(|word| {
            text.match_indices(word).any(|(at, _)| {
                let before = text.get(..at).unwrap_or("");
                let after = text.get(at + word.len()..).unwrap_or("");
                let value = after.trim_start();
                !before.ends_with(|c| is_name(c) || c == '.')
                    && !after.starts_with(is_name)
                    && !value.is_empty()
                    && !value.starts_with([':', ',', '}'])
            })
        });
        called || text.contains('`') || operates
    };
    statements(&bare(Lang::TypeScript, text)).iter().any(|statement| {
        // 도구는 줄바꿈을 가리지 않는다.
        let statement = statement.split_whitespace().collect::<Vec<_>>().join(" ");
        let exported = after_default(statement.trim()).map(str::trim_start);
        let declares = |what: &str| {
            // functions.one() 은 함수의 선언이 아니라 부르는 것이다.
            let first = what.split(|c| !is_name(c)).next().unwrap_or("");
            // async() 는 이름이 async 인 함수를 부르는 것이다. `async () => 1` 과 `async a => 1` 은 선언이다.
            let after = what.get(first.len()..).unwrap_or("").trim_start();
            let is_async = after.starts_with("function")
                || after
                    .strip_prefix('(')
                    .is_some_and(|given| after_close(given, '(', ')').trim_start().starts_with(['=', ':']))
                || after.trim_start_matches(is_name).trim_start().starts_with("=>");
            ["class", "abstract", "function", "interface"].contains(&first) || (first == "async" && is_async)
        };
        // `extends Base<{ a: string }>()` 의 중괄호는 타입이다.
        // `extends(load())` 처럼 붙여 쓰기도 한다.
        let header = without_type_arguments(&statement).replace(" extends(", " extends (");
        let extended = header.split('{').next().and_then(|header| header.split_once(" extends "));
        exported.is_some_and(|value| !declares(value) && !does_nothing(&without_casts(value), path))
            || (statement.contains("class")
                && extended.is_some_and(|(_, parent)| calls(parent) || parent.split(" implements ").next().unwrap_or("").contains('[')))
    })
}

/// 부를 때 하는 일이 없음이 확실한 값인가: 글자, 숫자, 이름 하나, 그것만 든 객체와 배열, 숫자끼리의 계산.
/// 나머지는 모두 실행된다고 본다. 실행되는 모양은 끝이 없고, 잘못 물었으면 값에 이름을 붙여 도구가 재게 할 수 있다.
fn does_nothing(value: &str, path: &str) -> bool {
    let is_name = |c: char| c.is_alphanumeric() || "_$".contains(c);
    let mut value = without_type_arguments(value);
    // `<number>1` 은 타입이다. .tsx 에서는 `<` 로 시작하는 값이 화면이다.
    if !path.ends_with('x') {
        while let Some((before, rest)) = value.split_once('<').filter(|(before, _)| starts_a_value(before)) {
            let Some((_, after)) = rest.split_once('>') else { return false };
            value = format!("{before}{after}");
        }
    }
    let asks = value.char_indices().any(|(at, c)| {
        let before = value.get(..at).unwrap_or("");
        match c {
            // 글자만 든 화면(`<>404</>`)도 부를 때 만들어진다.
            '<' => path.ends_with('x') && starts_a_value(before),
            '`' => true,
            '(' => before.trim_end().ends_with(|c| is_name(c) || ")]}>.".contains(c)),
            // `a [0]` 과 `a![0]` 도 꺼내는 것이다.
            '[' => before.trim_end().ends_with(|c| is_name(c) || ")]\"!".contains(c)),
            _ => false,
        }
    });
    !asks
        && value.split([',', '{', '}', '[', ']']).all(|part| {
            // `new: 1` 의 new 는 이름이다.
            let part = match part.split_once(':') {
                Some((key, value)) if key.trim().chars().all(|c| is_name(c) || c == '"') => value,
                _ => part,
            };
            // `...a` 는 a 를 돌며 꺼내므로 읽는 것이다.
            let part = part.trim();
            let words = || part.split(|c| !is_name(c) && c != '.').filter(|word| !word.is_empty());
            let is_number = |word: &str| word.trim_start_matches('.').starts_with(|c: char| c.is_ascii_digit());
            let operates = words().any(|word| ["typeof", "new", "await", "void", "delete", "in", "instanceof"].contains(&word));
            let reads = words().any(|word| word.contains('.') && !is_number(word));
            let names = words().any(|word| !is_number(word) && !["true", "false", "null", "undefined"].contains(&word));
            // `x!` 의 `!` 는 타입이다.
            let computes = part
                .trim_end_matches('!')
                .contains(['!', '~', '=', '?', '&', '|', '^', '<', '>', '+', '-', '*', '/', '%']);
            !operates && !reads && !(names && computes)
        })
}

/// 이 글 다음에 값이 오는가. 값 뒤에 온 `/` 와 `<` 는 계산이다.
fn starts_a_value(before: &str) -> bool {
    let before = before.trim_end();
    before.is_empty()
        || before.ends_with(['(', '[', '{', '=', ',', ':', '?', '!', '&', '|', ';'])
        || ["=>", "default", "return"].iter().any(|word| before.ends_with(word))
}

/// `as A.B[]` 와 `satisfies C` 를 뺀 글. 타입은 실행되지 않는다. 한 줄로 이은 글을 받는다.
fn without_casts(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let cast = [" as ", " satisfies "].iter().find_map(|word| rest.strip_prefix(word));
        // `{ as : 1 }` 은 이름이다.
        if let Some(kind) = cast.filter(|kind| !kind.starts_with([':', ','])) {
            rest = after_type(kind);
            continue;
        }
        out.push(c);
        rest = rest.get(c.len_utf8()..).unwrap_or("");
    }
    out
}

/// 타입이 끝난 뒤의 글. 타입은 괄호 밖의 `,`, 닫는 괄호, 값을 잇는 기호에서 끝난다.
fn after_type(text: &str) -> &str {
    let (mut depth, mut before) = (0_i32, ' ');
    for (at, c) in text.char_indices() {
        let rest = text.get(at..).unwrap_or("");
        // `-1` 은 타입이고 `number - 1` 은 계산이다.
        let subtracts = c == '-'
            && text
                .get(..at)
                .is_some_and(|text| text.trim_end().ends_with(|c: char| c.is_alphanumeric() || "_$)]}>\"".contains(c)));
        let ends = ",+*/%^".contains(c)
            || subtracts
            || (c == '>' && before != '=')
            || [
                ")",
                "]",
                "}",
                "||",
                "&&",
                "??",
                " ? ",
                " : ",
                "==",
                "!=",
                " < ",
                " in ",
                " instanceof ",
                " as ",
                " satisfies ",
            ]
            .iter()
            .any(|end| rest.starts_with(end));
        if depth == 0 && ends {
            return rest;
        }
        depth += i32::from("([{<".contains(c));
        depth -= i32::from(")]}".contains(c) || (c == '>' && before != '='));
        before = c;
    }
    ""
}

/// 타입 인자(`A<new () => B>`)를 뺀 글. 이름에 붙은 `<` 만 본다. 크기를 견주는 `<` 는 앞을 띄운다.
fn without_type_arguments(text: &str) -> String {
    let (mut out, mut depth, mut before) = (String::new(), 0_i32, ' ');
    for c in text.chars() {
        let opens = c == '<' && (depth > 0 || before.is_alphanumeric() || before == '_' || before == '$');
        depth += i32::from(opens);
        if depth == 0 {
            out.push(c);
        }
        depth -= i32::from(c == '>' && before != '=' && depth > 0);
        before = c;
    }
    // 닫히지 않았으면 타입 인자가 아니다.
    if depth == 0 { out } else { text.to_owned() }
}

/// Swift 가 함수를 값으로 넘기는 자리(`map(String.init)`, `map(\.count)`, `sorted(by: >)`). 컴파일러가 줄이 있는 클로저로 만든다.
/// `map(abs)` 처럼 이름만 넘긴 것과 `String.init(3)` 처럼 부른 것은 만들지 않는다.
fn has_function_value(code: &str) -> bool {
    const TAKES: [&str; 20] = [
        "map",
        "flatMap",
        "compactMap",
        "mapValues",
        "compactMapValues",
        "filter",
        "sorted",
        "reduce",
        "forEach",
        "contains",
        "first",
        "last",
        "firstIndex",
        "lastIndex",
        "drop",
        "prefix",
        "split",
        "allSatisfy",
        "min",
        "max",
    ];
    let is_name = |c: char| c.is_alphanumeric() || c == '_';
    let made = code.match_indices(".init").any(|(at, word)| {
        let after = code.get(at + word.len()..).unwrap_or("");
        !after.starts_with(is_name) && !after.trim_start().starts_with(['(', '<'])
    });
    // `let a: (String) -> Int = \String.count`. 타입이 함수면 키 경로가 클로저가 된다. `KeyPath<A, () -> B>` 면 그대로 키 경로다.
    let is_function = |kind: &str| kind.contains("->") && !kind.contains("KeyPath<");
    let converted = code.match_indices('\\').any(|(at, _)| {
        let (before, after) = code.split_at(at);
        let opened = |c: char| c.is_whitespace() || c == '(' || c == '[';
        let declared = before.trim_end_matches(opened).strip_suffix('=');
        let cast = after.split(['\n', ';', ',', '}']).next().and_then(|after| after.split_once(" as "));
        declared.is_some_and(|before| before.rsplit(['\n', ';', '{']).next().is_some_and(is_function))
            || cast.is_some_and(|(_, kind)| is_function(kind))
    });
    made || converted
        || code.match_indices('(').any(|(at, _)| {
            let before = code.get(..at).unwrap_or("").trim_end();
            let given = code.get(at + 1..).unwrap_or("");
            let rest = after_close(given, '(', ')');
            let inside = given.get(..given.len() - rest.len()).unwrap_or("").trim_end_matches(')').trim();
            let name = before.rsplit(|c| !is_name(c)).next().unwrap_or("");
            // `@available(iOS 17, *)`, `@objc(a:)`, `#selector(a(_:))` 는 값이 아니다.
            let owner = before.strip_suffix(name).unwrap_or("");
            if owner.ends_with(['@', '#']) || name == "available" {
                return false;
            }
            // 조건을 클로저로 감싸 받는다. 같은 이름의 메서드와 선언은 아니다.
            let built_in = owner.ends_with("Swift.") || !(owner.ends_with('.') || owner.trim_end().ends_with("func"));
            if built_in && ["assert", "precondition"].contains(&name) {
                return true;
            }
            let selects = owner.rsplit_once("#selector(").is_some_and(|(_, since)| !since.contains(')'));
            let named = !selects && inside.ends_with(':') && inside.chars().all(|c| is_name(c) || c == ':');
            let takes = owner.ends_with('.') && TAKES.contains(&name);
            named
                || inside.split(',').enumerate().any(|(at, part)| {
                    // `by: >` 의 이름을 뗀다.
                    let (label, part) = part.split_once(':').map_or(("", part), |(label, value)| (label.trim(), value));
                    let part = part.trim().trim_start_matches('(');
                    // 함수를 받는 이름이면 어느 함수든 키 경로가 클로저가 된다.
                    // `sorted(by: \.count)` 는 표준에 없다. 키 경로를 받게 만든 것이라 그대로 키 경로다. `Dictionary(grouping: a, by: \.count)` 는 함수를 받는다.
                    let tests = ["where", "while", "whereSeparator"].contains(&label);
                    let by_name = tests || label == "by";
                    let converts = tests || (label == "by" && name == "Dictionary");
                    // `contains(Flags.debug)` 와 `reduce(Money.zero, add)` 의 앞의 것은 함수가 아니라 값이다.
                    let takes = takes
                        && match name {
                            "map" | "flatMap" | "compactMap" | "mapValues" | "compactMapValues" | "filter" | "forEach" | "allSatisfy" => {
                                true
                            }
                            "reduce" => at > 0,
                            _ => by_name,
                        };
                    let operator = !part.is_empty() && part.chars().all(|c| "+-*/<>=!&|%^~".contains(c));
                    let member = part.contains('.') && part.starts_with(char::is_uppercase) && part.chars().all(|c| is_name(c) || c == '.');
                    operator || (part.starts_with('\\') && (converts || (takes && !by_name))) || (takes && member)
                })
        })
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

/// 파이썬 모듈의 설명 글 다음. 이어 쓴 글과 괄호로 묶은 글(`("가" "나")`)도 하나의 설명이다.
fn after_description(text: &str) -> Option<&str> {
    let (mut rest, mut depth, mut found) = (text, 0_i32, false);
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() && (depth > 0 || c != '\n'));
        // r"""...""" 도 설명 글이다.
        let start = rest.trim_start_matches(['r', 'R', 'u', 'U']);
        if let Some(quote) = ["\"\"\"", "'''", "\"", "'"].iter().find(|quote| start.starts_with(**quote)) {
            let inside = start.strip_prefix(quote)?;
            // `\"` 는 글자다.
            let mut escaped = false;
            let (end, _) = inside.char_indices().find(|(at, c)| {
                let ends = !escaped && inside.get(*at..).is_some_and(|rest| rest.starts_with(quote));
                escaped = !escaped && *c == '\\';
                ends
            })?;
            rest = inside.get(end + quote.len()..)?;
            found = true;
        } else if let Some(after) = rest.strip_prefix('(').filter(|_| !found) {
            (rest, depth) = (after, depth + 1);
        } else if let Some(after) = rest.strip_prefix(')').filter(|_| depth > 0) {
            (rest, depth) = (after, depth - 1);
        } else if depth > 0 && rest.starts_with('#') {
            rest = rest.split_once('\n')?.1;
        } else {
            return (found && depth == 0).then_some(rest);
        }
    }
}

/// 설명 글과 `#` 줄뿐이면 실행할 것이 없다.
fn python_runs(text: &str) -> bool {
    let is_comment = |line: &str| line.trim().is_empty() || line.trim_start().starts_with('#');
    // 설명 글 안의 `# 제목` 은 `#` 줄이 아니다. 앞의 것만 뺀다.
    let kept: String = text.split_inclusive('\n').skip_while(|line| is_comment(line)).collect();
    let whole = kept.trim_start();
    let rest = after_description(whole).unwrap_or(whole);
    // `...` 는 자리만 채운다. coverage.py 도 세지 않는다.
    let lines: Vec<&str> = rest
        .lines()
        .filter_map(|line| line.split('#').next())
        .map(str::trim_end)
        .filter(|line| !["", "..."].contains(line))
        .collect();
    let mut lines = lines.as_slice();
    while let Some((first, after)) = lines.split_first() {
        match after_stub(lines) {
            Some(rest) => lines = rest,
            None if first.trim() == "..." => lines = after,
            None => return true,
        }
    }
    false
}

/// `def f() -> None: ...` 처럼 본문이 `...` 로 시작하는 함수의 뒤. coverage.py 는 그런 함수를 꾸미는 줄(`@overload`)부터 끝까지 세지 않는다.
fn after_stub<'a, 'b>(lines: &'a [&'b str]) -> Option<&'a [&'b str]> {
    let depth = |line: &str| line.len() - line.trim_start().len();
    let marks = lines.iter().take_while(|line| line.trim_start().starts_with('@')).count();
    let lines = lines.get(marks..)?;
    let first = lines.first()?;
    let is_def = ["def ", "async def "].iter().any(|word| first.trim_start().starts_with(word));
    let (mut open, mut read) = (0_i32, 0);
    let header = lines.iter().take_while(|line| {
        let ended = read > 0 && open == 0;
        read += 1;
        for c in line.chars() {
            open += match c {
                '(' | '[' | '{' => 1,
                ')' | ']' | '}' => -1,
                _ => 0,
            };
        }
        !ended
    });
    let count = header.count();
    let last = lines.get(count.checked_sub(1)?)?;
    let after = lines.get(count..)?;
    if !is_def {
        return None;
    }
    if last.strip_suffix("...").is_some_and(|header| header.trim_end().ends_with(':')) {
        return Some(after);
    }
    let (body, after) = after.split_first()?;
    let inside = after.iter().take_while(|line| depth(line) > depth(first)).count();
    let stub = last.ends_with(':') && body.trim() == "...";
    stub.then(|| after.get(inside..)).flatten()
}

/// 설명을 빼고 문자열의 속을 비운 글. 줄의 번호는 그대로다. 닫히지 않은 것은 설명이나 문자열이 아닐 수 있어 남긴다.
fn bare(lang: Lang, text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if rest.starts_with("//") {
            rest = rest.find('\n').and_then(|at| rest.get(at..)).unwrap_or("");
            continue;
        }
        if let Some((comment, after)) = rest.strip_prefix("/*").and_then(|inside| inside.split_once("*/")) {
            out.push(' ');
            out.extend(comment.chars().filter(|c| *c == '\n'));
            rest = after;
            continue;
        }
        // `/foo(a|b)/` 의 괄호와 따옴표는 글자다.
        if let Some(after) = (lang == Lang::TypeScript).then(|| after_pattern(&out, rest)).flatten() {
            out.push_str("\"\"");
            rest = after;
            continue;
        }
        // `r#"` 의 r 앞에 다른 글자가 있으면 이름의 끝이다. br, cr 는 문자열이다.
        let mut before = out.chars().rev().skip_while(|c| ['b', 'c'].contains(c));
        let is_raw = lang == Lang::Rust && !before.next().is_some_and(|c| c.is_alphanumeric() || c == '_');
        if let Some(after) = is_raw
            .then(|| after_raw_string(rest))
            .flatten()
            .or_else(|| after_string(lang, rest))
        {
            let inside = rest.get(..rest.len() - after.len()).unwrap_or("");
            // 값을 끼워 넣는 템플릿 문자열은 부르는 것이 들었을 수 있고, 이름에 붙은 것(css`...`)은 그 함수를 부른다. 표시를 남긴다.
            // 이름과 띄어 써도 부른다(css `...`). `return `...`` 과 `=> `...`` 는 값이다.
            let before = out.trim_end();
            let word = before
                .rsplit(|c: char| !c.is_alphanumeric() && c != '_' && c != '$')
                .next()
                .unwrap_or("");
            let is_value = [
                "default", "return", "case", "typeof", "await", "in", "of", "else", "do", "void", "yield",
            ]
            .contains(&word);
            let tagged = !is_value && !before.ends_with("=>") && before.ends_with(|c: char| c.is_alphanumeric() || "_$)]>".contains(c));
            let is_filled = inside.starts_with('`') && (tagged || inside.contains("${"));
            out.push_str(if is_filled { "``" } else { "\"\"" });
            out.extend(inside.chars().filter(|c| *c == '\n'));
            rest = after;
            continue;
        }
        out.push(c);
        rest = rest.get(c.len_utf8()..).unwrap_or("");
    }
    out
}

/// TypeScript 의 정규식 뒤의 글. 앞에 값이 있으면 나누기이고, `</a>` 와 `<a />` 는 화면이다.
fn after_pattern<'a>(before: &str, text: &'a str) -> Option<&'a str> {
    let inside = text.strip_prefix('/')?;
    let (mut in_set, mut escaped) = (false, false);
    for (at, c) in inside.char_indices().take_while(|(_, c)| starts_a_value(before) && *c != '\n') {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '[' => in_set = true,
            ']' => in_set = false,
            '/' if !in_set => {
                return inside
                    .get(at + 1..)
                    .map(|after| after.trim_start_matches(|c: char| c.is_ascii_lowercase()));
            }
            _ => {}
        }
    }
    None
}

/// Rust 의 `r#"..."#`. 속의 따옴표와 `\` 는 글자다.
fn after_raw_string(text: &str) -> Option<&str> {
    let marked = text.strip_prefix('r')?;
    let inside = marked.trim_start_matches('#').strip_prefix('"')?;
    let marks = "#".repeat(marked.len() - inside.len() - 1);
    inside.split_once(&format!("\"{marks}")).map(|(_, after)| after)
}

/// Rust 의 글자 `'"'`, `'\''`. 수명(`'a`)은 아니다.
fn after_char(text: &str) -> Option<&str> {
    let inside = text.strip_prefix('\'')?;
    let mut chars = inside.chars();
    match chars.next()? {
        '\\' => {
            chars.next();
            chars.as_str().split_once('\'').map(|(_, after)| after)
        }
        _ => chars.as_str().strip_prefix('\''),
    }
}

/// `text` 가 문자열로 시작하면 그 뒤의 글.
fn after_string(lang: Lang, text: &str) -> Option<&str> {
    if lang == Lang::Rust && text.starts_with('\'') {
        return after_char(text);
    }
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

/// `export default` 의 다음.
fn after_default(statement: &str) -> Option<&str> {
    statement.strip_prefix("export")?.trim_start().strip_prefix("default")
}

/// 괄호 밖의 `;` 와 줄바꿈으로 나눈 문장. 다음 줄로 이어지는 타입(`| "a"`)은 한 문장이다.
fn statements(code: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let (mut depth, mut goes_on) = (0_i32, false);
    for line in code.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let after_header = line.starts_with('{') && found.last().is_some_and(|last| last.contains("interface ") && !last.contains('{'));
        // `export default load` 의 다음 줄이 `(` 나 템플릿으로 시작하면 그 함수를 부르는 것이다.
        let calls_it = line.starts_with(['(', '[', '`'])
            && found
                .last()
                .and_then(|last| after_default(last.trim()))
                .filter(|what| what.starts_with(char::is_whitespace))
                .map(str::trim_start)
                .is_some_and(|what| {
                    !["interface", "class", "abstract", "function", "async"]
                        .contains(&what.split([' ', '(', '{', '*', '<']).next().unwrap_or(""))
                });
        let joined = depth > 0
            || calls_it
            || goes_on
            || after_header
            || line.starts_with(['|', '&', '?', ':', '=', '>', '.', '+', '-', '*', '/', '%'])
            || line.starts_with("extends ");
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
        goes_on = line.ends_with(['=', '|', '&', '?', ':', ',', '<', '.', '+', '-', '*', '/', '%', '!'])
            || line.ends_with("=>")
            || ["extends", "export", "default"].iter().any(|word| line.ends_with(word));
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
    let exported = statement.strip_prefix("export").filter(|rest| rest.starts_with([' ', '{', '*']));
    let shared = exported.map_or(statement, str::trim_start);
    if let Some((_, inside)) = shared.strip_prefix("namespace ").and_then(|space| space.split_once('{')) {
        let inside = inside.rsplit_once('}').map_or(inside, |(inside, _)| inside);
        return statements(inside).iter().all(|statement| is_type_only(statement));
    }
    match exported.map(str::trim_start) {
        Some(shared) => starts(shared, &["interface ", "type ", "declare ", "default interface ", "{", "*"]),
        None if statement.is_empty() || statement == "\"\"" => true,
        None => {
            // `import ("./a").then(...)` 은 부르는 것이다.
            let imports = statement
                .strip_prefix("import")
                .is_some_and(|what| what.starts_with([' ', '{', '*', '"']) && !what.trim_start().starts_with('('));
            // `import a = require("./a")` 는 값을 만든다. `import type a = ...` 는 타입이다.
            let assigns = statement.split_once('=').is_some_and(|(name, _)| {
                let name = name.trim_start_matches("import").trim();
                name == "type" || !name.starts_with("type ")
            });
            (imports && !assigns) || starts(statement, &["interface ", "type ", "declare "])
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
            // `String[] value() default {}` 는 어노테이션의 값이다.
            '{' if lang == Lang::Java && header.trim_end().ends_with(" default") => rest = after_close(rest, '{', '}'),
            '{' => {
                let inside = rest.split('}').next().unwrap_or("");
                // `var x: Int { get }` 은 protocol 의 요구다.
                // `throws(MyError)` 의 괄호는 타입이다.
                let typed = inside
                    .split_once("throws(")
                    .and_then(|(before, error)| Some(format!("{before}throws {}", error.split_once(')')?.1)));
                let inside = typed.as_deref().unwrap_or(inside);
                let asks = |word: &str| ["get", "set", "async", "throws", "mutating", "nonmutating"].contains(&word);
                if lang == Lang::Swift && !inside.trim().is_empty() && inside.split_whitespace().all(asks) {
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

/// 이미 연 괄호가 닫힌 다음의 글.
fn after_close(text: &str, open: char, close: char) -> &str {
    let mut depth = 1_i32;
    for (at, c) in text.char_indices() {
        depth += i32::from(c == open) - i32::from(c == close);
        if depth == 0 {
            return text.get(at + c.len_utf8()..).unwrap_or("");
        }
    }
    ""
}

/// 코틀린의 `annotation class A(val b: String = "")` 에서 괄호를 뺀 글. 어노테이션의 기본값은 실행되지 않는다.
fn without_annotation_values(code: &str) -> String {
    const NAMED: &str = "annotation class";
    let (mut out, mut rest) = (String::new(), code);
    while let Some((before, after)) = rest.split_once(NAMED) {
        out.push_str(before);
        out.push_str(NAMED);
        let name = after
            .trim_start()
            .trim_start_matches(|c: char| c.is_alphanumeric() || c == '_' || c == '`');
        rest = name
            .trim_start()
            .strip_prefix('(')
            .map_or(name, |values| after_close(values, '(', ')'));
    }
    out + rest
}

/// Swift 의 `a ?? b`, `a && b`. 오른쪽은 나중에 부르는 클로저가 되어, static 과 바깥의 값에 있어도 줄로 세어진다.
fn has_late_operand(code: &str) -> bool {
    // `#if os(iOS) && DEBUG` 는 컴파일할 때 정해진다.
    let mut lines = code.lines().filter(|line| !line.trim_start().starts_with('#'));
    lines.any(|line| {
        // `var a: String??` 의 `??` 는 타입이다. 계산하는 `??` 는 앞을 띄우거나 뒤에 값이 온다.
        let combines = line.match_indices("??").any(|(at, _)| {
            let after = line.get(at + 2..).unwrap_or("").trim_start();
            line.get(..at).is_some_and(|before| before.ends_with(' '))
                || !(after.is_empty() || after.starts_with([',', ')', '>', ']', '=', '{', '}', '?', ';']))
        });
        combines || line.contains("&&") || line.contains("||")
    })
}

/// Swift 의 `var a = true`. 인스턴스를 만들 때 넣는 값이라 줄로 세어진다. static 과 바깥의 것, 매크로가 대신 쓰는 것은 세어지지 않는다.
fn has_set_property(code: &str) -> bool {
    // 다음 줄로 이어지는 선언을 한 줄로 본다.
    let mut joined = String::new();
    for line in code.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let goes_on = joined.ends_with(['=', ':', ',']) || joined.ends_with("@Entry") || line.starts_with(['=', ':']);
        joined.push(if goes_on || joined.is_empty() { ' ' } else { '\n' });
        joined.push_str(line);
    }
    // `#if` 안의 것은 들여 써도 바깥의 값이다. 들여쓰기가 아니라 중괄호로 본다.
    let mut depth = 0_i32;
    joined.split_inclusive(['\n', ';', '{', '}']).any(|part| {
        let in_a_type = depth > 0;
        depth += i32::from(part.ends_with('{')) - i32::from(part.ends_with('}'));
        let words: Vec<&str> = part.split_whitespace().collect();
        in_a_type
            && !part.contains("@Entry")
            && !words.contains(&"static")
            && (words.contains(&"let") || words.contains(&"var"))
            && part.contains('=')
    })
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

/// `@Max(value = 3)` 의 괄호를 뺀 글. 어노테이션의 `=` 가 필드의 것으로 보이지 않는다. 필드의 값에 있는 괄호는 둔다.
fn without_annotation_arguments(code: &str) -> String {
    let (mut out, mut rest) = (String::new(), code);
    while let Some((before, after)) = rest.split_once('@') {
        out.push_str(before);
        let named = after.trim_start_matches(|c: char| c.is_alphanumeric() || c == '_' || c == '.');
        rest = named
            .trim_start()
            .strip_prefix('(')
            .map_or(named, |given| after_close(given, '(', ')'));
    }
    out + rest
}

/// interface 의 필드는 원시 타입과 String 의 상수만 컴파일할 때 값이 된다. 나머지는 클래스를 부를 때 넣는 코드가 있다.
fn is_called_field(statement: &str) -> bool {
    const PLAIN: [&str; 9] = ["int", "long", "short", "byte", "char", "boolean", "float", "double", "String"];
    let Some((declared, value)) = statement.split_once('=') else {
        return false;
    };
    let type_name = declared.split_whitespace().rev().nth(1).unwrap_or("");
    let is_plain = PLAIN.contains(&type_name.trim_start_matches("java.lang.")) && !declared.contains('[');
    // `(1 << 4) - 1` 의 괄호는 부르는 것이 아니다.
    let calls = value.match_indices('(').any(|(at, _)| {
        value
            .get(..at)
            .is_some_and(|before| before.trim_end().ends_with(|c: char| c.is_alphanumeric() || c == '_'))
    });
    // `java.io.File.separator` 는 부를 때 읽는 값이다. 상수는 대문자로 적는다(`Integer.MAX_VALUE`).
    // 대문자인데 부를 때 정해지는 것(`Defaults.PORT`)은 이 파일만 봐서는 상수와 가릴 수 없다. 상수로 본다.
    // JaCoCo 는 부르지 않은 클래스도 실행할 것이 있으면 적으므로, 보고서에 없으면 거의 언제나 상수다.
    let reads = value.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '.').any(|name| {
        let last = name.rsplit_once('.').map(|(_, last)| last);
        name.starts_with(char::is_alphabetic) && last.is_some_and(|last| last.starts_with(char::is_lowercase))
    });
    !is_plain || calls || reads
}

/// `#Preview("a") { ... }` 를 뺀 글. 도구가 보고서에 적지 않는다.
fn without_previews(code: &str) -> String {
    let (mut out, mut rest) = (String::new(), code);
    while let Some((before, after)) = rest.split_once("#Preview") {
        out.push_str(before);
        let after = after.trim_start();
        let after = after
            .strip_prefix('(')
            .map_or(after, |given| after_close(given, '(', ')'))
            .trim_start();
        rest = after.strip_prefix('{').map_or(after, |inside| after_close(inside, '{', '}'));
    }
    out + rest
}

/// 클로저 `|a| b` 의 뒤(`a| b ...`)를 보고, 값 하나(`()`, `(1)`, `-1.5`, `"a"`, `a`, `u8::MAX`)만 돌려주는지 안다. cargo-llvm-cov 는 그런 것을 적지 않는다.
fn gives_one_value(rest: &str) -> bool {
    let is_name = |c: char| c.is_alphanumeric() || c == '_';
    let Some((given, body)) = rest.split_once('|') else { return false };
    let mut depth = 0_i32;
    let end = body.find(|c| {
        depth += i32::from("([{".contains(c)) - i32::from(")]}".contains(c));
        depth < 0 || (depth == 0 && ",;".contains(c))
    });
    let body = body.get(..end.unwrap_or(body.len())).unwrap_or("").trim();
    let inside = body.strip_prefix('(').and_then(|inside| inside.strip_suffix(')'));
    let value = inside.unwrap_or(body).trim();
    let number = value.strip_prefix('-').unwrap_or(value);
    // `1e-6` 은 수 하나이고 `0xe-1` 과 `1usize-1` 은 뺄셈이다. `0..10` 은 범위다.
    let power = number.split_once(['e', 'E']).and_then(|(before, after)| {
        let plain = before.chars().all(|c| c.is_ascii_digit() || c == '.' || c == '_');
        after
            .strip_prefix(['-', '+'])
            .filter(|_| plain)
            .map(|after| format!("{before}e{after}"))
    });
    let number = power.unwrap_or_else(|| number.to_owned());
    let is_number = number.starts_with(|c: char| c.is_ascii_digit())
        && number.chars().all(|c| is_name(c) || c == '.')
        && number.matches('.').count() < 2;
    let is_path = value.chars().all(|c| is_name(c) || c == ':') && (!value.is_empty() || inside.is_some());
    // 글자의 안은 이미 비웠다. `b"a"` 는 `b""` 다.
    let is_text = ["", "b", "r", "br", "c"]
        .iter()
        .any(|kind| value.strip_prefix(kind).is_some_and(|text| text == "\"\"" || text == "''"));
    given.chars().all(|c| is_name(c) || ":, ".contains(c)) && (is_number || is_path || is_text)
}

/// 값의 자리에 온 `|`. 패턴과 비트 연산의 `|` 앞에는 다른 값이 있다.
fn has_closure(code: &str) -> bool {
    code.match_indices('|').any(|(at, _)| {
        let before = code.get(..at).unwrap_or("").trim_end();
        let opens = before.ends_with(['(', ',', '=', '[', '{', ':']) || before.ends_with("move");
        opens && !gives_one_value(code.get(at + 1..).unwrap_or(""))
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
            // cargo-llvm-cov 0.9 는 값 하나만 돌려주는 클로저를 적지 않는다.
            (Lang::Rust, "pub static L: LazyLock<u8> = LazyLock::new(|| 1);\n"),
            (Lang::Rust, "pub static L: LazyLock<&str> = LazyLock::new(|| \"a\");\n"),
            (Lang::Rust, "pub static L: fn(u8) -> u8 = |a: u8| a;\n"),
            (Lang::Rust, "pub static L: fn() -> i8 = || -1;\n"),
            (Lang::Rust, "pub static L: fn() = || ();\n"),
            (Lang::Rust, "pub static L: fn() -> f64 = || 1.5;\n"),
            (Lang::Rust, "pub static L: fn() -> f64 = || 1e-6;\n"),
            (Lang::Rust, "pub static L: fn() -> &'static CStr = || c\"a\";\n"),
            (Lang::Rust, "pub static L: fn() -> f64 = || 1.5E+3f64;\n"),
            (Lang::Swift, "enum T { static let a: KeyPath<A, (String) -> Int> = \\.compute }\n"),
            (Lang::Swift, "enum T { static let a = [\"a\"].sorted(by: \\.count) }\n"),
            (Lang::Swift, "enum T { static let a = [\"a\"].grouped(by: \\String.count) }\n"),
            (Lang::Rust, "pub static L: fn() -> f64 = || -2.5E+6;\n"),
            (Lang::Swift, "protocol P { func assert(_ b: Bool) }\n"),
            (Lang::Swift, "enum T { static let a = \\String.count }\n"),
            (Lang::Swift, "enum T { static let a: KeyPath<String, Int> = \\.count }\n"),
            (Lang::Swift, "enum T { static let a = [\\String.count] }\n"),
            (Lang::Swift, "enum T { static let a = \"ab\"[keyPath: \\.count] }\n"),
            (Lang::Swift, "enum T { static let a = Field(\\String.count) }\n"),
            (Lang::Rust, "pub static L: fn() -> u8 = || (1);\n"),
            (Lang::Rust, "pub static L: fn() -> u8 = || b'a';\n"),
            (Lang::Rust, "pub static L: fn() -> char = || 'a';\n"),
            (Lang::Rust, "pub static L: fn() -> &'static str = || r\"a\";\n"),
            (Lang::Rust, "pub static L: fn() -> u8 = || std::u8::MAX;\n"),
            // SwiftPM 은 미리보기를 적지 않는다.
            (Lang::Swift, "import SwiftUI\n#Preview { Profile() }\n"),
            (
                Lang::Swift,
                "#Preview(\"어두운 화면\", traits: .sizeThatFitsLayout) {\n  Profile { a in a }\n}\n",
            ),
            (
                Lang::Swift,
                "public struct Q { public var a: String??\n  var b: [Int??], c: Int?? }\npublic protocol P {\n  var x: Int { get }\n  var y: Int { get async throws }\n  var z: Int { get nonmutating set }\n  var w: Int { mutating get throws(MyError) }\n  func f(_ a: Int) -> Int\n}\nstruct S { let a: Int }\nextension S: P where A: B {}\nenum E { case a(b: Int) }\n",
            ),
            (Lang::Swift, "extension EnvironmentValues {\n  @Entry var a = Theme()\n}\n"),
            (Lang::Swift, "extension EnvironmentValues {\n  @Entry\n  var a = Theme()\n}\n"),
            (
                Lang::Rust,
                "/// fn x() { }\npub trait P {\n    fn f(\n        &self,\n    ) -> Result<(), E>;\n}\n#[error(\"fn {0} {\")]\npub struct S(fn(u8) -> u8);\n",
            ),
            (
                Lang::Kotlin,
                "interface P {\n    fun f(a: Int): Int\n    val b: Int\n}\n@Uses(A::class)\nannotation class C(val a: Int)\nannotation class D(val a: String = \"\", val b: Array<String> = arrayOf(\"a\"))\nconst val A = 1\n",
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
                "'use client'\nimport type a = require('a')\n/* const a */\nimport { B } from './b';\nexport type C =\n  | '{'\n  | 'b' // don't\nexport interface D<\n  T\n> extends B\n{\n  f: (a: T) => void;\n}\n",
            ),
            (Lang::Python, "\"\"\"설명\"\"\"\n# 설명\n"),
            (Lang::Python, "r\"\"\"설명\"\"\"\n"),
            (Lang::Python, "\"설명\"\n"),
            (Lang::Python, "# 앞의 것\n\n\"\"\"설명\n\n# 제목\"\"\"\n# 뒤의 것\n"),
            (Lang::Python, "\"\"\"설명\"\"\"  # 덧붙임\n"),
            (
                Lang::Java,
                "interface A {\n  @B(c = d(1)) int ALL = (1 << 4) - 1;\n  java.lang.String B = \"b\";\n}\n",
            ),
            (Lang::Kotlin, "fun interface P {\n  fun f(a: Int): Int\n}\n"),
            (Lang::Swift, "enum T {\n  static let a = Color()\n  case b\n}\n"),
            // 도구가 적지 않은 것들이다.
            (
                Lang::Swift,
                "enum T { static let a = [1].map(abs); static let b = String.init(3) }\n",
            ),
            (
                Lang::Swift,
                "enum T { static let a = Font(Color.red, size: -1); static let b = Sort(\\.name) }\n",
            ),
            (
                Lang::Swift,
                "@available(iOS 17, *)\n@objc(a:)\nprotocol P { @objc(b:c:) func f(_ a: Int) }\n",
            ),
            (Lang::Swift, "enum T { static let a = #selector(C.go(_:)) }\n"),
            (Lang::Swift, "enum T { static let a = all.contains(Flags.debug) }\n"),
            (Lang::Swift, "enum T { static let a = all.firstIndex(of: Flags.debug) }\n"),
            (Lang::Swift, "enum T { static let a = rule.assert(1) }\n"),
            (Lang::Swift, "enum T { static let a = [1].reduce(Money.zero, add) }\n"),
            (Lang::Swift, "#if os(iOS) && DEBUG\n  let a = 1\n#else\n  let a = 2\n#endif\n"),
            (Lang::Python, ""),
            (Lang::Rust, "pub const A: u8 = B | C;\n"),
            (Lang::Python, "\"\"\"설명\"\"\"\n...  # 아직 없다\n"),
            (Lang::Python, "\"a \\\"b\\\" c.\"\n"),
            (Lang::Python, "(\n    \"a \"  # b\n    r'c'\n)\n"),
            (Lang::Python, "'a' \"b\"\n"),
            (Lang::Python, "def f() -> None:\n    ...\n\n\nasync def g(): ...  # 뒤\n"),
            (Lang::Python, "def f(\n    a: int,\n) -> None:\n    ...\n"),
            (Lang::Python, "def f():\n    ...\n    return 1\n\n\n@overload\ndef g(): ...\n"),
            (
                Lang::Java,
                "@interface A {\n  String[] value() default {};\n  B[] c() default { @B({1}), @B };\n  int d() default 1;\n}\n",
            ),
            (Lang::Java, "interface A {\n  int PORT = Defaults.PORT;\n}\n"),
            (Lang::TypeScript, "import'./a'\nimport{A}from'./a'\nexport{A}\nexport*from'./b'\n"),
        ];
        for (lang, text) in only_types {
            assert!(!runs(lang, "a", text), "{lang:?} {text}");
        }
    }

    #[test]
    fn a_file_with_a_body_has_something_to_run() {
        let with_code = [
            (Lang::Rust, "pub static L: LazyLock<u8> = LazyLock::new(|| 1 + 1);\n"),
            (Lang::Rust, "pub static L: LazyLock<String> = LazyLock::new(|| String::new());\n"),
            (Lang::Rust, "pub static L: LazyLock<Vec<u8>> = LazyLock::new(|| vec![1]);\n"),
            (Lang::Rust, "pub static L: LazyLock<u8> = LazyLock::new(|| { 1 });\n"),
            (Lang::Rust, "pub static L: fn(&(u8, u8)) -> u8 = |a| a.0;\n"),
            (Lang::Rust, "pub static L: fn() -> Range<u8> = || 0..10;\n"),
            (Lang::Rust, "pub static L: fn() -> RangeFrom<u8> = || 0..;\n"),
            (Lang::Rust, "pub static L: fn() -> u8 = || 0xe-1;\n"),
            (Lang::Swift, "enum T { static let a: Void = Swift.precondition(1 < 2) }\n"),
            (
                Lang::Swift,
                "enum T { static let a = Dictionary(grouping: [\"a\"], by: \\String.count) }\n",
            ),
            (Lang::Swift, "enum T { static let a = [\"a\"].prefix(while: (\\.isEmpty)) }\n"),
            (Lang::Swift, "enum T { static let a: (String) -> Int = \\String.count }\n"),
            (Lang::Swift, "enum T { static let a: (String) -> Int = (\\.count) }\n"),
            (Lang::Swift, "enum T { static let a: [(String) -> Int] = [\\.count] }\n"),
            (Lang::Swift, "enum T { static let a = \\String.count as (String) -> Int }\n"),
            (Lang::Rust, "pub static L: fn() -> usize = || 1usize+1;\n"),
            (Lang::Rust, "pub static L: fn() -> isize = || 1isize-1;\n"),
            (Lang::Rust, "pub static L: fn() -> (u8, u8) = || (1, 2);\n"),
            (Lang::Rust, "pub static L: fn() -> Option<u8> = || Some(1);\n"),
            (Lang::Rust, "pub static L: fn() -> &'static u8 = || &1;\n"),
            (Lang::Rust, "pub static L: fn(u8) -> (u8, u8) = |a| (a, 1);\n"),
            (Lang::Rust, "pub static L: fn(&u8) -> u8 = |a| *a;\n"),
            (
                Lang::Rust,
                "pub static A: fn() -> u8 = || 1;\npub static B: fn(u8) -> u8 = |a| a + 1;\n",
            ),
            (Lang::Swift, "#Preview { Profile() }\nstruct A { func f() { run() } }\n"),
            (Lang::Swift, "struct V: View {\n  var body: some View {\n    Text(\"a\")\n  }\n}\n"),
            (Lang::Swift, "func f()\n{\n}\n"),
            (Lang::Swift, "class A {\n  class func f() {}\n}\n"),
            (Lang::Swift, "public let makeID: () -> Int = { return Int.random(in: 1...100) }\n"),
            (Lang::Swift, "struct S {\n  let a = load()\n}\n"),
            (Lang::Swift, "struct S { let a = Int.random(in: 1...9) }\n"),
            (Lang::Rust, "impl A {\n    fn f(&self)\n    where\n        A: B,\n    {\n    }\n}\n"),
            (Lang::Rust, "static A: LazyLock<u8> = LazyLock::new(|| f());\n"),
            (Lang::Rust, "pub static A: fn(i32) -> i32 = |x| x * 2;\n"),
            (Lang::Kotlin, "fun f(a: Int) = a\n"),
            (Lang::Kotlin, "class A : B(System.nanoTime())\n"),
            (Lang::Kotlin, "data class S(val a: Int)\n"),
            (Lang::Java, "class A {\n  private final long time =\n      System.nanoTime();\n}\n"),
            (Lang::Java, "public interface A {\n  @Deprecated long T =\n      now();\n}\n"),
            (Lang::Java, "public record C(int a) {}\n"),
            (Lang::Swift, "struct Flag {\n  var enabled = true\n}\n"),
            (Lang::Swift, "struct Flag {\n  var enabled\n    = true\n}\n"),
            (Lang::Swift, "struct Flag { static let a = 1; var b = 2 }\n"),
            (Lang::Swift, "enum T {\n  static let a =\n    b ?? 1\n}\n"),
            (Lang::Swift, "enum T {\n  static let a = b??1\n}\n"),
            (Lang::Swift, "let a = b || c\n"),
            // 진짜 swift test --enable-code-coverage 가 줄을 적은 것들이다.
            (Lang::Swift, "enum T {\n  static let a = [1, 2].map(String.init)\n}\n"),
            (Lang::Swift, "enum T { static let a = [1].map(String.init(_:)) }\n"),
            (Lang::Swift, "enum T { static let a: (Int) -> String = String.init }\n"),
            (Lang::Swift, "enum T { static let a = [\"a\"].map(\\.count) }\n"),
            (Lang::Swift, "enum T { static let a = [\"a\"].map(\\String.count) }\n"),
            (Lang::Swift, "enum T { static let a = [\"a\"].last(where: \\.isEmpty) }\n"),
            (Lang::Swift, "enum T { static let a = [\"a\"].firstIndex(where: \\.isEmpty) }\n"),
            (Lang::Swift, "enum T { static let a = [\"a\"].drop(while: \\.isEmpty) }\n"),
            (Lang::Swift, "enum T { static let a = [\"a\"].prefix(while: \\.isEmpty) }\n"),
            (Lang::Swift, "enum T { static let a = [\"a\"].lastIndex(where: \\.isEmpty) }\n"),
            (
                Lang::Swift,
                "enum T { static let a = \"a b\".split(whereSeparator: \\.isWhitespace) }\n",
            ),
            (Lang::Swift, "enum T { static let a: () = assert(1 < 2) }\n"),
            (Lang::Swift, "enum T { static let a: () = precondition(1 < 2, \"b\") }\n"),
            (Lang::Swift, "enum T { static let a = [3, 1].sorted(by: >) }\n"),
            (Lang::Swift, "enum T { static let a = [3, 1].reduce(0, +) }\n"),
            (Lang::Swift, "enum T { static let a = [1].map(Rule.apply) }\n"),
            (Lang::Swift, "enum T { static let a = [1].contains(where: Rule.fits) }\n"),
            (Lang::Swift, "enum T { static let a = [1].last(where: Rule.fits) }\n"),
            (Lang::Swift, "enum T { static let a = [1].firstIndex(where: Rule.fits) }\n"),
            (Lang::Swift, "enum T { static let a = [1].lastIndex(where: Rule.fits) }\n"),
            (Lang::Swift, "enum T { static let a = [1].drop(while: Rule.fits) }\n"),
            (Lang::Swift, "enum T { static let a = [1].prefix(while: Rule.fits) }\n"),
            (Lang::Swift, "enum T { static let a = [1].split(whereSeparator: Rule.fits) }\n"),
            (Lang::Swift, "enum T { static let a = [1].min(by: Rule.before) }\n"),
            (Lang::Swift, "enum T { static let a = [1].reduce(0, Rule.add) }\n"),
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
            (
                Lang::TypeScript,
                "import { parse } from 'node:path'\nexport default parse\n('a/b')\n",
            ),
            (Lang::TypeScript, "import path = require('node:path')\nexport { path }\n"),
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
            (Lang::Java, "interface A {\n  Charset CHARSET = StandardCharsets.UTF_8;\n}\n"),
            (Lang::Java, "interface A {\n  int NOW = now ();\n}\n"),
            (
                Lang::Java,
                "interface A {\n  @Max(value = 3) boolean B = (System.getenv(\"B\") != null);\n}\n",
            ),
            (Lang::Java, "interface A {\n  String SEP = java.io.File.separator;\n}\n"),
            (Lang::Python, "\"\"\"설명\"\"\"\nx = 1\n"),
            (Lang::Python, "...\nx = 1\n"),
            (Lang::Python, "def f(): ...\nx = 1\n"),
            (Lang::Python, "def f():\n    ...\n\nx = 1\n"),
            (Lang::Python, "@g\nclass A: ...\n"),
            (Lang::Python, "class A:\n    def f(self): ...\n"),
            (Lang::Python, "def f():\n    return 1\n"),
            (Lang::Kotlin, "annotation class A(val a: Int = 1)\nval b: Int = f()\n"),
            (Lang::Java, "interface A {\n  default int b() { return 1; }\n}\n"),
            (Lang::Python, "(\"a\"\n \"b\").upper()\n"),
            (Lang::Python, "(\"a\", f())\n"),
            (Lang::Python, "run()\n"),
            (Lang::Python, "\"a\".join(load())\n"),
        ];
        for (lang, text) in with_code {
            assert!(runs(lang, "a", text), "{lang:?} {text}");
        }
        assert!(runs(Lang::Swift, "src/app/main.swift", "let id = UUID()\n"));
    }

    #[test]
    fn what_the_script_tools_do_not_write_down_is_known() {
        for text in [
            "export default load()\n",
            "export default new Store()\n",
            "export default (await load())\n",
            "export default Promise.resolve<number>(3)\n",
            "export default Date.now?.()\n",
            "export default `${Date.now()}`\n",
            "export default { a: load() }\n",
            "export default class extends mix<A>('a') {}\n",
            "export default\n  new Error('a')\n",
            "const a = 1\nexport default\n  load()\n",
            "export class A\n  extends Object.getPrototypeOf(B) {}\n",
            "export class A extends mix<() => B>('a') {}\n",
            "import x from './x'\nexport default x < 1 ? 1 : load()\n",
            "export default x\n  .load()\n",
            "export default css`padding: 12px;`\n",
            "export default css\n`padding: 12px;`\n",
            "export default\ncss\n`padding: 12px;`\n",
            "export default\tcss\n`padding: 12px;`\n",
            "export default css `padding: 12px;`\n",
            "export  default css\n`padding: 12px;`\n",
            "export  default load()\n",
            "export default styled.div\n`padding: 12px;`\n",
            "export default { url: window.location.origin + '/api' }\n",
            "export default process?.env\n",
            "export default functions.one()\n",
            "export default { a: new Map }\n",
            "const a = { b: 1 }\nexport class A extends mix() {}\n",
            "export default <button>Submit</button>\n",
            "export default (\n  <>\n    a\n  </>\n)\n",
            "export default <button>\n  Submit\n</button>\n",
            "export default { a: <Icon /> }\n",
            "export default <>404</>\n",
            "export default <>{'Loading'}</>\n",
            "export default { a: <></> }\n",
            "export class A extends(Object.getPrototypeOf(B)) {}\n",
            "export default window[\"location\"]\n",
            "export default (window as any).location\n",
            "export default (a as B) || load()\n",
            "export default /a/.exec(b)\n",
            "export default a / load() / 2\n",
            "export default typeof window !== 'undefined'\n",
            "import { rows } from './x'\nexport default [...rows]\n",
            "export class A extends B<{ a: string }>() {}\n",
            "export default class A extends b[key] implements C {}\n",
            "import { async } from './x'\nexport default async()\n",
            "export default x as number + Math.random()\n",
            "export default x as number - f()\n",
            "export default x as A<B> > f()\n",
            "export default x as A in f()\n",
            "import x from './x'\nexport default x < 1\n",
            "export default { a: !x }\n",
            "export default 'a' in b\n",
            "export default (a) + 1\n",
            "export default a as B || load()\n",
            "export default { a: 1 as B.C, b: load() }\n",
            "import { mix } from './a'\nexport class A extends mix(\"a\") {}\n",
            "import { mix } from './a'\nexport class A extends mix!() {}\n",
            "export default window [\"location\"]\n",
            "export default rows![0]\n",
            "export default (a) [b]\n",
        ] {
            assert!(runs_unseen("a.tsx", text), "{text}");
        }
        for text in [
            "export default { a: 'load()' } as const\n",
            "export default class A extends B<C> {}\n",
            "export default class A extends B<(a: C) => void> {}\n",
            "export class A extends B<new () => Error> {}\n",
            "export class A\n  extends B<C<new () => D>, E>\n{}\n",
            "export { default } from './a'\n",
            "export default `a()`\n",
            "export default { new: 'a', await: 'b', rate: 1.5, rest } as const\n",
            "export default -1 as -1 | 1\n",
            "export default { a: 1 } satisfies Config.Options\n",
            "export default [] as Models.Item[]\n",
            "export default null as Models.Item | null\n",
            "export default { a: [] as Models.Item[], b: null as (() => void) | null } as Models.State<string>\n",
            "export default { a: 1 } as const satisfies Models.State\n",
            "export default <number>123\n",
            "export default { a: <A.B>{}, b: -1, c: x, 'd-e': [true, null] }\n",
            "export default 60 * 60 * 24\n",
            "export default { a: [1, [2]], b : [x] }\n",
            "import x from './x'\nexport default x!\n",
            "export default /^foo(bar|baz)$/i\n",
            "export default { a: /[/(]a.b\\/c()/g, b: 4 / 2 }\n",
            "export class A extends React.Component {}\n",
            "import x from './x'\nexport default x\n",
            "export default function (a = 1) {}\n",
            "export default interface A { f(): void }\n",
        ] {
            assert!(!runs_unseen("a.ts", text), "{text}");
        }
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
