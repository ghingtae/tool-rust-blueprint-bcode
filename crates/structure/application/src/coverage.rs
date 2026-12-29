//! 테스트가 덮은 비율을 재는 유스케이스. 도구가 낸 보고서를 소스 폴더의 파일과 맞추고, 재지 않은 파일을 찾는다.

use std::collections::{BTreeMap, BTreeSet};

use core_platform::{DiskFile, FsError, Presence, RawPath, nfc, read_text};
use core_types::{Lang, Segments};
use structure_domain::{ConfigError, CoverageRule, Group, Hits, MeasuredFile, classify, counts, locate_file};

use crate::check::{find_config, list_sources};
use crate::port::{ConfigPort, CoveragePort, Reported};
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
    lang: Lang,
    group: Option<Group>,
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
    let sources = sources(&workspace, rule)?;
    let counted = || sources.iter().filter(|source| source.counted);
    if counted().next().is_none() {
        return Ok(Coverage { files: Vec::new() });
    }
    let mut measured = BTreeMap::new();
    for raw in &request.reports {
        let file = raw.file_ends()?.here;
        let unreadable = |why| CoverageError::Unreadable(format!("{} 를 읽을 수 없다: {why}", file.as_path().display()));
        let reported = port.report(&text_of(&file)?).map_err(unreadable)?;
        add(&mut measured, &workspace, &sources, reported)?;
    }
    let mut files = Vec::new();
    let mut unmeasured = Vec::new();
    for source in counted() {
        let text = text_of(&source.file)?;
        let hits = measured.remove(source.path.as_str());
        // 이름만 있고 줄이 하나도 없는 파일도 재지 못한 것이다.
        match hits.filter(|hits: &Hits| hits.lines().total > 0) {
            Some(hits) => files.push(MeasuredFile {
                path: source.path.clone(),
                group: source.group,
                lines: hits.without(&port.inline_tests(source.lang, &text)).lines(),
            }),
            None if port.runs(source.lang, &text) => unmeasured.push(source.path.clone()),
            None => {}
        }
    }
    match (files.is_empty(), unmeasured.is_empty()) {
        (_, true) => Ok(Coverage { files }),
        (false, false) => Err(CoverageError::Unmeasured(unmeasured)),
        (true, false) => Err(CoverageError::NoReport),
    }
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
        for file in files {
            let Some(segments) = root.segments_of(&file) else { continue };
            let Some(kind) = segments.as_slice().last().and_then(|name| classify(&decl.lang, name)) else {
                continue;
            };
            let path = workspace.config_dir.report_path(file.as_path()).as_str().to_owned();
            let lang = kind.lang(&decl.lang);
            let counted = counts(kind, lang, &segments.joined())
                && !declared.generated.iter().any(|pattern| pattern.matches(&path))
                && !rule.is_some_and(|rule| rule.excludes(&path));
            let group = group_of(&segments, workspace, index);
            found.push(Source {
                file,
                path,
                lang,
                group,
                counted,
            });
        }
    }
    Ok(found)
}

/// 자리가 틀린 파일은 구조 검사가 알린다. 여기서는 전체에만 센다.
fn group_of(segments: &Segments, workspace: &Workspace, index: usize) -> Option<Group> {
    let lang = &workspace.declared.roots.get(index)?.lang;
    Group::of(&locate_file(segments, &workspace.declared, lang).ok()?)
}

/// 보고서 하나를 소스와 맞춰 더한다. 상대 경로는 도구를 돌린 폴더 기준이라 어느 폴더인지 찾아야 한다.
/// 두 곳에 맞으면, 이 보고서의 다른 파일이 한 곳에만 맞는 폴더를 고른다. 그래도 모르면 짐작하지 않는다.
fn add<'s>(
    measured: &mut BTreeMap<&'s str, Hits>,
    workspace: &Workspace,
    sources: &'s [Source],
    reported: Vec<Reported>,
) -> Result<(), CoverageError> {
    let mut placed = Vec::new();
    for report in reported {
        let shown = report.path.replace('\\', "/");
        let shown = nfc(shown.strip_prefix("./").unwrap_or(&shown));
        let absolute = shown.starts_with('/') || shown.get(1..3) == Some(":/");
        let found: Vec<(&str, &str)> = if absolute {
            // 도구는 링크를 푼 경로를 적기도 한다(macOS 의 /tmp 와 /private/tmp).
            let ends = RawPath::new(&shown).file_ends()?;
            let here: Vec<String> = ends
                .each()
                .map(|file| workspace.config_dir.report_path(file.as_path()).as_str().to_owned())
                .collect();
            let same = sources.iter().filter(|source| here.contains(&source.path));
            same.map(|source| (source.path.as_str(), "")).collect()
        } else {
            sources
                .iter()
                .filter_map(|source| Some((source.path.as_str(), folder_above(&source.path, &shown)?)))
                .collect()
        };
        placed.push((shown, found, report.hits));
    }
    let sure: BTreeSet<&str> = placed
        .iter()
        .filter_map(|(_, found, _)| match found.as_slice() {
            [(_, folder)] => Some(*folder),
            _ => None,
        })
        .collect();
    for (shown, mut found, hits) in placed {
        if found.len() > 1 {
            let likely: Vec<_> = found.iter().copied().filter(|(_, folder)| sure.contains(folder)).collect();
            if let [one] = likely.as_slice() {
                found = vec![*one];
            }
        }
        match found.as_slice() {
            [] => {}
            [(path, _)] => {
                let hits = match measured.remove(path) {
                    Some(before) => before.merge(hits),
                    None => hits,
                };
                measured.insert(path, hits);
            }
            [(first, _), (second, _), ..] => {
                return Err(CoverageError::Unreadable(format!(
                    "보고서의 '{shown}' 이 {first} 인지 {second} 인지 알 수 없다. 도구가 절대 경로를 적게 한다"
                )));
            }
        }
    }
    Ok(())
}

/// `path` 가 어느 폴더 아래의 `shown` 이면 그 폴더. macOS 의 도구는 한글을 풀어 적기도 해서 모아 견준다.
fn folder_above<'p>(path: &'p str, shown: &str) -> Option<&'p str> {
    let depth = shown.split('/').count();
    let start = path.rmatch_indices('/').nth(depth - 1).map(|(at, _)| at);
    let (folder, tail) = start.map_or(("", path), |at| (path.get(..at).unwrap_or(""), path.get(at + 1..).unwrap_or("")));
    (tail == shown || nfc(tail) == shown).then_some(folder)
}
