//! 테스트가 코드의 줄을 얼마나 덮었는가. 전체와 자리(계층)마다 기준과 견준다. 전체만 보면 잘 덮인 안쪽이 빈 화면을 가린다.

use core_types::{Lang, Pattern};

use crate::place::{Layer, Place};

/// 기준을 적지 않은 레포의 기준.
const DEFAULT_MINIMUM: Percent = Percent(800);

/// 비율. 0.1% 를 하나로 센다. 소수를 그대로 견주면 80.0 과 79.99999 가 갈린다.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Percent(u16);

impl Percent {
    pub fn new(value: f64) -> Option<Self> {
        let tenths = (value * 10.0).round();
        // 범위를 확인한 뒤라 잘리지 않는다.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        (0.0..=1000.0).contains(&tenths).then_some(Self(tenths as u16))
    }

    pub const fn tenths(self) -> u16 {
        self.0
    }
}

impl std::fmt::Display for Percent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}", self.0 / 10, self.0 % 10)
    }
}

/// 실행할 수 있는 줄과 그 가운데 테스트가 지나간 줄.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Lines {
    pub covered: u64,
    pub total: u64,
}

impl Lines {
    pub fn plus(self, other: Self) -> Self {
        Self {
            covered: self.covered.saturating_add(other.covered),
            total: self.total.saturating_add(other.total),
        }
    }

    pub const fn missed(self) -> u64 {
        self.total.saturating_sub(self.covered)
    }

    /// 내림한 비율. 올려 적으면 바닥으로 적은 값에 지금 코드가 닿지 못한다. 줄이 없으면 모자란 것도 없다.
    pub fn percent(self) -> Percent {
        let tenths = self.covered.saturating_mul(1000).checked_div(self.total).unwrap_or(1000);
        Percent(u16::try_from(tenths).unwrap_or(1000).min(1000))
    }
}

/// 비율을 따로 보는 묶음.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Total,
    Layer(Layer),
    Core,
    SharedUi,
    App,
}

impl Group {
    pub const ALL: [Self; 9] = [
        Self::Total,
        Self::Layer(Layer::Domain),
        Self::Layer(Layer::Application),
        Self::Layer(Layer::Inbound),
        Self::Layer(Layer::Outbound),
        Self::Layer(Layer::Infrastructure),
        Self::Core,
        Self::SharedUi,
        Self::App,
    ];

    /// 설정 파일에 적는 이름.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Total => "total",
            Self::Layer(layer) => layer.name(),
            Self::Core => "core",
            Self::SharedUi => "shared_ui",
            Self::App => "app",
        }
    }

    /// 사람에게 보이는 이름.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Total => "전체",
            Self::Layer(Layer::Domain) => "업무 규칙(domain)",
            Self::Layer(Layer::Application) => "유스케이스(application)",
            Self::Layer(Layer::Inbound) => "화면과 API(adapter/inbound)",
            Self::Layer(Layer::Outbound) => "외부 연결(adapter/outbound)",
            Self::Layer(Layer::Infrastructure) => "조립(infrastructure)",
            Self::Core => "공통(core)",
            Self::SharedUi => "공용 화면 부품(shared/ui)",
            Self::App => "앱 시작(app)",
        }
    }

    pub const fn of(place: &Place) -> Option<Self> {
        match place {
            Place::App => Some(Self::App),
            Place::Core | Place::CorePlatform => Some(Self::Core),
            Place::SharedUi => Some(Self::SharedUi),
            Place::Context { layer: Some(layer), .. } => Some(Self::Layer(*layer)),
            Place::Context { layer: None, .. } => None,
        }
    }
}

/// `.githooks/coverage.toml` 에서 글자 그대로 읽은 것.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RawCoverageRule {
    pub keys: Vec<String>,
    /// 바깥의 `None` 은 적지 않은 것, 안쪽의 `None` 은 숫자가 아닌 것이다.
    pub minimum: Option<Option<f64>>,
    /// `None` 은 문자열 배열이 아닌 값이 적혀 있었다는 뜻이다.
    pub exclude: Option<Vec<String>>,
    pub floor: Vec<(String, Option<f64>)>,
}

/// 지켜야 할 비율.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoverageRule {
    minimum: Percent,
    exclude: Vec<Pattern>,
    floor: Vec<(Group, Percent)>,
}

impl Default for CoverageRule {
    fn default() -> Self {
        Self {
            minimum: DEFAULT_MINIMUM,
            exclude: Vec::new(),
            floor: Vec::new(),
        }
    }
}

impl CoverageRule {
    pub fn has_floor(&self, group: Group) -> bool {
        self.floor.iter().any(|(at, _)| *at == group)
    }

    /// 실패하면 무엇이 틀렸는지 적은 문장이다. 모르는 이름을 넘기면 바닥을 적은 줄이 조용히 쓰이지 않는다.
    pub fn declare(raw: &RawCoverageRule) -> Result<Self, String> {
        if let Some(unknown) = raw.keys.iter().find(|key| !["minimum", "exclude", "floor"].contains(&key.as_str())) {
            return Err(format!("알 수 없는 키가 있다: {unknown}"));
        }
        let percent = |name: &str, value: Option<f64>| {
            value
                .and_then(Percent::new)
                .ok_or_else(|| format!("{name} 은 0 부터 100 까지의 숫자다"))
        };
        let minimum = raw.minimum.map_or(Ok(DEFAULT_MINIMUM), |value| percent("minimum", value))?;
        let exclude = raw.exclude.as_ref().ok_or("exclude 는 문자열 배열이다")?;
        let mut floor = Vec::new();
        for (key, value) in &raw.floor {
            let group = Group::ALL.into_iter().find(|group| group.key() == key).ok_or_else(|| {
                let known: Vec<&str> = Group::ALL.iter().map(|group| group.key()).collect();
                format!("[floor] 의 이름은 {} 중 하나다: {key}", known.join(", "))
            })?;
            floor.push((group, percent(key, *value)?));
        }
        Ok(Self {
            minimum,
            exclude: exclude.iter().map(|text| Pattern::new(text)).collect(),
            floor,
        })
    }

    pub fn excludes(&self, path: &str) -> bool {
        self.exclude.iter().any(|pattern| pattern.matches(path))
    }

    /// 이 묶음이 넘어야 할 비율. 켤 때 기준보다 낮았던 묶음은 그때의 비율이다.
    pub fn needed(&self, group: Group) -> Percent {
        let floor = self.floor.iter().find(|(at, _)| *at == group).map(|(_, floor)| *floor);
        floor.map_or(self.minimum, |floor| floor.min(self.minimum))
    }
}

/// 잰 파일 하나.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeasuredFile {
    /// 설정 폴더 기준 경로.
    pub path: String,
    pub group: Option<Group>,
    pub lines: Lines,
}

/// 묶음 하나의 비율.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupCoverage {
    pub group: Group,
    pub lines: Lines,
}

impl GroupCoverage {
    pub fn enough(&self, rule: &CoverageRule) -> bool {
        self.lines.percent() >= rule.needed(self.group)
    }
}

/// 묶음마다 더한다. 잴 줄이 없는 묶음은 뺀다.
pub fn by_group(files: &[MeasuredFile]) -> Vec<GroupCoverage> {
    let sum = |group: Group| {
        let mine = files.iter().filter(|file| group == Group::Total || file.group == Some(group));
        mine.fold(Lines::default(), |sum, file| sum.plus(file.lines))
    };
    let all = Group::ALL.into_iter().map(|group| GroupCoverage { group, lines: sum(group) });
    all.filter(|coverage| coverage.lines.total > 0).collect()
}

/// 소스 폴더에 함께 두는 테스트인가. 테스트가 테스트를 덮은 비율은 세지 않는다.
pub fn is_test_file(lang: Lang, path: &str) -> bool {
    let (dirs, name) = path.rsplit_once('/').unwrap_or(("", path));
    let in_dir = |names: &[&str]| dirs.split('/').any(|dir| names.contains(&dir));
    match lang {
        Lang::TypeScript => name.contains(".test.") || name.contains(".spec.") || in_dir(&["__tests__", "__mocks__"]),
        Lang::Python => name.starts_with("test_") || name.ends_with("_test.py") || name == "conftest.py" || in_dir(&["tests"]),
        // crate 의 코드는 src/ 안에만 있다. 밖에는 tests/, benches/, 빌드 스크립트가 있다.
        Lang::Rust => !in_dir(&["src"]) || name == "tests.rs",
        Lang::Java | Lang::Kotlin | Lang::Swift => false,
    }
}

/// 보고서에 없는 파일에 실행할 코드가 있는가. 타입만 적은 파일은 도구가 원래 보고서에 넣지 않는다.
/// 구문을 다 읽지 않고 어림한다. 모르면 있다고 본다. 재지 않은 것을 통과시키는 것보다 묻는 것이 낫다.
pub fn runs(lang: Lang, text: &str) -> bool {
    let code = without_comments(lang, text);
    match lang {
        // 테스트가 부르지 않은 파일을 도구가 빼놓는 언어다.
        Lang::Python => !code.trim().is_empty(),
        Lang::TypeScript => code.lines().any(is_script_code),
        Lang::Rust => bodies(&code.replace('\n', " "), &["fn"], false),
        Lang::Swift => bodies(&code, &["func", "init", "var", "subscript", "deinit"], false),
        Lang::Kotlin => bodies(&code, &["fun", "init", "get"], true) || code.contains(" by "),
        Lang::Java => code.split(')').skip(1).any(|after| {
            let after = after.trim_start();
            // 몸통이 `;` 보다 먼저 나오면 선언만 있는 것이 아니다.
            after.starts_with('{') || (after.starts_with("throws ") && after.chars().find(|c| ['{', ';'].contains(c)) == Some('{'))
        }),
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
    let mut kept = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("/*") {
        kept.push_str(before);
        rest = after.split_once("*/").map_or("", |(_, after)| after);
    }
    kept.push_str(rest);
    kept.lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// 타입 선언과 다시 내보내기만 있는 파일에는 실행할 줄이 없다.
fn is_script_code(line: &str) -> bool {
    const RUNS: [&str; 9] = ["function", "=>", "class ", "const ", "let ", "var ", "return", "await ", "enum "];
    !line.trim_start().starts_with("declare ") && RUNS.iter().any(|word| line.contains(word))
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

    fn file(group: Group, covered: u64, total: u64) -> MeasuredFile {
        MeasuredFile {
            path: "a".to_owned(),
            group: Some(group),
            lines: Lines { covered, total },
        }
    }

    fn rule(minimum: Option<f64>, floor: &[(&str, f64)]) -> CoverageRule {
        CoverageRule::declare(&RawCoverageRule {
            minimum: minimum.map(Some),
            exclude: Some(Vec::new()),
            floor: floor.iter().map(|(key, value)| ((*key).to_owned(), Some(*value))).collect(),
            ..RawCoverageRule::default()
        })
        .unwrap()
    }

    #[test]
    fn a_well_covered_inside_does_not_hide_an_empty_screen() {
        let files = [
            file(Group::Layer(Layer::Domain), 950, 960),
            file(Group::Layer(Layer::Inbound), 5, 40),
        ];
        let rule = rule(None, &[]);
        let short: Vec<Group> = by_group(&files).iter().filter(|g| !g.enough(&rule)).map(|g| g.group).collect();
        assert_eq!(vec![Group::Layer(Layer::Inbound)], short);
    }

    #[test]
    fn exactly_the_minimum_passes_and_one_line_less_does_not() {
        let rule = rule(Some(80.0), &[]);
        let enough = |covered| by_group(&[file(Group::App, covered, 1000)]).iter().all(|g| g.enough(&rule));
        assert!(enough(800));
        assert!(!enough(799));
    }

    #[test]
    fn a_floor_lets_an_old_repo_start_but_never_asks_for_more_than_the_minimum() {
        let rule = rule(Some(80.0), &[("inbound", 22.0), ("domain", 96.0)]);
        assert_eq!(Percent::new(22.0), Some(rule.needed(Group::Layer(Layer::Inbound))));
        assert_eq!(Percent::new(80.0), Some(rule.needed(Group::Layer(Layer::Domain))));
        assert_eq!(
            Percent::new(80.0),
            Some(rule.needed(Group::App)),
            "바닥을 적지 않은 자리는 기준을 지킨다"
        );
    }

    /// 켤 때 적은 바닥에 같은 코드가 걸리면 아무도 커밋하지 못한다.
    #[test]
    fn the_shown_percent_never_rounds_up() {
        let lines = Lines {
            covered: 7999,
            total: 10_000,
        };
        assert_eq!("79.9", lines.percent().to_string());
    }

    #[test]
    fn a_wrong_rule_is_refused() {
        let base = RawCoverageRule {
            exclude: Some(Vec::new()),
            ..RawCoverageRule::default()
        };
        let wrong = [
            RawCoverageRule {
                keys: vec!["minimun".to_owned()],
                ..base.clone()
            },
            RawCoverageRule {
                minimum: Some(Some(180.0)),
                ..base.clone()
            },
            RawCoverageRule {
                minimum: Some(Some(f64::NAN)),
                ..base.clone()
            },
            RawCoverageRule {
                minimum: Some(None),
                ..base.clone()
            },
            RawCoverageRule {
                exclude: None,
                ..base.clone()
            },
            RawCoverageRule {
                floor: vec![("screen".to_owned(), Some(1.0))],
                ..base
            },
        ];
        for raw in wrong {
            assert!(CoverageRule::declare(&raw).is_err(), "{raw:?}");
        }
    }

    #[test]
    fn only_the_code_of_a_crate_is_counted() {
        for (path, test) in [
            ("ordering/domain/src/order.rs", false),
            ("ordering/domain/src/order/tests.rs", true),
            ("ordering/domain/tests/order.rs", true),
            ("app/build.rs", true),
            ("app/build/watch.rs", true),
        ] {
            assert_eq!(test, is_test_file(Lang::Rust, path), "{path}");
        }
    }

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
            (Lang::Python, "\"\"\"설명\"\"\"\nx = 1\n"),
        ];
        for (lang, text) in with_code {
            assert!(runs(lang, text), "{lang:?} {text}");
        }
    }
}
