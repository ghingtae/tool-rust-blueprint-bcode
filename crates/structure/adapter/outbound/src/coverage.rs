//! 언어마다 다른 도구가 낸 커버리지 보고서를 읽는다. LCOV, llvm-cov 와 xccov 의 JSON, JaCoCo 의 XML.

use std::collections::{BTreeMap, BTreeSet};

use quick_xml::events::{BytesStart, Event};
use serde::Deserialize;
use structure_application::port::{Reported, ReportedAt};
use structure_domain::{Hits, Lines, Lost, RawCoverageRule};
use toml::Value;

use crate::config::table;

pub(crate) fn rule(text: &str) -> Result<RawCoverageRule, String> {
    let table = table(text)?;
    #[allow(clippy::cast_precision_loss)] // 0 부터 100 까지만 쓴다.
    let number = |value: &Value| value.as_float().or_else(|| value.as_integer().map(|n| n as f64));
    let floor = match table.get("floor") {
        None => Vec::new(),
        Some(Value::Table(floor)) => floor.iter().map(|(key, value)| (key.clone(), number(value))).collect(),
        Some(_) => return Err("floor 는 [floor] 표로 적는다".to_owned()),
    };
    Ok(RawCoverageRule {
        keys: table.keys().cloned().collect(),
        minimum: table.get("minimum").map(number),
        exclude: match table.get("exclude") {
            None => Some(Vec::new()),
            Some(value) => crate::config::strings(value),
        },
        floor,
    })
}

pub(crate) fn report(text: &str) -> Result<Vec<Reported>, String> {
    let start = text.trim_start();
    if start.starts_with('{') {
        json(start)
    } else if start.starts_with('<') {
        jacoco(start)
    } else if start.lines().any(|line| line.starts_with("SF:")) {
        lcov(start)
    } else {
        Err("아는 모양의 커버리지 보고서가 아니다(LCOV, llvm-cov 나 xccov 의 JSON, JaCoCo 의 XML)".to_owned())
    }
}

/// LCOV 가 한 파일에 적은 것.
#[derive(Default)]
struct Record<'a> {
    lines: BTreeMap<u64, bool>,
    /// 함수와 분기가 시작하는 줄. Vitest 는 `export default JSON.parse(a ?? b)` 에 분기만 적고 줄은 0 이라고 한다.
    starts: BTreeMap<u64, bool>,
    functions: BTreeMap<&'a str, u64>,
    lost: Option<Lost>,
    /// 읽지 못한 함수나 분기. 줄이 있으면 쓰지 않으므로 줄이 없을 때만 실패다.
    unread: Option<&'a str>,
}

impl<'a> Record<'a> {
    /// 함수(`FN`, `FNDA`)와 분기(`BRDA`).
    fn read_start(&mut self, line: &'a str) {
        let number = |text: Option<&str>| text.and_then(|n| n.parse::<u64>().ok());
        let (kind, data) = line.split_once(':').unwrap_or((line, ""));
        let mut parts = data.split(',');
        match kind {
            "FN" => match (number(parts.next()), parts.next_back()) {
                (Some(at), Some(name)) if !name.is_empty() => {
                    self.functions.insert(name, at);
                    self.starts.entry(at).or_default();
                }
                _ => self.unread = Some(line),
            },
            "FNDA" => {
                let Some(times) = number(parts.next()) else {
                    self.unread = Some(line);
                    return;
                };
                // 어디서 시작하는지 모르는 함수를 넘기면 잴 것이 없는 파일로 보인다.
                match parts.next().and_then(|name| self.functions.get(name)) {
                    Some(at) => *self.starts.entry(*at).or_default() |= times > 0,
                    None => self.unread = Some(line),
                }
            }
            // 줄, 묶음, 가지, 횟수. 부르지 않은 함수의 가지는 횟수가 `-` 다.
            "BRDA" => match (
                number(parts.next()),
                data.split(',').filter(|part| !part.is_empty()).count() > 3,
                parts.next_back(),
            ) {
                (Some(at), true, Some("-")) => {
                    self.starts.entry(at).or_default();
                }
                (Some(at), true, times) if number(times).is_some() => {
                    *self.starts.entry(at).or_default() |= number(times) != Some(0);
                }
                _ => self.unread = Some(line),
            },
            _ => {}
        }
    }
}

/// Rust 와 Swift 의 llvm-cov 는 같은 줄을 함수마다 따로 세어 멀쩡한 보고서에서도 `LF` 가 더 크다. 소스가 다른 언어의 이름을 가진 링크여도 그렇다.
fn by_llvm(path: &str) -> bool {
    [".rs", ".swift"].iter().any(|end| path.ends_with(end))
}

/// 한 파일이 여러 번 나올 수 있다(테스트 실행마다 하나). 줄마다 한 번이라도 지나갔으면 덮은 것이다.
fn lcov(text: &str) -> Result<Vec<Reported>, String> {
    let mut files: BTreeMap<&str, Record> = BTreeMap::new();
    let mut current = None;
    // 지금 파일에서 읽은 `DA` 의 줄들과, 모든 줄의 수라고 적은 `LF`. 줄이 모자라면 비어 있던 줄이 빠져 다 덮은 것처럼 보인다.
    let (mut listed, mut total) = (BTreeSet::new(), None);
    for line in text.lines() {
        if let Some(path) = line.strip_prefix("SF:") {
            if current.is_some() {
                return Err(format!("LCOV 의 앞 파일이 끝나지 않았는데 다음 파일이 나온다: {path}"));
            }
            files.entry(path).or_default();
            current = Some(path);
            listed.clear();
            total = None;
        } else if line == "end_of_record" {
            // 합계를 줄보다 먼저 적는 도구도 있을 수 있어 끝에서 견준다.
            let ended = current.take().filter(|path| !by_llvm(path)).and_then(|path| files.get_mut(path));
            if let (Some(record), Some(told)) = (ended, total.take().filter(|told| *told > listed.len())) {
                record.lost = Some(Lost {
                    told,
                    listed: listed.len(),
                });
            }
        } else if let Some(data) = line.strip_prefix("DA:") {
            let mut parts = data.split(',');
            let number = parts.next().and_then(|n| n.parse::<u64>().ok());
            // 큰 횟수를 1e+06 처럼 적는 도구가 있다.
            let hits = parts.next().and_then(|n| n.parse::<f64>().ok());
            let (Some(record), Some(number), Some(hits)) = (current.and_then(|path| files.get_mut(path)), number, hits) else {
                return Err(format!("LCOV 의 줄을 읽지 못했다: {line}"));
            };
            *record.lines.entry(number).or_default() |= hits > 0.0;
            listed.insert(number);
        } else if let Some(count) = line.strip_prefix("LF:") {
            let count: usize = count.trim().parse().map_err(|_| format!("LCOV 의 줄을 읽지 못했다: {line}"))?;
            total = total.max(Some(count));
        } else if let Some(record) = current.and_then(|path| files.get_mut(path)) {
            record.read_start(line);
        }
    }
    if current.is_some() {
        return Err("LCOV 가 중간에서 끊겼다".to_owned());
    }
    if let Some(line) = files
        .values()
        .filter(|record| record.lines.is_empty())
        .find_map(|record| record.unread)
    {
        return Err(format!("LCOV 의 줄을 읽지 못했다: {line}"));
    }
    let files = files.into_iter().map(|(path, record)| Reported {
        at: ReportedAt::Path(path.to_owned()),
        hits: Hits::by_line(if record.lines.is_empty() { record.starts } else { record.lines }, record.lost),
    });
    Ok(files.collect())
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Json {
    /// `llvm-cov export`. `swift test --enable-code-coverage` 가 만든다.
    Llvm { data: Vec<LlvmExport> },
    /// `xccov view --report --json`.
    Xcode { targets: Vec<XcodeTarget> },
}

#[derive(Deserialize)]
struct LlvmExport {
    files: Vec<LlvmFile>,
}

#[derive(Deserialize)]
struct LlvmFile {
    filename: String,
    summary: LlvmSummary,
}

#[derive(Deserialize)]
struct LlvmSummary {
    lines: LlvmLines,
}

#[derive(Deserialize)]
struct LlvmLines {
    count: u64,
    covered: u64,
}

#[derive(Deserialize)]
struct XcodeTarget {
    files: Vec<XcodeFile>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct XcodeFile {
    path: String,
    covered_lines: u64,
    executable_lines: u64,
}

fn json(text: &str) -> Result<Vec<Reported>, String> {
    let of = |path: String, covered, total| {
        if covered > total {
            return Err(format!("덮은 줄이 모든 줄보다 많다: {path}"));
        }
        Ok(Reported {
            at: ReportedAt::Path(path),
            hits: Hits::counts(Lines { covered, total }),
        })
    };
    let read = serde_json::from_str(text).map_err(|_| "llvm-cov 나 xccov 의 JSON 이 아니다".to_owned())?;
    match read {
        Json::Llvm { data } => {
            let files = data.into_iter().flat_map(|export| export.files);
            files
                .map(|file| of(file.filename, file.summary.lines.covered, file.summary.lines.count))
                .collect()
        }
        Json::Xcode { targets } => {
            let files = targets.into_iter().flat_map(|target| target.files);
            files.map(|file| of(file.path, file.covered_lines, file.executable_lines)).collect()
        }
    }
}

/// `<package name="com/shop"><sourcefile name="Order.kt"><line nr="3" mi="0" ci="4"/>`. `ci` 는 지나간 명령의 수다.
fn jacoco(text: &str) -> Result<Vec<Reported>, String> {
    let broken = |e: &dyn std::fmt::Display| format!("JaCoCo 의 XML 을 읽지 못했다: {e}");
    let mut reader = quick_xml::Reader::from_str(text);
    let (mut package, mut file, mut found) = (String::new(), None::<(ReportedAt, BTreeMap<u64, bool>)>, Vec::new());
    let (mut depth, mut is_report) = (0_u32, false);
    loop {
        let event = reader.read_event().map_err(|e| broken(&e))?;
        let (tag, empty) = match &event {
            Event::Start(tag) => (tag, false),
            Event::Empty(tag) => (tag, true),
            Event::End(tag) => {
                depth = depth.saturating_sub(1);
                if tag.name().as_ref() == b"sourcefile" {
                    found.extend(file.take().map(|(at, lines)| Reported {
                        at,
                        hits: Hits::by_line(lines, None),
                    }));
                }
                continue;
            }
            Event::Eof => break,
            _ => continue,
        };
        depth += u32::from(!empty);
        match tag.name().as_ref() {
            b"report" => is_report = true,
            b"package" => package = attribute(tag, "name")?.replace('/', "."),
            // 줄 정보가 없는 파일은 `<sourcefile name="A.java"/>` 로 끝난다.
            b"sourcefile" if !empty => {
                let name = attribute(tag, "name")?;
                let package = package.clone();
                file = Some((ReportedAt::Package { package, name }, BTreeMap::new()));
            }
            b"line" => {
                let number = |name: &str| attribute(tag, name)?.parse::<u64>().map_err(|e| broken(&e));
                let (at, covered) = (number("nr")?, number("ci")? > 0);
                if let Some((_, lines)) = &mut file {
                    lines.insert(at, covered);
                }
            }
            _ => {}
        }
    }
    if !is_report {
        return Err("JaCoCo 의 XML 이 아니다".to_owned());
    }
    if depth > 0 {
        return Err("JaCoCo 의 XML 이 중간에서 끊겼다".to_owned());
    }
    Ok(found)
}

fn attribute(tag: &BytesStart<'_>, name: &str) -> Result<String, String> {
    let missing = || format!("JaCoCo 의 {} 에 {name} 이 없다", String::from_utf8_lossy(tag.name().as_ref()));
    let found = tag.try_get_attribute(name).map_err(|e| e.to_string())?.ok_or_else(missing)?;
    Ok(found.unescape_value().map_err(|e| e.to_string())?.into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Vec<(String, u64, u64)> {
        let files = report(text).unwrap();
        let counted = files.into_iter().map(|f| {
            let path = match f.at {
                ReportedAt::Path(path) => path,
                ReportedAt::Package { package, name } => format!("{package} {name}"),
            };
            (path, f.hits.lines())
        });
        counted.map(|(path, lines)| (path, lines.covered, lines.total)).collect()
    }

    #[test]
    fn a_line_covered_by_any_run_is_covered() {
        let text = "TN:\nSF:src/a.ts\nDA:1,1\nDA:2,0\nend_of_record\nSF:src/a.ts\nDA:2,1e+06\nDA:3,0,abc\nend_of_record\n";
        assert_eq!(vec![("src/a.ts".to_owned(), 2, 3)], read(text));
    }

    #[test]
    fn a_report_cut_in_the_middle_is_an_error() {
        assert!(report("SF:a.py\nDA:1,1\n").is_err());
        // 줄이 0 이어도 함수와 분기가 있으면 그것으로 안다. 줄이 있으면 줄만 센다.
        for (text, covered, total) in [
            ("FN:1,f\nFNDA:0,f\nLF:0\nBRDA:3,0,0,0\nBRDA:3,0,1,-\n", 0, 2),
            ("FN:1,f\nFN:2,g\nFNDA:2,f\nFNDA:0,g\nBRDA:3,0,0,0\nBRDA:3,0,1,4\n", 2, 3),
            ("FN:1,f\nFNDA:0,f\nBRDA:3,0,0,0\nDA:2,1\n", 1, 1),
            ("FN:1,f\nFNDA:1,f\nBRDA:3,0,0,-\n", 1, 2),
            ("LF:0\nBRF:0\n", 0, 0),
        ] {
            let found = report(&format!("SF:a.ts\n{text}end_of_record\n")).unwrap();
            assert_eq!(Lines { covered, total }, found[0].hits.lines(), "{text}");
        }
        // 줄이 0 이면 함수와 분기가 결과가 된다. 읽지 못하고 넘기면 재지 않은 파일이 빠진다.
        for broken in [
            "FN:f\n",
            "FN:\n",
            "FN:1\n",
            "FN:1,\n",
            "FN:1,f\nFNDA:a,f\n",
            "FNDA:0,f\n",
            "FN:1,f\nFNDA:1\n",
            "BRDA:1,,,1\n",
            "BRDA:1,0,,1\n",
            "BRDA:a,0,0,1\n",
            "BRDA:1,0,1\n",
            "BRDA:1,0,0,a\n",
        ] {
            assert!(report(&format!("SF:a.ts\n{broken}LF:0\nend_of_record\n")).is_err(), "{broken}");
            assert!(report(&format!("SF:a.ts\n{broken}DA:1,1\nend_of_record\n")).is_ok(), "{broken}");
        }
        assert!(report("SF:a.py\nDA:1\nend_of_record\n").is_err());
        assert!(report("SF:a.py\nDA:1,1\nSF:b.py\nDA:1,1\nend_of_record\n").is_err());
        assert!(report(r#"{"data":[{"files":[{"filename":"a"}]}]}"#).is_err());
        assert!(report("").is_err());
        assert!(report("<html></html>").is_err());
        let line = r#"<line nr="1" mi="0" ci="1"/>"#;
        for broken in [
            format!(r#"<report><package name=""><sourcefile name="A.kt">{line}</sourcefile>"#),
            format!(r#"<report><package name=""><sourcefile name="A.kt">{line}</report>"#),
            format!(r#"<report><package name=""><sourcefile>{line}</sourcefile></package></report>"#),
            r#"<report><package name=""><sourcefile name="A.kt"><line nr="1"/></sourcefile></package></report>"#.to_owned(),
            "<report><package></package></report>".to_owned(),
        ] {
            assert!(report(&broken).is_err(), "{broken}");
        }
        assert!(report(r#"{"targets":[{"files":[{"path":"a","coveredLines":7,"executableLines":1}]}]}"#).is_err());
    }

    #[test]
    fn swift_and_xcode_reports_are_read() {
        let llvm = r#"{"data":[{"files":[{"filename":"/r/a.swift","segments":[],"summary":{"lines":{"count":6,"covered":5,"percent":83.3}}}]}],"type":"llvm.coverage.json.export"}"#;
        assert_eq!(vec![("/r/a.swift".to_owned(), 5, 6)], read(llvm));
        let xcode = r#"{"coveredLines":1,"targets":[{"name":"App","files":[{"path":"/r/b.swift","coveredLines":1,"executableLines":4,"lineCoverage":0.25}]}]}"#;
        assert_eq!(vec![("/r/b.swift".to_owned(), 1, 4)], read(xcode));
    }

    #[test]
    fn the_lines_of_a_jacoco_file_are_read() {
        let text = r#"<?xml version="1.0"?><!DOCTYPE report PUBLIC "-//JACOCO//DTD Report 1.1//EN" "report.dtd"><report name="x"><package name="com/shop"><class name="com/shop/A" sourcefilename="A.kt"><method name="f"><counter type="LINE" missed="9" covered="9"/></method></class><sourcefile name="Empty.kt"/><sourcefile name="A&amp;B.kt"><line nr="1" mi="0" ci="3" mb="0" cb="0"/><line nr="2" mi="1" ci="0" mb="0" cb="0"/><counter type="LINE" missed="1" covered="1"/></sourcefile></package></report>"#;
        assert_eq!(vec![("com.shop A&B.kt".to_owned(), 1, 2)], read(text));
    }

    #[test]
    fn the_rule_file_is_read_as_written() {
        let raw = rule("minimum = 80\nexclude = [\"**/Gen.swift\"]\n[floor]\ntotal = 37.2\napp = \"x\"\n").unwrap();
        assert_eq!(Some(Some(80.0)), raw.minimum);
        assert_eq!(vec![("app".to_owned(), None), ("total".to_owned(), Some(37.2))], raw.floor);
        assert_eq!(None, rule("exclude = \"a\"\n").unwrap().exclude);
    }
}
