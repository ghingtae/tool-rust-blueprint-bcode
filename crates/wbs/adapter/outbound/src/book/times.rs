//! 일정표와, 그래프가 읽는 숨긴 시트(진척계산).

use rust_xlsxwriter::{
    Chart, ChartEmptyCells, ChartFont, ChartLine, ChartLineDashType, ChartMarker, ChartMarkerType, ChartSolidFill, Format, XlsxError,
};
use wbs_domain::{Day, Plan, Status, Task, Timeline, Verdict};

use super::work::{Head, Table, group, late};
use crate::sheet::{
    Cell, GRAY, INK, NAVY, Page, REST, USUAL, bad, boxed, column, head, height_of, label, lines, middle, painted, plain, title,
};

const PROGRESS: &str = "진척계산";
/// 날짜 앞의 열.
const LEFT: u32 = 7;
/// 첫 작업의 줄. 그 위의 석 줄이 머리글이다.
const TOP: u32 = 15;
const HEAD: u32 = TOP - 3;
const DAY_WIDTH: f64 = 4.2;

/// 막대의 뜻과 색.
const PLANNED: (&str, u32) = ("계획", 0xBC_CBE0);
const DOING: (&str, u32) = ("진행 중 (상태 '진행')", 0x4A_86C8);
const DONE: (&str, u32) = ("완료 (실제 완료일 입력)", 0x4F_9D69);
const LATE: (&str, u32) = ("밀림 (예정일이 지났는데 끝나지 않음)", 0xD9_534F);
const OVER: (&str, u32) = ("예정일을 넘겨 일한 기간", 0xF0_AD4E);
const WAITING: (&str, u32) = ("외부 대기", 0xA4_8BC4);
const RESTING: (&str, u32) = ("쉬는 날", REST);

pub(crate) fn sheet(plan: &Plan, timeline: &Timeline, table: &Table) -> Result<Page, XlsxError> {
    let mut widths = vec![9.0, 34.0, 9.0, 7.0, 8.0, 8.0, 8.0];
    widths.extend(timeline.steps.iter().map(|_| DAY_WIDTH));
    let mut page = Page::new("일정표", widths)?;
    page.freeze(TOP - 1, LEFT)?;
    page.repeat(HEAD, TOP - 1)?;
    page.sheet.set_repeat_columns(0, LEFT as u16 - 1)?;
    page.put((1, 1), &Cell::text("일정표"), &title())?;
    let note = plain().set_font_color(GRAY);
    let how = "입력은 WBS 시트에서만 한다. 끝나면 실제 완료일을 적고 상태를 '완료'로, 하고 있으면 '진행'으로. 이 시트는 저절로 바뀐다.";
    page.put((1, 3), &Cell::text(how), &note)?;
    page.height(1, 28.0)?;
    // 높이를 정해 두어야 그래프가 날짜를 가리지 않는다.
    for row in 2..HEAD {
        page.height(row, USUAL)?;
    }
    summary(&mut page, plan, timeline, table)?;
    for (row, (name, color)) in (3..).zip([PLANNED, DOING, DONE, LATE, OVER, WAITING, RESTING]) {
        page.put((row, 3), &Cell::Empty, &boxed().set_background_color(color))?;
        page.put((row, 4), &Cell::text(name), &note)?;
    }
    let days = Days::new(plan, timeline);
    days.head(&mut page, plan)?;
    let last = days.rows(&mut page, plan, table)?;
    days.bars(&mut page, last)?;
    page.when((TOP, 4), (last, 4), &format!("AND(ISNUMBER(D{TOP}),D{TOP}>0)"), bad())?;
    page.sheet
        .insert_chart_with_offset(1, LEFT as u16 + 2, &chart(plan, timeline), 0, 3)?;
    Ok(page)
}

/// 오늘까지의 진척과 한 줄 판정.
fn summary(page: &mut Page, plan: &Plan, timeline: &Timeline, table: &Table) -> Result<(), XlsxError> {
    let now = plan.progress();
    let percent = middle().set_num_format("0.0%");
    let rows = [
        (
            "기준일",
            Cell::formula("TODAY()", Cell::Day(plan.today)),
            middle().set_num_format("yyyy-mm-dd"),
        ),
        (
            "계획",
            Cell::formula(table.share_until(Head::End, "B3"), Cell::Number(now.planned)),
            percent.clone(),
        ),
        (
            "실제",
            Cell::formula(table.share_until(Head::Finished, "B3"), Cell::Number(now.actual)),
            percent.clone(),
        ),
        ("차이", Cell::formula("B5-B4", Cell::Number(now.gap)), percent),
        (
            "늦은 일",
            Cell::formula(format!("COUNTIF({},\">0\")", table.area(Head::Late)), Cell::Number(now.late as f64)),
            middle(),
        ),
        (
            "판정",
            Cell::formula(verdict(plan, timeline, table), Cell::Text(told(now.verdict))),
            middle(),
        ),
    ];
    for (row, (name, cell, format)) in (3..).zip(rows) {
        page.put((row, 1), &Cell::text(name), &label())?;
        page.put((row, 2), &cell, &format)?;
    }
    page.when((6, 2), (6, 2), "B6<0", bad())
}

fn told(verdict: Verdict) -> String {
    match verdict {
        Verdict::AllDone => "모든 작업을 끝냈다".to_owned(),
        Verdict::OnlyWaits => "외부 대기만 남았다".to_owned(),
        Verdict::OnTrack => "계획대로 가고 있다".to_owned(),
        Verdict::Behind(points) => format!("계획보다 {points:.1}%p 늦다"),
    }
}

/// `told` 와 같은 말을 엑셀이 다시 정하는 수식. 진척률로 정하면 작은 작업이나 공수를 지운 작업이 남아도 끝난 것이 된다.
fn verdict(plan: &Plan, timeline: &Timeline, table: &Table) -> String {
    let [id, end, done, days] = [Head::Id, Head::End, Head::Finished, Head::Days].map(|head| table.area(head));
    let date = |day: Day| {
        let (year, month, day) = day.ymd();
        format!("DATE({year},{month},{day})")
    };
    let outside = format!(
        "COUNTIF({done},\">\"&{})+COUNTIF({done},\"<\"&{})>0",
        date(timeline.last),
        date(timeline.first)
    );
    // 묶음의 제목이 T 로 시작해도 예정일은 없다.
    let tasks = format!("COUNTIFS({id},\"T*\",{end},\">0\"");
    let all_done = format!("{tasks},{done},\"<=\"&B3)={tasks})");
    // X 에는 예정일이 없을 수 있어 완료일의 수로 센다.
    let waits = plan.tasks().filter(|task| task.waits()).count();
    let nothing_waits = format!("COUNTIFS({id},\"X*\",{done},\">0\",{done},\"<=\"&B3)={waits}");
    let blank = format!("{tasks},{days},\">0\")<{tasks})");
    format!(
        "IF({outside},\"완료일이 일정표의 날짜를 벗어났다. 엑셀을 새로 만든다\",IF({all_done},IF({nothing_waits},\"모든 작업을 끝냈다\",\"외부 대기만 남았다\"),\
         IF({blank},\"공수가 빈 작업이 있다. WBS 시트의 붉은 칸을 채운다\",IF(B5>=B4,\"계획대로 가고 있다\",\"계획보다 \"&TEXT(ROUND(B4-B5,4)*100,\"0.0\")&\"%p 늦다\"))))"
    )
}

/// 날짜의 열들.
struct Days<'p> {
    timeline: &'p Timeline,
    /// 칸마다 쉬는가. 한 칸이 한 주면 그 주를 모두 쉴 때다.
    off: Vec<bool>,
}

impl<'p> Days<'p> {
    fn new(plan: &Plan, timeline: &'p Timeline) -> Self {
        let off = timeline
            .steps
            .iter()
            .map(|day| day.to(timeline.last_day_of(*day)).all(|day| plan.off.has(day)));
        Self {
            timeline,
            off: off.collect(),
        }
    }

    fn columns(&self) -> impl Iterator<Item = (u32, Day, bool)> {
        (LEFT + 1..)
            .zip(&self.timeline.steps)
            .zip(&self.off)
            .map(|((n, day), off)| (n, *day, *off))
    }

    fn last_column(&self) -> u32 {
        self.columns().last().map_or(LEFT, |(n, ..)| n)
    }

    fn head(&self, page: &mut Page, plan: &Plan) -> Result<(), XlsxError> {
        for (n, name) in (1..).zip(["WBS ID", "작업 패키지", "상태", "지연", "시작", "예정일", "완료일"]) {
            page.merge((HEAD, n), (TOP - 1, n), name, &head())?;
        }
        let small = middle().unset_text_wrap().set_font_size(8);
        let work = small.clone().set_num_format("m/d").set_background_color(0xE8_EDF4);
        let rest = small.set_num_format("m/d").set_background_color(REST).set_font_color(GRAY);
        let named = middle().set_font_size(8).set_bold().set_font_color(0xC0_392B);
        let mut tallest: f64 = 1.0;
        for (n, day, off) in self.columns() {
            let format = if off { &rest } else { &work };
            page.put((HEAD, n), &Cell::Day(day), format)?;
            let weekday = if self.timeline.step == 1 { day.weekday_name() } else { '주' };
            page.put((HEAD + 1, n), &Cell::Text(weekday.to_string()), format)?;
            let names: Vec<&str> = plan
                .milestones
                .range(day..=self.timeline.last_day_of(day))
                .map(|(_, name)| name.as_str())
                .collect();
            page.put((HEAD + 2, n), &Cell::text(&names.join("\n")), &named)?;
            tallest = tallest.max(names.iter().map(|name| lines(name, DAY_WIDTH)).sum());
        }
        page.height(HEAD, USUAL)?;
        page.height(HEAD + 1, 18.0)?;
        page.height(HEAD + 2, (tallest * 12.0 + 6.0).max(20.0))?;
        // 오늘.
        let this = format!("{}${HEAD}", column(LEFT + 1));
        let today = Format::new().set_background_color(0xFF_D54F).set_font_color(INK);
        let formula = format!("AND(TODAY()>={this},TODAY()<={this}+{})", self.timeline.step - 1);
        page.when((HEAD, LEFT + 1), (HEAD + 1, self.last_column()), &formula, today)
    }

    /// WBS 시트와 같은 순서의 줄들. 마지막 줄을 돌려준다.
    fn rows(&self, page: &mut Page, plan: &Plan, table: &Table) -> Result<u32, XlsxError> {
        let (mid, short) = (middle(), middle().set_num_format("m/d"));
        let (name, late_format) = (boxed(), middle().set_num_format("+0;-0;0"));
        let formats = [&mid, &name, &mid, &late_format, &short, &short, &short];
        let (empty, closed, group_format) = (boxed(), boxed().set_background_color(REST), group());
        let mut row = TOP - 1;
        for group in &plan.groups {
            row += 1;
            for n in 1..=self.last_column() {
                let cell = if n == 1 { Cell::text(&group.name) } else { Cell::Empty };
                page.put((row, n), &cell, &group_format)?;
            }
            for task in &group.tasks {
                row += 1;
                page.line(row, &cells(task, plan, table, row), formats)?;
                page.height(row, height_of(lines(&task.name, 34.0)))?;
                for (n, _, off) in self.columns() {
                    page.put((row, n), &Cell::Empty, if off { &closed } else { &empty })?;
                }
            }
        }
        Ok(row)
    }

    /// 막대. 쉬는 날에는 그리지 않는다.
    fn bars(&self, page: &mut Page, last: u32) -> Result<(), XlsxError> {
        let mut runs: Vec<(u32, u32)> = Vec::new();
        for (n, ..) in self.columns().filter(|(_, _, off)| !off) {
            match runs.last_mut() {
                Some((_, end)) if *end + 1 == n => *end = n,
                _ => runs.push((n, n)),
            }
        }
        let (Some(&(first, _)), Some(&(_, end))) = (runs.first(), runs.last()) else {
            return Ok(());
        };
        let areas: Vec<String> = runs
            .iter()
            .map(|(from, to)| format!("{}{TOP}:{}{last}", column(*from), column(*to)))
            .collect();
        let areas = areas.join(" ");
        let here = format!("{}${HEAD}", column(first));
        let ends = if self.timeline.step > 1 {
            format!("{here}+{}", self.timeline.step - 1)
        } else {
            here.clone()
        };
        let planned = format!("ISNUMBER($E{TOP}),ISNUMBER($F{TOP}),{here}<=$F{TOP},{ends}>=$E{TOP}");
        for (formula, (_, color)) in [
            (format!("AND({planned},ISNUMBER($G{TOP}))"), DONE),
            (
                format!("AND(ISNUMBER($F{TOP}),ISNUMBER($G{TOP}),{here}>$F{TOP},{here}<=$G{TOP})"),
                OVER,
            ),
            (format!("AND({planned},LEFT($A{TOP},1)=\"X\")"), WAITING),
            (format!("AND({planned},$F{TOP}<TODAY())"), LATE),
            (format!("AND({planned},$C{TOP}=\"{}\")", Status::Doing), DOING),
            (format!("AND({planned})"), PLANNED),
        ] {
            page.when_in((TOP, first), (last, end), Some(&areas), &formula, painted(color))?;
        }
        Ok(())
    }
}

fn cells(task: &Task, plan: &Plan, table: &Table, row: u32) -> [Cell; 7] {
    let link = |head, now| table.linked(head, &format!("$A{row}"), now);
    [
        Cell::text(&task.id.to_string()),
        link(Head::Name, Cell::text(&task.name)),
        link(Head::Status, Cell::text(task.status.name())),
        link(Head::Late, late(task, plan)),
        link(Head::Start, task.span.map(|span| span.start).into()),
        link(Head::End, task.end().into()),
        link(Head::Finished, task.finished.into()),
    ]
}

/// 칸마다 그날까지의 계획과 실제. 그래프는 이 시트를 읽는다.
pub(crate) fn progress(plan: &Plan, timeline: &Timeline, table: &Table) -> Result<Page, XlsxError> {
    let mut page = Page::new(PROGRESS, vec![13.0; 4])?;
    page.hide();
    page.heads(&["날짜", "표시", "계획 누적", "실제 누적"])?;
    let (date, mid, percent) = (middle().set_num_format("yyyy-mm-dd"), middle(), middle().set_num_format("0.0%"));
    for (row, day) in (2..).zip(&timeline.steps) {
        let until = timeline.last_day_of(*day);
        let here = format!("A{row}");
        let begun = if timeline.step > 1 {
            format!("{here}-{}", timeline.step - 1)
        } else {
            here.clone()
        };
        let actual = if *day > plan.today {
            Cell::Nothing
        } else {
            Cell::Number(plan.actual(until))
        };
        let (_, month, date_of) = day.ymd();
        let cells = [
            Cell::Day(until),
            Cell::Text(format!("{month}/{date_of}")),
            Cell::formula(table.share_until(Head::End, &here), Cell::Number(plan.planned(until))),
            Cell::formula(
                format!("IF({begun}>TODAY(),NA(),{})", table.share_until(Head::Finished, &here)),
                actual,
            ),
        ];
        page.line(row, &cells, [&date, &mid, &percent, &percent])?;
    }
    Ok(page)
}

/// 계획과 실제의 누적 진척률.
fn chart(plan: &Plan, timeline: &Timeline) -> Chart {
    let mut chart = Chart::new_line();
    chart.set_name("진척 그래프").set_width(693).set_height(278);
    chart
        .title()
        .set_name("계획 대비 실제 진척률")
        .set_font(ChartFont::new().set_size(11).set_bold());
    let last = timeline.steps.len() as u32;
    let begun = timeline.steps.iter().filter(|day| **day <= plan.today).count();
    for (col, color, dash, points) in [
        (2, GRAY, ChartLineDashType::Dash, timeline.steps.len()),
        (3, NAVY, ChartLineDashType::Solid, begun),
    ] {
        let mut marker = ChartMarker::new();
        // 점이 하나면 선이 없다. 하루에 끝나는 계획과 첫날의 실제도 보이게 점을 찍는다.
        if points <= 1 {
            marker
                .set_type(ChartMarkerType::Circle)
                .set_size(7)
                .set_format(ChartSolidFill::new().set_color(color));
        } else {
            marker.set_none();
        }
        let series = chart.add_series();
        series
            .set_name((PROGRESS, 0, col))
            .set_categories((PROGRESS, 1, 1, last, 1))
            .set_values((PROGRESS, 1, col, last, col))
            .set_format(ChartLine::new().set_color(color).set_width(2.25).set_dash_type(dash))
            .set_marker(&marker);
    }
    chart.x_axis().set_text_axis(true);
    chart
        .y_axis()
        .set_min(0)
        .set_max(1)
        .set_num_format("0%")
        .set_major_gridlines_line(ChartLine::new().set_color(REST));
    // 숨긴 시트의 값도 그린다.
    chart
        .show_hidden_data()
        .show_na_as_empty_cell()
        .show_empty_cells_as(ChartEmptyCells::Gaps);
    chart
}
