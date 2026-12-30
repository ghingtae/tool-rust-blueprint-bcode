//! WBS 시트와, 다른 시트가 이 시트의 칸을 가리키는 법.

use rust_xlsxwriter::{DataValidation, DataValidationRule, Format, Formula, XlsxError};
use wbs_domain::{Plan, Status, TOO_MANY_DAYS, Task, without_order};

use crate::sheet::{Cell, NAVY, Page, bad, boxed, column, good, middle, missing};

pub(crate) const NAME: &str = "WBS";
pub(crate) const WAIT: &str = "외부 대기";
/// 2000-01-01. 이보다 앞의 완료일은 잘못 적은 것이다.
const OLDEST: &str = "36526";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Head {
    Id,
    Part,
    Requirement,
    Name,
    Output,
    Until,
    Owner,
    After,
    Start,
    End,
    Status,
    Finished,
    Days,
    Share,
    Late,
}

impl Head {
    /// 시트에 놓는 순서.
    const ALL: [Self; 15] = [
        Self::Id,
        Self::Part,
        Self::Requirement,
        Self::Name,
        Self::Output,
        Self::Until,
        Self::Owner,
        Self::After,
        Self::Start,
        Self::End,
        Self::Status,
        Self::Finished,
        Self::Days,
        Self::Share,
        Self::Late,
    ];

    const fn name(self) -> &'static str {
        match self {
            Self::Id => "WBS ID",
            Self::Part => "구분",
            Self::Requirement => "관련 요구사항",
            Self::Name => "작업 패키지",
            Self::Output => "산출물",
            Self::Until => "끝났다고 볼 조건",
            Self::Owner => "담당",
            Self::After => "선행 작업",
            Self::Start => "시작",
            Self::End => "완료 예정일",
            Self::Status => "상태",
            Self::Finished => "실제 완료일",
            Self::Days => "공수(일)",
            Self::Share => "비중(%)",
            Self::Late => "지연(일)",
        }
    }

    const fn width(self) -> f64 {
        match self {
            Self::Owner | Self::Status => 11.0,
            Self::Id => 12.0,
            Self::Start | Self::Days | Self::Share | Self::Late => 13.0,
            Self::After => 14.0,
            Self::Part | Self::End | Self::Finished => 16.0,
            Self::Requirement => 20.0,
            Self::Output => 28.0,
            Self::Name => 40.0,
            Self::Until => 42.0,
        }
    }

    fn format(self) -> Format {
        match self {
            Self::Requirement | Self::Name | Self::Output | Self::Until => boxed(),
            Self::Start | Self::End | Self::Finished => middle().set_num_format("yyyy-mm-dd"),
            Self::Share => middle().set_num_format("0.0"),
            Self::Late => middle().set_num_format("+0;-0;0"),
            Self::Id | Self::Part | Self::Owner | Self::After | Self::Status | Self::Days => middle(),
        }
    }

    /// 아무도 적지 않은 열은 만들지 않는다.
    fn is_used(self, plan: &Plan) -> bool {
        match self {
            Self::Requirement => plan.tasks().any(|task| !task.requirement.is_empty()),
            Self::Output => plan.tasks().any(|task| !task.output.is_empty()),
            Self::Until => plan.tasks().any(|task| !task.until.is_empty()),
            Self::Owner => plan.tasks().any(|task| !task.owner.is_empty()),
            Self::Start | Self::End | Self::Late => plan.timeline.is_some(),
            Self::Finished => plan.timeline.is_some() || plan.tasks().any(|task| task.finished.is_some()),
            Self::Days => plan.effort,
            Self::Id | Self::Part | Self::Name | Self::After | Self::Status | Self::Share => true,
        }
    }
}

/// WBS 시트의 열과 마지막 줄.
pub(crate) struct Table {
    heads: Vec<Head>,
    pub last: u32,
}

impl Table {
    pub fn new(plan: &Plan) -> Self {
        Self {
            heads: Head::ALL.into_iter().filter(|head| head.is_used(plan)).collect(),
            last: 1 + plan.groups.iter().map(|group| 1 + group.tasks.len() as u32).sum::<u32>(),
        }
    }

    pub fn has(&self, head: Head) -> bool {
        self.heads.contains(&head)
    }

    fn number(&self, head: Head) -> u32 {
        (1..).zip(&self.heads).find(|(_, one)| **one == head).map_or(0, |(n, _)| n)
    }

    fn letter(&self, head: Head) -> String {
        column(self.number(head))
    }

    fn width(&self) -> u32 {
        self.heads.len() as u32
    }

    /// 다른 시트에서 본 열 전체.
    pub fn area(&self, head: Head) -> String {
        let letter = self.letter(head);
        format!("WBS!${letter}$2:${letter}${}", self.last)
    }

    /// 그날까지의 비중의 합. `head` 는 계획이면 완료 예정일, 실제면 실제 완료일이다.
    pub fn share_until(&self, head: Head, until: &str) -> String {
        format!("ROUND(SUMIFS({},{},\"<=\"&{until})/100,4)", self.area(Head::Share), self.area(head))
    }

    /// WBS 시트에서 같은 번호의 칸을 보이는 수식. 정렬해도 맞게 번호로 찾는다. `here` 는 번호가 적힌 칸이다.
    pub fn linked(&self, head: Head, here: &str, now: Cell) -> Cell {
        let of = |head| format!("INDEX({},MATCH({here},{},0))", self.area(head), self.area(Head::Id));
        let found = of(head);
        if head == Head::Status && self.has(Head::Finished) {
            // 끝났는지는 완료일로 정한다.
            let (finished, done) = (of(Head::Finished), Status::Done);
            return Cell::formula(
                format!("IF({finished}<>\"\",\"{done}\",IF({found}=\"{done}\",\"완료일 없음\",{found}))"),
                now,
            );
        }
        Cell::formula(format!("IF({found}=\"\",\"\",{found})"), now)
    }

    fn cell(&self, head: Head, row: u32, part: &str, task: &Task, plan: &Plan) -> Cell {
        match head {
            Head::Id => Cell::text(&task.id.to_string()),
            Head::Part => Cell::text(if task.waits() { WAIT } else { part }),
            Head::Requirement => Cell::text(&task.requirement),
            Head::Name => Cell::text(&task.name),
            Head::Output => Cell::text(&task.output),
            Head::Until => Cell::text(&task.until),
            Head::Owner => Cell::text(&task.owner),
            Head::After => Cell::text(&ids(&task.after)),
            Head::Start => task.span.map(|span| span.start).into(),
            Head::End => task.end().into(),
            Head::Status => Cell::text(task.status.name()),
            Head::Finished => task.finished.into(),
            Head::Days => task.days.into(),
            Head::Share if task.waits() || !plan.effort => task.share.into(),
            Head::Share => {
                let [id, part, days] = [Head::Id, Head::Part, Head::Days].map(|head| self.letter(head));
                // 'TEST' 라는 묶음의 줄은 '구분'이 비어 있다. 거기 적은 공수는 세지 않는다.
                let whole = format!(
                    "SUMIFS({days}$2:{days}${last},{id}$2:{id}${last},\"T*\",{part}$2:{part}${last},\"?*\")",
                    last = self.last
                );
                Cell::formula(format!("IF({whole}=0,0,{days}{row}*100/{whole})"), task.share.into())
            }
            Head::Late => {
                let (end, done) = (self.letter(Head::End), self.letter(Head::Finished));
                Cell::formula(
                    format!(
                        "IF(NOT(ISNUMBER({end}{row})),\"\",IF({done}{row}=\"\",IF(TODAY()>{end}{row},TODAY()-{end}{row},\"\"),{done}{row}-{end}{row}))"
                    ),
                    late(task, plan),
                )
            }
        }
    }
}

pub(crate) fn late(task: &Task, plan: &Plan) -> Cell {
    task.late(plan.today).map(f64::from).into()
}

pub(crate) fn ids(ids: &[wbs_domain::Id]) -> String {
    ids.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")
}

/// '1. 규칙 (PR 1)' 에서 '규칙'. 번호뿐이면 그대로 쓴다. 빈 칸이면 묶음의 줄로 보인다.
fn part(name: &str) -> String {
    let named = without_order(name);
    let order = named.rfind("(PR ").filter(|at| {
        let inside = named.get(at + 4..).and_then(|rest| rest.strip_suffix(')'));
        inside.is_some_and(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
    });
    let short = order.and_then(|at| named.get(..at)).unwrap_or(named).trim();
    [short, name, "작업"]
        .into_iter()
        .find(|name| !name.is_empty())
        .unwrap_or_default()
        .to_owned()
}

pub(crate) fn group() -> Format {
    // 접은 글이 아래 줄을 밀지 않게 한 줄로 둔다.
    boxed()
        .unset_text_wrap()
        .set_bold()
        .set_font_color(NAVY)
        .set_background_color(0xE8_EDF4)
}

pub(crate) fn sheet(plan: &Plan, table: &Table) -> Result<Page, XlsxError> {
    let mut page = Page::new(NAME, table.heads.iter().map(|head| head.width()).collect())?;
    page.freeze(1, table.number(Head::Name))?;
    page.heads(&table.heads.iter().map(|head| head.name()).collect::<Vec<_>>())?;
    let formats: Vec<Format> = table.heads.iter().map(|head| head.format()).collect();
    let group_format = group();
    let mut row = 1;
    for group in &plan.groups {
        row += 1;
        for (n, _) in (1..).zip(&table.heads) {
            let cell = if n == 1 { Cell::text(&group.name) } else { Cell::Empty };
            page.put((row, n), &cell, &group_format)?;
        }
        let part = part(&group.name);
        for task in &group.tasks {
            row += 1;
            let cells: Vec<Cell> = table.heads.iter().map(|head| table.cell(*head, row, &part, task, plan)).collect();
            page.line(row, &cells, &formats)?;
        }
    }
    page.filter((table.last, table.width()))?;
    page.repeat(1, 1)?;
    rules(&mut page, plan, table)?;
    Ok(page)
}

/// 적을 수 있는 것과, 빠졌거나 어긋난 칸의 색.
fn rules(page: &mut Page, plan: &Plan, table: &Table) -> Result<(), XlsxError> {
    let rows = (2, table.last);
    let whole = |head| ((2, table.number(head)), (table.last, table.number(head)));
    let status = table.letter(Head::Status);
    page.accept(
        table.number(Head::Status),
        rows,
        &DataValidation::new().allow_list_strings(&Status::ALL.map(Status::name))?,
    )?;
    if plan.effort {
        let days = table.letter(Head::Days);
        let (from, to) = whole(Head::Days);
        page.when(from, to, &format!("AND(LEFT($A2,1)=\"T\",$B2<>\"\",N({days}2)<=0)"), missing())?;
        // 명령이 받는 것과 같다. 기다리는 일에는 공수가 없다.
        let more = DataValidation::new().allow_custom(Formula::new(format!(
            "AND(LEFT($A2,1)=\"T\",$B2<>\"\",ISNUMBER({days}2),{days}2>0,{days}2<{TOO_MANY_DAYS})"
        )));
        page.accept(
            table.number(Head::Days),
            rows,
            &more
                .set_error_title("공수(일)")?
                .set_error_message("T 작업에 0보다 크고 10,000보다 작은 수로 적는다")?,
        )?;
    }
    if table.has(Head::Finished) {
        let done = table.letter(Head::Finished);
        let (from, to) = whole(Head::Status);
        page.when(from, to, &format!("AND({done}2<>\"\",{status}2=\"\")"), missing())?;
        page.when(from, to, &format!("AND({done}2<>\"\",{status}2<>\"{}\")", Status::Done), bad())?;
        let (from, to) = whole(Head::Finished);
        page.when(from, to, &format!("AND({done}2=\"\",{status}2=\"{}\")", Status::Done), missing())?;
        let past = DataValidationRule::Between(Formula::new(OLDEST), Formula::new("TODAY()"));
        let past = DataValidation::new().allow_date_formula(past);
        let past = past
            .set_error_title("실제 완료일")?
            .set_error_message("오늘까지의 날짜를 2026-01-31 처럼 적는다")?;
        page.accept(table.number(Head::Finished), rows, &past)?;
    }
    if table.has(Head::Late) {
        let late = table.letter(Head::Late);
        let (from, to) = whole(Head::Late);
        page.when(from, to, &format!("AND(ISNUMBER({late}2),{late}2>0)"), bad())?;
        page.when(from, to, &format!("AND(ISNUMBER({late}2),{late}2<=0)"), good())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::part;

    #[test]
    fn the_part_is_the_name_without_its_order() {
        for (name, shown) in [
            ("1. 규칙 (PR 1)", "규칙"),
            ("규칙", "규칙"),
            ("12.규칙(PR 3)", "규칙"),
            ("규칙 (PR 준비)", "규칙 (PR 준비)"),
            ("3일 안에", "3일 안에"),
            ("1.", "1."),
            ("", "작업"),
        ] {
            assert_eq!(shown, part(name));
        }
    }
}
