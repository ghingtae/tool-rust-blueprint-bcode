//! 작업 한 줄의 글. '쿠폰 계산. 끝: 테스트가 통과한다. 선행 T1' 을 이름, 끝났다고 볼 조건, 선행으로 나눈다.

use std::fmt;

use crate::calendar::Day;
use crate::{Refused, refuse};

const WAITS_FOR: &str = "선행";
const UNTIL: &str = "끝:";
/// 선행의 번호 사이에 올 수 있는 말. 긴 것부터 견준다.
const JOINING: [&str; 5] = ["그리고", "작업", "및", "와", "과"];

/// '선행 작업:' 처럼 기다리는 것을 적기 시작하는 말. '선행 연구:' 는 여느 말이다.
const WAITS_FOR_WHAT: [&str; 8] = ["", "작업", "조건", "업무", "과제", "태스크", "항목", "할 일"];

/// 작업의 번호. `T1` 은 할 일이고 `X1` 은 사람이나 밖을 기다리는 일이다.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Id {
    waits: bool,
    digits: String,
}

impl Id {
    pub fn parse(text: &str) -> Option<Self> {
        let (kind, digits) = text.split_at_checked(1)?;
        let waits = match kind {
            "T" => false,
            "X" => true,
            _ => return None,
        };
        (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())).then(|| Self {
            waits,
            digits: digits.to_owned(),
        })
    }

    /// 사람이나 밖을 기다리는 일인가.
    pub fn waits(&self) -> bool {
        self.waits
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", if self.waits { "X" } else { "T" }, self.digits)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Letter {
    shown: char,
    /// 코드로 적은 글이다. '선행'이나 '끝:' 이 있어도 인용한 것이다.
    quoted: bool,
    /// 다음 문단이나 항목을 이은 빈칸이다.
    joins: bool,
    /// 코드로 적은 번호도 코드다. `quoted` 는 번호를 인용으로 보지 않는다.
    code: bool,
}

impl Letter {
    const fn new(shown: char, quoted: bool) -> Self {
        Self {
            shown,
            quoted,
            joins: false,
            code: quoted,
        }
    }
}

/// 꾸미는 표시를 뺀 글. 어느 글자가 코드였는지는 안다.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Words(Vec<Letter>);

impl Words {
    pub fn push(&mut self, text: &str) {
        self.0.extend(text.chars().map(|shown| Letter::new(shown, false)));
    }

    /// 코드로 적은 글. `T1` 처럼 번호만 적은 것은 인용이 아니라 번호다.
    pub fn push_code(&mut self, text: &str) {
        let quoted = Id::parse(text.trim()).is_none();
        self.0.extend(text.chars().map(|shown| Letter {
            code: true,
            ..Letter::new(shown, quoted)
        }));
    }

    /// 코드 블록. 앞뒤의 글과 줄을 나누고 들여쓰기까지 그대로 둔다. 문장은 여기서 끝난다.
    pub fn push_block(&mut self, text: &str) {
        if !self.0.last().is_some_and(breaks) {
            self.0.push(BREAK);
        }
        self.0.extend(text.chars().map(|shown| Letter::new(shown, true)));
        self.0.push(BREAK);
    }

    pub fn shown(&self) -> String {
        shown(&self.0)
    }

    /// 모두 코드로 적었는가.
    pub fn is_code(&self) -> bool {
        !self.is_blank() && self.0.iter().all(|one| one.code || is_space(one))
    }

    pub fn is_blank(&self) -> bool {
        trimmed(&self.0).is_empty()
    }

    /// 이어진 글. 줄이 바뀐 자리는 빈칸 하나다.
    pub fn join(&mut self, more: &Self) {
        if !self.0.last().is_some_and(breaks) {
            self.0.push(Letter {
                joins: true,
                ..Letter::new(' ', false)
            });
        }
        self.0.extend_from_slice(&more.0);
    }

    /// 끝났다고 볼 조건을 적기 시작했는가.
    pub fn tells_until(&self) -> bool {
        starts(&self.0, UNTIL).next().is_some()
    }

    /// 무엇을 기다린다고 적었는가. 번호로 읽을 수 없게 적은 것도 그렇다.
    pub fn tells_a_wait(&self) -> bool {
        self.wait().is_some()
    }

    /// 무엇을 기다린다고 적은 첫 자리.
    pub fn wait(&self) -> Option<usize> {
        starts(&self.0, WAITS_FOR).find(|at| is_a_wait(skip(&self.0, at + WAITS_FOR.chars().count())))
    }

    /// 선행이라고 적고, 무엇을 기다리는지를 비워 둔 곳이 있는가.
    pub fn leaves_a_wait(&self) -> bool {
        self.empty_wait().is_some()
    }

    /// 선행을 비워 둔 첫 자리.
    pub fn empty_wait(&self) -> Option<usize> {
        starts(&self.0, WAITS_FOR).find(|&at| is_left_empty(&self.0, at))
    }

    /// 비워 둔 채 '끝: …' 이 이어진 선행. 뒤에 무엇이 와도 채워지지 않는다.
    pub fn closed_wait(&self) -> Option<usize> {
        starts(&self.0, WAITS_FOR).find(|&at| {
            let from = at + WAITS_FOR.chars().count();
            let end = from + sentence(skip(&self.0, from)).len();
            is_left_empty(&self.0, at) && begins(skip(&self.0, end), UNTIL)
        })
    }

    /// 지금까지의 글자 수. 줄이 시작하는 자리로 쓴다.
    pub fn length(&self) -> usize {
        self.0.len()
    }

    /// 줄의 처음부터 끝까지 '선행 작업' 뿐이면 '선행 작업:' 으로 고친 것. 다음 글이 이어진다.
    /// `lines` 는 둘째 줄부터 시작하는 자리다. '선행' 과 '작업' 을 두 줄로 나눠 적어도 같다.
    #[must_use]
    pub fn introduced(&self, lines: &[usize]) -> Self {
        let mut words = self.clone();
        words.push(":");
        let mut starts = std::iter::once(&0).chain(lines);
        let alone = starts.any(|at| begins(trimmed(skip(&self.0, *at)), WAITS_FOR) && Self(skip(&words.0, *at).to_vec()).leaves_a_wait());
        let mut words = if alone { words } else { self.clone() };
        // 바로 '끝:' 이 이어져도 그렇다. 사이의 빈칸을 바꿔 글자의 자리는 그대로 둔다.
        for at in std::iter::once(&0).chain(lines) {
            let blank = skip(&self.0, *at).iter().take_while(|one| is_space(one)).count();
            let from = at + blank;
            if !begins(skip(&self.0, from), WAITS_FOR) {
                continue;
            }
            let from = from + WAITS_FOR.chars().count();
            let told = sentence(skip(&self.0, from));
            let end = from + told.len();
            if begins(skip(&self.0, end), UNTIL)
                && WAITS_FOR_WHAT.contains(&shown(told).trim())
                && let Some(between) = words.0.get_mut(end - 1).filter(|one| is_space(one))
            {
                *between = Letter::new(':', false);
            }
        }
        words
    }

    /// 맨 앞의 `<b>` 를 뺀 글. 코드로 적은 것은 태그가 아니라 글이다.
    pub fn without_tags(&self) -> Self {
        let mut left = trimmed(&self.0);
        while begins(left, "<")
            && let Some(end) = left.iter().position(|one| plain(one) == Some('>'))
        {
            left = trimmed(skip(left, end + 1));
        }
        Self(left.to_vec())
    }

    /// 맨 앞의 번호. 'T2' 만 있거나 'T2:개발', 'T2는 나중에' 처럼 붙여 적었어도 번호다.
    pub fn leading_id(&self) -> Option<Id> {
        let letters = trimmed(&self.0);
        let (id, length) = id_at(letters)?;
        let goes_on = skip(letters, length).first().is_some_and(|one| one.shown.is_ascii_alphanumeric());
        (!goes_on).then_some(id)
    }

    pub(crate) fn after_id(&self) -> Option<(Id, Self)> {
        let letters = trimmed(&self.0);
        let (id, length) = id_at(letters)?;
        let rest = skip(letters, length);
        let rest = if begins(rest, ".") || begins(rest, ":") {
            skip(rest, 1)
        } else {
            rest
        };
        let name = trimmed(rest);
        (name.len() < rest.len() && !name.is_empty()).then(|| (id, Self(name.to_vec())))
    }
}

/// 코드 블록의 앞뒤.
const BREAK: Letter = Letter::new('\n', true);

fn breaks(letter: &Letter) -> bool {
    *letter == BREAK
}

/// 글의 앞뒤에서 버려도 되는 빈칸. 코드의 빈칸은 뜻이 있을 수 있어 둔다.
fn is_space(letter: &Letter) -> bool {
    breaks(letter) || (!letter.quoted && letter.shown.is_whitespace())
}

fn shown(letters: &[Letter]) -> String {
    let length = letters.iter().rposition(|one| !is_space(one)).map_or(0, |last| last + 1);
    trimmed(take(letters, length)).iter().map(|letter| letter.shown).collect()
}

/// 끝에 남은 문장 부호를 뺀 글. 코드로 적은 `docker build .` 의 마침표는 명령의 것이라 둔다.
fn shown_without(letters: &[Letter], marks: &[char]) -> String {
    let left = letters
        .iter()
        .rposition(|one| plain(one).is_none_or(|c| !c.is_whitespace() && !marks.contains(&c)));
    shown(take(letters, left.map_or(0, |last| last + 1)))
}

/// 인용하지 않은 글자. 인용한 것은 무엇과도 같지 않다.
fn plain(letter: &Letter) -> Option<char> {
    (!letter.quoted).then_some(letter.shown)
}

fn begins(letters: &[Letter], with: &str) -> bool {
    let mut letters = letters.iter();
    with.chars().all(|wanted| letters.next().and_then(plain) == Some(wanted))
}

fn skip(letters: &[Letter], count: usize) -> &[Letter] {
    letters.get(count..).unwrap_or_default()
}

fn take(letters: &[Letter], count: usize) -> &[Letter] {
    letters.get(..count).unwrap_or(letters)
}

fn is_word(letter: &Letter) -> bool {
    (letter.quoted && !breaks(letter)) || letter.shown.is_alphanumeric() || letter.shown == '_'
}

/// 낱말의 처음에 나온 자리들.
fn starts<'l>(letters: &'l [Letter], word: &'l str) -> impl Iterator<Item = usize> + 'l {
    (0..letters.len()).filter(move |&at| {
        let inside = at.checked_sub(1).and_then(|before| letters.get(before)).is_some_and(is_word);
        !inside && begins(skip(letters, at), word)
    })
}

/// 맨 앞에 있는 번호와 그 길이.
fn id_at(letters: &[Letter]) -> Option<(Id, usize)> {
    let digits = skip(letters, 1)
        .iter()
        .take_while(|one| plain(one).is_some_and(|c| c.is_ascii_digit()));
    let length = 1 + digits.count();
    let text: String = take(letters, length).iter().filter_map(plain).collect();
    Some((Id::parse(&text)?, length))
}

fn has_id(letters: &[Letter]) -> bool {
    (0..letters.len()).any(|at| {
        let before = at.checked_sub(1).and_then(|before| letters.get(before));
        !before.is_some_and(|one| one.shown.is_ascii_alphanumeric()) && id_at(skip(letters, at)).is_some()
    })
}

/// 문장이 끝나거나 코드 블록이나 조건이 시작하는 곳까지. '1.2' 의 점과 괄호 안의 점은 문장의 끝이 아니다.
fn sentence(letters: &[Letter]) -> &[Letter] {
    let digit = |at: Option<usize>| at.and_then(|at| letters.get(at)).is_some_and(|one| one.shown.is_ascii_digit());
    let mut at = 0;
    while let Some(one) = letters.get(at) {
        let within = digit(at.checked_sub(1)) && digit(Some(at + 1));
        if (plain(one) == Some('.') && !within) || breaks(one) || begins(skip(letters, at), UNTIL) {
            break;
        }
        let closed = if plain(one) == Some('(') {
            skip(letters, at).iter().position(|one| plain(one) == Some(')'))
        } else {
            None
        };
        at += closed.unwrap_or(1);
    }
    take(letters, at)
}

/// '선행' 다음의 글이 기다리는 것을 적은 것인가. '선행 연구' 처럼 번호가 없으면 여느 말이고, '선행 개발 (선행 T1)' 의 번호는 뒤의 '선행' 것이다.
fn is_a_wait(all: &[Letter]) -> bool {
    let told = take(all, starts(all, WAITS_FOR).next().unwrap_or(all.len()));
    // '선행: 없음' 다음의 항목이나 문단은 이어진 말이 아니다.
    !only_says_nothing(all) && (has_id(sentence(told)) || means_to_wait(told, all))
}

/// 다음 문단이나 항목 앞까지.
fn first_paragraph(told: &[Letter]) -> &[Letter] {
    take(told, told.iter().position(|one| one.joins).unwrap_or(told.len()))
}

/// 문단에 '선행: 없음' 과 따로 읽을 '선행 T1' 말고 다른 글이 없는가. '(선행: 없음). 단, T2 완료 후 시작' 은 다른 글이 있다.
fn only_says_nothing(all: &[Letter]) -> bool {
    let told = first_paragraph(trimmed(all));
    let told = take(told, starts(told, UNTIL).next().unwrap_or(told.len()));
    let first = take(told, starts(told, WAITS_FOR).next().unwrap_or(told.len()));
    says_nothing(&shown(without_end(first))) && only_waits(told)
}

/// 글에 든 '선행' 이 모두 번호나 '없음' 뿐인가.
fn only_waits(told: &[Letter]) -> bool {
    let closed = shown(told).matches('(').count() <= shown(told).matches(')').count();
    closed && starts(told, WAITS_FOR).all(|at| is_only_a_wait(skip(told, at + WAITS_FOR.chars().count())))
}

/// 끝의 괄호와 마침표를 뺀 글.
fn without_end(told: &[Letter]) -> &[Letter] {
    let last = told.iter().rposition(|one| !is_space(one) && !"().".contains(one.shown));
    take(told, last.map_or(0, |last| last + 1))
}

/// '선행: 없음', '선행 작업: 없음' 뿐인가. 뒤에 설명이 있으면 아니다. 기다리는 것이 있다는 말일 수 있고, 그것을 다 알아들을 수는 없다.
fn says_nothing(told: &str) -> bool {
    let is_name = |name: &str| WAITS_FOR_WHAT.contains(&name.split_whitespace().collect::<Vec<_>>().join(" ").as_str());
    let nothing = told
        .split_once(':')
        .filter(|(name, _)| is_name(name))
        .and_then(|(_, rest)| rest.trim().strip_prefix("없음"));
    // 작은 제목이면 끝에 쌍점이 붙고, `(선행: 없음)` 은 닫는 괄호만 남는다.
    nothing.is_some_and(|rest| {
        let rest = rest.trim();
        rest.strip_suffix(':')
            .unwrap_or(rest)
            .chars()
            .all(|c| c == ')' || c.is_whitespace())
    })
}

/// 기다리는 것을 이르는 말을 뺀 글. `(조건 3.2.1)` 의 '조건' 은 번호를 이르는 말이다.
fn without_names(text: &str) -> String {
    let names = WAITS_FOR_WHAT.iter().filter(|what| !what.is_empty());
    names.fold(text.to_owned(), |text, what| text.replace(what, " "))
}

/// `at` 의 '선행:' 이나 '. 선행' 다음에 문장이 끝나는가. 뒤에 '끝: …' 이 이어져도 비어 있는 것이다.
fn is_left_empty(letters: &[Letter], at: usize) -> bool {
    let told = shown(sentence(skip(letters, at + WAITS_FOR.chars().count())));
    let told = told.trim_end();
    let new_sentence = take(letters, at).iter().rfind(|one| !is_space(one)).and_then(plain) == Some('.');
    let name = told.strip_suffix(':').or(new_sentence.then_some(told));
    name.is_some_and(|name| WAITS_FOR_WHAT.contains(&name.trim()))
}

/// '선행: 결제 심사', '선행 조건: 승인', '선행 t1' 은 기다리는 것을 적은 것인데 번호로 읽을 수 없다. '선행 연구' 는 여느 말이다.
fn means_to_wait(told: &[Letter], all: &[Letter]) -> bool {
    let written = shown(sentence(told));
    let named = written.split_once(':').filter(|(name, _)| name.split_whitespace().count() < 2);
    named.is_some_and(|(_, rest)| !["", "없음", "-"].contains(&rest.trim())) || has_like_an_id(&written)
        // 날짜를 빼고도 번호만 남는가. 앞의 조건을 남겨 두어, 날짜를 잘못 알아보아도 더 막지는 않는다.
        || (is_only_numbers(told) && tells_more_than_dates(all))
}

/// '선행 3.2.1' 처럼 `T` 나 `X` 가 없는 번호만 적었는가. '선행 3.2(초안) 절 정리' 와 '선행 작업 (2)' 는 여느 말이다.
/// 번호 밖의 괄호는 설명이라 보지 않는다. 다음 문단이나 항목은 이어진 말이 아니다.
fn is_only_numbers(told: &[Letter]) -> bool {
    let told = trimmed(sentence(told));
    let paragraph = first_paragraph(told);
    let (mut outside, mut inside, mut depth) = (String::new(), String::new(), 0_u32);
    for c in shown(paragraph).chars() {
        match (c, depth) {
            ('(', _) => depth += 1,
            // `(선행 3.2.1)` 의 닫는 괄호.
            (')', 0) => break,
            (')', _) => depth -= 1,
            (_, 0) => outside.push(c),
            _ => inside.push(c),
        }
        if "()".contains(c) {
            outside.push(' ');
            inside.push(' ');
        }
    }
    let outside = outside.trim();
    let mut what = WAITS_FOR_WHAT.iter().filter(|what| !what.is_empty());
    let named = what.find_map(|what| outside.strip_prefix(what));
    let outside = numbers(named.unwrap_or(outside));
    if !outside.is_empty() {
        return outside.iter().all(|word| is_number(word));
    }
    let inside = numbers(&without_names(&inside));
    // '선행 작업 (2)' 는 둘째 작업의 이름일 수 있다. '선행 작업 (3.2.1)' 은 번호다.
    let told = named.is_none() || inside.len() > 1 || inside.iter().any(|word| word.contains('.'));
    told && !inside.is_empty() && inside.iter().all(|word| is_number(word))
}

/// 잇는 말과 부호를 뺀 낱말들.
fn numbers(text: &str) -> Vec<String> {
    let text = JOINING.iter().fold(text.to_owned(), |text, joins| text.replace(joins, " "));
    text.split(|c: char| c.is_whitespace() || ",·/&".contains(c))
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

/// 날짜만 붙인 이름이 아닌가. '선행 작업 (2026.12.31)' 과 '선행 작업 (2) (2026.12.31)' 은 이름이다.
/// 설명이 있으면 거기에 번호를 적었는지 다 알아볼 수 없으니, 날짜가 없는 글처럼 본다. 다음 항목의 글은 이 선행의 것이 아니다.
fn tells_more_than_dates(all: &[Letter]) -> bool {
    let told = first_paragraph(trimmed(all));
    let told = take(told, starts(told, UNTIL).next().unwrap_or(told.len()));
    // 뒤의 '선행 T1' 과 '선행: 없음' 은 따로 읽는다. 문단에 그 밖의 글이 있으면 거기서 걸러지지 않으니 모두 설명으로 본다.
    let next = starts(told, WAITS_FOR).next().filter(|_| only_waits(told));
    let text = shown(&with_dates_marked(take(told, next.unwrap_or(told.len()))));
    let text = text.trim();
    // `(선행 T1)` 의 여는 괄호.
    let text = if next.is_some() {
        text.strip_suffix('(').unwrap_or(text)
    } else {
        text
    };
    let named = WAITS_FOR_WHAT
        .iter()
        .filter(|what| !what.is_empty())
        .find_map(|what| text.strip_prefix(what));
    !is_only_dates(named.unwrap_or(text), named.is_some())
}

/// 다음 '선행' 이나 문단의 끝까지 번호나 '없음' 뿐인가.
fn is_only_a_wait(told: &[Letter]) -> bool {
    let told = take(told, starts(told, WAITS_FOR).next().unwrap_or(told.len()));
    let told = without_end(told);
    says_nothing(&shown(told)) || only_ids(told).is_some_and(|ids| !ids.is_empty())
}

/// 날짜 하나와, '(2)' 같은 차례 하나를 나타내는 글자. 글에는 나오지 않는다.
const DATE: char = '\0';
const ORDER: char = '\u{1}';

/// 이름 다음이 `2026.12.31`, `(2026.12.31/2027.01.01)`, `(2026.12.31), (2027.01.01)` 처럼 날짜뿐인가. 이름이 있으면 차례 `(2)` 가 하나 있어도 된다. 이 모양에 꼭 맞지 않으면 아니다.
fn is_only_dates(text: &str, named: bool) -> bool {
    // 작은 제목이면 끝에 쌍점이 붙어 있다.
    let text = text.trim().trim_end_matches([':', '.', ',', ' ']);
    // `(선행 작업 2026.12.31)` 의 닫는 괄호.
    let opened = text.matches('(').count();
    let text = text
        .strip_suffix(')')
        .filter(|_| text.matches(')').count() > opened)
        .unwrap_or(text);
    let mut left = String::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let order = rest
            .strip_prefix('(')
            .and_then(|inside| inside.split_once(')'))
            .filter(|(inside, _)| {
                let inside = inside.trim();
                (1..3).contains(&inside.len()) && inside.chars().all(|c| c.is_ascii_digit())
            });
        rest = order.map_or_else(|| skip_first(rest), |(_, after)| after);
        left.extend(Some(if order.is_some() { ORDER } else { c }).filter(|c| !c.is_whitespace()));
    }
    // 이어 적은 날짜와 괄호로 감싼 날짜를 하나로 줄인다.
    let one = DATE.to_string();
    let joined = [
        format!("{DATE}{DATE}"),
        format!("{DATE}/{DATE}"),
        format!("{DATE},{DATE}"),
        format!("({DATE})"),
    ];
    while let Some(found) = joined.iter().find(|joined| left.contains(joined.as_str())) {
        left = left.replace(found.as_str(), &one);
    }
    left.contains(DATE) && left.matches(ORDER).count() <= usize::from(named) && left.chars().all(|c| [DATE, ORDER, ','].contains(&c))
}

fn skip_first(text: &str) -> &str {
    let mut rest = text.chars();
    rest.next();
    rest.as_str()
}

/// 날짜를 `DATE` 하나와 빈칸으로 바꾼 글.
fn with_dates_marked(letters: &[Letter]) -> Vec<Letter> {
    let mut left = letters.to_vec();
    let mut at = 0;
    while at < letters.len() {
        let inside = at
            .checked_sub(1)
            .and_then(|before| letters.get(before))
            .is_some_and(|one| one.shown.is_alphanumeric() || one.shown == '.');
        let found = if inside { None } else { date_at(skip(letters, at)) };
        let Some(length) = found else {
            at += 1;
            continue;
        };
        left.iter_mut().skip(at).take(length).for_each(|one| one.shown = ' ');
        left.iter_mut().skip(at).take(1).for_each(|one| one.shown = DATE);
        at += length;
    }
    left
}

/// 날짜로 시작하면 그 길이. 연도보다 긴 수는 끝까지 읽지 않는다. '2026.12.31', '2026/12/31', '2026. 12. 31.', '26.12.31', '2026.12' 다. '3.2.1' 과 '1234.56.78' 은 번호다.
fn date_at(letters: &[Letter]) -> Option<usize> {
    let digits = |from: usize| -> String {
        skip(letters, from)
            .iter()
            .map(|one| one.shown)
            .take(5)
            .take_while(char::is_ascii_digit)
            .collect()
    };
    let at = |at: usize| letters.get(at).map(|one| one.shown);
    let within = |part: &str, most: u8| part.len() < 3 && part.parse::<u8>().is_ok_and(|n| (1..=most).contains(&n));
    let year = digits(0);
    let mark = at(year.len()).filter(|mark| "./".contains(*mark))?;
    // 다음 수와 그것이 끝나는 자리.
    let next = |from: usize| -> Option<(String, usize)> {
        let from = from + usize::from(at(from) == Some(mark));
        let from = from + skip(letters, from).iter().take_while(|one| one.shown == ' ' && !one.joins).count();
        let part = digits(from);
        let end = from + part.len();
        (!part.is_empty()).then_some((part, end))
    };
    let (month, after_month) = next(year.len())?;
    let day = next(after_month).filter(|_| at(after_month) == Some(mark));
    let whole_year = year.len() == 4 && (year.starts_with("19") || year.starts_with("20"));
    // '2026.02.30' 이나 '2026/12/32' 처럼 없는 날이면 날짜가 아니다.
    let is_a_day = |year: &str, day: &str| {
        let numbers = (year.parse().ok(), month.parse().ok(), day.parse().ok());
        matches!(numbers, (Some(year), Some(month), Some(day)) if Day::new(year, month, day).is_some())
    };
    // '2026/12/2027/01' 과 '2026/12/27.01.01' 은 날짜 둘이다. 뒤의 것이 날짜로 시작하는지만 보면 되니 짧게 자른다.
    let two = whole_year && mark == '/' && at(after_month) == Some('/') && date_at(take(skip(letters, after_month + 1), 14)).is_some();
    let end = match &day {
        _ if two => after_month,
        Some((day, end)) if whole_year && day.len() < 3 && is_a_day(&year, day) => *end,
        // 두 자리 연도는 '10.2.1' 이나 '01.02.03' 같은 번호와 헷갈리지 않게 '20.01.01' 부터 '39.12.31' 까지만 날짜로 본다.
        Some((day, end))
            if year.len() == 2
                && year.starts_with(['2', '3'])
                && month.len() == 2
                && day.len() == 2
                && is_a_day(&format!("20{year}"), day) =>
        {
            *end
        }
        None if whole_year => after_month,
        _ => return None,
    };
    let goes_on =
        at(end).is_some_and(|c| c.is_ascii_alphanumeric()) || (at(end) == Some('.') && at(end + 1).is_some_and(|c| c.is_ascii_digit()));
    // '2026. 12. 31.' 의 마지막 점. 문장의 끝으로 보면 뒤에 적은 번호를 놓친다.
    let end = end + usize::from(at(end) == Some('.'));
    (within(&month, 12) && !goes_on).then_some(end)
}

fn is_number(word: &str) -> bool {
    word.starts_with(char::is_numeric) && word.chars().all(|c| c.is_numeric() || c == '.')
}

/// 낱말의 처음에 `T1` 만이 아니라 `t1`, `X-02`, `T 1` 처럼 번호를 적으려던 것으로 보이는 글이 있는가.
fn has_like_an_id(text: &str) -> bool {
    text.char_indices().any(|(at, _)| {
        let (before, rest) = text.split_at(at);
        let number = rest
            .strip_prefix(['T', 't', 'X', 'x', 'Ｔ', 'ｔ', 'Ｘ', 'ｘ'])
            .map(|rest| rest.trim_start_matches(|c: char| "-_#‐‑‒–—−".contains(c) || c.is_whitespace()));
        !before.ends_with(|c: char| c.is_ascii_alphanumeric()) && number.is_some_and(|rest| rest.starts_with(char::is_numeric))
    })
}

/// 번호와 잇는 말만 있으면 그 번호들이다. 다른 말이 섞였으면 `None` 이다.
fn only_ids(mut letters: &[Letter]) -> Option<Vec<Id>> {
    let mut found = Vec::new();
    // '및' 다음에는 번호가 있어야 한다. 적다 만 것을 다 적은 것으로 보지 않는다.
    let mut goes_on = false;
    while let Some(first) = letters.first() {
        let length = if let Some((id, length)) = id_at(letters) {
            found.push(id);
            goes_on = false;
            length
        } else if let Some(word) = JOINING.into_iter().find(|word| begins(letters, word)) {
            goes_on |= word != "작업";
            word.chars().count()
        } else {
            let between = plain(first).is_some_and(|c| c.is_whitespace() || ":,·/&".contains(c));
            between.then_some(1)?
        };
        letters = skip(letters, length);
    }
    (!goes_on).then_some(found)
}

fn trimmed(letters: &[Letter]) -> &[Letter] {
    skip(letters, letters.iter().take_while(|one| is_space(one)).count())
}

/// 맨 앞의 `(남은 일: 서버 테스트)` 다음. 번호가 들었거나 닫지 않았으면 덧붙인 말이 아니다.
fn after_aside(letters: &[Letter]) -> Option<&[Letter]> {
    let inside = begins(letters, "(").then(|| skip(letters, 1))?;
    let length = inside.iter().position(|one| matches!(plain(one), Some('(' | ')')))?;
    let closed = inside.get(length).and_then(plain) == Some(')');
    // 코드로 적은 것은 번호가 아니라 인용이다.
    let told: String = take(inside, length).iter().map(|one| plain(one).unwrap_or('`')).collect();
    (closed && !has_like_an_id(&told)).then(|| skip(inside, length + 1))
}

/// 작업 한 줄에서 읽은 것.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Sentence {
    pub name: String,
    pub until: String,
    pub after: Vec<Id>,
}

impl Sentence {
    pub fn read(id: &Id, words: &Words) -> Result<Self, Refused> {
        let mut rest = words.0.clone();
        let mut after: Vec<Id> = Vec::new();
        let mut from = 0;
        loop {
            let next = starts(&rest, WAITS_FOR).find(|&at| at >= from);
            let Some(at) = next else { break };
            let told = skip(&rest, at + WAITS_FOR.chars().count());
            if is_left_empty(&rest, at) {
                return refuse!("{id} 에 적은 선행이 비어 있다. '선행 T1, X1' 처럼 번호를 그 자리에 적고, 기다리는 것이 없으면 뺀다");
            }
            if !is_a_wait(told) {
                from = at + 1;
                continue;
            }
            let Some((ids, length)) = clause(told) else {
                let written: String = sentence(told).iter().map(|one| one.shown).collect();
                return refuse!("{id} 의 선행을 읽지 못했다. '선행 T1, X1' 처럼 번호만 쉼표로 잇는다: 선행{written}");
            };
            for one in ids {
                if !after.contains(&one) {
                    after.push(one);
                }
            }
            let mut end = at + WAITS_FOR.chars().count() + length;
            // 괄호에 넣어 적었으면 괄호도 뺀다.
            let before = take(&rest, at).iter().rposition(|one| !one.shown.is_whitespace());
            let opened = before.filter(|&at| rest.get(at).and_then(plain) == Some('('));
            if let Some(close) = opened.and_then(|_| closing(&rest, end)) {
                rest.remove(close);
            }
            if begins(skip(&rest, end), ".") {
                end += 1;
            }
            from = opened.unwrap_or(at);
            rest.drain(from..end);
            if rest.get(from).is_some_and(breaks) {
                let kept = take(&rest, from).iter().rposition(|one| !is_space(one)).map_or(0, |last| last + 1);
                rest.drain(kept..from);
                from = kept;
            }
            // 붙여 적은 다음 말이 앞의 말과 한 낱말이 되지 않게 한다.
            let apart = |at: Option<usize>| at.and_then(|at| rest.get(at)).is_none_or(|one| one.shown.is_whitespace());
            if !apart(from.checked_sub(1)) && !apart(Some(from)) {
                rest.insert(from, Letter::new(' ', false));
            }
        }
        let until = starts(&rest, UNTIL).next();
        let name = shown_without(take(&rest, until.unwrap_or(rest.len())), &['.', '(']);
        if name.trim().is_empty() {
            return refuse!("{id} 의 이름이 없다");
        }
        let until = until.map_or_else(String::new, |at| shown_without(skip(&rest, at + UNTIL.chars().count()), &['.']));
        Ok(Self { name, until, after })
    }
}

/// `(선행 T1)` 이나 `(선행 T1 (남은 일: 서버))` 를 닫는 괄호의 자리.
fn closing(letters: &[Letter], from: usize) -> Option<usize> {
    let rest = trimmed(skip(letters, from));
    let rest = trimmed(after_aside(rest).unwrap_or(rest));
    begins(rest, ")").then(|| letters.len() - rest.len())
}

/// '선행' 다음의 번호들과 그 길이. 번호 뒤에는 괄호에 넣은 설명 하나만 올 수 있다. 다른 말을 넘기면 기다려야 할 것이 표에서 사라진다.
fn clause(told: &[Letter]) -> Option<(Vec<Id>, usize)> {
    let told = sentence(told);
    let length = told
        .iter()
        .position(|one| matches!(plain(one), Some('(' | ')')))
        .unwrap_or(told.len());
    let ids = only_ids(take(told, length)).filter(|ids| !ids.is_empty())?;
    let mut rest = skip(told, length);
    if begins(rest, "(") {
        rest = trimmed(after_aside(rest)?);
    }
    // `(선행 T1)` 의 닫는 괄호.
    if begins(rest, ")") {
        rest = skip(rest, 1);
    }
    trimmed(rest).is_empty().then_some((ids, length))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Words {
        let mut words = Words::default();
        for (n, part) in text.split('`').enumerate() {
            if n % 2 == 0 { words.push(part) } else { words.push_code(part) }
        }
        words
    }

    fn read(text: &str) -> Result<(String, String, String), Refused> {
        let read = Sentence::read(&Id::parse("T2").unwrap(), &words(text))?;
        let after: Vec<String> = read.after.iter().map(Id::to_string).collect();
        Ok((read.name, read.until, after.join(" ")))
    }

    #[test]
    fn a_line_is_a_name_an_end_and_what_it_waits_for() {
        for (text, name, until, after) in [
            ("쿠폰 계산. 끝: 합계가 바뀐다. 선행 T1, X1", "쿠폰 계산", "합계가 바뀐다", "T1 X1"),
            ("쿠폰 계산. 끝: 합계가 바뀐다.선행 T1", "쿠폰 계산", "합계가 바뀐다", "T1"),
            ("쿠폰 계산. 선행 T1 끝: 합계가 바뀐다", "쿠폰 계산", "합계가 바뀐다", "T1"),
            ("쿠폰 계산. 선행 T1. 끝: T3 이 쓴다", "쿠폰 계산", "T3 이 쓴다", "T1"),
            ("쿠폰 계산 (선행 T1, X1)", "쿠폰 계산", "", "T1 X1"),
            ("쿠폰 계산(선행 T1). 끝: 가", "쿠폰 계산", "가", "T1"),
            ("쿠폰 계산(선행 T1).선행 X1", "쿠폰 계산", "", "T1 X1"),
            ("쿠폰 계산(선행 T1).끝: 가", "쿠폰 계산", "가", "T1"),
            (
                "쿠폰 계산. 끝: 가. 선행 T1(남은 일: 서버)",
                "쿠폰 계산",
                "가. (남은 일: 서버)",
                "T1",
            ),
            ("쿠폰 계산. 선행: T1과 X1", "쿠폰 계산", "", "T1 X1"),
            ("쿠폰 계산. 선행 작업 T1 · X1 및 T1", "쿠폰 계산", "", "T1 X1"),
            ("쿠폰 계산. 선행 `T1`, `X1`", "쿠폰 계산", "", "T1 X1"),
            ("쿠폰 계산. 선행 작업: T1, 끝: 된다", "쿠폰 계산", "된다", "T1"),
            ("쿠폰 계산. 선행 T1 작업. 끝: 된다", "쿠폰 계산", "된다", "T1"),
            ("선행 작업 정리. 끝: 글이 있다", "선행 작업 정리", "글이 있다", ""),
            ("쿠폰 계산. 선행 T1. 선행 X1", "쿠폰 계산", "", "T1 X1"),
            (
                "쿠폰 계산. 선행 T1 (v2x3 과 `a`1, `t1` 표)",
                "쿠폰 계산. (v2x3 과 a1, t1 표)",
                "",
                "T1",
            ),
            ("선행 연구 정리. 끝: 글이 있다", "선행 연구 정리", "글이 있다", ""),
            ("선행 연구 정리 방법: 표. 끝: 가", "선행 연구 정리 방법: 표", "가", ""),
            ("우선행 T1 버스", "우선행 T1 버스", "", ""),
            (
                "쿠폰 계산. 끝: 된다. 선행 T1 (남은 일: 서버)",
                "쿠폰 계산",
                "된다. (남은 일: 서버)",
                "T1",
            ),
            ("`선행 T9` 막기. 끝: `선행 T9` 를 막는다", "선행 T9 막기", "선행 T9 를 막는다", ""),
            ("`끝: ` 을 읽기. 끝: `끝: 가` 를 읽는다", "끝:  을 읽기", "끝: 가 를 읽는다", ""),
            ("쿠폰 계산. 끝:된다", "쿠폰 계산", "된다", ""),
            ("빌드. 끝: `docker build .`. 선행 T1", "빌드", "docker build .", "T1"),
            ("`foo(` (선행 T1). 끝: `.`", "foo(", ".", "T1"),
            (
                "쿠폰 계산. 선행: T1 (남은 일: API v1.2 점검. 배포)",
                "쿠폰 계산. (남은 일: API v1.2 점검. 배포)",
                "",
                "T1",
            ),
            ("선행 개발 (선행 T1). 끝: 가", "선행 개발", "가", "T1"),
            ("선행 작업 (2026.12.31) (선행 T1). 끝: 가", "선행 작업 (2026.12.31)", "가", "T1"),
            ("쿠폰 계산(선행 T1 (기획 승인)). 끝: 가", "쿠폰 계산 (기획 승인)", "가", "T1"),
            ("쿠폰 계산 (선행 T1, X1(심사) ). 끝: 가", "쿠폰 계산 (심사)", "가", "T1 X1"),
            (
                "쿠폰 계산. 선행 T1 (남은 일: 선행 연구)",
                "쿠폰 계산. (남은 일: 선행 연구)",
                "",
                "T1",
            ),
            ("쿠폰 계산. 끝: `가 `와 `가`", "쿠폰 계산", "가 와 가", ""),
            ("쿠폰 계산. 끝: 된다. 선행: 없음", "쿠폰 계산", "된다. 선행: 없음", ""),
            ("선행 2027 연구. 끝: 글이 있다", "선행 2027 연구", "글이 있다", ""),
            ("선행 3.2 절 정리. 끝: 글이 있다", "선행 3.2 절 정리", "글이 있다", ""),
            ("선행 3.2(초안) 절 정리", "선행 3.2(초안) 절 정리", "", ""),
            ("선행 3.2 (구버전) 문서 정리", "선행 3.2 (구버전) 문서 정리", "", ""),
            ("선행 작업 (2). 끝: 가", "선행 작업 (2)", "가", ""),
            ("선행 작업 (1차) 정리", "선행 작업 (1차) 정리", "", ""),
            ("선행 3.2 결과 정리", "선행 3.2 결과 정리", "", ""),
            ("선행 v1.2 연구", "선행 v1.2 연구", "", ""),
            ("표 정리. 끝: `선행 3.2.1` 을 본다", "표 정리", "선행 3.2.1 을 본다", ""),
        ] {
            assert_eq!(Ok((name.to_owned(), until.to_owned(), after.to_owned())), read(text), "{text}");
        }
    }

    #[test]
    fn a_wait_that_cannot_be_read_whole_is_refused() {
        for told in [
            "선행 T1 다음에 X1",
            "선행 T1(결제), X1(심사)",
            "(선행 T1), X1",
            "(선행 T1) 및 X1",
            "(선행 T1) 그리고 X1",
            "선행 (T1, X1)",
            "선행 작업(T1)",
            "선행 T1 (결제), X1 (심사)",
            "선행 T1 (결제), 심사",
            "선행 T1 (X1 도)",
            "선행 T1 (결제) 와 X1",
            "선행 T1 (결제",
            "선행 `주문` 과 T1",
            "선행: t1",
            "선행 T-1",
            "선행 T‑1",
            "선행 T–1",
            "선행 X — 2",
            "선행 T−1",
            "선행 작업 X-02",
            "선행 `x 2`",
            "선행: 결제 심사",
            "선행 T1.2, T9",
            "선행 작업: t1",
            "선행 작업 : X-02",
            "선행 작업:결제 심사",
            "선행 T1 (구현) 및 X-02",
            "선행 T1 (구현) 다음 t2",
            "선행 T1 및",
            "선행 T1 그리고",
            "선행 T1 과 작업",
            "선행 T1 (구현) 및 고객 승인",
            "선행 T1 (구현) 고객 승인",
            "(선행 T1) 및 고객 승인",
            "선행 T1 (X-02)",
            "선행 (t1)",
            "선행 조건: 고객 승인",
            "선행 조건 t1",
            "선행 T１",
            "선행 Ｔ1",
            "선행 T\t1",
            "선행 T1(X1 도)",
            "선행 T1, 선행 X1",
            "선행 3.2.1",
            "선행 3.2.1, 3.2.2",
            "선행 3.2.1과 3.2.2",
            "선행 3.2.1 및 3.2.2",
            "선행 작업 3.2.1",
            "선행 조건 3.2.1",
            "선행 3.2.1 (남은 일: 서버)",
            "(선행 3.2.1)",
            "선행 3",
            "선행 1과2",
            "선행 1및2",
            "선행 1그리고2",
            "선행 (3.2.1)",
            "선행 (1), (2)",
            "선행 (조건 3.2.1)",
            "선행 (할 일 2)",
            "선행 작업 (1), (2)",
            "선행 작업 (1) 및 (2)",
            "선행 작업 (3.2.1)",
            "선행 작업 (1234.56.78)",
            "선행: 없음 (신규) 및 T99",
            "선행: 없음 (신규 프로젝트)",
            "선행 작업 2026.12.31 (서버 이전)",
            "선행 작업 2026. 12. 31. No. T99 완료 후 시작",
            "선행 작업 2026.12.31 (단, (99)번 작업 완료 후 시작)",
            "선행 작업 2026.13.31",
            "선행 작업 (2026.12.31, 99)",
            "선행 작업 (2026/12/31/99)",
            "선행 작업 2026.12.31 99",
            "선행 작업 (99 2026.12.31)",
            "선행 작업 ((99) 2026.12.31)",
            "선행 작업 (2026/12/2027)",
            "(선행: 없음). 단, T2 완료 후 시작",
            "(선행: 없음) 선행 작업 3.2.1 완료 후 시작",
            "선행 작업 (2026.12.31) (선행 T2. 단, T3 완료 후 시작)",
            "선행 작업 (2026.12.31). 선행 T2. T3",
            "선행 작업 (2026.12.31). 선행: 없음. 작업 3.2.1 완료 후 시작",
            "선행 작업 (2026.12.31) (선행 T2. 끝: 작업 3.2.1 완료 후 착수)",
            "선행 작업 (2026.12.31) (선행 작업 3.2.1 완료 후 시작) 선행 T2",
            "선행 작업 (2026.12.31) 선행 T2 (선행 작업 3.2.1 완료 후 시작)",
            "선행 작업 (1), (2), (2026.12.31), 3",
            "선행 (2) (2026.12.31)",
            "선행 작업 2026.12.31 (끝: 작업 3.2.1 완료 후 착수)",
            "선행 작업 (40.01.01)",
            "선행 작업 (19.12.31)",
            "선행 작업 (2026.02.29)",
            "선행 작업 (2026/12/32)",
            "선행 작업 (01.02.28), (01.02.27)",
            "선행 작업 2026.12.31 (조건: 3.2.1, 3.2.2)",
            "선행 작업 2026.12.31 (3.2.1~3.2.5)",
            "선행 작업 2026.12.31 (선행 작업 2 완료 후 시작)",
            "선행 작업 2026.12.31. 작업 2 완료 후 시작",
            "선행: 없음 (단, 작업 3.2.1을 기다림)",
            "선행: 없음 (필수 작업:3.2.1)",
            "선행: 없음 (단, 작업 1 및 2를 기다림)",
            "선행: 없음 (필수 작업: 1, 2)",
            "선행: 없음 (3.2.1 대기)",
            "선행: 없음 (단, 서버 작업이 끝날 때까지 기다림)",
            "선행: 없음 (단, WBS3.2.1 완료 후 시작)",
            "선행: 없음 (WBS3.2.1)",
            "선행: 없음 (2 일정)",
            "선행: 없음 (단, WBS 3.2.1 일은 필수)",
            "선행: 없음 (단, 서버 승인 전 착수 금지)",
            "선행 작업 2026.12.31 (99번 작업 완료 후 시작)",
            "선행 작업 2026.12.31 (단, 작업 3.2.1을 기다림)",
            "선행: 없음 (단, 2번 작업 완료 후 시작)",
            "선행: 없음 (1.5일 걸리는 작업 2 다음)",
            "선행: 없음 (1 및 2를 기다림)",
            "선행 T99: 없음",
            "선행 작업(3.2.1), (3.2.2)",
            "(선행 3.2.1) 및 고객 승인",
            "선행 1, 2",
        ] {
            let refused = read(&format!("쿠폰 계산. 끝: 된다. {told}"));
            assert!(
                refused.as_ref().is_err_and(|why| why.0.contains("T2 의 선행을 읽지 못했다")),
                "{told}: {refused:?}"
            );
        }
        assert!(read("끝: 된다").unwrap_err().0.contains("T2 의 이름이 없다"));
        assert!(read(" . 선행 T1").unwrap_err().0.contains("이름이 없다"));
    }

    #[test]
    fn code_blocks_stay_where_they_were_written() {
        // `|` 사이는 코드 블록이다.
        let read = |text: &str| {
            let mut all = Words::default();
            for (n, part) in text.split('|').enumerate() {
                if n % 2 == 0 {
                    all.join(&words(part));
                } else {
                    all.push_block(part);
                }
            }
            let read = Sentence::read(&Id::parse("T2").unwrap(), &all).unwrap();
            let after: Vec<String> = read.after.iter().map(Id::to_string).collect();
            (read.name, read.until, after.join(" "))
        };
        for (text, until, after) in [
            ("가. 끝: 부른다|a|되면 취소한다|b|선행 T1", "부른다\na\n되면 취소한다\nb", "T1"),
            ("가. 끝: 부른다. 선행 T1|a|로그가 남는다", "부른다.\na\n로그가 남는다", "T1"),
            ("가. 끝:|  a\n  b||T3|", "  a\n  b\nT3", ""),
            ("가. 끝: 나.   선행 T1|abc|", "나.\nabc", "T1"),
            ("가. 끝: 나. 선행 T1,|T3|", "나.\nT3", "T1"),
        ] {
            assert_eq!(("가".to_owned(), until.to_owned(), after.to_owned()), read(text), "{text}");
        }
    }

    #[test]
    fn a_number_is_a_letter_and_digits() {
        assert_eq!(
            [Some(false), Some(true)],
            ["T1", "X12"].map(|text| Id::parse(text).map(|id| id.waits()))
        );
        for text in ["", "T", "t1", "T1a", "가1", "TT1"] {
            assert_eq!(None, Id::parse(text), "{text}");
        }
    }
}
