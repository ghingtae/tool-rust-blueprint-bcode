//! 언어마다 다른 도구가 낸 커버리지 보고서를 읽는다. LCOV, llvm-cov 와 xccov 의 JSON, JaCoCo 의 XML.

use std::collections::BTreeMap;

use regex::Regex;
use serde::Deserialize;
use structure_application::port::Reported;
use structure_domain::{Lines, RawCoverageRule};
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

/// 한 파일이 여러 번 나올 수 있다(테스트 실행마다 하나). 줄마다 한 번이라도 지나갔으면 덮은 것이다.
fn lcov(text: &str) -> Result<Vec<Reported>, String> {
    let mut files: BTreeMap<&str, BTreeMap<u64, bool>> = BTreeMap::new();
    let mut current = None;
    for line in text.lines() {
        if let Some(path) = line.strip_prefix("SF:") {
            files.entry(path).or_default();
            current = Some(path);
        } else if line == "end_of_record" {
            current = None;
        } else if let Some(data) = line.strip_prefix("DA:") {
            let mut parts = data.split(',');
            let number = parts.next().and_then(|n| n.parse::<u64>().ok());
            // 큰 횟수를 1e+06 처럼 적는 도구가 있다.
            let hits = parts.next().and_then(|n| n.parse::<f64>().ok());
            let (Some(lines), Some(number), Some(hits)) = (current.and_then(|path| files.get_mut(path)), number, hits) else {
                return Err(format!("LCOV 의 줄을 읽지 못했다: {line}"));
            };
            *lines.entry(number).or_default() |= hits > 0.0;
        }
    }
    if current.is_some() {
        return Err("LCOV 가 중간에서 끊겼다".to_owned());
    }
    let count = |n: usize| u64::try_from(n).unwrap_or(u64::MAX);
    let files = files.into_iter().map(|(path, lines)| Reported {
        path: path.to_owned(),
        lines: Lines {
            covered: count(lines.values().filter(|hit| **hit).count()),
            total: count(lines.len()),
        },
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
    let of = |path, covered, total| Reported {
        path,
        lines: Lines { covered, total },
    };
    let read = serde_json::from_str(text).map_err(|_| "llvm-cov 나 xccov 의 JSON 이 아니다".to_owned())?;
    Ok(match read {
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
    })
}

/// `<package name="com/shop"><sourcefile name="Order.kt"><counter type="LINE" missed="1" covered="2"/>`.
/// class 와 method 에도 같은 counter 가 있어 sourcefile 안의 것만 센다.
fn jacoco(text: &str) -> Result<Vec<Reported>, String> {
    let tags = Regex::new(r#"<(/?)(package|sourcefile|counter)\b([^>]*)>"#).map_err(|e| e.to_string())?;
    let attributes = Regex::new(r#"(\w+)="([^"]*)""#).map_err(|e| e.to_string())?;
    if !text.contains("<report") {
        return Err("JaCoCo 의 XML 이 아니다".to_owned());
    }
    if !text.trim_end().ends_with("</report>") {
        return Err("JaCoCo 의 XML 이 중간에서 끊겼다".to_owned());
    }
    let (mut package, mut file, mut found) = (String::new(), None::<String>, Vec::new());
    for tag in tags.captures_iter(text) {
        let part = |index: usize| tag.get(index).map_or("", |m| m.as_str());
        let value = |name: &str| {
            let mut all = attributes.captures_iter(part(3));
            all.find(|pair| pair.get(1).is_some_and(|key| key.as_str() == name))
                .and_then(|pair| pair.get(2).map(|value| value.as_str().to_owned()))
        };
        let named = || value("name").ok_or_else(|| format!("JaCoCo 의 {} 에 name 이 없다", part(2)));
        match (part(1), part(2)) {
            ("/", "sourcefile") => file = None,
            ("", "package") => package = named()?,
            // 줄 정보가 없는 파일은 `<sourcefile name="A.java"/>` 로 끝난다.
            ("", "sourcefile") if !part(3).ends_with('/') => file = Some(named()?),
            ("", "counter") if value("type").as_deref() == Some("LINE") => {
                let Some(name) = &file else { continue };
                let number = |key: &str| value(key).and_then(|n| n.parse::<u64>().ok());
                let (Some(missed), Some(covered)) = (number("missed"), number("covered")) else {
                    return Err(format!("JaCoCo 의 줄 수를 읽지 못했다: {name}"));
                };
                found.push(Reported {
                    path: if package.is_empty() {
                        name.clone()
                    } else {
                        format!("{package}/{name}")
                    },
                    lines: Lines {
                        covered,
                        total: missed.saturating_add(covered),
                    },
                });
            }
            _ => {}
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Vec<(String, u64, u64)> {
        let files = report(text).unwrap();
        files.into_iter().map(|f| (f.path, f.lines.covered, f.lines.total)).collect()
    }

    #[test]
    fn a_line_covered_by_any_run_is_covered() {
        let text = "TN:\nSF:src/a.ts\nDA:1,1\nDA:2,0\nend_of_record\nSF:src/a.ts\nDA:2,1e+06\nDA:3,0,abc\nend_of_record\n";
        assert_eq!(vec![("src/a.ts".to_owned(), 2, 3)], read(text));
    }

    #[test]
    fn a_report_cut_in_the_middle_is_an_error() {
        assert!(report("SF:a.py\nDA:1,1\n").is_err());
        assert!(report("SF:a.py\nDA:1\nend_of_record\n").is_err());
        assert!(report(r#"{"data":[{"files":[{"filename":"a"}]}]}"#).is_err());
        assert!(report("").is_err());
        assert!(report("<html></html>").is_err());
        let counter = r#"<counter type="LINE" missed="1" covered="1"/>"#;
        assert!(
            report(&format!(
                r#"<report><package name=""><sourcefile name="A.kt">{counter}</sourcefile>"#
            ))
            .is_err()
        );
        assert!(
            report(&format!(
                "<report><package name=\"\"><sourcefile>{counter}</sourcefile></package></report>"
            ))
            .is_err()
        );
        assert!(report("<report><package></package></report>").is_err());
    }

    #[test]
    fn swift_and_xcode_reports_are_read() {
        let llvm = r#"{"data":[{"files":[{"filename":"/r/a.swift","segments":[],"summary":{"lines":{"count":6,"covered":5,"percent":83.3}}}]}],"type":"llvm.coverage.json.export"}"#;
        assert_eq!(vec![("/r/a.swift".to_owned(), 5, 6)], read(llvm));
        let xcode = r#"{"coveredLines":1,"targets":[{"name":"App","files":[{"path":"/r/b.swift","coveredLines":1,"executableLines":4,"lineCoverage":0.25}]}]}"#;
        assert_eq!(vec![("/r/b.swift".to_owned(), 1, 4)], read(xcode));
    }

    #[test]
    fn only_the_file_counter_of_jacoco_counts() {
        let text = r#"<?xml version="1.0"?><report name="x"><package name="com/shop"><class name="com/shop/A" sourcefilename="A.kt"><method name="f"><counter type="LINE" missed="9" covered="9"/></method></class><sourcefile name="Empty.kt"/><sourcefile name="A.kt"><line nr="1"/><counter type="INSTRUCTION" missed="7" covered="7"/><counter type="LINE" missed="1" covered="3"/></sourcefile><counter type="LINE" missed="8" covered="8"/></package></report>"#;
        assert_eq!(vec![("com/shop/A.kt".to_owned(), 3, 4)], read(text));
    }

    #[test]
    fn the_rule_file_is_read_as_written() {
        let raw = rule("minimum = 80\nexclude = [\"**/Gen.swift\"]\n[floor]\ntotal = 37.2\napp = \"x\"\n").unwrap();
        assert_eq!(Some(Some(80.0)), raw.minimum);
        assert_eq!(vec![("app".to_owned(), None), ("total".to_owned(), Some(37.2))], raw.floor);
        assert_eq!(None, rule("exclude = \"a\"\n").unwrap().exclude);
    }
}
