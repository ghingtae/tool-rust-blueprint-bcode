//! 엑셀 WBS 의 adapter/outbound. 바깥을 부르는 쪽. 할 일 목록(Markdown)과 일정(JSON)을 읽고, 날짜를 묻고, 엑셀을 쓴다.

mod book;
mod clock;
mod markdown;
mod schedule;
mod sheet;

use std::path::Path;

use unicode_normalization::UnicodeNormalization;

pub use book::ExcelBook;
pub use clock::LocalClock;
pub use markdown::MarkdownList;
pub use schedule::JsonSchedule;

/// 글을 읽는다. 엑셀에 적을 수 없는 글자(보이지 않는 제어 문자)는 처음부터 없애고, 자모로 풀린 한글은 모은다. 나중에 하면 번호가 겹치는지를 다르게 보고 '선행'을 알아보지 못한다.
fn text_of(file: &Path) -> Result<String, String> {
    let text = std::fs::read_to_string(file).map_err(|why| format!("{} 를 읽지 못했다: {why}", file.display()))?;
    Ok(clean(text.strip_prefix('\u{feff}').unwrap_or(&text)))
}

fn clean(text: &str) -> String {
    let kept = |c: &char| matches!(c, '\t' | '\n' | '\r') || !(c.is_control() && *c < ' ' || matches!(c, '\u{fffe}' | '\u{ffff}'));
    text.chars().filter(kept).nfc().collect()
}
