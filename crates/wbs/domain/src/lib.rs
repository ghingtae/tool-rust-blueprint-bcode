//! 엑셀 WBS 의 domain. 할 일 목록의 글을 작업으로 나누고, 일정을 더해 앞뒤가 맞는지 보고, 비중과 지연과 진척을 센다.
//! 파일, Markdown, JSON, 엑셀, 시계를 모른다. 읽지 못한 것은 버리지 않고 까닭([`Refused`])을 돌려준다. 말없이 빠지면 표가 계획과 달라진다.

mod calendar;
mod list;
mod plan;
mod progress;
mod sentence;

use std::fmt;

pub use calendar::{Day, DaysOff, WEEKDAYS};
pub use list::{Group, Item, Listed, OUT_OF_SCOPE, TaskList, is_out_of_scope, without_order};
pub use plan::{Given, GivenRequirement, GivenRisk, GivenTask, Plan, PlannedGroup, Requirement, Risk, Span, Status, TOO_MANY_DAYS, Task};
pub use progress::{Progress, Timeline, Verdict, half_up};
pub use sentence::{Id, Words};

/// 표를 만들 수 없는 까닭. 사람이 고칠 수 있게 무엇을 어떻게 적는지까지 쓴다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused(pub String);

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

macro_rules! refuse {
    ($($text:tt)*) => { Err($crate::Refused(format!($($text)*))) };
}
pub(crate) use refuse;
