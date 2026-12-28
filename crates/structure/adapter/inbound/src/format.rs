//! 검사 결과를 적는 모양. 사람과 훅이 보는 글이 기본이고, 빌드 도구에는 도구가 오류로 알아보는 꼴로 적는다.

use std::ffi::OsStr;
use std::path::Path;

use core_types::Violation;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Format {
    Text,
    /// 컴파일러처럼 `절대 경로:줄: error: 설명` 을 한 줄에 적는다. Xcode 같은 도구가 이 꼴을 오류 목록에 넣고 그 줄로 데려간다.
    Build,
}

impl Format {
    pub(crate) fn from_name(name: &OsStr) -> Result<Self, lexopt::Error> {
        if name == "build" {
            Ok(Self::Build)
        } else {
            Err(format!("--format 은 build 만 쓸 수 있다: {}", name.display()).into())
        }
    }

    /// `file` 은 위반한 파일의 절대 경로다.
    pub(crate) fn violation(self, violation: &Violation, file: &Path) -> String {
        if self == Self::Text {
            return violation.to_string();
        }
        let text = violation.rule.text();
        // 파일의 자리가 문제면 줄이 없다. 도구는 줄이 없으면 오류로 알아보지 못한다.
        let line = violation.line.map_or_else(|| "1".to_owned(), |line| line.to_string());
        let detail = one_line(&violation.detail);
        format!(
            "{}:{line}: error: [{}] {}. {detail}\n  규칙: {} (근거: {})\n  고치는 법: {}",
            file.display().to_string().replace(['\n', '\r'], " "),
            violation.rule,
            text.title,
            text.rule,
            text.doc,
            text.fix
        )
    }

    /// 검사하지 못한 이유.
    pub(crate) fn unchecked(self, reason: &str) -> String {
        match self {
            Self::Text => format!("archcheck: {reason}"),
            Self::Build => format!("error: {}", one_line(reason)),
        }
    }
}

/// 구문 해석기나 node 가 준 이유는 여러 줄일 수 있다. 도구는 첫 줄만 오류로 본다.
fn one_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}
