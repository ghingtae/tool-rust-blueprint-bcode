//! 엑셀 WBS 의 조립. outbound 의 구현을 application 의 포트에 꽂고 inbound 에 넘긴다. 업무 판단을 두지 않는다.

use std::ffi::OsString;
use std::io;

use wbs_application::MakeBook;
use wbs_outbound::{ExcelBook, JsonSchedule, LocalClock, MarkdownList};

/// `bcode wbs` 를 돌리고 종료 코드를 돌려준다. `args` 는 `wbs` 다음의 인자다.
pub fn wbs_command(args: Vec<OsString>) -> u8 {
    let usecase = MakeBook {
        lists: &MarkdownList,
        schedules: &JsonSchedule,
        clock: &LocalClock,
        books: &ExcelBook,
    };
    let (mut out, mut err) = (io::stdout().lock(), io::stderr().lock());
    // 결과를 쓰지 못했으면 성공이라고 말할 수 없다.
    wbs_inbound::wbs(args, &usecase, &mut out, &mut err).unwrap_or(wbs_inbound::FAILED)
}
