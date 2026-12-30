"""wbs 스킬의 xlsx.py 가 할 일 목록과 같은 엑셀을 만들고, 틀린 계획으로는 만들지 않는지 확인한다."""

import datetime
import json
import re
import subprocess
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ElementTree
import zipfile
from pathlib import Path

SKILL = Path(__file__).resolve().parents[1] / "skills/wbs"
SCRIPT = SKILL / "scripts/xlsx.py"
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
        targets = {one.get("Id"): one.get("Target") for one in ElementTree.fromstring(self.parts["xl/_rels/workbook.xml.rels"])}
        self.sheets, self.formulas, self.trees = {}, {}, {}
        for one in ElementTree.fromstring(self.parts["xl/workbook.xml"]).iter(MAIN + "sheet"):
            tree = ElementTree.fromstring(self.parts["xl/" + targets[one.get(LINK)]])
            cells, formulas = {}, {}
            for cell in tree.iter(MAIN + "c"):
                value = cell.find(MAIN + "v")
                text = "".join(cell.find(MAIN + "is").itertext()) if cell.find(MAIN + "is") is not None else value.text if value is not None else None
                if text is not None:
                    cells[cell.get("r")] = text
                if cell.find(MAIN + "f") is not None:
                    formulas[cell.get("r")] = cell.find(MAIN + "f").text
            self.sheets[one.get("name")], self.formulas[one.get("name")], self.trees[one.get("name")] = cells, formulas, tree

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
        args = [sys.executable, str(SCRIPT), str(self.home / "tasks.md"), str(self.out)]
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
        self.assertNotIn("Traceback", done.stderr)
        self.assertFalse(self.out.exists())

    def test_without_dates_every_task_is_there_and_no_date_is_made_up(self):
        book = self.make()
        self.assertEqual(["안내", "WBS", "외부대기_위험"], list(book.sheets))
        rows = book.rows("WBS")
        self.assertEqual({"T1", "T2", "X1"}, {name for name in rows if re.fullmatch("[TX][0-9]+", name)})
        self.assertEqual(("쿠폰 적용 API", "진짜 서버에 불러 합계가 바뀐다", "T1, X1", "대기"), tuple(rows["T2"][k] for k in ("작업 패키지", "끝났다고 볼 조건", "선행 작업", "상태")))
        self.assertEqual(("완료", "50.0"), (rows["T1"]["상태"], rows["T1"]["비중(%)"]))
        self.assertEqual("외부 대기", rows["X1"]["구분"])
        self.assertNotIn("시작", book.sheets["WBS"].values())
        guide = " ".join(book.sheets["안내"].values())
        for words in ("합계가 줄어든다", "새 문구는 두 언어로 쓴다", "쿠폰 발급"):
            self.assertIn(words, guide)
        self.assertIn(str(self.out), self.said)

    def test_with_dates_the_plan_and_the_progress_are_counted(self):
        book = self.make(plan=schedule(milestones={on(-1): "출시"}))
        rows = book.rows("WBS")
        self.assertEqual((str(serial(-6)), str(serial(-5)), str(serial(-3)), "25.0", "2"), tuple(rows["T1"][k] for k in ("시작", "완료 예정일", "실제 완료일", "비중(%)", "지연(일)")))
        self.assertEqual("1", rows["T2"]["지연(일)"])
        times = book.sheets["일정표"]
        self.assertEqual({"계획": "1.0", "실제": "0.25", "차이": "-0.75", "늦은 작업": "2"}, {times[f"A{n}"]: times[f"B{n}"] for n in range(4, 8)})
        self.assertIn("출시", times.values())
        self.assertIn("xl/charts/chart1.xml", book.parts)
        self.assertEqual(["0.0", "0.25", "0.25", "0.25", "0.25", "1.0"], [book.sheets["진척계산"][f"C{n}"] for n in range(2, 8)])
        self.assertEqual(["0.0", "0.0", "0.0", "0.25", "0.25", "0.25"], [book.sheets["진척계산"][f"D{n}"] for n in range(2, 8)])
        self.assertIn('hidden', re.search('<sheet name="진척계산"[^>]*>', book.parts["xl/workbook.xml"])[0])

    def test_dates_typed_into_the_book_change_the_schedule(self):
        """완료일을 적으면 바뀌어야 하는 칸이 값이 아니라 WBS 시트를 읽는 수식이다."""
        book = self.make(plan=schedule())
        self.assertTrue(all(at in book.formulas["일정표"] for at in ("B4", "B5", "B7", "C16", "G16", "G17")))
        self.assertIn("WBS!", book.formulas["일정표"]["G17"])
        self.assertIn('fullCalcOnLoad="1"', book.parts["xl/workbook.xml"])
        lists = [one.get("type") for one in book.trees["WBS"].iter(MAIN + "dataValidation")]
        self.assertEqual(["list", "date"], lists)

    def test_bars_are_not_drawn_on_days_off(self):
        book = self.make(plan=schedule(off={"weekdays": [], "dates": [on(-4)]}))
        areas = {one.get("sqref") for one in book.trees["일정표"].iter(MAIN + "conditionalFormatting") if one.get("sqref").startswith("H15")}
        self.assertEqual({"H15:I19 K15:M19"}, areas)

    def test_the_share_is_split_by_working_days_when_no_effort_is_given(self):
        plan = schedule(off={"weekdays": [], "dates": [on(-4)]})
        plan["tasks"] = {"T1": {"start": on(-9), "end": on(-7), "done": on(-7)}, "T2": {"start": on(-5), "end": on(-3)}}
        rows = self.make(plan=plan).rows("WBS")
        self.assertEqual(("60.0", "40.0"), (rows["T1"]["비중(%)"], rows["T2"]["비중(%)"]))

    def test_a_long_plan_has_one_column_a_week(self):
        plan = schedule()
        plan["tasks"]["T2"]["end"] = on(200)
        book = self.make(plan=plan)
        weeks = [text for at, text in book.sheets["일정표"].items() if re.fullmatch("[A-Z]+13", at) and text]
        self.assertTrue(25 < len(weeks) < 35 and set(weeks) == {"주"}, weeks)
        progress = book.sheets["진척계산"]
        self.assertEqual("1.0", progress[f"C{len(weeks) + 1}"])

    def test_requirements_without_a_task_stand_out(self):
        book = self.make(plan={"requirements": [{"item": "A", "tasks": ["T1"]}, {"item": "B"}], "risks": [{"id": "R1", "text": "늦어진다"}]})
        self.assertEqual(("T1", "없음"), (book.sheets["요구사항_대응"]["D2"], book.sheets["요구사항_대응"]["D3"]))
        self.assertEqual({"X1", "R1"}, set(book.rows("외부대기_위험")))
        self.assertEqual("T2", book.rows("외부대기_위험")["X1"]["영향 작업"])

    def test_odd_letters_stay_text(self):
        book = self.make(TASKS.replace("쿠폰 할인 계산", '=1+1 <b> & "따옴표" \x07'))
        self.assertEqual('=1+1 <b> & "따옴표"', book.rows("WBS")["T1"]["작업 패키지"].strip())
        self.assertEqual({}, book.formulas["WBS"])

    def test_the_example_in_the_guide_works(self):
        text = (SKILL / "references/xlsx.md").read_text(encoding="utf-8")
        example = json.loads(re.search("```json\n(.*?)```", text, re.S)[1])
        shift = datetime.date.today() - datetime.date(2027, 1, 31)
        moved = re.sub(r"\d{4}-\d\d-\d\d", lambda day: (datetime.date.fromisoformat(day[0]) + shift).isoformat(), json.dumps(example))
        plan = {**json.loads(moved), "off": {"weekdays": []}}
        plan["tasks"]["T2"]["start"] = plan["tasks"]["X1"]["end"]
        self.assertIn("요구사항_대응", self.make(plan=plan).sheets)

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
            "끝나지 않았다": changed("T2", done=on(-1)),
            "오늘보다 뒤": changed("T1", done=on(1)),
            "선행 T1 이 끝나기 전": changed("T2", start=on(-6)),
            "0보다 큰 수": changed("T2", days=0),
            "상태 '완료'": changed("T2", status="완료"),
        }.items():
            with self.subTest(why):
                self.refused(why, plan=plan)


if __name__ == "__main__":
    unittest.main()
