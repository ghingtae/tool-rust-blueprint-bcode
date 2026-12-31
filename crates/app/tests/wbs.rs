//! `bcode wbs` 를 실행 파일로 돌려 종료 코드와 출력을 확인한다. 엑셀의 칸과 수식은 tests/test_wbs_xlsx.py 가 본다.

mod common;

use std::fs;
use std::path::Path;
use std::process::Output;

use common::{Check, bcode, stderr, stdout};

const TASKS: &str = "# 쿠폰\n\n기한: 봄\n\n## 1. 규칙 (PR 1)\n\n- [x] T1 계산. 끝: 테스트\n- [ ] T2 API. 선행 T1, X1\n- [ ] X1 문구(기획)\n\n## 범위 밖\n\n- 발급\n";
const SCHEDULE: &str = r#"{
  "info": {"작성": "2026-01-05"},
  "milestones": {"2026-01-09": "출시"},
  "tasks": {
    "T1": {"start": "2026-01-05", "end": "2026-01-06", "done": "2026-01-07", "output": "코드", "owner": "BE", "requirement": "PAY-01"},
    "T2": {"start": "2026-01-08", "end": "2026-01-09", "days": 3},
    "X1": {"impact": "화면", "response": "임시로 둔다"}
  },
  "requirements": [{"item": "PAY-02"}],
  "risks": [{"id": "R1", "text": "늦어진다"}]
}"#;

fn run(home: &Path, args: &[&str]) -> std::io::Result<Output> {
    bcode().arg("wbs").args(args).current_dir(home).output()
}

#[test]
fn a_book_is_made_and_told() -> Check {
    let home = tempfile::tempdir()?;
    fs::write(home.path().join("tasks.md"), TASKS)?;
    fs::write(home.path().join("schedule.json"), SCHEDULE)?;
    let made = run(home.path(), &["xlsx", "tasks.md", "표.xlsx", "schedule.json"])?;
    assert_eq!(Some(0), made.status.code(), "{}", stderr(&made));
    let said = stdout(&made);
    let mut lines = said.lines();
    let told = Path::new(lines.next().ok_or("출력이 없다")?);
    assert!(told.is_absolute() && told.ends_with("표.xlsx"), "{said}");
    assert_eq!(
        [
            "작업 2개, 기다리는 것 1개, 끝난 것 1개",
            "시트 안내, WBS, 일정표, 요구사항_대응, 외부대기_위험"
        ],
        lines.collect::<Vec<_>>()[..]
    );
    let book = fs::read(home.path().join("표.xlsx"))?;
    assert!(book.starts_with(b"PK"));

    // 사람이 적은 것이 있을 수 있어 덮어쓰지 않는다.
    let again = run(home.path(), &["xlsx", "tasks.md", "표.xlsx"])?;
    assert_eq!(Some(1), again.status.code());
    assert!(stderr(&again).contains("wbs: 이미 있는 파일이다"), "{}", stderr(&again));
    assert_eq!(book, fs::read(home.path().join("표.xlsx"))?);

    let plain = run(home.path(), &["xlsx", "tasks.md", "날짜없음.xlsx"])?;
    assert!(
        stdout(&plain).ends_with("시트 안내, WBS, 외부대기_위험\n시작과 끝이 없어 일정표를 만들지 않았다\n"),
        "{}",
        stdout(&plain)
    );
    Ok(())
}

#[test]
fn nothing_is_left_when_it_cannot_be_made() -> Check {
    let home = tempfile::tempdir()?;
    fs::write(home.path().join("tasks.md"), TASKS.replace("T2 API", "API"))?;
    for (code, why, args) in [
        (
            1,
            "tasks.md 의 8번째 줄을 작업으로 읽지 못했다",
            &["xlsx", "tasks.md", "표.xlsx"][..],
        ),
        (1, "없다.md 를 읽지 못했다", &["xlsx", "없다.md", "표.xlsx"]),
        (1, ".xlsx 로 끝난다", &["xlsx", "tasks.md", "표.csv"]),
        (2, "쓰는 법: bcode wbs xlsx", &["xlsx", "tasks.md"]),
        (2, "쓰는 법: bcode wbs xlsx", &[]),
    ] {
        let refused = run(home.path(), args)?;
        assert_eq!(Some(code), refused.status.code(), "{args:?}");
        assert!(stderr(&refused).contains(why), "{args:?}: {}", stderr(&refused));
        assert_eq!("", stdout(&refused));
    }
    let left: Vec<_> = fs::read_dir(home.path())?.collect::<Result<_, _>>()?;
    assert_eq!(1, left.len(), "{left:?}");

    fs::write(home.path().join("tasks.md"), TASKS)?;
    let nowhere = run(home.path(), &["xlsx", "tasks.md", "없는폴더/표.xlsx"])?;
    assert_eq!(Some(1), nowhere.status.code());
    assert!(stderr(&nowhere).contains("엑셀을 만들지 못했다"), "{}", stderr(&nowhere));
    Ok(())
}
