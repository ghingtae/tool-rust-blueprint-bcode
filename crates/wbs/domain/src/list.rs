//! 할 일 목록(tasks.md)에서 읽은 것.

use std::collections::BTreeSet;

use crate::sentence::Sentence;
use crate::{Id, Refused, Words, refuse};

pub const OUT_OF_SCOPE: &str = "범위 밖";

/// '1. 규칙' 과 '1) 규칙' 에서 '규칙'. 순서의 번호가 없으면 그대로다.
pub fn without_order(title: &str) -> &str {
    let digits = title.trim_start_matches(|c: char| c.is_ascii_digit());
    match digits.strip_prefix(['.', ')']) {
        Some(rest) if digits.len() < title.len() => rest.trim_start(),
        _ => title,
    }
}

/// '범위 밖', '3. 범위 밖(다음에)', '범위 밖 - 나중' 은 하지 않을 일의 제목이다. '범위 밖 요청 차단' 은 할 일의 제목이다.
pub fn is_out_of_scope(title: &str) -> bool {
    let after = without_order(title).strip_prefix(OUT_OF_SCOPE).map(str::trim_start);
    after.is_some_and(|rest| rest.is_empty() || rest.starts_with(['(', ':', ',', '–', '—', '-']))
}

/// 체크박스 하나.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub id: Id,
    pub done: bool,
    /// 번호를 뺀 글.
    pub words: Words,
    /// '끝:' 을 적은 다음에 나온 코드 블록들. 글이 아니므로 번호나 선행을 찾지 않고 조건에 그대로 잇는다.
    pub code: Vec<String>,
}

impl Item {
    /// 'T1 쿠폰 계산' 이나 'T1. 쿠폰 계산' 을 읽는다. 번호로 시작하지 않거나 이름이 없으면 `None` 이다.
    pub fn read(done: bool, words: &Words) -> Option<Self> {
        let (id, words) = words.after_id()?;
        Some(Self {
            id,
            done,
            words,
            code: Vec::new(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group<T> {
    pub name: String,
    pub tasks: Vec<T>,
}

/// 할 일 목록에 적힌 그대로.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct TaskList {
    pub title: String,
    /// 작업이 아닌 글. '모든 작업에: 새 문구는 두 언어로 쓴다' 처럼 제목을 붙여 둔다.
    pub notes: Vec<String>,
    pub groups: Vec<Group<Item>>,
    pub out: Vec<String>,
}

/// 글을 나눈 작업.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub id: Id,
    pub done: bool,
    pub name: String,
    pub until: String,
    pub after: Vec<Id>,
}

impl TaskList {
    /// 작업을 나누고, 번호가 겹치거나 선행이 없거나 돌고 돌면 멈춘다. 작업이 없는 제목은 묶음이 아니다.
    pub(crate) fn split(groups: Vec<Group<Item>>) -> Result<Vec<Group<Listed>>, Refused> {
        let mut split = Vec::new();
        for group in groups.into_iter().filter(|group| !group.tasks.is_empty()) {
            let tasks = group.tasks.into_iter().map(|item| {
                let Sentence { name, until, after } = Sentence::read(&item.id, &item.words)?;
                Ok(Listed {
                    id: item.id,
                    done: item.done,
                    name,
                    until: std::iter::once(until)
                        .chain(item.code)
                        .collect::<Vec<_>>()
                        .join("\n")
                        .trim_start_matches('\n')
                        .to_owned(),
                    after,
                })
            });
            split.push(Group {
                name: group.name,
                tasks: tasks.collect::<Result<Vec<_>, Refused>>()?,
            });
        }
        let tasks: Vec<&Listed> = split.iter().flat_map(|group| &group.tasks).collect();
        if tasks.is_empty() {
            return refuse!("할 일 목록에 작업이 없다");
        }
        let mut known = BTreeSet::new();
        for task in &tasks {
            if !known.insert(task.id.to_string()) {
                return refuse!("{} 가 두 번 나온다", task.id);
            }
        }
        // 표에서 번호로 찾으면 제목의 줄이 작업으로 읽힌다. t1 이라고 적어도 사람은 T1 로 읽는다.
        if let Some(group) = split.iter().find(|group| known.contains(&group.name.to_uppercase())) {
            return refuse!("묶음의 제목이 작업 번호와 같다: {}", group.name);
        }
        for task in &tasks {
            if let Some(before) = task.after.iter().find(|before| !known.contains(&before.to_string())) {
                return refuse!("{} 의 선행 {before} 가 목록에 없다", task.id);
            }
        }
        no_circle(&tasks)?;
        Ok(split)
    }
}

/// 선행이 돌고 돌면 아무것도 시작하지 못한다.
fn no_circle(tasks: &[&Listed]) -> Result<(), Refused> {
    let mut left = tasks.to_vec();
    while !left.is_empty() {
        let names: BTreeSet<&Id> = left.iter().map(|task| &task.id).collect();
        let before = left.len();
        left.retain(|task| task.after.iter().any(|one| names.contains(one)));
        if left.len() == before {
            let names: Vec<String> = left.iter().map(|task| task.id.to_string()).collect();
            return refuse!("선행이 서로를 기다린다: {}", names.join(", "));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(name: &str, tasks: &[(&str, &str)]) -> Group<Item> {
        let tasks = tasks.iter().map(|(id, text)| {
            let mut words = Words::default();
            words.push(text);
            Item {
                id: Id::parse(id).unwrap(),
                done: false,
                words,
                code: Vec::new(),
            }
        });
        Group {
            name: name.to_owned(),
            tasks: tasks.collect(),
        }
    }

    #[test]
    fn a_title_about_what_is_outside_is_told_from_a_group() {
        for title in [
            "범위 밖",
            "3. 범위 밖(다음에)",
            "4) 범위 밖",
            "범위 밖 - 다음 버전",
            "범위 밖, 나중",
            "범위 밖 — 나중",
            "범위 밖: 나중",
        ] {
            assert!(is_out_of_scope(title), "{title}");
        }
        for title in ["범위 밖 요청 차단 (PR 2)", "범위", "작업 범위 밖", "3 범위 밖", ". 범위 밖", ""] {
            assert!(!is_out_of_scope(title), "{title}");
        }
    }

    #[test]
    fn a_box_begins_with_its_number() {
        let read = |text: &str| {
            let mut words = Words::default();
            words.push(text);
            Item::read(false, &words).map(|item| (item.id.to_string(), item.words.shown()))
        };
        for text in ["T1 계산", " T1  계산", "T1. 계산", "T1: 계산"] {
            assert_eq!(Some(("T1".to_owned(), "계산".to_owned())), read(text), "{text}");
        }
        for text in ["계산", "T1", "T1계산", "T1.계산", "t1 계산", "T1 . ", ""] {
            assert!(read(text).is_none_or(|(_, words)| words == "."), "{text}");
        }
    }

    #[test]
    fn a_list_that_cannot_be_used_is_refused() {
        for (why, groups) in [
            ("작업이 없다", vec![group("가", &[])]),
            ("T1 가 두 번", vec![group("가", &[("T1", "가")]), group("나", &[("T1", "나")])]),
            ("작업 번호와 같다", vec![group("t1", &[("T1", "가")])]),
            ("T1 의 선행 T9", vec![group("가", &[("T1", "가. 선행 T9")])]),
            (
                "서로를 기다린다: T2, T3",
                vec![group("가", &[("T1", "가"), ("T2", "나. 선행 T3"), ("T3", "다. 선행 T1, T2")])],
            ),
        ] {
            assert!(TaskList::split(groups).unwrap_err().0.contains(why), "{why}");
        }
    }

    #[test]
    fn a_title_without_a_task_is_not_a_group() {
        let split = TaskList::split(vec![group("가", &[]), group("나", &[("T2", "나. 선행 T1"), ("T1", "가")])]).unwrap();
        assert_eq!(["나"], split.iter().map(|group| group.name.as_str()).collect::<Vec<_>>().as_slice());
    }
}
