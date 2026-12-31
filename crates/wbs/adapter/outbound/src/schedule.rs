//! 일정 파일(schedule.json)을 읽는다. 모르는 이름과 틀린 모양은 버리지 않고 멈춘다. 오타 하나로 적은 것이 표에서 사라진다.

use std::fmt;
use std::path::Path;

use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};
use serde_json::value::RawValue;
use wbs_application::port::SchedulePort;
use wbs_domain::{Given, GivenRequirement, GivenRisk, GivenTask};

pub struct JsonSchedule;

impl SchedulePort for JsonSchedule {
    fn read(&self, file: &Path) -> Result<Given, String> {
        let text = crate::text_of(file)?;
        let whole: Box<RawValue> =
            serde_json::from_str(&text).map_err(|why| format!("{} 를 JSON 으로 읽지 못했다: {why}", file.display()))?;
        given(&whole)
    }
}

type Raw = Box<RawValue>;

/// 적힌 순서와, 두 번 적힌 이름까지 그대로다. serde_json 의 map 은 같은 이름의 앞의 것을 말없이 버린다.
struct Entries(Vec<(String, Raw)>);

impl<'de> Deserialize<'de> for Entries {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct Read;
        impl<'de> Visitor<'de> for Read {
            type Value = Entries;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("{ }")
            }

            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Entries, M::Error> {
                let mut entries = Vec::new();
                while let Some(entry) = map.next_entry()? {
                    entries.push(entry);
                }
                Ok(Entries(entries))
            }
        }
        from.deserialize_map(Read)
    }
}

/// 이름이 정해지지 않은 `{ }`.
fn entries(raw: &RawValue, place: &str) -> Result<Vec<(String, Raw)>, String> {
    let Entries(entries) =
        serde_json::from_str(raw.get()).map_err(|_| format!("일정의 {place} 의 모양이 틀렸다. {{ }} 로 적는다. xlsx.md 의 예를 본다"))?;
    let entries: Vec<(String, Raw)> = entries.into_iter().map(|(name, value)| (crate::clean(&name), value)).collect();
    for (at, (name, value)) in entries.iter().enumerate() {
        if value.get() == "null" {
            return Err(format!("일정의 {name} 가 null 이다. 모르는 것은 적지 않는다"));
        }
        if entries.iter().skip(at + 1).any(|(other, _)| other == name) {
            return Err(format!("일정에 {name} 가 한곳에 두 번 나온다. 하나로 합친다"));
        }
    }
    Ok(entries)
}

fn list(raw: &RawValue, place: &str) -> Result<Vec<Raw>, String> {
    serde_json::from_str(raw.get()).map_err(|_| format!("일정의 {place} 의 모양이 틀렸다. [ ] 로 적는다. xlsx.md 의 예를 본다"))
}

/// 글이나 수. 묶음이나 참거짓을 글로 바꾸면 표에 `["PAY-01"]` 이 그대로 나온다.
fn text(raw: &RawValue, place: &str) -> Result<String, String> {
    if let Ok(text) = serde_json::from_str::<String>(raw.get()) {
        return Ok(crate::clean(&text).trim().to_owned());
    }
    match serde_json::from_str::<serde_json::Number>(raw.get()) {
        Ok(number) => Ok(number.to_string()),
        Err(_) => Err(format!("일정의 {place} 는 따옴표로 묶은 글 하나로 적는다: {}", raw.get())),
    }
}

fn texts(raw: &RawValue, place: &str) -> Result<Vec<String>, String> {
    list(raw, place)?.iter().map(|one| text(one, place)).collect()
}

fn unknown(name: &str, place: &str, allowed: &str) -> String {
    format!("일정의 {place} 에 모르는 이름이 있다: {name}. 쓸 수 있는 것은 {allowed}")
}

fn given(whole: &RawValue) -> Result<Given, String> {
    let mut given = Given::default();
    for (name, value) in entries(whole, "맨 위")? {
        match name.as_str() {
            "info" => given.info = pairs(&value, "info")?,
            "off" => {
                for (name, value) in entries(&value, "off")? {
                    match name.as_str() {
                        "weekdays" => given.weekdays = Some(texts(&value, "weekdays")?),
                        "dates" => given.dates = texts(&value, "dates")?,
                        _ => return Err(unknown(&name, "off", "weekdays, dates")),
                    }
                }
            }
            "milestones" => given.milestones = pairs(&value, "milestones")?,
            "tasks" => {
                for (name, value) in entries(&value, "tasks")? {
                    let task = task(&value, &name)?;
                    given.tasks.push((name, task));
                }
            }
            "requirements" => {
                given.requirements = list(&value, "requirements")?
                    .iter()
                    .map(|one| requirement(one))
                    .collect::<Result<_, _>>()?
            }
            "risks" => given.risks = list(&value, "risks")?.iter().map(|one| risk(one)).collect::<Result<_, _>>()?,
            _ => return Err(unknown(&name, "맨 위", "info, off, milestones, tasks, requirements, risks")),
        }
    }
    Ok(given)
}

fn pairs(raw: &RawValue, place: &str) -> Result<Vec<(String, String)>, String> {
    let entries = entries(raw, place)?.into_iter();
    entries
        .map(|(name, value)| text(&value, &format!("{place} 의 {name}")).map(|text| (name, text)))
        .collect()
}

fn task(raw: &RawValue, id: &str) -> Result<GivenTask, String> {
    let mut task = GivenTask::default();
    for (name, value) in entries(raw, id)? {
        let place = format!("{id} 의 {name}");
        match name.as_str() {
            "start" => task.start = Some(text(&value, &place)?),
            "end" => task.end = Some(text(&value, &place)?),
            "done" => task.done = Some(text(&value, &place)?),
            "days" => {
                let days = serde_json::from_str(value.get());
                task.days =
                    Some(days.map_err(|_| format!("{id} 의 공수(days)는 0보다 큰 수다. 따옴표 없이 하나로 적는다: {}", value.get()))?);
            }
            "status" => task.status = Some(text(&value, &place)?),
            "output" => task.output = text(&value, &place)?,
            "owner" => task.owner = text(&value, &place)?,
            "requirement" => task.requirement = text(&value, &place)?,
            "impact" => task.impact = text(&value, &place)?,
            "response" => task.response = text(&value, &place)?,
            _ => {
                return Err(unknown(
                    &name,
                    id,
                    "start, end, done, days, status, output, owner, requirement, impact, response",
                ));
            }
        }
    }
    Ok(task)
}

fn requirement(raw: &RawValue) -> Result<GivenRequirement, String> {
    let mut one = GivenRequirement::default();
    for (name, value) in entries(raw, "requirements")? {
        let place = format!("requirements 의 {name}");
        match name.as_str() {
            "source" => one.source = text(&value, &place)?,
            "item" => one.item = text(&value, &place)?,
            "text" => one.text = text(&value, &place)?,
            "tasks" => one.tasks = texts(&value, &place)?,
            "note" => one.note = text(&value, &place)?,
            _ => return Err(unknown(&name, "requirements", "source, item, text, tasks, note")),
        }
    }
    Ok(one)
}

fn risk(raw: &RawValue) -> Result<GivenRisk, String> {
    let mut one = GivenRisk::default();
    for (name, value) in entries(raw, "risks")? {
        let place = format!("risks 의 {name}");
        let field = match name.as_str() {
            "id" => &mut one.id,
            "text" => &mut one.text,
            "impact" => &mut one.impact,
            "response" => &mut one.response,
            "checked" => &mut one.checked,
            "status" => &mut one.status,
            _ => return Err(unknown(&name, "risks", "id, text, impact, response, checked, status")),
        };
        *field = text(&value, &place)?;
    }
    Ok(one)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Result<Given, String> {
        given(&serde_json::from_str::<Raw>(text).unwrap())
    }

    #[test]
    fn everything_written_is_read() {
        let given = read(
            r#"{"info": {"작성": "가", "예산": 12.50}, "off": {"weekdays": ["토"], "dates": ["2027-01-01"]}, "milestones": {"2027-01-15": "출시"},
            "tasks": {"T1": {"start": "a", "end": "b", "done": "c", "days": 1.5, "status": "진행", "output": " d ", "owner": "e", "requirement": "f", "impact": "g", "response": "h"}},
            "requirements": [{"source": "a", "item": "b", "text": "c", "tasks": ["T1"], "note": "d"}],
            "risks": [{"id": "a", "text": "b", "impact": "c", "response": "d", "checked": "e", "status": "f"}]}"#,
        )
        .unwrap();
        assert_eq!(
            [("작성", "가"), ("예산", "12.50")],
            [0, 1].map(|n| (given.info[n].0.as_str(), given.info[n].1.as_str()))
        );
        assert_eq!(
            (Some(vec!["토".to_owned()]), vec!["2027-01-01".to_owned()]),
            (given.weekdays, given.dates)
        );
        assert_eq!([("2027-01-15".to_owned(), "출시".to_owned())], given.milestones[..]);
        let task = &given.tasks[0].1;
        let some = |text: &str| Some(text.to_owned());
        assert_eq!(
            (some("a"), some("b"), some("c"), Some(1.5), some("진행")),
            (
                task.start.clone(),
                task.end.clone(),
                task.done.clone(),
                task.days,
                task.status.clone()
            )
        );
        assert_eq!(
            ["d", "e", "f", "g", "h"],
            [&task.output, &task.owner, &task.requirement, &task.impact, &task.response].map(String::as_str)
        );
        let one = &given.requirements[0];
        assert_eq!(
            ["a", "b", "c", "T1", "d"],
            [&one.source, &one.item, &one.text, &one.tasks[0], &one.note].map(String::as_str)
        );
        let risk = &given.risks[0];
        assert_eq!(
            ["a", "b", "c", "d", "e", "f"],
            [&risk.id, &risk.text, &risk.impact, &risk.response, &risk.checked, &risk.status].map(String::as_str)
        );
    }

    #[test]
    fn what_would_be_lost_is_refused() {
        for (why, text) in [
            ("맨 위 의 모양이 틀렸다. { } 로", "[]"),
            ("milestones 의 모양이 틀렸다. { } 로", r#"{"milestones": []}"#),
            ("risks 의 모양이 틀렸다. [ ] 로", r#"{"risks": {}}"#),
            ("requirements 의 모양이 틀렸다. { } 로", r#"{"requirements": ["PAY-01"]}"#),
            ("맨 위 에 모르는 이름이 있다: milestone", r#"{"milestone": {}}"#),
            ("off 에 모르는", r#"{"off": {"days": []}}"#),
            ("T1 에 모르는", r#"{"tasks": {"T1": {"name": "가"}}}"#),
            ("requirements 에 모르는", r#"{"requirements": [{"id": "가"}]}"#),
            ("risks 에 모르는", r#"{"risks": [{"name": "가"}]}"#),
            ("T1 가 한곳에 두 번", r#"{"tasks": {"T1": {}, "T1": {}}}"#),
            ("owner 가 null", r#"{"tasks": {"T1": {"owner": null}}}"#),
            ("T1 의 requirement 는 따옴표로", r#"{"tasks": {"T1": {"requirement": ["PAY-01"]}}}"#),
            ("T1 의 owner 는 따옴표로", r#"{"tasks": {"T1": {"owner": true}}}"#),
            (
                "requirements 의 tasks 는 따옴표로",
                r#"{"requirements": [{"tasks": [{"id": "T1"}]}]}"#,
            ),
            ("0보다 큰 수", r#"{"tasks": {"T1": {"days": true}}}"#),
            ("0보다 큰 수", r#"{"tasks": {"T1": {"days": "2~3"}}}"#),
        ] {
            let said = read(text).map(|_| ()).unwrap_err();
            assert!(said.contains(why), "{text}: {said}");
        }
    }
}
