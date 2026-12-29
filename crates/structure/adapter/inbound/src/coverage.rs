//! `bcode coverage`. 커밋 전 검사가 테스트를 돌린 뒤 부른다.

use std::ffi::OsString;
use std::io::{self, Write};
use std::path::PathBuf;

use core_platform::RawPath;
use structure_application::port::{ConfigPort, CoveragePort};
use structure_application::{Coverage, CoverageError, CoverageRequest, RULE_FILE, measure, rule};
use structure_domain::{CoverageRule, MeasuredFile, by_group};

use crate::{BAD_USAGE, FAILED, PASSED};

/// 비어 있는 파일을 몇 개까지 보이는가.
const SHOWN_FILES: usize = 10;
/// 바닥보다 이만큼(0.1% 단위) 오르면 바닥을 올리자고 알린다.
const WORTH_RAISING: u16 = 10;

const USAGE: &str = "쓰는 법:
  bcode coverage check [--config PATH] REPORT...   기준과 견준다
  bcode coverage floor [--config PATH] REPORT...   지금 비율에서 시작하는 기준 파일의 글을 낸다";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Check,
    Floor,
}

/// 결과와 모자란 까닭은 stderr 로, `floor` 의 글은 stdout 으로 낸다.
pub fn coverage(
    args: Vec<OsString>,
    cwd: PathBuf,
    config: &dyn ConfigPort,
    port: &dyn CoveragePort,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> io::Result<u8> {
    let (action, request) = match parse(args, cwd) {
        Ok(parsed) => parsed,
        Err(e) => {
            writeln!(err, "bcode coverage: {e}\n{USAGE}")?;
            return Ok(BAD_USAGE);
        }
    };
    let measured = rule(config, port, &request).and_then(|rule| Ok((measure(config, port, rule.as_ref(), &request)?, rule)));
    let (coverage, rule) = match measured {
        Ok(measured) => measured,
        Err(e) => {
            unmeasured(&e, err)?;
            return Ok(FAILED);
        }
    };
    if action == Action::Floor {
        write!(out, "{}", floor(&coverage))?;
        return Ok(PASSED);
    }
    match rule {
        Some(rule) => judged(&coverage, &rule, err),
        None => {
            writeln!(err, "커버리지: {RULE_FILE} 가 없어 견줄 기준이 없다.")?;
            Ok(FAILED)
        }
    }
}

fn parse(args: Vec<OsString>, cwd: PathBuf) -> Result<(Action, CoverageRequest), lexopt::Error> {
    let mut parser = lexopt::Parser::from_args(args);
    let mut action = None;
    let mut request = CoverageRequest {
        cwd: RawPath::new(cwd.clone()),
        config: None,
        reports: Vec::new(),
    };
    while let Some(arg) = parser.next()? {
        match arg {
            lexopt::Arg::Long("config") => request.config = Some(RawPath::new(cwd.join(parser.value()?))),
            lexopt::Arg::Value(word) if action.is_none() => {
                action = Some(match word.to_str() {
                    Some("check") => Action::Check,
                    Some("floor") => Action::Floor,
                    _ => return Err(format!("check 나 floor 를 적는다: {}", word.display()).into()),
                });
            }
            lexopt::Arg::Value(report) => request.reports.push(RawPath::new(cwd.join(report))),
            other => return Err(other.unexpected()),
        }
    }
    Ok((action.ok_or("check 나 floor 를 적는다")?, request))
}

fn unmeasured(error: &CoverageError, err: &mut dyn Write) -> io::Result<()> {
    writeln!(err, "커버리지: 재지 못했다. {error}.")?;
    match error {
        CoverageError::Unmeasured(files) => {
            for file in files.iter().take(SHOWN_FILES) {
                writeln!(err, "  {file}")?;
            }
            if let Some(more) = files.len().checked_sub(SHOWN_FILES).filter(|more| *more > 0) {
                writeln!(err, "  그 밖에 {more}개")?;
            }
            writeln!(
                err,
                "테스트가 부르지 않은 파일도 세도록 커버리지 도구를 설정한다. 이 컴퓨터에서 잴 수 없는 파일이면 {RULE_FILE} 의 exclude 에 적는다(사람이 승인한다)."
            )
        }
        CoverageError::NoReport => writeln!(
            err,
            ".githooks/commands.sh 의 테스트 명령이 보고서를 \"$BCODE_COVERAGE\" 폴더에 만들게 한다. 언어마다의 명령은 setup 스킬의 커버리지 안내에 있다."
        ),
        _ => Ok(()),
    }
}

fn judged(coverage: &Coverage, rule: &CoverageRule, err: &mut dyn Write) -> io::Result<u8> {
    let groups = by_group(&coverage.files);
    if groups.is_empty() {
        writeln!(err, "커버리지: 아직 잴 코드가 없다.")?;
        return Ok(PASSED);
    }
    writeln!(err, "커버리지(테스트가 지나간 줄):")?;
    let (mut short, mut risen) = (Vec::new(), false);
    for group in &groups {
        let (now, needed) = (group.lines.percent(), rule.needed(group.group));
        let enough = group.enough(rule);
        let mark = if enough { "통과" } else { "모자람" };
        writeln!(err, "  {mark} {} {now}% (기준 {needed}%)", group.group.label())?;
        if !enough {
            short.push(group.group);
        }
        risen |= rule.has_floor(group.group) && now.tenths() >= needed.tenths().saturating_add(WORTH_RAISING);
    }
    if short.is_empty() {
        if risen {
            writeln!(
                err,
                "바닥으로 적어 둔 비율보다 올랐다. {RULE_FILE} 의 [floor] 를 올리면 다시 내려가지 않는다."
            )?;
        }
        return Ok(PASSED);
    }
    // 모자란 묶음의 파일만 보인다. 전체만 모자라면 모든 파일이 후보다.
    let whole = short.iter().all(|group| *group == structure_domain::Group::Total);
    let mut empty: Vec<&MeasuredFile> = coverage.files.iter().filter(|file| file.lines.missed() > 0).collect();
    empty.retain(|file| whole || file.group.is_some_and(|group| short.contains(&group)));
    empty.sort_by(|a, b| b.lines.missed().cmp(&a.lines.missed()).then_with(|| a.path.cmp(&b.path)));
    writeln!(err, "가장 많이 빈 파일:")?;
    for file in empty.iter().take(SHOWN_FILES) {
        writeln!(
            err,
            "  {} {}% ({}줄이 비었다)",
            file.path,
            file.lines.percent(),
            file.lines.missed()
        )?;
    }
    writeln!(err, "테스트를 더해 비율을 올린다. 기준을 낮추거나 파일을 빼는 것은 사람이 정한다.")?;
    Ok(FAILED)
}

/// 지금 기준에 모자란 묶음만 바닥을 적는다. 나머지는 처음부터 기준을 지킨다.
fn floor(coverage: &Coverage) -> String {
    let mut text = "# 테스트가 덮어야 하는 줄의 비율(%). 전체와 자리(계층)마다 지킨다. 고치려면 사람이 승인한다.\nminimum = 80\n# 세지 않을 파일. 도구가 만든 코드처럼 사람이 쓰지 않은 것만 적는다.\nexclude = []\n".to_owned();
    let short: Vec<_> = by_group(&coverage.files)
        .into_iter()
        .filter(|group| !group.enough(&CoverageRule::default()))
        .collect();
    if !short.is_empty() {
        text.push_str("\n# 켤 때의 비율. 이 아래로 내려가면 멈춘다. 80 에 닿을 때까지 올려 가고, 닿으면 줄을 지운다.\n[floor]\n");
        for group in short {
            text.push_str(&format!("{} = {}\n", group.group.key(), group.lines.percent()));
        }
    }
    text
}
