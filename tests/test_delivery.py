"""버전 하나에 코드 하나만 나가는지 실제 git 으로 확인한다."""

import os
import re
import shutil
import subprocess
import tempfile
import textwrap
import unittest
from pathlib import Path

HARNESS = Path(__file__).resolve().parents[1]


class Delivery(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name)
        self.env = {k: v for k, v in os.environ.items() if not k.startswith(("GIT_", "GITHUB_"))}
        self.env |= {"HOME": str(self.home), "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1"}
        self.env |= {f"GIT_{who}_{what}": "t@example.com" for who in ("AUTHOR", "COMMITTER") for what in ("NAME", "EMAIL")}
        self.repo = self.home / "내 앱"
        (self.repo / "scripts").mkdir(parents=True)
        (self.repo / "Docs").mkdir()
        self.git("init", "-q", "-b", "main")
        self.git("init", "-q", "--bare", str(self.home / "remote.git"))
        self.git("remote", "add", "origin", (self.home / "remote.git").as_uri())
        script = (HARNESS / "templates/delivery.sh").read_text(encoding="utf-8")
        self.assertEqual(1, script.count("<버전을 찍는 명령>"))
        (self.repo / "scripts/delivery.sh").write_text(script.replace("<버전을 찍는 명령>", "cat VERSION"), encoding="utf-8")
        self.commit("VERSION", "1.40.0\n")

    def git(self, *args, cwd=None):
        return subprocess.run(["git", *args], cwd=cwd or self.repo, env=self.env, check=True, capture_output=True, text=True).stdout

    def commit(self, name, text):
        (self.repo / name).write_text(text)
        self.git("add", "-A")
        self.git("commit", "-q", "-m", name)

    def run_it(self, action, cwd=None, **env):
        return subprocess.run(["sh", "scripts/delivery.sh", action], cwd=cwd or self.repo, env=self.env | env, capture_output=True, text=True)

    def assert_ok(self, r):
        self.assertEqual(0, r.returncode, r.stderr)

    def assert_stopped(self, r, said):
        self.assertEqual(1, r.returncode, r.stdout)
        self.assertIn(said, r.stderr)

    def test_changed_code_needs_a_new_version(self):
        self.assert_ok(self.run_it("claim"))
        self.commit("app.txt", "고침")
        self.assert_stopped(self.run_it("check"), "버전을 올리고")
        self.assert_stopped(self.run_it("claim"), "버전을 올리고")
        self.commit("VERSION", "1.40.1\n")
        self.assert_ok(self.run_it("check"))
        self.assert_ok(self.run_it("claim"))
        self.assertEqual(["delivered/v1.40.0", "delivered/v1.40.1"], self.git("tag", cwd=self.home / "remote.git").split())

    def test_the_same_code_goes_to_every_environment_with_one_version(self):
        self.assert_ok(self.run_it("claim"))
        self.assert_ok(self.run_it("claim"))
        self.git("commit", "-q", "--allow-empty", "-m", "병합 커밋")
        self.assert_ok(self.run_it("claim", GITHUB_REF_TYPE="tag", GITHUB_REF_NAME="v1.40.0"))

    @unittest.skipIf(os.name == "nt", "러너(ubuntu)의 bash 로 도는 단계다")
    def test_the_deploy_workflow_stops_or_hands_the_version_on(self):
        steps = (HARNESS / "templates/workflows/_deploy.yml").read_text(encoding="utf-8")
        step = textwrap.dedent(re.search(r"내보내도 되는가\n        run: \|\n((?: {10}.*\n)+)", steps).group(1))
        files = {"GITHUB_ENV": str(self.home / "env"), "GITHUB_STEP_SUMMARY": str(self.home / "summary")}

        def deploy(environment):
            return subprocess.run(["bash", "-e", "-c", step], cwd=self.repo, env=self.env | files | {"ENVIRONMENT": environment}, capture_output=True, text=True)

        self.assert_ok(deploy("dev"))
        self.assertEqual("VERSION=1.40.0\n", (self.home / "env").read_text())
        self.assertIn("dev 에 올리는 버전: 1.40.0 (", (self.home / "summary").read_text())
        self.commit("app.txt", "고침")
        self.assert_stopped(deploy("stg"), "버전을 올리고")

    def test_documents_do_not_need_a_new_version(self):
        self.assert_ok(self.run_it("claim"))
        self.commit("Docs/run.md", "글")
        self.assert_ok(self.run_it("claim"))

    def test_what_is_not_committed_yet_is_seen_when_asking(self):
        """mode 는 커밋하기 전에 묻는다."""
        self.assert_ok(self.run_it("claim"))
        for change in ("고친 파일", "새 파일"):
            with self.subTest(change=change):
                file = self.repo / ("VERSION" if change == "고친 파일" else "app.txt")
                file.write_text(file.read_text() + "\n" if file.exists() else "x")
                before = self.git("status", "--porcelain"), self.git("ls-files", "-s")
                self.assert_stopped(self.run_it("check"), "버전을 올리고")
                self.assertEqual(before, (self.git("status", "--porcelain"), self.git("ls-files", "-s")))
                self.git("checkout", "-q", ".")

    def test_a_fetch_in_between_does_not_change_the_answer(self):
        self.assert_ok(self.run_it("claim"))
        self.commit("app.txt", "고침")
        self.git("push", "-q", "origin", "main")
        self.git("fetch", "-q", "origin", "main")
        before = self.git("rev-parse", "FETCH_HEAD")
        self.assert_stopped(self.run_it("claim"), "버전을 올리고")
        self.assertEqual(before, self.git("rev-parse", "FETCH_HEAD"))

    def test_a_new_file_hidden_by_the_git_settings_stops(self):
        self.git("config", "status.showUntrackedFiles", "no")
        (self.repo / "added.txt").write_text("x")
        self.assert_stopped(self.run_it("claim"), "커밋하지 않은")

    def test_a_build_script_beside_the_workflows_is_code(self):
        self.assert_ok(self.run_it("claim"))
        (self.repo / ".github").mkdir()
        self.commit(".github/build.sh", "x")
        self.assert_stopped(self.run_it("claim"), "버전을 올리고")

    def test_settings_on_this_computer_do_not_change_the_answer(self):
        lib = self.home / "lib"
        self.git("init", "-q", str(lib))
        self.git("commit", "-q", "--allow-empty", "-m", "하나", cwd=lib)
        self.git("-c", "protocol.file.allow=always", "submodule", "add", "-q", str(lib), "lib")
        self.git("config", "-f", ".gitmodules", "submodule.lib.ignore", "all")
        self.commit("app.txt", "하나")
        self.assert_ok(self.run_it("claim"))
        with self.subTest("서브모듈"):
            self.git("commit", "-q", "--allow-empty", "-m", "둘", cwd=self.repo / "lib")
            self.git("add", "-f", "lib")
            self.git("commit", "-q", "-m", "둘")
            self.assert_stopped(self.run_it("check"), "버전을 올리고")
            self.assert_stopped(self.run_it("claim"), "버전을 올리고")
        with self.subTest("replace"):
            self.git("replace", "HEAD~", "HEAD")
            self.assert_stopped(self.run_it("claim"), "버전을 올리고")
        for flag in ("--assume-unchanged", "--skip-worktree"):
            with self.subTest(flag):
                self.commit("화면.swift", flag)
                self.git("update-index", flag, "화면.swift")
                (self.repo / "화면.swift").unlink()
                for action in ("check", "claim"):
                    self.assert_stopped(self.run_it(action), "화면.swift")
                self.git("update-index", flag.replace("--", "--no-"), "화면.swift")

    def test_a_version_is_looked_up_where_it_is_written(self):
        self.git("init", "-q", "--bare", str(self.home / "fork.git"))
        self.git("remote", "set-url", "--push", "origin", str(self.home / "fork.git"))
        self.assert_stopped(self.run_it("claim"), "pushurl")
        self.assertEqual("", self.git("tag", cwd=self.home / "fork.git"))

    def test_the_same_repository_by_another_address_is_the_same(self):
        script = (self.repo / "scripts/delivery.sh").read_text(encoding="utf-8")
        plain = re.search(r"plain\(\) \{\n.*?\n\}\n", script, re.S).group()
        ways = ("https://github.com/a/b.git", "git@github.com:a/b.git", "ssh://git@github.com/a/b", "https://x-access-token:t@github.com/a/b/")
        said = {subprocess.run(["sh", "-c", f'{plain}plain "$1"', "sh", way], capture_output=True, text=True).stdout for way in ways}
        self.assertEqual({"github.com/a/b\n"}, said)

    def test_a_script_inside_a_product_sees_the_shared_code(self):
        inner = self.repo / "ios/scripts/delivery.sh"
        inner.parent.mkdir(parents=True)
        inner.write_text((self.repo / "scripts/delivery.sh").read_text(encoding="utf-8"), encoding="utf-8")
        self.commit("shared.txt", "하나")
        run = lambda: subprocess.run(["sh", str(inner), "claim"], cwd=inner.parent, capture_output=True, text=True)
        self.assertEqual(0, run().returncode)
        self.commit("shared.txt", "둘")
        self.assertIn("버전을 올리고", run().stderr)

    def test_documents_and_settings_do_not_need_a_new_version(self):
        self.assert_ok(self.run_it("claim"))
        for name in ("Docs/a.md", "Design/a.md", "specs/coupon/tasks.md", "README.md", ".agents/skills/a.md", ".claude/a.md"):
            with self.subTest(name=name):
                (self.repo / name).parent.mkdir(parents=True, exist_ok=True)
                self.commit(name, "x")
                self.assert_ok(self.run_it("check"))
                self.assert_ok(self.run_it("claim"))

    def test_code_beside_the_task_list_is_code(self):
        (self.repo / "specs").mkdir()
        self.assert_ok(self.run_it("claim"))
        self.commit("specs/coupon.rb", "x")
        self.assert_stopped(self.run_it("check"), "버전을 올리고")

    def test_a_document_folder_that_holds_source_is_code(self):
        for folder, path in (("Design", "Design/src"), ("Docs", "./Docs"), ("Design", "scripts/../Design/src"), ("Design", "design/src"), ("Design", None)):
            with self.subTest(folder=folder, path=path):
                self.setUp()
                root = f'[[root]]\npath = "{path}"\nlang = "python"\n' if path else 'root = [{ path = "Design/src", lang = "python" }]\n'
                (self.repo / "archcheck.toml").write_text('contexts = ["theme"]\n' + root)
                (self.repo / folder).mkdir(exist_ok=True)
                self.commit(f"{folder}/theme.js", "red")
                self.assert_ok(self.run_it("claim"))
                self.commit(f"{folder}/theme.js", "blue")
                self.assert_stopped(self.run_it("check"), "버전을 올리고")

    def test_a_task_list_folder_that_holds_source_is_code(self):
        (self.repo / "archcheck.toml").write_text('[[root]]\npath = "specs"\nlang = "python"\n')
        (self.repo / "specs").mkdir()
        self.commit("specs/a.md", "하나")
        self.assert_ok(self.run_it("claim"))
        self.commit("specs/a.md", "둘")
        self.assert_stopped(self.run_it("check"), "버전을 올리고")

    def test_a_config_that_cannot_be_read_is_not_taken_as_no_source(self):
        (self.repo / "archcheck.toml").write_text('[[root]]\npath = "specs"\n')
        self.commit("specs.txt", "x")
        config = self.repo / "archcheck.toml"
        config.chmod(0)
        self.addCleanup(config.chmod, 0o644)
        if os.access(config, os.R_OK):
            self.skipTest("관리자는 언제나 읽는다")
        self.assert_stopped(self.run_it("check"), "archcheck.toml 을 읽지 못했다")

    def test_only_a_plain_version_is_taken(self):
        for version in ("1.040.0", "01.40.0", "1.40", "v1.40.0", "1.40.0-beta", "1.40.0\n1.41.0", ""):
            with self.subTest(version=version):
                (self.repo / "VERSION").write_text(version + "\n")
                self.assert_stopped(self.run_it("version"), "1.2.3 꼴")

    def test_a_version_saved_with_windows_line_ends_is_read(self):
        (self.repo / "VERSION").write_bytes(b"1.40.0\r\n")
        r = self.run_it("version")
        self.assert_ok(r)
        self.assertEqual("1.40.0\n", r.stdout)

    def test_another_folder_named_by_git_is_not_looked_at(self):
        self.assert_ok(self.run_it("claim"))
        old = self.home / "old"
        self.git("worktree", "add", "-q", "--detach", str(old), "HEAD")
        self.commit("app.js", "B")
        for action in ("check", "claim"):
            self.assert_stopped(self.run_it(action, GIT_WORK_TREE=str(old)), "이미 다른 코드로")

    def test_code_in_a_folder_named_like_the_documents_is_compared(self):
        (self.repo / "Docs").rmdir()
        (self.repo / "docs/src").mkdir(parents=True)
        self.commit("docs/src/app.js", "before")
        self.assert_ok(self.run_it("claim"))
        self.commit("docs/src/app.js", "after")
        for action in ("check", "claim"):
            self.assert_stopped(self.run_it(action, GIT_ICASE_PATHSPECS="1"), "이미 다른 코드로")

    def test_two_folders_that_differ_only_by_git_are_not_the_same(self):
        self.git("init", "-q", "--bare", str(self.home / "two.git"))
        self.git("init", "-q", "--bare", str(self.home / "two"))
        for prefix in ("", "file://"):
            self.git("remote", "set-url", "origin", f"{prefix}{self.home}/two.git")
            self.git("remote", "set-url", "--push", "origin", f"{prefix}{self.home}/two")
            self.assert_stopped(self.run_it("claim"), "pushurl")
            self.assertEqual("", self.git("tag", cwd=self.home / "two"))

    def test_another_copy_named_by_the_shell_is_not_used(self):
        self.assert_ok(self.run_it("claim"))
        old = self.home / "old"
        self.git("clone", "-q", str(self.repo), str(old))
        self.commit("app.txt", "고침")
        self.assert_stopped(self.run_it("claim", CDPATH=str(old)), "버전을 올리고")

    def test_a_check_that_changes_the_files_stops(self):
        hook = self.repo / ".git/hooks/pre-push"
        hook.write_text("#!/bin/sh\necho new >VERSION\n")
        hook.chmod(0o755)
        self.assert_stopped(self.run_it("claim"), "VERSION")

    def test_a_new_file_is_not_read(self):
        """아직 무시 목록에 없는 비밀 파일일 수 있다."""
        self.commit(".gitattributes", "*.txt filter=watch\n")
        self.assert_ok(self.run_it("claim"))
        self.git("config", "filter.watch.clean", "cat >>.git/read; echo x")
        (self.repo / "new.txt").write_text("비밀")
        self.assert_stopped(self.run_it("check"), "버전을 올리고")
        self.assert_stopped(self.run_it("claim"), "new.txt")
        self.assertFalse((self.repo / ".git/read").exists())

    def test_a_file_ignored_only_on_this_computer_stops(self):
        self.commit(".gitignore", "build\n")
        self.assert_ok(self.run_it("claim"))
        (self.repo / ".git/info/exclude").write_text("*\n")
        for name in ("build", ".DS_Store"):
            (self.repo / name).write_text("x")
        self.assert_ok(self.run_it("claim"))
        (self.repo / "Local.swift").write_text("x")
        self.assert_stopped(self.run_it("check"), "버전을 올리고")
        self.assert_stopped(self.run_it("claim"), "Local.swift")

    def test_a_branch_switched_while_reading_the_version_stops(self):
        self.commit(".gitignore", "x/\n")
        self.git("switch", "-q", "-c", "other")
        self.commit("VERSION", "1.41.0\n")
        self.git("switch", "-q", "main")
        script = self.repo / "scripts/delivery.sh"
        text = script.read_text(encoding="utf-8").replace("  cat VERSION", "  cat VERSION && git switch -q other")
        (self.repo / "x").mkdir()
        (self.repo / "x/delivery.sh").write_text(text, encoding="utf-8")
        r = subprocess.run(["sh", "x/delivery.sh", "claim"], cwd=self.repo, env=self.env, capture_output=True, text=True)
        self.assert_stopped(r, "커밋이 바뀌었다")
        self.assertEqual("", self.git("tag", cwd=self.home / "remote.git"))

    def test_a_version_put_back_while_asking_stops(self):
        self.assert_ok(self.run_it("claim"))
        self.commit("app.txt", "고침")
        (self.repo / "VERSION").write_text("1.40.1\n")
        self.git("config", "remote.origin.uploadpack", f"git -C '{self.repo}' restore VERSION && git-upload-pack")
        self.assert_stopped(self.run_it("claim"), "버전이 바뀌었다")
        self.assertEqual("delivered/v1.40.0\n", self.git("tag", cwd=self.home / "remote.git"))

    def test_what_is_hidden_inside_a_submodule_stops(self):
        lib = self.home / "lib"
        self.git("init", "-q", str(lib))
        (lib / "lib.swift").write_text("A")
        self.git("add", "-A", cwd=lib)
        self.git("commit", "-q", "-m", "하나", cwd=lib)
        self.git("-c", "protocol.file.allow=always", "submodule", "add", "-q", str(lib), "내 lib")
        self.commit("app.txt", "하나")
        self.assert_ok(self.run_it("claim"))
        inside = self.repo / "내 lib"
        (self.repo / ".git/modules/내 lib/info").mkdir(exist_ok=True)
        (self.repo / ".git/modules/내 lib/info/exclude").write_text("Local.swift\n")
        (inside / "Local.swift").write_text("B")
        self.assert_stopped(self.run_it("check"), "버전을 올리고")
        self.assert_stopped(self.run_it("claim"), "Local.swift")
        (inside / "Local.swift").unlink()
        self.git("update-index", "--skip-worktree", "lib.swift", cwd=inside)
        (inside / "lib.swift").write_text("B")
        for action in ("check", "claim"):
            self.assert_stopped(self.run_it(action), "lib.swift")

    def test_a_file_that_git_sees_as_new_only_when_ignoring_case_stops(self):
        self.commit(".gitignore", "*.json\n!Config.json\n")
        self.assert_ok(self.run_it("claim"))
        (self.repo / "config.json").write_text("{}")
        self.assert_stopped(self.run_it("claim"), "config.json")

    def test_a_file_that_does_not_go_out_is_ignored_inside_a_submodule_too(self):
        lib = self.home / "lib"
        self.git("init", "-q", str(lib))
        (lib / "a.txt").write_text("x")
        self.git("add", "-A", cwd=lib)
        self.git("commit", "-q", "-m", "x", cwd=lib)
        self.git("-c", "protocol.file.allow=always", "submodule", "add", "-q", str(lib), "lib")
        self.git("commit", "-q", "-m", "lib")
        self.assert_ok(self.run_it("claim"))
        (self.repo / "lib/.DS_Store").write_text("x")
        self.assert_ok(self.run_it("claim"))
        (self.repo / "lib/a.txt").write_text("y")
        self.assert_stopped(self.run_it("claim"), "a.txt")

    def test_a_submodule_that_was_not_received_stops(self):
        lib = self.home / "lib"
        self.git("init", "-q", str(lib))
        self.git("commit", "-q", "--allow-empty", "-m", "하나", cwd=lib)
        self.git("-c", "protocol.file.allow=always", "submodule", "add", "-q", str(lib), "내 lib")
        self.commit("app.txt", "하나")
        self.assert_ok(self.run_it("claim"))
        self.git("push", "-q", "origin", "main")
        other = self.home / "other"
        self.git("clone", "-q", "-b", "main", (self.home / "remote.git").as_uri(), str(other))
        for action in ("check", "claim"):
            self.assert_stopped(self.run_it(action, cwd=other), "내 lib")

    @unittest.skipIf(os.name == "nt" or os.geteuid() == 0, "권한으로 막을 수 없다")
    def test_a_folder_that_cannot_be_listed_stops(self):
        self.assert_ok(self.run_it("claim"))
        folder = self.repo / "config"
        folder.mkdir()
        (folder / "local.js").write_text("x")
        folder.chmod(0o111)
        self.addCleanup(folder.chmod, 0o755)
        for action in ("check", "claim"):
            self.assert_stopped(self.run_it(action), "다 보지 못했다")

    def test_a_branch_switched_while_looking_stops(self):
        self.git("switch", "-q", "-c", "other")
        self.commit("app.txt", "다른 것")
        self.git("switch", "-q", "main")
        tools = self.home / "bin"
        tools.mkdir()
        real = shutil.which("git")
        (tools / "git").write_text(f'#!/bin/sh\ncase "$*" in *foreach*) "{real}" switch -q other ;; esac\nexec "{real}" "$@"\n')
        (tools / "git").chmod(0o755)
        self.assert_stopped(self.run_it("claim", PATH=f"{tools}:{self.env['PATH']}"), "커밋이 바뀌었다")
        self.assertEqual("", self.git("tag", cwd=self.home / "remote.git"))

    def test_a_name_that_changed_only_its_case_is_seen(self):
        self.commit("Profile.js", "x")
        self.assert_ok(self.run_it("claim"))
        (self.repo / "Profile.js").rename(self.repo / "profile.js")
        self.assert_stopped(self.run_it("check"), "버전을 올리고")
        self.assert_stopped(self.run_it("claim"), "커밋하지 않은")

    def test_a_branch_switched_while_asking_stops(self):
        self.assert_ok(self.run_it("claim"))
        self.git("switch", "-q", "-c", "other")
        self.commit("app.txt", "다른 것")
        self.git("switch", "-q", "main")
        self.git("config", "remote.origin.uploadpack", f"git -C '{self.repo}' switch -q other && git-upload-pack")
        self.assert_stopped(self.run_it("check"), "커밋이 바뀌었다")

    def test_a_tool_that_fails_is_not_an_answer(self):
        self.assert_ok(self.run_it("claim"))
        self.commit("app.txt", "고침")
        tools = self.home / "bin"
        tools.mkdir()
        for tool in ("awk", "sed"):
            with self.subTest(tool):
                (tools / tool).write_text("#!/bin/sh\nexit 2\n")
                (tools / tool).chmod(0o755)
                for action in ("check", "claim"):
                    self.assert_stopped(self.run_it(action, PATH=f"{tools}:{self.env['PATH']}"), "읽지 못했다")
                (tools / tool).unlink()

    def test_a_new_repository_can_read_its_version(self):
        new = self.home / "new"
        (new / "scripts").mkdir(parents=True)
        (new / "scripts/delivery.sh").write_text((self.repo / "scripts/delivery.sh").read_text(encoding="utf-8"), encoding="utf-8")
        (new / "VERSION").write_text("0.1.0\n")
        self.git("init", "-q", cwd=new)
        self.assertEqual("0.1.0\n", self.run_it("version", cwd=new).stdout)
        self.assert_stopped(self.run_it("check", cwd=new), "아직 커밋이 없다")

    def test_only_the_tag_itself_is_the_record(self):
        self.assert_ok(self.run_it("claim"))
        self.commit("app.txt", "고침")
        self.git("push", "-q", "origin", "HEAD:refs/heads/archive/refs/tags/delivered/v1.40.0")
        self.assert_stopped(self.run_it("claim"), "버전을 올리고")

    def test_asking_does_not_move_a_tag_on_this_computer(self):
        self.git("push", "-q", "origin", "main")
        other = self.home / "other"
        self.git("clone", "-q", "-b", "main", (self.home / "remote.git").as_uri(), str(other))
        (other / "app.txt").write_text("동료")
        self.git("add", "-A", cwd=other)
        self.git("commit", "-q", "-m", "동료", cwd=other)
        self.assert_ok(self.run_it("claim", cwd=other))
        self.git("config", "--add", "remote.origin.fetch", "+refs/tags/*:refs/tags/*")
        self.git("tag", "delivered/v1.40.0")
        before = self.git("rev-parse", "delivered/v1.40.0")
        self.assert_stopped(self.run_it("check"), "버전을 올리고")
        self.assertEqual(before, self.git("rev-parse", "delivered/v1.40.0"))

    def test_asking_changes_nothing(self):
        self.assert_ok(self.run_it("check"))
        self.assertEqual("1.40.0\n", self.run_it("version").stdout)
        self.assertEqual("", self.git("tag", cwd=self.home / "remote.git"))

    def test_a_shallow_checkout_can_tell(self):
        """GitHub 의 checkout 은 마지막 커밋만 받는다."""
        self.assert_ok(self.run_it("claim"))
        self.commit("app.txt", "고침")
        self.git("push", "-q", "origin", "main")
        runner = self.home / "runner"
        self.git("clone", "-q", "--depth", "1", "-b", "main", (self.home / "remote.git").as_uri(), str(runner))
        self.assert_stopped(self.run_it("claim", cwd=runner), "버전을 올리고")
        self.commit("VERSION", "1.41.0\n")
        self.git("push", "-q", "origin", "main")
        self.git("fetch", "-q", "--depth", "1", "origin", "main", cwd=runner)
        self.git("reset", "-q", "--hard", "FETCH_HEAD", cwd=runner)
        self.assert_ok(self.run_it("claim", cwd=runner))

    def test_the_history_on_this_computer_is_kept(self):
        self.commit("app.txt", "하나")
        self.assert_ok(self.run_it("claim"))
        self.commit("Docs/run.md", "글")
        before = self.git("rev-list", "HEAD")
        self.assert_ok(self.run_it("check"))
        self.assertEqual(before, self.git("rev-list", "HEAD"))
        self.assertEqual("false\n", self.git("rev-parse", "--is-shallow-repository"))

    def test_two_at_once_cannot_both_have_the_version(self):
        other = self.home / "other"
        self.git("push", "-q", "origin", "main")
        self.git("clone", "-q", "-b", "main", (self.home / "remote.git").as_uri(), str(other))
        (other / "app.txt").write_text("동료")
        self.git("add", "-A", cwd=other)
        self.git("commit", "-q", "-m", "동료", cwd=other)
        self.assert_ok(self.run_it("claim", cwd=other))
        # 물어본 뒤 적기 전에 동료가 먼저 적은 때를 흉내 낸다.
        script = self.repo / "scripts/delivery.sh"
        text = script.read_text(encoding="utf-8")
        late = text.replace("    look_up\n    unchanged\n", "    sent=\n    unchanged\n", 1)
        self.assertNotEqual(text, late)
        self.commit("scripts/delivery.sh", late)
        self.assert_stopped(self.run_it("claim"), "버전을 올리고")

    def test_what_cannot_be_known_stops(self):
        (self.repo / "app.txt").write_text("커밋 전")
        self.assert_stopped(self.run_it("claim"), "커밋하지 않은")
        (self.repo / "app.txt").unlink()
        self.assert_stopped(self.run_it("claim", GITHUB_REF_TYPE="tag", GITHUB_REF_NAME="v1.39.0"), "v1.39.0")
        for wrong in ("1.40\n", "", "1.40.0\n1.41.0\n", "v1.40.0\n"):
            with self.subTest(wrong=wrong):
                self.commit("VERSION", wrong)
                self.assert_stopped(self.run_it("claim"), "꼴 하나가 아니다")
        self.commit("VERSION", "1.40.0\n")
        self.git("remote", "set-url", "origin", (self.home / "없음.git").as_uri())
        self.assert_stopped(self.run_it("check"), "물어보지 못했다")


if __name__ == "__main__":
    unittest.main()
