//! 날짜와 쉬는 날.

use std::collections::BTreeSet;
use std::fmt;

use crate::{Refused, refuse};

pub const WEEKDAYS: [char; 7] = ['월', '화', '수', '목', '금', '토', '일'];

/// 엑셀의 날짜 번호. 1899-12-30 이 0 이다.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Day(i32);

/// 1899-12-30 부터 1970-01-01 까지의 날수.
const UNIX: i32 = 25569;

impl Day {
    /// 없는 날(2월 30일)이면 `None` 이다.
    pub fn new(year: i32, month: i32, day: i32) -> Option<Self> {
        if !(1..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
            return None;
        }
        // 3월을 한 해의 처음으로 두면 윤일이 해의 끝에 온다.
        let shifted = if month > 2 { year } else { year - 1 };
        let era = shifted.div_euclid(400);
        let of_era = shifted - era * 400;
        let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
        let made = Self(era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468 + UNIX);
        (made.ymd() == (year, month, day)).then_some(made)
    }

    pub fn ymd(self) -> (i32, i32, i32) {
        let days = self.0 - UNIX + 719_468;
        let era = days.div_euclid(146_097);
        let of_era = days - era * 146_097;
        let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
        let of_year = of_era - (365 * year + year / 4 - year / 100);
        let shifted = (5 * of_year + 2) / 153;
        let month = if shifted < 10 { shifted + 3 } else { shifted - 9 };
        let year = year + era * 400 + i32::from(month <= 2);
        (year, month, of_year - (153 * shifted + 2) / 5 + 1)
    }

    /// `2026-01-31`. 계획에 쓸 만한 해(2000년부터 2100년)만 받는다. 연도를 잘못 적으면 일정표가 수천 칸이 된다.
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('-');
        let mut number = |most: usize| {
            let part = parts.next()?;
            let fits = (1..=most).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit());
            fits.then(|| part.parse().ok()).flatten()
        };
        let (year, month, day) = (number(4)?, number(2)?, number(2)?);
        let known = parts.next().is_none() && (2000..=2100).contains(&year);
        known.then(|| Self::new(year, month, day)).flatten()
    }

    pub(crate) fn read(text: &str, place: &str) -> Result<Self, Refused> {
        match Self::parse(text) {
            Some(day) => Ok(day),
            None => refuse!("{place} 를 날짜로 읽지 못했다. 2000년부터 2100년까지의 날을 2026-01-31 처럼 적는다: {text}"),
        }
    }

    pub fn serial(self) -> i32 {
        self.0
    }

    pub fn plus(self, days: i32) -> Self {
        Self(self.0 + days)
    }

    /// `other` 부터 이날까지 며칠인가.
    pub fn since(self, other: Self) -> i32 {
        self.0 - other.0
    }

    /// 월요일이 0 이다.
    pub fn weekday(self) -> i32 {
        (self.0 + 5).rem_euclid(7)
    }

    pub fn weekday_name(self) -> char {
        WEEKDAYS
            .into_iter()
            .zip(0..)
            .find(|(_, n)| *n == self.weekday())
            .map_or(' ', |(name, _)| name)
    }

    /// 이날부터 `last` 까지. `last` 도 든다.
    pub fn to(self, last: Self) -> impl Iterator<Item = Self> + Clone {
        (self.0..=last.0).map(Self)
    }
}

impl fmt::Display for Day {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (year, month, day) = self.ymd();
        write!(f, "{year:04}-{month:02}-{day:02}")
    }
}

/// 쉬는 요일과 쉬는 날.
#[derive(Debug, Clone)]
pub struct DaysOff {
    weekdays: BTreeSet<char>,
    dates: BTreeSet<Day>,
}

impl DaysOff {
    /// 적지 않으면 토요일과 일요일을 쉰다.
    pub fn new(weekdays: Option<&[String]>, dates: &[String]) -> Result<Self, Refused> {
        let mut resting = BTreeSet::new();
        for name in weekdays.map_or_else(|| vec!["토", "일"], |given| given.iter().map(String::as_str).collect()) {
            match WEEKDAYS.into_iter().find(|day| day.to_string() == name) {
                Some(day) => resting.insert(day),
                None => return refuse!("off 의 weekdays 는 월, 화, 수, 목, 금, 토, 일 가운데 쉬는 요일이다: {name}"),
            };
        }
        if resting.len() == WEEKDAYS.len() {
            return refuse!("off 의 weekdays 는 월, 화, 수, 목, 금, 토, 일 가운데 쉬는 요일이다. 일하는 요일이 하나는 있어야 한다");
        }
        let dates = dates.iter().map(|text| Day::read(text, "off 의 dates"));
        Ok(Self {
            weekdays: resting,
            dates: dates.collect::<Result<_, _>>()?,
        })
    }

    pub fn has(&self, day: Day) -> bool {
        self.weekdays.contains(&day.weekday_name()) || self.dates.contains(&day)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_is_the_number_excel_uses() {
        for (text, serial, weekday) in [
            ("2000-01-01", 36526, '토'),
            ("2027-03-01", 46447, '월'),
            ("2024-02-29", 45351, '목'),
        ] {
            let day = Day::parse(text).unwrap();
            assert_eq!(
                (serial, weekday, text),
                (day.serial(), day.weekday_name(), day.to_string().as_str())
            );
        }
    }

    #[test]
    fn every_day_goes_there_and_back() {
        let (first, last) = (Day::parse("2000-01-01").unwrap(), Day::parse("2100-12-31").unwrap());
        assert_eq!(36890, first.to(last).count());
        for day in first.to(last) {
            let (year, month, date) = day.ymd();
            assert_eq!(Some(day), Day::new(year, month, date));
        }
    }

    #[test]
    fn what_is_not_a_day_is_not_read() {
        for text in [
            "",
            "내일",
            "2027-02-30",
            "2027-13-01",
            "1999-12-31",
            "2101-01-01",
            "9999-12-31",
            "2027-01",
            "2027-01-01-01",
            "2027-+1-01",
            "2027-001-01",
        ] {
            assert_eq!(None, Day::parse(text), "{text}");
        }
        assert_eq!(Day::parse("2027-01-04"), Day::parse("2027-1-4"));
    }

    #[test]
    fn the_weekend_is_off_unless_told() {
        let saturday = Day::parse("2027-01-09").unwrap();
        assert!(DaysOff::new(None, &[]).unwrap().has(saturday));
        let off = DaysOff::new(Some(&["수".to_owned()]), &["2027-01-08".to_owned()]).unwrap();
        assert_eq!(
            [true, false, true],
            [off.has(saturday.plus(-1)), off.has(saturday), off.has(saturday.plus(-3))]
        );
        let every: Vec<String> = WEEKDAYS.iter().map(char::to_string).collect();
        assert!(DaysOff::new(Some(&every), &[]).is_err());
        assert!(DaysOff::new(Some(&["토요일".to_owned()]), &[]).is_err());
    }
}
