//! 안내, 요구사항_대응, 외부대기_위험 시트.

use rust_xlsxwriter::XlsxError;
use wbs_domain::{Plan, Status};

use super::work::{Head, Table, ids};
use crate::sheet::{Cell, Page, bad, boxed, label, middle, title};

/// 이보다 길면 앞의 말을 이름으로 보지 않는다.
const LONGEST_LABEL: usize = 20;

pub(crate) fn guide(plan: &Plan) -> Result<Page, XlsxError> {
    let mut page = Page::new("안내", vec![22.0, 110.0])?;
    page.put(
        (1, 1),
        &Cell::text(if plan.title.is_empty() { "WBS" } else { &plan.title }),
        &title(),
    )?;
    page.height(1, 32.0)?;
    let line = |name: &str, text: &str| (name.to_owned(), text.to_owned());
    let mut lines = plan.info.clone();
    lines.extend(plan.notes.iter().map(|note| match note.split_once(": ") {
        Some((name, text)) if name.chars().count() <= LONGEST_LABEL => line(name, text),
        _ => line("설명", note),
    }));
    if !plan.out.is_empty() {
        lines.push((wbs_domain::OUT_OF_SCOPE.to_owned(), plan.out.join("\n")));
    }
    let states = Status::ALL.map(Status::name).join(" / ");
    let mut meanings = vec![
        line(
            "WBS ID",
            "할 일 목록(tasks.md)의 번호. T 는 작업, X 는 사람이나 밖을 기다리는 일이다",
        ),
        line("선행 작업", "끝나야 시작할 수 있는 작업"),
        line(
            "상태",
            &format!(
                "{states}{}",
                if plan.timeline.is_some() {
                    ". 진척률은 상태가 아니라 실제 완료일로 센다"
                } else {
                    ""
                }
            ),
        ),
        line("비중(%)", "전체에서 이 작업이 차지하는 몫. 공수(일)로 나눈다. 기다리는 일에는 없다"),
    ];
    if plan.timeline.is_some() {
        meanings.extend([
            line(
                "실제 완료일",
                "작업을 끝낸 날짜를 적고 상태를 완료로 바꾼다. 하나만 적으면 나머지 칸이 붉다. 날짜를 적으면 지연, 일정표의 색, 진척률, 그래프가 바뀐다",
            ),
            line(
                "지연(일)",
                "실제 완료일 − 완료 예정일. +는 늦음, −는 빠름. 끝나지 않았는데 예정일이 지났으면 오늘까지 늦어진 날수. 외부 대기도 센다",
            ),
            line(
                "일정표",
                "계획과 실제를 한 화면에서 본다. 입력은 WBS 시트에서만 한다. WBS 시트는 정렬해도 된다. 작업은 번호(WBS ID)로 찾는다",
            ),
        ]);
    } else {
        if plan.tasks().any(|task| task.finished.is_some()) {
            meanings.push(line(
                "실제 완료일",
                "작업을 끝낸 날짜를 적고 상태를 완료로 바꾼다. 하나만 적으면 나머지 칸이 붉다",
            ));
        }
        meanings.push(line(
            "날짜",
            "시작과 끝을 아직 정하지 않았다. 시작일이나 마감일이 정해지면 일정표와 진척 그래프를 함께 만든다",
        ));
    }
    let formats = [label(), boxed()];
    let mut row = 3;
    for lines in [lines, meanings] {
        for (name, text) in lines {
            page.line(row, &[Cell::text(&name), Cell::text(&text)], &formats)?;
            row += 1;
        }
        // 목록의 글과 열의 뜻 사이를 한 줄 띈다.
        row += 1;
    }
    Ok(page)
}

pub(crate) fn requirements(plan: &Plan) -> Result<Page, XlsxError> {
    let mut page = Page::new("요구사항_대응", vec![20.0, 18.0, 70.0, 24.0, 34.0])?;
    page.freeze(1, 2)?;
    page.heads(&["출처", "요구사항", "내용", "대응 WBS", "비고"])?;
    let format = boxed();
    let mut last = 1;
    for (row, one) in (2..).zip(&plan.requirements) {
        // 맡은 작업이 없는 요구사항이 눈에 띄어야 한다.
        let tasks = if one.tasks.is_empty() {
            "없음".to_owned()
        } else {
            ids(&one.tasks)
        };
        let cells = [&one.source, &one.item, &one.text, &tasks, &one.note].map(|text| Cell::text(text));
        page.line(row, &cells, std::iter::repeat(&format))?;
        last = row;
    }
    page.when((2, 4), (last, 4), "D2=\"없음\"", bad())?;
    page.filter((last, 5))?;
    page.repeat(1, 1)?;
    Ok(page)
}

pub(crate) fn waits(plan: &Plan, table: &Table) -> Result<Page, XlsxError> {
    let mut page = Page::new("외부대기_위험", vec![10.0, 56.0, 24.0, 64.0, 12.0, 11.0])?;
    page.freeze(1, 0)?;
    page.heads(&["ID", "내용", "영향 작업", "대응", "확인일", "상태"])?;
    let (text, mid, date) = (boxed(), middle(), middle().set_num_format("yyyy-mm-dd"));
    let mut row = 1;
    for task in plan.tasks().filter(|task| task.waits()) {
        row += 1;
        let here = format!("$A{row}");
        let what = if task.until.is_empty() {
            task.name.clone()
        } else {
            format!("{}\n{}", task.name, task.until)
        };
        let checked = if table.has(Head::Finished) {
            table.linked(Head::Finished, &here, task.finished.into())
        } else {
            Cell::Empty
        };
        let cells = [
            Cell::text(&task.id.to_string()),
            Cell::text(&what),
            Cell::text(&plan.touched(task).join(", ")),
            Cell::text(&task.response),
            checked,
            table.linked(Head::Status, &here, Cell::text(task.status.name())),
        ];
        page.line(row, &cells, [&mid, &text, &text, &text, &date, &mid])?;
    }
    for risk in &plan.risks {
        row += 1;
        let cells = [&risk.id, &risk.text, &risk.impact, &risk.response, &risk.checked, &risk.status].map(|text| Cell::text(text));
        page.line(row, &cells, [&mid, &text, &text, &text, &mid, &mid])?;
    }
    page.repeat(1, 1)?;
    Ok(page)
}
