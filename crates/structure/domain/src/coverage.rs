//! 테스트가 코드의 줄을 얼마나 덮었는가. 전체와 자리(계층)마다 기준과 견준다. 전체만 보면 잘 덮인 안쪽이 빈 화면을 가린다.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

use core_types::{Lang, Pattern};

use crate::place::{Layer, Place};
use crate::source::SourceFile;

/// 기준을 적지 않은 레포의 기준.
const DEFAULT_MINIMUM: Percent = Percent(800);
/// 바닥보다 이만큼(0.1% 단위) 오르면 바닥을 올릴 만하다.
const WORTH_RAISING: u16 = 10;

/// 비율. 0.1% 를 하나로 센다. 소수를 그대로 견주면 80.0 과 79.99999 가 갈린다.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Percent(u16);

impl Percent {
    pub fn new(value: f64) -> Option<Self> {
        // 반올림한 뒤에 보면 -0.01 이 0 이 된다. 범위를 확인한 뒤라 잘리지 않는다.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        (0.0..=100.0).contains(&value).then_some(Self((value * 10.0).round() as u16))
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

    /// 많이 덮은 쪽. 덮은 수가 같으면 빈 줄이 많은 쪽이다.
    fn or_better(self, other: Self) -> Self {
        if (other.covered, other.total) > (self.covered, self.total) {
            other
        } else {
            self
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

/// 파일 하나에서 테스트가 지나간 줄. 줄 번호를 적는 보고서와 수만 적는 보고서를 따로 모은다. 섞으면 합친 순서가 결과를 바꾼다.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hits {
    by_line: BTreeMap<u64, bool>,
    counts: Lines,
    lost: Option<Lost>,
}

/// 보고서가 말한 모든 줄의 수(`told`)보다 적은 줄(`listed`)만 적혀 있다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lost {
    pub told: usize,
    pub listed: usize,
}

impl Hits {
    /// 줄 번호마다 지나갔는가.
    pub fn by_line(by_line: BTreeMap<u64, bool>, lost: Option<Lost>) -> Self {
        Self {
            by_line,
            counts: Lines::default(),
            lost,
        }
    }

    pub fn counts(counts: Lines) -> Self {
        Self {
            by_line: BTreeMap::new(),
            counts,
            lost: None,
        }
    }

    /// 줄의 기록이 빠졌는가. 비어 있던 줄이 빠지면 다 덮은 것처럼 보인다.
    /// Rust 와 Swift 의 llvm-cov 는 같은 줄을 함수마다 따로 세어 멀쩡한 보고서에서도 말한 수가 더 크다.
    pub fn lost(&self, lang: Lang) -> Option<Lost> {
        self.lost.filter(|_| !matches!(lang, Lang::Rust | Lang::Swift))
    }

    pub fn lines(&self) -> Lines {
        let count = |n: usize| u64::try_from(n).unwrap_or(u64::MAX);
        let by_line = Lines {
            covered: count(self.by_line.values().filter(|hit| **hit).count()),
            total: count(self.by_line.len()),
        };
        by_line.or_better(self.counts)
    }

    /// 같은 파일을 잰 두 보고서를 합친다. 어느 쪽에서든 지나갔으면 덮은 줄이다. 줄 번호를 모르면 하나를 고른다. 더하면 줄을 두 번 센다.
    #[must_use]
    pub fn merge(mut self, other: Self) -> Self {
        for (number, hit) in other.by_line {
            *self.by_line.entry(number).or_default() |= hit;
        }
        self.counts = self.counts.or_better(other.counts);
        self.lost = self.lost.or(other.lost);
        self
    }

    /// 소스 안에 함께 적은 테스트의 줄을 뺀다. 테스트가 스스로 지나간 줄이 비율을 올린다.
    /// 줄 번호가 없는 보고서에서는 뺄 수 없으므로 쓰지 않는다.
    #[must_use]
    pub fn without(mut self, tests: &[RangeInclusive<u64>]) -> Self {
        self.by_line.retain(|number, _| !tests.iter().any(|range| range.contains(number)));
        if !tests.is_empty() {
            self.counts = Lines::default();
        }
        self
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
    /// 지금 비율에서 시작하는 규칙. 기준에 모자란 묶음만 바닥을 적고, 나머지는 처음부터 기준을 지킨다.
    /// 이미 적어 둔 기준과 뺀 파일은 그대로 둔다. 비율을 그것으로 쟀다.
    pub fn starting_from(self, groups: &[GroupCoverage]) -> Self {
        let measured = groups.iter().map(|group| (group.group, group.lines.percent()));
        let floor = measured.filter(|(_, now)| *now < self.minimum).collect();
        Self { floor, ..self }
    }

    pub const fn minimum(&self) -> Percent {
        self.minimum
    }

    pub fn exclude(&self) -> impl Iterator<Item = &str> {
        self.exclude.iter().map(Pattern::as_str)
    }

    pub fn floor(&self) -> &[(Group, Percent)] {
        &self.floor
    }

    /// 바닥으로 적어 둔 비율보다 눈에 띄게 올랐는가.
    pub fn outgrown(&self, coverage: &GroupCoverage) -> bool {
        let has_floor = self.floor.iter().any(|(at, _)| *at == coverage.group);
        has_floor && coverage.lines.percent().0 >= self.needed(coverage.group).0.saturating_add(WORTH_RAISING)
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

/// 모자란 묶음에서 줄이 빈 파일. 많이 빈 것부터다. 전체만 모자라면 모든 파일이 후보다.
pub fn emptiest<'f>(files: &'f [MeasuredFile], short: &[Group]) -> Vec<&'f MeasuredFile> {
    let whole = short.iter().all(|group| *group == Group::Total);
    let blamed = |file: &&MeasuredFile| whole || file.group.is_some_and(|group| short.contains(&group));
    let mut empty: Vec<&MeasuredFile> = files.iter().filter(|file| file.lines.missed() > 0).filter(blamed).collect();
    empty.sort_by(|a, b| b.lines.missed().cmp(&a.lines.missed()).then_with(|| a.path.cmp(&b.path)));
    empty
}

/// 이름은 `tests` 지만 Next.js 의 주소인 폴더(`app/tests/page.tsx` 는 /tests 화면이다). 그 안의 것은 제품이다.
/// `page.test.ts` 는 주소가 아니고, `app/` 밖의 `tests/page.ts` 도 아니다.
pub fn tests_that_are_routes<'p>(paths: impl Iterator<Item = &'p str>) -> BTreeSet<String> {
    const ROUTES: [&str; 8] = ["page", "route", "layout", "template", "default", "loading", "error", "not-found"];
    let mut found = BTreeSet::new();
    for path in paths {
        let name = path.rsplit('/').next().unwrap_or(path);
        let is_route = |(stem, end)| ROUTES.contains(&stem) && ["ts", "tsx", "js", "jsx"].contains(&end);
        if path.starts_with("app/") && name.split_once('.').is_some_and(is_route) {
            found.extend(folders_named_tests(path).map(str::to_owned));
        }
    }
    found
}

/// `a/tests/b/tests/c.ts` 의 `a/tests` 와 `a/tests/b/tests`.
fn folders_named_tests(path: &str) -> impl Iterator<Item = &str> {
    let folders = path.match_indices('/').filter_map(|(at, _)| path.get(..at));
    folders.filter(|folder| *folder == "tests" || folder.ends_with("/tests"))
}

/// 비율에 넣는 파일인가. 의존 목록, 타입만 적는 파일, 빌드 스크립트, 테스트는 넣지 않는다.
pub fn counts(kind: SourceFile, lang: Lang, path: &str, routes: &BTreeSet<String>) -> bool {
    kind != SourceFile::Manifest
        && ![".d.ts", ".d.mts", ".d.cts"].iter().any(|end| path.ends_with(end))
        && !path.ends_with(".kts")
        && !is_test_file(lang, path, routes)
}

/// 소스 폴더에 함께 두는 테스트인가. 테스트가 테스트를 덮은 비율은 세지 않는다.
fn is_test_file(lang: Lang, path: &str, routes: &BTreeSet<String>) -> bool {
    let (dirs, name) = path.rsplit_once('/').unwrap_or(("", path));
    let in_dir = |names: &[&str]| dirs.split('/').any(|dir| names.contains(&dir));
    match lang {
        // Vitest 의 setupFiles 는 보고서에도 나오지 않는다.
        Lang::TypeScript => {
            let beside = in_dir(&["__tests__", "__mocks__"]) || folders_named_tests(path).any(|folder| !routes.contains(folder));
            // 테스트를 돌리기 전에 부르는 파일. 도구가 흔히 쓰는 이름이다.
            const SETUPS: [&str; 6] = ["setupTests", "setup-tests", "test-setup", "testSetup", "vitest.setup", "jest.setup"];
            let prepares = SETUPS
                .iter()
                .any(|setup| name.strip_prefix(setup).is_some_and(|end| end.starts_with('.')));
            name.contains(".test.") || name.contains(".spec.") || beside || prepares
        }
        // Django 는 앱 폴더의 `tests.py` 에 테스트를 둔다.
        Lang::Python => {
            name.starts_with("test_")
                || name.ends_with("_test.py")
                || ["conftest.py", "tests.py", "test.py"].contains(&name)
                || in_dir(&["tests"])
        }
        // `[lib] path` 로 src/ 없이 두는 crate 도 있다. src/ 밖에서는 cargo 가 정한 자리만 코드가 아니다.
        Lang::Rust => {
            let beside = !in_dir(&["src"]) && (name == "build.rs" || in_dir(&["benches", "examples", "build"]));
            name == "tests.rs" || in_dir(&["tests"]) || beside
        }
        Lang::Java | Lang::Kotlin | Lang::Swift => false,
    }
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
            ("ordering/domain/src/tests/mod.rs", true),
            ("ordering/domain/src/build/plan.rs", false),
            ("ordering/domain/tests/order.rs", true),
            ("app/build.rs", true),
            ("app/build/watch.rs", true),
            ("ordering/domain/rule.rs", false),
        ] {
            assert_eq!(test, is_test_file(Lang::Rust, path, &BTreeSet::new()), "{path}");
        }
    }

    #[test]
    fn what_prepares_typescript_tests_is_a_test() {
        for (path, test) in [
            ("ordering/tests/setup.ts", true),
            ("ordering/__mocks__/a.ts", true),
            ("ordering/domain/a.test.ts", true),
            ("ordering/domain/tests.ts", false),
            ("ordering/domain/latest/a.ts", false),
            // /tests 화면과 그 옆의 부품은 제품이고, 그 화면의 테스트는 테스트다.
            ("app/tests/page.tsx", false),
            ("app/tests/list.tsx", false),
            ("app/tests/list.test.tsx", true),
            ("app/orders/tests/fixtures.ts", true),
            ("ordering/adapter/inbound/tests/fixtures.ts", true),
            ("app/setupTests.ts", true),
            ("app/vitest.setup.ts", true),
            ("app/setupTestsPage.ts", false),
        ] {
            let routes = [
                "app/tests/page.tsx",
                "app/orders/tests/page.test.ts",
                "ordering/adapter/inbound/tests/page.ts",
            ];
            let routes = tests_that_are_routes(routes.into_iter());
            assert_eq!(test, is_test_file(Lang::TypeScript, path, &routes), "{path}");
        }
    }

    #[test]
    fn starting_again_keeps_what_the_team_already_decided() {
        let raw = RawCoverageRule {
            minimum: Some(Some(70.0)),
            exclude: Some(vec!["src/gen/**".to_owned()]),
            floor: vec![("total".to_owned(), Some(10.0))],
            ..RawCoverageRule::default()
        };
        let groups = by_group(&[file(Group::App, 75, 100), file(Group::Core, 50, 100)]);
        let rule = CoverageRule::declare(&raw).unwrap().starting_from(&groups);
        assert_eq!(Percent::new(70.0), Some(rule.minimum()));
        for outside in [-0.01, 100.01, f64::NAN] {
            assert_eq!(None, Percent::new(outside));
        }
        assert!(rule.excludes("src/gen/a.ts"));
        assert_eq!(
            vec![Group::Total, Group::Core],
            rule.floor().iter().map(|(at, _)| *at).collect::<Vec<_>>()
        );
    }

    #[test]
    fn reports_of_one_file_add_up_in_any_order() {
        let by_line = |lines: &[(u64, bool)]| Hits::by_line(lines.iter().copied().collect(), None);
        let (one, two) = (by_line(&[(1, true), (2, false)]), by_line(&[(1, false), (2, true)]));
        let count = |covered, total| Hits::counts(Lines { covered, total });
        let add = |hits: [&Hits; 3]| hits.into_iter().fold(Hits::default(), |sum, more| sum.merge(more.clone())).lines();
        let (few, many) = (count(1, 1), count(1, 2));
        for order in [[&one, &two, &many], [&many, &one, &two], [&two, &many, &one]] {
            assert_eq!(Lines { covered: 2, total: 2 }, add(order));
        }
        assert_eq!(few.clone().merge(many.clone()), many.merge(few));
    }
}
