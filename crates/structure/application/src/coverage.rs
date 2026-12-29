//! 테스트가 덮은 비율을 재는 유스케이스. 도구가 낸 보고서를 소스 폴더의 파일과 맞추고, 재지 않은 파일을 찾는다.

use std::collections::BTreeMap;

use core_platform::{DiskFile, FsError, Presence, RawPath, read_text};
use core_types::{Lang, Segments};
use structure_domain::{ConfigError, CoverageRule, Group, Lines, MeasuredFile, SourceFile, classify, is_test_file, locate_file, runs};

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

/// 재야 하는 소스 파일.
struct Source {
    file: DiskFile,
    /// 설정 폴더 기준 경로.
    path: String,
    lang: Lang,
    group: Option<Group>,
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
    if sources.is_empty() {
        return Ok(Coverage { files: Vec::new() });
    }
    let mut reported = Vec::new();
    for raw in &request.reports {
        let file = raw.file_ends()?.here;
        let read = port.report(&text_of(&file)?);
        reported.extend(read.map_err(|why| CoverageError::Unreadable(format!("{} 를 읽을 수 없다: {why}", file.as_path().display())))?);
    }
    let measured = matched(&workspace, &sources, &reported)?;
    let mut files = Vec::new();
    let mut unmeasured = Vec::new();
    for source in &sources {
        match measured.get(source.path.as_str()) {
            Some(lines) => files.push(MeasuredFile {
                path: source.path.clone(),
                group: source.group,
                lines: *lines,
            }),
            None if runs(source.lang, &text_of(&source.file)?) => unmeasured.push(source.path.clone()),
            None => {}
        }
    }
    match (files.iter().any(|file| file.lines.total > 0), unmeasured.is_empty()) {
        (_, true) => Ok(Coverage { files }),
        (true, false) => Err(CoverageError::Unmeasured(unmeasured)),
        (false, false) => Err(CoverageError::NoReport),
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
            let left_out = kind == SourceFile::Manifest
                || path.ends_with(".d.ts")
                || path.ends_with(".kts")
                || is_test_file(lang, &segments.joined())
                || declared.generated.iter().any(|pattern| pattern.matches(&path))
                || rule.is_some_and(|rule| rule.excludes(&path));
            if !left_out {
                let group = group_of(&segments, workspace, index);
                found.push(Source { file, path, lang, group });
            }
        }
    }
    Ok(found)
}

/// 자리가 틀린 파일은 구조 검사가 알린다. 여기서는 전체에만 센다.
fn group_of(segments: &Segments, workspace: &Workspace, index: usize) -> Option<Group> {
    let lang = &workspace.declared.roots.get(index)?.lang;
    Group::of(&locate_file(segments, &workspace.declared, lang).ok()?)
}

/// 소스마다의 줄 수. 같은 파일을 여러 보고서가 말하면 가장 많이 덮은 것 하나를 쓴다. 더하면 줄을 두 번 센다.
fn matched<'s>(workspace: &Workspace, sources: &'s [Source], reported: &[Reported]) -> Result<BTreeMap<&'s str, Lines>, CoverageError> {
    let mut measured: BTreeMap<&str, Lines> = BTreeMap::new();
    for report in reported {
        let shown = report.path.replace('\\', "/");
        let shown = shown.strip_prefix("./").unwrap_or(&shown);
        let absolute = shown.starts_with('/') || shown.get(1..3) == Some(":/");
        let found: Vec<&Source> = if absolute {
            // 도구는 링크를 푼 경로를 적기도 한다(macOS 의 /tmp 와 /private/tmp).
            let Ok(ends) = RawPath::new(shown).file_ends() else { continue };
            let here: Vec<String> = ends
                .each()
                .map(|file| workspace.config_dir.report_path(file.as_path()).as_str().to_owned())
                .collect();
            sources.iter().filter(|source| here.contains(&source.path)).collect()
        } else {
            let tail = format!("/{shown}");
            let exact = sources.iter().filter(|source| source.path == shown);
            let below = sources.iter().filter(|source| source.path.ends_with(&tail));
            let exact: Vec<&Source> = exact.collect();
            if exact.is_empty() { below.collect() } else { exact }
        };
        match found.as_slice() {
            [] => {}
            [source] => {
                let best = measured.entry(source.path.as_str()).or_insert(report.lines);
                if report.lines.covered > best.covered {
                    *best = report.lines;
                }
            }
            [first, second, ..] => {
                return Err(CoverageError::Unreadable(format!(
                    "보고서의 '{shown}' 이 {} 인지 {} 인지 알 수 없다. 도구가 절대 경로를 적게 한다",
                    first.path, second.path
                )));
            }
        }
    }
    Ok(measured)
}
