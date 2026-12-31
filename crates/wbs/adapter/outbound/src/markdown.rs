//! 할 일 목록(tasks.md)을 Markdown 그대로 읽는다. 제목, 목록, 코드가 어디서 끝나는지는 CommonMark 해석기가 정한다.
//!
//! 작업이 말없이 빠지는 것이 가장 나쁘다. 다 읽은 뒤 해석기가 작업, 링크, 코드, 주석이라고 한 것을 원본에서 지우고,
//! 체크박스로 보이는 것이 하나라도 남으면 멈춘다. 모양을 보고 빼 주지 않는다.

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

const SHAPE: &str = "'- [ ] T1 이름. 끝: 조건. 선행 T2' 처럼 적는다. 할 일이 아니면 체크박스를 `[ ]` 처럼 코드로 적는다";

/// 지운 자리.
const GONE: u8 = b' ';
/// 코드와 링크가 있던 자리. 빈칸으로 두면 [`GET /a`] 가 빈 체크박스로 보인다.
const QUOTED: u8 = b'`';

/// 항목 안에 들여 쓴 제목. 그 아래의 글은 작업의 조건이 아니라 덧붙인 설명이다.
#[derive(Clone)]
struct Title {
    name: String,
    /// 적은 그대로의 이름. 코드로 적은 '선행:' 은 인용이다.
    words: Words,
    /// 아래에 글이 있었는가. 없었으면 제목이 곧 메모다.
    used: bool,
    /// 몇 겹의 인용 안에 적었는가. 인용 안의 제목은 그 인용까지다.
    depth: usize,
    /// '선행:' 으로 끝난 제목이나 바로 앞의 글. 번호를 다음 줄에 적기도 한다.
    before: Words,
    /// 제목이나 `before` 의 줄.
    line: usize,
}

/// 목록의 한 항목.
#[derive(Default)]
struct Entry {
    /// 시작하는 줄.
    line: usize,
    /// 체크박스가 있으면, 표시했는가.
    ticked: Option<bool>,
    /// 읽은 작업이 지금 묶음의 몇 번째인가.
    task: Option<usize>,
    heading: Option<Title>,
    /// 항목이 시작할 때의 `unsure`. 항목 안의 제목은 그 항목까지다.
    unsure: Option<HeadingLevel>,
}

struct Reader<'t> {
    text: &'t str,
    /// 줄이 끝나는 자리들.
    ends: Vec<usize>,
    list: TaskList,
    /// 지금 묶음이 '범위 밖'인가.
    outside: bool,
    /// '범위 밖'이라는 작은 제목 아래면 그 제목의 단계. 체크박스가 할 일인지 알 수 없다.
    unsure: Option<HeadingLevel>,
    entries: Vec<Entry>,
    /// 열린 인용마다, 시작할 때의 `unsure` 와 인용 안의 제목이 가린 항목의 제목.
    quotes: Vec<(Option<HeadingLevel>, Option<Title>)>,
    /// 지금 모으고 있는 글이 시작한 줄.
    from: usize,
    /// 제목을 읽는 중인가.
    titling: bool,
    /// 지금 모으고 있는 한 덩이의 글.
    words: Words,
    /// 그 글의 둘째 줄부터 시작하는 자리.
    lines: Vec<usize>,
    /// 그 글의 어느 자리부터 원본의 몇 번째 줄인가.
    origins: Vec<(usize, usize)>,
    /// 열린 링크의 주소. 글에 이미 보이는 주소면 없다.
    links: Vec<Option<String>>,
    /// 무엇인지 아는 글과, 대신 남길 글자. 읽은 체크박스, 링크, 코드, 주석, 범위 밖이다.
    known: Vec<(Range<usize>, u8)>,
    /// 체크박스 없이 번호로 시작한 항목.
    bare: Vec<(Id, usize)>,
    /// '범위 밖'이 시작한 곳.
    outside_from: Option<usize>,
}

fn read(text: &str) -> Result<TaskList, String> {
    let mut reader = Reader {
        text,
        ends: text.match_indices('\n').map(|(at, _)| at).collect(),
        list: TaskList::default(),
        outside: false,
        unsure: None,
        entries: Vec::new(),
        quotes: Vec::new(),
        from: 1,
        titling: false,
        words: Words::default(),
        lines: Vec::new(),
        origins: Vec::new(),
        links: Vec::new(),
        known: Vec::new(),
        bare: Vec::new(),
        outside_from: None,
    };
    let mut events = Parser::new_ext(text, Options::ENABLE_TASKLISTS | Options::ENABLE_TABLES).into_offset_iter();
    while let Some((event, range)) = events.next() {
        match event {
            Event::Start(Tag::CodeBlock(kind)) => {
                reader.flush()?;
                let (mut code, mut last) = (String::new(), range.start);
                for (event, range) in events.by_ref().take_while(|(event, _)| *event != Event::End(TagEnd::CodeBlock)) {
                    if let Event::Text(text) = event {
                        code.push_str(&text);
                        last = range.end;
                    }
                }
                reader.code(&kind, &code, last, range)?;
            }
            Event::Start(Tag::HtmlBlock) => {
                reader.flush()?;
                let written = events.by_ref().take_while(|(event, _)| *event != Event::End(TagEnd::HtmlBlock));
                let written: Vec<_> = written.map(|(_, range)| range).collect();
                reader.html(range, &written)?;
            }
            other => reader.event(other, range)?,
        }
    }
    reader
        .known
        .extend(events.reference_definitions().iter().map(|(_, link)| (link.span.clone(), GONE)));
    reader.finish()
}

impl Reader<'_> {
    fn line_of(&self, at: usize) -> usize {
        1 + self.ends.partition_point(|end| *end < at)
    }

    fn event(&mut self, event: Event<'_>, range: Range<usize>) -> Result<(), String> {
        if self.words.is_blank() {
            self.from = self.line_of(range.start);
        }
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
                self.end_title()?;
                let entry = self.entries.pop().unwrap_or_default();
                if entry.ticked.is_some() && entry.task.is_none() && !self.outside {
                    return Err(self.unread(entry.line));
                }
                self.unsure = entry.unsure;
            }
            Event::TaskListMarker(ticked) => {
                let line = self.line_of(range.start);
                self.known.push((range, GONE));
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
                self.quotes.push((self.unsure, None));
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                self.flush()?;
                self.end_title()?;
                let depth = self.quotes.len();
                let (unsure, hidden) = self.quotes.pop().unwrap_or_default();
                self.unsure = unsure;
                if let Some(entry) = self.entries.last_mut()
                    && entry.heading.as_ref().is_some_and(|title| title.depth == depth)
                {
                    entry.heading = hidden;
                }
            }
            Event::Start(Tag::Paragraph | Tag::List(_) | Tag::Table(_))
            | Event::End(TagEnd::Paragraph | TagEnd::List(_) | TagEnd::TableHead | TagEnd::TableRow)
            | Event::Rule => self.flush()?,
            Event::Start(Tag::TableCell) if !self.words.is_blank() => self.words.push(" | "),
            Event::Start(Tag::Link { link_type, dest_url, .. } | Tag::Image { link_type, dest_url, .. }) => {
                let shown = !matches!(link_type, LinkType::Autolink | LinkType::Email);
                self.links.push(shown.then(|| dest_url.to_string()));
                // `[x](주소)` 의 `[x]` 와 `[글][x]` 의 `[x]`, `[글][]` 의 `[]` 는 체크박스가 아니다. 글 안에 다른 대괄호가 있으면 `[[ ] T2](주소)` 일 수 있어 둔다.
                let link = self.text.get(range.clone()).unwrap_or_default();
                let label = link
                    .split_once(']')
                    .map(|(label, _)| label)
                    .filter(|label| label.matches('[').count() == 1);
                let named = matches!(link_type, LinkType::Reference | LinkType::Collapsed)
                    .then(|| link.rfind('['))
                    .flatten();
                // 번호를 이은 `[T2](주소)` 일 수 있어 글은 둔다.
                let hidden = label.map(|label| [range.start, range.start + label.len()].map(|at| at..at + 1));
                let named = named.map(|at| range.start + at..range.end);
                self.known
                    .extend(hidden.into_iter().flatten().chain(named).map(|range| (range, QUOTED)));
            }
            // 주소를 버리면 표에서 어디를 보라는 것인지 알 수 없다.
            Event::End(TagEnd::Link | TagEnd::Image) => {
                if let Some(Some(url)) = self.links.pop() {
                    self.words.push_code(&format!("({url})"));
                }
            }
            Event::Code(code) => {
                // 번호만 적은 것은 인용이 아니라 번호다.
                if Id::parse(code.trim()).is_none() {
                    self.known.push((range, QUOTED));
                }
                self.words.push_code(&code);
            }
            Event::Text(text) => {
                self.origins.push((self.words.length(), self.line_of(range.start)));
                self.words.push(&text);
            }
            Event::InlineHtml(html) if html.starts_with("<!--") => self.known.push((range, GONE)),
            Event::InlineHtml(html) => {
                self.no_checkbox(&html, range.start)?;
                self.words.push(&html);
            }
            // 작업과 제목의 글은 이어 읽고, 그 밖의 글은 '조건: …', '기간: …' 처럼 줄마다 다른 것일 수 있어 줄대로 둔다.
            Event::SoftBreak | Event::HardBreak if self.titling || self.entries.iter().any(|entry| entry.ticked.is_some()) => {
                self.words.push(" ");
                self.lines.push(self.words.length());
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
        let lines = std::mem::take(&mut self.lines);
        let origins = std::mem::take(&mut self.origins);
        let words = std::mem::take(&mut self.words);
        if words.is_blank() {
            return Ok(());
        }
        if self.outside {
            self.list.out.push(words.shown());
            return Ok(());
        }
        // 작업 안의 글이면 '선행 작업' 만 적은 줄에 다음 글이 이어진다.
        let words = if self.entries.iter().any(|entry| entry.ticked.is_some()) {
            words.introduced(&lines)
        } else {
            words
        };
        if let Some(entry) = self.entries.last()
            && let (Some(ticked), None) = (entry.ticked, entry.task)
        {
            let line = entry.line;
            let Some(task) = Item::read(ticked, &words) else {
                return Err(self.unread(line));
            };
            if self.is_waited_for() {
                return Err(format!(
                    "의 {line}번째 줄에 선행을 체크박스로 적었다. 선행은 기다리는 작업의 첫 줄에 '선행 {}' 처럼 번호만 적는다",
                    task.id
                ));
            }
            let Some(group) = self.list.groups.last_mut() else {
                return Err(format!(
                    "의 {line}번째 줄이 어느 묶음의 작업인지 알 수 없다. 앞에 '## 1. 묶음의 이름' 을 적는다"
                ));
            };
            // 안쪽 작업보다 먼저 자리를 잡아야 적힌 순서대로다.
            let at = group.tasks.len();
            if let Some(entry) = self.entries.last_mut() {
                entry.task = Some(at);
            }
            group.tasks.push(task);
            return Ok(());
        }
        if !self.entries.is_empty()
            && let Some(id) = words.without_tags().leading_id()
        {
            self.bare.push((id, self.from));
        }
        self.place(&words, &origins, false)
    }

    /// 지금 자리를 감싼 작업이나 작은 제목이 선행을 비워 두고 있는가. 여기에 다른 작업이 오면 그것이 선행이다.
    fn is_waited_for(&self) -> bool {
        let Some(within) = self.entries.iter().rposition(|entry| entry.task.is_some()) else {
            return false;
        };
        let around = self.entries.get(within..).unwrap_or_default();
        let task = around.first().and_then(|entry| entry.task);
        let task = task.and_then(|at| self.list.groups.last()?.tasks.get(at));
        task.is_some_and(|task| task.words.leaves_a_wait())
            || around
                .iter()
                .any(|entry| entry.heading.as_ref().is_some_and(|title| !title.before.is_blank()))
    }

    /// 작업 안의 글과 코드를 그 작업에 잇거나, 작은 제목 아래의 것이면 메모로 둔다.
    /// `origins` 는 글의 어느 자리가 몇 번째 줄인지다.
    fn place(&mut self, words: &Words, origins: &[(usize, usize)], code: bool) -> Result<(), String> {
        let whose = self.entries.iter().rev().find_map(|entry| entry.task);
        // 안쪽 항목부터 작업까지에서 가장 가까운 제목.
        let within = self.entries.iter().rposition(|entry| entry.task.is_some()).unwrap_or(0);
        let mut title = self.entries.iter_mut().skip(within).rev().find_map(|entry| entry.heading.as_mut());
        let task = whose.and_then(|at| self.list.groups.last_mut()?.tasks.get_mut(at));
        let from = self.from;
        let line_at = |at: usize| origins.iter().rev().find(|(start, _)| *start <= at).map_or(from, |(_, line)| *line);
        // 제목 아래에 적은 선행의 줄.
        let mut wait = None;
        if let Some(title) = &mut title {
            title.used = true;
            let under = |mut told: Words| {
                told.end_title();
                told.join(&title.before);
                told.join(words);
                told
            };
            let mut name = Words::default();
            name.push(&title.name);
            let told = under(name);
            // 코드로만 적은 제목은 인용이다. 그 아래에 진짜로 적은 선행만 본다.
            let quoted = title.words.is_code() && under(title.words.clone()).wait().is_none();
            // 앞의 글에 있으면, 이어서 번호를 적은 이 글이 시작하는 줄이다.
            let line_in = |all: &Words, at: usize| at.checked_sub(all.length() - words.length()).map_or(from, line_at);
            // '선행:' 다음에 '끝: …' 이 이어지면 비어 있는 것이다.
            let waiting = !title.before.is_blank();
            title.before.join(words);
            let left = title.before.empty_wait().filter(|_| waiting);
            wait = words
                .closed_wait()
                .map(line_at)
                .or_else(|| left.map(|at| line_in(&title.before, at)))
                .or_else(|| told.wait().filter(|_| !quoted).map(|at| line_in(&told, at)));
            title.before = unfinished(words);
            title.line = words.empty_wait().map_or(from, line_at);
        }
        let heading = title.map(|title| title.name.as_str());
        // 작은 제목 아래의 글은 표에 나오지 않는다. 거기 적은 선행이 말없이 빠지면 순서가 틀린 일정을 받는다.
        if let (Some(_), Some(line)) = (&task, wait) {
            return Err(wait_under_title(line));
        }
        match (task, heading) {
            (Some(task), None) if !code => {
                task.words.join(words);
                Ok(())
            }
            (Some(task), None) if task.words.tells_until() => {
                task.words.push_block(&words.shown());
                Ok(())
            }
            (Some(task), heading) => {
                let whose = heading.map_or_else(|| task.id.to_string(), |heading| format!("{} {heading}", task.id));
                self.list.notes.push(format!("{whose}: {}", words.shown()));
                Ok(())
            }
            // 작업 밖의 코드는 예제로 본다.
            (None, _) if code => Ok(()),
            (None, Some(heading)) => {
                self.list.notes.push(format!("{heading}: {}", words.shown()));
                Ok(())
            }
            (None, None) => {
                self.note(&words.shown());
                Ok(())
            }
        }
    }

    /// 아래에 글이 없는 작은 제목은 그것이 메모다. 선행을 비워 두고 끝나면 멈춘다.
    fn end_title(&mut self) -> Result<(), String> {
        let depth = self.quotes.len();
        let whose = self.entries.iter().rev().find_map(|entry| entry.task);
        let title = self.entries.last_mut().and_then(|entry| entry.heading.as_mut());
        let Some(title) = title.filter(|title| title.depth == depth) else {
            return Ok(());
        };
        if whose.is_some() && !title.before.is_blank() {
            return Err(wait_under_title(title.line));
        }
        if std::mem::replace(&mut title.used, true) {
            return Ok(());
        }
        let name = title.name.clone();
        match whose.and_then(|at| self.list.groups.last()?.tasks.get(at)) {
            Some(task) => self.list.notes.push(format!("{}: {name}", task.id)),
            None => self.note(&name),
        }
        Ok(())
    }

    fn note(&mut self, words: &str) {
        self.list.notes.push(match self.list.groups.last() {
            Some(group) if !group.name.is_empty() => format!("{}: {words}", group.name),
            _ => words.to_owned(),
        });
    }

    fn heading(&mut self, level: HeadingLevel, range: Range<usize>) -> Result<(), String> {
        self.titling = false;
        self.lines.clear();
        self.origins.clear();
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
        if self.entries.iter().any(|entry| entry.task.is_some()) && (words.tells_a_wait() || words.introduced(&[]).closed_wait().is_some())
        {
            return Err(wait_under_title(line));
        }
        self.end_title()?;
        if let Some(entry) = self.entries.last_mut() {
            self.unsure = unsure_under(self.unsure, level, &name);
            let depth = self.quotes.len();
            let hidden = entry.heading.take().filter(|title| title.depth < depth);
            if let Some((_, kept)) = self.quotes.last_mut().filter(|_| hidden.is_some()) {
                *kept = hidden;
            }
            if self.outside {
                self.list.out.push(name.clone());
            }
            entry.heading = Some(Title {
                name,
                used: self.outside,
                depth,
                before: unfinished(&words.introduced(&[])),
                words,
                line,
            });
        } else if !self.quotes.is_empty() || !top {
            self.unsure = unsure_under(self.unsure, level, &name);
            if self.outside {
                self.list.out.push(name)
            } else {
                self.note(&words.shown())
            }
        } else if level == HeadingLevel::H1 && self.list.groups.is_empty() {
            if self.list.title.is_empty() {
                self.list.title = name
            } else {
                self.list.notes.push(name)
            }
        } else {
            self.end_outside(range.start);
            self.outside = is_out_of_scope(&name);
            self.outside_from = self.outside.then_some(range.start);
            self.unsure = None;
            self.list.groups.push(Group { name, tasks: Vec::new() });
        }
        Ok(())
    }

    /// `last` 는 해석기가 코드의 글이라고 한 것의 끝이다. 그 뒤에 닫는 표시가 없으면 닫지 않은 것이다.
    fn code(&mut self, kind: &CodeBlockKind<'_>, code: &str, last: usize, range: Range<usize>) -> Result<(), String> {
        let written = self.text.get(range.clone()).unwrap_or_default().trim_start();
        let line = self.line_of(range.start);
        // 글이 없으면 연 줄의 다음부터 본다.
        let opened = written.find('\n').map_or(range.end, |length| range.end - written.len() + length);
        let after = self.text.get(last.max(opened)..range.end).unwrap_or_default();
        let fence: String = written.chars().take_while(|c| written.starts_with(*c)).collect();
        self.known.push((range, GONE));
        let nested = !self.entries.is_empty() || !self.quotes.is_empty();
        // 목록 안에서 연 코드는 목록과 함께 끝나므로, 닫지 않았어도 그 안에 작업이 없으면 잃는 것이 없다.
        let harmless = nested && (self.outside || !code.lines().any(has_a_box));
        if *kind != CodeBlockKind::Indented && !after.contains(&fence) && !harmless {
            return Err(format!("의 {line}번째 줄에 닫지 않은 {fence} 가 있다. 그 뒤의 작업을 읽지 못한다"));
        }
        let mut words = Words::default();
        words.push_block(code.trim_end());
        if words.is_blank() { Ok(()) } else { self.place(&words, &[], true) }
    }

    /// `written` 은 해석기가 HTML 이라고 한 자리들이다. 그 사이에는 인용의 `>` 같은 바깥의 표시가 있다.
    fn html(&mut self, range: Range<usize>, written: &[Range<usize>]) -> Result<(), String> {
        let (from, mut at) = (range.start, range.start);
        let mut left = String::new();
        while let Some(found) = self.text.get(at..range.end).and_then(|rest| rest.find("<!--")) {
            let open = at + found;
            let Some(length) = self.text.get(open..range.end).and_then(|rest| rest.find("-->")) else {
                return Err(self.unclosed_comment(self.line_of(open)));
            };
            let end = open + length + "-->".len();
            left.push_str(self.text.get(at..open).unwrap_or_default());
            left.extend(
                self.text
                    .get(open..end)
                    .unwrap_or_default()
                    .bytes()
                    .map(|b| if b == b'\n' { '\n' } else { ' ' }),
            );
            self.known.push((open..end, GONE));
            at = end;
        }
        left.push_str(self.text.get(at..range.end).unwrap_or_default());
        let mut bytes = left.into_bytes();
        let mut outer = from;
        for next in written.iter().cloned().chain(std::iter::once(range.end..range.end)) {
            let between = bytes.get_mut(outer - from..next.start.max(outer) - from).unwrap_or_default();
            between.iter_mut().filter(|byte| **byte != b'\n').for_each(|byte| *byte = GONE);
            outer = next.end.max(outer);
        }
        let left = String::from_utf8_lossy(&bytes);
        self.no_checkbox(&left, from)?;
        self.from = self.line_of(from);
        let mut line = self.from;
        // 태그를 뺀 글은 여느 글과 같다. 선행이 적혀 있을 수 있다.
        for (n, part) in left.split('<').enumerate() {
            let (tag, shown) = part.split_once('>').filter(|_| n > 0).unwrap_or(("", part));
            line += tag.matches('\n').count();
            for (n, shown) in shown.split('\n').enumerate() {
                if n > 0 {
                    line += 1;
                    self.lines.push(self.words.length());
                }
                for word in shown.split_whitespace() {
                    self.origins.push((self.words.length(), line));
                    self.words.push(word);
                    self.words.push(" ");
                }
            }
        }
        self.flush()
    }

    /// HTML 의 체크박스는 작업으로 읽지 못한다. 속성은 따옴표가 없거나 줄이 나뉘어도 된다.
    fn no_checkbox(&self, html: &str, from: usize) -> Result<(), String> {
        let html = html.to_ascii_lowercase();
        let bare: String = html.chars().filter(|c| !c.is_whitespace() && !"\"'".contains(*c)).collect();
        if self.outside || !bare.contains("type=checkbox") {
            return Ok(());
        }
        Err(self.unread(self.line_of(from + html.find("checkbox").unwrap_or_default())))
    }

    fn unclosed_comment(&self, line: usize) -> String {
        format!("의 {line}번째 줄에 닫지 않은 <!-- 가 있다. 그 뒤의 작업을 읽지 못한다")
    }

    fn end_outside(&mut self, at: usize) {
        if let Some(from) = self.outside_from.take() {
            self.known.push((from..at, GONE));
        }
    }

    /// 무엇인지 아는 글을 지운 원본. 줄의 수는 그대로다.
    fn unknown(&self) -> String {
        let mut left = self.text.as_bytes().to_vec();
        for (range, instead) in &self.known {
            let bytes = left.get_mut(range.clone()).unwrap_or_default();
            bytes.iter_mut().filter(|byte| **byte != b'\n').for_each(|byte| *byte = *instead);
        }
        String::from_utf8_lossy(&left).into_owned()
    }

    fn finish(mut self) -> Result<TaskList, String> {
        self.flush()?;
        self.end_outside(self.text.len());
        for (line, written) in (1..).zip(self.unknown().lines()) {
            if written.contains("<!--") {
                return Err(self.unclosed_comment(line));
            }
            if has_a_box(written) {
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

/// '선행:' 만 적고 비워 두었으면 그 글. 다음 글이 이어진다.
fn unfinished(words: &Words) -> Words {
    if words.leaves_a_wait() { words.clone() } else { Words::default() }
}

fn wait_under_title(line: usize) -> String {
    format!("의 {line}번째 줄의 선행이 작은 제목 아래에 있다. 선행은 작업의 첫 줄에 적는다. 인용한 것이면 코드로 적는다")
}

/// '범위 밖' 아래의 더 작은 제목은 여전히 그 아래다.
fn unsure_under(before: Option<HeadingLevel>, level: HeadingLevel, name: &str) -> Option<HeadingLevel> {
    before
        .filter(|outer| level > *outer)
        .or_else(|| is_out_of_scope(name).then_some(level))
}

/// 할 일로 보이는 것이 있는 줄. 빈칸이나 표시를 넣은 대괄호는 어디에 있어도, `[]` 와 `[/]` 는 줄이나 표의 칸, HTML 의 태그, 작업의 번호 앞뒤에 있을 때 그렇다.
fn has_a_box(line: &str) -> bool {
    has_a_plain_box(line) || has_a_plain_box(&without_tags(line))
}

/// `<b>T2</b>` 의 태그를 뺀 줄.
fn without_tags(line: &str) -> String {
    let mut left = String::new();
    for (n, part) in line.split('<').enumerate() {
        match part.split_once('>') {
            Some((_, shown)) if n > 0 => left.push_str(shown),
            _ => {
                left.push_str(if n > 0 { "<" } else { "" });
                left.push_str(part);
            }
        }
    }
    left
}

fn has_a_plain_box(line: &str) -> bool {
    let within = line.match_indices('[').any(|(at, _)| {
        let (before, rest) = line.split_at(at);
        let mark = rest.get(1..).and_then(|rest| rest.split_once(']')).map(|(mark, _)| mark);
        let marked = mark.is_some_and(|mark| !mark.is_empty() && ["", "x", "X", "v", "V"].contains(&mark.trim()));
        // `a[x]` 와 `a[0][x]` 는 할 일이 아니다. 배열의 자리는 비어 있지 않다.
        let blank = mark.is_some_and(|mark| mark.trim().is_empty());
        let array = !blank && !last_word(without_brackets(before)).is_empty();
        // 번호를 `**T2**` 처럼 꾸미기도 한다.
        let plain = |c: char| c.is_whitespace() || "*_~`".contains(c);
        let after = rest.split_once(']').map_or("", |(_, after)| after.trim_start_matches(plain));
        let word = after.split(|c: char| !c.is_ascii_alphanumeric()).next().unwrap_or("");
        let is_id = |word: &str| Id::parse(word).is_some();
        let by_an_id = is_id(last_word(before.trim_end_matches(plain))) || (!array && is_id(word));
        (marked && !array) || (by_an_id && starts_with_a_box(rest))
    });
    within || line.split('|').chain(line.split(['|', '>'])).any(starts_with_a_box)
}

/// 끝에 붙은 `[0]` 들을 뺀 글.
fn without_brackets(mut text: &str) -> &str {
    while let Some((before, _)) = text.strip_suffix(']').and_then(|text| text.rsplit_once('[')) {
        text = before;
    }
    text
}

/// 끝에 있는 영문 이름.
fn last_word(text: &str) -> &str {
    let name = text.trim_end_matches(|c: char| c.is_ascii_alphanumeric() || c == '_');
    text.get(name.len()..).unwrap_or_default()
}

/// `- [ ]`, `- []`, `* [ x ]`, `1. [v]` 처럼 할 일로 보이는 글.
fn starts_with_a_box(text: &str) -> bool {
    let mut rest = text.trim_start();
    loop {
        let number = rest.trim_start_matches(|c: char| c.is_ascii_digit());
        let numbered = if number.len() < rest.len() {
            number.strip_prefix(['.', ')'])
        } else {
            None
        };
        match rest.strip_prefix(['-', '*', '+', '•', '>']).or(numbered) {
            Some(after) => rest = after.trim_start(),
            None => break,
        }
    }
    let Some((mark, _)) = rest.strip_prefix('[').and_then(|rest| rest.split_once(']')) else {
        return false;
    };
    // 그림 글자로 보이라는 표시(U+FE0F)는 글자가 아니다.
    let mut marks = mark.trim().chars().filter(|c| *c != '\u{fe0f}');
    marks.next().is_none_or(|c| "xXvVoO".contains(c) || !c.is_alphanumeric()) && marks.next().is_none()
}

#[cfg(test)]
mod tests {
    use wbs_domain::{Day, Given, Plan, Task};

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
    fn code_after_the_end_is_the_rest_of_it() {
        let list = read("## 가\n- [ ] T1 나. 끝: 라. 선행 T3\n  ```sh\n    a\n    b\n  ```\n  ```\n  T4\n  ```").unwrap();
        assert_eq!("나. 끝: 라. 선행 T3\n  a\n  b\nT4", list.groups[0].tasks[0].words.shown());
        assert!(list.notes.is_empty());
    }

    #[test]
    fn a_number_without_a_box_is_told_with_its_own_line() {
        for (line, text) in [
            (4, "## 가\n- [ ] T1 나\n\n  T3 다"),
            (3, "## 가\n- [ ] T1 나\n- T3 다"),
            (4, "## 가\n- [ ] T1 나\n- 라\n  T3 다"),
            (5, "## 가\n- [ ] T1 나\n- 라\n\n  <p>T3 다</p>"),
            (6, "## 가\n- [ ] T1 나\n  ```\n  라\n  ```\n  T3 다"),
            (3, "## 가\n- [ ] T1 나\n- [T3](a.md) 다"),
        ] {
            assert!(
                read(text)
                    .unwrap_err()
                    .contains(&format!("의 {line}번째 줄에 T3 의 체크박스가 없다")),
                "{text}"
            );
        }
    }

    #[test]
    fn code_in_a_task_that_is_not_its_end_is_a_note() {
        for (task, wanted) in [
            ("- [ ] T1 나\n  ```\n  다\n  ```", &["T1: 다"][..]),
            ("- [ ] T1 나. 끝: 라\n  ### 참고\n  ```\n  다\n  ```", &["T1 참고: 다"]),
            (
                "- [ ] T1 나. 끝: 라\n  - 마\n\n    ### 참고\n    ```\n    다\n    ```",
                &["T1 참고: 다"],
            ),
            ("- [ ] T1 나\n  ```\n  ```", &[]),
            ("- [ ] T1 나\n\n```\n다\n```", &[]),
        ] {
            assert_eq!(wanted, read(&format!("## 가\n{task}")).unwrap().notes, "{task}");
        }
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
            ("## 가\n- [ ] T1 나\n- `[ ]` 는 [x](a.md) 와 [ ][b] 다\n\n[b]: b.md", "가: T1 나"),
            ("## 가\n- [ ] T1 나\n\n<!-- 가\n- [ ] T9 예 --> 나", "가: T1 나"),
            ("## 가\n> ### 범위 밖\n> 예\n\n- [ ] T1 나", "가: T1 나"),
            ("## 가\n- [ ] T1 나\n- 배열 a[x] 를 <!-- [ ] 예 --> 쓴다", "가: T1 나"),
            (
                "## 가\n- [ ] T1 나\n  - 설명\n\n    ```\n    - [ ] T9 예\n    ```",
                "가: T1 나 설명",
            ),
            ("## 가\n- [ ] T1 나\n\n> ```\n> - [ ] T9 예\n> ```", "가: T1 나"),
            (
                "## 가\n- [ ] T1 [나](https://a.b/?type=checkbox)",
                "가: T1 나(https://a.b/?type=checkbox)",
            ),
            ("## 가\n- [ ] T1 나\n- 배열 a[0][x] 를 쓴다", "가: T1 나"),
            ("## 가\n- [ ] T1 나\n\n## 범위 밖\n\n<li><input type=checkbox> 다</li>", "가: T1 나"),
            ("## 가\n- [ ] T1 나 [x](a.md) ![v](b.png)", "가: T1 나 x(a.md) v(b.png)"),
            (
                "## 가\n- [ ] T1 나\n- [x][c] 와 빈 배열 [] 과 [o]\n\n[x]: b.md\n[c]: c.md",
                "가: T1 나",
            ),
            ("## 가\n- [ ] T1 [`GET /a`] 나 [`x`]", "가: T1 [GET /a] 나 [x]"),
            ("## 가\n- [ ] T1 [나][x] [v]\n\n[x]: b.md\n[v]: c.md", "가: T1 나(b.md) v(c.md)"),
            ("## 가\n- [ ] T1 나\n  > ### 참고\n  > 다\n\n  선행 T3", "가: T1 나 선행 T3"),
            ("## 가\n- [ ] T1 나\n\n  <p class=\"a\">선행\n  T3</p>", "가: T1 나 선행 T3"),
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
            (4, "## 가\n- [ ] T1 나\n\n<li><input type=checkbox> T2 다</li>"),
            (4, "## 가\n- [ ] T1 나\n\n<li><input type='checkbox' checked> T2 다</li>"),
            (3, "## 가\n- [ ] T1 나\n- <input type=\"checkbox\"> T2 다"),
            (6, "## 가\n- [ ] T1 나\n\n| a | b |\n|---|---|\n| 다 | T2 [ ] 라 |"),
            (6, "## 가\n- [ ] T1 나\n\na|b\n---|---\n다|라|[ ] T2 마"),
            (4, "## 가\n- [ ] T1 나\n\n<!-- 메모 --> - [ ] T2 다"),
            (3, "## 가\n- [ ] T1 나\n- <!-- 메모 --> [ ] T2 다"),
            (6, "## 가\n- [ ] T1 나\n\n<div>\n<!-- [ ] 예 -->\n<b>T2</b> [x] 다\n</div>"),
            (3, "## 가\n- [ ] T1 나\n  ```\n  - [ ] T2 다"),
            (3, "## 가\n- [ ] T1 나\n- <!-- 메모 -->[ ] T2 다"),
            (2, "## 가\n- [ ] T1 나<br>- [ ] T2 다"),
            (2, "## 가\n- [ ] T1 나 - [x] T2 다"),
            (3, "## 가\n- [ ] T1 나\n- [ ][T2](a.md) 다"),
            (3, "## 가\n- [ ] T1 나\n- [ ]: T2 다"),
            (3, "## 가\n- [ ] T1 나\n- [BE][ ] T2 다"),
            (3, "## 가\n- [ ] T1 나\n- [BE][x] T2 다"),
            (3, "## 가\n- [ ] T1 나\n- [BE][앱][x] T2 다"),
            (3, "## 가\n- [ ] T1 나\n- [BE][v] T2 다"),
            (3, "## 가\n- [ ] T1 나\n- [>] T2 다"),
            (4, "## 가\n- [ ] T1 나\n\n> - [>] T2 다"),
            (3, "## 가\n- [ ] T1 나\n- [✔️] T2 다"),
            (3, "## 가\n- [ ] T1 나\n- [>] 다"),
            (4, "## 가\n- [ ] T1 나\n\n> - [>] 다"),
            (3, "## 가\n- [ ] T1 나\n- <b>[/] 다</b>"),
            (3, "## 가\n- [ ] T1 나\n- [BE] [/] T2 다"),
            (3, "## 가\n- [ ] T1 나\n- [BE][-] T2 다"),
            (3, "## 가\n- [ ] T1 나\n- [BE] [/] **T2** 다"),
            (3, "## 가\n- [ ] T1 나\n- [BE] [/] <b>T2</b> 다"),
            (3, "## 가\n- [ ] T1 나\n- [BE] [/] [T2](a.md) 다"),
            (3, "## 가\n- [ ] T1 나\n- <b>[>]</b> T2 다"),
            (3, "## 가\n- [ ] T1 나\n- 라<br>[/] 다"),
            (3, "## 가\n- [ ] T1 나\n- [BE] [/] `T2` 다"),
            (6, "## 가\n- [ ] T1 나\n\n| a | b |\n|---|---|\n| **T2** [/] 다 | 라 |"),
            (3, "## 가\n- [ ] T1 나\n- <b>T2</b> 다"),
            (3, "## 가\n- [ ] T1 나\n- <b><i>T2</i></b> 다"),
            (6, "## 가\n- [ ] T1 나\n\n| a | b |\n|---|---|\n| T2[x] 다 | 라 |"),
            (6, "## 가\n- [ ] T1 나\n\n| a | b |\n|---|---|\n| T2 [/] 다 | 라 |"),
            (6, "## 가\n- [ ] T1 나\n\n| a | b |\n|---|---|\n| T2 [] 다 | 라 |"),
            (6, "## 가\n- [ ] T1 나\n\n| a | b |\n|---|---|\n| T2[ ] 다 | 라 |"),
            (3, "## 가\n- [ ] T1 나\n- [[ ] T2][b] 다\n\n[b]: b.md"),
            (3, "## 가\n- [ ] T1 나\n- [[ ] T2](a.md) 다"),
            (6, "## 가\n- [ ] T1 나\n\n| a | b |\n|---|---|\n| T2 [v] 다 | 라 |"),
            (5, "## 가\n- [ ] T1 나\n\n<li><input type =\n\"checkbox\"> T2 다</li>"),
            (3, "## 가\n- [ ] T1 나\n  ```\n  - [ ] T2 다\n      ```"),
            (3, "## 가\n- [ ] T1 나\n- [ ] T2 다 <!-- 라\n- [ ] T3 마"),
            (6, "## 가\n- [ ] T1 나\n\n| a | b |\n|---|---|\n| 다 | [] T2 라 |"),
            (4, "## 가\n- [ ] T1 나\n\n<LI><INPUT TYPE=\"CHECKBOX\"> T2 다</LI>"),
            (3, "## 가\n- [ ] T1 나\n- T2"),
            (3, "## 가\n- [ ] T1 나\n- T2:다"),
        ] {
            let said = read(text).map(|list| tasks(&list)).unwrap_err();
            assert!(said.contains(&format!("의 {line}번째 줄")), "{text}: {said}");
        }
        for (why, text) in [
            ("4번째 줄의 제목이 목록의 항목 안에", "## 범위 밖\n- 나\n\n  ## 가\n- [ ] T1 다"),
            ("3번째 줄의 제목", "## 가\n- [ ] T1 나\n  ## 범위 밖\n- [ ] T2 다"),
            ("4번째 줄에 닫지 않은 ```", "## 가\n- [ ] T1 나\n\n```\n예"),
            ("닫지 않은 ~~~~", "## 가\n- [ ] T1 나\n\n~~~~\n예\n~~~"),
            ("닫지 않은 ```", "```"),
            ("닫지 않은 ```", "## 가\n- [ ] T1 나\n\n```md\n    ```\n\n- [ ] T2 다\n\n    ```"),
            ("2번째 줄에 닫지 않은 <!--", "## 가\n<!--\n예"),
        ] {
            assert!(read(text).unwrap_err().contains(why), "{text}");
        }
    }

    #[test]
    fn a_wait_under_a_small_title_is_told() {
        for (line, more) in [
            (4, "  ### 전제\n  선행 T3"),
            (5, "  ### 전제\n  라\n  선행 T3"),
            (5, "  ### 전제\n  <p>라\n  선행 T3</p>\n"),
            (3, "  ### 선행 T3"),
            (4, "  ### 선행\n  T3"),
            (5, "  - 다\n    ### 전제\n    선행 T3"),
            (5, "  ### 참고\n  선행:\n  - T3"),
            (5, "  ### 참고\n  선행 작업:\n  - T3"),
            (5, "  ### 참고\n  선행 작업\n  - T3"),
            (5, "  ### 참고\n  선행 업무:\n  - T3"),
            (5, "  ### 참고\n  선행 업무:\n  - <b>T3</b>"),
            (5, "  ### 참고\n  글. 선행 조건 :\n  - T3"),
            (7, "  ### 참고\n  다\n\n  선행\n  - T3"),
        ] {
            let said = read(&format!("## 가\n- [ ] T1 나\n{more}\n- [ ] T3 라")).unwrap_err();
            assert!(
                said.contains(&format!("의 {line}번째 줄의 선행이 작은 제목 아래에 있다")),
                "{more}: {said}"
            );
        }
        let list = read("## 가\n- [ ] T1 나\n  ### 전제\n  선행 연구를 본다. `선행 T3`\n### 선행 T1").unwrap();
        assert_eq!(["T1 전제: 선행 연구를 본다. 선행 T3", "가: 선행 T1"], list.notes[..]);
    }

    /// 작업마다 번호와 선행의 번호들. 표가 되기까지를 모두 거친다.
    fn waits(text: &str) -> Result<Vec<(String, String)>, String> {
        let plan = Plan::new(read(text)?, Given::default(), Day::new(2027, 1, 4).unwrap()).map_err(|why| why.to_string())?;
        let after = |task: &Task| task.after.iter().map(Id::to_string).collect::<Vec<_>>().join(" ");
        Ok(plan.tasks().map(|task| (task.id.to_string(), after(task))).collect())
    }

    /// 선행을 어떤 모양으로 나눠 적어도, 멈추거나 그 번호를 기다린다. 말없이 빠지지 않는다.
    #[test]
    fn a_wait_in_any_shape_is_never_dropped() {
        let labels = [
            "선행:",
            "선행",
            "선행 작업:",
            "선행 작업",
            "선행 업무:",
            "**선행:**",
            "선행: <!-- 라 -->",
            "선행\n  작업",
        ];
        let places = [
            "- [ ] T1 나. ",
            "- [ ] T1 나\n  - ",
            "- [ ] T1 나\n\n  ",
            "- [ ] T1 나\n  > ",
            "- [ ] T1 나\n  ### 참고\n  ",
            "- [ ] T1 나\n  ### 참고\n  라\n  ",
            "- [ ] T1 나\n  ### 참고\n  라  \n  ",
            "- [ ] T1 나\n  - 라\n    ",
            "- [ ] T1 나\\\n  ",
            "- [ ] T1 나\n  ### 참고\n  - ",
            "- [ ] T1 나\n  ### ",
        ];
        let next = ["  - ", "    - ", "\n  ", "  ", "  - [ ] ", "    - [ ] ", "- [ ] ", "  - [BE] [/] "];
        let ids = ["T2", "**T2**", "`T2`", "<b>T2</b>", "[T2](a.md)"];
        let last = ["", "  - 끝: 마\n", "    - 끝: 마\n", "  - 없음\n", "  - T3\n", "\n  마\n"];
        let mut read = 0;
        for label in labels {
            for place in places {
                for (m, next) in next.iter().enumerate() {
                    for (k, id) in ids.iter().enumerate() {
                        for (l, last) in last.iter().enumerate() {
                            let boxed = next.contains("[ ]");
                            let (name, more) = if boxed { (" 다", "") } else { ("", "- [ ] T2 다\n") };
                            let text = format!("## 가\n{place}{label}\n{next}{id}{name}\n{last}## 나\n- [ ] T3 바\n{more}");
                            let found = waits(&text).map(|all| all[0].clone());
                            if let Ok((_, after)) = &found {
                                assert!(after.split(' ').any(|one| one == "T2"), "{text}: {after}");
                                read += 1;
                            }
                            // 제목 아래가 아니고 번호만 적었으면 읽는다. '선행 업무' 는 번호를 읽을 수 있는 말이 아니라 멈춘다.
                            if !place.contains("###") && m < 4 && k < 3 && l < 2 && !label.contains("업무") {
                                assert_eq!(Ok(("T1".to_owned(), "T2".to_owned())), found, "{text}");
                            }
                        }
                    }
                }
            }
        }
        assert!(read >= 7 * 6 * 4 * 3 * 2);
    }

    /// '선행 작업' 으로 시작한 줄에 조건이 바로 이어지면, 기다리는 것을 비워 둔 것이다.
    #[test]
    fn a_wait_left_empty_before_an_end_is_told() {
        for wait in ["선행\n  작업", "선행 작업", "선행", "선행\n  조건"] {
            for place in [
                "- [ ] T1 나\n  ",
                "- [ ] T1 나\n\n  ",
                "- [ ] T1 나\n  - ",
                "- [ ] T1 나\n  > ",
                "- [ ] T1 나\n  - 라\n    ",
                "- [ ] T1 나\n\n  <p>라\n  ",
                "- [ ] T1 나\n  > <p>라\n  > ",
            ] {
                for between in ["\n  ", " "] {
                    let mut told = format!("{wait}{between}끝: 마");
                    if place.contains("> <p>") {
                        told = told.replace("\n  ", "\n  > ");
                    }
                    let text = format!("## 가\n{place}{told}\n- [ ] T2 다\n");
                    let found = waits(&text);
                    assert!(
                        found.as_ref().is_err_and(|why| why.contains("선행이 비어 있다")),
                        "{text}: {found:?}"
                    );
                }
            }
        }
        for text in [
            "## 가\n- [ ] T1 배포 후\n  선행 작업 정리\n  끝: 마\n",
            "## 가\n- [ ] T1 배포와 선행 작업\n  끝: 마\n",
            "## 가\n- [ ] T1 배포와\n  선행 작업. 끝: 마\n",
            "## 가\n- [ ] T1 나\n  선행\n  연구\n  끝: 마\n",
        ] {
            assert!(waits(text).is_ok(), "{text}");
        }
        let list = read("## 가\n- [ ] T1 나\n  선행끝: 마").unwrap();
        assert_eq!("나 선행끝: 마", list.groups[0].tasks[0].words.shown());
    }

    /// 번호만 적은 선행 다음에 다른 항목이나 문단이 와도 선행의 말이 이어진 것이 아니다.
    #[test]
    fn a_wait_of_only_numbers_ends_with_its_paragraph() {
        for more in [
            "\n  - 비고: 검토",
            "\n\n  검토한다",
            "\n  > 검토",
            "\n  - 끝: 라",
            "\n\n  <p>검토</p>\n",
        ] {
            for wait in ["선행 3.2.1", "끝: 마. 선행 3.2.1", "선행 (1)"] {
                let text = format!("## 가\n- [ ] T1 나. {wait}{more}\n");
                let found = waits(&text);
                assert!(
                    found.as_ref().is_err_and(|why| why.contains("선행을 읽지 못했다")),
                    "{text}: {found:?}"
                );
            }
        }
        for text in ["## 가\n- [ ] T1 선행 3.2\n  절 정리\n", "## 가\n- [ ] T1 선행 3.2 절\n  - 정리\n"] {
            assert!(waits(text).is_ok(), "{text}");
        }
    }

    #[test]
    fn a_wait_left_empty_is_told() {
        for (line, text) in [
            (5, "- [ ] T1 나\n  ### 참고\n  선행 작업:\n  - [ ] T2 다"),
            (6, "- [ ] T1 나\n  ### 참고\n  라\n  마\n  선행:\n- [ ] T2 다"),
            (5, "- [ ] T1 나\n  ### 참고\n  라\n  선행 작업 끝: 마\n\n  설명\n- [ ] T2 다"),
            (3, "- [ ] T1 나\n  ### 선행 작업 끝: 마\n  설명\n- [ ] T2 다"),
            (5, "- [ ] T1 나\n  > ### 참고\n  > <p>라\n  > 선행 작업 끝: 마</p>\n\n- [ ] T2 다"),
            (5, "- [ ] T1 나\n  ### 참고\n  <p>라\n  선행 작업 끝: 마</p>\n\n- [ ] T2 다"),
            (5, "- [ ] T1 나\n  ### 참고\n  라\n  선행\n  작업\n- [ ] T2 다"),
            (5, "- [ ] T1 나\n  ### 참고\n  `라\n  마` 선행:\n- [ ] T2 다"),
            (5, "- [ ] T1 나\n  ### 참고\n  <p>라\n  선행:</p>\n\n- [ ] T2 다"),
            (4, "- [ ] T1 나\n  ### 참고\n  선행 업무:\n- [ ] T2 다"),
            (4, "- [ ] T1 나\n  ### 참고\n  선행 작업\n\n  ### 라\n  - [ ] T2 다"),
            (4, "- [ ] T1 나\n  > ### 참고\n  > 선행:\n\n  - [ ] T2 다"),
            (3, "- [ ] T1 나. 선행:\n  - [ ] T2 다\n  - 끝: 라"),
            (3, "- [ ] T1 나. 선행:\n  - [ ] T2 다\n  - 없음"),
            (4, "- [ ] T1 나\n  ### 선행 작업\n  - 끝: 라\n  - [ ] T2 다"),
            (5, "- [ ] T1 나\n  ### 참고\n  선행:\n  - 끝: 라"),
            (4, "- [ ] T1 나\n  ### 선행 작업\n  - [x] T2 다"),
            (3, "- [ ] T1 나\n  ### 선행\n- [ ] T2 다"),
            (3, "- [ ] T1 나. 선행:\n  - [ ] T2 다"),
            (0, "- [ ] T1 나. 선행:\n- [ ] T2 다"),
            (0, "- [ ] T1 나. 선행\n- [ ] T2 다"),
            (0, "- [ ] T1 나. 끝: 라. 선행 작업\n- [ ] T2 다"),
            (0, "- [ ] T1 나. 선행 : <!-- 라 -->\n\n- [ ] T2 다"),
            (0, "- [ ] T1 나. 선행:\n\n다\n- [ ] T2 다"),
            (0, "- [ ] T1 나. 선행:\n## 다\n- [ ] T2 다"),
            (4, "- [ ] T1 나\n  - 선행 작업:\n    - [ ] X2 다"),
            (4, "- [ ] T1 나\n  - 선행 작업\n    - [ ] T2 다"),
            (6, "- [ ] T1 나\n\n  선행 할 일\n\n  - [ ] T2 다"),
        ] {
            let said = waits(&format!("## 가\n{text}")).unwrap_err();
            let place = match line {
                0 => "T1 에 적은 선행이 비어".to_owned(),
                _ => format!("의 {line}번째 줄"),
            };
            assert!(said.contains(&place) && said.contains("선행"), "{text}: {said}");
        }
        for text in [
            "- [ ] T1 선행 작업\n  - [ ] T2 다",
            "- [ ] T1 나. 라의 선행 작업\n  - [ ] T2 다",
            "- [ ] T1 나\n  - 라의 선행 작업\n  - [ ] T2 다",
            "- [ ] T1 나\n  라의\n  선행 작업\n  목록\n  - [ ] T2 다",
            "- [ ] T1 나 [T2][] 과 [라][] 과 ![T2][]\n- [ ] T2 다\n\n[T2]: /a\n[라]: /b",
            "- [ ] T1 나\n  ### 라\n  선행: 없음\n  - [ ] T2 다",
            "- [ ] T1 나\n  ### 라\n  선행:\n  - 없음\n  - [ ] T2 다",
            "- [ ] T1 나\n  ### 선행 연구\n  - [ ] T2 다",
            "- [ ] T1 나\n  선행 연구:\n  - [ ] T2 다",
            "- [ ] T1 나\n  ### 참고\n  - [ ] T2 다. 선행 T3\n- [ ] T3 라",
            "- [ ] T1 나. 선행: T3\n  - [ ] T2 다\n- [ ] T3 라",
            "- [ ] T1 나. 선행:\n  - T3\n- [ ] T3 라",
            "- [ ] T1 나\n  - 선행 작업\n    - T3\n- [ ] T3 라",
            "- [ ] T1 나. `선행:`\n  - [ ] T2 다",
            "- [ ] T1 나\n  ### `선행:`\n  - [ ] T2 다",
            "- [ ] T1 나\n  ### 선행\n  - 없음\n  - [ ] T2 다",
            "- 준비\n  ### 선행 작업\n  - [ ] T1 나",
            "- 준비\n  ### 라\n  선행:\n  - [ ] T1 나",
        ] {
            let list = waits(&format!("## 가\n{text}"));
            assert!(list.is_ok(), "{text}: {:?}", list.err());
        }
        for text in ["a[x] T1 과 비교", "a[0][x] T1 과 비교", "a[/] T1", "x < 1 [가] > 2"] {
            assert_eq!(
                [format!("가: T2 {text}")],
                tasks(&read(&format!("## 가\n- [ ] T2 {text}")).unwrap())[..]
            );
        }
    }

    #[test]
    fn a_small_title_without_text_is_kept() {
        for (text, notes) in [
            ("- [ ] T1 나\n  ### 남은 일: 버튼\n- [ ] T2 다", &["T1: 남은 일: 버튼"][..]),
            ("- [ ] T1 나\n  ### 라\n  ### 마\n  글", &["T1: 라", "T1 마: 글"]),
            ("- [ ] T1 나\n  > ### 라\n\n  선행 T3", &["T1: 라"]),
            ("- [ ] T1 나\n  ### 라\n  > ### 마\n\n  글", &["T1: 마", "T1 라: 글"]),
            ("- [ ] T1 나\n  ### 라\n  - 글", &["T1 라: 글"]),
            ("- [ ] T1 나\n  ### 라\n  > 글\n\n  마", &["T1 라: 글", "T1 라: 마"]),
            (
                "- [ ] T1 나\n  ### 라\n  > ### 마\n  > ### 바\n\n  글",
                &["T1: 마", "T1: 바", "T1 라: 글"],
            ),
            ("- 메모\n  ### 라\n  - [ ] T1 나\n\n    글", &["가: 메모", "가: 라"]),
            ("- [ ] T1 나\n- 메모\n  ### 라", &["가: 메모", "가: 라"]),
            ("- [ ] T1 나\n  ### 라\n  선행:\n  - 없음", &["T1 라: 선행:", "T1 라: 없음"]),
            (
                "- [ ] T1 나\n  ### 라\n  선행 연구:\n  - 논문",
                &["T1 라: 선행 연구:", "T1 라: 논문"],
            ),
            (
                "- [ ] T1 나\n  ### 라\n  선행 연구 자료:\n  - T1 의 표",
                &["T1 라: 선행 연구 자료:", "T1 라: T1 의 표"],
            ),
            (
                "- [ ] T1 나\n  ### 라\n  선행 연구를 본다\n  - T1 의 표",
                &["T1 라: 선행 연구를 본다", "T1 라: T1 의 표"],
            ),
        ] {
            assert_eq!(notes, read(&format!("## 가\n{text}")).unwrap().notes, "{text}");
        }
        let list = read("## 가\n- [ ] T1 나\n## 범위 밖\n- 다\n  ### 라").unwrap();
        assert_eq!(["다", "라"], list.out[..]);
        assert!(list.notes.is_empty());
    }

    #[test]
    fn a_bullet_about_a_known_task_is_a_note() {
        let list =
            read("## 가\n- T2 는 나중에 바꾼다\n- [ ] T1 나\n## 메모\n- T1 이 먼저다\n- T3x 규격\n- `<b>T4</b>` 예\n- `<b`> T4 예\n## 범위 밖\n- T2 다")
                .unwrap();
        assert_eq!(
            [
                "가: T2 는 나중에 바꾼다",
                "메모: T1 이 먼저다",
                "메모: T3x 규격",
                "메모: <b>T4</b> 예",
                "메모: <b> T4 예"
            ],
            list.notes[..]
        );
    }
}
