//! 시트 하나에 칸을 쓰는 법. 줄과 열은 엑셀의 수식처럼 1부터 센다. 수식의 글과 어긋나지 않게 한곳에서만 바꾼다.

use rust_xlsxwriter::{Color, ConditionalFormatFormula, DataValidation, Format, FormatAlign, FormatBorder, Formula, Worksheet, XlsxError};
use wbs_domain::Day;

pub(crate) const NAVY: u32 = 0x1F_3A5F;
pub(crate) const GRAY: u32 = 0x8A_8A8A;
pub(crate) const INK: u32 = 0x22_2222;
pub(crate) const REST: u32 = 0xE3_E3E3;
const LINE: u32 = 0xD0_D4DA;
const FONT: &str = "맑은 고딕";
/// 엑셀이 받는 줄의 높이.
const TALLEST: f64 = 409.0;
pub(crate) const USUAL: f64 = 22.0;

/// 글꼴과 자리. 칸마다의 모양은 여기서 시작한다.
pub(crate) fn plain() -> Format {
    Format::new()
        .set_font_name(FONT)
        .set_font_size(10)
        .set_font_color(Color::RGB(INK))
        .set_align(FormatAlign::VerticalCenter)
}

/// 표의 칸.
pub(crate) fn boxed() -> Format {
    plain()
        .set_text_wrap()
        .set_border(FormatBorder::Thin)
        .set_border_color(Color::RGB(LINE))
}

pub(crate) fn middle() -> Format {
    boxed().set_align(FormatAlign::Center)
}

pub(crate) fn head() -> Format {
    middle()
        .set_bold()
        .set_font_color(Color::White)
        .set_background_color(Color::RGB(NAVY))
}

pub(crate) fn label() -> Format {
    boxed()
        .set_bold()
        .set_font_color(Color::RGB(NAVY))
        .set_background_color(Color::RGB(0xF4_F6F9))
}

pub(crate) fn title() -> Format {
    plain().set_bold().set_font_size(16).set_font_color(Color::RGB(NAVY))
}

/// 조건이 맞을 때 바뀌는 모양.
pub(crate) fn painted(color: u32) -> Format {
    Format::new().set_bold().set_background_color(Color::RGB(color))
}

pub(crate) fn inked(color: u32) -> Format {
    Format::new().set_bold().set_font_color(Color::RGB(color))
}

pub(crate) fn bad() -> Format {
    inked(0xC0_392B)
}

pub(crate) fn good() -> Format {
    inked(0x2E_7D4F)
}

/// 채워야 하는 빈칸. 빈칸에서는 글자의 색이 보이지 않아 바탕을 칠한다.
pub(crate) fn missing() -> Format {
    painted(0xF5_C6C0)
}

#[derive(Debug, Clone)]
pub(crate) enum Cell {
    Empty,
    Text(String),
    Number(f64),
    Day(Day),
    /// 그래프가 그리지 않는 칸.
    Nothing,
    /// 수식과, 열기 전에도 보이는 지금의 값.
    Formula(String, Box<Cell>),
}

/// 라이브러리가 글로 저장하지 않는 낱말.
const NOT_WORDS: [&str; 10] = [
    "TRUE",
    "FALSE",
    "#DIV/0!",
    "#N/A",
    "#NAME?",
    "#NULL!",
    "#NUM!",
    "#REF!",
    "#VALUE!",
    "#GETTING_DATA",
];
/// 엑셀의 한 칸에 들어가는 글자 수.
const LONGEST: usize = 32_767;

impl Cell {
    pub fn text(text: &str) -> Self {
        if text.is_empty() {
            Self::Empty
        } else {
            Self::Text(text.to_owned())
        }
    }

    pub fn formula(formula: impl Into<String>, now: Self) -> Self {
        Self::Formula(formula.into(), Box::new(now))
    }

    /// 수식의 칸에 저장할 값.
    fn stored(&self) -> String {
        match self {
            Self::Empty => String::new(),
            // 라이브러리는 저장값의 글만 보고 수, 참거짓, 오류를 가른다. 사람이 이름을 "100" 이나 "#N/A" 로 적었어도 글로 남게 끝에 빈칸을 붙인다.
            Self::Text(text) if text.parse::<f64>().is_ok() || NOT_WORDS.contains(&text.as_str()) => format!("{text} "),
            Self::Text(text) => text.clone(),
            Self::Number(number) => number.to_string(),
            Self::Day(day) => day.serial().to_string(),
            Self::Nothing => "#N/A".to_owned(),
            Self::Formula(_, now) => now.stored(),
        }
    }
}

impl From<Option<Day>> for Cell {
    fn from(day: Option<Day>) -> Self {
        day.map_or(Self::Empty, Self::Day)
    }
}

impl From<Option<f64>> for Cell {
    fn from(number: Option<f64>) -> Self {
        number.map_or(Self::Empty, Self::Number)
    }
}

/// 이 너비에서 몇 줄이 되는가. 한글은 두 칸을 쓴다.
pub(crate) fn lines(text: &str, width: f64) -> f64 {
    let long = |part: &str| part.chars().map(|c| if c > '\u{1100}' { 2.1 } else { 1.05 }).sum::<f64>();
    let count: f64 = text
        .split('\n')
        .map(|part| (long(part) / (width - 1.0).max(1.0)).ceil().max(1.0))
        .sum();
    count.min(25.0)
}

pub(crate) fn height_of(lines: f64) -> f64 {
    lines * 15.0 + 7.0
}

/// 열의 글자. 1 이 A 다.
pub(crate) fn column(mut number: u32) -> String {
    let mut name = Vec::new();
    while let Some(rest) = number.checked_sub(1) {
        name.push(char::from(b'A' + (rest % 26) as u8));
        number = rest / 26;
    }
    name.iter().rev().collect()
}

pub(crate) struct Page {
    pub name: &'static str,
    /// 다른 시트가 읽기만 한다. 사람에게 보이지 않는다.
    pub hidden: bool,
    pub sheet: Worksheet,
    widths: Vec<f64>,
}

type Written = Result<(), XlsxError>;

fn col(number: u32) -> Result<u16, XlsxError> {
    number
        .checked_sub(1)
        .and_then(|n| u16::try_from(n).ok())
        .ok_or(XlsxError::RowColumnLimitError)
}

fn row(number: u32) -> Result<u32, XlsxError> {
    number.checked_sub(1).ok_or(XlsxError::RowColumnLimitError)
}

impl Page {
    /// 가로로 놓은 A4 한 장의 너비에 맞춘다.
    pub fn new(name: &'static str, widths: Vec<f64>) -> Result<Self, XlsxError> {
        let mut sheet = Worksheet::new();
        sheet.set_name(name)?;
        sheet
            .set_screen_gridlines(false)
            .set_default_row_height(USUAL)
            .set_landscape()
            .set_paper_size(9)
            .set_print_fit_to_pages(1, 0)
            .set_margins(0.4, 0.4, 0.5, 0.5, 0.3, 0.3)
            .set_formula_result_default("");
        for (n, width) in (1..).zip(&widths) {
            sheet.set_column_width(col(n)?, *width)?;
        }
        Ok(Self {
            name,
            hidden: false,
            sheet,
            widths,
        })
    }

    pub fn hide(&mut self) {
        self.hidden = true;
        self.sheet.set_hidden(true);
    }

    pub fn put(&mut self, at: (u32, u32), cell: &Cell, format: &Format) -> Written {
        let (down, across) = (row(at.0)?, col(at.1)?);
        match cell {
            Cell::Empty | Cell::Nothing => self.sheet.write_blank(down, across, format)?,
            Cell::Text(text) => self.sheet.write_string_with_format(down, across, text, format)?,
            Cell::Number(number) => self.sheet.write_number_with_format(down, across, *number, format)?,
            Cell::Day(day) => self.sheet.write_number_with_format(down, across, day.serial(), format)?,
            Cell::Formula(formula, now) => {
                let stored = now.stored();
                // 라이브러리는 여느 글의 길이만 보고 수식의 저장값은 보지 않는다.
                if stored.chars().count() > LONGEST {
                    return Err(XlsxError::MaxStringLengthExceeded);
                }
                let formula = Formula::new(formula).set_result(stored);
                self.sheet.write_formula_with_format(down, across, formula, format)?
            }
        };
        Ok(())
    }

    /// 한 줄. 높이는 가장 긴 칸에 맞춘다.
    pub fn line<'f>(&mut self, at: u32, cells: &[Cell], formats: impl IntoIterator<Item = &'f Format>) -> Written {
        let mut tallest: f64 = 1.0;
        for (((n, cell), format), width) in (1..).zip(cells).zip(formats).zip(self.widths.clone()) {
            self.put((at, n), cell, format)?;
            if let Cell::Text(text) = cell {
                tallest = tallest.max(lines(text, width));
            }
        }
        self.height(at, height_of(tallest))
    }

    pub fn heads(&mut self, names: &[&str]) -> Written {
        let cells: Vec<Cell> = names.iter().map(|name| Cell::text(name)).collect();
        self.line(1, &cells, std::iter::repeat(&head()))
    }

    pub fn height(&mut self, at: u32, height: f64) -> Written {
        self.sheet.set_row_height(row(at)?, height.min(TALLEST))?;
        Ok(())
    }

    pub fn freeze(&mut self, down: u32, across: u32) -> Written {
        self.sheet
            .set_freeze_panes(down, u16::try_from(across).map_err(|_| XlsxError::RowColumnLimitError)?)?;
        Ok(())
    }

    /// 인쇄한 장마다 되풀이할 줄.
    pub fn repeat(&mut self, first: u32, last: u32) -> Written {
        self.sheet.set_repeat_rows(row(first)?, row(last)?)?;
        Ok(())
    }

    pub fn merge(&mut self, from: (u32, u32), to: (u32, u32), text: &str, format: &Format) -> Written {
        self.sheet
            .merge_range(row(from.0)?, col(from.1)?, row(to.0)?, col(to.1)?, text, format)?;
        Ok(())
    }

    pub fn filter(&mut self, to: (u32, u32)) -> Written {
        self.sheet.autofilter(0, 0, row(to.0)?, col(to.1)?)?;
        Ok(())
    }

    /// 조건부 서식. 먼저 적은 것이 이긴다. 수식의 주소는 `from` 의 칸에서 본 것이다.
    pub fn when(&mut self, from: (u32, u32), to: (u32, u32), formula: &str, format: Format) -> Written {
        self.when_in(from, to, None, formula, format)
    }

    /// `areas` 는 빈칸으로 나눈 여러 범위다.
    pub fn when_in(&mut self, from: (u32, u32), to: (u32, u32), areas: Option<&str>, formula: &str, format: Format) -> Written {
        let mut rule = ConditionalFormatFormula::new()
            .set_rule(formula)
            .set_format(format)
            .set_stop_if_true(true);
        if let Some(areas) = areas {
            rule = rule.set_multi_range(areas);
        }
        self.sheet
            .add_conditional_format(row(from.0)?, col(from.1)?, row(to.0)?, col(to.1)?, &rule)?;
        Ok(())
    }

    /// 한 열에 적을 수 있는 것.
    pub fn accept(&mut self, across: u32, down: (u32, u32), rule: &DataValidation) -> Written {
        self.sheet
            .add_data_validation(row(down.0)?, col(across)?, row(down.1)?, col(across)?, rule)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_column_has_letters() {
        assert_eq!(
            ["A", "Z", "AA", "AZ", "BA", "ZZ", "AAA"],
            [1, 26, 27, 52, 53, 702, 703].map(column).each_ref().map(String::as_str)
        );
    }

    #[test]
    fn a_long_text_takes_more_lines() {
        assert_eq!(
            [1.0, 1.0, 2.0, 2.0, 25.0],
            [
                lines("", 10.0),
                lines("가나다라", 10.0),
                lines("가나다라마", 10.0),
                lines("가\n나", 10.0),
                lines(&"가".repeat(900), 10.0)
            ]
        );
    }

    #[test]
    fn a_stored_word_is_not_taken_for_a_number_or_an_error() {
        for text in ["100", "1e5", "inf", "NaN", "TRUE", "#N/A"] {
            assert_eq!(format!("{text} "), Cell::text(text).stored());
        }
        assert_eq!(
            ["", "쿠폰", "#12 이슈", "0.25", "#N/A"],
            [
                Cell::Empty,
                Cell::text("쿠폰"),
                Cell::text("#12 이슈"),
                Cell::Number(0.25),
                Cell::Nothing
            ]
            .map(|cell| cell.stored())
            .each_ref()
            .map(String::as_str)
        );
    }
}
