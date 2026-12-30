//! 비중, 지연, 진척률, 일정표의 칸. 엑셀이 수식으로 세는 것과 같은 값을 센다.

use std::collections::BTreeMap;

use crate::{Day, Plan, PlannedGroup, Refused, Task, refuse};

/// 이보다 길면 일정표의 한 칸을 한 주로 한다.
const MOST_DAYS: i32 = 92;
/// 늦게 끝난 것도 보이게 마지막 예정일 뒤에 더 두는 날과 주.
const MORE_DAYS: i32 = 14;
const MORE_WEEKS: i32 = 4;
const MOST_STEPS: usize = 1000;

/// 엑셀의 ROUND 와 TEXT 처럼 반올림한다. 0.5 를 언제나 0 에서 먼 쪽으로 보내고, 엑셀처럼 열다섯 자리까지만 본다.
pub fn half_up(value: f64, digits: i32) -> f64 {
    let written = format!("{value:.14e}");
    let parsed = written.split_once('e').and_then(|(number, power)| {
        let number: i128 = number.replace('.', "").parse().ok()?;
        Some((number, power.parse::<i32>().ok()? - 14 + digits))
    });
    match parsed {
        Some((number, power @ -38..0)) => {
            let unit = 10_i128.pow(power.unsigned_abs());
            let rounded = (number.abs() + unit / 2) / unit * number.signum();
            rounded as f64 / 10_f64.powi(digits)
        }
        Some((_, ..-38)) => 0.0,
        _ => value,
    }
}

/// 일정표의 칸들. 한 칸은 하루이거나 월요일에 시작하는 한 주다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Timeline {
    /// 칸마다의 첫날.
    pub steps: Vec<Day>,
    /// 한 칸의 날수.
    pub step: i32,
    /// 보이는 첫날과 마지막 날.
    pub first: Day,
    pub last: Day,
}

impl Timeline {
    pub(crate) fn new(groups: &[PlannedGroup], milestones: &BTreeMap<Day, String>, today: Day) -> Result<Self, Refused> {
        let mut days: Vec<Day> = milestones.keys().copied().collect();
        let mut going = false;
        for task in groups.iter().flat_map(|group| &group.tasks) {
            days.extend(task.span.iter().flat_map(|span| [span.start, span.end]));
            days.extend(task.finished);
            going |= !task.done;
        }
        let (Some(first), Some(last)) = (days.iter().copied().min(), days.iter().copied().max()) else {
            return refuse!("일정에 날짜가 없다");
        };
        // 오늘은 뒤로만 늘린다. 계획이 모두 앞날의 것이면 오늘부터 보일 까닭이 없다.
        let last = if going { last.max(today) } else { last };
        let long = last.since(first) + 1 >= MOST_DAYS;
        let (first, step, more): (Day, i32, i32) = if long {
            (first.plus(-first.weekday()), 7, MORE_WEEKS * 7)
        } else {
            (first, 1, MORE_DAYS)
        };
        let last = if going { last.plus(more) } else { last };
        let steps: Vec<Day> = first.to(last).step_by(step.unsigned_abs() as usize).collect();
        if steps.len() > MOST_STEPS {
            return refuse!("일정이 너무 길다: {first} ~ {last}. 날짜를 확인한다");
        }
        // 한 칸이 한 주면 마지막 주의 일요일까지 보인다.
        let last = steps.last().map_or(last, |day| day.plus(step - 1));
        Ok(Self { steps, step, first, last })
    }

    pub fn last_day_of(&self, first: Day) -> Day {
        first.plus(self.step - 1)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Verdict {
    AllDone,
    OnlyWaits,
    OnTrack,
    /// 몇 %p 늦은가.
    Behind(f64),
}

/// 오늘까지의 진척.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Progress {
    pub planned: f64,
    pub actual: f64,
    /// 실제에서 계획을 뺀 것. 늦었으면 음수다.
    pub gap: f64,
    /// 늦은 일의 수. 기다리는 일도 센다.
    pub late: usize,
    pub verdict: Verdict,
}

impl Task {
    /// 며칠 늦었나. 일찍 끝냈으면 음수다. 끝나지 않았고 예정일이 지나지 않았으면 없다.
    pub fn late(&self, today: Day) -> Option<i32> {
        let end = self.end()?;
        match self.finished {
            Some(day) => Some(day.since(end)),
            None => Some(today.since(end)).filter(|days| *days > 0),
        }
    }
}

impl Plan {
    /// `until` 까지 `day` 가 온 작업의 비중을 더한 것. 1 이 모두다.
    fn sum(&self, until: Day, day: impl Fn(&Task) -> Option<Day>) -> f64 {
        let come = self.tasks().filter(|task| day(task).is_some_and(|day| day <= until));
        half_up(come.filter_map(|task| task.share).sum::<f64>() / 100.0, 4)
    }

    pub fn planned(&self, until: Day) -> f64 {
        self.sum(until, Task::end)
    }

    pub fn actual(&self, until: Day) -> f64 {
        self.sum(until, |task| task.finished)
    }

    pub fn progress(&self) -> Progress {
        let (planned, actual) = (self.planned(self.today), self.actual(self.today));
        let left = |waits: bool| self.tasks().any(|task| task.waits() == waits && task.finished.is_none());
        let gap = half_up(actual - planned, 4);
        // 진척률로 정하면 아주 작은 작업이 남아도 끝난 것이 된다.
        let verdict = match (left(false), left(true)) {
            (false, false) => Verdict::AllDone,
            (false, true) => Verdict::OnlyWaits,
            _ if actual >= planned => Verdict::OnTrack,
            _ => Verdict::Behind(half_up(-gap * 100.0, 1)),
        };
        Progress {
            planned,
            actual,
            gap,
            late: self
                .tasks()
                .filter(|task| task.late(self.today).is_some_and(|days| days > 0))
                .count(),
            verdict,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_rounded_as_excel_rounds_them() {
        for (value, digits, rounded) in [
            (0.03125, 4, 0.0313),
            (0.312_449_999_999, 4, 0.3124),
            (0.25, 1, 0.3),
            (-0.25, 1, -0.3),
            (0.0, 4, 0.0),
            (1e-60, 4, 0.0),
            (1.005, 2, 1.01),
            (12345.0, 1, 12345.0),
            (1e20, 1, 1e20),
        ] {
            assert_eq!(rounded, half_up(value, digits), "{value}");
        }
    }
}
