//! 엑셀 WBS 의 application. 유스케이스와 포트. domain 만 쓴다.

pub mod port;

use std::path::{Path, PathBuf};

use wbs_domain::{Given, Plan, Refused};

use crate::port::{BookPort, ClockPort, CreateError, SchedulePort, TaskListPort};

/// 무엇으로 무엇을 만드는가. 밖에서 들어온 경로 그대로다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub tasks: PathBuf,
    pub book: PathBuf,
    pub schedule: Option<PathBuf>,
}

/// 만든 결과.
#[derive(Debug, PartialEq, Eq)]
pub struct Made {
    /// 할 일의 수. 기다리는 일은 따로 센다.
    pub tasks: usize,
    pub waits: usize,
    pub done: usize,
    pub sheets: Vec<String>,
    /// 날짜가 있어 일정표를 만들었는가.
    pub dated: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum MakeError {
    #[error("만들 파일의 이름은 .xlsx 로 끝난다: {}", .0.display())]
    Name(PathBuf),
    #[error("{0}")]
    Unreadable(String),
    #[error("{0}")]
    Refused(#[from] Refused),
    #[error("이미 있는 파일이다. 다른 이름을 준다: {}", .0.display())]
    Exists(PathBuf),
    #[error("엑셀을 다 쓰지 못했다: {why}. 덜 찬 채 남은 {} 를 지우고 다시 만든다", .book.display())]
    Partial { book: PathBuf, why: String },
    #[error("엑셀을 만들지 못했다: {0}")]
    Failed(String),
}

/// 포트를 꽂은 유스케이스.
pub struct MakeBook<'p> {
    pub lists: &'p dyn TaskListPort,
    pub schedules: &'p dyn SchedulePort,
    pub clock: &'p dyn ClockPort,
    pub books: &'p dyn BookPort,
}

impl MakeBook<'_> {
    /// 할 일 목록과 일정으로 엑셀을 만든다. 앞뒤가 맞지 않으면 아무것도 만들지 않는다.
    pub fn make(&self, request: &Request) -> Result<Made, MakeError> {
        if !is_xlsx(&request.book) {
            return Err(MakeError::Name(request.book.clone()));
        }
        let list = self.lists.read(&request.tasks).map_err(MakeError::Unreadable)?;
        let given = match &request.schedule {
            Some(file) => self.schedules.read(file).map_err(MakeError::Unreadable)?,
            None => Given::default(),
        };
        // 한 번만 묻는다. 만드는 사이 자정이 지나도 한 날짜로 센다.
        let plan = Plan::new(list, given, self.clock.today().map_err(MakeError::Unreadable)?)?;
        let sheets = self.books.create(&request.book, &plan).map_err(|why| match why {
            CreateError::Exists => MakeError::Exists(request.book.clone()),
            CreateError::Partial(why) => MakeError::Partial {
                book: request.book.clone(),
                why,
            },
            CreateError::Failed(why) => MakeError::Failed(why),
        })?;
        Ok(Made {
            tasks: plan.tasks().filter(|task| !task.waits()).count(),
            waits: plan.tasks().filter(|task| task.waits()).count(),
            done: plan.tasks().filter(|task| task.done).count(),
            sheets,
            dated: plan.timeline.is_some(),
        })
    }
}

fn is_xlsx(file: &Path) -> bool {
    file.extension().is_some_and(|extension| extension == "xlsx")
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use wbs_domain::{Day, Group, Id, Item, TaskList, Words};

    use super::*;

    /// 물을 때마다 하루가 가는 시계와, 만든 계획의 날짜를 적어 두는 책.
    #[derive(Default)]
    struct Fake {
        asked: RefCell<i32>,
        made: RefCell<Vec<Day>>,
        exists: bool,
    }

    impl TaskListPort for Fake {
        fn read(&self, file: &Path) -> Result<TaskList, String> {
            if file == Path::new("없다.md") {
                return Err("없다.md 가 없다".to_owned());
            }
            let mut words = Words::default();
            words.push("계산");
            let item = |id: &str, done| Item {
                id: Id::parse(id).unwrap(),
                done,
                words: words.clone(),
                code: Vec::new(),
            };
            let tasks = vec![item("T1", true), item("T2", false), item("X1", false)];
            Ok(TaskList {
                groups: vec![Group {
                    name: "가".to_owned(),
                    tasks,
                }],
                ..TaskList::default()
            })
        }
    }

    impl SchedulePort for Fake {
        fn read(&self, _: &Path) -> Result<Given, String> {
            Err("일정을 읽지 못했다".to_owned())
        }
    }

    impl ClockPort for Fake {
        fn today(&self) -> Result<Day, String> {
            *self.asked.borrow_mut() += 1;
            Ok(Day::parse("2027-03-10").unwrap().plus(*self.asked.borrow()))
        }
    }

    impl BookPort for Fake {
        fn create(&self, _: &Path, plan: &Plan) -> Result<Vec<String>, CreateError> {
            self.made.borrow_mut().push(plan.today);
            if self.exists {
                Err(CreateError::Exists)
            } else {
                Ok(vec!["WBS".to_owned()])
            }
        }
    }

    fn make(fake: &Fake, tasks: &str, book: &str, schedule: Option<&str>) -> Result<Made, String> {
        let usecase = MakeBook {
            lists: fake,
            schedules: fake,
            clock: fake,
            books: fake,
        };
        let request = Request {
            tasks: tasks.into(),
            book: book.into(),
            schedule: schedule.map(PathBuf::from),
        };
        usecase.make(&request).map_err(|why| why.to_string())
    }

    #[test]
    fn the_day_is_asked_once_and_the_tasks_are_counted() {
        let fake = Fake::default();
        let made = make(&fake, "tasks.md", "표.xlsx", None).unwrap();
        assert_eq!((2, 1, 1, false), (made.tasks, made.waits, made.done, made.dated));
        assert_eq!(1, *fake.asked.borrow());
    }

    #[test]
    fn nothing_is_made_from_what_cannot_be_read() {
        let fake = Fake::default();
        for (tasks, book, schedule, why) in [
            ("tasks.md", "표.xls", None, ".xlsx 로 끝난다"),
            ("없다.md", "표.xlsx", None, "없다.md 가 없다"),
            ("tasks.md", "표.xlsx", Some("schedule.json"), "일정을 읽지 못했다"),
        ] {
            assert!(make(&fake, tasks, book, schedule).unwrap_err().contains(why), "{why}");
        }
        assert!(fake.made.borrow().is_empty());
        let there = Fake {
            exists: true,
            ..Fake::default()
        };
        assert!(make(&there, "tasks.md", "표.xlsx", None).unwrap_err().contains("이미 있는 파일"));
    }
}
