"""테스트가 덮은 비율이 모자라면 커밋이 멈추는지 실제 git 으로 확인한다."""

import json
import os
import subprocess
import tempfile
import unittest
from pathlib import Path

HARNESS = Path(__file__).resolve().parents[1]
SCRIPT = HARNESS / "scripts" / "git_hooks.sh"


class CoverageHook(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name)
        self.env = {k: v for k, v in os.environ.items() if not k.startswith(("GIT_", "GITHEAD_", "BCODE_")) and k != "CLAUDE_CONFIG_DIR"}
        self.env |= {"HOME": str(self.home), "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1", "BCODE_HOME": str(HARNESS)}
        self.env |= {f"GIT_{who}_{what}": "t@example.com" for who in ("AUTHOR", "COMMITTER") for what in ("NAME", "EMAIL")}
        self.repo = self.home / "내 레포"
        (self.repo / "src").mkdir(parents=True)
        self.git("init", "-q", "-b", "main")
        self.write("archcheck.toml", 'contexts = ["ordering"]\n[[root]]\npath = "src"\nlang = "python"\n')
        self.write("src/.gitkeep", "")
        self.rule = self.repo / ".githooks/coverage.toml"

    def run_in(self, *args, **env):
        return subprocess.run(args, cwd=self.repo, env=self.env | env, capture_output=True, text=True)

    def git(self, *args, **env):
        return self.run_in("git", *args, **env)

    def write(self, name, text):
        (self.repo / name).parent.mkdir(parents=True, exist_ok=True)
        (self.repo / name).write_text(text)

    def install(self, test='cp report.info "$BCODE_COVERAGE/" 2>/dev/null || true'):
        r = self.run_in("sh", str(SCRIPT), "install", str(self.repo), "--lint", "true", "--test", test, "--build", "true")
        self.assertEqual(0, r.returncode, r.stderr)
        return r.stdout

    def measured(self, **files):
        """파일마다 (덮은 줄, 모든 줄). 진짜 도구처럼 LCOV 를 만든다."""
        text = ""
        for name, (covered, total) in files.items():
            path = self.PATHS[name]
            self.write(path, "def f():\n    return 1\n")
            text += f"SF:{path}\n" + "".join(f"DA:{n},{int(n <= covered)}\n" for n in range(1, total + 1)) + "end_of_record\n"
        self.write("report.info", text)

    PATHS = {
        "rule": "src/ordering/domain/rule.py",
        "screen": "src/ordering/adapter/inbound/screen.py",
        "other": "src/ordering/adapter/inbound/other.py",
    }

    def commit(self, **env):
        self.git("add", "-A")
        return self.git("commit", "-q", "--allow-empty", "-m", "x", **env)

    def push(self, **env):
        self.git("init", "-q", "--bare", str(self.home / "remote.git"))
        return self.run_in("git", "push", str(self.home / "remote.git"), "HEAD:main", **env)

    def test_a_new_repo_keeps_the_minimum_from_the_first_code(self):
        self.install()
        self.assertTrue(self.rule.exists())
        r = self.commit()
        self.assertEqual(0, r.returncode, r.stderr)
        self.measured(rule=(95, 96), screen=(1, 9))
        r = self.commit()
        self.assertNotEqual(0, r.returncode, "안쪽이 잘 덮여도 화면이 비면 멈춘다")
        self.assertIn("'커버리지' 에서 멈췄다", r.stderr)
        self.assertRegex(r.stderr, r"모자람 화면과 API\(adapter/inbound\) 11\.1% \(기준 80\.0%\)")
        self.assertRegex(r.stderr, r"통과 전체 91\.4%")
        self.assertIn("screen.py 11.1% (8줄이 비었다)", r.stderr)
        self.assertNotIn("rule.py", r.stderr)
        self.measured(rule=(95, 96), screen=(8, 10))
        r = self.commit()
        self.assertEqual(0, r.returncode, r.stderr)

    def test_the_check_told_after_installing_runs_before_the_first_commit(self):
        self.install()
        r = self.run_in("sh", ".githooks/run.sh", "pre-push")
        self.assertEqual(0, r.returncode, r.stderr)

    def test_an_old_repo_starts_where_it_is_and_does_not_go_down(self):
        self.measured(rule=(9, 10), screen=(3, 10), other=(0, 10))
        told = self.install()
        self.assertFalse(self.rule.exists(), "이미 있는 코드를 바로 막지 않는다")
        self.assertIn("references/coverage.md", told)
        self.assertEqual(0, self.commit().returncode)
        r = self.run_in(str(HARNESS / "bin/bcode"), "coverage", "floor", "report.info")
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertIn("inbound = 15.0", r.stdout)
        self.assertNotIn("domain", r.stdout.split("[floor]")[1])
        self.rule.write_text(r.stdout)
        r = self.commit()
        self.assertEqual(0, r.returncode, r.stderr)
        self.measured(rule=(9, 10), screen=(2, 10), other=(0, 10))
        r = self.commit()
        self.assertNotEqual(0, r.returncode)
        self.assertIn("10.0% (기준 15.0%)", r.stderr)
        self.measured(rule=(9, 10), screen=(9, 10), other=(0, 10))
        r = self.commit()
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertIn("[floor] 를 올리면", r.stderr)

    def test_what_was_not_measured_does_not_pass(self):
        self.install()
        self.commit()
        self.measured(rule=(10, 10))
        whole = (self.repo / "report.info").read_text()
        self.write(self.PATHS["screen"], "def f():\n    return 1\n")
        for name, text, why in (
            ("부르지 않은 파일을 도구가 뺐다", whole, "adapter/inbound/screen.py"),
            ("보고서가 없다", None, "보고서를 만들지 않았다"),
            ("중간에서 끊겼다", whole[: len(whole) // 2], "끊겼다"),
            ("다른 파일이다", "<html></html>", "읽을 수 없다"),
        ):
            with self.subTest(name):
                (self.repo / "report.info").unlink(missing_ok=True)
                if text is not None:
                    self.write("report.info", text)
                r = self.commit()
                self.assertNotEqual(0, r.returncode)
                self.assertIn("재지 못했다", r.stderr)
                self.assertIn(why, r.stderr)

    def test_the_rule_cannot_be_dropped_by_deleting_the_file(self):
        self.install()
        self.commit()
        self.rule.unlink()
        r = self.git("commit", "-q", "--allow-empty", "-m", "x")
        self.assertNotEqual(0, r.returncode)
        self.assertIn("되살린다", r.stderr)
        self.measured(rule=(1, 10))
        self.git("add", "-A")
        r = self.git("commit", "-q", "-m", "x", "--", "src", "report.info")
        self.assertNotEqual(0, r.returncode, "지운 것이 이 커밋에는 들지 않는다")
        r = self.git("commit", "-q", "-m", "x")
        self.assertEqual(0, r.returncode, r.stderr)

    def test_a_rule_changed_while_the_tests_run_is_not_used(self):
        self.install(test='cp report.info "$BCODE_COVERAGE/" 2>/dev/null || true; if [ -e lower ]; then echo "minimum = 0" > .githooks/coverage.toml; fi')
        r = self.commit()
        self.assertEqual(0, r.returncode, r.stderr)
        self.measured(rule=(1, 10))
        self.write("lower", "")
        r = self.commit()
        self.assertNotEqual(0, r.returncode)
        self.assertIn("커밋에 들어 있지 않다", r.stderr)

    def test_a_rule_lowered_only_in_the_folder_is_not_used(self):
        self.install()
        self.commit()
        self.measured(rule=(1, 10))
        self.assertNotEqual(0, self.commit().returncode)
        self.rule.write_text("minimum = 0\n")
        r = self.git("commit", "-q", "-m", "x")
        self.assertNotEqual(0, r.returncode)
        self.assertIn("git add -f .githooks/coverage.toml", r.stderr)
        self.assertEqual(0, self.commit().returncode, "커밋에 넣으면 보는 사람이 안다")
        self.rule.write_text("minimum = 1\n")
        self.assertNotEqual(0, self.push().returncode)

    def test_a_rule_that_is_a_link_is_read_where_it_points(self):
        """여러 레포가 나눠 쓰는 설정을 링크로 둔다. 링크와 그 끝이 모두 커밋에 있어야 같은 기준이다."""
        self.install()
        self.write("config/limits.toml", "minimum = 80\n")
        self.rule.unlink(missing_ok=True)
        self.rule.symlink_to("../config/limits.toml")
        self.measured(rule=(2, 2))
        self.git("add", "-A")
        r = self.git("commit", "-qm", "a")
        self.assertEqual(0, r.returncode, r.stderr)
        self.write("config/limits.toml", "minimum = 1\n")
        self.write("src/ordering/domain/rule.py", "def f():\n    return 2\n")
        self.git("add", "src")
        r = self.git("commit", "-qm", "b")
        self.assertNotEqual(0, r.returncode, "낮춘 기준이 커밋에 보이지 않는다")
        self.assertIn("config/limits.toml 의 지금 내용이", r.stderr + r.stdout)

    def test_the_rule_and_the_layout_are_the_ones_in_the_commit(self):
        self.install()
        self.commit()
        self.measured(rule=(1, 10))
        refused = lambda *args: self.assertNotEqual(0, self.git("commit", "-q", "-m", "x", *args).returncode)
        self.rule.write_text("minimum = 0\n")
        self.git("add", "-A")
        with self.subTest("함께 스테이지했지만 이 커밋에는 들지 않는다"):
            refused("--", self.PATHS["rule"])
        with self.subTest("git 이 변경을 못 보게 해 두었다"):
            self.git("restore", "--staged", ".githooks/coverage.toml")
            self.git("update-index", "--assume-unchanged", ".githooks/coverage.toml")
            refused()
            # 이 시험은 푸시의 검사를 본다. 앞의 커밋 검사를 거치면 올릴 것이 생기지 않는다.
            self.git("-c", "core.hooksPath=/dev/null", "commit", "-q", "-m", "x")
            r = self.push()
            self.assertNotEqual(0, r.returncode)
            self.assertIn("커밋에 들어 있지 않다", r.stderr)
            self.git("update-index", "--no-assume-unchanged", ".githooks/coverage.toml")
        with self.subTest("git commit -a 는 고친 기준을 담는다"):
            r = self.git("commit", "-q", "-a", "-m", "x")
            self.assertEqual(0, r.returncode, r.stderr)
        with self.subTest("구조 설정에서만 뺐다"):
            self.write("archcheck.toml", (self.repo / "archcheck.toml").read_text().replace("[[root]]", 'generated = ["**/rule.py"]\n[[root]]', 1))
            r = self.git("commit", "-q", "--allow-empty", "-m", "x")
            self.assertNotEqual(0, r.returncode)
            self.assertIn("git add -f archcheck.toml", r.stderr)

    def test_a_rule_staged_while_pushing_is_not_the_one_that_is_pushed(self):
        self.install(test='cp report.info "$BCODE_COVERAGE/"; [ -z "$LOWER" ] || { echo "minimum = 1" > .githooks/coverage.toml; git add .githooks/coverage.toml; }')
        self.measured(rule=(9, 10))
        self.assertEqual(0, self.commit().returncode)
        r = self.push(LOWER="1")
        self.assertNotEqual(0, r.returncode)
        self.assertIn("커밋에 들어 있지 않다", r.stderr)

    def test_a_layout_kept_in_another_folder_is_read_where_the_link_is(self):
        self.install()
        self.write("config/arch.toml", (self.repo / "archcheck.toml").read_text())
        (self.repo / "archcheck.toml").unlink()
        (self.repo / "archcheck.toml").symlink_to("config/arch.toml")
        self.write("config/src/.gitkeep", "")
        self.write("config/.githooks/coverage.toml", "minimum = 1\n")
        self.measured(rule=(1, 10))
        r = self.commit()
        self.assertNotEqual(0, r.returncode)
        self.assertIn("10.0% (기준 80.0%)", r.stderr)
        self.measured(rule=(9, 10))
        r = self.commit()
        self.assertEqual(0, r.returncode, r.stderr)

    def test_code_beside_a_linked_layout_is_not_taken_for_a_new_repo(self):
        self.write("config/arch.toml", (self.repo / "archcheck.toml").read_text())
        (self.repo / "archcheck.toml").unlink()
        (self.repo / "archcheck.toml").symlink_to("config/arch.toml")
        self.write("config/src/.gitkeep", "")
        self.write("src/ordering/domain/rule.py", "def f():\n    return 1\n")
        told = self.install()
        self.assertFalse(self.rule.exists(), "이미 있는 코드에 기준을 바로 대면 아무도 커밋하지 못한다")
        self.assertIn("지금 비율을 재서 켠다", told)

    def test_a_new_repo_is_not_blocked_by_a_test_command_that_does_not_measure(self):
        told = self.install(test="true")
        self.assertFalse(self.rule.exists())
        self.assertIn("보고서를 만들게", told)
        commands = self.repo / ".githooks/commands.sh"
        commands.write_text(commands.read_text().replace("run_tests() {", 'run_tests() {\n  # TODO "$BCODE_COVERAGE"\n  true # "$BCODE_COVERAGE"').replace("build() {", 'build() {\n  echo "$BCODE_COVERAGE"'))
        self.assertEqual(3, commands.read_text().count("BCODE_COVERAGE"))
        self.git("add", ".githooks/commands.sh")
        self.assertEqual(0, self.run_in("sh", str(SCRIPT), "install", str(self.repo)).returncode)
        self.assertFalse(self.rule.exists(), "설명과 빌드 명령에만 적혀 있다")
        self.write(self.PATHS["rule"], "x = 1\n")
        self.assertEqual(0, self.commit().returncode)

    def test_the_rule_is_not_kept_without_the_command_that_measures(self):
        """안내대로 commands.sh 를 고치고 다시 설치할 때, 고친 것이 커밋에 들지 않으면 기준도 켜지 않는다."""
        self.install(test="true")
        self.assertEqual(0, self.commit().returncode)
        commands = self.repo / ".githooks/commands.sh"
        commands.write_text(commands.read_text().replace("run_tests() {\n  true", 'run_tests() {\n  cp report.info "$BCODE_COVERAGE/" || true'))
        again = lambda: self.run_in("sh", str(SCRIPT), "install", str(self.repo))
        r = again()
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertFalse(self.rule.exists())
        self.assertIn("commands.sh 를 git add 하고", r.stdout)
        self.git("add", ".githooks/commands.sh")
        r = again()
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertTrue(self.rule.exists())
        self.assertIn("BCODE_COVERAGE", self.git("show", ":.githooks/commands.sh").stdout)

    def test_a_repo_that_ignores_the_rule_still_gets_the_hooks(self):
        self.write(".gitignore", "coverage.toml\n")
        self.assertIn(".gitignore", self.install())
        self.assertFalse(self.rule.exists())
        self.assertTrue((self.repo / ".githooks/pre-commit").exists())
        self.rule.write_text("minimum = 0\n")
        r = self.commit()
        self.assertNotEqual(0, r.returncode, "커밋에 들지 않는 기준은 다른 사람의 컴퓨터에서 쓰이지 않는다")
        self.assertIn("git add -f", r.stderr)

    def test_a_command_written_on_one_line_is_read_to_its_end(self):
        self.install(test="true")
        commands = self.repo / ".githooks/commands.sh"
        for written, on in (("run_tests() { :; }", False), ("run_tests() { :; } # 아직 없다", False), ('  run_tests() {\n    true\n  }\n  build() {\n    echo "$BCODE_COVERAGE"\n  }', False), ('run_tests () {\n  echo "$BCODE_COVERAGE"\n}', True), ('run_tests ( ) {\n  echo "$BCODE_COVERAGE"\n}', True), ('  run_tests() { cp a "$BCODE_COVERAGE/"; }', True), ("run_tests ( ) (\n  true\n)", False), ("run_tests ( ) { :; };", False), ("run_tests()\n{\n  true\n}", False), ('run_tests() (\n  echo "$BCODE_COVERAGE"\n)', True), ('run_tests() { root=$(pwd)\n  cp a "$BCODE_COVERAGE/"\n}', True), ("run_tests()\n(\n  true\n)", False), ('run_tests() {\n  echo "test #1"; cp a "$BCODE_COVERAGE/"\n}', True), ('run_tests() {\n  cp "a #1" "$BCODE_COVERAGE/"\n}', True), ('run_tests() {\n  echo "$(basename "it\'s.txt")" # cp a "$BCODE_COVERAGE/"\n}', False), ('run_tests() {\n  echo "$(basename "test #1")"; cp a "$BCODE_COVERAGE/"\n}', True), ('run_tests() {\n  echo "a (b" # cp a "$BCODE_COVERAGE/"\n}', False), ('run_tests() {\n  cp "report-$(uname)#1.info" b-$(uname)#1 "$BCODE_COVERAGE/"\n}', True), ('run_tests() {\n  (true)# cp a "$BCODE_COVERAGE/"\n}', False), ('run_tests() {\n  echo $#; cp a "$BCODE_COVERAGE/"\n}', True), ('run_tests() {\n  dir=$(\n    # "$BCODE_COVERAGE"\n    pwd\n  )\n  true\n}', False), ('run_tests() {\n  dir=$(\n    pwd # cp a "$BCODE_COVERAGE/"\n  )\n  true\n}', False), ('run_tests() {\n  echo a\\" # "$BCODE_COVERAGE"\n  echo \\"\n}', False), ('run_tests() {\n  echo "a";# "$BCODE_COVERAGE"\n}', False), ("run_tests() {\n  cat <<END\nit's ready\nEND\n  # cp a \"$BCODE_COVERAGE/\"\n}", False), ("run_tests() {\n  cat <<END\nit's ready\nEND\n  cp a $BCODE_COVERAGE/ # it's\n}", True), ("run_tests() {\n  cp a \"$BCODE_COVERAGE/\"; cp b \"$BCODE_COVERAGE/\"\n}", True), ('run_tests() {\n  cat <<END\n}\nEND\n  cp a "$BCODE_COVERAGE/"\n}', True), ('run_tests() {\n  if true; then\n    true; }\n', False)):
            with self.subTest(written):
                # 앞에서 만든 기준이 남아 있으면 install 이 다시 보지 않는다.
                self.rule.unlink(missing_ok=True)
                commands.write_text(f'lint() {{ :; }}\n{written}\nbuild() {{\n  echo "$BCODE_COVERAGE"\n}}\n')
                self.git("add", ".githooks/commands.sh")
                again = self.run_in("sh", str(SCRIPT), "install", str(self.repo))
                self.assertEqual(0, again.returncode, again.stderr)
                self.assertEqual(on, self.rule.exists())

    def test_a_repo_without_the_rule_needs_no_report_folder(self):
        self.install(test="true")
        self.git("add", "-A")
        bin_dir = self.home / "bin"
        bin_dir.mkdir()
        (bin_dir / "mktemp").write_text("#!/bin/sh\nexit 1\n")
        (bin_dir / "mktemp").chmod(0o755)
        r = self.run_in("sh", ".githooks/run.sh", "pre-commit", PATH=f"{bin_dir}:{self.env['PATH']}")
        self.assertEqual(0, r.returncode, r.stderr)

    def test_a_command_in_an_inner_folder_finds_the_report_folder(self):
        """TMPDIR 가 상대 경로인 컴퓨터가 있다."""
        self.install(test='cd src && test -d "$BCODE_COVERAGE"')
        (self.repo / "temp").mkdir()
        r = self.run_in("sh", ".githooks/run.sh", "pre-commit", TMPDIR="temp")
        self.assertEqual(0, r.returncode, r.stderr + r.stdout)

    def test_the_report_folder_is_given_before_the_rule_is_on(self):
        self.write(self.PATHS["rule"], "x = 1\n")
        self.install(test='test -d "$BCODE_COVERAGE"')
        self.assertFalse(self.rule.exists())
        self.assertEqual(0, self.commit().returncode)

    def test_a_file_without_code_does_not_make_a_repo_old(self):
        self.write("src/__init__.py", "")
        self.install()
        self.assertTrue(self.rule.exists())

    def test_a_root_that_git_cannot_list_is_not_taken_as_empty(self):
        self.write("../code/ordering/domain/rule.py", "x = 1\n")
        self.write("archcheck.toml", 'contexts = ["ordering"]\n[[root]]\npath = "../code"\nlang = "python"\n')
        self.install()
        self.assertFalse(self.rule.exists())

    def test_a_wrong_rule_stops_and_says_why(self):
        self.install()
        self.measured(rule=(10, 10))
        for text, why in (("minimun = 80\n", "minimun"), ("minimum = \n", "coverage.toml"), ("[floor]\nscreen = 1\n", "screen")):
            with self.subTest(text):
                self.rule.write_text(text)
                r = self.commit()
                self.assertNotEqual(0, r.returncode)
                self.assertIn(why, r.stderr)

    def test_a_computer_without_the_command_does_not_pass(self):
        self.install()
        self.measured(rule=(10, 10))
        old = self.home / "old"
        (old / "bin").mkdir(parents=True)
        (old / "scripts").mkdir()
        (old / "scripts/git_hooks.sh").write_text("exit 0\n")
        (old / "bin/bcode").write_text("#!/bin/sh\nexit 2\n")
        (old / "bin/bcode").chmod(0o755)
        r = self.commit(BCODE_HOME=str(old))
        self.assertNotEqual(0, r.returncode)
        self.assertIn("옛 버전", r.stderr)
        r = self.commit(BCODE_HOME="")
        self.assertEqual(0, r.returncode, "bcode 가 없는 사람도 커밋은 한다")
        self.assertIn("재지 못했다", r.stderr)
        r = self.run_in("sh", ".githooks/run.sh", "pre-push", BCODE_HOME="")
        self.assertNotEqual(0, r.returncode, "올리기 전에는 멈춘다")
        # 구조는 PR 이 대신 보게 해 두면 커버리지까지 온다.
        self.write(".github/workflows/arch.yml", (HARNESS / "templates/arch.yml").read_text())
        self.assertEqual(0, self.commit().returncode)
        r = self.run_in("sh", ".githooks/run.sh", "pre-push", BCODE_HOME="")
        self.assertNotEqual(0, r.returncode)
        self.assertIn("'커버리지' 에서 멈췄다", r.stderr)
        r = self.push(BCODE_HOME="")
        self.assertNotEqual(0, r.returncode, "git 이 부른 푸시도 멈춘다")
        self.assertIn("'커버리지' 에서 멈췄다", r.stderr)

    def test_a_minimum_written_before_the_hooks_is_kept(self):
        self.write(".githooks/coverage.toml", "minimum = 35\n")
        self.git("add", "-A")
        self.install()
        self.assertEqual("minimum = 35\n", self.rule.read_text())
        self.assertEqual(0, self.commit().returncode)

    def test_a_project_without_code_does_not_stop_the_others(self):
        """Vitest 는 잴 코드가 없으면 빈 파일을 만든다."""
        self.install(test='cp report.info "$BCODE_COVERAGE/"; mkdir "$BCODE_COVERAGE/web"; : > "$BCODE_COVERAGE/web/lcov.info"')
        self.measured(rule=(10, 10))
        r = self.commit()
        self.assertEqual(0, r.returncode, r.stderr)
        # 빈 보고서뿐이면 잰 것이 아니다.
        self.write("report.info", "")
        self.assertNotEqual(0, self.commit().returncode)

    def test_a_report_is_read_wherever_and_however_the_tool_writes_it(self):
        python, java = self.PATHS["rule"], "src/ordering/domain/Rule.java"
        lcov = lambda hit: f"SF:{python}\n" + "".join(f"DA:{n},{int(n <= hit)}\n" for n in range(1, 11)) + "end_of_record\n"
        swift = lambda hit: json.dumps({"type": "llvm.coverage.json.export", "data": [{"files": [{"filename": python, "segments": [], "summary": {"lines": {"count": 10, "covered": hit}}}]}]})
        lines = lambda hit: "".join(f'<line nr="{n}" mi="{int(n > hit)}" ci="{int(n <= hit)}"/>' for n in range(1, 11))
        jacoco = lambda hit: f'<report name="a"><package name="ordering/domain"><sourcefile name="Rule.java">{lines(hit)}<counter type="LINE" missed="{10 - hit}" covered="{hit}"/></sourcefile></package></report>'
        for lang, source, text, reports in (
            ("python", python, "def f():\n    return 1\n", (("web/lcov.info", lcov), ("a.json", swift), ("swift/a.json", swift))),
            ("java", java, "package ordering.domain;\n\npublic final class Rule {}\n", (("a.xml", jacoco), ("java/a.xml", jacoco))),
        ):
            self.setUp()
            self.write("archcheck.toml", f'contexts = ["ordering"]\n[[root]]\npath = "src"\nlang = "{lang}"\n')
            self.install(test='sh put.sh "$BCODE_COVERAGE"')
            self.write(source, text)
            for name, report in reports:
                for hit in (10, 1):
                    with self.subTest(name, hit=hit):
                        self.write("put.sh", f'mkdir -p "$1/{Path(name).parent}" && cp report "$1/{name}"\n')
                        self.write("report", report(hit))
                        self.git("add", "-A")
                        r = self.run_in("sh", ".githooks/run.sh", "pre-commit")
                        self.assertEqual(hit == 10, r.returncode == 0, r.stderr + r.stdout)
                        self.assertIn(f"전체 {hit * 10}.0%", r.stderr)

    def test_an_old_check_that_is_off_is_renewed_before_it_is_turned_on(self):
        self.install()
        old = self.repo / ".githooks/run.sh"
        old.write_text("\n".join(line for line in old.read_text().splitlines() if "coverage.toml" not in line))
        self.git("config", "--unset", "core.hooksPath")
        told = self.run_in("sh", str(SCRIPT), "notice", CLAUDE_PROJECT_DIR=str(self.repo)).stdout
        self.assertIn(" install ", told)
        self.assertNotIn(" on ", told)

    def test_a_low_share_is_not_pushed(self):
        """커밋 전 검사를 거치지 않은 커밋도 올리기 전에 막는다."""
        self.install()
        self.assertEqual(0, self.commit().returncode)
        self.measured(rule=(1, 10))
        self.git("add", "-A")
        self.assertEqual(0, self.git("-c", "core.hooksPath=none", "commit", "-q", "-m", "x").returncode)
        r = self.push()
        self.assertNotEqual(0, r.returncode)
        self.assertIn("'커버리지' 에서 멈췄다", r.stderr)
        self.assertIn("전체 10.0%", r.stderr)
        self.measured(rule=(9, 10))
        self.assertEqual(0, self.commit().returncode)
        r = self.push()
        self.assertEqual(0, r.returncode, r.stderr)

    def test_a_file_saved_while_the_checks_run_is_not_taken_for_the_pushed_one(self):
        """검사가 도는 동안 편집기에서 테스트를 저장하면, 올라가지 않는 테스트로 비율을 잰다."""
        self.install(test='cp report.info "$BCODE_COVERAGE/"; [ -z "$SAVED" ] || echo "x = 1" >> "$SAVED"')
        self.measured(rule=(9, 10))
        self.assertEqual(0, self.commit().returncode)
        for measuring in (True, False):
            if not measuring:
                self.git("rm", "-q", ".githooks/coverage.toml")
                self.assertEqual(0, self.commit().returncode)
            self.assertEqual(measuring, self.rule.exists())
            for name in (self.PATHS["rule"], "test_late.py"):
                with self.subTest(name, measuring=measuring):
                    r = self.push(SAVED=name)
                    self.assertNotEqual(0, r.returncode)
                    self.assertIn("검사하는 동안 파일이 바뀌었다", r.stderr)
                    self.assertIn(name, r.stderr)
                self.git("restore", ".")
                self.git("clean", "-fdq")
            r = self.push()
            self.assertEqual(0, r.returncode, r.stderr)

    def test_the_report_folder_inside_the_repo_does_not_stop_the_push(self):
        """임시 폴더를 레포 안에 두면, 훅이 만든 보고서가 검사하는 동안 바뀐 파일로 보인다."""
        self.install(test='cp report.info "$BCODE_COVERAGE/"; [ -z "$SAVED" ] || echo "x = 1" >> "$SAVED"')
        self.assertTrue(self.rule.exists())
        self.measured(rule=(9, 10))
        self.assertEqual(0, self.commit().returncode)
        temp = self.repo / "temp"
        temp.mkdir()
        # Linux 의 mktemp 는 TMPDIR 를 따르고 macOS 의 것은 보지 않는다. TMPDIR 를 바꾸면 macOS 의 git 도 그 폴더에 캐시를 둘 수 있어, mktemp 에만 자리를 준다.
        like_linux = self.home / "bin/mktemp"
        like_linux.parent.mkdir()
        like_linux.write_text('#!/bin/sh\n[ "$*" = -d ] && set -- -d "${REPORTS:-/tmp}/tmp.XXXXXX"\nexec /usr/bin/mktemp "$@"\n')
        like_linux.chmod(0o755)
        self.env["PATH"] = f"{like_linux.parent}:{self.env['PATH']}"
        r = self.push(REPORTS=str(temp), SAVED="temp/left.py")
        self.assertNotEqual(0, r.returncode)
        self.assertIn("검사하는 동안 파일이 바뀌었다", r.stderr)
        (temp / "left.py").unlink()
        r = self.push(REPORTS=str(temp))
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertIn("90.0%", r.stderr)
        self.assertEqual([], list(temp.iterdir()))

    def test_a_branch_switched_while_the_tests_run_is_not_the_one_that_is_pushed(self):
        self.install('[ ! -e "$SWITCH" ] || git switch -q fixed; cp report.info "$BCODE_COVERAGE/"')
        self.measured(rule=(9, 10))
        self.assertEqual(0, self.commit().returncode)
        self.git("switch", "-qc", "fixed")
        self.measured(rule=(10, 10))
        self.assertEqual(0, self.commit().returncode)
        self.git("switch", "-q", "main")
        self.write("../switch", "")
        r = self.push(SWITCH=str(self.home / "switch"))
        self.assertNotEqual(0, r.returncode)
        self.assertIn("검사하는 동안 꺼내 둔 커밋이 바뀌었다", r.stderr)
        self.git("switch", "-q", "main")
        self.assertEqual(0, self.push(SWITCH="/없음").returncode)

    def test_generated_and_excluded_files_and_tests_are_not_counted(self):
        self.install()
        self.write("archcheck.toml", 'contexts = ["ordering"]\ngenerated = ["**/gen.py"]\n[[root]]\npath = "src"\nlang = "python"\n')
        self.rule.write_text('exclude = ["**/other.py"]\n')
        self.measured(rule=(10, 10), other=(0, 10))
        for name in ("gen.py", "test_rule.py"):
            self.write(f"src/ordering/domain/{name}", "x = 1\n")
        r = self.commit()
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertIn("통과 전체 100.0%", r.stderr)

    def test_a_session_is_told_once_when_coverage_is_off(self):
        self.write(self.PATHS["rule"], "x = 1\n")
        self.install()
        told = lambda: self.run_in("sh", str(SCRIPT), "notice", CLAUDE_PROJECT_DIR=str(self.repo)).stdout
        self.assertIn("얼마나 덮는지 보지 않는다", told())
        self.rule.write_text("minimum = 80\n")
        self.assertEqual("", told())

    def test_changing_the_rule_asks_a_person(self):
        self.install()
        event = lambda tool, **given: json.dumps({"hook_event_name": "PreToolUse", "tool_name": tool, "tool_input": given, "cwd": str(self.repo)})
        guard = lambda event: subprocess.run(
            [str(HARNESS / "bin/bcode"), "hook", "guard"], input=event, cwd=self.repo, env=self.env | {"CLAUDE_PROJECT_DIR": str(self.repo)}, capture_output=True, text=True
        ).stdout
        for asked in (
            event("Write", file_path=str(self.rule), content="minimum = 1\n"),
            event("Bash", command="bcode coverage floor report.info > .githooks/coverage.toml"),
            event("Bash", command="git rm .githooks/coverage.toml"),
        ):
            self.assertIn('"ask"', guard(asked), asked)
        self.assertEqual("", guard(event("Bash", command="cat .githooks/coverage.toml")))


if __name__ == "__main__":
    unittest.main()
