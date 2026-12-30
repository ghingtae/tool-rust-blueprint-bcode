//! 할 일 목록에 일정을 더한 계획. 앞뒤가 맞지 않으면 만들어지지 않는다.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;

use crate::{Day, DaysOff, Group, Id, Listed, Refused, TaskList, Timeline, refuse};

/// 일정 파일에 적힌 그대로. 이름과 글인지 수인지는 읽는 쪽이 보았다.
#[derive(Debug, Default)]
pub struct Given {
    pub info: Vec<(String, String)>,
    pub weekdays: Option<Vec<String>>,
    pub dates: Vec<String>,
    pub milestones: Vec<(String, String)>,
    pub tasks: Vec<(String, GivenTask)>,
    pub requirements: Vec<GivenRequirement>,
    pub risks: Vec<GivenRisk>,
}

#[derive(Debug, Default)]
pub struct GivenTask {
    pub start: Option<String>,
    pub end: Option<String>,
    pub done: Option<String>,
    pub days: Option<f64>,
    pub status: Option<String>,
    pub output: String,
    pub owner: String,
    pub requirement: String,
    pub impact: String,
    pub response: String,
}

#[derive(Debug, Default)]
pub struct GivenRequirement {
    pub source: String,
    pub item: String,
    pub text: String,
    pub tasks: Vec<String>,
    pub note: String,
}

#[derive(Debug, Clone, Default)]
pub struct GivenRisk {
    pub id: String,
    pub text: String,
    pub impact: String,
    pub response: String,
    pub checked: String,
    pub status: String,
}

pub type Risk = GivenRisk;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Waiting,
    Doing,
    Checking,
    Done,
    Held,
    Unsure,
}

impl Status {
    pub const ALL: [Self; 6] = [Self::Waiting, Self::Doing, Self::Checking, Self::Done, Self::Held, Self::Unsure];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Waiting => "대기",
            Self::Doing => "진행",
            Self::Checking => "검토",
            Self::Done => "완료",
            Self::Held => "보류",
            Self::Unsure => "확인 필요",
        }
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// 계획한 시작과 끝.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: Day,
    pub end: Day,
}

#[derive(Debug, Clone)]
pub struct Task {
    pub id: Id,
    pub name: String,
    pub until: String,
    pub after: Vec<Id>,
    pub done: bool,
    pub span: Option<Span>,
    /// 실제로 끝낸 날.
    pub finished: Option<Day>,
    /// 표에 보일 공수(일). 아무도 정하지 않았으면 없다.
    pub days: Option<f64>,
    /// 전체에서 차지하는 몫(%). 기다리는 일에는 없다.
    pub share: Option<f64>,
    pub status: Status,
    pub output: String,
    pub owner: String,
    pub requirement: String,
    pub impact: String,
    pub response: String,
}

impl Task {
    pub fn waits(&self) -> bool {
        self.id.waits()
    }

    pub fn end(&self) -> Option<Day> {
        self.span.map(|span| span.end)
    }
}

pub type PlannedGroup = Group<Task>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Requirement {
    pub source: String,
    pub item: String,
    pub text: String,
    pub note: String,
    /// 맡은 작업. 비었으면 아무도 맡지 않았다.
    pub tasks: Vec<Id>,
}

#[derive(Debug)]
pub struct Plan {
    pub title: String,
    pub notes: Vec<String>,
    pub out: Vec<String>,
    pub info: Vec<(String, String)>,
    pub groups: Vec<PlannedGroup>,
    pub off: DaysOff,
    pub milestones: BTreeMap<Day, String>,
    /// 공수의 열을 보이는가.
    pub effort: bool,
    pub requirements: Vec<Requirement>,
    pub risks: Vec<Risk>,
    pub today: Day,
    /// 날짜가 없으면 없다.
    pub timeline: Option<Timeline>,
}

/// 공수는 이보다 작아야 한다.
pub const TOO_MANY_DAYS: f64 = 10_000.0;

impl Plan {
    /// `today` 는 한 번만 묻고 넘겨야 한다. 만드는 사이 자정이 지나면 시트마다 날짜가 달라진다.
    pub fn new(list: TaskList, given: Given, today: Day) -> Result<Self, Refused> {
        let groups = TaskList::split(list.groups)?;
        let off = DaysOff::new(given.weekdays.as_deref(), &given.dates)?;
        let mut milestones = BTreeMap::new();
        for (text, name) in given.milestones {
            let day = Day::read(&text, "milestones")?;
            if milestones.insert(day, name).is_some() {
                return refuse!("milestones 에 {day} 이 두 번 나온다. 하나로 합친다");
            }
        }
        let known: BTreeSet<String> = groups
            .iter()
            .flat_map(|group| &group.tasks)
            .map(|task| task.id.to_string())
            .collect();
        let mut more: BTreeMap<String, GivenTask> = BTreeMap::new();
        for (name, task) in given.tasks {
            if !known.contains(&name) {
                return refuse!("일정의 {name} 가 할 일 목록에 없다");
            }
            only_known(&name, &task.impact, &known)?;
            more.insert(name, task);
        }
        for risk in &given.risks {
            only_known(&format!("위험 {}", risk.id), &risk.impact, &known)?;
        }
        let mut planned = Vec::new();
        for group in groups {
            let tasks = group.tasks.into_iter().map(|task| {
                let given = more.remove(&task.id.to_string()).unwrap_or_default();
                schedule(task, given, &off, today)
            });
            planned.push(Group {
                name: group.name,
                tasks: tasks.collect::<Result<Vec<_>, _>>()?,
            });
        }
        let tasks = || planned.iter().flat_map(|group| &group.tasks);
        let dated = tasks().any(|task| task.span.is_some());
        if dated {
            in_order(&planned)?;
        } else if tasks().all(|task| task.id.waits()) {
            // 기다리는 일만 있으면 언제 올지 몰라도 끝난 날은 적는다.
            if !milestones.is_empty() {
                return refuse!("milestones 를 적으려면 시작(start)과 끝(end)이 있는 작업이 있어야 한다");
            }
        } else if !milestones.is_empty() || tasks().any(|task| task.finished.is_some()) {
            return refuse!("완료일(done)이나 milestones 를 적으려면 T 작업 모두에 시작(start)과 끝(end)도 적는다");
        }
        // 완료일의 열이 있으면 끝났는지를 그것으로 정한다. 하나라도 적었으면 끝난 것마다 있어야 한다.
        let counted = dated || tasks().any(|task| task.finished.is_some());
        if let Some(task) = tasks().find(|task| counted && task.done && task.finished.is_none()) {
            return refuse!("{} 는 끝난 작업이다. 진척을 셀 수 있게 일정에 완료일(done)을 적는다", task.id);
        }
        let effort = share(&mut planned, &off);
        let requirements = answer(given.requirements, &mut planned)?;
        let timeline = if dated {
            Some(Timeline::new(&planned, &milestones, today)?)
        } else {
            None
        };
        Ok(Self {
            title: list.title,
            notes: list.notes,
            out: list.out,
            info: given.info,
            groups: planned,
            off,
            milestones,
            effort,
            requirements,
            risks: given.risks,
            today,
            timeline,
        })
    }

    pub fn tasks(&self) -> impl Iterator<Item = &Task> {
        self.groups.iter().flat_map(|group| &group.tasks)
    }

    /// 이 일이 늦으면 함께 늦는 것: 이 일을 기다리는 작업과, 사람이 적은 영향 작업.
    pub fn touched(&self, by: &Task) -> Vec<String> {
        let mut found: Vec<String> = self
            .tasks()
            .filter(|task| task.after.contains(&by.id))
            .map(|task| task.id.to_string())
            .collect();
        // '결제 화면' 의 빈칸은 이름의 것이다. 모두 번호일 때만 빈칸으로도 나눈다.
        let more: Vec<&str> = if items(&by.impact).all(|one| Id::parse(one).is_some()) {
            items(&by.impact).collect()
        } else {
            by.impact.split(',').map(str::trim).filter(|one| !one.is_empty()).collect()
        };
        for one in more {
            if !found.iter().any(|had| had == one) {
                found.push(one.to_owned());
            }
        }
        found
    }
}

/// 빈칸과 쉼표로 나눈 조각들.
fn items(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| c == ',' || c.is_whitespace()).filter(|one| !one.is_empty())
}

/// 없는 작업을 가리키면 '범위 밖'으로 옮긴 작업일 수 있다. 표에 남으면 있는 일로 보인다.
fn only_known(name: &str, impact: &str, known: &BTreeSet<String>) -> Result<(), Refused> {
    // 'T9(구현)', 'T10/T11' 에서도 번호를 찾는다.
    let mut words = impact.split(|c: char| !c.is_ascii_alphanumeric());
    match words.find(|one| Id::parse(one).is_some() && !known.contains(*one)) {
        Some(one) => refuse!("{name} 의 영향 작업(impact) {one} 가 할 일 목록에 없다"),
        None => Ok(()),
    }
}

/// 작업 하나에 일정을 더한다. 비중은 모두 읽은 뒤에 나눈다.
fn schedule(listed: Listed, given: GivenTask, off: &DaysOff, today: Day) -> Result<Task, Refused> {
    let Listed {
        id,
        done,
        name,
        until,
        after,
    } = listed;
    let span = match (&given.start, &given.end) {
        (None, None) => None,
        (Some(start), Some(end)) => Some(Span {
            start: Day::read(start, &id.to_string())?,
            end: Day::read(end, &id.to_string())?,
        }),
        _ => return refuse!("{id} 에는 시작(start)과 끝(end)을 함께 적는다"),
    };
    if let Some(Span { start, end }) = span {
        if start > end {
            return refuse!("{id} 가 시작하기 전에 끝난다");
        }
        if let Some(day) = [start, end].into_iter().find(|day| off.has(*day)) {
            return refuse!("{id} 의 {day}({})은 쉬는 날이다. 일하는 날이면 off 를 고친다", day.weekday_name());
        }
    }
    let finished = given.done.map(|text| Day::read(&text, &id.to_string())).transpose()?;
    if finished.is_some() && !done {
        return refuse!("{id} 는 일정에 완료일이 있는데 할 일 목록에서는 끝나지 않았다");
    }
    if finished.is_some_and(|day| day > today) {
        return refuse!("{id} 의 완료일이 오늘보다 뒤다");
    }
    if given.days.is_some_and(|days| !(days > 0.0 && days < TOO_MANY_DAYS)) {
        return refuse!("{id} 의 공수(days)는 0보다 크고 10,000보다 작은 수다");
    }
    if id.waits() && given.days.is_some() {
        return refuse!("{id} 는 기다리는 일이라 공수(days)를 셀 곳이 없다. 지우거나, 우리가 할 일이면 T 작업으로 나눠 적는다");
    }
    if !id.waits() && !(given.impact.is_empty() && given.response.is_empty()) {
        return refuse!("{id} 의 impact 와 response 는 표에 나올 곳이 없다. X 작업에 적거나 risks 에 적는다");
    }
    // 하는 동안 적어 둔 "진행"이 남아 있어도 끝난 것은 [x] 가 정한다.
    let status = match given.status.as_deref() {
        _ if done => Status::Done,
        None => Status::Waiting,
        Some(told) => {
            let open = Status::ALL.into_iter().filter(|one| *one != Status::Done);
            match open.clone().find(|one| one.name() == told) {
                Some(status) => status,
                None => {
                    let names: Vec<&str> = open.map(Status::name).collect();
                    return refuse!(
                        "{id} 의 상태 '{told}' 를 쓸 수 없다. 할 일 목록에 [x] 인 것만 완료이고, 나머지는 {} 다",
                        names.join(", ")
                    );
                }
            }
        }
    };
    Ok(Task {
        id,
        name,
        until,
        after,
        done,
        span,
        finished,
        days: given.days,
        share: None,
        status,
        output: given.output,
        owner: given.owner,
        requirement: given.requirement,
        impact: given.impact,
        response: given.response,
    })
}

/// 날짜를 적었으면 모든 작업에 있어야 하고, 선행이 끝나기 전에 시작하지 않아야 한다.
fn in_order(groups: &[PlannedGroup]) -> Result<(), Refused> {
    let tasks: BTreeMap<&Id, &Task> = groups.iter().flat_map(|group| &group.tasks).map(|task| (&task.id, task)).collect();
    for task in groups.iter().flat_map(|group| &group.tasks) {
        if task.span.is_none() && !task.waits() {
            return refuse!("{} 에 날짜가 없다. 날짜를 적으려면 모든 작업에 적는다", task.id);
        }
        let Some(Span { start, .. }) = task.span else { continue };
        // 날짜를 모르는 X 를 사이에 두어도 그 앞의 것보다 먼저 시작하지 못한다.
        let (mut waiting, mut seen): (VecDeque<&Id>, BTreeSet<&Id>) = (task.after.iter().collect(), BTreeSet::new());
        while let Some(name) = waiting.pop_front() {
            if !seen.insert(name) {
                continue;
            }
            let Some(before) = tasks.get(name) else { continue };
            waiting.extend(&before.after);
            if let Some(end) = before.end().filter(|end| start < *end) {
                return refuse!("{} 가 선행 {name} 이 끝나기 전({end})에 시작한다", task.id);
            }
        }
    }
    Ok(())
}

/// 공수로 비중을 나누고, 공수를 보일지 돌려준다. 정하지 않은 공수를 1일로 보이지 않는다.
fn share(groups: &mut [PlannedGroup], off: &DaysOff) -> bool {
    let dated = groups.iter().flat_map(|group| &group.tasks).any(|task| task.span.is_some());
    let told = groups.iter().flat_map(|group| &group.tasks).any(|task| task.days.is_some());
    let mut whole = 0.0;
    for task in groups.iter_mut().flat_map(|group| &mut group.tasks).filter(|task| !task.waits()) {
        if let (None, Some(Span { start, end })) = (task.days, task.span) {
            let worked: u32 = start.to(end).map(|day| u32::from(!off.has(day))).sum();
            task.days = Some(f64::from(worked));
        }
        whole += task.days.unwrap_or(if told { 0.0 } else { 1.0 });
    }
    for task in groups.iter_mut().flat_map(|group| &mut group.tasks).filter(|task| !task.waits()) {
        task.share = Some(task.days.unwrap_or(if told { 0.0 } else { 1.0 }) * 100.0 / whole);
    }
    dated || told
}

/// `PAY-01` 처럼 글자 다음이 번호인가.
fn numbered(text: &str) -> bool {
    let name = text.trim_end_matches(|c: char| c.is_ascii_digit());
    let named = name.strip_suffix('-').unwrap_or(name);
    name.len() < text.len()
        && named.starts_with(|c: char| c.is_ascii_alphabetic())
        && named.chars().all(|c| c.is_alphanumeric() || "_.".contains(c))
}

/// 'PAY-01, 로그인 정책' 을 나눈다. 빈칸은 이름의 것일 수 있어, 모두 번호일 때만 나눈다.
fn named(text: &str, known: &BTreeSet<String>) -> Vec<String> {
    if known.contains(text) {
        return vec![text.to_owned()];
    }
    // '로그인,' 처럼 빈 조각이 있는 이름은 통째로 같을 때만 그 이름이다.
    let splittable = known
        .iter()
        .filter(|name| name.split(',').all(|part| !part.trim().is_empty()))
        .map(|name| (name, parts(name)));
    let all = parts(text);
    let mut left = all.as_slice();
    let mut found = Vec::new();
    while let Some(((at, first), rest)) = left.split_first() {
        // '로그인, 인증' 처럼 쉼표가 든 이름이면 그만큼이 하나다. 긴 것부터 견주고, 길이가 같으면 적은 그대로인 것이 먼저다.
        let written = text.get(*at..).unwrap_or_default();
        let whole = splittable.clone().filter(|(_, name)| {
            let same = name.iter().zip(left).all(|((_, one), (_, other))| one == other);
            name.len() <= left.len() && same
        });
        let best = whole.max_by_key(|(name, parts)| (parts.len(), written.starts_with(name.as_str())));
        if let Some((name, parts)) = best {
            found.push(name.clone());
            left = left.get(parts.len()..).unwrap_or_default();
            continue;
        }
        if first.split_whitespace().all(numbered) {
            found.extend(first.split_whitespace().map(str::to_owned));
        } else {
            found.push((*first).to_owned());
        }
        left = rest;
    }
    found
}

/// 쉼표로 나눈 조각과 그것이 시작하는 자리. 빈 것은 뺀다.
fn parts(text: &str) -> Vec<(usize, &str)> {
    let mut at = 0;
    let mut found = Vec::new();
    for part in text.split(',') {
        if !part.trim().is_empty() {
            found.push((at + part.len() - part.trim_start().len(), part.trim()));
        }
        at += part.len() + 1;
    }
    found
}

/// 작업과 요구사항 어느 쪽에 적었든 두 시트가 같게 보이게 잇는다.
fn answer(given: Vec<GivenRequirement>, groups: &mut [PlannedGroup]) -> Result<Vec<Requirement>, Refused> {
    let mut found: Vec<Requirement> = Vec::new();
    for one in given {
        let item = one.item.trim().to_owned();
        if found.iter().any(|had| had.item == item) {
            return refuse!("요구사항 '{item}' 이 두 번 나온다. 하나로 합친다");
        }
        if item.is_empty() {
            return refuse!("요구사항에 이름(item)이 없다. 작업과 이을 수 있게 PAY-01 처럼 적는다: {}", one.text);
        }
        let mut tasks = Vec::new();
        for name in &one.tasks {
            match groups
                .iter()
                .flat_map(|group| &group.tasks)
                .find(|task| task.id.to_string() == *name)
            {
                Some(task) if !tasks.contains(&task.id) => tasks.push(task.id.clone()),
                Some(_) => {}
                None => return refuse!("요구사항 '{item}' 에 대응하는 {name} 가 할 일 목록에 없다"),
            }
        }
        found.push(Requirement {
            source: one.source,
            item,
            text: one.text,
            note: one.note,
            tasks,
        });
    }
    let known: BTreeSet<String> = found.iter().map(|one| one.item.clone()).collect();
    for task in groups.iter_mut().flat_map(|group| &mut group.tasks) {
        let wanted = named(&task.requirement, &known);
        // 작업에만 적은 요구사항도 표에서 빠지지 않는다.
        for item in &wanted {
            if !found.iter().any(|one| one.item == *item) {
                found.push(Requirement {
                    source: String::new(),
                    item: item.clone(),
                    text: String::new(),
                    note: String::new(),
                    tasks: Vec::new(),
                });
            }
        }
        for one in &mut found {
            let (mine, listed) = (wanted.contains(&one.item), one.tasks.contains(&task.id));
            if listed && !mine {
                let before = std::mem::take(&mut task.requirement);
                task.requirement = if before.is_empty() {
                    one.item.clone()
                } else {
                    format!("{before}, {}", one.item)
                };
            } else if mine && !listed {
                one.tasks.push(task.id.clone());
            }
        }
    }
    Ok(found)
}
