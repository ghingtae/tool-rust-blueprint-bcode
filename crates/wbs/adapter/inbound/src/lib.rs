//! 엑셀 WBS 의 adapter/inbound. 명령줄 인자를 유스케이스의 입력으로 옮기고, 결과를 출력과 종료 코드로 옮긴다.

use std::ffi::OsString;
use std::io::{self, Write};

use wbs_application::{MakeBook, Request};

/// `bcode wbs` 의 종료 코드.
pub const PASSED: u8 = 0;
pub const FAILED: u8 = 1;
pub const BAD_USAGE: u8 = 2;

const USAGE: &str = "쓰는 법: bcode wbs xlsx <tasks.md> <만들 파일.xlsx> [일정.json]";

fn parse(args: Vec<OsString>) -> Option<Request> {
    let mut args = args.into_iter();
    if args.next()? != "xlsx" {
        return None;
    }
    let request = Request {
        tasks: args.next()?.into(),
        book: args.next()?.into(),
        schedule: args.next().map(Into::into),
    };
    args.next().is_none().then_some(request)
}

/// `args` 는 `wbs` 다음의 인자다.
pub fn wbs(args: Vec<OsString>, usecase: &MakeBook<'_>, out: &mut dyn Write, err: &mut dyn Write) -> io::Result<u8> {
    let Some(request) = parse(args) else {
        writeln!(err, "{USAGE}")?;
        return Ok(BAD_USAGE);
    };
    let made = match usecase.make(&request) {
        Ok(made) => made,
        Err(why) => {
            writeln!(err, "wbs: {why}")?;
            return Ok(FAILED);
        }
    };
    // 사람에게 자리를 알릴 수 있게 전체 경로로 쓴다.
    writeln!(out, "{}", std::path::absolute(&request.book)?.display())?;
    writeln!(out, "작업 {}개, 기다리는 것 {}개, 끝난 것 {}개", made.tasks, made.waits, made.done)?;
    writeln!(out, "시트 {}", made.sheets.join(", "))?;
    if !made.dated {
        writeln!(out, "시작과 끝이 없어 일정표를 만들지 않았다")?;
    }
    Ok(PASSED)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_or_three_files_are_given() {
        let read = |args: &[&str]| parse(args.iter().map(OsString::from).collect());
        assert_eq!(Some(None), read(&["xlsx", "a.md", "b.xlsx"]).map(|one| one.schedule));
        assert_eq!(
            Some(Some("c.json".into())),
            read(&["xlsx", "a.md", "b.xlsx", "c.json"]).map(|one| one.schedule)
        );
        for wrong in [
            &[][..],
            &["xlsx"],
            &["xlsx", "a.md"],
            &["csv", "a.md", "b.csv"],
            &["xlsx", "a.md", "b.xlsx", "c.json", "d"],
        ] {
            assert_eq!(None, read(wrong), "{wrong:?}");
        }
    }
}
