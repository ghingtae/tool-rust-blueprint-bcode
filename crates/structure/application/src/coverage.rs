//! 테스트가 덮은 비율을 재는 유스케이스. 도구가 낸 보고서를 소스 폴더의 파일과 맞추고, 재지 않은 파일을 찾는다.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

use core_platform::{DiskFile, FsError, LinkEnd, Presence, RawPath, nfc, nfd, read_text};
use core_types::{Lang, Segments};
use structure_domain::{
    ConfigError, CoverageRule, Framework, Group, Hits, Lost, MeasuredFile, RootLang, classify, counts, locate_file, tests_that_are_routes,
};

use crate::check::{find_config, list_sources};
use crate::port::{ConfigPort, CoveragePort, ModuleFile, Reported, ReportedAt};
use crate::workspace::{Workspace, load};

/// 기준을 적는 파일. 설정 폴더 기준이다. `.githooks/` 아래는 사람이 승인해야 바뀐다(A13).
pub const RULE_FILE: &str = ".githooks/coverage.toml";

#[derive(Debug)]
pub struct CoverageRequest {
    pub cwd: RawPath,
    pub config: Option<RawPath>,
    pub reports: Vec<RawPath>,
}

/// 비율을 재지 못했다. 통과가 아니다.
#[derive(Debug, thiserror::Error)]
pub enum CoverageError {
    #[error("archcheck.toml 을 찾지 못했다")]
    NoConfig,
    #[error("{0}")]
    Config(ConfigError),
    #[error(transparent)]
    Path(#[from] FsError),
    #[error("{0}")]
    Unreadable(String),
    #[error("테스트가 커버리지 보고서를 만들지 않았다")]
    NoReport,
    /// 도구가 말없이 빼놓은 파일. 그대로 세면 비율이 실제보다 높게 나온다.
    #[error("실행할 코드가 있는데 보고서에 없는 파일이 있다")]
    Unmeasured(Vec<String>),
}

/// 잰 것.
#[derive(Debug)]
pub struct Coverage {
    /// 비어 있으면 아직 잴 코드가 없는 레포다.
    pub files: Vec<MeasuredFile>,
}

/// 소스 파일.
struct Source {
    file: DiskFile,
    /// 설정 폴더 기준 경로.
    path: String,
    /// 이 파일이 링크이고 원본이 소스가 아니면 원본의 경로. 도구는 그 이름으로 적기도 한다.
    end: Option<String>,
    /// 이 파일이 든 소스 폴더(`[[root]]`). 설정 폴더 기준이다.
    root: String,
    lang: Lang,
    group: Option<Group>,
    /// 이름이나 자리가 테스트인 파일.
    is_test: bool,
    /// 비율에 넣는가. 넣지 않는 파일도 보고서의 경로를 맞출 때는 본다. 빼 두면 그 파일의 비율을 이름이 같은 다른 파일의 것으로 안다.
    counted: bool,
}

/// 기준 파일을 읽는다. 파일이 없으면 `None`.
pub fn rule(config: &dyn ConfigPort, port: &dyn CoveragePort, request: &CoverageRequest) -> Result<Option<CoverageRule>, CoverageError> {
    let workspace = open(config, request)?;
    if workspace.config_dir.presence(RULE_FILE)? == Presence::Absent {
        return Ok(None);
    }
    let text = text_of(&workspace.config_dir.join_raw(RULE_FILE).file_ends()?.here)?;
    let wrong = |why: String| CoverageError::Unreadable(format!("{RULE_FILE} 를 읽을 수 없다: {why}"));
    let raw = port.rule(&text).map_err(wrong)?;
    CoverageRule::declare(&raw).map(Some).map_err(wrong)
}

/// 보고서들을 소스와 맞춘다. `rule` 이 빼라고 한 파일과 만들어진 코드, 테스트는 세지 않는다.
pub fn measure(
    config: &dyn ConfigPort,
    port: &dyn CoveragePort,
    rule: Option<&CoverageRule>,
    request: &CoverageRequest,
) -> Result<Coverage, CoverageError> {
    let workspace = open(config, request)?;
    let mut sources = sources(&workspace, rule)?;
    leave_out_test_modules(port, &mut sources)?;
    let counted = || sources.iter().filter(|source| source.counted);
    let counted_at: BTreeMap<&str, Lang> = counted().map(|source| (source.path.as_str(), source.lang)).collect();
    let mut measured = BTreeMap::new();
    for raw in &request.reports {
        let file = raw.file_ends()?.here;
        let unreadable = |why| CoverageError::Unreadable(format!("{} 를 읽을 수 없다: {why}", file.as_path().display()));
        // 잴 코드가 아직 없어도, 적어 준 보고서가 없거나 끊겼으면 알린다.
        let reported = port.report(&text_of(&file)?).map_err(unreadable)?;
        if counted().next().is_none() {
            continue;
        }
        let found = matched(port, &workspace, &sources, reported)?;
        for (path, hits) in &found {
            if let Some(Lost { told, listed }) = counted_at.get(path).and_then(|lang| hits.lost(*lang)) {
                return Err(unreadable(format!(
                    "LCOV 에서 줄의 기록이 빠졌다. LF:{told} 인데 기록한 줄은 {listed}개다. 테스트를 다시 돌려 보고서를 새로 만든다: {path}"
                )));
            }
        }
        for (path, hits) in found {
            let before: Hits = measured.remove(path).unwrap_or_default();
            measured.insert(path, before.merge(hits));
        }
    }
    let mut files = Vec::new();
    let mut unmeasured = Vec::new();
    for source in counted() {
        let text = text_of(&source.file)?;
        let unreadable = |why| CoverageError::Unreadable(format!("{} 를 읽을 수 없다: {why}", source.path));
        let tests = port.inline_tests(source.lang, &text).map_err(unreadable)?;
        let hits = measured.remove(source.path.as_str()).map(|hits: Hits| hits.without(&tests));
        // TypeScript 의 도구(V8, Istanbul)는 부르지 않은 파일도 읽어, 줄도 함수도 분기도 없으면 이름만 적는다. 빈 클래스와 다시 내보내기가 그렇다.
        // 다른 언어에서 줄이 하나도 없는 파일은 재지 못한 것이다.
        if source.lang == Lang::TypeScript && hits.as_ref().is_some_and(|hits| hits.lines().total == 0) {
            if port.runs_unseen(&source.path, &text) {
                unmeasured.push(source.path.clone());
            }
            continue;
        }
        match hits.filter(|hits| hits.lines().total > 0) {
            Some(hits) => files.push(MeasuredFile {
                path: source.path.clone(),
                group: source.group,
                lines: hits.lines(),
            }),
            None if port.runs(source.lang, &source.path, &outside(&text, &tests)) => unmeasured.push(source.path.clone()),
            None => {}
        }
    }
    match (request.reports.is_empty(), unmeasured.is_empty()) {
        (_, true) => Ok(Coverage { files }),
        (false, false) => Err(CoverageError::Unmeasured(unmeasured)),
        (true, false) => Err(CoverageError::NoReport),
    }
}

/// `#[cfg(test)] mod support;` 로 부르는 `support.rs` 와, 그 파일이 다시 부르는 것은 테스트다. 제품에서도 부르는 파일은 제품이다.
fn leave_out_test_modules(port: &dyn CoveragePort, sources: &mut [Source]) -> Result<(), CoverageError> {
    let tests = called(port, sources, &BTreeSet::new(), true)?;
    // `tests/` 의 통합 테스트가 부른다고 제품이 되지 않는다.
    let named = sources.iter().enumerate().filter(|(_, source)| source.is_test).map(|(at, _)| at);
    let product = called(port, sources, &named.chain(tests.iter().copied()).collect(), false)?;
    for (at, source) in sources.iter_mut().enumerate() {
        source.counted &= !tests.contains(&at) || product.contains(&at);
    }
    Ok(())
}

/// `left_out` 이 아닌 파일에서 시작해 모듈을 따라가며, 테스트에서(`by_tests`) 또는 제품에서 부르는 파일을 찾는다.
fn called(
    port: &dyn CoveragePort,
    sources: &[Source],
    left_out: &BTreeSet<usize>,
    by_tests: bool,
) -> Result<BTreeSet<usize>, CoverageError> {
    // macOS 는 한글을 풀어 적기도 하고 모아 적기도 한다.
    let places: BTreeMap<String, usize> = sources.iter().enumerate().map(|(at, source)| (nfc(&source.path), at)).collect();
    // 읽을 파일, 그 파일이 부르는 모듈을 찾을 폴더(없으면 파일의 이름대로), 테스트에서 불렀는가.
    let starts = (0..sources.len()).filter(|at| !left_out.contains(at));
    let mut waiting: Vec<(usize, Option<String>, bool)> = starts.map(|at| (at, None, false)).collect();
    let mut seen = BTreeSet::new();
    let mut found = BTreeSet::new();
    while let Some(next) = waiting.pop() {
        if !seen.insert(next.clone()) {
            continue;
        }
        let (at, inside, within_tests) = next;
        let Some(source) = sources.get(at).filter(|source| source.lang == Lang::Rust) else {
            continue;
        };
        let (folder, name) = source.path.rsplit_once('/').unwrap_or(("", &source.path));
        let inside = inside.unwrap_or_else(|| match name {
            "lib.rs" | "main.rs" | "mod.rs" => folder.to_owned(),
            _ if is_crate_root(folder, name) => folder.to_owned(),
            _ => source.path.trim_end_matches(".rs").to_owned(),
        });
        // 읽지 못한 파일이 세는 파일이면 셀 때 실패한다. 테스트가 일부러 틀리게 적어 둔 소스는 막지 않는다.
        let modules = port.modules(source.lang, &text_of(&source.file)?, within_tests).unwrap_or_default();
        for module in modules.into_iter().filter(|module| by_tests || !module.only_in_tests) {
            for (file, folder) in files_of(module.file, folder, &inside) {
                let Some(there) = places.get(&nfc(&file)) else {
                    continue;
                };
                if module.only_in_tests == by_tests {
                    found.insert(*there);
                }
                waiting.push((*there, Some(folder), module.only_in_tests));
            }
        }
    }
    Ok(found)
}

/// Cargo 가 따로 빌드하는 파일. `src/bin/tool.rs` 의 `mod helpers;` 는 `src/bin/helpers.rs` 다.
fn is_crate_root(folder: &str, name: &str) -> bool {
    let mut above = folder.rsplit('/');
    let last = above.next();
    match last {
        Some("bin") => above.next() == Some("src"),
        // src 안의 `examples/` 는 모듈의 폴더다.
        Some("tests" | "examples" | "benches") => above.all(|part| part != "src"),
        _ => name == "build.rs" && folder.split('/').all(|part| part != "src"),
    }
}

/// 모듈이 있을 수 있는 파일과, 그 파일이 부르는 모듈을 찾을 폴더.
fn files_of(module: ModuleFile, folder: &str, inside: &str) -> Vec<(String, String)> {
    // `path` 로 부른 파일은 이름과 관계없이 mod.rs 처럼 제 폴더에서 찾는다.
    let beside = |file: String| {
        let folder = file.rsplit_once('/').map_or("", |(folder, _)| folder).to_owned();
        vec![(file, folder)]
    };
    match module {
        ModuleFile::Named(name) => {
            let base = joined(inside, &name);
            vec![(format!("{base}.rs"), base.clone()), (format!("{base}/mod.rs"), base)]
        }
        // `path` 는 적은 파일이 있는 폴더에서 센다.
        ModuleFile::At(path) => beside(joined(folder, &path)),
        ModuleFile::Inside(path) => beside(joined(inside, &path)),
    }
}

/// 테스트의 줄을 뺀 글.
fn outside(text: &str, tests: &[RangeInclusive<u64>]) -> String {
    let lines = (1_u64..).zip(text.lines());
    let kept = lines.filter(|(number, _)| !tests.iter().any(|range| range.contains(number)));
    kept.map(|(_, line)| line).collect::<Vec<_>>().join("\n")
}

fn open(config: &dyn ConfigPort, request: &CoverageRequest) -> Result<Workspace, CoverageError> {
    let file = find_config(request.config.as_ref(), || request.cwd.on_disk())?.ok_or(CoverageError::NoConfig)?;
    load(config, &file, &[]).map_err(CoverageError::Config)
}

fn text_of(file: &DiskFile) -> Result<String, CoverageError> {
    read_text(file).map_err(|e| CoverageError::Unreadable(format!("{} 를 읽을 수 없다: {e}", file.as_path().display())))
}

fn sources(workspace: &Workspace, rule: Option<&CoverageRule>) -> Result<Vec<Source>, CoverageError> {
    let declared = &workspace.declared;
    let mut found = Vec::new();
    for (index, (root, decl)) in workspace.roots.iter().zip(&declared.roots).enumerate() {
        let (files, failed) = list_sources(workspace, index, root);
        if let Some(e) = failed.into_iter().next() {
            return Err(e.into());
        }
        let shown: Vec<String> = files.iter().filter_map(|file| Some(root.segments_of(file)?.joined())).collect();
        let is_next = matches!(
            decl.lang,
            RootLang::TypeScript {
                framework: Some(Framework::Next),
                ..
            }
        );
        let routes = tests_that_are_routes(shown.iter().map(String::as_str).filter(|_| is_next));
        for file in files {
            let Some(segments) = root.segments_of(&file) else { continue };
            let Some(kind) = segments.as_slice().last().and_then(|name| classify(&decl.lang, name)) else {
                continue;
            };
            let path = workspace.config_dir.report_path(file.as_path()).as_str().to_owned();
            let above = path.len().saturating_sub(segments.joined().len());
            let root = path.get(..above).unwrap_or("").trim_end_matches('/').to_owned();
            let lang = kind.lang(&decl.lang);
            let is_test = !counts(kind, lang, &segments.joined(), &routes);
            let counted = !is_test
                // macOS 는 한글을 풀어 적기도 하고 모아 적기도 한다. 디스크와 설정이 서로 달라도 같은 파일이다.
                && ![path.as_str(), &nfc(&path), &nfd(&path)].into_iter().any(|path| {
                    declared.generated.iter().any(|pattern| pattern.matches(path)) || rule.is_some_and(|rule| rule.excludes(path))
                });
            let group = group_of(&segments, workspace, index);
            found.push(Source {
                file,
                path,
                end: None,
                root,
                lang,
                group,
                is_test,
                counted,
            });
        }
    }
    // 도구는 링크가 가리키는 파일에 한 번만 적는다. 링크까지 세면 재지 못한 파일이 된다.
    let mut links = BTreeSet::new();
    // 원본이 소스가 아니면(rates.py 가 가리키는 rates.inc) 링크를 원본의 이름으로도 찾는다. 같은 원본의 링크가 여럿이면 하나만 센다.
    let mut ends = BTreeMap::new();
    for source in &found {
        if let LinkEnd::Other(there) = workspace.config_dir.join_raw(&source.path).file_ends()?.there {
            let there = workspace.config_dir.report_path(there.as_path()).as_str().to_owned();
            if found.iter().any(|other| other.path == there) {
                links.insert(source.path.clone());
            } else if let Some(first) = ends.insert(there.clone(), source.path.clone()) {
                links.insert(source.path.clone());
                ends.insert(there, first);
            }
        }
    }
    found.retain(|source| !links.contains(&source.path));
    for source in &mut found {
        source.end = ends.iter().find(|(_, link)| **link == source.path).map(|(end, _)| end.clone());
    }
    Ok(found)
}

/// 자리가 틀린 파일은 구조 검사가 알린다. 여기서는 전체에만 센다.
fn group_of(segments: &Segments, workspace: &Workspace, index: usize) -> Option<Group> {
    let lang = &workspace.declared.roots.get(index)?.lang;
    Group::of(&locate_file(segments, &workspace.declared, lang).ok()?)
}

/// 보고서 하나를 소스와 맞춘다. 소스가 아닌 파일은 버린다.
fn matched<'s>(
    port: &dyn CoveragePort,
    workspace: &Workspace,
    sources: &'s [Source],
    reported: Vec<Reported>,
) -> Result<Vec<(&'s str, Hits)>, CoverageError> {
    let known: BTreeMap<String, &str> = sources
        .iter()
        .flat_map(|source| {
            [Some(&source.path), source.end.as_ref()]
                .into_iter()
                .flatten()
                .map(|name| (nfc(name), source.path.as_str()))
        })
        .collect();
    let mut found: Vec<(&str, Hits)> = Vec::new();
    let (mut relative, mut packaged) = (Vec::new(), BTreeMap::new());
    for Reported { at, hits } in reported {
        match at {
            ReportedAt::Package { package, name } => {
                let before: &mut Hits = packaged.entry((package, nfc(&name))).or_default();
                *before = std::mem::take(before).merge(hits);
            }
            ReportedAt::Path(path) => {
                let shown = path.replace('\\', "/");
                let shown = nfc(shown.strip_prefix("./").unwrap_or(&shown));
                if !shown.starts_with('/') && shown.get(1..3) != Some(":/") {
                    relative.push((shown, hits));
                    continue;
                }
                found.extend(on_disk(&RawPath::new(&shown), workspace, &known)?.map(|path| (path, hits)));
            }
        }
    }
    if !relative.is_empty() {
        let shown: Vec<&str> = relative.iter().map(|(shown, _)| shown.as_str()).collect();
        let folder = folder_of(&shown, workspace, sources, &known)?;
        for (shown, hits) in relative {
            found.extend(source_at(folder, &shown, workspace, &known)?.map(|source| (source, hits)));
        }
    }
    if !packaged.is_empty() {
        found.extend(by_package(port, sources, packaged)?);
    }
    Ok(found)
}

/// 도구는 링크를 푼 경로를 적기도 한다(macOS 의 /tmp 와 /private/tmp).
fn on_disk<'s>(path: &RawPath, workspace: &Workspace, known: &BTreeMap<String, &'s str>) -> Result<Option<&'s str>, CoverageError> {
    let ends = path.file_ends()?;
    let mut here = ends
        .each()
        .map(|file| nfc(workspace.config_dir.report_path(file.as_path()).as_str()));
    Ok(here.find_map(|path| known.get(&path).copied()))
}

/// `folder` 에서 본 `shown` 의 소스.
fn source_at<'s>(
    folder: &str,
    shown: &str,
    workspace: &Workspace,
    known: &BTreeMap<String, &'s str>,
) -> Result<Option<&'s str>, CoverageError> {
    let path = joined(folder, shown);
    if let Some(source) = known.get(&path) {
        return Ok(Some(*source));
    }
    // 설정 폴더 밖의 소스 폴더, 링크, macOS 에서 대소문자가 다른 이름은 디스크에서 찾아야 안다.
    on_disk(&workspace.config_dir.join_raw(&path), workspace, known)
}

/// 상대 경로는 도구를 돌린 폴더 기준인데, 보고서에는 그 폴더가 없다. 한 보고서의 폴더는 하나이므로, 적힌 파일이 가장 많이 있는 곳을 고른다.
/// 도구는 소스 폴더나 그 위에서 돌린다. 소스 폴더의 안쪽이 맞으면 다른 곳의 같은 이름이다.
/// 파일마다 이름이 맞는 곳을 찾으면 `run.py` 의 비율을 `src/ordering/domain/run.py` 의 것으로 안다.
fn folder_of<'s>(
    shown: &[&str],
    workspace: &Workspace,
    sources: &'s [Source],
    known: &BTreeMap<String, &str>,
) -> Result<&'s str, CoverageError> {
    // 소스 폴더와 그 위의 모든 폴더.
    let above = |source: &'s Source| {
        let ends = source.root.match_indices('/').map(|(at, _)| at).chain([source.root.len()]);
        ends.filter_map(|end| source.root.get(..end))
    };
    let mut folders: BTreeSet<&str> = sources.iter().flat_map(above).collect();
    folders.insert("");
    let mut best: (usize, Vec<&str>) = (0, Vec::new());
    for folder in folders {
        let mut here = 0;
        for shown in shown {
            let path = joined(folder, shown);
            if known.contains_key(&path) || workspace.config_dir.presence(&path)? == Presence::File {
                here += 1;
            }
        }
        if here > best.0 {
            best = (here, vec![folder]);
        } else if here == best.0 {
            best.1.push(folder);
        }
    }
    let mut found = best.1.into_iter();
    let first = found.next().unwrap_or("");
    if best.0 == 0 {
        return Ok(first);
    }
    // `../shared/a.ts` 는 어느 폴더에서 보아도 같은 파일일 수 있다.
    let files =
        |folder: &str| -> Result<Vec<_>, CoverageError> { shown.iter().map(|shown| source_at(folder, shown, workspace, known)).collect() };
    let chosen = files(first)?;
    for second in found {
        if files(second)? != chosen {
            return Err(CoverageError::Unreadable(format!(
                "보고서의 경로가 '{first}/' 와 '{second}/' 가운데 어느 폴더 기준인지 알 수 없다. 도구가 절대 경로를 적게 한다"
            )));
        }
    }
    Ok(first)
}

/// `web` 에서 본 `../shared/./a.ts` 는 `shared/a.ts` 다.
fn joined(folder: &str, shown: &str) -> String {
    let folder = nfc(folder);
    let mut parts: Vec<&str> = folder.split('/').filter(|part| !part.is_empty()).collect();
    for part in shown.split('/').filter(|part| !["", "."].contains(part)) {
        if part == ".." && parts.last().is_some_and(|last| *last != "..") {
            parts.pop();
        } else {
            parts.push(part);
        }
    }
    // 설정 폴더 밖의 소스 폴더는 절대 경로다.
    let above = if folder.starts_with('/') { "/" } else { "" };
    format!("{above}{}", parts.join("/"))
}

fn by_package<'s>(
    port: &dyn CoveragePort,
    sources: &'s [Source],
    mut packaged: BTreeMap<(String, String), Hits>,
) -> Result<Vec<(&'s str, Hits)>, CoverageError> {
    let mut found: BTreeMap<(String, String), &str> = BTreeMap::new();
    for source in sources.iter().filter(|source| matches!(source.lang, Lang::Java | Lang::Kotlin)) {
        let name = source.path.rsplit('/').next().unwrap_or("");
        let key = (port.package(&text_of(&source.file)?), nfc(name));
        if !packaged.contains_key(&key) {
            continue;
        }
        if let Some(first) = found.insert(key, &source.path) {
            return Err(CoverageError::Unreadable(format!(
                "{first} 와 {} 의 package 와 이름이 같아 보고서가 어느 파일의 것인지 알 수 없다. package 나 파일 이름을 다르게 한다",
                source.path
            )));
        }
    }
    let of = |(key, path): ((String, String), &'s str)| Some((path, packaged.remove(&key)?));
    Ok(found.into_iter().filter_map(of).collect())
}
