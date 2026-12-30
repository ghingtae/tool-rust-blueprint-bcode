"""`bcode wbs xlsx` 가 할 일 목록과 같은 엑셀을 만들고, 틀린 계획으로는 만들지 않는지 확인한다."""

import datetime
import functools
import json
import os
import posixpath
import re
import subprocess
import tempfile
import unicodedata
import unittest
import xml.etree.ElementTree as ElementTree
import zipfile
from pathlib import Path
from unittest import mock

SKILL = Path(__file__).resolve().parents[1] / "skills/wbs"
BCODE = SKILL.parents[1] / "bin/bcode"
MAIN = "{http://schemas.openxmlformats.org/spreadsheetml/2006/main}"
LINK = "{http://schemas.openxmlformats.org/officeDocument/2006/relationships}id"

TASKS = """# 쿠폰 적용

끝났다고 볼 조건: 합계가 줄어든다.

## 모든 작업에

- 새 문구는 두 언어로 쓴다

## 1. 규칙 (PR 1)

- [x] T1 쿠폰 할인 계산. 끝: 정액, 정률의 테스트가 통과한다
- [ ] T2 쿠폰 적용 API. 끝: 진짜 서버에 불러
  합계가 바뀐다. 선행 T1, X1

```
- [ ] 이것은 예제다
```

## 기다리는 것

- [ ] X1 안내 문구(기획)

## 범위 밖

- 쿠폰 발급
"""


def on(days):
    return (datetime.date.today() + datetime.timedelta(days=days)).isoformat()


def serial(days):
    return (datetime.date.today() - datetime.date(1899, 12, 30)).days + days


def schedule(**more):
    return {
        "off": {"weekdays": []},
        "tasks": {
            "T1": {"start": on(-6), "end": on(-5), "done": on(-3), "days": 1},
            "T2": {"start": on(-2), "end": on(-1), "days": 3},
            "X1": {"start": on(-6), "end": on(-2)},
        },
        **more,
    }


class Book:
    def __init__(self, path):
        with zipfile.ZipFile(path) as archive:
            self.parts = {name: archive.read(name).decode() for name in archive.namelist()}
        for text in self.parts.values():
            ElementTree.fromstring(text)
        for name, text in self.parts.items():
            for one in ElementTree.fromstring(text) if name.endswith(".rels") else ():
                # xl/_rels/workbook.xml.rels 에 적은 자리는 xl/ 에서 센다. 없는 파일을 가리키면 엑셀이 복구하자고 한다.
                there = posixpath.normpath(posixpath.join(posixpath.dirname(posixpath.dirname(name)), one.get("Target")))
                assert there.lstrip("/") in self.parts, f"{name} 가 없는 {there} 를 가리킨다"
        # 형식을 잘못 적은 부분은 엑셀이 버리거나 복구하자고 한다.
        told = {one.get("PartName"): one.get("ContentType") for one in ElementTree.fromstring(self.parts["[Content_Types].xml"]) if one.get("PartName")}
        kinds = {"theme": ".theme+xml", "sharedStrings.xml": ".sharedStrings+xml", "worksheets": ".worksheet+xml", "drawings": ".drawing+xml", "charts": ".chart+xml", "workbook.xml": ".main+xml", "styles.xml": ".styles+xml"}
        wanted = {"/" + name: kinds[name.split("/")[1]] for name in self.parts if name.startswith("xl/") and not name.endswith(".rels")} | {"/docProps/app.xml": ".extended-properties+xml", "/docProps/core.xml": ".core-properties+xml"}
        assert set(told) == set(wanted) and all(told[name].endswith(kind) for name, kind in wanted.items()), told
        for name, text in self.parts.items():
            # 시트에서 그림, 그림에서 그래프로 가는 번호가 그 파일의 연결에 있어야 한다.
            for link in ElementTree.fromstring(text) if name.endswith(".rels") else ():
                kind, target = link.get("Type").rsplit("/", 1)[1], link.get("Target")
                part = {"worksheet": "worksheets/", "drawing": "drawings/", "chart": "charts/", "styles": "styles.xml", "theme": "theme/", "sharedStrings": "sharedStrings.xml", "officeDocument": "workbook.xml", "core-properties": "core.xml", "extended-properties": "app.xml"}[kind]
                assert part in target, f"{name} 가 {target} 를 {kind} 라고 한다"
            links = self.parts.get(posixpath.join(posixpath.dirname(name), "_rels", posixpath.basename(name) + ".rels"), "<none/>")
            known = [link.get("Id") for link in ElementTree.fromstring(links)]
            used = {one.get(LINK) for one in ElementTree.fromstring(text).iter()}
            assert set(known) <= used or name == "xl/workbook.xml", f"{name} 가 연결 {known} 을 쓰지 않는다"
            for one in ElementTree.fromstring(text).iter():
                assert one.get(LINK) is None or one.get(LINK) in known, f"{name} 가 없는 연결 {one.get(LINK)} 를 가리킨다"
        targets = {one.get("Id"): one.get("Target") for one in ElementTree.fromstring(self.parts["xl/_rels/workbook.xml.rels"])}
        self.sheets, self.formulas, self.trees = {}, {}, {}
        words = ["".join(one.itertext()) for one in ElementTree.fromstring(self.parts["xl/sharedStrings.xml"]).iter(MAIN + "si")]
        for one in ElementTree.fromstring(self.parts["xl/workbook.xml"]).iter(MAIN + "sheet"):
            tree = ElementTree.fromstring(self.parts["xl/" + targets[one.get(LINK)]])
            cells, formulas = {}, {}
            for cell in tree.iter(MAIN + "c"):
                value = cell.find(MAIN + "v")
                if value is not None and value.text is not None:
                    cells[cell.get("r")] = words[int(value.text)] if cell.get("t") == "s" else value.text
                if cell.find(MAIN + "f") is not None:
                    formulas[cell.get("r")] = cell.find(MAIN + "f").text
            self.sheets[one.get("name")], self.formulas[one.get("name")], self.trees[one.get("name")] = cells, formulas, tree

    def rules(self, sheet):
        """조건부 서식의 (범위, 규칙). 이기는 차례다."""
        found = [(one.get("sqref"), rule) for one in self.trees[sheet].iter(MAIN + "conditionalFormatting") for rule in one.iter(MAIN + "cfRule")]
        return sorted(found, key=lambda one: int(one[1].get("priority")))

    def rows(self, sheet):
        """머리글의 이름으로 찾는 줄. 열의 자리가 바뀌어도 된다."""
        cells = self.sheets[sheet]
        heads = {re.sub("[0-9]", "", at): text for at, text in cells.items() if re.fullmatch("[A-Z]+1", at)}
        found = {}
        for at, text in cells.items():
            col, row = re.fullmatch("([A-Z]+)([0-9]+)", at).groups()
            found.setdefault(int(row), {})[heads.get(col)] = text
        return {row.get("WBS ID", row.get("ID")): row for number, row in found.items() if number > 1}


class WbsXlsx(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.home = Path(folder.name)
        self.out = self.home / "표.xlsx"

    def run_script(self, tasks=TASKS, plan=None):
        (self.home / "tasks.md").write_text(tasks, encoding="utf-8")
        args = [str(BCODE), "wbs", "xlsx", str(self.home / "tasks.md"), str(self.out)]
        if plan is not None:
            (self.home / "schedule.json").write_text(plan if isinstance(plan, str) else json.dumps(plan), encoding="utf-8")
            args.append(str(self.home / "schedule.json"))
        return subprocess.run(args, capture_output=True, text=True, encoding="utf-8")

    def make(self, tasks=TASKS, plan=None):
        done = self.run_script(tasks, plan)
        self.assertEqual(0, done.returncode, done.stderr)
        self.said = done.stdout
        return Book(self.out)

    def refused(self, why, tasks=TASKS, plan=None):
        done = self.run_script(tasks, plan)
        self.assertEqual(1, done.returncode, done.stdout)
        self.assertIn(why, done.stderr)
        self.assertNotIn("panicked", done.stderr)
        self.assertFalse(self.out.exists())

    def test_without_dates_every_task_is_there_and_no_date_is_made_up(self):
        book = self.make()
        self.assertEqual(["안내", "WBS", "외부대기_위험"], list(book.sheets))
        rows = book.rows("WBS")
        self.assertEqual({"T1", "T2", "X1"}, {name for name in rows if re.fullmatch("[TX][0-9]+", name)})
        self.assertEqual(("쿠폰 적용 API", "진짜 서버에 불러 합계가 바뀐다", "T1, X1", "대기"), tuple(rows["T2"][k] for k in ("작업 패키지", "끝났다고 볼 조건", "선행 작업", "상태")))
        self.assertEqual(("완료", "50"), (rows["T1"]["상태"], rows["T1"]["비중(%)"]))
        self.assertEqual("외부 대기", rows["X1"]["구분"])
        self.assertNotIn("시작", book.sheets["WBS"].values())
        guide = " ".join(book.sheets["안내"].values())
        for words in ("합계가 줄어든다", "새 문구는 두 언어로 쓴다", "쿠폰 발급"):
            self.assertIn(words, guide)
        self.assertEqual([str(self.out), "작업 2개, 기다리는 것 1개, 끝난 것 1개", "시트 안내, WBS, 외부대기_위험", "시작과 끝이 없어 일정표를 만들지 않았다"], self.said.splitlines())

    def test_with_dates_the_plan_and_the_progress_are_counted(self):
        book = self.make(plan=schedule(milestones={on(-1): "출시"}))
        self.assertEqual([str(self.out), "작업 2개, 기다리는 것 1개, 끝난 것 1개", "시트 안내, WBS, 일정표, 외부대기_위험"], self.said.splitlines(), "숨긴 시트는 알리지 않는다")
        rows = book.rows("WBS")
        self.assertEqual((str(serial(-6)), str(serial(-5)), str(serial(-3)), "25", "2"), tuple(rows["T1"][k] for k in ("시작", "완료 예정일", "실제 완료일", "비중(%)", "지연(일)")))
        self.assertEqual("1", rows["T2"]["지연(일)"])
        times = book.sheets["일정표"]
        self.assertEqual({"계획": "1", "실제": "0.25", "차이": "-0.75", "늦은 일": "3"}, {times[f"A{n}"]: times[f"B{n}"] for n in range(4, 8)})
        self.assertIn("출시", times.values())
        self.assertIn("xl/charts/chart1.xml", book.parts)
        self.assertEqual({"일정표": 1, "WBS": 0}, {name: len(list(book.trees[name].iter(MAIN + "drawing"))) for name in ("일정표", "WBS")})
        self.assertEqual(["0", "0.25", "0.25", "0.25", "0.25", "1"], [book.sheets["진척계산"][f"C{n}"] for n in range(2, 8)])
        self.assertEqual(["0", "0", "0", "0.25", "0.25", "0.25"], [book.sheets["진척계산"][f"D{n}"] for n in range(2, 8)])
        self.assertEqual(("0.25", "0.25"), tuple(book.sheets["진척계산"][f"D{n}"] for n in (7, 8)), "오늘까지는 센다")
        ahead = [cell for cell in book.trees["진척계산"].iter(MAIN + "c") if cell.get("r").startswith("D") and int(cell.get("r")[1:]) > 8]
        self.assertEqual({("e", "#N/A")}, {(cell.get("t"), cell.find(MAIN + "v").text) for cell in ahead}, "오지 않은 날의 실제는 그리지 않는다")
        self.assertIn('hidden', re.search('<sheet name="진척계산"[^>]*>', book.parts["xl/workbook.xml"])[0])

    def test_a_task_under_way_is_shown_so_before_it_is_counted_again(self):
        plan = schedule()
        plan["tasks"]["T2"]["status"] = "진행"
        times = self.make(plan=plan).sheets["일정표"]
        self.assertEqual(("완료", "진행"), (times["C16"], times["C17"]))

    def test_dates_typed_into_the_book_change_the_schedule(self):
        """완료일을 적으면 바뀌어야 하는 칸이 값이 아니라 WBS 시트를 읽는 수식이다."""
        book = self.make(plan=schedule())
        self.assertTrue(all(at in book.formulas["일정표"] for at in ("B4", "B5", "B7", "C16", "G16", "G17")))
        self.assertIn("WBS!", book.formulas["일정표"]["G17"])
        self.assertIn('fullCalcOnLoad="1"', book.parts["xl/workbook.xml"])
        lists = [one.get("type") for one in book.trees["WBS"].iter(MAIN + "dataValidation")]
        self.assertEqual(["custom", "date", "list"], sorted(lists))
        at = {text: re.sub("[0-9]", "", cell) for cell, text in book.sheets["WBS"].items() if re.fullmatch("[A-Z]+1", cell)}
        self.assertEqual({"list": f"{at['상태']}2:{at['상태']}6", "custom": f"{at['공수(일)']}2:{at['공수(일)']}6", "date": f"{at['실제 완료일']}2:{at['실제 완료일']}6"}, {one.get("type"): one.get("sqref") for one in book.trees["WBS"].iter(MAIN + "dataValidation")})
        states = next(one for one in book.trees["WBS"].iter(MAIN + "dataValidation") if one.get("type") == "list")
        self.assertEqual('"대기,진행,검토,완료,보류,확인 필요"', states.find(MAIN + "formula1").text)
        self.assertEqual(f"A1:{at['지연(일)']}6", next(book.trees["WBS"].iter(MAIN + "autoFilter")).get("ref"), "정렬할 때 모든 줄과 열이 함께 움직인다")
        date = next(one for one in book.trees["WBS"].iter(MAIN + "dataValidation") if one.get("type") == "date")
        self.assertEqual(("between", "TODAY()"), (date.get("operator", "between"), date.find(MAIN + "formula2").text), "앞으로 끝낼 날은 완료일이 아니다")
        self.assertEqual("2000-01-01", (datetime.date(1899, 12, 30) + datetime.timedelta(days=int(date.find(MAIN + "formula1").text))).isoformat())

    def test_bars_are_not_drawn_on_days_off(self):
        book = self.make(plan=schedule(off={"weekdays": [], "dates": [on(-4)]}))
        areas = {area for area, _ in book.rules("일정표") if area.startswith("H15")}
        self.assertEqual({"H15:I19 K15:AB19"}, areas)

    def test_every_kind_of_bar_has_its_own_color(self):
        book = self.make(plan=schedule())
        rules = [rule for area, rule in book.rules("일정표") if area.startswith("H15")]
        looks = ElementTree.fromstring(book.parts["xl/styles.xml"]).find(MAIN + "dxfs")
        colors = [looks[int(rule.get("dxfId"))].find(f"{MAIN}fill/{MAIN}patternFill/{MAIN}bgColor").get("rgb") for rule in rules]
        self.assertEqual((6, 6), (len(colors), len(set(colors))), colors)
        # 막대의 색은 위의 설명에 칠한 색과 같다.
        styles = ElementTree.fromstring(book.parts["xl/styles.xml"])
        fills, kinds = styles.find(MAIN + "fills"), styles.find(MAIN + "cellXfs")
        cells = {cell.get("r"): cell for cell in book.trees["일정표"].iter(MAIN + "c")}
        legend = {}
        for row in range(3, 9):
            fill = fills[int(kinds[int(cells[f"C{row}"].get("s"))].get("fillId"))]
            legend[book.sheets["일정표"][f"D{row}"].split(" (")[0]] = fill.find(f"{MAIN}patternFill/{MAIN}fgColor").get("rgb")
        self.assertEqual([legend[name] for name in ("완료", "예정일을 넘겨 일한 기간", "외부 대기", "밀림", "진행 중", "계획")], colors)
        self.assertIn("ISNUMBER($G15)", rules[0].find(MAIN + "formula").text)
        self.assertIn("$F15<TODAY()", rules[3].find(MAIN + "formula").text)

    def test_the_share_is_split_by_working_days_when_no_effort_is_given(self):
        plan = schedule(off={"weekdays": [], "dates": [on(-4)]})
        plan["tasks"] = {"T1": {"start": on(-9), "end": on(-7), "done": on(-7)}, "T2": {"start": on(-5), "end": on(-3)}}
        rows = self.make(plan=plan).rows("WBS")
        self.assertEqual(("60", "40"), (rows["T1"]["비중(%)"], rows["T2"]["비중(%)"]))

    def test_a_long_plan_has_one_column_a_week(self):
        plan = schedule()
        plan["tasks"]["T2"]["end"] = on(200)
        book = self.make(plan=plan)
        weeks = [text for at, text in book.sheets["일정표"].items() if re.fullmatch("[A-Z]+13", at) and text]
        self.assertTrue(30 < len(weeks) < 38 and set(weeks) == {"주"}, weeks)
        progress = book.sheets["진척계산"]
        self.assertEqual("1", progress[f"C{len(weeks) + 1}"])
        bars = [rule.find(MAIN + "formula").text for area, rule in book.rules("일정표") if area.startswith("H15")]
        # 주의 가운데에 시작하고 끝나는 작업도 그 주에 보인다.
        self.assertEqual("AND(ISNUMBER($E15),ISNUMBER($F15),H$12<=$F15,H$12+6>=$E15)", bars[-1])
        self.assertRegex(book.formulas["진척계산"]["C2"], r'^ROUND\(SUMIFS\(.*,"<="&A2\)/100,4\)$')
        # 계획은 예정일로, 실제는 완료일로 센다.
        column = {name: at.rstrip("1") for at, name in book.sheets["WBS"].items() if re.fullmatch("[A-Z]+1", at)}
        for cell, head in (("C2", "완료 예정일"), ("D2", "실제 완료일")):
            self.assertIn(f"WBS!${column[head]}$2:", book.formulas["진척계산"][cell])
        # 한 칸은 월요일에 시작하고, 그 주의 일요일까지 끝난 것을 더한다. 1899-12-30 은 토요일이다.
        self.assertEqual({1}, {int(progress[f"A{row}"]) % 7 for row in range(2, len(weeks) + 2)})
        self.assertRegex(book.formulas["진척계산"]["D2"], r'^IF\(A2-6>TODAY\(\),NA\(\),ROUND\(SUMIFS\(.*,"<="&A2\)/100,4\)\)$')

    def test_requirements_without_a_task_stand_out(self):
        book = self.make(plan={"requirements": [{"item": "A", "tasks": ["T1"]}, {"item": "B"}], "risks": [{"id": "R1", "text": "늦어진다"}]})
        self.assertEqual(("T1", "없음"), (book.sheets["요구사항_대응"]["D2"], book.sheets["요구사항_대응"]["D3"]))
        self.assertEqual({"X1", "R1"}, set(book.rows("외부대기_위험")))
        self.assertEqual("T2", book.rows("외부대기_위험")["X1"]["영향 작업"])

    def test_milestones_of_one_week_all_fit(self):
        monday = datetime.date.today() + datetime.timedelta(days=70 - datetime.date.today().weekday())
        plan = schedule(milestones={(monday + datetime.timedelta(days=n)).isoformat(): name for n, name in enumerate(("기획", "개발", "심사", "검수", "배포"))})
        plan["tasks"]["T2"]["end"] = on(200)
        book = self.make(plan=plan)
        times = book.sheets["일정표"]
        named = next(at for at, text in times.items() if text == "기획\n개발\n심사\n검수\n배포")
        self.assertRegex(named, "^[A-Z]+14$")
        self.assertEqual(str((monday - datetime.date(1899, 12, 30)).days), times[named[:-2] + "12"], "그 주의 칸이다")
        height = next(float(row.get("ht")) for row in book.trees["일정표"].iter(MAIN + "row") if row.get("r") == "14")
        self.assertGreaterEqual(height, 5 * 12)
        self.out.unlink()
        plan["milestones"] = dict.fromkeys(plan["milestones"], "아주 긴 이름의 이정표" * 5)
        for tree in self.make(plan=plan).trees.values():
            self.assertLessEqual(max(float(row.get("ht")) for row in tree.iter(MAIN + "row")), 409, "엑셀이 받는 높이")

    def test_an_error_name_is_a_word_when_a_person_wrote_it(self):
        book = self.make(plan={"tasks": {"T1": {"output": "#N/A"}}})
        self.assertEqual("#N/A", book.rows("WBS")["T1"]["산출물"])
        self.assertEqual([], [cell.get("r") for cell in book.trees["WBS"].iter(MAIN + "c") if cell.get("t") == "e"])
        self.out.unlink()
        times = self.make(TASKS.replace("쿠폰 할인 계산", "#N/A"), schedule()).trees["일정표"]
        self.assertEqual([], [cell.get("r") for cell in times.iter(MAIN + "c") if cell.get("t") == "e"])

    def test_odd_letters_stay_text(self):
        book = self.make(TASKS.replace("쿠폰 할인 계산", '=1+1 <b> & "따옴표" \x07'))
        self.assertEqual('=1+1 <b> & "따옴표"', book.rows("WBS")["T1"]["작업 패키지"].strip())
        self.assertEqual({}, book.formulas["WBS"])

    def test_the_examples_in_the_skill_work_together(self):
        block = lambda path, lang: re.search(f"^( *)```{lang}\n(.*?)^ *```", (SKILL / path).read_text(encoding="utf-8"), re.S | re.M)
        tasks = block("SKILL.md", "markdown")
        tasks = re.sub(f"^{tasks[1]}", "", tasks[2], flags=re.M)
        book = self.make(tasks, block("references/xlsx.md", "json")[2])
        self.assertEqual(["안내", "WBS", "일정표", "진척계산", "요구사항_대응", "외부대기_위험"], list(book.sheets))
        rows = book.rows("WBS")
        self.assertEqual({"T1", "T2", "T3", "X1"}, {name for name in rows if re.fullmatch("[TX][0-9]+", name)})
        guide = book.sheets["안내"]
        told = {text: guide.get("B" + at[1:]) for at, text in guide.items() if at.startswith("A")}
        self.assertEqual(("2027-01-04", "2027-01-04 ~ 2027-01-15"), (told.get("작성"), told.get("기간")))
        shown = lambda name, *heads: tuple(rows[name].get(head, "") for head in heads)
        self.assertEqual(("BE", "대기", "계산 코드", "PAY-01", "2"), shown("T1", "담당", "상태", "산출물", "관련 요구사항", "공수(일)"))
        self.assertEqual(("FE", "T2", "3"), shown("T3", "담당", "선행 작업", "공수(일)"))
        waits = book.rows("외부대기_위험")
        self.assertEqual(("T3", "임시 문구로 먼저 만든다", "대기"), tuple(waits["X1"][head] for head in ("영향 작업", "대응", "상태")))
        self.assertEqual(("심사가 늦어질 수 있다", "T2", "매주 확인한다", "2027-01-04", "진행"), tuple(waits["R1"][head] for head in ("내용", "영향 작업", "대응", "확인일", "상태")))

    def test_the_weekend_is_off_unless_told(self):
        plan = {"tasks": {"T1": {"start": "2027-01-08", "end": "2027-01-11"}, "T2": {"start": "2027-01-12", "end": "2027-01-12"}}}
        tasks = TASKS.replace("[x]", "[ ]")
        self.assertEqual("2", self.make(tasks, plan).rows("WBS")["T1"]["공수(일)"])
        self.out.unlink()
        plan["tasks"]["T2"]["end"] = "2027-01-16"
        self.refused("쉬는 날", tasks, plan)

    def test_a_wait_that_ended_has_its_day(self):
        plan = schedule()
        self.refused("X1 는 끝난 작업이다", TASKS.replace("[ ] X1", "[x] X1"), plan)

    def test_a_requirement_nobody_answers_is_red(self):
        rows = self.make(plan={"requirements": [{"item": "PAY-01 ", "text": "만료일"}], "tasks": {"T1": {"requirement": "PAY-01"}}}).sheets["요구사항_대응"]
        self.assertEqual(1, sum(text.strip() == "PAY-01" for text in rows.values()), "빈칸이 붙은 이름도 같은 요구사항이다")
        self.out.unlink()
        book = self.make(plan={"requirements": [{"item": "PAY-02"}]})
        self.assertIn("없음", book.sheets["요구사항_대응"].values())
        rules = [rule.find(MAIN + "formula").text for rule in book.trees["요구사항_대응"].iter(MAIN + "cfRule")]
        self.assertIn('D2="없음"', rules)
        red = next(rule for rule in book.trees["요구사항_대응"].iter(MAIN + "cfRule") if rule.find(MAIN + "formula").text == 'D2="없음"')
        styles = ElementTree.fromstring(book.parts["xl/styles.xml"])
        color = styles.find(f"{MAIN}dxfs")[int(red.get("dxfId"))].find(f"{MAIN}font/{MAIN}color").get("rgb")
        self.assertEqual("FFC0392B", color)

    def test_markdown_ends_a_part_where_a_reader_sees_it_end(self):
        """작업이 말없이 빠지거나 범위 밖으로 가는 모양들이다."""
        out = "## 범위 밖\n\n- 쿠폰 발급\n"
        for name, tasks in {
            "굵게 쓴 밑줄 제목": TASKS + "\n**출시**\n---\n\n- [ ] T3 배포\n",
            "두 줄로 쓴 밑줄 제목": TASKS + "\n새로 추가한\n기능\n---\n\n- [ ] T3 배포\n",
            "목록과 함께 끝난 코드": TASKS.replace("- [ ] X1", "- [ ] T3 배포\n  ```\n  a\n- [ ] X1"),
            "작업마다 연 코드": TASKS.replace("- [ ] X1", "- [ ] T4 앞\n  ```\n  a\n- [ ] T3 배포\n  ```\n  b\n- [ ] X1"),
            "파일의 끝까지 연 목록의 코드": TASKS.replace("- [ ] X1", "- [ ] T3 배포\n- [ ] X1") + "\n  ```\n  - [ ] T9 예제\n",
            "탭으로 쓴 목록": TASKS.replace("- [ ] X1 안내 문구(기획)", "-\t[ ] X1 안내 문구(기획)\n\n\t  - [ ] T3 배포"),
            "바로 이은 작은 제목": TASKS.replace("선행 T1, X1\n", "선행 T1, X1\n### 나중\n- [ ] T3 배포\n"),
        }.items():
            with self.subTest(name):
                self.assertIn(out, tasks)
                rows = self.make(tasks).rows("WBS")
                self.assertEqual(("배포", "T1, X1"), (rows["T3"]["작업 패키지"], rows["T2"]["선행 작업"]))
                self.assertIn("X1", rows)
                self.out.unlink()
        for title in ("범위 밖 - 다음 버전", "범위 밖, 나중", "범위 밖 — 나중"):
            with self.subTest(title):
                self.assertNotIn("T3", self.make(TASKS.replace("## 범위 밖\n", f"## {title}\n\n- [ ] T3 배포\n")).rows("WBS"))
                self.out.unlink()

    def test_a_wait_that_is_quoted_is_not_a_wait(self):
        row = self.make(TASKS.replace("정률의 테스트가", "`선행 T9` 를 막는 테스트가").replace("쿠폰 할인 계산", "`선행 T9` 막기")).rows("WBS")["T1"]
        self.assertEqual("선행 T9 막기", row["작업 패키지"])
        self.assertEqual("정액, 선행 T9 를 막는 테스트가 통과한다", row["끝났다고 볼 조건"])
        self.assertFalse(row.get("선행 작업"))

    def test_a_character_nobody_sees_does_not_hide_a_task(self):
        self.refused("작업 번호와 같다", TASKS.replace("## 기다리는 것", "## T\x071"))

    def test_only_waits_left_is_not_the_end(self):
        tasks = "# 심사\n\n## 기다리는 것\n\n- [{}] X1 고객 승인\n"
        plan = {"off": {"weekdays": []}, "tasks": {"X1": {"start": on(-3), "end": on(3)}}}
        book = self.make(tasks.format(" "), plan)
        self.assertEqual("외부 대기만 남았다", book.sheets["일정표"]["B8"])
        self.assertIn('"X*"', book.formulas["일정표"]["B8"])
        self.out.unlink()
        plan["tasks"]["X1"]["done"] = on(-1)
        self.assertEqual("모든 작업을 끝냈다", self.make(tasks.format("x"), plan).sheets["일정표"]["B8"])
        self.out.unlink()
        plan = schedule()
        plan["tasks"]["T2"]["done"] = on(-1)
        for wait in (plan["tasks"]["X1"], {}):
            plan["tasks"]["X1"] = wait
            with self.subTest(wait):
                self.assertEqual("외부 대기만 남았다", self.make(TASKS.replace("[ ] T2", "[x] T2"), plan).sheets["일정표"]["B8"])
                self.out.unlink()

    def test_the_gap_is_rounded_as_it_is_shown(self):
        tasks = "# 가\n\n## 나\n\n- [x] T1 가\n- [ ] T2 나\n- [ ] T3 다\n"
        plan = {"off": {"weekdays": []}, "tasks": {"T1": {"start": on(-3), "end": on(-3), "done": on(-3), "days": 23}, "T2": {"start": on(-2), "end": on(-1), "days": 4}, "T3": {"start": on(1), "end": on(2), "days": 14}}}
        self.assertEqual("계획보다 9.8%p 늦다", self.make(tasks, plan).sheets["일정표"]["B8"])

    def test_a_week_that_is_all_off_has_no_bar(self):
        monday = datetime.date(2027, 3, 1)
        days = [(monday + datetime.timedelta(days=n)).isoformat() for n in range(5)]
        # 월요일만 쉬는 주에는 막대가 있다.
        plan = {"off": {"dates": days + ["2027-03-15"]}, "tasks": {"T1": {"start": "2027-01-04", "end": "2027-04-30"}, "T2": {"start": "2027-05-03", "end": "2027-05-31"}}}
        book = self.make(TASKS.replace("[x]", "[ ]"), plan)
        cells = book.sheets["일정표"]
        number = lambda name: functools.reduce(lambda sofar, one: sofar * 26 + ord(one) - 64, name, 0)
        week = lambda when: next(number(re.sub("[0-9]", "", at)) for at, text in cells.items() if re.fullmatch("[A-Z]+12", at) and text == str((when - datetime.date(1899, 12, 30)).days))
        painted = set()
        for areas, _ in book.rules("일정표"):
            for area in areas.split():
                if re.match("[A-Z]+15:", area) and not area.startswith("D"):
                    first, last = (number(re.sub("[0-9]", "", at)) for at in area.split(":"))
                    painted |= set(range(first, last + 1))
        self.assertNotIn(week(monday), painted)
        self.assertIn(week(monday + datetime.timedelta(days=14)), painted)

    def test_the_week_counts_what_was_done_in_it(self):
        today = datetime.date.today()
        begun = today - datetime.timedelta(days=today.weekday() + 7)
        at = lambda days: (begun + datetime.timedelta(days=days)).isoformat()
        plan = {"off": {"weekdays": []}, "tasks": {"T1": {"start": at(0), "end": at(2), "done": at(2), "days": 1}, "T2": {"start": at(3), "end": at(120), "days": 3}}}
        cells = self.make(plan=plan).sheets["진척계산"]
        self.assertEqual("0.25", cells["D2"], "그 주의 수요일에 끝낸 것도 센다")

    def test_a_week_does_not_count_the_next_one(self):
        today = datetime.date.today()
        begun = today - datetime.timedelta(days=today.weekday() + 14)
        at = lambda days: (begun + datetime.timedelta(days=days)).isoformat()
        sunday = serial((begun - today).days + 6)
        plan = {"off": {"weekdays": []}, "tasks": {"T1": {"start": at(0), "end": at(7), "done": at(7), "days": 1}, "T2": {"start": at(8), "end": at(120), "days": 3}}}
        cells = self.make(plan=plan).sheets["진척계산"]
        self.assertEqual([(str(sunday), "0", "0"), (str(sunday + 7), "0.25", "0.25")], [tuple(cells[f"{col}{row}"] for col in "ACD") for row in (2, 3)])

    def test_the_first_day_is_drawn_as_a_point(self):
        """하루치만 있으면 선이 없다. 계획은 여러 날이라 선이 있다."""
        plan = {"off": {"weekdays": []}, "tasks": {"T1": {"start": on(0), "end": on(0), "done": on(0)}, "T2": {"start": on(1), "end": on(5)}}}
        chart = self.make(plan=plan).parts["xl/charts/chart1.xml"]
        self.assertEqual(["none", "circle"], re.findall('<c:symbol val="(.*?)"/>', chart))
        self.out.unlink()
        plan["tasks"]["T1"] = {"start": on(-1), "end": on(-1), "done": on(-1)}
        self.assertNotIn("circle", self.make(plan=plan).parts["xl/charts/chart1.xml"], "이틀째부터는 선이 있다")

    def test_the_state_that_was_wiped_is_told(self):
        book = self.make(plan=schedule())
        rules = {rule.find(MAIN + "formula").text: rule.get("dxfId") for rule in book.trees["WBS"].iter(MAIN + "cfRule")}
        wiped = next(id for text, id in rules.items() if text.endswith('="")') and "<>" in text)
        missing = next(id for text, id in rules.items() if text.endswith('="완료")'))
        self.assertEqual(missing, wiped, "글자가 없는 칸은 바탕을 칠한다")

    def test_a_task_that_was_dropped_is_not_counted(self):
        dropped = TASKS.replace("- 쿠폰 발급", "- 쿠폰 발급\n- [ ] T3 쿠폰 선물. 하지 않기로 했다")
        book = self.make(dropped)
        self.assertNotIn("T3", book.rows("WBS"))
        self.assertIn("T3 쿠폰 선물", book.sheets["안내"]["B" + next(at[1:] for at, text in book.sheets["안내"].items() if text == "범위 밖")])

    def test_a_group_about_what_is_outside_is_still_a_group(self):
        self.assertIn("T3", self.make(TASKS.replace("## 범위 밖", "## 범위 밖 요청 차단 (PR 2)\n\n- [ ] T3 거절한다\n\n## 3. 범위 밖(다음에)")).rows("WBS"))

    def test_the_lines_of_a_task_are_read_as_markdown_reads_them(self):
        """떨어져 있어도 들여 썼으면, 들여 쓰지 않았어도 바로 이어졌으면 그 작업의 글이다."""
        for written in ("합계가 바뀐다\n\n  선행 T1, X1", "합계가 바뀐다.\n선행 T1, X1", "합계가 바뀐다\n\n  - 선행 T1, X1"):
            with self.subTest(written):
                self.out.unlink(missing_ok=True)
                self.assertEqual("T1, X1", self.make(TASKS.replace("합계가 바뀐다. 선행 T1, X1", written)).rows("WBS")["T2"]["선행 작업"])
        self.out.unlink()
        book = self.make(TASKS.replace("합계가 바뀐다. 선행 T1, X1", "합계가 바뀐다\n- 메모\n이어진 메모"))
        self.assertEqual("진짜 서버에 불러 합계가 바뀐다", book.rows("WBS")["T2"]["끝났다고 볼 조건"])

    def test_headings_are_read_as_markdown_reads_them(self):
        closed = self.make(TASKS.replace("## 범위 밖\n", "## 범위 밖 ##\n\n- [ ] T8 취소했다\n"))
        self.assertNotIn("T8", closed.rows("WBS"))
        self.out.unlink()
        lined = self.make(TASKS + "\n---\n\n새로 추가한 일\n---\n\n- [ ] T9 배포\n")
        self.assertIn("T9", lined.rows("WBS"))
        self.assertIn("새로 추가한 일", lined.sheets["WBS"].values())
        self.out.unlink()
        after = self.make(TASKS + "\n# 다음 단계\n\n- [ ] T9 배포\n")
        self.assertIn("T9", after.rows("WBS"))
        self.assertIn("다음 단계", after.sheets["WBS"].values())
        self.assertNotIn("---", " ".join(lined.sheets["안내"].values()))

    def test_an_example_written_as_indented_code_is_not_a_task(self):
        for written in ("## 1. 규칙 (PR 1)\n\n    - [ ] T9 예시\n    - [ ] T8 예시\n", "## 1. 규칙 (PR 1)\n\n- [ ] T7 진짜\n\n      - [ ] T9 예시\n", "## 앞\n- [ ] T7 진짜\n## 1. 규칙 (PR 1)\n\n    - [ ] T9 예시\n"):
            with self.subTest(written):
                self.out.unlink(missing_ok=True)
                rows = self.make(TASKS.replace("## 1. 규칙 (PR 1)\n", written)).rows("WBS")
                self.assertTrue({"T1", "T2"} <= set(rows) and not {"T8", "T9"} & set(rows), rows)
        self.out.unlink()
        self.assertIn("T9", self.make(TASKS.replace("## 기다리는 것", "    - [ ] T9 안쪽 작업\n\n## 기다리는 것").replace("선행 T1, X1\n\n```\n- [ ] 이것은 예제다\n```\n", "선행 T1, X1\n")).rows("WBS"))

    def test_a_box_is_read_however_it_is_spaced(self):
        for written in ("-  [ ] T2", "* [ ]  T2", "1. [ ] T2", "- [ ] **T2**"):
            with self.subTest(written):
                self.out.unlink(missing_ok=True)
                self.assertIn("T2", self.make(TASKS.replace("- [ ] T2", written)).rows("WBS"))
        self.out.unlink()
        guide = self.make(TASKS.replace("- 새 문구는", "- [문구](a.md) 새 문구는")).sheets["안내"].values()
        self.assertTrue(any("문구(a.md) 새 문구는" in text for text in guide), guide)
        self.out.unlink()
        self.assertEqual("T1, X1", self.make(TASKS.replace("선행 T1, X1", "선행 `T1`, `X1`")).rows("WBS")["T2"]["선행 작업"])

    def test_a_finished_task_may_keep_the_state_it_had(self):
        plan = schedule()
        plan["tasks"]["T1"]["status"] = "진행"
        self.assertEqual("완료", self.make(plan=plan).rows("WBS")["T1"]["상태"])

    def test_a_late_finish_still_has_a_place(self):
        """마지막 예정일보다 늦게 끝낸 날을 엑셀에 적어도 막대와 그래프에 나온다."""
        dates = [int(text) for at, text in self.make(plan=schedule()).sheets["일정표"].items() if re.fullmatch("[A-Z]+12", at) and text.isdigit()]
        self.assertEqual(serial(14), max(dates))
        done = schedule()
        done["tasks"]["T2"]["done"] = on(-1)
        done["tasks"]["X1"]["done"] = on(-1)
        self.out.unlink()
        everything = self.make(TASKS.replace("[ ] T2", "[x] T2").replace("[ ] X1", "[x] X1"), done)
        self.assertEqual(serial(-1), max(int(text) for at, text in everything.sheets["일정표"].items() if re.fullmatch("[A-Z]+12", at) and text.isdigit()))
        self.assertEqual("모든 작업을 끝냈다", everything.sheets["일정표"]["B8"])

    def test_the_formulas_read_the_right_cells(self):
        """엑셀이 다시 계산할 때 보는 칸. 수식이 적힌 것만 보면 틀린 칸을 읽어도 모른다."""
        book = self.make(plan=schedule())
        at = {text: re.sub("[0-9]", "", cell) for cell, text in book.sheets["WBS"].items() if re.fullmatch("[A-Z]+1", cell)}
        area = lambda name: f"WBS!${at[name]}$2:${at[name]}$6"
        total = lambda which, until: f'ROUND(SUMIFS({area("비중(%)")},{area(which)},"<="&{until})/100,4)'
        times, progress = book.formulas["일정표"], book.formulas["진척계산"]
        self.assertEqual((total("완료 예정일", "B3"), total("실제 완료일", "B3"), "B5-B4", f'COUNTIF({area("지연(일)")},">0")'), tuple(times[f"B{n}"] for n in range(4, 8)))
        self.assertEqual("TODAY()", times["B3"])
        shown, first = (datetime.date.today() + datetime.timedelta(days=n) for n in (14, -6))
        self.assertEqual(
            f'IF(COUNTIF({area("실제 완료일")},">"&DATE({shown.year},{shown.month},{shown.day}))+COUNTIF({area("실제 완료일")},"<"&DATE({first.year},{first.month},{first.day}))>0,"완료일이 일정표의 날짜를 벗어났다. 엑셀을 새로 만든다",'
            f'IF(COUNTIFS({area("WBS ID")},"T*",{area("완료 예정일")},">0",{area("실제 완료일")},"<="&B3)=COUNTIFS({area("WBS ID")},"T*",{area("완료 예정일")},">0"),'
            f'IF(COUNTIFS({area("WBS ID")},"X*",{area("실제 완료일")},">0",{area("실제 완료일")},"<="&B3)=1,"모든 작업을 끝냈다","외부 대기만 남았다"),IF(COUNTIFS({area("WBS ID")},"T*",{area("완료 예정일")},">0",{area("공수(일)")},">0")<COUNTIFS({area("WBS ID")},"T*",{area("완료 예정일")},">0"),"공수가 빈 작업이 있다. WBS 시트의 붉은 칸을 채운다",'
            'IF(B5>=B4,"계획대로 가고 있다","계획보다 "&TEXT(ROUND(B4-B5,4)*100,"0.0")&"%p 늦다"))))',
            times["B8"],
        )
        found = lambda name, here: f'INDEX({area(name)},MATCH({here},{area("WBS ID")},0))'
        shows = lambda name, here: f'IF({found(name, here)}="","",{found(name, here)})'
        state = lambda here: f'IF({found("실제 완료일", here)}<>"","완료",IF({found("상태", here)}="완료","완료일 없음",{found("상태", here)}))'
        for row in range(2, max(int(at[1:]) for at in progress) + 1):
            self.assertEqual((total("완료 예정일", f"A{row}"), f'IF(A{row}>TODAY(),NA(),{total("실제 완료일", f"A{row}")})'), (progress[f"C{row}"], progress[f"D{row}"]))
        for row, task in ((16, "T1"), (17, "T2"), (19, "X1")):
            self.assertEqual(task, book.sheets["일정표"][f"A{row}"])
            self.assertEqual(state(f"$A{row}"), times[f"C{row}"])
            for col, name in zip("BDEFG", ("작업 패키지", "지연(일)", "시작", "완료 예정일", "실제 완료일")):
                self.assertEqual(shows(name, f"$A{row}"), times[f"{col}{row}"])
            # 다시 계산하지 않는 미리보기에서도 WBS 시트와 같은 값이 보인다.
            for col, name in zip("BCDEFG", ("작업 패키지", "상태", "지연(일)", "시작", "완료 예정일", "실제 완료일")):
                self.assertEqual(book.rows("WBS")[task].get(name) or None, book.sheets["일정표"].get(f"{col}{row}") or None, (task, name))
        effort = at["공수(일)"]
        whole = f'SUMIFS({effort}$2:{effort}$6,A$2:A$6,"T*",B$2:B$6,"?*")'
        self.assertEqual(f'IF({whole}=0,0,{effort}3*100/{whole})', book.formulas["WBS"][f"{at['비중(%)']}3"])
        end, done = f"{at['완료 예정일']}3", f"{at['실제 완료일']}3"
        self.assertEqual(f'IF(NOT(ISNUMBER({end})),"",IF({done}="",IF(TODAY()>{end},TODAY()-{end},""),{done}-{end}))', book.formulas["WBS"][f"{at['지연(일)']}3"])
        self.assertNotIn(f"{at['비중(%)']}6", book.formulas["WBS"], "기다리는 일은 비중을 세지 않는다")
        self.assertEqual({"E2": shows("실제 완료일", "$A2"), "F2": state("$A2")}, book.formulas["외부대기_위험"])
        rules = {area: rule.find(MAIN + "formula").text for area, rule in book.rules("WBS")}
        self.assertEqual(f'AND(LEFT($A2,1)="T",$B2<>"",N({effort}2)<=0)', rules[f"{effort}2:{effort}6"])
        done, state = at["실제 완료일"], at["상태"]
        self.assertEqual((f'AND({done}2<>"",{state}2<>"완료")', f'AND({done}2="",{state}2="완료")'), (rules[f"{state}2:{state}6"], rules[f"{done}2:{done}6"]))
        chart = [one.replace("'", "") for one in re.findall("<c:f>(.*?)</c:f>", book.parts["xl/charts/chart1.xml"])]
        last = max(int(at[1:]) for at in book.sheets["진척계산"])
        self.assertEqual([f"진척계산!{one}" for one in ("$C$1", f"$B$2:$B${last}", f"$C$2:$C${last}", "$D$1", f"$B$2:$B${last}", f"$D$2:$D${last}")], chart)
        first = datetime.date(1899, 12, 30) + datetime.timedelta(days=int(book.sheets["진척계산"]["A2"]))
        self.assertEqual(f"{first.month}/{first.day}", book.sheets["진척계산"]["B2"])
        self.assertEqual(("계획 누적", "실제 누적"), tuple(book.sheets["진척계산"][at] for at in ("C1", "D1")))
        planned = "ISNUMBER($E15),ISNUMBER($F15),H$12<=$F15,H$12>=$E15"
        bars = [rule.find(MAIN + "formula").text for area, rule in book.rules("일정표") if area.startswith("H15")]
        self.assertEqual(
            [
                f"AND({planned},ISNUMBER($G15))",
                "AND(ISNUMBER($F15),ISNUMBER($G15),H$12>$F15,H$12<=$G15)",
                f'AND({planned},LEFT($A15,1)="X")',
                f"AND({planned},$F15<TODAY())",
                f'AND({planned},$C15="진행")',
                f"AND({planned})",
            ],
            bars,
        )

    def test_what_needs_a_look_is_red(self):
        """늦은 것은 붉고, 제때 끝낸 것은 푸르다. 앞의 규칙이 맞으면 뒤의 색이 덮지 않는다."""
        book = self.make(plan=schedule())
        looks = ElementTree.fromstring(book.parts["xl/styles.xml"]).find(MAIN + "dxfs")
        ink = lambda rule: looks[int(rule.get("dxfId"))].find(f"{MAIN}font/{MAIN}color")
        rules = {(sheet, area, rule.find(MAIN + "formula").text): ink(rule) for sheet in ("WBS", "일정표") for area, rule in book.rules(sheet)}
        late = next(re.sub("[0-9]", "", cell) for cell, text in book.sheets["WBS"].items() if text == "지연(일)")
        red = rules["일정표", "B6", "B6<0"].get("rgb")
        self.assertEqual(red, rules["WBS", f"{late}2:{late}6", f"AND(ISNUMBER({late}2),{late}2>0)"].get("rgb"))
        self.assertNotEqual(red, rules["WBS", f"{late}2:{late}6", f"AND(ISNUMBER({late}2),{late}2<=0)"].get("rgb"))
        self.assertEqual(red, rules["일정표", "D15:D19", "AND(ISNUMBER(D15),D15>0)"].get("rgb"))
        self.assertIn(("일정표", "H12:AB13", "AND(TODAY()>=H$12,TODAY()<=H$12+0)"), rules, "오늘의 칸을 칠한다")
        self.assertEqual({"1"}, {rule.get("stopIfTrue") for sheet in ("WBS", "일정표") for _, rule in book.rules(sheet)})

    def test_the_sheets_stay_readable(self):
        book = self.make(plan=schedule(requirements=[{"item": "A"}]))
        pane = next(book.trees["WBS"].iter(MAIN + "pane"))
        self.assertEqual(("3", "1", "D2"), tuple(pane.get(one) for one in ("xSplit", "ySplit", "topLeftCell")), "머리글과 작업의 이름이 늘 보인다")
        heights = {int(row.get("r")): row.get("ht") for row in book.trees["일정표"].iter(MAIN + "row")}
        self.assertEqual(1, len({heights.get(row) for row in range(2, 12)}), "높이를 정하지 않으면 그래프가 날짜를 가린다")
        self.assertIsNotNone(heights[2])
        self.assertNotIn("plotVisOnly", book.parts["xl/charts/chart1.xml"], "숨긴 시트의 값을 그린다")
        self.assertEqual("A1:E2", next(book.trees["요구사항_대응"].iter(MAIN + "autoFilter")).get("ref"))
        guide = book.sheets["안내"]
        self.assertEqual("합계가 줄어든다.", next(guide["B" + at[1:]] for at, text in guide.items() if text == "끝났다고 볼 조건"), "이름과 글을 나눠 적는다")

    def test_shares_are_rounded_as_excel_rounds_them(self):
        plan = schedule()
        plan["tasks"]["T2"]["days"] = 31
        times = self.make(plan=plan).sheets["일정표"]
        self.assertEqual(("0.0313", "계획보다 96.9%p 늦다"), (times["B5"], times["B8"]))
        # 0.31244999... 를 먼저 줄여 0.3125 로 만들지 않는다.
        plan["tasks"]["T2"]["days"] = 2.20051208204
        self.out.unlink()
        self.assertEqual("0.3124", self.make(plan=plan).sheets["일정표"]["B5"])

    def test_the_day_of_the_summary_is_the_day_of_its_numbers(self):
        """마지막 예정일을 넘겨 끝내면 기준일도 그날을 지나 있다."""
        plan = schedule()
        plan["tasks"]["T2"]["done"] = plan["tasks"]["X1"]["done"] = on(0)
        times = self.make(TASKS.replace("[ ] T2", "[x] T2").replace("[ ] X1", "[x] X1"), plan).sheets["일정표"]
        self.assertEqual((str(serial(0)), "1", "1"), (times["B3"], times["B4"], times["B5"]))

    def test_the_effort_is_shown_when_it_is_known(self):
        rows = self.make(plan=schedule()).rows("WBS")
        self.assertEqual(("1", "3"), (rows["T1"]["공수(일)"], rows["T2"]["공수(일)"]))
        self.assertNotIn("공수(일)", rows["X1"])
        self.out.unlink()
        self.assertNotIn("공수(일)", self.make().sheets["WBS"].values())

    def test_code_and_headings_are_read_as_markdown_reads_them(self):
        code = "```\n- [ ] 이것은 예제다\n```"
        for written in ("~~~md\n- [ ] T9 예제\n~~~", "````\n```\n- [ ] T9 예제\n````", "```\n```md\n- [ ] T9 예제\n```"):
            with self.subTest(written):
                self.out.unlink(missing_ok=True)
                book = self.make(TASKS.replace(code, written) + "\n ##\t2. 출시\n\n- [ ] T3 인수\n")
                self.assertEqual({"T1", "T2", "T3", "X1"}, {name for name in book.rows("WBS") if re.fullmatch("[TX][0-9]+", name)})
        self.out.unlink()
        self.refused("닫지 않은 ```", TASKS.replace(code, "```\n예제"))
        self.refused("닫지 않은 <!--", TASKS.replace(code, "<!--\n예제"))
        noted = self.make(TASKS.replace(code, "<!--\n## 범위 밖\n- [ ] T9 예전\n-->\n- [ ] T3 인수 <!-- 나중에 -->\n- [ ] T4 `<!--` 를 지운다"))
        self.assertEqual({"T1", "T2", "T3", "T4", "X1"}, {name for name in noted.rows("WBS") if re.fullmatch("[TX][0-9]+", name)})
        self.assertEqual("인수", noted.rows("WBS")["T3"]["작업 패키지"])

    def test_everything_it_waits_for_is_read(self):
        for written in ("선행 T1 및 X1", "선행 T1,  X1", "선행: T1과 X1", "선행 작업 T1 · X1", "(선행 T1, X1)"):
            with self.subTest(written):
                self.out.unlink(missing_ok=True)
                row = self.make(TASKS.replace("선행 T1, X1", written)).rows("WBS")["T2"]
                self.assertEqual(("T1, X1", "진짜 서버에 불러 합계가 바뀐다"), (row["선행 작업"], row["끝났다고 볼 조건"]))
        self.out.unlink()
        for written in ("선행 T1 다음에 X1", "선행 T1(결제), X1(심사)", "(선행 T1), X1", "선행 (T1, X1)", "선행 작업(T1)"):
            self.refused("T2 의 선행을 읽지 못했다", TASKS.replace("선행 T1, X1", written))

    def test_a_wait_written_right_after_a_period_is_read(self):
        row = self.make(TASKS.replace(". 선행 T1, X1", ".선행 T1, X1")).rows("WBS")["T2"]
        self.assertEqual(("T1, X1", "진짜 서버에 불러 합계가 바뀐다"), (row["선행 작업"], row["끝났다고 볼 조건"]))

    def test_what_is_left_can_be_written_after_the_wait(self):
        row = self.make(TASKS.replace("선행 T1, X1", "선행 T1, X1 (남은 일: 서버 테스트)")).rows("WBS")["T2"]
        self.assertEqual(("T1, X1", "진짜 서버에 불러 합계가 바뀐다. (남은 일: 서버 테스트)"), (row["선행 작업"], row["끝났다고 볼 조건"]))
        self.out.unlink()
        self.assertEqual("T1, X1", self.make(TASKS.replace("선행 T1, X1", "선행 T1, X1(심사)")).rows("WBS")["T2"]["선행 작업"])
        self.out.unlink()
        for written in ("선행 T1 (결제), X1 (심사)", "선행 T1 (X1 도)", "선행 T1 (결제) 와 X1"):
            self.refused("T2 의 선행을 읽지 못했다", TASKS.replace("선행 T1, X1", written))

    def test_a_wait_for_others_can_be_late(self):
        book = self.make(plan=schedule())
        self.assertEqual("2", book.rows("WBS")["X1"]["지연(일)"])
        self.assertEqual("3", book.sheets["일정표"]["B7"])

    def test_a_wait_without_a_date_does_not_hide_what_is_before_it(self):
        plan = schedule()
        plan["tasks"]["T2"]["start"] = on(-6)
        del plan["tasks"]["X1"]
        self.refused("선행 T1 이 끝나기 전", TASKS.replace("선행 T1, X1", "선행 X1").replace("(기획)", "(기획). 선행 T1"), plan)

    def test_a_requirement_is_the_same_in_both_sheets(self):
        for task, tasks in (({"requirement": "PAY-01, PAY-02"}, {}), ({}, {"tasks": ["T1"]})):
            with self.subTest(task):
                self.out.unlink(missing_ok=True)
                book = self.make(plan={"tasks": {"T1": task}, "requirements": [{"item": "PAY-01", **tasks}]})
                self.assertEqual("T1", book.sheets["요구사항_대응"]["D2"])
                self.assertIn("PAY-01", book.rows("WBS")["T1"]["관련 요구사항"])

    def test_a_requirement_without_a_name_is_refused(self):
        self.refused("요구사항에 이름(item)이 없다", plan={"requirements": [{"text": "회원 로그인", "tasks": ["T1"]}]})

    def test_an_effort_that_nobody_gave_is_left_empty(self):
        rows = self.make(plan={"tasks": {"T1": {"days": 4}}}).rows("WBS")
        self.assertEqual(("4", None, "100"), (rows["T1"]["공수(일)"], rows["T2"].get("공수(일)"), rows["T1"]["비중(%)"]))
        self.assertEqual(0, float(rows["T2"]["비중(%)"]))

    def test_marks_are_dropped_but_code_is_kept(self):
        for written, shown in {
            "`src/**/*.py` 만 본다": "src/**/*.py 만 본다",
            "`2 ** 3 == 8` 이다": "2 ** 3 == 8 이다",
            "**정액** 과 **`a**b`** 를 본다": "정액 과 a**b 를 본다",
        }.items():
            with self.subTest(written):
                self.out.unlink(missing_ok=True)
                self.assertEqual(shown, self.make(TASKS.replace("정액, 정률의 테스트가 통과한다", written)).rows("WBS")["T1"]["끝났다고 볼 조건"])
        self.out.unlink()
        self.assertEqual("쿠폰 할인 계산", self.make(TASKS.replace("T1 쿠폰 할인 계산.", "**T1 쿠폰 할인** 계산.")).rows("WBS")["T1"]["작업 패키지"])

    def test_a_requirement_that_only_a_task_has_is_listed(self):
        for named, given, shown in (
            ("PAY-01, PAY-02", ["PAY-01"], {"PAY-01": "T1", "PAY-02": "T1"}),
            ("로그인 정책, 결제 정책", ["로그인 정책", "결제 정책"], {"로그인 정책": "T1", "결제 정책": "T1"}),
            ("PAY-01 PAY-02", ["PAY-01"], {"PAY-01": "T1", "PAY-02": "T1"}),
            ("PAY-01 결제", [], {"PAY-01 결제": "T1"}),
            ("PAY-01", [], {"PAY-01": "T1"}),
            ("로그인 정책", ["로그인"], {"로그인": "없음", "로그인 정책": "T1"}),
        ):
            with self.subTest(named):
                self.out.unlink(missing_ok=True)
                cells = self.make(plan={"tasks": {"T1": {"requirement": named}}, "requirements": [{"item": one} for one in given]}).sheets["요구사항_대응"]
                self.assertEqual(shown, {cells[f"B{row}"]: cells[f"D{row}"] for row in range(2, 2 + len(shown))})

    def test_what_waits_is_shown_with_what_else_is_touched(self):
        for impact, shown in (("T1", "T2, T1"), ("T2", "T2"), ("T1, T2", "T2, T1"), ("T2, 결제 화면", "T2, 결제 화면")):
            with self.subTest(impact):
                self.out.unlink(missing_ok=True)
                self.assertEqual(shown, self.make(plan={"tasks": {"X1": {"impact": impact}}}).rows("외부대기_위험")["X1"]["영향 작업"])

    def test_a_plan_of_one_day_is_drawn_as_points(self):
        plan = {"off": {"weekdays": []}, "tasks": {name: {"start": on(-1), "end": on(-1), "done": on(-1)} for name in ("T1", "T2", "X1")}}
        chart = self.make(TASKS.replace("[ ] T2", "[x] T2").replace("[ ] X1", "[x] X1"), plan).parts["xl/charts/chart1.xml"]
        self.assertEqual(2, chart.count('<c:symbol val="circle"/>'))
        self.out.unlink()
        self.assertEqual(2, self.make(plan=schedule()).parts["xl/charts/chart1.xml"].count('<c:symbol val="none"/>'))

    def test_a_group_named_by_its_number_still_shows_a_missing_effort(self):
        book = self.make(TASKS.replace("## 1. 규칙 (PR 1)", "## 1."), {"tasks": {"T1": {"days": 1}}})
        self.assertEqual("1.", book.rows("WBS")["T2"]["구분"], "비었으면 묶음의 줄로 보여 붉어지지 않는다")

    def test_the_order_of_a_group_is_not_its_name(self):
        for title, shown in {"1) 규칙 (PR 1)": "규칙", "1. 규칙": "규칙", "2027 규칙": "2027 규칙", "규칙 (PR 뒤)": "규칙 (PR 뒤)"}.items():
            with self.subTest(title):
                self.out.unlink(missing_ok=True)
                self.assertEqual(shown, self.make(TASKS.replace("1. 규칙 (PR 1)", title)).rows("WBS")["T1"]["구분"])

    def test_a_text_that_does_not_fit_is_told(self):
        self.refused("32,767자까지다", TASKS.replace("정액, 정률의", "가" * 32768))

    def test_a_stored_text_is_not_longer_than_a_cell(self):
        long = "#" + "a" * 32766
        book = self.make(TASKS.replace("쿠폰 적용 API", long), schedule())
        self.assertTrue(long in book.sheets["일정표"].values())
        self.out.unlink()
        self.refused("32,767자까지다", TASKS.replace("쿠폰 적용 API", "1" * 32767), schedule())

    def test_a_tiny_task_that_is_left_is_not_forgotten(self):
        plan = schedule()
        plan["tasks"]["T1"]["days"], plan["tasks"]["T2"]["days"] = 1000, 0.01
        times = self.make(plan=plan).sheets["일정표"]
        self.assertEqual(("1", "계획대로 가고 있다"), (times["B5"], times["B8"]))

    def test_a_book_that_could_not_be_written_is_told(self):
        """쓰다 만 파일을 스스로 지우지 않는다. 그 사이 다른 것이 같은 이름으로 놓였을 수 있다."""
        (self.home / "tasks.md").write_text(TASKS, encoding="utf-8")
        command = f'trap "" XFSZ; ulimit -f 4; exec "{BCODE}" wbs xlsx tasks.md "{self.out.name}"'
        done = subprocess.run(["sh", "-c", command], cwd=self.home, capture_output=True, text=True, encoding="utf-8")
        self.assertEqual(1, done.returncode, done.stdout)
        self.assertIn("다 쓰지 못했다", done.stderr)
        self.assertIn(f"덜 찬 채 남은 {self.out.name} 를 지우고", done.stderr)
        self.assertEqual("", done.stdout)
        self.assertGreater(self.out.stat().st_size, 0)

    def test_a_clock_that_failed_is_not_believed(self):
        fake = self.home / "date"
        for does in ("echo 2027-01-01; exit 1", "true", "echo 내일", "echo 2026-02-31"):
            fake.write_text(f"#!/bin/sh\n{does}\n", encoding="utf-8")
            fake.chmod(0o755)
            with self.subTest(does), mock.patch.dict(os.environ, PATH=f"{self.home}:{os.environ['PATH']}"):
                self.refused("오늘 날짜를 알지 못했다", plan=schedule())

    def test_a_wait_that_ended_is_told_with_its_day(self):
        plan = schedule()
        plan["tasks"]["X1"]["done"] = on(-2)
        waits = self.make(TASKS.replace("[ ] X1", "[x] X1"), plan).rows("외부대기_위험")["X1"]
        self.assertEqual(("안내 문구(기획)", str(serial(-2)), "완료"), (waits["내용"], waits["확인일"], waits["상태"]))

    def test_a_list_of_only_waits_may_say_when_they_ended(self):
        book = self.make("## 기다리는 것\n\n- [x] X1 승인\n- [ ] X2 심사\n", {"tasks": {"X1": {"done": on(-1)}}})
        self.assertEqual(str(serial(-1)), book.rows("WBS")["X1"]["실제 완료일"])
        self.assertEqual(str(serial(-1)), book.rows("외부대기_위험")["X1"]["확인일"])
        guide = book.sheets["안내"]
        told = {text: guide.get("B" + at[1:], "") for at, text in guide.items() if at.startswith("A")}
        self.assertIn("상태를 완료로 바꾼다", told.get("실제 완료일", ""))
        self.assertIn("일정표", told.get("날짜", ""))
        self.out.unlink()
        both = "## 기다리는 것\n\n- [x] X1 승인\n- [x] X2 심사\n"
        self.refused("X2 는 끝난 작업이다", both, {"tasks": {"X1": {"done": on(-1)}}})
        rows = self.make(both).rows("WBS")
        self.assertEqual(["완료", "완료"], [rows[name]["상태"] for name in ("X1", "X2")])
        self.out.unlink()
        self.refused("milestones 를 적으려면 시작(start)과 끝(end)이 있는 작업이 있어야 한다", both, {"tasks": {"X1": {"done": on(-1)}, "X2": {"done": on(-1)}}, "milestones": {on(1): "출시"}})

    def test_a_command_in_a_task_is_not_lost(self):
        code = "\n  ```sh\n  cargo test\n  npm test\n  ```\n"
        told = TASKS.replace("- [ ] T2", "- [ ] T4 검증. 끝: 다음이 통과한다. 선행 T1" + code + "- [ ] T3 준비" + code + "- [ ] T2")
        book = self.make(told)
        self.assertEqual("다음이 통과한다.\ncargo test\nnpm test", book.rows("WBS")["T4"]["끝났다고 볼 조건"])
        self.assertEqual("T1", book.rows("WBS")["T4"]["선행 작업"])
        self.assertEqual("준비", book.rows("WBS")["T3"]["작업 패키지"])
        self.assertIn("cargo test\nnpm test", book.sheets["안내"].values())
        self.out.unlink()
        only = self.make(TASKS.replace("- [ ] T2", "- [ ] T4 검증. 끝:" + code + "- [ ] T2"))
        self.assertEqual("cargo test\nnpm test", only.rows("WBS")["T4"]["끝났다고 볼 조건"])

    def test_excel_takes_only_the_days_the_command_takes(self):
        self.made = self.make(plan=schedule())
        rules = {rule.get("sqref"): rule for rule in self.made.trees["WBS"].iter(MAIN + "dataValidation")}
        days = [rule.find(MAIN + "formula1").text for rule in rules.values() if rule.get("type") == "custom"]
        self.assertEqual(1, len(days), rules)
        area = next(at for at, rule in rules.items() if rule.get("type") == "custom")
        at = area.split(":")[0]
        self.assertEqual("공수(일)", self.made.sheets["WBS"][at.replace("2", "1")])
        self.assertEqual(f'AND(LEFT($A2,1)="T",$B2<>"",ISNUMBER({at}),{at}>0,{at}<10000)', days[0])
        self.assertEqual({"1"}, {rule.get("showErrorMessage") for rule in rules.values()}, "틀린 값을 적으면 막는다")
        self.assertEqual({"stop"}, {rule.get("errorStyle", "stop") for rule in rules.values()})

    def test_a_title_that_looks_like_a_task_does_not_take_a_share(self):
        """'TEST' 라는 묶음의 줄에 공수를 적어도 작업의 비중이 줄지 않는다. 묶음의 줄은 '구분'이 비어 있다."""
        book = self.make("## TEST\n- [ ] T1 가\n- [ ] T2 나\n", {"tasks": {"T1": {"days": 1}, "T2": {"days": 1}}})
        at = {text: re.sub("[0-9]", "", cell) for cell, text in book.sheets["WBS"].items() if re.fullmatch("[A-Z]+1", cell)}
        self.assertEqual("구분", book.sheets["WBS"]["B1"])
        self.assertNotIn("B2", book.sheets["WBS"])
        self.assertIn(f'SUMIFS({at["공수(일)"]}$2:{at["공수(일)"]}$4,A$2:A$4,"T*",B$2:B$4,"?*")', book.formulas["WBS"][f'{at["비중(%)"]}3'])

    def test_letters_written_apart_are_read_as_one(self):
        """다른 문서에서 복사한 한글은 자모로 풀려 있기도 하다."""
        told = TASKS.replace("## 범위 밖\n\n", "## 범위 밖\n\n- [ ] T9 나중\n")
        plan = schedule(requirements=[{"item": "로그인", "tasks": ["T1"]}])
        rows = self.make(unicodedata.normalize("NFD", told), json.loads(unicodedata.normalize("NFD", json.dumps(plan, ensure_ascii=False)))).rows("WBS")
        self.assertNotIn("T9", rows)
        self.assertEqual(("쿠폰 적용 API", "T1, X1"), (rows["T2"]["작업 패키지"], rows["T2"]["선행 작업"]))
        self.assertEqual("로그인", rows["T1"]["관련 요구사항"])

    def test_a_requirement_with_a_comma_is_one(self):
        plan = {"tasks": {"T1": {"requirement": "로그인,인증, 결제"}, "T2": {"requirement": "PAY-01, PAY-02"}}, "requirements": [{"item": "로그인, 인증"}, {"item": "결제"}, {"item": "로그인"}, {"item": ","}, {"item": "PAY-01"}, {"item": "PAY-01,"}]}
        cells = self.make(plan=plan).sheets["요구사항_대응"]
        self.assertEqual(["로그인, 인증", "결제", "로그인", ",", "PAY-01", "PAY-01,", "PAY-02"], [cells[f"B{n}"] for n in range(2, 9)])
        self.assertEqual(["T1", "T1", "없음", "없음", "T2", "없음", "T2"], [cells[f"D{n}"] for n in range(2, 9)])
        self.assertNotIn("B9", cells)
        self.out.unlink()
        cells = self.make(plan={"tasks": {"T1": {"requirement": "PAY-01"}}, "requirements": [{"item": "PAY-01,"}]}).sheets["요구사항_대응"]
        self.assertEqual(["PAY-01,", "없음", "PAY-01", "T1"], [cells[at] for at in ("B2", "D2", "B3", "D3")])
        # 빈칸만 다른 두 이름이 있으면 적은 그대로인 것이다.
        for written, tasks in (("로그인, 인증, 결제", ["없음", "T1", "T1"]), ("로그인,인증, 결제", ["T1", "없음", "T1"]), ("결제, 로그인", ["없음", "없음", "T1", "T1"])):
            plan = {"tasks": {"T1": {"requirement": written}}, "requirements": [{"item": "로그인,인증"}, {"item": "로그인, 인증"}]}
            self.out.unlink()
            cells = self.make(plan=plan).sheets["요구사항_대응"]
            self.assertEqual(tasks, [cells[f"D{n}"] for n in range(2, 2 + len(tasks))], written)

    def test_a_result_that_cannot_be_told_says_so(self):
        tasks = self.home / "tasks.md"
        tasks.write_text(TASKS, encoding="utf-8")
        read, write = os.pipe()
        os.close(read)
        try:
            ran = subprocess.run([str(BCODE), "wbs", "xlsx", str(tasks), str(self.out)], stdout=write, stderr=subprocess.PIPE, text=True, encoding="utf-8")
        finally:
            os.close(write)
        self.assertEqual(1, ran.returncode)
        self.assertIn("엑셀은 만들어졌을 수 있다", ran.stderr)

    def test_a_book_that_exists_is_kept(self):
        self.out.write_text("사람이 적은 것", encoding="utf-8")
        done = self.run_script()
        self.assertEqual(1, done.returncode)
        self.assertIn("이미 있는 파일", done.stderr)
        self.assertEqual("사람이 적은 것", self.out.read_text(encoding="utf-8"))

    def test_a_list_that_cannot_be_read_whole_is_refused(self):
        for why, tasks in {
            "작업으로 읽지 못했다": TASKS.replace("T2 쿠폰", "쿠폰"),
            "두 번 나온다": TASKS.replace("[ ] T2", "[ ] T1"),
            "선행 T9": TASKS.replace("선행 T1", "선행 T9"),
            "서로를 기다린다": TASKS.replace("통과한다", "통과한다. 선행 T2"),
            "작업이 없다": "# 빈 목록\n",
            "작업 번호와 같다": TASKS.replace("## 1. 규칙 (PR 1)", "## t1"),
        }.items():
            with self.subTest(why):
                self.refused(why, tasks)

    def test_a_schedule_that_does_not_fit_is_refused(self):
        def changed(name, **more):
            plan = schedule()
            plan["tasks"][name] = {**plan["tasks"].get(name, {}), **more}
            return plan

        without = schedule()
        del without["tasks"]["T2"]
        unfinished = schedule()
        del unfinished["tasks"]["T1"]["done"]
        for why, plan in {
            "JSON 으로 읽지 못했다": "{",
            "두 번 나온다": '{"tasks": {"T1": {"days": 1}, "T1": {"owner": "BE"}}}',
            "tasks 는 따옴표로": schedule(requirements=[{"item": "A", "tasks": [{"id": "T1"}]}]),
            "{ } 로 적는다": "[]",
            "모르는 이름": schedule(milestone={}),
            "모양이 틀렸다": schedule(milestones=[]),
            "할 일 목록에 없다": changed("T9"),
            "날짜로 읽지 못했다": changed("T2", end="내일"),
            "함께 적는다": {"tasks": {"T2": {"start": on(0)}}},
            "시작하기 전에 끝난다": changed("T2", end=on(-9)),
            "쉬는 날": schedule(off={"weekdays": [], "dates": [on(-1)]}),
            "T2 에 날짜가 없다": without,
            "T1 에 날짜가 없다": {"tasks": {"X1": {"start": on(1), "end": on(9)}}, "off": {"weekdays": []}},
            "완료일(done)": unfinished,
            "T2 를 날짜로 읽지 못했다": changed("T2", start=""),
            "두 번 나온다. 하나로": schedule(milestones={"2027-01-04": "검수", "2027-1-4": "배포"}),
            "2100년까지": changed("T2", end="9999-12-31"),
            "끝나지 않았다": changed("T2", done=on(-1)),
            "오늘보다 뒤": changed("T1", done=on(1)),
            "선행 T1 이 끝나기 전": changed("T2", start=on(-6)),
            "0보다 크고 10,000보다 작은 수": changed("T2", days=0),
            "대응하는 T9": schedule(requirements=[{"item": "A", "tasks": ["T9"]}]),
            "milestones 를 적으려면 T 작업 모두에": {"milestones": {on(1): "출시"}},
            "완료일(done)이나": {"tasks": {"T1": {"done": on(-1)}}},
            "상태 '완료'": changed("T2", status="완료"),
            "상태 '거의 끝'": changed("T2", status="거의 끝"),
            "impact 와 response": changed("T2", impact="T1"),
            "owner 가 null": changed("T2", owner=None),
        }.items():
            with self.subTest(why):
                self.refused(why, plan=plan)


if __name__ == "__main__":
    unittest.main()
