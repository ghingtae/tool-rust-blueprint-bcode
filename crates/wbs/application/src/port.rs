//! wbs 의 포트. outbound 가 구현한다. 실패의 까닭은 사람이 고칠 수 있는 글로 돌려준다.

use std::path::Path;

use wbs_domain::{Day, Given, Plan, TaskList};

/// 할 일 목록(tasks.md).
pub trait TaskListPort {
    /// 작업으로 보이는데 읽지 못한 줄이 있으면 실패한다. 말없이 빼지 않는다.
    fn read(&self, file: &Path) -> Result<TaskList, String>;
}

/// 일정 파일(schedule.json).
pub trait SchedulePort {
    /// 모르는 이름이나 모양이 있으면 실패한다.
    fn read(&self, file: &Path) -> Result<Given, String>;
}

/// 이 컴퓨터가 있는 곳의 날짜.
pub trait ClockPort {
    fn today(&self) -> Result<Day, String>;
}

/// 엑셀 파일.
pub trait BookPort {
    /// 만들고, 사람에게 보이는 시트의 이름을 돌려준다. 이미 있는 파일을 덮어쓰지 않는다.
    fn create(&self, file: &Path, plan: &Plan) -> Result<Vec<String>, CreateError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CreateError {
    /// 같은 이름의 파일이 있다. 사람이 완료일을 적어 넣은 것일 수 있다.
    Exists,
    /// 새로 만들었지만 다 쓰지 못했다. 지워야 다시 만들 수 있다. 그 사이 다른 것이 같은 이름으로 놓였을 수 있어 스스로 지우지 않는다.
    Partial(String),
    Failed(String),
}
