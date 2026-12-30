#!/usr/bin/env python3
"""할 일 목록(tasks.md)을 엑셀 WBS 로 만든다. 새로 설치할 것이 없게 표준 라이브러리만 쓴다.

    python3 xlsx.py <specs/이름/tasks.md> <만들 파일.xlsx> [일정.json]

작업은 tasks.md 에서만 읽는다. 날짜와 산출물처럼 거기 없는 것은 일정 파일에 적는다. 일정 파일의 모양은 ../references/xlsx.md 에 있다.
"""

import datetime
import json
import os
import re
import sys
import zipfile
from decimal import ROUND_HALF_UP, Decimal
from xml.sax.saxutils import escape, quoteattr

WEEKDAYS = "월화수목금토일"
STATES = ["대기", "진행", "검토", "완료", "보류", "확인 필요"]
WAIT = "외부 대기"
# 인용한 "선행"을 잠시 바꿔 두는 글자.
QUOTED = "\ue000"
# 이보다 길면 일정표의 한 칸을 한 주로 한다.
MOST_DAYS = 92
# 늦게 끝난 것도 보이게 마지막 예정일 뒤에 더 두는 칸.
MORE_DAYS, MORE_WEEKS = 14, 4
NAVY, GRAY, OFF = "1F3A5F", "8A8A8A", "E3E3E3"
# 만드는 동안 자정이 지나도 한 날짜로 센다.
TODAY = datetime.date.today()
# 엑셀이 받는 줄의 높이.
TALLEST = 409
BARS = [
    ("계획", "BCCBE0"),
    ("진행 중 (상태 '진행')", "4A86C8"),
    ("완료 (실제 완료일 입력)", "4F9D69"),
    ("밀림 (예정일이 지났는데 끝나지 않음)", "D9534F"),
    ("예정일을 넘겨 일한 기간", "F0AD4E"),
    ("외부 대기", "A48BC4"),
]


def stop(why):
    sys.exit("wbs: " + why)


# ---- 읽기


def read_tasks(path):
    """tasks.md 의 제목, 조건, 묶음과 작업, 범위 밖. 읽지 못한 작업이 있으면 멈춘다. 말없이 빠지면 표가 계획과 달라진다."""
    with open(path, encoding="utf-8") as file:
        lines = clean(file.read()).splitlines()
    plan = {"title": "", "notes": [], "groups": [], "out": []}
    section, last, fence, hidden, apart = None, None, "", False, True
    # 지금 읽는 목록의 글이 시작하는 칸. 목록 밖이면 0 이다. fenced_in 은 코드를 연 목록의 것이다.
    inside, fenced_in, read = 0, 0, 0
    for number, line in enumerate(lines, 1):
        if number <= read:
            continue  # 여러 줄로 쓴 제목의 나머지다.
        wide = line.expandtabs(4)
        indent = len(wide) - len(wide.lstrip())
        if fence and line.strip() and indent < fenced_in:
            fence, apart = "", True  # 목록이 끝나면 그 안에서 연 코드도 끝난다.
        if not fence and not hidden and line.strip():
            if apart and indent >= inside + 4:
                continue  # 들여 쓴 코드다. 체크박스가 있어도 예제다.
            item = re.match(r"(?:[-*+]|[0-9]+[.)])\s+", wide.strip())
            if item:
                inside = indent + len(item[0])
            elif not indent and (apart or re.match(r"#{1,6}\s|`{3}|~{3}|>", line)):
                # 제목이나 펜스는 빈 줄 없이도 목록을 끝낸다.
                inside = 0
        # <!-- 주석 --> 은 보이지 않는 글이다. 여러 줄이면 --> 까지다.
        if hidden:
            hidden = "-->" not in line
            continue
        if not fence:
            line = re.sub(r"(?<!`)<!--.*?-->", "", line)
            hidden = line.lstrip().startswith("<!--")
            if hidden:
                continue
            # 밑줄을 그은 제목. 목록이나 표의 아래에 그은 것은 가르는 줄이다.
            words = lambda text: re.match(r"\*\*|[^\s#>|`~*+-]", text.strip()) and not re.match(r"[0-9]+[.)]\s|<!--", text.strip())
            ends = number
            while apart and indent < 4 and words(line) and ends < len(lines) and words(lines[ends]) and not re.fullmatch(r" {0,3}=+\s*", lines[ends]):
                ends += 1
            under = re.fullmatch(r" {0,3}(-+|=+)\s*", lines[ends]) if ends < len(lines) else None
            if under and apart and indent < 4 and words(line):
                line = ("# " if "=" in under[1] else "## ") + " ".join(one.strip() for one in lines[number - 1 : ends])
                read = ends
            elif re.fullmatch(r" {0,3}(-+|=+|([-*_]\s*){3,})\s*", line):
                last, apart, inside = None, True, inside if indent else 0
                continue
            line = re.sub(r"^( {0,3}##?\s.*?)\s+#+\s*$", r"\1", line)
        text = line.strip()
        fenced, heading = re.match(r"`{3,}(?=[^`]*$)|~{3,}", text), re.match(r" {0,3}(##?)\s+(.+)", line)
        if fence:
            # 연 것과 같은 글자로, 그만큼 길게 적어야 닫힌다.
            fence = "" if text.startswith(fence) and not text.strip(fence[0]) else fence
        elif fenced:
            fence, last = fenced[0], last if line[:1].isspace() else None
            fenced_in = inside if indent >= inside else 0
        elif heading and heading[1] == "#" and section is None:
            plan["title"] = plan["title"] or plain(heading[2])
        elif heading:
            # 묶음 뒤에 나온 # 제목도 앞의 묶음(범위 밖)을 끝낸다.
            section, last = {"name": plain(heading[2]), "tasks": []}, None
            plan["groups"].append(section)
        elif section and re.fullmatch(r"([0-9]+[.)] *)?범위 밖 *([(:,–—-].*)?", section["name"]) and text:
            # 하지 않기로 하고 옮긴 작업(`- [ ] T2 화면`)도 여기서는 작업이 아니다.
            plan["out"].append(plain(re.sub(r"^[-*+]\s+(\[[ xX]\]\s+)?", "", text)))
        elif re.match(r"([-*+]|[0-9]+[.)])\s+\[\s*[xX]?\s*\](?!\()", text):
            found = re.fullmatch(r"(?:[-*+]|[0-9]+[.)])\s+\[([ xX])\]\s+\**([TX][0-9]+)\**[.:]?\s+(.+)", text)
            if not found or section is None:
                stop(f"{path} 의 {number}번째 줄을 작업으로 읽지 못했다. '- [ ] T1 이름. 끝: 조건. 선행 T2' 처럼 적는다: {text}")
            last = {"id": found[2], "done": found[1] != " ", "text": found[3]}
            section["tasks"].append(last)
        elif not text:
            apart = True
            continue
        elif re.match(r" {0,3}#{3,6}\s", line) and indent < max(inside, 1):
            last, words = None, plain(re.sub(r"^#+\s+|\s+#+$", "", text))
            if section:
                plan["notes"].append(f"{section['name']}: {words}")
        elif last is not None and (line[:1].isspace() or not (apart or re.match(r"[-*+>|]|[0-9]+[.)]\s", text))):
            # Markdown 처럼, 들여 쓴 줄과 바로 이어진 줄은 그 작업의 글이다.
            last["text"] += " " + re.sub(r"^[-*+] ", "", text)
        elif section is None:
            plan["notes"].append(plain(text))
        else:
            last, words = None, plain(re.sub(r"^[-*+] ", "", text))
            plan["notes"].append(f"{section['name']}: {words}")
        apart = bool(re.match(r" {0,3}#{1,6}\s", line)) and not fence
    if (fence and not fenced_in) or hidden:
        stop(f"{path} 에 닫지 않은 {fence or '<!--'} 가 있다. 그 뒤의 작업을 읽지 못한다")
    plan["groups"] = [group for group in plan["groups"] if group["tasks"]]
    tasks = [task for group in plan["groups"] for task in group["tasks"]]
    if not tasks:
        stop(f"{path} 에 작업이 없다")
    known = [task["id"] for task in tasks]
    for group in plan["groups"]:
        # 다른 시트가 번호로 작업을 찾을 때 제목의 줄이 먼저 나온다.
        if group["name"].upper() in known:
            stop(f"묶음의 제목이 작업 번호와 같다: {group['name']}")
    for task in tasks:
        if known.count(task["id"]) > 1:
            stop(f"{task['id']} 가 두 번 나온다")
        split_task(task)
        for before in task["after"]:
            if before not in known:
                stop(f"{task['id']} 의 선행 {before} 가 목록에 없다")
    no_circle({task["id"]: task["after"] for task in tasks})
    return plan


def plain(text):
    """꾸미는 표시를 뺀 글. `src/**/*.py` 처럼 코드로 적은 글 안의 것은 꾸밈이 아니다."""
    codes = []

    def keep(found):
        codes.append(found[2].strip())
        return f"\0{len(codes) - 1}\0"

    text = re.sub(r"(?<!`)(`+)(?!`)(.+?)(?<!`)\1(?!`)", keep, text)
    text = re.sub(r"\*\*(?=\S)(.+?)(?<=\S)\*\*", r"\1", text)
    # `**T1 쿠폰** 계산` 은 번호를 떼면 닫는 표시만 남는다.
    text = re.sub(r"(?<=[\w)\0])\*\*(?=[\s.,:]|$)", "", text)
    return re.sub(r"\0([0-9]+)\0", lambda found: codes[int(found[1])], text).strip()


def split_task(task):
    """'쿠폰 계산. 끝: 테스트가 통과한다. 선행 T1' 을 나눈다."""
    # `선행 T9` 처럼 코드로 적은 글은 인용한 것이다.
    quoted = re.sub(r"(?<!`)(`+)(?!`)(.+?)(?<!`)\1(?!`)", lambda code: code[0].replace("선행", QUOTED), task.pop("text"))
    text, found = plain(quoted), []
    before = r"(?:\(\s*|(?<![가-힣A-Za-z0-9_]))선행((?:(?!끝: )[^.()])*[TX][0-9]+(?:(?!끝: )[^.()])*)\)?\.?"
    for named in re.finditer(before, text):
        found += re.findall(r"[TX][0-9]+", named[1])
        # 일부만 읽으면 먼저 끝나야 할 것이 표에서 사라진다.
        # `선행 T1 (남은 일: 서버 테스트)` 처럼 띄어 쓴 괄호는 덧붙인 말이다. 번호가 들었거나 더 이어지면 선행의 것이다.
        rest = text[named.end():]
        if named[0][-1].isspace():
            rest = re.sub(r"^\((?![^()]*[TX][0-9])[^()]*\)(?!\s*(?:[,·/&와과]|및|그리고))", "", rest)
        more = re.match(r"\s*[(,]", rest) and not named[0].endswith(".")
        if more or re.sub(r"[TX][0-9]+|작업|그리고|및|[와과:,·/&\s]", "", named[1]):
            stop(f"{task['id']} 의 선행을 읽지 못했다. '선행 T1, X1' 처럼 번호만 쉼표로 잇는다: 선행{named[1]}")
    text = re.sub(before, "", text).strip()
    missed = re.search(r"(?:\(\s*|(?<![가-힣A-Za-z0-9_]))선행(?:(?!끝: )[^.])*?[TX][0-9]+[^.]*", text)
    if missed:
        stop(f"{task['id']} 의 선행을 읽지 못했다. '선행 T1, X1' 처럼 번호만 쉼표로 잇는다: {missed[0]}")
    name, _, until = text.partition("끝: ")
    task["name"] = name.replace(QUOTED, "선행").strip().rstrip(" .(") or stop(f"{task['id']} 의 이름이 없다")
    task["until"], task["after"] = until.replace(QUOTED, "선행").strip().rstrip(" ."), list(dict.fromkeys(found))


def no_circle(after):
    """선행이 돌고 돌면 아무것도 시작하지 못한다."""
    left = dict(after)
    while left:
        ready = [name for name, before in left.items() if not any(other in left for other in before)]
        if not ready:
            stop("선행이 서로를 기다린다: " + ", ".join(left))
        for name in ready:
            del left[name]


def only(given, allowed, where):
    if not isinstance(given, dict):
        stop(f"일정의 {where} 는 {{ }} 로 적는다")
    for key in given:
        if key not in allowed:
            stop(f"일정의 {where} 에 모르는 이름이 있다: {key}. 쓸 수 있는 것은 {', '.join(allowed)}")


def shaped(given, key, kind):
    value = given.get(key, kind())
    if not isinstance(value, kind) or (kind is list and key in ("requirements", "risks") and not all(isinstance(one, dict) for one in value)):
        stop(f"일정의 {key} 의 모양이 틀렸다. xlsx.md 의 예를 본다")
    return value


def once(pairs):
    """같은 이름을 두 번 적으면 json 은 앞의 것을 말없이 버린다."""
    names = [name for name, _ in pairs]
    for name, value in pairs:
        if value is None:
            stop(f"일정의 {name} 가 null 이다. 모르는 것은 적지 않는다")
    for name in names:
        if names.count(name) > 1:
            stop(f"일정에 {name} 가 한곳에 두 번 나온다. 하나로 합친다")
    return dict(pairs)


def items(text):
    return [one for one in re.split(r"[,\s]+", text) if one]


def requirements(text, named):
    """'PAY-01, 로그인 정책' 을 나눈다. 빈칸은 이름의 것일 수 있어, 모두 번호일 때만 나눈다."""
    if text in named:
        return [text]
    found = []
    for part in filter(None, (one.strip() for one in text.split(","))):
        numbered = all(re.fullmatch(r"[A-Za-z][\w.]*-?[0-9]+", one) for one in part.split())
        found += part.split() if part not in named and numbered else [part]
    return found


def day(text, where):
    try:
        when = datetime.datetime.strptime(text, "%Y-%m-%d").date()
        if not 2000 <= when.year <= 2100:
            raise ValueError
        return when
    except (TypeError, ValueError):
        stop(f"{where} 를 날짜로 읽지 못했다. 2000년부터 2100년까지의 날을 2026-01-31 처럼 적는다: {text}")


def read_schedule(path, plan):
    """일정 파일을 작업에 더하고, 앞뒤가 맞지 않으면 멈춘다."""
    given = {}
    if path:
        with open(path, encoding="utf-8") as file:
            try:
                given = json.load(file, object_pairs_hook=once)
            except ValueError as why:
                stop(f"{path} 를 JSON 으로 읽지 못했다: {why}")
    only(given, ["info", "off", "milestones", "tasks", "requirements", "risks"], "맨 위")
    tasks = {task["id"]: task for group in plan["groups"] for task in group["tasks"]}
    off = shaped(given, "off", dict)
    only(off, ["weekdays", "dates"], "off")
    weekdays = shaped(off, "weekdays", list) if "weekdays" in off else ["토", "일"]
    if any(name not in list(WEEKDAYS) for name in weekdays) or len(set(weekdays)) == 7:
        stop("off 의 weekdays 는 월, 화, 수, 목, 금, 토, 일 가운데 쉬는 요일이다")
    dates = {day(text, "off 의 dates") for text in shaped(off, "dates", list)}
    plan["off"] = lambda when: WEEKDAYS[when.weekday()] in weekdays or when in dates
    plan["milestones"] = {}
    for text, name in shaped(given, "milestones", dict).items():
        when = day(text, "milestones")
        if when in plan["milestones"]:
            stop(f"milestones 에 {when} 이 두 번 나온다. 하나로 합친다")
        plan["milestones"][when] = name
    for key, more in shaped(given, "tasks", dict).items():
        if key not in tasks:
            stop(f"일정의 {key} 가 할 일 목록에 없다")
        only(more, ["start", "end", "done", "days", "status", "output", "owner", "requirement", "impact", "response"], key)
        if "done" in more and not tasks[key]["done"]:
            stop(f"{key} 는 일정에 완료일이 있는데 할 일 목록에서는 끝나지 않았다")
        tasks[key]["given"] = more
    for task in tasks.values():
        add_schedule(task, task.pop("given", {}), plan)
    plan["dated"] = any(task["end"] for task in tasks.values())
    if not plan["dated"] and (plan["milestones"] or any(task["finished"] for task in tasks.values())):
        stop("완료일(done)이나 milestones 를 적으려면 T 작업 모두에 시작(start)과 끝(end)도 적는다")
    for task in tasks.values():
        if not plan["dated"]:
            continue
        if not task["end"] and not task["waits"]:
            stop(f"{task['id']} 에 날짜가 없다. 날짜를 적으려면 모든 작업에 적는다")
        if task["done"] and not task["finished"]:
            stop(f"{task['id']} 는 끝난 작업이다. 진척을 셀 수 있게 일정에 완료일(done)을 적는다")
        # 날짜를 모르는 X 를 사이에 두어도 그 앞의 것보다 먼저 시작하지 못한다.
        waiting, seen = list(task["after"]), set()
        while waiting:
            name = waiting.pop(0)
            if name in seen:
                continue
            seen.add(name)
            waiting += tasks[name]["after"]
            before = tasks[name]["end"]
            if before and task["start"] and task["start"] < before:
                stop(f"{task['id']} 가 선행 {name} 이 끝나기 전({before})에 시작한다")
    # 정하지 않은 공수를 1일로 보이지 않는다.
    # X 만 있으면 나눌 공수도 없다.
    plan["effort"] = plan["dated"] or any(task["effort"] for task in tasks.values() if not task["waits"])
    if plan["effort"] and not plan["dated"]:
        for task in tasks.values():
            task["days"] = task["days"] if task["effort"] else None
    whole = sum(task["days"] or 0 for task in tasks.values() if not task["waits"])
    for task in tasks.values():
        task["share"] = None if task["waits"] else (task["days"] or 0) * 100 / whole
    plan["info"] = [(str(name), str(text)) for name, text in shaped(given, "info", dict).items()]
    plan["requirements"] = shaped(given, "requirements", list)
    plan["risks"] = shaped(given, "risks", list)
    for one in plan["requirements"]:
        one["item"] = str(one.get("item", "")).strip()
        if not one["item"]:
            stop(f"요구사항에 이름(item)이 없다. 작업과 이을 수 있게 PAY-01 처럼 적는다: {one.get('text', '')}")
    named = {str(one["item"]) for one in plan["requirements"]}
    wanted = {name: requirements(task["requirement"], named) for name, task in tasks.items()}
    # 작업에만 적은 요구사항도 표에서 빠지지 않는다.
    plan["requirements"] += [{"item": item} for item in dict.fromkeys(one for some in wanted.values() for one in some) if item not in named]
    for one in plan["requirements"]:
        only(one, ["source", "item", "text", "tasks", "note"], "requirements")
        item = str(one["item"])
        for name in shaped(one, "tasks", list):
            if not isinstance(name, str) or name not in tasks:
                stop(f"요구사항 '{item}' 에 대응하는 {name} 가 할 일 목록에 없다")
        # 작업과 요구사항 어느 쪽에 적었든 두 시트가 같게 보인다.
        for name, task in tasks.items():
            known = item in wanted[name]
            if name in one.get("tasks", []) and not known:
                task["requirement"] = ", ".join(filter(None, (task["requirement"], item)))
            elif known and name not in one.get("tasks", []):
                one["tasks"] = one.get("tasks", []) + [name]
    for one in plan["risks"]:
        only(one, ["id", "text", "impact", "response", "checked", "status"], "risks")


def add_schedule(task, more, plan):
    name = task["id"]
    task["waits"] = name.startswith("X")
    start, end = more.get("start"), more.get("end")
    if (start is None) != (end is None):
        stop(f"{name} 에는 시작(start)과 끝(end)을 함께 적는다")
    task["start"], task["end"] = (day(start, name), day(end, name)) if start is not None else (None, None)
    if start and task["start"] > task["end"]:
        stop(f"{name} 가 시작하기 전에 끝난다")
    for when in filter(None, (task["start"], task["end"])):
        if plan["off"](when):
            stop(f"{name} 의 {when}({WEEKDAYS[when.weekday()]})은 쉬는 날이다. 일하는 날이면 off 를 고친다")
    task["finished"] = day(more["done"], name) if "done" in more else None
    if task["finished"] and task["finished"] > TODAY:
        stop(f"{name} 의 완료일이 오늘보다 뒤다")
    worked = sum(not plan["off"](when) for when in days_between(task["start"], task["end"])) if start else 1
    task["days"], task["effort"] = more.get("days", worked), "days" in more
    if isinstance(task["days"], bool) or not isinstance(task["days"], (int, float)) or not 0 < task["days"] < 10000:
        stop(f"{name} 의 공수(days)는 0보다 큰 수다")
    # 하는 동안 적어 둔 "진행"이 남아 있어도 끝난 것은 [x] 가 정한다.
    status = "완료" if task["done"] else more.get("status", "대기")
    if status not in STATES or (status == "완료") != task["done"]:
        stop(f"{name} 의 상태 '{status}' 를 쓸 수 없다. 할 일 목록에 [x] 인 것만 완료이고, 나머지는 {', '.join(s for s in STATES if s != '완료')} 다")
    task["status"] = status
    for key in ("output", "owner", "requirement", "impact", "response"):
        task[key] = str(more.get(key, "")).strip()
    # 두 가지는 외부대기_위험 시트에만 나온다. 받아 놓고 버리지 않는다.
    if not task["waits"] and (task["impact"] or task["response"]):
        stop(f"{name} 의 impact 와 response 는 표에 나올 곳이 없다. X 작업에 적거나 risks 에 적는다")


def days_between(first, last):
    return [first + datetime.timedelta(days=n) for n in range((last - first).days + 1)]


# ---- 엑셀 쓰기


# 그래프가 그리지 않는 칸. 사람이 적은 "#N/A" 라는 글과 다르다.
NOTHING = object()


class F(str):
    """수식. 열기 전에도 값이 보이게 지금 계산한 값을 함께 적는다."""

    def __new__(cls, formula, value):
        made = super().__new__(cls, formula)
        made.value = value
        return made


def serial(when):
    return (when - datetime.date(1899, 12, 30)).days


def column(number):
    name = ""
    while number:
        number, rest = divmod(number - 1, 26)
        name = chr(65 + rest) + name
    return name


def clean(text):
    # XML 에 적을 수 없는 글자가 하나라도 있으면 엑셀이 파일을 열지 못한다.
    return re.sub("[^\t\n\r\x20-\ud7ff\ue000-\ufffd\U00010000-\U0010ffff]", "", str(text))


class Styles:
    def __init__(self):
        self.fonts, self.fills, self.formats, self.cells, self.changed = [], ['<fill><patternFill patternType="none"/></fill>', '<fill><patternFill patternType="gray125"/></fill>'], [], [], []
        self.cell()

    @staticmethod
    def place(listed, one):
        if one not in listed:
            listed.append(one)
        return listed.index(one)

    def cell(self, bold=False, color="222222", size=10, fill=None, form=None, middle=False, border=False, wrap=True):
        font = f'<font>{"<b/>" if bold else ""}<sz val="{size}"/><color rgb="FF{color}"/><name val="맑은 고딕"/><family val="2"/></font>'
        paint = f'<fill><patternFill patternType="solid"><fgColor rgb="FF{fill}"/><bgColor indexed="64"/></patternFill></fill>' if fill else self.fills[0]
        number = 164 + self.place(self.formats, form) if form else 0
        across = ' horizontal="center"' if middle else ""
        return self.place(
            self.cells,
            f'<xf numFmtId="{number}" fontId="{self.place(self.fonts, font)}" fillId="{self.place(self.fills, paint)}" borderId="{int(border)}" xfId="0"'
            f' applyNumberFormat="1" applyFont="1" applyFill="1" applyBorder="1" applyAlignment="1"><alignment vertical="center"{across}{" wrapText=" + chr(34) + "1" + chr(34) if wrap else ""}/></xf>',
        )

    def change(self, fill=None, color=None, bold=True):
        """조건이 맞을 때 바뀌는 모양."""
        font = f'<font>{"<b/>" if bold else ""}<color rgb="FF{color}"/></font>' if color else ""
        paint = f'<fill><patternFill patternType="solid"><fgColor rgb="FF{fill}"/><bgColor rgb="FF{fill}"/></patternFill></fill>' if fill else ""
        return self.place(self.changed, f"<dxf>{font}{paint}</dxf>")

    def xml(self):
        side = lambda color: "".join(f'<{name} style="thin"><color rgb="FF{color}"/></{name}>' for name in ("left", "right", "top", "bottom"))
        listed = lambda tag, all: f'<{tag} count="{len(all)}">{"".join(all)}</{tag}>'
        formats = [f'<numFmt numFmtId="{164 + n}" formatCode={quoteattr(form)}/>' for n, form in enumerate(self.formats)]
        return (
            HEAD
            + f'<styleSheet xmlns="{MAIN}">'
            + listed("numFmts", formats)
            + listed("fonts", self.fonts)
            + listed("fills", self.fills)
            + f'<borders count="2"><border><left/><right/><top/><bottom/><diagonal/></border><border>{side("D0D4DA")}<diagonal/></border></borders>'
            + '<cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>'
            + listed("cellXfs", self.cells)
            + '<cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles>'
            + listed("dxfs", self.changed)
            + "</styleSheet>"
        )


HEAD = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'
MAIN = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
LINKS = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
PACKAGE = "http://schemas.openxmlformats.org/package/2006"
DRAW = "http://schemas.openxmlformats.org/drawingml/2006"


class Sheet:
    def __init__(self, name, widths, frozen=(0, 0), hidden=False):
        self.name, self.widths, self.frozen, self.hidden = name, widths, frozen, hidden
        self.rows, self.heights, self.merged, self.changes, self.lists = {}, {}, [], [], []
        self.filter, self.titles, self.chart, self.priority = "", "", "", 0

    def put(self, row, col, value, style):
        self.rows.setdefault(row, {})[col] = (value, style)

    def line(self, row, values, styles):
        for col, value in enumerate(values, 1):
            self.put(row, col, value, styles[col - 1] if isinstance(styles, list) else styles)
        self.heights[row] = max(self.lines(value, self.widths[col]) for col, value in enumerate(values)) * 15 + 7

    @staticmethod
    def lines(value, width):
        """이 너비에서 몇 줄이 되는가. 한글은 두 칸을 쓴다."""
        if not isinstance(value, str) or isinstance(value, F):
            return 1
        long = lambda text: sum(2 if ord(c) > 0x1100 else 1 for c in text) * 1.05
        return min(25, sum(max(1, -int(-long(part) // max(1, width - 1))) for part in value.split("\n")))

    def when(self, area, formula, style):
        """조건부 서식. 먼저 적은 것이 이긴다."""
        self.priority += 1
        self.changes.append(
            f'<conditionalFormatting sqref="{area}"><cfRule type="expression" dxfId="{style}" priority="{self.priority}" stopIfTrue="1">'
            f"<formula>{escape(formula)}</formula></cfRule></conditionalFormatting>"
        )

    def cell(self, row, col, value, style):
        at = f'r="{column(col)}{row}" s="{style}"'
        if value is None or (value == "" and not isinstance(value, F)):
            return f"<c {at}/>"
        formula = ""
        if isinstance(value, F):
            formula, value = f"<f>{escape(str(value))}</f>", value.value
        if isinstance(value, datetime.date):
            value = serial(value)
        if value is NOTHING:
            return f'<c {at} t="e">{formula}<v>#N/A</v></c>'
        if isinstance(value, (int, float)):
            return f"<c {at}>{formula}<v>{value!r}</v></c>"
        if formula:
            return f'<c {at} t="str">{formula}<v>{escape(clean(value)[:32000])}</v></c>'
        return f'<c {at} t="inlineStr"><is><t xml:space="preserve">{escape(clean(value)[:32000])}</t></is></c>'

    def xml(self, first):
        across, down = self.frozen
        pane = ""
        if across or down:
            corner = f"{column(across + 1)}{down + 1}"
            where = "bottomRight" if across and down else "bottomLeft" if down else "topRight"
            split = (f' xSplit="{across}"' if across else "") + (f' ySplit="{down}"' if down else "")
            pane = f'<pane{split} topLeftCell="{corner}" activePane="{where}" state="frozen"/><selection pane="{where}" activeCell="{corner}" sqref="{corner}"/>'
        cols = "".join(f'<col min="{n}" max="{n}" width="{width}" customWidth="1"/>' for n, width in enumerate(self.widths, 1))
        rows = "".join(
            f'<row r="{row}" ht="{min(self.heights.get(row, 22), TALLEST)}" customHeight="1">' + "".join(self.cell(row, col, *cells[col]) for col in sorted(cells)) + "</row>"
            for row, cells in sorted(self.rows.items())
        )
        merged = f'<mergeCells count="{len(self.merged)}">' + "".join(f'<mergeCell ref="{area}"/>' for area in self.merged) + "</mergeCells>" if self.merged else ""
        lists = f'<dataValidations count="{len(self.lists)}">{"".join(self.lists)}</dataValidations>' if self.lists else ""
        return (
            HEAD
            + f'<worksheet xmlns="{MAIN}" xmlns:r="{LINKS}"><sheetPr><pageSetUpPr fitToPage="1"/></sheetPr>'
            + f'<sheetViews><sheetView showGridLines="0"{" tabSelected=" + chr(34) + "1" + chr(34) if first else ""} workbookViewId="0">{pane}</sheetView></sheetViews>'
            + f'<sheetFormatPr defaultRowHeight="22"/><cols>{cols}</cols><sheetData>{rows}</sheetData>'
            + (f'<autoFilter ref="{self.filter}"/>' if self.filter else "")
            + merged
            + "".join(self.changes)
            + lists
            + '<pageMargins left="0.4" right="0.4" top="0.5" bottom="0.5" header="0.3" footer="0.3"/><pageSetup paperSize="9" orientation="landscape" fitToWidth="1" fitToHeight="0"/>'
            + ('<drawing r:id="rId1"/>' if self.chart else "")
            + "</worksheet>"
        )


def book(plan):
    styles = Styles()
    look = {
        "title": styles.cell(bold=True, size=16, color=NAVY, wrap=False),
        "head": styles.cell(bold=True, color="FFFFFF", fill=NAVY, middle=True, border=True),
        "group": styles.cell(bold=True, color=NAVY, fill="E8EDF4", border=True, wrap=False),
        "text": styles.cell(border=True),
        "label": styles.cell(bold=True, color=NAVY, fill="F4F6F9", border=True),
        "mid": styles.cell(border=True, middle=True),
        "date": styles.cell(border=True, middle=True, form="yyyy-mm-dd"),
        "short": styles.cell(border=True, middle=True, form="m/d"),
        "days": styles.cell(border=True, middle=True),
        "share": styles.cell(border=True, middle=True, form="0.0"),
        "late": styles.cell(border=True, middle=True, form="+0;-0;0"),
        "percent": styles.cell(border=True, middle=True, form="0.0%"),
        "note": styles.cell(color=GRAY, wrap=False),
    }
    look["good"], look["bad"] = styles.change(color="2E7D4F"), styles.change(color="C0392B")
    look["empty"] = styles.change(fill="F5C6C0")
    work, rows, at = work_sheet(plan, look)
    sheets = [guide_sheet(plan, look), work]
    if plan["dated"]:
        times, steps = time_sheet(plan, look, styles, rows, at)
        sheets += [times, progress_sheet(plan, look, rows, at, steps)]
    if plan["requirements"]:
        sheets.append(requirement_sheet(plan, look))
    if plan["risks"] or any(row["waits"] for row in rows.values() if row):
        sheets.append(wait_sheet(plan, look, rows, at))
    return sheets, styles


def guide_sheet(plan, look):
    sheet = Sheet("안내", [22, 110])
    sheet.put(1, 1, plan["title"] or "WBS", look["title"])
    sheet.heights[1] = 32
    lines = list(plan["info"])
    for note in plan["notes"]:
        name, colon, text = note.partition(": ")
        lines.append((name, text) if colon and len(name) <= 20 else ("설명", note))
    lines += [("범위 밖", "\n".join(plan["out"]))] if plan["out"] else []
    lines += [
        None,
        ("WBS ID", "할 일 목록(tasks.md)의 번호. T 는 작업, X 는 사람이나 밖을 기다리는 일이다"),
        ("선행 작업", "끝나야 시작할 수 있는 작업"),
        ("상태", " / ".join(STATES) + (". 진척률은 상태가 아니라 실제 완료일로 센다" if plan["dated"] else "")),
        ("비중(%)", "전체에서 이 작업이 차지하는 몫. 공수(일)로 나눈다. 기다리는 일에는 없다"),
    ]
    if plan["dated"]:
        lines += [
            ("실제 완료일", "작업을 끝낸 날짜를 적고 상태를 완료로 바꾼다. 하나만 적으면 나머지 칸이 붉다. 날짜를 적으면 지연, 일정표의 색, 진척률, 그래프가 바뀐다"),
            ("지연(일)", "실제 완료일 − 완료 예정일. +는 늦음, −는 빠름. 끝나지 않았는데 예정일이 지났으면 오늘까지 늦어진 날수. 외부 대기도 센다"),
            ("일정표", "계획과 실제를 한 화면에서 본다. 입력은 WBS 시트에서만 한다. WBS 시트는 정렬해도 된다. 작업은 번호(WBS ID)로 찾는다"),
        ]
    else:
        lines.append(("날짜", "아직 정하지 않았다. 시작일이나 마감일이 정해지면 일정표와 진척 그래프를 함께 만든다"))
    row = 3
    for line in lines:
        if line:
            sheet.line(row, line, [look["label"], look["text"]])
        row += 1
    return sheet


def work_sheet(plan, look):
    """WBS 시트, 줄마다의 작업(묶음의 제목이면 없음), 열의 이름으로 찾는 글자."""
    tasks = [task for group in plan["groups"] for task in group["tasks"]]
    names = ["WBS ID", "구분", "관련 요구사항", "작업 패키지", "산출물", "끝났다고 볼 조건", "담당", "선행 작업", "시작", "완료 예정일", "상태", "실제 완료일", "공수(일)", "비중(%)", "지연(일)"]
    width = dict(zip(names, [12, 16, 20, 40, 28, 42, 11, 14, 13, 16, 11, 16, 13, 13, 13]))
    for name, key in (("관련 요구사항", "requirement"), ("산출물", "output"), ("담당", "owner"), ("끝났다고 볼 조건", "until")):
        if not any(task[key] for task in tasks):
            names.remove(name)
    if not plan["dated"]:
        names = [name for name in names if name not in ("시작", "완료 예정일", "실제 완료일", "지연(일)")]
    if not plan["effort"]:
        names.remove("공수(일)")
    at = {name: column(n) for n, name in enumerate(names, 1)}
    bottom = 1 + len(plan["groups"]) + len(tasks)
    sheet = Sheet("WBS", [width[name] for name in names], frozen=(names.index("작업 패키지") + 1, 1))
    sheet.line(1, names, look["head"])
    middle = {"시작": "date", "완료 예정일": "date", "실제 완료일": "date", "공수(일)": "days", "비중(%)": "share", "지연(일)": "late", "작업 패키지": "text", "산출물": "text", "끝났다고 볼 조건": "text", "관련 요구사항": "text"}
    looks = [look[middle.get(name, "mid")] for name in names]
    rows, row = {}, 1
    for group in plan["groups"]:
        row += 1
        rows[row] = None
        sheet.line(row, [group["name"]] + [""] * (len(names) - 1), look["group"])
        sheet.heights[row] = 22
        for task in group["tasks"]:
            row += 1
            rows[row] = task
            task["late"] = late_now(task)
            whole = f"SUMIF({at['WBS ID']}$2:{at['WBS ID']}${bottom},\"T*\",{at.get('공수(일)')}$2:{at.get('공수(일)')}${bottom})"
            end, done = f"{at.get('완료 예정일')}{row}", f"{at.get('실제 완료일')}{row}"
            late = F(f'IF(NOT(ISNUMBER({end})),"",IF({done}="",IF(TODAY()>{end},TODAY()-{end},""),{done}-{end}))', task["late"])
            cells = {
                "WBS ID": task["id"],
                "구분": WAIT if task["waits"] else re.sub(r"^[0-9]+\. *| *\(PR [0-9]+\)$", "", group["name"]),
                "관련 요구사항": task["requirement"],
                "작업 패키지": task["name"],
                "산출물": task["output"],
                "끝났다고 볼 조건": task["until"],
                "담당": task["owner"],
                "선행 작업": ", ".join(task["after"]),
                "시작": task["start"],
                "완료 예정일": task["end"],
                "상태": task["status"],
                "실제 완료일": task["finished"],
                "공수(일)": None if task["waits"] else task["days"],
                "비중(%)": task["share"] if task["waits"] or not plan["effort"] else F(f"IF({whole}=0,0,{at['공수(일)']}{row}*100/{whole})", task["share"]),
                "지연(일)": late,
            }
            sheet.line(row, [cells[name] for name in names], looks)
    sheet.filter = f"A1:{column(len(names))}{row}"
    sheet.titles = "$1:$1"
    state = at["상태"]
    choices = escape('"' + ",".join(STATES) + '"')
    sheet.lists.append(f'<dataValidation type="list" allowBlank="1" showErrorMessage="1" sqref="{state}2:{state}{row}"><formula1>{choices}</formula1></dataValidation>')
    if plan["effort"]:
        effort = at["공수(일)"]
        sheet.when(f"{effort}2:{effort}{row}", f'AND(LEFT($A2,1)="T",$B2<>"",N({effort}2)<=0)', look["empty"])
        sheet.lists.append(
            f'<dataValidation type="decimal" operator="greaterThan" allowBlank="1" showErrorMessage="1" errorTitle="공수(일)" error="0보다 큰 수로 적는다" sqref="{effort}2:{effort}{row}"><formula1>0</formula1></dataValidation>'
        )
    if plan["dated"]:
        late, done = at["지연(일)"], at["실제 완료일"]
        # 빈칸에서는 글자의 색이 보이지 않는다.
        sheet.when(f"{state}2:{state}{row}", f'AND({done}2<>"",{state}2="")', look["empty"])
        sheet.when(f"{state}2:{state}{row}", f'AND({done}2<>"",{state}2<>"완료")', look["bad"])
        sheet.when(f"{done}2:{done}{row}", f'AND({done}2="",{state}2="완료")', look["empty"])
        sheet.when(f"{late}2:{late}{row}", f"AND(ISNUMBER({late}2),{late}2>0)", look["bad"])
        sheet.when(f"{late}2:{late}{row}", f"AND(ISNUMBER({late}2),{late}2<=0)", look["good"])
        sheet.lists.append(
            f'<dataValidation type="date" operator="between" allowBlank="1" showErrorMessage="1" errorTitle="실제 완료일" error="오늘까지의 날짜를 2026-01-31 처럼 적는다" sqref="{done}2:{done}{row}"><formula1>36526</formula1><formula2>TODAY()</formula2></dataValidation>'
        )
    return sheet, rows, at


def late_now(task):
    if not task["end"]:
        return ""
    if task["finished"]:
        return (task["finished"] - task["end"]).days
    passed = (TODAY - task["end"]).days
    return passed if passed > 0 else ""


def shares(rows, at, which, until):
    """그날까지의 비중의 합. `which` 는 계획이면 완료 예정일, 실제면 실제 완료일의 열이다."""
    last = max(rows)
    area = lambda name: f"WBS!${at[name]}$2:${at[name]}${last}"
    return f'ROUND(SUMIFS({area("비중(%)")},{area(which)},"<="&{until})/100,4)'


def share_until(rows, key, until):
    return half_up(sum(row["share"] for row in rows.values() if row and row["share"] and row[key] and row[key] <= until) / 100, 4)


def half_up(value, digits):
    """엑셀의 ROUND 와 TEXT 처럼 반올림한다. round() 는 0.5 를 짝수로 보낸다."""
    return float(Decimal(f"{value:.15g}").quantize(Decimal(1).scaleb(-digits), ROUND_HALF_UP))


def linked(at, name, rows, here, value):
    """WBS 시트에서 같은 번호의 칸을 보이는 수식. 정렬해도 맞게 번호로 찾는다. `here` 는 번호가 적힌 칸이다."""
    of = lambda name: f'INDEX(WBS!${at[name]}$2:${at[name]}${max(rows)},MATCH({here},WBS!${at["WBS ID"]}$2:${at["WBS ID"]}${max(rows)},0))'
    if name == "상태" and "실제 완료일" in at:
        # 끝났는지는 완료일로 정한다.
        return F(f'IF({of("실제 완료일")}<>"","완료",IF({of(name)}="완료","완료일 없음",{of(name)}))', value)
    return F(f'IF({of(name)}="","",{of(name)})', "" if value is None else value)


def time_sheet(plan, look, styles, rows, at):
    tasks = [task for task in rows.values() if task]
    all_dates = [task[key] for task in tasks for key in ("start", "end", "finished") if task[key]] + list(plan["milestones"])
    first, last, step = min(all_dates), max(all_dates), 1
    going = any(not task["done"] for task in tasks)
    last = max(last, TODAY) if going else last
    if (last - first).days + 1 >= MOST_DAYS:
        first, step = first - datetime.timedelta(days=first.weekday()), 7
    if going:
        last += datetime.timedelta(days=MORE_DAYS if step == 1 else MORE_WEEKS * 7)
    steps = days_between(first, last)[::step]
    if len(steps) > 1000:
        stop(f"일정이 너무 길다: {first} ~ {last}. 날짜를 확인한다")
    today, left, top = TODAY, 7, 15
    sheet = Sheet("일정표", [9, 34, 9, 7, 8, 8, 8] + [4.2] * len(steps), frozen=(left, top - 1))
    sheet.titles = f"$A:${column(left)},'일정표'!${top - 3}:${top - 1}"
    sheet.put(1, 1, "일정표", look["title"])
    sheet.put(1, 3, "입력은 WBS 시트에서만 한다. 끝나면 실제 완료일을 적고 상태를 '완료'로, 하고 있으면 '진행'으로. 이 시트는 저절로 바뀐다.", look["note"])
    sheet.heights[1] = 28
    planned, actual = share_until(rows, "end", today), share_until(rows, "finished", today)
    mine = [task for task in tasks if not task["waits"]]
    ended = all(task["finished"] for task in tasks)
    late = f"WBS!${at['지연(일)']}$2:${at['지연(일)']}${max(rows)}"
    summary = [
        ("기준일", F("TODAY()", today), "date"),
        ("계획", F(shares(rows, at, "완료 예정일", "B3"), planned), "percent"),
        ("실제", F(shares(rows, at, "실제 완료일", "B3"), actual), "percent"),
        ("차이", F("B5-B4", round(actual - planned, 4)), "percent"),
        ("늦은 일", F(f'COUNTIF({late},">0")', sum(1 for task in tasks if task["late"] != "" and task["late"] > 0)), "mid"),
    ]
    verdict = "모든 작업을 끝냈다" if ended else "외부 대기만 남았다" if all(task["finished"] for task in mine) else "계획대로 가고 있다" if actual >= planned else f"계획보다 {half_up(half_up(planned - actual, 4) * 100, 1)}%p 늦다"
    shown = steps[-1] + datetime.timedelta(days=step - 1)
    done, end, names, effort = (f"WBS!${at[name]}$2:${at[name]}${max(rows)}" for name in ("실제 완료일", "완료 예정일", "WBS ID", "공수(일)"))
    # 진척률이나 비중으로 정하면 작은 작업이나 공수를 지운 작업이 남아도 끝난 것이 된다. 묶음의 제목에는 예정일이 없다.
    task_rows = f'COUNTIFS({names},"T*",{end},">0"'
    all_done = f'{task_rows},{done},"<="&B3)={task_rows})'
    going_on = f'IF({task_rows},{effort},">0")<{task_rows}),"공수가 빈 작업이 있다. WBS 시트의 붉은 칸을 채운다",IF(B5>=B4,"계획대로 가고 있다","계획보다 "&TEXT(ROUND(B4-B5,4)*100,"0.0")&"%p 늦다"))'
    # 승인을 기다리는 것이 남았으면 끝난 것이 아니다. X 에는 예정일이 없을 수 있어 완료일의 수로 센다.
    waited = f'COUNTIFS({names},"X*",{done},">0",{done},"<="&B3)={len(tasks) - len(mine)}'
    summary.append(("판정", F(f'IF(COUNTIF({done},">"&DATE({shown.year},{shown.month},{shown.day}))+COUNTIF({done},"<"&DATE({first.year},{first.month},{first.day}))>0,"완료일이 일정표의 날짜를 벗어났다. 엑셀을 새로 만든다",' + f'IF({all_done},' + f'IF({waited},"모든 작업을 끝냈다","외부 대기만 남았다"),' + going_on + '))', verdict), "mid"))
    for row, (name, value, style) in enumerate(summary, 3):
        sheet.put(row, 1, name, look["label"])
        sheet.put(row, 2, value, look[style])
    sheet.when("B6", "B6<0", look["bad"])
    for row, (name, color) in enumerate(BARS + [("쉬는 날", OFF)], 3):
        sheet.put(row, 3, "", styles.cell(fill=color, border=True))
        sheet.put(row, 4, name, look["note"])
    # 빈 줄도 적어 두어야 높이가 정해져 그래프가 날짜를 가리지 않는다.
    for row in range(2, top - 3):
        sheet.rows.setdefault(row, {})
    sheet.line(top - 3, ["WBS ID", "작업 패키지", "상태", "지연", "시작", "예정일", "완료일"], look["head"])
    for col in range(1, left + 1):
        for row in (top - 2, top - 1):
            sheet.put(row, col, "", look["head"])
        sheet.merged.append(f"{column(col)}{top - 3}:{column(col)}{top - 1}")
    head = {"form": "m/d", "size": 8, "middle": True, "border": True, "wrap": False}
    normal, rest = styles.cell(**head, fill="E8EDF4"), styles.cell(**head, fill=OFF, color=GRAY)
    small = styles.cell(size=8, middle=True, border=True, bold=True, color="C0392B")
    empty, closed = styles.cell(border=True), styles.cell(border=True, fill=OFF)
    # 한 칸이 한 주면 그 주를 모두 쉴 때다.
    is_off = [all(map(plan["off"], days_between(when, when + datetime.timedelta(days=step - 1)))) for when in steps]
    for n, when in enumerate(steps):
        col = left + 1 + n
        sheet.put(top - 3, col, when, rest if is_off[n] else normal)
        sheet.put(top - 2, col, WEEKDAYS[when.weekday()] if step == 1 else "주", rest if is_off[n] else normal)
        named = [name for there, name in sorted(plan["milestones"].items()) if 0 <= (there - when).days < step]
        sheet.put(top - 1, col, "\n".join(map(str, named)), small)
    sheet.put(top - 1, 1, "", look["head"])
    together = [[str(name) for there, name in plan["milestones"].items() if 0 <= (there - when).days < step] for when in steps]
    longest = max(sum(Sheet.lines(name, 4.2) for name in some) for some in together) or 1
    sheet.heights.update({top - 3: 22, top - 2: 18, top - 1: max(20, longest * 12 + 6)})
    for source, task in rows.items():
        row = top + source - 2
        if task is None:
            title = plan_name(plan, rows, source)
            for col in range(1, left + len(steps) + 1):
                sheet.put(row, col, title if col == 1 else "", look["group"])
            continue
        link = lambda name, value: linked(at, name, rows, f"$A{row}", value)
        values = [
            task["id"],
            link("작업 패키지", task["name"]),
            link("상태", task["status"]),
            link("지연(일)", task["late"]),
            link("시작", task["start"]),
            link("완료 예정일", task["end"]),
            link("실제 완료일", task["finished"]),
        ]
        sheet.line(row, values, [look[name] for name in ("mid", "text", "mid", "late", "short", "short", "short")])
        sheet.heights[row] = Sheet.lines(task["name"], 34) * 15 + 7
        for n in range(len(steps)):
            sheet.put(row, left + 1 + n, "", closed if is_off[n] else empty)
    color_bars(sheet, styles, top, top + max(rows) - 2, left, is_off, step)
    head_area = f"{column(left + 1)}{top - 3}:{column(left + len(steps))}{top - 2}"
    this = f"{column(left + 1)}${top - 3}"
    sheet.when(head_area, f"AND(TODAY()>={this},TODAY()<={this}+{step - 1})", styles.change(fill="FFD54F", color="222222", bold=False))
    sheet.when(f"D{top}:D{top + max(rows) - 2}", f"AND(ISNUMBER(D{top}),D{top}>0)", look["bad"])
    sheet.chart = chart(len(steps), left)
    return sheet, (steps, step)


def plan_name(plan, rows, source):
    order = [row for row, task in rows.items() if task is None]
    return plan["groups"][order.index(source)]["name"]


def color_bars(sheet, styles, top, bottom, left, is_off, step):
    """막대. 쉬는 날에는 그리지 않는다."""
    runs, start = [], None
    for n, off in enumerate(is_off + [True]):
        if not off and start is None:
            start = n
        elif off and start is not None:
            runs.append((start, n - 1))
            start = None
    if not runs:
        return
    area = " ".join(f"{column(left + 1 + a)}{top}:{column(left + 1 + b)}{bottom}" for a, b in runs)
    here = f"{column(left + 1 + runs[0][0])}${top - 3}"
    ends = f"{here}+{step - 1}" if step > 1 else here
    planned = f"ISNUMBER($E{top}),ISNUMBER($F{top}),{here}<=$F{top},{ends}>=$E{top}"
    paint = {name: styles.change(fill=color) for name, color in BARS}
    plan, doing, done, late, over, wait = (paint[name] for name, _ in BARS)
    sheet.when(area, f"AND({planned},ISNUMBER($G{top}))", done)
    sheet.when(area, f"AND(ISNUMBER($F{top}),ISNUMBER($G{top}),{here}>$F{top},{here}<=$G{top})", over)
    sheet.when(area, f'AND({planned},LEFT($A{top},1)="X")', wait)
    sheet.when(area, f"AND({planned},$F{top}<TODAY())", late)
    sheet.when(area, f'AND({planned},$C{top}="진행")', doing)
    sheet.when(area, f"AND({planned})", plan)


def progress_sheet(plan, look, rows, at, steps):
    steps, step = steps
    sheet, today = Sheet("진척계산", [13] * 4, hidden=True), TODAY
    sheet.line(1, ["날짜", "표시", "계획 누적", "실제 누적"], look["head"])
    for row, when in enumerate(steps, 2):
        until = when + datetime.timedelta(days=step - 1)
        begun = f"A{row}-{step - 1}" if step > 1 else f"A{row}"
        actual = NOTHING if when > today else share_until(rows, "finished", until)
        sheet.line(
            row,
            [
                until,
                f"{when.month}/{when.day}",
                F(shares(rows, at, "완료 예정일", f"A{row}"), share_until(rows, "end", until)),
                F(f'IF({begun}>TODAY(),NA(),{shares(rows, at, "실제 완료일", f"A{row}")})', actual),
            ],
            [look["date"], look["mid"], look["percent"], look["percent"]],
        )
    return sheet


def requirement_sheet(plan, look):
    sheet = Sheet("요구사항_대응", [20, 18, 70, 24, 34], frozen=(2, 1))
    sheet.line(1, ["출처", "요구사항", "내용", "대응 WBS", "비고"], look["head"])
    for row, one in enumerate(plan["requirements"], 2):
        values = [str(one.get(key, "")) for key in ("source", "item", "text")]
        # 맡은 작업이 없는 요구사항이 눈에 띄어야 한다.
        sheet.line(row, values + [", ".join(one.get("tasks", [])) or "없음", str(one.get("note", ""))], look["text"])
    last = len(plan["requirements"]) + 1
    sheet.when(f"D2:D{last}", 'D2="없음"', look["bad"])
    sheet.filter, sheet.titles = f"A1:E{last}", "$1:$1"
    return sheet


def wait_sheet(plan, look, rows, at):
    sheet = Sheet("외부대기_위험", [10, 56, 24, 64, 12, 11], frozen=(0, 1))
    sheet.line(1, ["ID", "내용", "영향 작업", "대응", "확인일", "상태"], look["head"])
    tasks, row = [task for task in rows.values() if task], 1
    for task in tasks:
        if task["waits"]:
            row += 1
            checked = linked(at, "실제 완료일", rows, f"$A{row}", task["finished"]) if plan["dated"] else ""
            waiting = [other["id"] for other in tasks if task["id"] in other["after"]]
            impact = task["impact"]
            numbers = all(re.fullmatch("[TX][0-9]+", one) for one in items(impact))
            more = items(impact) if numbers else [one.strip() for one in impact.split(",") if one.strip()]
            blocked = ", ".join(dict.fromkeys(waiting + more))
            words = [task["id"], task["name"] + (f"\n{task['until']}" if task["until"] else ""), blocked, task["response"], checked, linked(at, "상태", rows, f"$A{row}", task["status"])]
            sheet.line(row, words, [look[name] for name in ("mid", "text", "text", "text", "date", "mid")])
    for one in plan["risks"]:
        row += 1
        words = [str(one.get(key, "")) for key in ("id", "text", "impact", "response", "checked", "status")]
        sheet.line(row, words, [look[name] for name in ("mid", "text", "text", "text", "mid", "mid")])
    sheet.titles = "$1:$1"
    return sheet


def chart(count, left):
    """계획과 실제의 누적 진척률."""

    def line(order, col, color, dash, value):
        area = f"'진척계산'!${col}$2:${col}${count + 1}"
        return (
            f'<c:ser><c:idx val="{order}"/><c:order val="{order}"/><c:tx><c:strRef><c:f>\'진척계산\'!${col}$1</c:f><c:strCache><c:ptCount val="1"/><c:pt idx="0"><c:v>{value}</c:v></c:pt></c:strCache></c:strRef></c:tx>'
            f'<c:spPr><a:ln w="28000"><a:solidFill><a:srgbClr val="{color}"/></a:solidFill><a:prstDash val="{dash}"/></a:ln></c:spPr><c:marker><c:symbol val="none"/></c:marker>'
            f"<c:cat><c:strRef><c:f>'진척계산'!$B$2:$B${count + 1}</c:f></c:strRef></c:cat><c:val><c:numRef><c:f>{area}</c:f></c:numRef></c:val><c:smooth val=\"0\"/></c:ser>"
        )

    return (
        HEAD
        + f'<c:chartSpace xmlns:c="{DRAW}/chart" xmlns:a="{DRAW}/main" xmlns:r="{LINKS}"><c:roundedCorners val="0"/><c:chart>'
        + '<c:title><c:tx><c:rich><a:bodyPr/><a:p><a:pPr><a:defRPr sz="1100" b="1"/></a:pPr><a:r><a:rPr lang="ko-KR" sz="1100" b="1"/><a:t>계획 대비 실제 진척률</a:t></a:r></a:p></c:rich></c:tx><c:overlay val="0"/></c:title>'
        + '<c:autoTitleDeleted val="0"/><c:plotArea><c:layout/><c:lineChart><c:grouping val="standard"/><c:varyColors val="0"/>'
        + line(0, "C", GRAY, "dash", "계획 누적")
        + line(1, "D", NAVY, "solid", "실제 누적")
        + '<c:marker val="1"/><c:axId val="10"/><c:axId val="100"/></c:lineChart>'
        + '<c:catAx><c:axId val="10"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="b"/><c:majorTickMark val="none"/><c:minorTickMark val="none"/><c:tickLblPos val="low"/><c:crossAx val="100"/></c:catAx>'
        + '<c:valAx><c:axId val="100"/><c:scaling><c:orientation val="minMax"/><c:max val="1"/><c:min val="0"/></c:scaling><c:delete val="0"/><c:axPos val="l"/><c:majorGridlines><c:spPr><a:ln w="6000"><a:solidFill><a:srgbClr val="E3E3E3"/></a:solidFill></a:ln></c:spPr></c:majorGridlines><c:numFmt formatCode="0%" sourceLinked="0"/><c:majorTickMark val="none"/><c:minorTickMark val="none"/><c:tickLblPos val="nextTo"/><c:crossAx val="10"/></c:valAx>'
        # 숨긴 시트의 값도 그린다.
        + '</c:plotArea><c:legend><c:legendPos val="r"/><c:overlay val="0"/></c:legend><c:plotVisOnly val="0"/><c:dispBlanksAs val="gap"/></c:chart></c:chartSpace>'
    )


def drawing(left):
    """그래프의 자리. 범례 오른쪽, 날짜 위다. 날짜가 며칠뿐이어도 같은 크기로 둔다."""
    return (
        HEAD
        + f'<xdr:wsDr xmlns:xdr="{DRAW}/spreadsheetDrawing" xmlns:a="{DRAW}/main"><xdr:oneCellAnchor><xdr:from><xdr:col>{left + 2}</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>30000</xdr:rowOff></xdr:from><xdr:ext cx="6600000" cy="2650000"/>'
        + '<xdr:graphicFrame macro=""><xdr:nvGraphicFramePr><xdr:cNvPr id="2" name="진척 그래프"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/></xdr:xfrm>'
        + f'<a:graphic><a:graphicData uri="{DRAW}/chart"><c:chart xmlns:c="{DRAW}/chart" xmlns:r="{LINKS}" r:id="rId1"/></a:graphicData></a:graphic></xdr:graphicFrame><xdr:clientData/></xdr:oneCellAnchor></xdr:wsDr>'
    )


def links(pairs):
    all = "".join(f'<Relationship Id="rId{n}" Type="{LINKS}/{kind}" Target="{target}"/>' for n, (kind, target) in enumerate(pairs, 1))
    return HEAD + f'<Relationships xmlns="{PACKAGE}/relationships">{all}</Relationships>'


def files(sheets, styles):
    kind = "application/vnd.openxmlformats-officedocument."
    types = [("/xl/workbook.xml", "spreadsheetml.sheet.main"), ("/xl/styles.xml", "spreadsheetml.styles")]
    types += [(f"/xl/worksheets/sheet{n}.xml", "spreadsheetml.worksheet") for n in range(1, len(sheets) + 1)]
    names, listed = [], ""
    for n, sheet in enumerate(sheets):
        listed += f'<sheet name="{sheet.name}" sheetId="{n + 1}"{" state=" + chr(34) + "hidden" + chr(34) if sheet.hidden else ""} r:id="rId{n + 1}"/>'
        if sheet.filter:
            area = "$" + re.sub(r"([A-Z]+)([0-9]+)", r"\1$\2", sheet.filter).replace(":", ":$")
            names.append(f'<definedName name="_xlnm._FilterDatabase" localSheetId="{n}" hidden="1">\'{sheet.name}\'!{area}</definedName>')
        if sheet.titles:
            names.append(f'<definedName name="_xlnm.Print_Titles" localSheetId="{n}">\'{sheet.name}\'!{sheet.titles}</definedName>')
    made = {}
    for n, sheet in enumerate(sheets, 1):
        made[f"xl/worksheets/sheet{n}.xml"] = sheet.xml(n == 1)
        if sheet.chart:
            types += [("/xl/drawings/drawing1.xml", "drawing"), ("/xl/charts/chart1.xml", "drawingml.chart")]
            made[f"xl/worksheets/_rels/sheet{n}.xml.rels"] = links([("drawing", "../drawings/drawing1.xml")])
            made["xl/drawings/drawing1.xml"] = drawing(7)
            made["xl/drawings/_rels/drawing1.xml.rels"] = links([("chart", "../charts/chart1.xml")])
            made["xl/charts/chart1.xml"] = sheet.chart
    made["xl/styles.xml"] = styles.xml()
    made["xl/workbook.xml"] = (
        HEAD
        + f'<workbook xmlns="{MAIN}" xmlns:r="{LINKS}"><bookViews><workbookView activeTab="0"/></bookViews><sheets>{listed}</sheets>'
        + (f"<definedNames>{''.join(names)}</definedNames>" if names else "")
        # 열 때 오늘 날짜로 다시 계산한다.
        + '<calcPr calcId="191029" fullCalcOnLoad="1"/></workbook>'
    )
    made["xl/_rels/workbook.xml.rels"] = links([("worksheet", f"worksheets/sheet{n}.xml") for n in range(1, len(sheets) + 1)] + [("styles", "styles.xml")])
    parts = "".join(f'<Override PartName="{part}" ContentType="{kind}{name}+xml"/>' for part, name in types)
    first = {
        "[Content_Types].xml": HEAD
        + f'<Types xmlns="{PACKAGE}/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>{parts}</Types>',
        "_rels/.rels": links([("officeDocument", "xl/workbook.xml")]),
    }
    return {**first, **made}


def main(args):
    if len(args) not in (2, 3):
        stop("쓰는 법: xlsx.py <tasks.md> <만들 파일.xlsx> [일정.json]")
    source, out = args[:2]
    if not out.endswith(".xlsx"):
        stop("만들 파일의 이름은 .xlsx 로 끝난다")
    plan = read_tasks(source)
    read_schedule(args[2] if len(args) == 3 else None, plan)
    sheets, styles = book(plan)
    made = files(sheets, styles)
    # 사람이 완료일을 적어 넣은 파일일 수 있어 덮어쓰지 않는다.
    try:
        target = open(out, "xb")
    except FileExistsError:
        stop(f"이미 있는 파일이다. 다른 이름을 준다: {out}")
    with target:
        try:
            with zipfile.ZipFile(target, "w", zipfile.ZIP_DEFLATED) as archive:
                for name, text in made.items():
                    archive.writestr(name, text)
            target.flush()
        except BaseException:
            # 쓰는 사이 다른 것이 같은 이름으로 놓였으면 그것은 지우지 않는다.
            if os.path.exists(out) and os.path.samestat(os.fstat(target.fileno()), os.stat(out)):
                os.remove(out)
            raise
    tasks = [task for group in plan["groups"] for task in group["tasks"]]
    print(os.path.abspath(out))
    print(f"작업 {sum(not task['waits'] for task in tasks)}개, 기다리는 것 {sum(task['waits'] for task in tasks)}개, 끝난 것 {sum(task['done'] for task in tasks)}개")
    print("시트 " + ", ".join(sheet.name for sheet in sheets if not sheet.hidden))
    if not plan["dated"]:
        print("날짜가 없어 일정표를 만들지 않았다")


if __name__ == "__main__":
    try:
        main(sys.argv[1:])
    except OSError as why:
        stop(f"파일을 다루지 못했다: {why}")
