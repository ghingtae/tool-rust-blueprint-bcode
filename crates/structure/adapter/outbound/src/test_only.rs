//! Rust 소스 안에서 테스트에만 들어가는 것을 찾는다. 글의 모양으로 짐작하면 `});` 로 끝나는 선언이나 겹친 모듈에서 제품 코드까지 빼게 되어, 구문 트리로 읽는다.

use std::ops::RangeInclusive;

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use quote::ToTokens;
use structure_application::port::{Module, ModuleFile};
use syn::ext::IdentExt;
use syn::parse::{ParseStream, Parser};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{Attribute, Expr, ExprLit, Lit, Meta, Token};

/// 테스트에만 들어가는 줄과, 부르는 다른 파일.
#[derive(Default)]
pub(crate) struct Tests {
    pub(crate) lines: Vec<RangeInclusive<u64>>,
    pub(crate) modules: Vec<Module>,
}

/// `within_tests` 면 테스트에서만 부르는 파일이라, 부르는 것이 모두 테스트다.
pub(crate) fn read(text: &str, within_tests: bool) -> Result<Tests, String> {
    let file = match syn::parse_file(text) {
        Ok(file) => file,
        // `include!("rates.rs")` 로 읽는 파일은 값 하나일 수 있다. 테스트를 적을 자리가 없다.
        Err(_) if syn::parse_str::<Expr>(text).is_ok() => return Ok(Tests::default()),
        Err(e) => return Err(format!("{}번째 줄의 Rust 구문을 읽지 못했다: {e}", e.span().start().line)),
    };
    let mut finder = Finder {
        in_test: within_tests,
        ..Finder::default()
    };
    if file.attrs.iter().any(only_in_tests) {
        finder.found.lines.push(1..=u64::MAX);
        finder.in_test = true;
    }
    finder.visit_file(&file);
    Ok(finder.found)
}

#[derive(Default)]
struct Finder {
    found: Tests,
    in_test: bool,
    /// 지금 읽는 것을 감싼 모듈의 폴더(`mod a { mod b { ... } }` 면 a, b).
    folders: Vec<String>,
}

impl Finder {
    /// 테스트에만 붙는 표시가 있으면 줄을 적고, 그 안을 읽는 동안 테스트로 본다.
    fn within(&mut self, attributes: &[Attribute], node: &impl ToTokens, walk: impl FnOnce(&mut Self)) {
        let before = self.in_test;
        if !before && attributes.iter().any(only_in_tests) {
            let span = node.span();
            let line = |number: usize| u64::try_from(number).unwrap_or(u64::MAX);
            self.found.lines.push(line(span.start().line)..=line(span.end().line));
            self.in_test = true;
        }
        walk(self);
        self.in_test = before;
    }
}

impl<'ast> Visit<'ast> for Finder {
    fn visit_item(&mut self, item: &'ast syn::Item) {
        // `mod a { #![cfg(test)] }` 의 표시는 안에 있다.
        let attributes = match item {
            syn::Item::Mod(module) => module.attrs.clone(),
            _ => outer(item),
        };
        self.within(&attributes, item, |finder| visit::visit_item(finder, item));
    }

    fn visit_impl_item(&mut self, item: &'ast syn::ImplItem) {
        self.within(&outer(item), item, |finder| visit::visit_impl_item(finder, item));
    }

    fn visit_trait_item(&mut self, item: &'ast syn::TraitItem) {
        self.within(&outer(item), item, |finder| visit::visit_trait_item(finder, item));
    }

    fn visit_stmt(&mut self, statement: &'ast syn::Stmt) {
        self.within(&outer(statement), statement, |finder| visit::visit_stmt(finder, statement));
    }

    fn visit_arm(&mut self, arm: &'ast syn::Arm) {
        self.within(&arm.attrs, arm, |finder| visit::visit_arm(finder, arm));
    }

    fn visit_field_value(&mut self, field: &'ast syn::FieldValue) {
        self.within(&field.attrs, field, |finder| visit::visit_field_value(finder, field));
    }

    fn visit_macro(&mut self, called: &'ast syn::Macro) {
        // `quote!` 의 글은 만들어 낼 코드라 여기서 도는 테스트가 아니다.
        let quotes = called
            .path
            .segments
            .last()
            .is_some_and(|name| name.ident.to_string().contains("quote"));
        if !self.in_test && !quotes {
            tests_in(called.tokens.clone(), &mut self.found.lines);
        }
        visit::visit_macro(self, called);
    }

    fn visit_item_mod(&mut self, module: &'ast syn::ItemMod) {
        let told = module.attrs.iter().find_map(path);
        let name = || module.ident.unraw().to_string();
        if module.content.is_some() {
            self.folders.push(told.unwrap_or_else(name));
            visit::visit_item_mod(self, module);
            self.folders.pop();
        } else {
            let folder: String = self.folders.iter().map(|name| format!("{name}/")).collect();
            let at = |path: String| match folder.is_empty() {
                true => ModuleFile::At(path),
                false => ModuleFile::Inside(format!("{folder}{path}")),
            };
            // `#[cfg_attr(test, path = "fake.rs")] mod store;` 는 테스트에서 fake.rs, 제품에서 store.rs 를 부른다.
            for (path, only_test) in module.attrs.iter().filter_map(path_when) {
                self.found.modules.push(Module {
                    file: at(path),
                    only_in_tests: self.in_test || only_test,
                });
            }
            // `#[path = "fake.rs"] mod store;` 의 파일은 store.rs 가 아니다.
            let file = told.map_or_else(|| ModuleFile::Named(format!("{folder}{}", name())), at);
            self.found.modules.push(Module {
                file,
                only_in_tests: self.in_test,
            });
        }
    }
}

/// `macro_rules!` 와 `proptest!` 처럼 매크로에 적은 글 안의 테스트. 구문 트리가 아니라, 표시부터 `}` 나 `;` 까지를 테스트로 본다.
fn tests_in(tokens: TokenStream, lines: &mut Vec<RangeInclusive<u64>>) {
    let line = |number: usize| u64::try_from(number).unwrap_or(u64::MAX);
    // 테스트의 표시가 시작한 줄과, 지금까지 읽은 줄.
    let mut open: Option<(u64, u64)> = None;
    let mut tokens = tokens.into_iter().peekable();
    while let Some(token) = tokens.next() {
        let end = line(token.span().end().line);
        if let (TokenTree::Punct(mark), Some(TokenTree::Group(told))) = (&token, tokens.peek())
            && mark.as_char() == '#'
            && told.delimiter() == Delimiter::Bracket
        {
            let start = line(token.span().start().line);
            let end = line(told.span().end().line);
            let written = [token.clone(), TokenTree::Group(told.clone())].into_iter().collect();
            let is_test = Attribute::parse_outer
                .parse2(written)
                .is_ok_and(|told| told.iter().any(only_in_tests));
            tokens.next();
            open = match open {
                Some((start, _)) => Some((start, end)),
                None => is_test.then_some((start, end)),
            };
            continue;
        }
        match (&mut open, token) {
            (Some((start, _)), TokenTree::Group(body)) if body.delimiter() == Delimiter::Brace => {
                lines.push(*start..=end);
                open = None;
            }
            (Some((start, _)), TokenTree::Punct(mark)) if mark.as_char() == ';' => {
                lines.push(*start..=end);
                open = None;
            }
            (Some((_, last)), _) => *last = end,
            (None, TokenTree::Group(inside)) => tests_in(inside.stream(), lines),
            (None, _) => {}
        }
    }
    // `#[test] fn $name() $body` 는 닫는 것 없이 끝난다.
    if let Some((start, end)) = open {
        lines.push(start..=end);
    }
}

/// 앞에 붙은 표시. 종류마다 다른 곳에 있어 글자에서 읽는다.
fn outer(node: &impl ToTokens) -> Vec<Attribute> {
    let first = |input: ParseStream| {
        let attributes = Attribute::parse_outer(input)?;
        input.parse::<TokenStream>()?;
        Ok(attributes)
    };
    first.parse2(node.to_token_stream()).unwrap_or_default()
}

fn path(attribute: &Attribute) -> Option<String> {
    path_in(&attribute.meta)
}

/// `cfg_attr(조건, path = "...")` 의 파일과, 그 조건이 테스트에서만 참인가.
fn path_when(attribute: &Attribute) -> Option<(String, bool)> {
    if !attribute.path().is_ident("cfg_attr") {
        return None;
    }
    let parts = attribute.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated).ok()?;
    let mut parts = parts.iter();
    let when = parts.next()?;
    Some((parts.find_map(path_in)?, needs_test(when)))
}

fn path_in(meta: &Meta) -> Option<String> {
    match meta {
        Meta::NameValue(told) if told.path.is_ident("path") => match &told.value {
            Expr::Lit(ExprLit { lit: Lit::Str(path), .. }) => Some(path.value()),
            _ => None,
        },
        _ => None,
    }
}

/// `#[cfg(test)]` 와 `#[test]`. `#[tokio::test]` 처럼 도구마다 이름이 있다.
fn only_in_tests(attribute: &Attribute) -> bool {
    if attribute.path().is_ident("cfg") {
        return attribute.parse_args::<Meta>().is_ok_and(|when| needs_test(&when));
    }
    let name = attribute.path().segments.last().map(|segment| segment.ident.to_string());
    name.is_some_and(|name| ["test", "rstest", "test_case"].contains(&name.as_str()))
}

/// 이 조건이 참이면 언제나 테스트인가. `all(unix, test)` 는 그렇고, `any(unix, test)` 는 제품에도 들어간다.
fn needs_test(when: &Meta) -> bool {
    let Meta::List(list) = when else {
        return matches!(when, Meta::Path(path) if path.is_ident("test"));
    };
    let Ok(parts) = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated) else {
        return false;
    };
    if list.path.is_ident("all") {
        parts.iter().any(needs_test)
    } else {
        list.path.is_ident("any") && !parts.is_empty() && parts.iter().all(needs_test)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<RangeInclusive<u64>> {
        read(text, false).unwrap_or_else(|why| panic!("{why}\n{text}")).lines
    }

    fn modules(text: &str) -> Vec<ModuleFile> {
        let found = read(text, false).unwrap_or_else(|why| panic!("{why}\n{text}")).modules;
        found
            .into_iter()
            .filter(|module| module.only_in_tests)
            .map(|module| module.file)
            .collect()
    }

    #[test]
    fn tests_written_beside_the_code_are_found_by_line() {
        let text = "fn a() {}\n#[cfg(test)]\nuse x;\nfn b() {}\nimpl A {\n    #[cfg(test)]\n    fn c() {\n        if x {\n        }\n    }\n    fn d() {}\n}\n#[cfg(test)]\n#[allow(x)]\nmod tests {\n    fn e() {}\n}\nfn f() {}\n";
        assert_eq!(vec![2..=3, 6..=10, 13..=17], lines(text));
        let text = "#[cfg(test)]\nmod tests; // 설명\nfn a() {\n}\n#[test]\nfn b() {\n} // b\n#[tokio::test(flavor = \"x\")]\nasync fn c() {\n}\nfn d() {}\n#[cfg(not(test))]\nfn e() {}\n";
        assert_eq!(vec![1..=2, 5..=7, 8..=10], lines(text));
        assert_eq!(vec![ModuleFile::Named("tests".to_owned())], modules(text));
        let text = "#[cfg(all(unix, test))]\nmod a {\n}\n#[cfg(any(test, unix))]\nmod b {\n}\n#[cfg(feature = \"test\")]\nmod c {\n}\n";
        assert_eq!(vec![1..=3], lines(text));
        let text = "#[cfg(test)]\nuse std::{\n    a,\n};\nfn b() {\n}\n#[cfg(all(test, not(windows)))]\nmod c {\n}\n#[cfg(not(test))]\nfn d() {\n}\n#[cfg(all(unix, any(test, windows)))]\nfn e() {\n}\n";
        assert_eq!(vec![1..=4, 7..=9], lines(text));
        let text = "#[cfg(all(\n    test,\n    any(unix, windows),\n))]\nmod a {\n}\n#[cfg(any(\n    test,\n    unix,\n))]\nfn b() {\n}\n#[allow(\n    x,\n)]\nfn c() {\n}\n";
        assert_eq!(vec![1..=6], lines(text));
    }

    #[test]
    fn tests_that_a_macro_writes_are_found() {
        for (text, found) in [
            (
                "macro_rules! check {\n    ($name:ident) => {\n        #[test]\n        #[ignore]\n        fn $name() {\n            a();\n        }\n        fn b() {}\n    };\n}\n",
                Some((3, 7)),
            ),
            (
                "proptest! {\n    #[test]\n    fn a(x in 0..3) {\n    }\n}\nfn b() {\n    quote! {\n        #[test]\n        fn c() {}\n    }\n}\n",
                Some((2, 4)),
            ),
            (
                "macro_rules! check {\n    ($body:block) => {\n        #[test]\n        fn a() $body\n    };\n}\n",
                Some((3, 4)),
            ),
            (
                "macro_rules! make {\n    ($a:ident) => {\n        #[inline]\n        fn $a() {}\n    };\n}\n",
                None,
            ),
            (
                "#[cfg(test)]\nmacro_rules! check {\n    () => {\n        #[test]\n        fn a() {}\n    };\n}\n",
                Some((1, 7)),
            ),
            // 파일 전체가 매크로 하나여도 읽는다.
            ("group! {\n    fn a() {}\n    #[test]\n    fn b() {}\n}\n", Some((3, 4))),
        ] {
            let found: Vec<_> = found.into_iter().map(|(start, end)| start..=end).collect();
            assert_eq!(found, lines(text), "{text}");
        }
    }

    #[test]
    fn a_brace_in_a_string_does_not_end_the_tests() {
        for inside in [
            "    let a = r#\"\n{\n  \"b\": 1\n}\n\"#;",
            "    let a = \"\n{\n\\\"\n}\n\";",
            "    /*\n{\n\n}\n */",
            "    let a = br##\"\n\"#\n{\n}\n\"##;",
            "    let a = ['\"', '{', '\\''];\n    let b: &'static str = \"\n}\n\";\n",
        ] {
            let text = format!("#[cfg(test)]\nmod tests {{\n    fn a() {{\n{inside}\n    }}\n}}\nfn b() {{}}\n");
            let last = u64::try_from(text.lines().count()).unwrap() - 1;
            assert_eq!(vec![1..=last], lines(&text), "{text}");
        }
    }

    #[test]
    fn a_file_that_is_all_test_and_the_files_it_names_are_found() {
        let all = 1..=u64::MAX;
        for text in [
            "//! 설명\n#![cfg(test)]\nmod inner;\nfn a() {}\n",
            "#![cfg(all(\n    test,\n    unix,\n))]\nmod inner;\n",
        ] {
            assert_eq!(vec![all.clone()], lines(text));
            assert_eq!(vec![ModuleFile::Named("inner".to_owned())], modules(text));
        }
        assert!(lines("#![cfg(unix)]\nfn a() {}\n// #![cfg(test)]\n").is_empty());
        let text = "#[cfg(test)]\n#[path = \"fake.rs\"]\nmod store;\n#[cfg(not(test))]\nmod store;\n";
        assert_eq!(vec![ModuleFile::At("fake.rs".to_owned())], modules(text));
        let text = "#[cfg(test)]\nmod checks {\n    mod fixture;\n    mod deep {\n        pub mod more;\n    }\n    #[path = \"b.rs\"]\n    mod a;\n    fn f() {}\n}\nmod product;\n";
        let mut named = Vec::from(["checks/fixture", "checks/deep/more"].map(|name| ModuleFile::Named(name.to_owned())));
        named.push(ModuleFile::Inside("checks/b.rs".to_owned()));
        assert_eq!(named, modules(text));
        let text = "#[path = \"fake.rs\"]\n#[cfg(test)]\nmod store;\n";
        assert_eq!(vec![ModuleFile::At("fake.rs".to_owned())], modules(text));
    }

    #[test]
    fn code_after_a_test_value_is_not_a_test() {
        let text = "#[cfg(test)]\nstatic A: LazyLock<u8> = LazyLock::new(|| {\n    1\n});\npub fn b() {\n}\n";
        assert_eq!(vec![1..=4], lines(text));
        let text = "fn a() -> A {\n    #[cfg(test)]\n    let b = {\n        1\n    };\n    match b {\n        #[cfg(test)]\n        1 => {}\n        _ => {}\n    }\n    A {\n        #[cfg(test)]\n        c: 1,\n        d: 2,\n    }\n}\n";
        assert_eq!(vec![2..=5, 7..=8, 12..=13], lines(text));
    }

    #[test]
    fn a_file_swapped_in_for_tests_is_not_the_product() {
        let text = "#[cfg_attr(test, path = \"fake.rs\")]\npub mod store;\n";
        let found = read(text, false).unwrap().modules;
        let expected = [
            (ModuleFile::At("fake.rs".to_owned()), true),
            (ModuleFile::Named("store".to_owned()), false),
        ];
        assert_eq!(
            Vec::from(expected),
            found.into_iter().map(|m| (m.file, m.only_in_tests)).collect::<Vec<_>>()
        );
        assert!(modules("#[cfg_attr(unix, path = \"unix.rs\")]\npub mod store;\n").is_empty());
        assert!(modules("#[cfg_attr(test, allow(dead_code))]\npub mod store;\n").is_empty());
    }

    #[test]
    fn a_test_module_inside_a_product_module_keeps_its_folder() {
        let text = "mod foo {\n    #[cfg(test)]\n    mod support;\n    mod product;\n}\npub mod support;\nmod r#type {\n    #![cfg(test)]\n    mod inner;\n}\n";
        let named = ["foo/support", "type/inner"].map(|name| ModuleFile::Named(name.to_owned()));
        assert_eq!(Vec::from(named), modules(text));
    }

    #[test]
    fn broken_code_is_not_read_as_code_without_tests() {
        assert!(lines("// 요율\n[10, 20, 30]\n").is_empty());
        let why = read("fn a() {}\nfn b( {}\n", false).err().unwrap();
        assert!(why.starts_with("2번째 줄"), "{why}");
    }
}
