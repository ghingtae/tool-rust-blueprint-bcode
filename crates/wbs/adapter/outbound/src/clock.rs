//! 이 컴퓨터가 있는 곳의 날짜.

use std::process::Command;

use wbs_application::port::ClockPort;
use wbs_domain::Day;

/// 표준 라이브러리는 시간대를 모른다. 시간대를 아는 운영체제의 명령에 묻는다.
pub struct LocalClock;

impl ClockPort for LocalClock {
    fn today(&self) -> Result<Day, String> {
        let mut command = if cfg!(windows) {
            let mut shell = Command::new("powershell");
            shell.args([
                "-NoProfile",
                "-Command",
                "(Get-Date).ToString('yyyy-MM-dd', [cultureinfo]::InvariantCulture)",
            ]);
            shell
        } else {
            let mut date = Command::new("date");
            date.arg("+%Y-%m-%d");
            date
        };
        let said = command.output().map_err(|why| format!("오늘 날짜를 알지 못했다: {why}"))?;
        if !said.status.success() {
            return Err(format!("오늘 날짜를 알지 못했다: {}", said.status));
        }
        let text = String::from_utf8_lossy(&said.stdout);
        Day::parse(text.trim()).ok_or_else(|| format!("오늘 날짜를 알지 못했다: '{}'", text.trim()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn today_is_within_a_day_of_the_day_in_utc() {
        let seconds = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs();
        let utc = Day::parse("2000-01-01")
            .unwrap()
            .plus(i32::try_from(seconds / 86_400).unwrap() - 10_957);
        assert!(LocalClock.today().unwrap().since(utc).abs() <= 1);
    }
}
