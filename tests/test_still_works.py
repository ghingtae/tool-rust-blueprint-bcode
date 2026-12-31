"""되던 것이 그대로 되고, 잡던 것을 그대로 잡는지 본다.

고칠 때 만드는 테스트는 고치려던 것을 본다. 여기서는 고치지 않은 것을 본다.
- `still_works/coverage/` 의 멀쩡한 보고서를 적어 둔 답과 견준다. Rust, Swift, TypeScript 는 진짜 도구가 낸 것이고 Python 과 JVM 은 모양대로 적은 것이다.
- 바로 앞에 배포한 실행 파일에 같은 것을 넣어 결과를 견준다. 달라진 것은 막히게 됐든 통과하게 됐든 CHANGED 에 까닭을 적어야 한다.
배포한 것에서 되던 것이 안 된다고 알려지면, 그 예를 여기에 더하고 고친다.
"""

import collections
import functools
import io
import itertools
import os
import platform
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

from test_wbs_xlsx import Book  # noqa: E402

HARNESS = HERE.parent
NOW = HARNESS / "bin/bcode"
REPORTS = HERE / "still_works/coverage"

# 배포한 버전 뒤에 일부러 바꾼 것. 버전마다 (이름의 모양, 앞의 결과, 지금 결과, 몇 가지, 까닭). 가짓수가 줄면 되살린 것 가운데 다시 깨진 것이 있다. 다음 버전을 내면 그 버전의 것만 본다.
CHANGED = {
    "v0.6.1": [
        (r"커버리지 rust", "멈춤", "됨", 1, "include! 로 부른 extra.inc 의 기록을 빠진 것으로 잘못 알았다"),
        (r"커버리지 python", "멈춤", "됨", 1, "우리 코드가 아닌 파일의 기록이 빠져도 막았다"),
        (r"할 일 선행( .+)?: 없음", "멈춤", "됨", 100, "기다리는 것이 없다고 바르게 적었는데, 다음 항목이 있으면 막았다"),
        (r"(?s)할 일 .* / .*코드 제목 아래|할 일 `선행:` / 제목과 항목", "멈춤", "됨", 130, "코드로 적으라고 하면서 코드로 적은 제목을 막았다"),
    ]
}

# 멀쩡한 글. 선행이라는 말이 있어도 기다린다는 뜻이 아니거나, 번호를 바로 적었다.
FINE = [
    "선행 T2",
    "선행 T2.",
    "선행 T2, X1",
    "선행 작업 (2026-12-31)",
    "사전 작업 (2026.12.31)",
    "선행 T2 및 X1 (남은 일: 서버)",
    "선행 연구",
    "선행 작업 (2)",
    "선행 작업 (초안) (3.2.1)",
    "선행 3.2(초안) 절",
    "선행 3.2 절 정리",
    "선행: 없음",
    "배포와 선행 작업을 본다",
    "`선행:`",
    "`선행 3.2.1` 을 고친다",
    "3.2.1 절을 옮긴다",
    "끝: 표가 나온다. 선행 T2",
]
# '선행' 과 함께 무엇을 기다리는지를 이르는 말. sentence.rs 의 WAITS_FOR_WHAT 과 같다.
NAMES = ["", " 작업", " 조건", " 업무", " 과제", " 태스크", " 항목", " 할 일", " 할  일"]
FINE += [f"선행{name}: 없음{more}" for name in NAMES for more in ("", ".")]
# 앞 버전과만 견주는 글. 잘못 적은 것도 있지만, 더 막으려 하면 날짜나 수를 적은 멀쩡한 글까지 막는다. '-' 다음 줄의 글은 그 값일 수 있고, '선행 할 일: 승인' 은 여느 말일 수 있다.
EITHER = [f"선행{name}: -" for name in NAMES] + [f"선행{name}:{told}" for name in NAMES[-2:] for told in ("", " 승인")]
# 괄호를 이어 붙인 이름. '(2) (서버 이전) (2026.12.31)' 의 날짜는 번호가 아니다.
PIECES = ["(2)", "(2026.12.31)", "(서버 이전)"]
PIECED = []
for name, count in itertools.product(NAMES[:2], (1, 2, 3)):
    for pieces, joins in itertools.product(itertools.product(PIECES, repeat=count), itertools.product((" ", ", "), repeat=count - 1)):
        told = f"선행{name} " + "".join(itertools.chain(*zip(pieces, (*joins, ""), strict=True)))
        # 멀쩡한 글에 있는 것은 거기서 모든 자리를 본다.
        PIECED += [told] if told not in FINE else []
EITHER += [f"선행{name}{told}" for name in NAMES[-2:] for told in (": 3.2.1", ": 2.5 (시간 소요)", ": 2026/12/31 (마감일)", ": (3.2.1)", " (1), (2)")]
EITHER += ["선행 작업 (2.5) (+1/+2/+3)", "선행 `README.md`", "선행 할  일 3.2.1", "선행 할  일 (3.2.1)", "선행 작업 (1), (2) (남은 일: 서버)", "선행 작업 (1) (서버), (2) (앱)", "선행 작업 (1), (2), (2026.12.31)"]
# 0.6.1 이 알리던 것을 말없이 받지도 않는다.
EITHER += ["선행\n  - 3.2.1", "선행\n\n  3.2.1", "선행 작업 2026. 12. 31.\n  x64 빌드 확인"]
EITHER += ["선행 할 일:\n  - 3.2.1", "선행 할 일: 2", "선행 할 일: 2026.12.31", "선행 (조건 3.2.1) (남은 일: 서버)"]
EITHER += ["선행 작업 (2) (서버 이전) (2026.12.31)"]
# 코드 블록이 괄호를 가르거나, 줄 끝의 쌍점 뒤에 보이지 않는 글이 있다.
EITHER += ["선행 작업 (1, 2\n  ```\n  make test\n  ```\n  )", "선행 작업 (1\n  ```\n  2\n  ```\n  3.2.1)", "선행: 없음\n  ```\n  make test\n  ```"]
# 기다리는 것을 잘못 적은 글.
WRONG = ["선행:", "선행 작업:", "선행 3.2.1", "선행 (1), (2)", "선행 작업 (3.2.1)", "선행 t2", "선행 T2 와 서버", "선행 조건: 승인", "선행 연구: 논문 셋", "**선행:**"]
WRONG += ["선행 (작업) (1), (2)", "선행 (조건) (3.2.1)"]
WRONG += [f"선행{name}{told}" for name in NAMES[:-1] for told in (" 3.2.1", " (3.2.1)")]
WRONG += [f"선행{name}{told}" for name in NAMES[:-2] for told in (":", ": 승인", ": 3.2.1")]
WRONG += ["선행: 없음 (신규) 및 T99", "선행 T99: 없음", "선행 2026. 1. 2. T99", "선행 2026.12.31 3.2.1", "선행: 없음 (단, 작업 3.2.1을 기다림)", "선행: 없음 (단, 2번 작업 완료 후 시작)", "선행: 없음 (단, WBS 3.2.1 일은 필수)", "선행 작업 2026.12.31 (2번 작업 완료 후 시작)", "선행: 없음 (단, 서버 작업이 끝날 때까지 기다림)", "선행 작업 2026.12.31 (단, 작업 3.2.1을 기다림)", "선행 작업 2026. 12. 31. (단, X-02 완료 후 시작)"]
# 점이나 빗금으로 적은 날짜는 번호와 구별하지 못한다. 0.6.0 은 받았지만, 다 알아보려다 잘못된 선행을 놓쳐 2026-12-31 로 적는 규칙을 두었다.
WRONG += ["선행 작업 (2026.12.31)", "선행 작업 2026.12.31", "선행 작업 (2026/12/31)", "선행 작업 (26.12.31)", "선행 작업 (2026. 12. 31.)", "선행 작업 2026. 12. 31.", "선행 작업 (2026.12.31/2027.01.01)", "선행 작업 (2) (2026.12.31)", "선행 작업 (2026.12.31) (2)", "선행 작업 (2026.12.31) (99)", "선행 작업 (20.01.01)", "선행 작업 (39.12.31)", "선행 작업 (2026/12/2027/01)", "선행 작업 (2026/12/ 2027/01)", "선행 작업 (2026/12/32.01.01)", "선행 작업 (2026/12/27.01.01)", "선행 작업 (2026/12/31/2027/01/31)", "선행 작업 (2026.12.31). 선행: 없음", "선행 작업 2026.12.31 (선행: 없음)", "선행 작업 (2026.12)", "선행 작업 2026/12", "선행 작업 (2026. 12.)"]
# 설명은 받지 않는다. 기다린다는 말인지 다 알아들을 수 없다.
WRONG += [f"선행{name}: 없음 (신규 프로젝트)" for name in NAMES[:-2]]
WRONG += ["선행 작업 2026.12.31 (작업 2일 소요)", "선행 작업 2026.12.31 (조건: 3.2.1, 3.2.2)", "선행 작업 2026.12.31 (3.2.1~3.2.5)", "선행 작업 2026.12.31 (선행 작업 2 완료 후 시작)", "선행 작업 (2026.12.31, 99)", "선행 작업 (2026/12/31/99)", "선행 작업 2026.12.31 99", "선행 작업 (99 2026.12.31)", "선행 작업 (2026/12/2027)", "(선행 작업 (2026.12.31)) (선행 T2. 끝: 작업 3.2.1 완료 후 착수)", "(선행: 없음) (선행 T2. 끝: 작업 3.2.1 완료 후 착수)", "(선행: 없음). 단, T2 완료 후 시작", "(선행: 없음) 선행 작업 3.2.1 완료 후 시작", "선행 작업 (2026.12.31) (선행 T2. 단, T3 완료 후 시작)", "선행 작업 (2026.12.31). 선행 T2. T3", "선행 작업 (2026.12.31). 선행: 없음. 작업 3.2.1 완료 후 시작", "선행 작업 (2026.12.31) (선행 T2. 끝: 작업 3.2.1 완료 후 착수)", "선행 작업 (2026.12.31) (선행 작업 3.2.1 완료 후 시작) 선행 T2", "선행 작업 (2026.12.31) 선행 T2 (선행 작업 3.2.1 완료 후 시작)", "선행 작업 2026.12.31 (끝: 작업 3.2.1 완료 후 착수)", "선행 작업 (40.01.01)", "선행 작업 (19.12.31)", "선행 작업 (2026.02.29)", "선행 작업 (2026/12/32)", "선행 작업 (01.02.28), (01.02.27)", "선행 작업 2026. 12. 31. No. T99 완료 후 시작", "선행 작업 2026.12.31 (단, (99)번 작업 완료 후 시작)"]
WRONG += ["(선행: 없음). 선행 T2. 단, T99 승인 후 시작", "선행: 없음: <!-- 메모 -->", "선행: 없음:", "선행: 없음 (작업 3.2.1 및 3.2.2)", "선행: 없음 (1 및 2)"]
PLACES = {
    "첫 줄": "- [ ] T1 나. {}\n",
    "다음 줄": "- [ ] T1 나\n  {}\n",
    "문단": "- [ ] T1 나\n\n  {}\n",
    "괄호": "- [ ] T1 나. ({})\n",
    "항목": "- [ ] T1 나\n  - {}\n",
    "뒤에 항목": "- [ ] T1 나. {}\n  - 비고: 검토\n",
    "뒤에 번호가 든 항목": "- [ ] T1 나. {}\n  - 참고: T2 문서와 x64\n",
    "뒤에 문단": "- [ ] T1 나. {}\n\n  검토한다\n",
    "작은 제목": "- [ ] T1 나\n  ### 참고\n  {}\n",
    "제목": "- [ ] T1 나\n  ### {}\n",
    "제목과 항목": "- [ ] T1 나\n  ### {}\n  - 비고: 검토\n",
    "코드 제목 아래": "- [ ] T1 나\n  ### `선행:`\n  - {}\n",
    "번호 코드 제목 아래": "- [ ] T1 나\n  ### `선행 T99`\n  - {}\n",
    "나눈 코드 제목 아래": "- [ ] T1 나\n  ### `선행:` `T99`\n  - {}\n",
    "인용": "- [ ] T1 나\n  > {}\n",
    "인용한 HTML": "- [ ] T1 나\n  > <p>라\n  > {}</p>\n",
    "HTML": "- [ ] T1 나\n\n  <p>{}</p>\n",
    "코드": "- [ ] T1 나\n\n  ```\n  {}\n  ```\n",
    "작업 밖": "{}\n\n- [ ] T1 나\n",
}
# 앞 버전과만 견주는 자리. 이어진 글이 선행의 것인지 알 수 없어, 막는지 아닌지보다 달라지지 않는 것을 본다.
UNSURE = {
    "강제로 바꾼 줄": "- [ ] T1 나. {}  \n  담당: 김\n",
    "이어진 말": "- [ ] T1 나. {} 및 라\n",
    "뒤에 번호": "- [ ] T1 나. {} (신규) 및 T9\n",
    "앞에 번호": "- [ ] T1 나. T9 는 {}\n",
}
# 작업에 적은 선행이 아니다. 무엇을 적든 막지 않는다.
QUOTED = ("코드", "작업 밖")


def clean_env(**more):
    return {k: v for k, v in os.environ.items() if not k.startswith(("GIT_", "GITHEAD_", "BCODE_"))} | more


def git(*args):
    r = subprocess.run(["git", *args], cwd=HARNESS, env=clean_env(), capture_output=True)
    if r.returncode:
        raise AssertionError(r.stderr.decode())
    return r.stdout


def last_released():
    """배포 태그에는 실행 파일이 들어 있다. 소스 태그(src-v)에는 없다."""
    tags = [tag for tag in git("tag", "-l", "v*").decode().split() if re.fullmatch(r"v\d+\.\d+\.\d+", tag)]
    if not tags:
        raise AssertionError("배포 태그가 없어 앞 버전과 견주지 못한다. git fetch origin --tags 를 한다")
    return max(tags, key=lambda tag: [int(n) for n in tag[1:].split(".")])


def unpack(tag, into):
    name = f"bin/bcode-{platform.system()}-{platform.machine()}"
    parts = [part for part in git("ls-tree", "--name-only", tag).decode().split("\n") if part and part != "bin"]
    with tarfile.open(fileobj=io.BytesIO(git("archive", tag, "bin/bcode", name, *parts))) as archive:
        archive.extractall(into, filter="data")
    # 배포한 것에는 TypeScript 를 읽는 데 쓰는 npm 패키지가 들어 있지 않다.
    (into / "node_modules").symlink_to(HARNESS / "node_modules")
    return into


def run(bcode, *args, cwd):
    # 업데이트 알림처럼 사람의 폴더를 보는 것이 결과를 바꾸지 않게 한다.
    r = subprocess.run([str(bcode), *map(str, args)], cwd=cwd, env=clean_env(HOME=str(cwd)), capture_output=True, text=True)
    return r.returncode, r.stdout, r.stderr


def coverage(bcode, name):
    """보고서마다 재서 나온 말. 실패하면 까닭까지."""
    with tempfile.TemporaryDirectory() as tmp:
        repo = Path(tmp).resolve() / name
        shutil.copytree(REPORTS / name, repo)
        (repo / ".githooks").mkdir()
        (repo / ".githooks/coverage.toml").write_text("minimum = 80\n")
        said = []
        for report in sorted(repo.glob("r.*")):
            report.write_text(report.read_text().replace("@HERE@", str(repo)))
            for what in ("check", "floor"):
                code, out, err = run(bcode, "coverage", what, report.name, cwd=repo)
                # 기준 파일에 붙이는 설명은 고쳐도 된다.
                told = [line for line in f"{out}{err}".splitlines() if line and not line.startswith("#")]
                said += [f"{report.name} {what} {code}", *told]
    return "\n".join(said).replace(str(repo), "@HERE@") + "\n"


@functools.cache
def wbs(bcode, text):
    """엑셀의 모든 칸. 만들지 않았으면 멈췄다는 것만 본다. 까닭을 적은 말은 고쳐도 된다."""
    with tempfile.TemporaryDirectory() as tmp:
        (Path(tmp) / "t.md").write_text(text)
        code, _, err = run(bcode, "wbs", "xlsx", "t.md", "t.xlsx", cwd=tmp)
        if code == 0:
            return Book(Path(tmp) / "t.xlsx").sheets
        assert code == 1 and err.startswith("wbs: "), f"안내 없이 {code} 로 끝났다: {err}"
        assert not (Path(tmp) / "t.xlsx").exists(), "멈췄는데 엑셀을 남겼다"
        return "멈춤 1"


def check(bcode, name):
    with tempfile.TemporaryDirectory() as tmp:
        repo = Path(tmp).resolve() / name
        shutil.copytree(HERE / "fixtures" / name, repo, symlinks=True)
        code, out, err = run(bcode, "check", cwd=repo)
    return code, out, err


def verdict(result):
    """엑셀을 만들었거나 보고서를 읽었는가."""
    return "멈춤" if isinstance(result, str) and ("멈춤" in result or "재지 못했다" in result) else "됨"


def folders(at):
    """Finder 가 만드는 .DS_Store 같은 파일은 시험할 것이 아니다."""
    return sorted(one for one in at.iterdir() if one.is_dir())


def everything():
    """이름과, 실행 파일을 받아 결과를 내는 것."""
    for report in folders(REPORTS):
        yield f"커버리지 {report.name}", functools.partial(coverage, name=report.name)
    for told, (place, text) in itertools.product(FINE + WRONG + EITHER + PIECED, (PLACES | UNSURE).items()):
        # 이어 붙인 것은 가짓수가 많고, 자리에 따라 달라지지 않는다.
        if told in PIECED and place != "첫 줄":
            continue
        yield f"할 일 {told} / {place}", functools.partial(wbs, text=f"## 가\n{text.format(told)}\n## 나\n- [ ] T2 다\n- [ ] X1 답\n")
    for fixture in folders(HERE / "fixtures"):
        yield f"구조 {fixture.name}", functools.partial(check, name=fixture.name)


def differences(before, now):
    cases = list(everything())
    with ThreadPoolExecutor(4) as pool:
        olds, news = (list(pool.map(lambda case, bcode=bcode: case[1](bcode), cases)) for bcode in (before, now))
    return {name: (old, new) for (name, _), old, new in zip(cases, olds, news, strict=True) if old != new}


class StillWorks(unittest.TestCase):
    maxDiff = None

    @classmethod
    def setUpClass(cls):
        tmp = tempfile.TemporaryDirectory()
        cls.addClassCleanup(tmp.cleanup)
        cls.tag = last_released()
        cls.before = unpack(cls.tag, Path(tmp.name).resolve() / "앞 버전")

    def book(self, text):
        with tempfile.TemporaryDirectory() as tmp:
            (Path(tmp) / "t.md").write_text(text)
            code, _, err = run(NOW, "wbs", "xlsx", "t.md", "t.xlsx", cwd=tmp)
            self.assertEqual(0, code, err)
            return Book(Path(tmp) / "t.xlsx")

    def refusal(self, text):
        with tempfile.TemporaryDirectory() as tmp:
            (Path(tmp) / "t.md").write_text(text)
            code, _, err = run(NOW, "wbs", "xlsx", "t.md", "t.xlsx", cwd=tmp)
            self.assertEqual(1, code, err)
            self.assertFalse((Path(tmp) / "t.xlsx").exists())
            return err

    def test_reports_that_are_fine_are_measured(self):
        for report in folders(REPORTS):
            with self.subTest(report.name):
                self.assertEqual((HERE / "still_works" / f"{report.name}.txt").read_text(), coverage(NOW, report.name))

    def test_words_that_do_not_wait_do_not_stop_the_list(self):
        for told, (place, text) in itertools.product(FINE, PLACES.items()):
            # '선행 연구' 아래에 번호나 글이 이어지면 '선행 심사' 처럼 기다리는 것과 구별하지 못해, 일부러 막고 묻는다. '없음' 은 구별한다.
            if (place == "뒤에 번호가 든 항목" and "선행" in told and "없음" not in told and "`" not in told) or (told == "선행 연구" and place == "제목과 항목"):
                continue
            # 작은 제목 아래의 선행과 번호 뒤에 이어진 글은 일부러 받지 않고, HTML 안의 ` 는 코드가 아니다.
            if ("선행 T2" in told and place.startswith("뒤에")) or ("`" in told and "HTML" in place):
                continue
            with self.subTest(told=told, place=place):
                if "선행 T2" in told and "제목" in place:
                    self.assertEqual("멈춤 1", wbs(NOW, f"## 가\n{text.format(told)}\n## 나\n- [ ] T2 다\n- [ ] X1 답\n"))
                    continue
                sheets = wbs(NOW, f"## 가\n{text.format(told)}\n## 나\n- [ ] T2 다\n- [ ] X1 답\n")
                self.assertIsInstance(sheets, dict)
                # 막지 않는 대신 말없이 버리지도 않는다.
                shown = "".join(cell for cells in sheets.values() for cell in cells.values())
                if "선행 T2" not in told:
                    # 엑셀에는 제목의 쌍점과 문장 끝의 점을 정리해 적는다.
                    bare = functools.partial(re.sub, r"[\s`:.]", "")
                    # 머리글처럼 언제나 있는 글은 뺀다.
                    always = {cell for cells in wbs(NOW, "## 가\n- [ ] T1 라\n").values() for cell in cells.values()}
                    mine = [cell for cells in sheets.values() for cell in cells.values() if cell not in always]
                    self.assertIn(bare(told), bare("".join(mine)))
                    # 기다리는 것이 없으면 선행 칸도 비어 있다. 참고로 적은 번호가 들어가지 않는다.
                    waits = [at[:-1] for at, cell in sheets["WBS"].items() if at.endswith("1") and at[:-1].isalpha() and cell == "선행 작업"]
                    self.assertEqual([], [cell for at, cell in sheets["WBS"].items() if at.rstrip("0123456789") in waits and not at.endswith(tuple(f"{one}1" for one in waits))])
                    # 코드로 적은 제목도 남는다. 쌍점 앞은 이름, 뒤는 내용의 처음이 된다.
                    title, start = {"코드 제목 아래": ("T1 선행:", ""), "번호 코드 제목 아래": ("T1 선행 T99", ""), "나눈 코드 제목 아래": ("T1 선행", "T99: ")}.get(place, (None, ""))
                    if title:
                        self.assertIn(title, mine)
                        self.assertTrue(start == "" or any(cell.startswith(start) for cell in mine), mine)
                for note in ("비고: 검토", "참고: T2 문서와 x64", "검토한다"):
                    self.assertEqual(note in text, note in shown, note)

    def test_a_wait_that_was_written_wrong_stops_the_list(self):
        for told, (place, text) in itertools.product(WRONG, PLACES.items()):
            with self.subTest(told=told, place=place):
                said = wbs(NOW, f"## 가\n{text.format(told)}\n## 나\n- [ ] T2 다\n- [ ] X1 답\n")
                self.assertEqual("됨" if place in QUOTED else "멈춤 1", "됨" if isinstance(said, dict) else said)
        # 비워 둔 선행의 다음 항목에 적은 날짜는 이름에 붙인 것이 아니다.
        self.assertEqual("멈춤 1", wbs(NOW, "## 가\n- [ ] T1 나. 선행\n  - 2026.12.31\n  - 작업 3.2.1 완료 후 착수\n"))
        # 일부만 코드로 적은 제목은 인용이 아니다.
        self.assertEqual("멈춤 1", wbs(NOW, "## 가\n- [ ] T1 나\n  ### `선행` 작업\n  - T2\n## 나\n- [ ] T2 다\n"))

    def test_a_wait_after_saying_there_is_none_is_still_read(self):
        for more in (". 선행 T2", " (선행 T2)", "\n  - 선행 T2", "\n\n  선행 T2", "\n  - 비고: 검토\n  - 선행 T2"):
            with self.subTest(more):
                text = f"## 가\n- [ ] T1 나. 선행: 없음{more}\n## 나\n- [ ] T2 다\n"
                rows = self.book(text).rows("WBS")
                self.assertEqual("T2", rows["T1"]["선행 작업"])
                # 목록에 없는 번호면 멈춘다.
                self.assertIn("T99", self.refusal(text.replace("선행 T2", "선행 T99")))

    def test_an_end_after_saying_there_is_none_is_read(self):
        row = self.book("## 가\n- [ ] T1 배포. (선행: 없음). 끝: T9 가 작업 3.2.1 을 검토한다\n- [ ] T2 다. 선행 T1\n").rows("WBS")["T1"]
        self.assertEqual("T9 가 작업 3.2.1 을 검토한다", row["끝났다고 볼 조건"])
        self.assertFalse(row.get("선행 작업"))

    def test_a_dotted_date_is_answered_with_how_to_write_it(self):
        for told in ("선행 작업 (2026.12.31)", "선행 작업 2026/12/31"):
            with self.subTest(told):
                self.assertIn("2026-12-31", self.refusal(f"## 가\n- [ ] T1 {told}\n"))

    def test_code_after_saying_there_is_none_is_not_part_of_it(self):
        text = "## 가\n- [ ] T1 나. 끝: 아래가 통과한다. (선행: 없음)\n\n  ```sh\n  make test\n  ```\n"
        self.assertIn("make test", "".join(self.book(text).sheets["WBS"].values()))

    def test_the_rules_for_writing_are_what_the_tool_reads(self):
        """스킬의 '적는 규칙' 표에서 왼쪽은 되고 오른쪽은 막힌다. 규칙과 도구가 어긋나면 AI 가 막힐 글을 적는다."""
        rows = re.findall(r"^ *\| [^|]+ \| `(.+?)` \| `(.+?)` \|$", (HARNESS / "skills/wbs/SKILL.md").read_text(), re.M)
        self.assertEqual(4, len(rows))
        for column, expected in enumerate(("됨", "멈춤")):
            for told in (row[column] for row in rows):
                with self.subTest(told):
                    self.assertEqual(expected, verdict(wbs(NOW, f"## 가\n{told.replace('⏎', chr(10))}\n## 나\n- [ ] T2 다\n- [ ] X1 답\n")))

    def test_nothing_else_changed_since_the_last_release(self):
        changed = CHANGED.get(self.tag, [])
        used = collections.Counter()
        for name, (old, new) in differences(self.before / "bin/bcode", NOW).items():
            # 작업에 적은 선행을 더 막기로 했어도 인용한 것까지 막기로 한 것은 아니다.
            quoted = name.endswith(tuple(f" / {place}" for place in QUOTED))
            why = [one for one in changed if re.match(one[0], name) and one[1:3] == (verdict(old), verdict(new)) and not quoted]
            used.update(why[:1])
            with self.subTest(name):
                self.assertTrue(why, f"{self.tag} 와 다르다. 일부러 바꿨으면 CHANGED 에 까닭을 적는다\n앞: {old}\n지금: {new}")
            with self.subTest(f"{name}, 되던 것"):
                self.assertFalse(verdict(old) == "됨" and verdict(new) == "멈춤", "앞 버전에서 되던 글이 막힌다")
        self.assertEqual({one[0]: one[3] for one in changed}, {one[0]: used[one] for one in changed}, "CHANGED 에 적은 가짓수와 다르다")

    def test_a_repo_set_up_by_the_last_release_keeps_committing(self):
        with tempfile.TemporaryDirectory() as tmp:
            repo, remote = Path(tmp) / "내 레포", Path(tmp) / "remote.git"
            (repo / "src/ordering/domain").mkdir(parents=True)
            who = {f"GIT_{who}_{what}": "t@example.com" for who in ("AUTHOR", "COMMITTER") for what in ("NAME", "EMAIL")}
            env = clean_env(HOME=tmp, GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1", BCODE_HOME=str(self.before), **who)

            def do(*args, fails=False):
                r = subprocess.run(args, cwd=repo, env=env, capture_output=True, text=True)
                self.assertEqual(fails, r.returncode != 0, f"{args}\n{r.stdout}{r.stderr}")
                return r.stdout + r.stderr

            def commit(name, text, **how):
                (repo / name).parent.mkdir(parents=True, exist_ok=True)
                (repo / name).write_text(text)
                do("git", "add", "-A")
                return do("git", "commit", "-qm", "x", **how)

            (repo / "archcheck.toml").write_text('contexts = ["ordering"]\n[[root]]\npath = "src"\nlang = "python"\n')
            measured = 'cp report.info "$BCODE_COVERAGE/"'
            do("git", "init", "-q", "-b", "main")
            do("git", "init", "-q", "--bare", str(remote))
            do("sh", str(self.before / "scripts/git_hooks.sh"), "install", ".", "--lint", "true", "--test", measured, "--build", "true")
            (repo / ".githooks/coverage.toml").write_text("minimum = 80\n")
            report = "SF:src/ordering/domain/a.py\nDA:1,1\nDA:2,{}\nLF:2\nLH:1\nend_of_record\n"
            (repo / "report.info").write_text(report.format(1))
            commit("src/ordering/domain/a.py", "def a():\n    return 1\n")
            # 플러그인만 새 버전이 되고 레포의 훅은 옛것이다. 그 뒤에 훅도 올린다.
            env["BCODE_HOME"] = str(HARNESS)
            for step in ("플러그인만", "훅까지"):
                with self.subTest(step):
                    if step == "훅까지":
                        do("sh", str(HARNESS / "scripts/git_hooks.sh"), "install", ".")
                    commit(f"notes/{step}.txt", step)
                    do("git", "push", "-q", str(remote), "HEAD:main")
                    self.assertIn("A01", commit("src/ordering/oops/x.py", "x = 1\n", fails=True))
                    shutil.rmtree(repo / "src/ordering/oops")
                    self.assertIn("모자람 전체 50.0%", commit("report.info", report.format(0), fails=True))
                    (repo / "report.info").write_text(report.format(1))
                    do("git", "add", "-A")


if __name__ == "__main__":
    unittest.main()
