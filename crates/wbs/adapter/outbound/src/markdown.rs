//! 할 일 목록(tasks.md)을 Markdown 그대로 읽는다. 제목, 목록, 코드가 어디서 끝나는지는 CommonMark 해석기가 정한다.
//!
//! 작업이 말없이 빠지는 것이 가장 나쁘다. 다 읽은 뒤 원본의 줄을 다시 훑어, 체크박스로 보이는데 작업으로 읽지 않은 줄이 있으면 멈춘다.

use std::collections::BTreeSet;
use std::ops::Range;
use std::path::Path;

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, LinkType, Options, Parser, Tag, TagEnd};
use wbs_application::port::TaskListPort;
use wbs_domain::{Group, Id, Item, OUT_OF_SCOPE, TaskList, Words, is_out_of_scope};

pub struct MarkdownList;

impl TaskListPort for MarkdownList {
    fn read(&self, file: &Path) -> Result<TaskList, String> {
        read(&crate::text_of(file)?).map_err(|why| format!("{} {why}", file.display()))
    }
}

const SHAPE: &str = "'- [ ] T1 이름. 끝: 조건. 선행 T2' 처럼 적는다";

/// 목록의 한 항목.
#[derive(Default)]
struct Entry {
    /// 시작하는 줄.
    line: usize,
    /// 체크박스가 있으면, 표시했는가.
    ticked: Option<bool>,
    /// 읽은 작업이 지금 묶음의 몇 번째인가.
    task: Option<usize>,
    /// 항목 안에 들여 쓴 제목. 그 아래의 글은 작업의 조건이 아니라 덧붙인 설명이다.
    heading: Option<String>,
    /// 항목이 시작할 때의 `unsure`. 항목 안의 제목은 그 항목까지다.
    unsure: Option<HeadingLevel>,
}

struct Reader<'t> {
    text: &'t str,
    list: TaskList,
    /// 지금 묶음이 '범위 밖'인가.
    outside: bool,
    /// '범위 밖'이라는 작은 제목 아래면 그 제목의 단계. 체크박스가 할 일인지 알 수 없다.
    unsure: Option<HeadingLevel>,
    entries: Vec<Entry>,
    quotes: usize,
    /// 제목을 읽는 중인가.
    titling: bool,
    /// 지금 모으고 있는 한 덩이의 글.
    words: Words,
    /// 열린 링크의 주소. 글에 이미 보이는 주소면 없다.
    links: Vec<Option<String>>,
    /// 체크박스를 찾지 않을 줄. 읽은 작업과, 코드와 주석과 범위 밖이다.
    seen: BTreeSet<usize>,
    /// 체크박스 없이 번호로 시작한 항목.
    bare: Vec<(Id, usize)>,
    /// '범위 밖'이 시작한 줄.
    outside_from: Option<usize>,
}

fn read(text: &str) -> Result<TaskList, String> {
    let mut reader = Reader {
        text,
        list: TaskList::default(),
        outside: false,
        unsure: None,
        entries: Vec::new(),
        quotes: 0,
        titling: false,
        words: Words::default(),
        links: Vec::new(),
        seen: BTreeSet::new(),
        bare: Vec::new(),
        outside_from: None,
    };
    let mut events = Parser::new_ext(text, Options::ENABLE_TASKLISTS | Options::ENABLE_TABLES).into_offset_iter();
    while let Some((event, range)) = events.next() {
        match event {
            Event::Start(Tag::CodeBlock(kind)) => {
                reader.flush()?;
                reader.code(&kind, range)?;
                events
                    .by_ref()
                    .take_while(|(event, _)| *event != Event::End(TagEnd::CodeBlock))
                    .for_each(drop);
            }
            Event::Start(Tag::HtmlBlock) => {
                reader.flush()?;
                reader.html(range)?;
                events
                    .by_ref()
                    .take_while(|(event, _)| *event != Event::End(TagEnd::HtmlBlock))
                    .for_each(drop);
            }
            other => reader.event(other, range)?,
        }
    }
    reader.finish()
}

impl Reader<'_> {
    fn line_of(&self, at: usize) -> usize {
        1 + self.text.bytes().take(at).filter(|byte| *byte == b'\n').count()
    }

    fn lines_of(&self, range: Range<usize>) -> impl Iterator<Item = usize> + use<> {
        self.line_of(range.start)..=self.line_of(range.end.max(range.start + 1) - 1)
    }

    fn event(&mut self, event: Event<'_>, range: Range<usize>) -> Result<(), String> {
        match event {
            Event::Start(Tag::Item) => {
                self.flush()?;
                self.entries.push(Entry {
                    line: self.line_of(range.start),
                    unsure: self.unsure,
                    ..Entry::default()
                });
            }
            Event::End(TagEnd::Item) => {
                self.flush()?;
                let entry = self.entries.pop().unwrap_or_default();
                if entry.ticked.is_some() && entry.task.is_none() && !self.outside {
                    return Err(self.unread(entry.line));
                }
                self.unsure = entry.unsure;
            }
            Event::TaskListMarker(ticked) => {
                let line = self.line_of(range.start);
                self.seen.insert(line);
                if self.unsure.is_some() && !self.outside {
                    return Err(format!(
                        "의 {line}번째 줄이 할 일인지 알 수 없다. 작은 제목 '{OUT_OF_SCOPE}' 아래에 있다. 하지 않을 일이면 체크박스를 빼거나 '## {OUT_OF_SCOPE}' 로 옮긴다"
                    ));
                }
                if let Some(entry) = self.entries.last_mut() {
                    entry.ticked = Some(ticked);
                }
            }
            Event::Start(Tag::Heading { .. }) => {
                self.flush()?;
                self.titling = true;
            }
            Event::End(TagEnd::Heading(level)) => self.heading(level, range)?,
            Event::Start(Tag::BlockQuote(_)) => {
                self.flush()?;
                self.quotes += 1;
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                self.flush()?;
                self.quotes -= 1;
            }
            Event::Start(Tag::Paragraph | Tag::List(_) | Tag::Table(_))
            | Event::End(TagEnd::Paragraph | TagEnd::List(_) | TagEnd::TableHead | TagEnd::TableRow)
            | Event::Rule => self.flush()?,
            Event::Start(Tag::TableCell) => {
                let written = self.text.get(range.clone()).unwrap_or_default();
                if looks_like_a_box(written) && !self.outside {
                    return Err(self.unread(self.line_of(range.start)));
                }
                if !self.words.is_blank() {
                    self.words.push(" | ");
                }
            }
            Event::Start(Tag::Link { link_type, dest_url, .. } | Tag::Image { link_type, dest_url, .. }) => {
                let shown = !matches!(link_type, LinkType::Autolink | LinkType::Email);
                self.links.push(shown.then(|| dest_url.to_string()));
            }
            // 주소를 버리면 표에서 어디를 보라는 것인지 알 수 없다.
            Event::End(TagEnd::Link | TagEnd::Image) => {
                if let Some(Some(url)) = self.links.pop() {
                    self.words.push_code(&format!("({url})"));
                }
            }
            Event::Code(code) => self.words.push_code(&code),
            Event::Text(text) => self.words.push(&text),
            Event::InlineHtml(html) if html.starts_with("<!--") => {}
            Event::InlineHtml(html) => self.words.push(&html),
            // 작업과 제목의 글은 이어 읽고, 그 밖의 글은 '조건: …', '기간: …' 처럼 줄마다 다른 것일 수 있어 줄대로 둔다.
            Event::SoftBreak | Event::HardBreak if self.titling || self.entries.iter().any(|entry| entry.ticked.is_some()) => {
                self.words.push(" ")
            }
            Event::SoftBreak | Event::HardBreak => self.flush()?,
            _ => {}
        }
        Ok(())
    }

    fn unread(&self, line: usize) -> String {
        let written = self.text.lines().nth(line - 1).unwrap_or_default().trim();
        format!("의 {line}번째 줄을 작업으로 읽지 못했다. {SHAPE}: {written}")
    }

    /// 모은 글을 제자리에 둔다. 작업 안의 글이면 그 작업의 것이다.
    fn flush(&mut self) -> Result<(), String> {
        let words = std::mem::take(&mut self.words);
        if words.is_blank() {
            return Ok(());
        }
        if self.outside {
            self.list.out.push(words.shown());
            return Ok(());
        }
        if let Some(entry) = self.entries.last_mut()
            && let (Some(ticked), None) = (entry.ticked, entry.task)
        {
            let line = entry.line;
            let Some(task) = Item::read(ticked, &words) else {
                return Err(self.unread(line));
            };
            let Some(group) = self.list.groups.last_mut() else {
                return Err(format!(
                    "의 {line}번째 줄이 어느 묶음의 작업인지 알 수 없다. 앞에 '## 1. 묶음의 이름' 을 적는다"
                ));
            };
            // 안쪽 작업보다 먼저 자리를 잡아야 적힌 순서대로다.
            entry.task = Some(group.tasks.len());
            group.tasks.push(task);
            return Ok(());
        }
        if let Some(entry) = self.entries.last()
            && let Some(id) = words.leading_id()
        {
            self.bare.push((id, entry.line));
        }
        let Some(entry) = self
            .entries
            .iter()
            .rev()
            .find(|entry| entry.task.is_some() || entry.heading.is_some())
        else {
            self.note(&words);
            return Ok(());
        };
        let task = entry.task.and_then(|at| self.list.groups.last_mut()?.tasks.get_mut(at));
        match (task, &entry.heading) {
            (Some(task), None) => task.words.join(&words),
            (task, heading) => {
                let whose = task.map(|task| format!("{} ", task.id)).unwrap_or_default();
                let heading = heading.as_deref().unwrap_or_default();
                self.list.notes.push(format!("{whose}{heading}: {}", words.shown()));
            }
        }
        Ok(())
    }

    fn note(&mut self, words: &Words) {
        let words = words.shown();
        self.list.notes.push(match self.list.groups.last() {
            Some(group) if !group.name.is_empty() => format!("{}: {words}", group.name),
            _ => words,
        });
    }

    fn heading(&mut self, level: HeadingLevel, range: Range<usize>) -> Result<(), String> {
        self.titling = false;
        let line = self.line_of(range.start);
        let words = std::mem::take(&mut self.words);
        let name = words.shown().split_whitespace().collect::<Vec<_>>().join(" ");
        let top = level <= HeadingLevel::H2;
        if top && !self.entries.is_empty() {
            // 새 묶음의 제목일 수도, 작업 하나의 설명일 수도 있다. 잘못 고르면 뒤의 작업이 앞의 묶음이나 '범위 밖'에 묻힌다.
            return Err(format!(
                "의 {line}번째 줄의 제목이 목록의 항목 안에 들여 쓰여 있다. 묶음의 제목이면 줄의 맨 앞에서 시작하고, 항목의 설명이면 ### 로 적는다: {name}"
            ));
        }
        if let Some(entry) = self.entries.last_mut() {
            self.unsure = unsure_under(self.unsure, level, &name);
            entry.heading = Some(name);
        } else if self.quotes > 0 || !top {
            self.unsure = unsure_under(self.unsure, level, &name);
            if self.outside {
                self.list.out.push(name)
            } else {
                self.note(&words)
            }
        } else if level == HeadingLevel::H1 && self.list.groups.is_empty() {
            if self.list.title.is_empty() {
                self.list.title = name
            } else {
                self.list.notes.push(name)
            }
        } else {
            self.end_outside(line);
            self.outside = is_out_of_scope(&name);
            self.outside_from = self.outside.then_some(line);
            self.unsure = None;
            self.list.groups.push(Group { name, tasks: Vec::new() });
        }
        Ok(())
    }

    fn code(&mut self, kind: &CodeBlockKind<'_>, range: Range<usize>) -> Result<(), String> {
        let written = self.text.get(range.clone()).unwrap_or_default();
        self.seen.extend(self.lines_of(range));
        let nested = !self.entries.is_empty() || self.quotes > 0;
        if nested || *kind == CodeBlockKind::Indented {
            // 목록 안에서 연 코드는 목록과 함께 끝난다.
            return Ok(());
        }
        let mark = written.trim_start().chars().next().unwrap_or('`');
        let fence: String = written.trim_start().chars().take_while(|c| *c == mark).collect();
        let last = written.trim_end().lines().skip(1).last().unwrap_or_default();
        let closing = last.trim_start_matches(' ');
        // 네 칸을 들여 쓴 것은 닫는 표시가 아니라 코드다.
        if last.len() - closing.len() < 4 && closing.starts_with(&fence) && closing.chars().all(|c| c == mark) {
            return Ok(());
        }
        Err(format!("에 닫지 않은 {fence} 가 있다. 그 뒤의 작업을 읽지 못한다"))
    }

    fn html(&mut self, range: Range<usize>) -> Result<(), String> {
        let written = self.text.get(range.clone()).unwrap_or_default();
        if written.trim_start().starts_with("<!--") {
            if !written.contains("-->") {
                return Err("에 닫지 않은 <!-- 가 있다. 그 뒤의 작업을 읽지 못한다".to_owned());
            }
            self.seen.extend(self.lines_of(range));
        } else if !self.outside {
            for (line, written) in (self.line_of(range.start)..).zip(written.lines()) {
                if written.split('>').any(looks_like_a_box) || written.contains("\"checkbox\"") {
                    return Err(self.unread(line));
                }
            }
        }
        Ok(())
    }

    fn end_outside(&mut self, line: usize) {
        if let Some(from) = self.outside_from.take() {
            self.seen.extend(from..line);
        }
    }

    fn finish(mut self) -> Result<TaskList, String> {
        self.flush()?;
        self.end_outside(self.text.lines().count() + 1);
        for (line, written) in (1..).zip(self.text.lines()) {
            if looks_like_a_box(written) && !self.seen.contains(&line) {
                return Err(self.unread(line));
            }
        }
        let known = |id: &Id| {
            let listed = self.list.groups.iter().flat_map(|group| &group.tasks).any(|task| task.id == *id);
            listed
                || self
                    .list
                    .out
                    .iter()
                    .any(|text| text.split(|c: char| !c.is_alphanumeric()).any(|word| word == id.to_string()))
        };
        if let Some((id, line)) = self.bare.iter().find(|(id, _)| !known(id)) {
            return Err(format!(
                "의 {line}번째 줄에 {id} 의 체크박스가 없다. 할 일이면 {SHAPE}. 하지 않을 일이면 '## {OUT_OF_SCOPE}' 에 적는다"
            ));
        }
        Ok(self.list)
    }
}

/// '범위 밖' 아래의 더 작은 제목은 여전히 그 아래다.
fn unsure_under(before: Option<HeadingLevel>, level: HeadingLevel, name: &str) -> Option<HeadingLevel> {
    before
        .filter(|outer| level > *outer)
        .or_else(|| is_out_of_scope(name).then_some(level))
}

/// `- [ ]`, `- []`, `* [ x ]`, `| [ ] |`, `<b>[ ]` 처럼 할 일로 보이는 줄. 링크 `[x](주소)` 와 `[x]: 주소` 는 아니다.
fn looks_like_a_box(line: &str) -> bool {
    let mut rest = line.trim_start_matches(|c: char| c.is_whitespace() || ">|".contains(c));
    loop {
        let number = rest.trim_start_matches(|c: char| c.is_ascii_digit());
        let numbered = if number.len() < rest.len() {
            number.strip_prefix(['.', ')'])
        } else {
            None
        };
        let tag = rest.strip_prefix('<').and_then(|rest| rest.split_once('>')).map(|(_, after)| after);
        match rest.strip_prefix(['-', '*', '+', '•']).or(numbered).or(tag) {
            Some(after) => rest = after.trim_start(),
            None => break,
        }
    }
    let Some((mark, after)) = rest.strip_prefix('[').and_then(|rest| rest.split_once(']')) else {
        return false;
    };
    let mut marks = mark.trim().chars();
    let ticked = marks.next().is_none_or(|c| "xXvVoO".contains(c) || !c.is_alphanumeric()) && marks.next().is_none();
    ticked && !after.starts_with(['(', ':', '['])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// '묶음: T1 x 글 / T2 글' 꼴로 적은 작업들.
    fn tasks(list: &TaskList) -> Vec<String> {
        let line = |group: &Group<Item>| {
            let tasks = group
                .tasks
                .iter()
                .map(|task| format!("{}{} {}", task.id, if task.done { " x" } else { "" }, task.words.shown()));
            format!("{}: {}", group.name, tasks.collect::<Vec<_>>().join(" / "))
        };
        list.groups.iter().filter(|group| !group.tasks.is_empty()).map(line).collect()
    }

    fn read_tasks(text: &str) -> Vec<String> {
        tasks(&read(text).unwrap_or_else(|why| panic!("{why}\n{text}")))
    }

    #[test]
    fn a_list_is_read_as_a_reader_sees_it() {
        for (text, wanted) in [
            // 목록과 이어진 글
            ("## 가\n- [x] T1 나\n- [ ] T2 다", "가: T1 x 나 / T2 다"),
            ("## 가\n1. [ ] T1 나\n2) [ ] T2 다", "가: T1 나 / T2 다"),
            ("## 가\n*  [ ]  T1 나", "가: T1 나"),
            ("## 가\n- [ ] T1 나\n  다\n라", "가: T1 나 다 라"),
            ("## 가\n- [ ] T1 나\n\n  다\n\n  - 라", "가: T1 나 다 라"),
            ("## 가\n- [ ] T1 나\n  - [ ] T2 다\n- [ ] T3 라", "가: T1 나 / T2 다 / T3 라"),
            ("## 가\n- [ ] T1 나\n- 메모\n이어진 메모", "가: T1 나"),
            ("## 가\n-\t[ ] T1 나\n\n\t  - [ ] T2 다", "가: T1 나 / T2 다"),
            ("## 가\n> - [ ] T1 나", "가: T1 나"),
            // 꾸밈
            ("## 가\n- [ ] **T1** *나* `a**b` <b>", "가: T1 나 a**b <b>"),
            ("## 가\n- [ ] **T1 나** 다 <!-- 라 -->", "가: T1 나 다"),
            ("## 가\n- [ ] T1 [나](a.md) <https://a.b>", "가: T1 나(a.md) https://a.b"),
            ("## 가\n- [ ] T1 A &amp; B\\*", "가: T1 A & B*"),
            // 제목
            ("# 이름\n##\t가  나 ##\n- [ ] T1 다", "가 나: T1 다"),
            ("**가**\n---\n- [ ] T1 나", "가: T1 나"),
            ("새로\n추가한 일\n---\n- [ ] T1 나", "새로 추가한 일: T1 나"),
            ("## `코드` 로 시작\n- [ ] T1 나", "코드 로 시작: T1 나"),
            ("*가* 나\n---\n- [ ] T1 나", "가 나: T1 나"),
            ("## 가\n- [ ] T1 나\n### 다\n- [ ] T2 라", "가: T1 나 / T2 라"),
            ("## 가\n- [ ] T1 나\n# 다\n- [ ] T2 라", "가: T1 나|다: T2 라"),
            // 코드와 주석
            ("## 가\n```\n- [ ] T9 예\n```\n- [ ] T1 나", "가: T1 나"),
            ("## 가\n~~~md\n- [ ] T9 예\n~~~\n- [ ] T1 나", "가: T1 나"),
            ("## 가\n````\n```\n- [ ] T9 예\n````\n- [ ] T1 나", "가: T1 나"),
            ("## 가\n\n    - [ ] T9 예\n\n- [ ] T1 나", "가: T1 나"),
            ("## 가\n- [ ] T1 나\n\n      - [ ] T9 예", "가: T1 나"),
            ("## 가\n- [ ] T1 나\n  ```\n  a\n- [ ] T2 다", "가: T1 나 / T2 다"),
            ("## 가\n- ```\n  - [ ] T9 예\n  ```\n- [ ] T1 나", "가: T1 나"),
            ("## 가\n<!--\n## 범위 밖\n- [ ] T9 예\n-->\n- [ ] T1 나", "가: T1 나"),
            ("## 가\n- [ ] T1 나 `<!--` 를 지운다", "가: T1 나 <!-- 를 지운다"),
            // 범위 밖
            ("## 가\n- [ ] T1 나\n## 범위  밖\n- [ ] T2 다\n- [] T3 라", "가: T1 나"),
            ("## 범위 밖\n- [ ] T2 다\n## 가\n- [ ] T1 나", "가: T1 나"),
            ("## 가\n- [ ] T1 나\n  ### 범위 밖\n  환불\n- 메모\n\n[x]: a.md", "가: T1 나"),
        ] {
            assert_eq!(wanted, read_tasks(text).join("|"), "{text}");
        }
    }

    #[test]
    fn a_task_after_the_exclusions_of_another_is_kept_or_told() {
        let list = read("## 가\n- [ ] T1 나\n  ### 범위 밖\n  환불\n- [ ] T2 다").unwrap();
        assert_eq!(["가: T1 나 / T2 다"], tasks(&list)[..]);
        assert_eq!(["T1 범위 밖: 환불"], list.notes[..]);
        assert!(
            read("## 가\n- [ ] T1 나\n  ### 범위 밖\n  - [ ] T2 다")
                .unwrap_err()
                .contains("4번째 줄이 할 일인지")
        );
        assert!(
            read("## 가\n- [ ] T1 나\n\n### 범위 밖\n\n- [ ] T2 다")
                .unwrap_err()
                .contains("6번째 줄이 할 일인지 알 수 없다")
        );
        for text in [
            "## 가\n- [ ] T1 나\n### 범위 밖\n#### 추후\n- [ ] T2 다",
            "## 가\n- [ ] T1 나\n### 범위 밖\n- 메모\n  #### 까닭\n  글\n- [ ] T2 다",
        ] {
            assert!(read(text).unwrap_err().contains("할 일인지 알 수 없다"), "{text}");
        }
        let after = read("## 가\n- [ ] T1 나\n### 범위 밖\n#### 추후\n### 다시\n- [ ] T2 다").unwrap();
        assert_eq!(["가: T1 나 / T2 다"], tasks(&after)[..]);
    }

    #[test]
    fn everything_that_is_not_a_task_is_kept() {
        let list = read("# 이름\n\n조건\n둘째 줄\n\n## 모두에\n\n- 하나\n  - 둘\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n### 작은 제목\n\n## 범위 밖\n\n- 쿠폰\n- [ ] T3 선물").unwrap();
        assert_eq!("이름", list.title);
        assert_eq!(
            [
                "조건",
                "둘째 줄",
                "모두에: 하나",
                "모두에: 둘",
                "모두에: a | b",
                "모두에: 1 | 2",
                "모두에: 작은 제목"
            ],
            list.notes[..]
        );
        assert_eq!(["쿠폰", "T3 선물"], list.out[..]);
        let out = read("## 가\n- [ ] T1 나\n## 범위 밖\n\n| a | b |\n|---|---|\n| T2 | [ ] 다 |\n\n<p>[ ] T3</p>").unwrap();
        assert_eq!(["가: T1 나"], tasks(&out)[..]);
    }

    #[test]
    fn a_line_that_looks_like_a_task_is_never_dropped() {
        for (line, text) in [
            (3, "## 가\n- [ ] T1 나\n- [ ] 다"),
            (3, "## 가\n- [ ] T1 나\n- [] T2 다"),
            (3, "## 가\n- [ ] T1 나\n- [ x ] T2 다"),
            (3, "## 가\n- [ ] T1 나\n- [ ]T2 다"),
            (3, "## 가\n- [ ] T1 나\n- [v] T2 다"),
            (3, "## 가\n- [ ] T1 나\n- [ ]"),
            (3, "## 가\n- [ ] T1 나\n- [ ] ~~T2 다~~"),
            (3, "## 가\n- [ ] T1 나\n[ ] T2 다"),
            (4, "## 가\n- [ ] T1 나\n\n• [ ] T2 다"),
            (4, "## 가\n- [ ] T1 나\n<details>\n- [ ] T2 다\n</details>"),
            (6, "## 가\n- [ ] T1 나\n\n| 끝 | 일 |\n|---|---|\n| [ ] | T2 다 |"),
            (3, "## 가\n- [ ] T1 나\n- T2 다"),
            (1, "- [ ] T1 나"),
            (6, "## 가\n- [ ] T1 나\n\n| 일 | 끝 |\n|---|---|\n| T2 | [ ] 다 |"),
            (6, "## 가\n- [ ] T1 나\n\n담당 | 일\n---|---\nBE | [ ] T2 다"),
            (5, "## 가\n- [ ] T1 나\n\n<ul>\n<li>[ ] T2 다</li>\n</ul>"),
            (4, "## 가\n- [ ] T1 나\n\n<table><tr><td>T2</td><td>[ ] 다</td></tr></table>"),
            (4, "## 가\n- [ ] T1 나\n\n<li><input type=\"checkbox\"> T2 다</li>"),
            (3, "## 가\n- [ ] T1 나\n- <b>[ ] T2 다</b>"),
            (3, "## 가\n- [ ] T1 나\n- [/] T2 다"),
            (3, "## 가\n- [ ] T1 나\n- T2"),
            (3, "## 가\n- [ ] T1 나\n- T2:다"),
        ] {
            let said = read(text).map(|list| tasks(&list)).unwrap_err();
            assert!(said.contains(&format!("의 {line}번째 줄")), "{text}: {said}");
        }
        for (why, text) in [
            ("4번째 줄의 제목이 목록의 항목 안에", "## 범위 밖\n- 나\n\n  ## 가\n- [ ] T1 다"),
            ("3번째 줄의 제목", "## 가\n- [ ] T1 나\n  ## 범위 밖\n- [ ] T2 다"),
            ("닫지 않은 ```", "## 가\n- [ ] T1 나\n\n```\n예"),
            ("닫지 않은 ~~~~", "## 가\n- [ ] T1 나\n\n~~~~\n예\n~~~"),
            ("닫지 않은 ```", "```"),
            ("닫지 않은 ```", "## 가\n- [ ] T1 나\n\n```md\n    ```\n\n- [ ] T2 다\n\n    ```"),
            ("닫지 않은 <!--", "## 가\n<!--\n예"),
        ] {
            assert!(read(text).unwrap_err().contains(why), "{text}");
        }
    }

    #[test]
    fn a_bullet_about_a_known_task_is_a_note() {
        let list = read("## 가\n- T2 는 나중에 바꾼다\n- [ ] T1 나\n## 메모\n- T1 이 먼저다\n- T3x 규격\n## 범위 밖\n- T2 다").unwrap();
        assert_eq!(["가: T2 는 나중에 바꾼다", "메모: T1 이 먼저다", "메모: T3x 규격"], list.notes[..]);
    }
}
