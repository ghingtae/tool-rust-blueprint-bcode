"""이 레포의 안내 문서가 지금 있는 것을 말하는지 본다. 폴더, 언어, 에이전트를 더하거나 지우고 문서를 그대로 두면 실패한다."""

import re
import subprocess
import unittest
from pathlib import Path

HARNESS = Path(__file__).resolve().parents[1]
TRACKED = subprocess.run(["git", "ls-files", "-z"], cwd=HARNESS, capture_output=True, text=True, check=True).stdout.split("\0")[:-1]
FOLDERS = {path.split("/")[0] for path in TRACKED if "/" in path}
KNOWN = {parent.as_posix() for path in TRACKED for parent in (Path(path), *Path(path).parents)}
GUIDES = ["README.md", "Docs/index.md", "Docs/contributing.md", "Docs/methodology/05-ai-harness.md", *(p for p in TRACKED if p.startswith("Docs/harness/"))]
# bcode 를 쓰는 서비스 레포에 생기는 폴더. 이 레포에는 없다.
IN_A_SERVICE = {"Docs/api"}


def read(rel: str) -> str:
    return (HARNESS / rel).read_text(encoding="utf-8")


class RepoDocs(unittest.TestCase):
    def test_paths_named_in_a_guide_exist(self):
        for guide in GUIDES:
            for path in re.findall(r"`([\w.-]+/[\w./-]*)`", read(guide)):
                path = path.rstrip("/")
                if path.split("/")[0] in FOLDERS and path not in IN_A_SERVICE:
                    with self.subTest(guide=guide, path=path):
                        self.assertIn(path, KNOWN)

    def test_links_in_every_page_lead_to_a_file(self):
        for page in (p for p in TRACKED if p.endswith(".md")):
            for link in re.findall(r"\]\((?![a-z]+:)([^)#\s]+)", read(page)):
                with self.subTest(page=page, link=link):
                    self.assertTrue((HARNESS / page).parent.joinpath(link).exists())

    def test_readme_explains_every_folder(self):
        named = set(re.findall(r"`([\w.-]+)/`", read("README.md")))
        self.assertEqual(set(), FOLDERS - named)

    def test_first_pages_name_every_language(self):
        languages = {Path(p).name for p in TRACKED if p.startswith("Docs/languages/")} - {"index.md"}
        for page in ("README.md", "Docs/index.md", "Docs/languages/index.md", "skills/mode/SKILL.md", "mkdocs.yml"):
            with self.subTest(page=page):
                self.assertEqual(set(), {name for name in languages if name not in read(page)})

    def test_tool_page_names_every_agent(self):
        agents = {Path(p).stem for p in TRACKED if p.startswith("agents/")}
        for page in ("Docs/harness/index.md", "Docs/harness/install.md"):
            with self.subTest(page=page):
                self.assertEqual(set(), {name for name in agents if f"`{name}`" not in read(page)})

    def test_every_page_is_in_the_menu_of_the_book(self):
        pages = {p.removeprefix("Docs/") for p in TRACKED if p.startswith("Docs/") and p.endswith(".md")}
        self.assertEqual(pages, set(re.findall(r": ([\w/-]+\.md)$", read("mkdocs.yml"), re.MULTILINE)))


if __name__ == "__main__":
    unittest.main()
