"""커밋·푸시 전 검사를 실제 git 으로 확인한다."""

import json
import os
import re
import shutil
import subprocess
import tempfile
import tomllib
import unittest
from pathlib import Path

HARNESS = Path(__file__).resolve().parents[1]
SCRIPT = HARNESS / "scripts" / "git_hooks.sh"


class GitHooks(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name)
        # 사용자의 git 설정과, 이 시험을 부른 훅의 GIT_DIR 이 섞이지 않게 한다.
        self.env = {k: v for k, v in os.environ.items() if not k.startswith(("GIT_", "GITHEAD_")) and k != "CLAUDE_CONFIG_DIR"}
        self.env |= {"HOME": str(self.home), "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1", "BCODE_HOME": str(HARNESS)}
        self.env |= {f"GIT_{who}_{what}": "t@example.com" for who in ("AUTHOR", "COMMITTER") for what in ("NAME", "EMAIL")}
        self.repo = self.home / "내 레포"
        self.repo.mkdir()
        self.git("init", "-q", "-b", "main")
        self.backups = self.repo / ".git/bcode-old-hooks"
        (self.repo / "archcheck.toml").write_text('contexts = ["ordering"]\n[[root]]\npath = "src"\nlang = "typescript"\n')
        (self.repo / "src").mkdir()
        (self.repo / "src/.gitkeep").write_text("")

    def run_in(self, *args, cwd=None, **env):
        return subprocess.run(args, cwd=cwd or self.repo, env=self.env | env, capture_output=True, text=True)

    def backup(self, name):
        """install 이 마지막으로 옮겨 둔 옛 파일."""
        return max(self.backups.glob(f"*/{name}"), key=lambda p: p.parent.stat().st_ctime_ns)

    def git(self, *args, **kw):
        return self.run_in("git", *args, **kw)

    def script(self, *args, **kw):
        return self.run_in("sh", str(SCRIPT), *args, **kw)

    def install(self, *args):
        r = self.script("install", str(self.repo), *args)
        self.assertEqual(0, r.returncode, r.stderr)
        return r

    def without_coverage(self):
        """비율은 test_coverage_hook.py 가 본다. 새 레포에 저절로 켜진 것을 끈다."""
        self.git("rm", "-qf", ".githooks/coverage.toml")

    def package(self, folder, **scripts):
        (folder / "package.json").write_text(json.dumps({"scripts": scripts}))

    def commit(self, name="a.txt", text="x"):
        (self.repo / name).parent.mkdir(parents=True, exist_ok=True)
        (self.repo / name).write_text(text)
        self.git("add", "-A")
        return self.git("commit", "-q", "-m", name)

    def test_commit_runs_lint_and_tests_and_push_also_builds(self):
        self.install("--lint", "echo L >> ../log", "--test", "echo T >> ../log", "--build", "echo B >> ../log")
        log = self.home / "log"
        r = self.commit()
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertEqual("L\nT\n", log.read_text())
        log.unlink()
        self.git("init", "-q", "--bare", str(self.home / "remote.git"))
        r = self.git("push", "-q", str(self.home / "remote.git"), "main")
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertEqual("L\nT\nB\n", log.read_text())
        log.unlink()
        r = self.git("push", "-q", str(self.home / "remote.git"), "main:other")
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertFalse(log.exists(), "원격에 이미 있는 커밋은 다시 검사하지 않는다")
        r = self.git("push", "-q", str(self.home / "remote.git"), ":other")
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertFalse(log.exists(), "지우기만 하는 푸시는 검사하지 않는다")

    def push(self, ref="main", remote=None):
        return self.git("push", "-q", remote or "origin", ref)

    def with_remote(self):
        self.install("--lint", "true", "--test", "true", "--build", "echo B >> ../log")
        self.commit()
        self.git("init", "-q", "--bare", str(self.home / "remote.git"))
        self.git("remote", "add", "origin", str(self.home / "remote.git"))
        r = self.push()
        self.assertEqual(0, r.returncode, r.stderr)

    def test_a_push_stops_when_the_folder_is_not_what_is_pushed(self):
        """검사하는 것은 폴더다. 폴더에만 있는 파일로 통과하면 깨진 커밋이 올라간다."""
        self.with_remote()
        self.commit("b.txt")
        for name, text in (("새 파일.txt", "x"), ("a.txt", "고침")):
            before = (self.repo / name).read_text() if (self.repo / name).exists() else None
            (self.repo / name).write_text(text)
            r = self.push()
            self.assertNotEqual(0, r.returncode, name)
            self.assertIn(name, r.stderr)
            (self.repo / name).unlink() if before is None else (self.repo / name).write_text(before)
        (self.repo / "src/.DS_Store").write_text("")
        self.assertEqual(0, self.push().returncode, "Finder 가 만드는 파일은 코드가 아니다")

    def test_a_push_of_another_commit_than_the_one_checked_out_stops(self):
        self.with_remote()
        self.git("switch", "-q", "-c", "other")
        self.commit("b.txt")
        self.git("switch", "-q", "main")
        r = self.push("other")
        self.assertNotEqual(0, r.returncode)
        self.assertIn("꺼내", r.stderr)

    def test_a_push_without_new_commits_is_not_checked(self):
        """배포할 때 이미 올린 커밋에 태그를 붙이거나 stable 을 옮긴다. 다른 일을 하던 폴더에서도 할 수 있어야 한다."""
        self.with_remote()
        self.git("tag", "v1.0.0")
        self.commit("b.txt")
        (self.repo / "c.txt").write_text("하던 일")
        (self.home / "log").unlink()
        for ref in ("refs/tags/v1.0.0", "v1.0.0^{}:refs/heads/stable"):
            r = self.push(ref)
            self.assertEqual(0, r.returncode, r.stderr)
        # 배포 도구가 태그로만 올린 커밋으로 stable 을 옮긴다. 주소로 올려도 같다.
        remote = str(self.home / "remote.git")
        made = self.git("commit-tree", "v1.0.0^{tree}", "-p", "v1.0.0", "-m", "배포", cwd=remote).stdout.strip()
        self.git("tag", "v2.0.0", made, cwd=remote)
        self.git("fetch", "-q", "--tags")
        for to in ("origin", remote):
            r = self.push("v2.0.0^{}:refs/heads/stable" if to == "origin" else "v2.0.0^{}:refs/heads/again", to)
            self.assertEqual(0, r.returncode, r.stderr)
        self.assertFalse((self.home / "log").exists())
        # PR 의 커밋은 브랜치에 들어온 것이 아니다. 훅 없이 올라왔을 수 있다.
        pull = self.git("commit-tree", "v1.0.0^{tree}", "-p", "v1.0.0", "-m", "PR", cwd=remote).stdout.strip()
        self.git("update-ref", "refs/pull/1/head", pull, cwd=remote)
        self.git("fetch", "-q", "origin", "refs/pull/1/head")
        self.assertNotEqual(0, self.push("FETCH_HEAD:refs/heads/from-pr").returncode)

    def test_a_failure_in_any_line_stops_the_commit_and_says_which_step(self):
        self.install("--lint", "true", "--test", "false", "--test", "true", "--build", "true")
        r = self.commit()
        self.assertNotEqual(0, r.returncode)
        self.assertIn("'테스트' 에서 멈췄다", r.stderr)
        self.assertNotEqual(0, self.git("rev-parse", "-q", "--verify", "HEAD").returncode)

    def test_a_structure_violation_stops_the_commit(self):
        self.install("--lint", "true", "--test", "true", "--build", "true")
        for layer, code in {"domain": 'import { b } from "../application/b";\nexport const a = b;\n', "application": "export const b = 1;\n"}.items():
            folder = self.repo / "src/ordering" / layer
            folder.mkdir(parents=True)
            (folder / ("a.ts" if layer == "domain" else "b.ts")).write_text(code)
        r = self.commit()
        self.assertNotEqual(0, r.returncode)
        self.assertIn("[A03]", r.stderr)
        self.assertIn("'구조 검사' 에서 멈췄다", r.stderr)

    def test_a_document_that_no_longer_matches_the_code_stops_the_commit(self):
        self.install("--lint", "true", "--test", 'test -z "${BCODE_INDEX:-}${GIT_INDEX_FILE:-}"', "--build", "true")
        r = self.run_in(str(HARNESS / "bin/bcode"), "docs", "write")
        self.assertEqual(0, r.returncode, r.stderr)
        r = self.commit()
        self.assertEqual(0, r.returncode, r.stderr)
        self.without_coverage()
        r = self.commit("src/ordering/domain/order.ts", "export const x = 1;\n")
        self.assertNotEqual(0, r.returncode)
        self.assertIn("structure.md 이 코드와 다르다", r.stderr)
        self.assertIn("domains/ordering.md", r.stderr)
        (self.repo / "Docs/domains").mkdir()
        (self.repo / "Docs/domains/ordering.md").write_text("# 주문\n")
        r = self.run_in(str(HARNESS / "bin/bcode"), "docs", "write")
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertNotEqual(0, self.git("commit", "-q", "-m", "문서를 넣지 않음").returncode)
        self.git("add", "Docs/domains")
        r = self.git("commit", "-q", "-a", "-m", "모두")
        self.assertEqual(0, r.returncode, r.stderr)

    def test_a_document_missing_only_from_the_folder_is_still_checked(self):
        self.install("--lint", "true", "--test", "true", "--build", "true")
        self.assertEqual(0, self.run_in(str(HARNESS / "bin/bcode"), "docs", "write").returncode)
        r = self.commit()
        self.assertEqual(0, r.returncode, r.stderr)
        page = self.repo / "Docs/structure.md"
        page.write_text(page.read_text() + "손으로 고침\n")
        self.git("add", "Docs")
        for moved in (self.repo.parent / "moved-docs", self.repo / "DOCS"):
            with self.subTest(moved=moved.name):
                (self.repo / "Docs" if (self.repo / "Docs").exists() else self.repo.parent / "moved-docs").rename(moved)
                r = self.git("commit", "-q", "-m", "폴더를 치움")
                self.assertNotEqual(0, r.returncode)
                self.assertIn("structure.md 이 코드와 다르다", r.stderr)

    SECRET = "FAKE_KEY=not-a-real-value"

    def assert_stopped_by_secret(self, r, *paths):
        self.assertNotEqual(0, r.returncode)
        self.assertIn("'비밀 파일 검사' 에서 멈췄다", r.stderr)
        for path in paths:
            self.assertIn(path, r.stderr)
        for way in (".gitignore", "env.example"):
            self.assertIn(way, r.stderr)
        self.assertNotIn("not-a-real-value", r.stdout + r.stderr)

    def without_hooks(self, *args):
        """훅을 건너뛰거나 켜지 않은 컴퓨터에서 한 일."""
        r = self.git("-c", "core.hooksPath=/dev/null", *args)
        self.assertEqual(0, r.returncode, r.stderr)

    def test_a_secret_file_stops_the_commit(self):
        self.install("--lint", "true", "--test", "true", "--build", "true")
        for name in (".env", "서버 설정/.env.local", "ios/Dist Key.P8", "앱/KeyStore.Properties"):
            with self.subTest(name=name):
                self.assert_stopped_by_secret(self.commit(name, self.SECRET), name)
                # git 이 이름을 글자 그대로 보게 해도(Magit 의 기본값) 같다.
                self.assert_stopped_by_secret(self.git("--literal-pathspecs", "commit", "-q", "-m", "x"), name)
                self.git("rm", "-q", "--cached", "--", name)
                (self.repo / name).unlink()
        for name in ("env.example", ".claude/settings.json", "src/environment.txt"):
            r = self.commit(name, "{}")
            self.assertEqual(0, r.returncode, r.stderr)

    def test_a_secret_file_already_in_the_repo_can_be_removed_but_not_changed(self):
        self.install("--lint", "true", "--test", "true", "--build", "true")
        (self.repo / ".env").write_text(self.SECRET)
        self.git("add", "-A")
        self.without_hooks("commit", "-q", "-m", "예전 커밋")
        self.assertEqual(0, self.commit("a.txt").returncode, "건드리지 않은 파일로 막지 않는다")
        (self.repo / ".env").write_text(self.SECRET + "2")
        self.assert_stopped_by_secret(self.git("commit", "-q", "-a", "-m", "고침"), ".env")
        self.git("mv", "-f", ".env", "prod.env.txt")
        self.git("mv", "prod.env.txt", ".env.prod")
        self.assert_stopped_by_secret(self.git("commit", "-q", "-m", "이름 바꿈"), ".env.prod")
        self.git("rm", "-q", "-f", "--cached", ".env.prod")
        r = self.git("commit", "-q", "-m", "지움")
        self.assertEqual(0, r.returncode, r.stderr)

    def test_a_merge_is_not_blamed_for_what_the_other_branch_already_had(self):
        self.install("--lint", "true", "--test", "true", "--build", "true")
        self.commit()
        self.git("switch", "-q", "-c", "other")
        (self.repo / ".env").write_text(self.SECRET)
        (self.repo / "b.txt").write_text("other")
        self.git("add", "-A")
        self.without_hooks("commit", "-q", "-m", "예전 커밋")
        self.git("switch", "-q", "main")
        self.commit("c.txt")
        r = self.git("merge", "--no-edit", "other")
        self.assertEqual(0, r.returncode, r.stderr)
        self.git("reset", "-q", "--hard", "HEAD~1")
        # 충돌을 풀고 하는 커밋도 같다. 풀면서 새로 넣은 것은 막는다.
        self.commit("b.txt", "main")
        self.assertNotEqual(0, self.git("merge", "--no-edit", "other").returncode)
        self.assert_stopped_by_secret(self.commit("new.pem", self.SECRET), "new.pem")
        self.git("rm", "-q", "-f", "--cached", "new.pem")
        (self.repo / "new.pem").unlink()
        r = self.commit("b.txt", "both")
        self.assertEqual(0, r.returncode, r.stderr)

    def test_a_secret_file_anywhere_in_the_pushed_commits_stops_the_push(self):
        self.with_remote()
        for folder in ("", "서버 설정/"):
            with self.subTest(folder=folder):
                name = folder + ".env"
                start = self.git("rev-parse", "HEAD").stdout.strip()
                # 옆 브랜치에서 넣고 지운 뒤 합쳐도 기록에 남는다.
                self.git("switch", "-q", "-c", "side")
                (self.repo / name).parent.mkdir(exist_ok=True)
                (self.repo / name).write_text(self.SECRET)
                self.git("add", "-A")
                self.without_hooks("commit", "-q", "-m", "넣음")
                added = self.git("rev-parse", "HEAD").stdout.strip()
                self.git("rm", "-q", "--", name)
                r = self.git("commit", "-q", "-m", "지움")
                self.assertEqual(0, r.returncode, r.stderr)
                self.git("switch", "-q", "main")
                self.commit("main.txt", folder)
                self.without_hooks("merge", "-q", "--no-edit", "side")
                (self.home / "log").unlink(missing_ok=True)
                for remote in ("origin", str(self.home / "remote.git")):
                    r = self.push(remote=remote)
                    self.assert_stopped_by_secret(r, name, added[:10])
                self.assertFalse((self.home / "log").exists(), "가장 먼저 본다")
                self.git("reset", "-q", "--hard", start)
                self.git("branch", "-q", "-D", "side")

    def test_a_secret_file_the_remote_already_has_does_not_stop_later_pushes(self):
        self.with_remote()
        (self.repo / ".env").write_text(self.SECRET)
        self.git("add", "-A")
        self.without_hooks("commit", "-q", "-m", "예전 커밋")
        remote = str(self.home / "remote.git")
        self.without_hooks("push", "-q", remote, "main")
        self.commit("b.txt")
        # 주소로 올리면 이 컴퓨터의 origin/main 은 원격의 새 커밋을 모른다.
        for to in (remote, "origin"):
            r = self.push(remote=to)
            self.assertEqual(0, r.returncode, r.stderr)

    def legacy_secret(self):
        """원격에 이미 올라가 있는 비밀 파일."""
        self.with_remote()
        (self.repo / ".env").write_text(self.SECRET)
        self.git("add", "-A")
        self.without_hooks("commit", "-q", "-m", "예전 커밋")
        self.without_hooks("push", "-q", "origin", "main")

    def test_a_secret_file_is_looked_for_in_what_the_new_address_lacks(self):
        """origin 의 주소를 바꿔도 이 컴퓨터의 origin/main 은 옛 원격의 것이다."""
        self.legacy_secret()
        self.git("init", "-q", "--bare", str(self.home / "empty.git"))
        self.git("remote", "set-url", "origin", str(self.home / "empty.git"))
        self.commit("b.txt")
        self.assert_stopped_by_secret(self.push(), ".env")

    def test_a_secret_file_under_a_commit_this_computer_has_not_seen_does_not_stop_the_push(self):
        self.legacy_secret()
        remote, peer = str(self.home / "remote.git"), self.home / "peer"
        self.git("clone", "-q", "-b", "main", remote, str(peer))
        self.git("commit", "-q", "--allow-empty", "-m", "동료", cwd=peer)
        r = self.git("push", "-q", "origin", "main", cwd=peer)
        self.assertEqual(0, r.returncode, r.stderr)
        self.git("switch", "-q", "-c", "feature")
        self.commit("b.txt")
        self.git("remote", "remove", "origin")
        refs = self.git("for-each-ref").stdout
        real, bin_dir = shutil.which("git"), self.home / "bin"
        bin_dir.mkdir()
        sha = self.git("rev-parse", "HEAD").stdout.strip()
        for broken in ("cat-file --batch-check", "fetch -q"):
            (bin_dir / "git").write_text(f'#!/bin/sh\ncase "$*" in *"{broken}"*) exit 128 ;; esac\nexec "{real}" "$@"\n')
            (bin_dir / "git").chmod(0o755)
            r = subprocess.run(["sh", ".githooks/run.sh", "pre-push", remote, remote], input=f"refs/heads/feature {sha} refs/heads/feature {'0' * 40}\n",
                               cwd=self.repo, env=self.env | {"PATH": f"{bin_dir}:{self.env['PATH']}"}, capture_output=True, text=True)
            self.assertEqual(1, r.returncode, broken)
            self.assertIn("확인하지 못했다", r.stderr)
            self.assertNotIn("--amend", r.stderr)
        r = self.push("feature", remote)
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertEqual(refs, self.git("for-each-ref").stdout, "브랜치와 태그를 건드리지 않는다")

    def test_a_shallow_clone_is_not_trusted_to_know_what_another_remote_has(self):
        self.legacy_secret()
        clone, other = self.home / "shallow", str(self.home / "other.git")
        self.git("clone", "-q", "--depth", "1", "-b", "main", f"file://{self.home / 'remote.git'}", str(clone))
        self.script("on", str(clone))
        self.git("init", "-q", "--bare", other)
        r = self.git("push", "-q", other, "main", cwd=clone)
        self.assertEqual(1, r.returncode)
        self.assertIn("'비밀 파일 검사' 에서 멈췄다", r.stderr)
        # 받은 곳에 그대로 이어 올리는 것은 이력이 끊겨 있어도 된다.
        self.git("switch", "-q", "-c", "feature", cwd=clone)
        self.git("commit", "-q", "--allow-empty", "-m", "x", cwd=clone)
        self.commit("next.txt")
        self.assertEqual(0, self.push().returncode)
        r = self.git("push", "-q", "origin", "feature", cwd=clone)
        self.assertEqual(0, r.returncode, r.stderr)

    def test_variables_from_outside_do_not_change_what_is_looked_for(self):
        self.legacy_secret()
        self.git("init", "-q", "--bare", str(self.home / "empty.git"))
        names = set(re.findall(r"\b([a-z_]+)=", (HARNESS / "templates/githooks/run.sh").read_text()))
        self.assertIn("found", names)
        for value in ("--check", "-p", "x"):
            with self.subTest(value=value):
                r = self.git("push", "-q", str(self.home / "empty.git"), "main", **dict.fromkeys(names, value))
                self.assertIn("'비밀 파일 검사' 에서 멈췄다", r.stderr)
                self.assertNotIn(self.SECRET.strip(), r.stderr)
                self.assertNotIn("확인하지 못했다", r.stderr)

    def test_a_shallow_clone_that_cannot_tell_says_how_to_get_the_history(self):
        self.legacy_secret()
        self.commit("change.txt")
        self.assertEqual(0, self.push().returncode)
        url, clone = f"file://{self.home / 'remote.git'}", self.home / "shallow"
        self.git("clone", "-q", "--depth", "3", "-b", "main", url, str(clone))
        self.script("on", str(clone))
        self.git("switch", "-q", "-c", "feature", cwd=clone)
        self.git("commit", "-q", "--allow-empty", "-m", "x", cwd=clone)
        self.commit("next.txt")
        self.assertEqual(0, self.push().returncode)
        self.git("fetch", "-q", "--depth", "1", "origin", "main", cwd=clone)
        r = self.git("push", "-q", "origin", "feature", cwd=clone)
        self.assertEqual(1, r.returncode)
        self.assertIn("git fetch --unshallow", r.stderr)
        self.assertEqual(0, self.git("fetch", "-q", "--unshallow", cwd=clone).returncode)
        r = self.git("push", "-q", "origin", "feature", cwd=clone)
        self.assertEqual(0, r.returncode, r.stderr)

    def test_a_tag_on_a_folder_the_remote_already_has_does_not_stop_the_push(self):
        self.legacy_secret()
        self.git("tag", "now", "HEAD^{tree}")
        self.commit("b.txt")
        self.assertEqual(0, self.push().returncode)
        self.git("tag", "before", "HEAD^^{tree}")
        # 하위 폴더 하나에 붙인 태그와, 원격에 태그로만 있는 폴더.
        (self.repo / "설정").mkdir()
        for name in ("server.pem", 'a"b\n c.pem'):
            (self.repo / "설정" / name).write_text("하위 폴더의 값")
        self.git("add", "-A")
        self.without_hooks("commit", "-q", "-m", "예전 하위 폴더")
        self.without_hooks("push", "-q", "origin", "main")
        self.git("tag", "part", "HEAD:설정")
        (self.repo / "alone.pem").write_text("태그로만 있는 값")
        self.git("add", "-A")
        self.git("tag", "alone", self.git("write-tree").stdout.strip())
        self.git("tag", "again", "alone")
        self.without_hooks("push", "-q", "origin", "alone")
        for tag in ("now", "before", "part", "again"):
            with self.subTest(tag=tag):
                r = self.push(tag)
                self.assertEqual(0, r.returncode, r.stderr)
        self.git("init", "-q", "--bare", str(self.home / "empty.git"))
        self.assert_stopped_by_secret(self.push("now", str(self.home / "empty.git")), "refs/tags/now")

    def test_a_secret_file_the_remote_keeps_outside_branches_and_tags_does_not_stop_the_push(self):
        self.legacy_secret()
        self.without_hooks("push", "-q", "origin", "main:refs/archive/main")
        self.git("symbolic-ref", "HEAD", "refs/heads/none", cwd=self.home / "remote.git")
        self.without_hooks("push", "-q", "origin", ":main")
        self.commit("b.txt")
        r = self.push("main:refs/archive/main")
        self.assertEqual(0, r.returncode, r.stderr)

    def test_a_failed_install_leaves_the_working_hooks_alone(self):
        self.install()
        broken = self.home / "broken"
        for part in ("scripts/git_hooks.sh", "templates/githooks"):
            self.run_in("mkdir", "-p", str((broken / part).parent))
            self.run_in("cp", "-R", str(HARNESS / part), str(broken / part))
        before = {f.name: f.read_bytes() for f in (self.repo / ".githooks").iterdir()}
        r = self.run_in("sh", str(broken / "scripts/git_hooks.sh"), "install", str(self.repo))
        self.assertEqual(1, r.returncode, "규칙 파일이 없는 사본")
        self.assertEqual(before, {f.name: f.read_bytes() for f in (self.repo / ".githooks").iterdir()})

    def test_a_folder_that_cannot_be_written_keeps_the_working_hooks(self):
        self.install("--lint", "true", "--test", "true", "--build", "true")
        hooks = self.repo / ".githooks"
        (hooks / "secret_names.txt").unlink()
        (hooks / "run.sh").write_text("#!/bin/sh\n# bcode 가 만든 파일이다\necho 옛 훅\n")
        hooks.chmod(0o555)
        try:
            r = self.script("install", str(self.repo))
        finally:
            hooks.chmod(0o755)
        self.assertEqual(1, r.returncode)
        self.assertIn("옛 훅", (hooks / "run.sh").read_text())
        self.install()
        self.assertEqual(0, self.commit().returncode)
        self.assertEqual([], list(hooks.glob(".new*")))

    def install_while_switching(self, when, before="", instead='exec REAL "$@"', switch="REAL"):
        """설치가 git -C <레포> <when> 을 부를 때마다, 먼저 팀의 훅이 있는 브랜치로 바꾸려 한다. (설치, 지금 브랜치, 훅의 내용)"""
        self.setUp()
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "x")
        self.git("switch", "-q", "-c", "team")
        hook = self.repo / ".githooks/pre-commit"
        hook.parent.mkdir()
        hook.write_text("echo TEAM\n")
        self.git("add", ".githooks")
        self.git("commit", "-q", "-m", "팀의 훅")
        self.git("switch", "-q", "main")
        if before:
            self.assertEqual(0, self.run_in("sh", "-c", before).returncode)
        tried = self.home / "tried"
        path = self.stand_in("git", f"""case "${{3-}} ${{4-}} " in "{when} "*)
          : >"{tried}"; {switch} -C "{self.repo}" switch -q team 2>/dev/null; {instead} ;; esac
          exec REAL "$@"
        """)
        r = self.script("install", str(self.repo), "--lint", "true", "--test", "true", "--build", "true", **path)
        self.assertTrue(tried.exists(), "브랜치를 바꿔 보지 못했다")
        self.assertEqual([], [p.name for p in (self.repo / ".git").glob("*.lock")])
        return r, self.git("branch", "--show-current").stdout.strip(), hook.read_text() if hook.exists() else ""

    def test_hooks_of_a_branch_switched_to_meanwhile_are_not_replaced(self):
        # 잠그기 전에 바뀌면 그 브랜치의 훅을 보고 멈춘다. 잠근 뒤에는 바꿀 수 없다.
        with self.subTest("잠그기 전"):
            r, branch, hook = self.install_while_switching("rev-parse --git-dir")
            self.assertEqual((1, "team", "echo TEAM\n"), (r.returncode, branch, hook), r.stderr)
        for when in ("config", "check-ignore", "ls-files"):
            with self.subTest(when):
                r, branch, hook = self.install_while_switching(when)
                self.assertEqual((0, "main"), (r.returncode, branch), r.stderr)
                self.assertIn("run.sh", hook)

    def test_installing_stops_when_the_branch_changed_past_the_lock(self):
        # 인덱스를 따로 쓰는 git 은 .git/index.lock 에 막히지 않는다.
        r, branch, hook = self.install_while_switching("check-ignore", "cp .git/index .git/other", switch="GIT_INDEX_FILE=.git/other REAL")
        self.assertEqual((1, "team", "echo TEAM\n"), (r.returncode, branch, hook), r.stderr)
        self.assertEqual(["pre-commit"], [p.name for p in (self.repo / ".githooks").iterdir()])
        self.assertEqual("", self.git("config", "core.hooksPath").stdout)

    def test_installing_stops_when_the_branch_cannot_be_read(self):
        for when in ("symbolic-ref -q", "rev-parse -q"):
            with self.subTest(when):
                self.setUp()
                path = self.stand_in("git", f'[ "${{3-}} ${{4-}}" != "{when}" ] || exit 128\nexec REAL "$@"\n')
                r = self.script("install", str(self.repo), **path)
                self.assertEqual(1, r.returncode, r.stdout)
                self.assertFalse((self.repo / ".githooks").exists())
                self.assertFalse((self.repo / ".git/index.lock").exists())

    def test_a_stop_signal_right_after_locking_leaves_no_lock(self):
        path = self.stand_in("git", '[ "${3-}" != symbolic-ref ] || kill -TERM $PPID\nexec REAL "$@"\n')
        # 셸이 $( ) 를 따로 떼어 돌리면 $PPID 는 그 안쪽이다. 어느 쪽이 멈춰도 잠금은 남지 않아야 한다.
        self.assertNotEqual(0, self.script("install", str(self.repo), **path).returncode)
        self.assertFalse((self.repo / ".git/index.lock").exists())
        self.install()

    def test_installing_stops_when_it_cannot_take_the_lock_git_uses(self):
        for name, args in {
            "git 폴더를 모른다": ("rev-parse --git-dir", "", "exit 128"),
            "인덱스가 링크다": ("rev-parse --git-dir", "mv .git/index .git/data && ln -s data .git/index"),
        }.items():
            with self.subTest(name):
                r, _, hook = self.install_while_switching(*args)
                self.assertEqual(1, r.returncode, r.stdout)
                self.assertIn("바꾼 것은 없다", r.stderr)
                self.assertIn(hook, ("", "echo TEAM\n"))
                self.assertFalse((self.repo / "index.lock").exists())

    def test_an_old_version_of_the_hooks_is_told(self):
        self.install()
        self.assertEqual("", self.script("notice", CLAUDE_PROJECT_DIR=str(self.repo)).stdout)
        (self.repo / ".githooks/run.sh").write_text("#!/bin/sh\n# bcode 가 만든 파일이다\n")
        self.assertIn(" install ", self.script("notice", CLAUDE_PROJECT_DIR=str(self.repo)).stdout)

    def test_updating_keeps_commands_the_repo_added_to_a_hook(self):
        self.install("--lint", "true", "--test", "true", "--build", "true")
        hooks = [self.repo / ".githooks" / name for name in ("pre-commit", "pre-push", "pre-merge-commit")]
        for hook in hooks:
            hook.write_text(hook.read_text().replace("exec sh", "echo TEAM >&2\nexec sh"))
        hooks[0].write_text('#!/bin/sh\necho TEAM >&2\nexec sh .githooks/run.sh "pre-commit"\n')
        self.commit()
        # 아직 git add 하지 않은 것은 그대로 둔다.
        hooks[1].write_text(hooks[1].read_text() + "# 나만\n")
        mine = [hook.read_text() for hook in hooks]
        self.assertEqual(3, self.install().stdout.count("이 레포에서 고친 것"))
        self.assertEqual(mine, [hook.read_text() for hook in hooks])
        self.assertEqual(" M .githooks/pre-push\n", self.git("status", "--porcelain").stdout)

    def test_a_command_that_reads_what_is_pushed_first_does_not_skip_the_checks(self):
        self.with_remote()
        commands = self.repo / ".githooks/commands.sh"
        commands.write_text(commands.read_text().replace("echo B >> ../log", "echo BUILD >&2; false"))
        hook = self.repo / ".githooks/pre-push"
        hook.write_text(hook.read_text().replace("exec sh", "cat >/dev/null\nexec sh"))
        self.commit("b.txt")
        r = self.push()
        self.assertNotEqual(0, r.returncode)
        self.assertIn("BUILD", r.stderr)
        # 올릴 것이 없으면 전처럼 지나간다.
        self.git("push", "-q", "--no-verify", "origin", "main")
        r = self.push()
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertNotIn("BUILD", r.stderr)

    def test_updating_replaces_a_hook_that_no_longer_checks_and_keeps_a_copy(self):
        self.install("--lint", "true", "--test", "true", "--build", "true")
        hook = self.repo / ".githooks/pre-push"
        made = hook.read_text()
        hook.write_text('#!/bin/sh\n# exec sh "$(dirname "$0")/run.sh" pre-push\necho TEAM\n')
        self.commit()
        self.assertIn("검사를 부르지 않아", self.install().stdout)
        self.assertEqual(made, hook.read_text())
        self.assertIn("echo TEAM", self.backup("pre-push").read_text())

    def test_putting_back_does_not_touch_a_hook_that_was_not_replaced_yet(self):
        self.install("--lint", "true", "--test", "true", "--build", "true")
        self.commit()
        hook = self.repo / ".githooks/pre-push"
        for at in ("secret_names.txt", "pre-push"):
            with self.subTest(at):
                self.git("checkout", "-q", "--", ".githooks")
                shutil.rmtree(self.home / "stand-in-mv", ignore_errors=True)
                path = self.stand_in("mv", f'case "$*" in *"/before/"*) ;; *".new."*"/{at} "*) echo "# EDIT" >>"{hook}"; exit 1 ;; esac\nexec REAL "$@"\n')
                r = self.script("install", str(self.repo), **path)
                self.assertIn("쓰던 훅으로 되돌렸다", r.stderr)
                self.assertIn("# EDIT", hook.read_text())

    def test_cdpath_does_not_confuse_where_git_is(self):
        self.assertEqual(0, self.script("install", ".", CDPATH=".").returncode)

    def test_a_fresh_clone_of_old_hooks_is_told_to_update_not_just_turn_on(self):
        self.install()
        self.git("config", "--unset", "core.hooksPath")
        (self.repo / ".githooks/run.sh").write_text("#!/bin/sh\n# bcode 가 만든 파일이다\n")
        told = self.script("notice", CLAUDE_PROJECT_DIR=str(self.repo)).stdout
        self.assertIn(" install ", told)
        self.assertNotIn(".sh\" on ", told)

    def test_updating_old_hooks_keeps_a_file_that_had_the_name_of_the_list(self):
        self.install()
        run, names = self.repo / ".githooks/run.sh", self.repo / ".githooks/secret_names.txt"
        run.write_text("#!/bin/sh\n# bcode 가 만든 파일이다\n")
        names.write_text("팀의 것\n")
        self.install()
        self.assertEqual("팀의 것\n", self.backup("secret_names.txt").read_text())
        for f in (self.repo / ".githooks").iterdir():
            self.assertNotIn("팀의 것", f.read_text(), "커밋에 섞이거나 푸시를 막을 자리에 두지 않는다")
        self.install()
        self.assertEqual("팀의 것\n", self.backup("secret_names.txt").read_text(), "우리가 만든 목록은 옮기지 않는다")

    def test_backups_of_two_working_folders_do_not_overwrite_each_other(self):
        self.commit()
        peer = self.home / "peer"
        self.git("worktree", "add", "-q", "-b", "peer", str(peer))
        for top, text in ((self.repo, "A"), (peer, "B")):
            (top / ".githooks").mkdir()
            (top / ".githooks/pre-commit").write_text(text)
            r = self.script("install", str(top), "--replace")
            self.assertEqual(0, r.returncode, r.stderr)
        self.assertEqual({"A", "B"}, {p.read_text() for p in self.backups.glob("*/pre-commit")})

    def test_a_tool_that_breaks_while_looking_stops_the_push(self):
        """실패를 "없음"으로 읽으면 아무것도 보지 않고 통과한다."""
        self.with_remote()
        self.commit("b.txt")
        run = self.repo / ".githooks/run.sh"
        real = shutil.which("git")
        for tool, text in {
            "sed": "exit 1",
            "sed -n": 'case "$1" in -n) exit 2 ;; esac\nexec /usr/bin/sed "$@"',
            "awk": "exit 1",
            "git": f'case "$*" in "rev-list -n 1 "*) exit 128 ;; esac\nexec "{real}" "$@"',
        }.items():
            with self.subTest(tool=tool):
                broken = self.home / f"bin-{tool}"
                broken.mkdir()
                path = broken / tool.split()[0]
                path.write_text(f"#!/bin/sh\n{text}\n")
                path.chmod(0o755)
                sha = self.git("rev-parse", "HEAD").stdout.strip()
                r = subprocess.run(
                    ["sh", str(run), "pre-push", "origin", str(self.home / "remote.git")],
                    input=f"refs/heads/main {sha} refs/heads/main {'0' * 40}\n",
                    cwd=self.repo, env=self.env | {"PATH": f"{broken}:{self.env['PATH']}"}, capture_output=True, text=True,
                )
                self.assertNotEqual(0, r.returncode)
                self.assertIn("확인하지 못했다", r.stderr)
        self.assertEqual(0, self.push().returncode)

    def test_a_commit_stops_when_the_last_commit_cannot_be_read(self):
        """커밋이 하나도 없는 것과 다르다."""
        self.install("--lint", "true", "--test", "true", "--build", "true")
        broken, real = self.home / "bin", shutil.which("git")
        broken.mkdir()
        (broken / "git").write_text(f'#!/bin/sh\n[ "$*" = "rev-parse -q --verify HEAD" ] && exit 128\nexec "{real}" "$@"\n')
        (broken / "git").chmod(0o755)
        r = self.run_in("sh", ".githooks/run.sh", "pre-commit", PATH=f"{broken}:{self.env['PATH']}")
        self.assertEqual(1, r.returncode)
        self.assertIn("확인하지 못했다", r.stderr)
        self.assertEqual(0, self.commit().returncode, "첫 커밋은 된다")

    def test_a_list_written_in_a_way_we_do_not_read_is_refused(self):
        copy = self.home / "copy"
        for part in ("scripts/git_hooks.sh", "templates/githooks", "rules"):
            (copy / part).parent.mkdir(parents=True, exist_ok=True)
            self.run_in("cp", "-R", str(HARNESS / part), str(copy / part))
        rules = copy / "rules/rules.toml"
        rules.write_text('[protected]\n"paths" = ["**/a"]\n', encoding="utf-8")
        self.assertEqual(1, self.run_in("sh", str(copy / "scripts/git_hooks.sh"), "install", str(self.repo)).returncode)
        for paths in ("['**/a', \"**/b\"]", "[\"**/b\", '**/a']", "[\n  '**/a',\n  \"**/b\",\n]", '["**/\\u0061", "**/b"]'):
            with self.subTest(paths=paths):
                rules.write_text(f"[protected]\npaths = {paths}\n", encoding="utf-8")
                self.assertEqual({"**/a", "**/b"}, set(tomllib.loads(rules.read_text())["protected"]["paths"]))
                r = self.run_in("sh", str(copy / "scripts/git_hooks.sh"), "install", str(self.repo))
                self.assertEqual(1, r.returncode)
                self.assertFalse((self.repo / ".githooks").exists())

    def test_names_written_on_one_line_are_all_read(self):
        copy = self.home / "copy"
        for part in ("scripts/git_hooks.sh", "templates/githooks", "rules"):
            (copy / part).parent.mkdir(parents=True, exist_ok=True)
            self.run_in("cp", "-R", str(HARNESS / part), str(copy / part))
        rules = copy / "rules/rules.toml"
        text = rules.read_text(encoding="utf-8")
        head, mark, rest = text.partition("[protected]")
        joined = re.sub(r'",\n[ \t]*"', '", "', rest)
        self.assertNotEqual(rest, joined)
        rules.write_text(head + mark + joined, encoding="utf-8")
        self.assertEqual(tomllib.loads(text), tomllib.loads(rules.read_text(encoding="utf-8")))
        self.install()
        made = (self.repo / ".githooks/secret_names.txt").read_text()
        self.assertEqual(0, self.run_in("sh", str(copy / "scripts/git_hooks.sh"), "install", str(self.repo)).returncode)
        self.assertEqual(made, (self.repo / ".githooks/secret_names.txt").read_text())

    def test_installing_does_not_write_through_a_link(self):
        self.install()
        names, notes = self.repo / ".githooks/secret_names.txt", self.repo / "notes.txt"
        made = names.read_text()
        for target in ("../notes.txt", "없는 파일"):
            with self.subTest(target=target):
                notes.write_text("keep")
                names.unlink()
                names.symlink_to(target)
                self.install()
                self.assertEqual("keep", notes.read_text())
                self.assertFalse(names.is_symlink())
                self.assertEqual(made, names.read_text())
                self.assertTrue(self.backup(names.name).is_symlink())

    def test_a_tag_is_searched_for_secret_files_by_what_it_points_to(self):
        self.with_remote()
        self.git("tag", "file", "HEAD:a.txt")
        self.git("tag", "-a", "-m", "x", "folder", "HEAD^{tree}")
        for tag in ("file", "folder"):
            r = self.push(tag)
            self.assertEqual(0, r.returncode, r.stderr)
        (self.repo / ".env").write_text(self.SECRET)
        self.git("add", ".env")
        self.git("tag", "bad", self.git("write-tree").stdout.strip())
        self.assert_stopped_by_secret(self.push("bad"), ".env", "refs/tags/bad")

    def test_the_last_name_counts_without_a_newline_after_it(self):
        self.install("--lint", "true", "--test", "true", "--build", "true")
        names = self.repo / ".githooks/secret_names.txt"
        for text in ("**/*.first\n**/*.secret", "**/*.first\r\n\r\n**/*.secret\r\n", "\ufeff**/*.secret\n**/*.first\n"):
            with self.subTest(text=text):
                names.write_bytes(text.encode())
                self.assert_stopped_by_secret(self.commit("a.secret"), "a.secret")
        self.git("rm", "-q", "-f", "a.secret")
        for bad in (b"\r\n", "**/*.한글\n**/*.b\n".encode(), "**/*.b\n".encode("utf-16")):
            with self.subTest(bad=bad):
                names.write_bytes(bad)
                r = self.commit("b.txt")
                self.assertEqual(1, r.returncode)
                self.assertIn("확인하지 못했다", r.stderr)

    def only_look_for_secret(self):
        """시험하기 쉽게 *.secret 만 비밀 파일로 본다."""
        (self.repo / ".githooks/secret_names.txt").write_text("**/*.secret\n")
        self.without_hooks("commit", "-q", "-a", "-m", "목록")

    def paste(self, stderr):
        """화면에 나온 명령을 글자 그대로, 하위 폴더에서 붙여 넣는다."""
        commands = [line for line in stderr.splitlines() if line.startswith("  sh ")]
        self.assertTrue(commands, stderr)
        (self.repo / "src").mkdir(exist_ok=True)
        r = self.run_in("sh", "-c", "\n".join(commands), cwd=self.repo / "src")
        self.assertEqual(0, r.returncode, "\n".join(commands) + r.stderr)

    def test_the_shown_commands_take_the_file_out_of_a_commit(self):
        self.with_remote()
        self.only_look_for_secret()
        for name in ("it's 값.secret", "b.secret"):
            (self.repo / name).write_text("x")
        self.git("add", "-A")
        self.git("mv", "a.txt", "c.txt")
        r = self.git("commit", "-q", "-m", "x")
        self.assertEqual(1, r.returncode)
        self.paste(r.stderr)
        r = self.git("commit", "-q", "-m", "x")
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertTrue((self.repo / "it's 값.secret").exists(), "파일은 남는다")
        self.assertNotIn("secret\n", self.git("ls-files", "*.secret").stdout)

    def test_the_shown_commands_take_the_file_out_of_the_last_commit(self):
        self.with_remote()
        self.only_look_for_secret()
        (self.repo / "it's 값.secret").write_text("x")
        self.git("add", "-A")
        self.without_hooks("commit", "-q", "-m", "x")
        r = self.push()
        self.assertEqual(1, r.returncode)
        self.paste(r.stderr)
        (self.repo / ".gitignore").write_text("*.secret\n")
        self.git("add", ".gitignore")
        self.assertEqual(0, self.git("commit", "-q", "-m", "무시").returncode)
        r = self.push()
        self.assertEqual(0, r.returncode, r.stderr)

    def commit_a_secret(self, name="a.secret"):
        """훅을 거치지 않고 비밀 파일을 마지막 커밋에 넣는다."""
        self.with_remote()
        self.only_look_for_secret()
        (self.repo / name).parent.mkdir(parents=True, exist_ok=True)
        (self.repo / name).write_text("x")
        self.git("add", "-A")
        self.without_hooks("commit", "-q", "-m", "x")

    def test_the_shown_commands_do_not_send_other_work(self):
        self.commit_a_secret()
        (self.repo / "하던 일.txt").write_text("x")
        self.git("add", "하던 일.txt")
        r = self.push()
        self.assertEqual(1, r.returncode)
        self.paste(r.stderr)
        self.assertEqual("A  하던 일.txt", self.git("-c", "core.quotePath=false", "status", "--porcelain").stdout.splitlines()[0].replace('"', ""), "git add 해 둔 것은 그대로다")
        self.assertFalse(list((self.repo / ".git").glob("bcode-*")))
        self.assertEqual("x", (self.repo / "a.secret").read_text())
        (self.repo / ".git/info/exclude").write_text("*.secret\n")
        self.assertEqual(0, self.git("stash", "-q", "-u").returncode)
        (self.repo / ".gitignore").write_text("*.secret\n")
        self.git("add", ".gitignore")
        self.git("commit", "-q", "-m", "무시")
        self.assertEqual(0, self.push().returncode)
        self.assertEqual(0, self.git("stash", "pop", "-q", "--index").returncode)
        self.assertTrue((self.repo / "하던 일.txt").exists())
        self.assertNotIn("txt", self.git("diff", "--name-only", "HEAD^", "origin/main").stdout)

    def test_the_shown_commands_work_when_the_file_was_already_taken_out(self):
        self.commit_a_secret()
        (self.repo / "하던 일.txt").write_text("x")
        self.git("add", "하던 일.txt")
        self.git("rm", "-q", "--cached", "a.secret")
        self.paste(self.push().stderr)
        self.assertNotIn("a.secret", self.git("ls-tree", "-r", "--name-only", "HEAD").stdout + self.git("ls-files").stdout)
        self.assertEqual(1, len(self.git("diff", "--cached", "--name-only").stdout.splitlines()))

    def test_the_shown_commands_do_not_send_what_was_added_after_they_were_shown(self):
        self.commit_a_secret()
        shown = self.push().stderr
        (self.repo / "a.secret").write_text("다시 고침")
        (self.repo / "b.txt").write_text("x")
        self.git("add", "b.txt")
        self.paste(shown)
        self.assertEqual("다시 고침", (self.repo / "a.secret").read_text())
        self.assertEqual("A  b.txt\n?? a.secret\n", self.git("status", "--porcelain").stdout)
        self.assertNotIn("b.txt", self.git("ls-tree", "-r", "--name-only", "HEAD").stdout)

    def test_the_shown_commands_leave_everything_when_the_amend_fails(self):
        self.commit_a_secret()
        (self.repo / "하던 일.txt").write_text("x")
        self.git("add", "하던 일.txt")
        shown = self.push().stderr
        commands = "\n".join(line for line in shown.splitlines() if line.startswith("  sh "))
        (self.repo / ".git/refs/heads/main.lock").touch()
        before = self.git("ls-files", "-s").stdout
        self.assertNotEqual(0, self.run_in("sh", "-c", commands).returncode)
        self.assertEqual(before, self.git("ls-files", "-s").stdout)

    def kept(self):
        """take-out 이 둔 사본의 내용."""
        return sorted(f.read_text() for f in (self.repo / ".git/bcode-kept").rglob("*") if f.is_file())

    def test_what_is_only_in_git_is_kept_before_it_is_taken_out(self):
        self.commit_a_secret()
        secret = self.repo / "a.secret"
        for staged, left, kept in (("다른 값", None, ["x", "다른 값"]), ("x", None, ["x"]), (None, None, ["x"]), ("둘", "셋", ["x", "둘"]), ("둘", "둘", ["x"])):
            with self.subTest(staged=staged, left=left):
                self.git("reset", "-q", "--hard")
                shutil.rmtree(self.repo / ".git/bcode-kept", ignore_errors=True)
                if staged is None:
                    self.git("rm", "-q", "--cached", "a.secret")
                else:
                    secret.write_text(staged)
                    self.git("add", "a.secret")
                secret.unlink()
                if left:
                    secret.write_text(left)
                head = self.git("rev-parse", "HEAD").stdout.strip()
                self.paste(self.push().stderr)
                self.assertEqual(kept, self.kept())
                self.assertEqual(left, secret.read_text() if secret.exists() else None)
                self.assertNotIn("a.secret", self.git("ls-tree", "-r", "--name-only", "HEAD").stdout + self.git("ls-files").stdout)
                secret.unlink(missing_ok=True)
                self.git("reset", "-q", "--hard", head)

    def test_a_list_with_a_broken_byte_stops(self):
        self.install("--lint", "true", "--test", "true", "--build", "true")
        names = self.repo / ".githooks/secret_names.txt"
        names.write_bytes(names.read_bytes().replace(b".env\n", b".en\0\n", 1))
        r = self.commit("b.txt")
        self.assertEqual(1, r.returncode)
        self.assertIn("확인하지 못했다", r.stderr)

    def test_nothing_changes_while_another_git_is_working(self):
        self.commit_a_secret()
        shown = [line for line in self.push().stderr.splitlines() if line.startswith("  sh ")][0]
        lock = self.repo / ".git/index.lock"
        lock.touch()
        before = self.git("rev-parse", "HEAD").stdout
        self.assertEqual(1, self.run_in("sh", "-c", shown).returncode)
        self.assertTrue(lock.exists(), "남의 잠금을 지우지 않는다")
        self.assertEqual(before, self.git("rev-parse", "HEAD").stdout)
        lock.unlink()
        self.assertEqual(0, self.run_in("sh", "-c", shown).returncode)
        self.assertFalse(lock.exists())

    def stand_in(self, tool, script):
        """tool 대신 도는 것을 PATH 앞에 둔다. script 의 REAL 은 진짜다."""
        folder = self.home / f"stand-in-{tool}"
        folder.mkdir()
        (folder / tool).write_text("#!/bin/sh\n" + script.replace("REAL", shutil.which(tool)))
        (folder / tool).chmod(0o755)
        return {"PATH": f"{folder}{os.pathsep}{os.environ['PATH']}"}

    def test_a_commit_that_moved_meanwhile_is_not_rewritten(self):
        self.commit_a_secret()
        shown = [line for line in self.push().stderr.splitlines() if line.startswith("  sh ")][0]
        path = self.stand_in("git", '[ "$1" != update-ref ] || REAL reset -q --soft HEAD^\nexec REAL "$@"\n')
        parent = self.git("rev-parse", "HEAD^").stdout
        self.assertEqual(1, self.run_in("sh", "-c", shown, **path).returncode)
        self.assertEqual(parent, self.git("rev-parse", "HEAD").stdout)

    def test_the_commit_is_put_back_when_the_index_cannot_be_changed(self):
        self.commit_a_secret()
        shown = [line for line in self.push().stderr.splitlines() if line.startswith("  sh ")][0]
        before = self.git("rev-parse", "HEAD").stdout + self.git("ls-files", "-s").stdout
        r = self.run_in("sh", "-c", shown, **self.stand_in("mv", "exit 1\n"))
        self.assertEqual(1, r.returncode)
        self.assertIn("바꾼 것은 없다", r.stderr)
        self.assertEqual(before, self.git("rev-parse", "HEAD").stdout + self.git("ls-files", "-s").stdout)

    def test_only_the_file_and_the_signature_leave_the_commit(self):
        self.commit_a_secret()
        raw = self.git("cat-file", "commit", "HEAD").stdout
        head, message = raw.split("\n\n", 1)
        signed = head + "\ngpgsig -----BEGIN\n abc\n \n -----END\n\n제목\n\ngpgsig 는 글에 있으면 남는다\n\n 들여쓴 줄"
        made = subprocess.run(["git", "hash-object", "-t", "commit", "-w", "--stdin"], cwd=self.repo, input=signed, capture_output=True, text=True, check=True)
        self.git("update-ref", "HEAD", made.stdout.strip())
        self.paste(self.push().stderr)
        after = self.git("cat-file", "commit", "HEAD").stdout
        self.assertEqual((head + "\n\n제목\n\ngpgsig 는 글에 있으면 남는다\n\n 들여쓴 줄").split("\n")[1:], after.split("\n")[1:])

    def test_the_command_names_the_commit_that_was_looked_at(self):
        self.commit_a_secret()
        looked = self.git("rev-parse", "HEAD").stdout.strip()
        # 안내할 이름을 만드는 바로 그때 다른 git 이 커밋을 옮긴다.
        path = self.stand_in("sed", "[ \"$1\" != 's/^[0-9a-f]* //' ] || git reset -q --soft HEAD^\nexec REAL \"$@\"\n")
        r = self.run_in("git", "push", "-q", "origin", "main", **path)
        shown = [line for line in r.stderr.splitlines() if line.startswith("  sh ")]
        self.assertEqual(1, len(shown), r.stderr)
        self.assertIn(looked, shown[0])

    def test_a_branch_made_meanwhile_keeps_its_files(self):
        for detached in (False, True):
            with self.subTest(detached=detached):
                self.setUp()
                self.commit_a_secret()
                if detached:
                    self.git("switch", "-q", "--detach")
                before = self.git("rev-parse", "HEAD").stdout
                r = self.run_in("git", "push", "-q", "origin", "HEAD:refs/heads/main")
                shown = [line for line in r.stderr.splitlines() if line.startswith("  sh ")][0]
                path = self.stand_in("git", '[ "$1" != update-ref ] || [ -f ../made ] || { touch ../made; REAL switch -q -c next; }\nexec REAL "$@"\n')
                self.assertEqual(1, self.run_in("sh", "-c", shown, **path).returncode)
                self.assertEqual("refs/heads/next\n", self.git("symbolic-ref", "HEAD").stdout)
                self.assertEqual([before] * 2, [self.git("rev-parse", name).stdout for name in ("main", "next")])
                self.assertEqual("", self.git("diff", "--cached", "--name-only").stdout)

    def test_a_broken_tool_does_not_spoil_the_message(self):
        self.commit_a_secret()
        shown = [line for line in self.push().stderr.splitlines() if line.startswith("  sh ")][0]
        before = self.git("rev-parse", "HEAD").stdout
        self.assertEqual(1, self.run_in("sh", "-c", shown, **self.stand_in("wc", "exit 1\n")).returncode)
        self.assertEqual(before, self.git("rev-parse", "HEAD").stdout)

    def test_a_stop_signal_does_not_leave_it_half_done(self):
        self.commit_a_secret()
        shown = [line for line in self.push().stderr.splitlines() if line.startswith("  sh ")][0]
        path = self.stand_in("git", 'REAL "$@"\nr=$?\n[ "$1" != update-ref ] || kill -TERM "$PPID"\nexit $r\n')
        self.run_in("sh", "-c", shown, **path)
        self.assertNotIn("a.secret", self.git("ls-tree", "-r", "--name-only", "HEAD").stdout + self.git("ls-files").stdout)

    def test_a_file_git_was_told_to_skip_is_taken_out_too(self):
        self.install("--lint", "true", "--test", "true", "--build", "true")
        self.only_look_for_secret()
        (self.repo / "a.secret").write_text("x")
        self.git("add", "a.secret")
        self.git("update-index", "--skip-worktree", "a.secret")
        self.paste(self.git("commit", "-q", "-m", "x").stderr)
        self.assertEqual("", self.git("ls-files", "a.secret").stdout)

    def test_a_name_that_looks_like_a_merge_stage_is_kept(self):
        self.install("--lint", "true", "--test", "true", "--build", "true")
        self.only_look_for_secret()
        (self.repo / "1:a.secret").write_text("x")
        self.git("add", "1:a.secret")
        (self.repo / "1:a.secret").unlink()
        self.paste(self.git("commit", "-q", "-m", "x").stderr)
        self.assertEqual(["x"], self.kept())

    def test_the_command_shown_for_a_commit_does_not_touch_another_branch(self):
        self.install("--lint", "true", "--test", "true", "--build", "true")
        self.only_look_for_secret()
        (self.repo / "a.secret").write_text("x")
        self.git("add", "a.secret")
        shown = [line for line in self.git("commit", "-q", "-m", "x").stderr.splitlines() if line.startswith("  sh ")][0]
        self.git("switch", "-q", "-c", "other")
        self.without_hooks("commit", "-q", "-m", "x")
        self.assertEqual(1, self.run_in("sh", "-c", shown).returncode)
        self.assertEqual("", self.git("diff", "--cached", "--name-only").stdout)

    def test_no_command_is_shown_for_an_index_of_ones_own(self):
        self.install("--lint", "true", "--test", "true", "--build", "true")
        self.only_look_for_secret()
        (self.repo / "a.secret").write_text("x")
        for index in (self.home / "own-index", self.repo / ".git/own-index"):
            with self.subTest(index=index.name):
                own = {"GIT_INDEX_FILE": str(index)}
                self.run_in("git", "read-tree", "HEAD", **own)
                self.run_in("git", "add", "a.secret", **own)
                r = self.run_in("git", "commit", "-q", "-m", "x", **own)
                self.assertEqual(1, r.returncode)
                self.assertIn("따로 만든 인덱스", r.stderr)
                self.assertNotIn("take-out", r.stderr)
        self.git("add", "a.secret")
        shown = [line for line in self.git("commit", "-q", "-m", "x").stderr.splitlines() if line.startswith("  sh ")][0]
        self.assertEqual(1, self.run_in("sh", "-c", shown, **own).returncode)
        self.assertIn("a.secret", self.git("diff", "--cached", "--name-only").stdout)

    def test_a_commit_of_named_files_can_be_finished_as_told(self):
        self.install("--lint", "true", "--test", "true", "--build", "true")
        self.only_look_for_secret()
        for name in ("app/a.secret", "app/a.txt"):
            (self.repo / name).parent.mkdir(exist_ok=True)
            (self.repo / name).write_text("1")
        self.git("add", "app")
        self.without_hooks("commit", "-q", "-m", "x")
        (self.repo / "app/a.secret").write_text("2")
        (self.repo / "app/a.txt").write_text("2")
        r = self.git("commit", "-q", "-m", "y", "--", "app")
        self.assertEqual(1, r.returncode)
        self.assertIn("지정하지 않는다", r.stderr)
        self.paste(r.stderr)
        self.git("add", "app/a.txt")
        r = self.git("commit", "-q", "-m", "y")
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertEqual("2", self.git("show", "HEAD:app/a.txt").stdout)
        self.assertEqual("2", (self.repo / "app/a.secret").read_text())

    def test_a_conflict_is_left_for_a_person(self):
        self.install("--lint", "true", "--test", "true", "--build", "true")
        self.only_look_for_secret()
        secret = self.repo / "a.secret"
        def keep(text):
            secret.write_text(text)
            self.git("add", "a.secret")
            self.without_hooks("commit", "-q", "-m", text)
        keep("1")
        self.git("branch", "other")
        keep("2")
        self.git("switch", "-q", "other")
        keep("3")
        secret.write_text("4")
        self.git("add", "a.secret")
        shown = [line for line in self.git("commit", "-q", "-m", "x").stderr.splitlines() if line.startswith("  sh ")][0]
        self.git("restore", "--staged", "--worktree", "a.secret")
        self.assertNotEqual(0, self.git("merge", "-").returncode)
        before = self.git("ls-files", "-u").stdout
        self.assertNotEqual("", before)
        r = self.run_in("sh", "-c", shown)
        self.assertEqual(1, r.returncode)
        self.assertIn("충돌", r.stderr)
        self.assertEqual(before, self.git("ls-files", "-u").stdout)
        self.assertFalse((self.repo / ".git/index.lock").exists())

    def test_a_staged_file_that_is_gone_from_the_folder_is_kept(self):
        self.install("--lint", "true", "--test", "true", "--build", "true")
        self.only_look_for_secret()
        (self.repo / "app").mkdir()
        (self.repo / "app/a.secret").write_text("값")
        self.git("add", "app/a.secret")
        shutil.rmtree(self.repo / "app")
        (self.repo / "app").write_text("다른 파일")
        self.paste(self.git("commit", "-q", "-m", "x").stderr)
        self.assertEqual(["값"], self.kept())
        self.assertEqual("다른 파일", (self.repo / "app").read_text())

    def test_the_shown_command_does_not_touch_another_branch(self):
        self.commit_a_secret()
        shown = [line for line in self.push().stderr.splitlines() if line.startswith("  sh ")][0]
        for step in (("switch", "-q", "-c", "other"), ("commit", "-q", "--allow-empty", "-m", "x")):
            self.without_hooks(*step)
            before = self.git("rev-parse", "HEAD").stdout, self.git("ls-files", "-s").stdout
            r = self.run_in("sh", "-c", shown)
            self.assertEqual(1, r.returncode)
            self.assertIn("바뀌었다", r.stderr)
            self.assertEqual(before, (self.git("rev-parse", "HEAD").stdout, self.git("ls-files", "-s").stdout))

    def test_the_shown_commands_touch_only_the_named_file(self):
        self.commit_a_secret("app/i/a.secret")
        self.git("push", "-q", "--no-verify", "origin", "main")
        for name in ("app/[i]/a.secret", "app/*/a.secret"):
            (self.repo / name).parent.mkdir(parents=True, exist_ok=True)
            (self.repo / name).write_text("x")
        self.git("add", "-A")
        r = self.git("commit", "-q", "-m", "x")
        self.assertEqual(1, r.returncode)
        self.paste(r.stderr)
        self.assertEqual("", self.git("diff", "--cached", "--name-only").stdout)

    def test_rewriting_is_offered_only_for_what_it_moves(self):
        self.commit_a_secret()
        self.git("tag", "-a", "v1", "-m", "x")
        self.git("tag", "v2")
        self.git("branch", "other")
        for ref in ("v1", "v2", "other", "other:refs/heads/main"):
            with self.subTest(ref=ref):
                r = self.push(ref)
                self.assertEqual(1, r.returncode)
                self.assertIn("a.secret", r.stderr)
                self.assertNotIn("  sh ", r.stderr)
        for ref in ("main", "HEAD", "HEAD:refs/heads/new"):
            with self.subTest(ref=ref):
                self.assertIn("  sh ", self.push(ref).stderr)

    def test_an_install_that_fails_at_the_end_puts_the_old_hooks_back(self):
        self.install("--lint", "true", "--test", "true", "--build", "true")
        hooks = self.repo / ".githooks"
        (hooks / "secret_names.txt").unlink()
        (hooks / "run.sh").write_text("#!/bin/sh\n# bcode 가 만든 파일이다\necho 옛 훅\n")

        def now():
            return {f.name: (f.read_bytes(), f.stat().st_mode) for f in hooks.iterdir()}

        before = now()
        lock = self.repo / ".git/index.lock"
        lock.write_text("")
        r = self.script("install", str(self.repo))
        self.assertEqual(1, r.returncode)
        self.assertEqual(before, now())
        lock.unlink()
        self.install()
        self.assertTrue((hooks / "secret_names.txt").exists())

    def test_a_secret_that_stays_when_the_last_commit_is_rewritten_is_stopped_when_pushed(self):
        self.commit_a_secret()
        self.assertEqual(0, self.git("commit", "-q", "--amend", "-m", "y").returncode)
        r = self.push()
        self.assertEqual(1, r.returncode)
        self.assertIn("a.secret", r.stderr)

    def test_a_secret_put_back_is_stopped_however_the_commit_is_made(self):
        self.commit_a_secret()
        self.git("rm", "-q", "--cached", "a.secret")
        self.assertEqual(0, self.git("commit", "-q", "-m", "뺌").returncode)
        self.git("add", "a.secret")
        for how in (("-m", "x"), ("-C", "HEAD"), ("--amend", "--no-edit")):
            with self.subTest(how=how):
                self.assertEqual(1, self.git("commit", "-q", *how).returncode)

    def test_a_tag_pushed_with_the_branch_is_not_left_behind(self):
        self.commit_a_secret()
        self.git("tag", "-a", "v1", "-m", "x")
        r = self.git("push", "-q", "origin", "main", "v1")
        self.assertEqual(1, r.returncode)
        self.assertNotIn("  sh ", r.stderr)

    def test_an_install_that_cannot_turn_on_the_hooks_leaves_nothing_staged(self):
        (self.repo / ".githooks").mkdir()
        (self.repo / ".githooks/run.sh").write_text("#!/bin/sh\n# bcode 가 만든 파일이다\n")
        self.git("add", "-A")
        (self.repo / ".githooks/run.sh").write_text("#!/bin/sh\n# bcode 가 만든 파일이다\n# 고치던 것\n")
        (self.repo / ".githooks/pre-push").write_text("#!/bin/sh\n# bcode 가 만든 파일이다\n")
        self.git("add", "-N", ".githooks/pre-push")
        before = self.git("status", "--porcelain").stdout, self.git("ls-files", "-s").stdout
        lock = self.repo / ".git/config.lock"
        lock.write_text("")
        self.assertEqual(1, self.script("install", str(self.repo)).returncode)
        self.assertEqual(before, (self.git("status", "--porcelain").stdout, self.git("ls-files", "-s").stdout))
        lock.unlink()
        self.install()

    def test_an_install_does_not_run_while_git_is_changing_the_repo(self):
        self.install()
        before = {f.name: f.read_bytes() for f in (self.repo / ".githooks").iterdir()}
        lock = self.repo / ".git/index.lock"
        lock.write_text("")
        r = self.script("install", str(self.repo))
        self.assertEqual(1, r.returncode)
        self.assertIn("index.lock", r.stderr)
        self.assertTrue(lock.exists(), "남의 잠금을 지우지 않는다")
        self.assertEqual(before, {f.name: f.read_bytes() for f in (self.repo / ".githooks").iterdir()})
        lock.unlink()
        self.install()
        self.assertFalse(lock.exists())

    def test_an_update_leaves_what_was_not_staged_in_the_commands(self):
        self.install()
        commands = self.repo / ".githooks/commands.sh"
        for line in ("# staged\n", "# local only\n"):
            commands.write_text(commands.read_text() + line)
            if line == "# staged\n":
                self.git("add", ".githooks/commands.sh")
        self.install()
        staged = self.git("show", ":.githooks/commands.sh").stdout
        self.assertIn("# staged", staged)
        self.assertNotIn("# local only", staged)

    def test_an_install_that_cannot_finish_leaves_the_old_hooks_on(self):
        for before in (".husky", None):
            with self.subTest(before=before):
                if before:
                    self.git("config", "core.hooksPath", before)
                else:
                    self.git("config", "--unset", "core.hooksPath")
                tools = self.home / "tools"
                tools.mkdir(exist_ok=True)
                (tools / "mv").write_text('#!/bin/sh\ncase "$3" in */.git/index) exit 1 ;; esac\nexec /bin/mv "$@"\n')
                (tools / "mv").chmod(0o755)
                r = self.script("install", str(self.repo), "--replace", PATH=f"{tools}{os.pathsep}{self.env['PATH']}")
                self.assertEqual(1, r.returncode)
                self.assertEqual(before or "", self.git("config", "core.hooksPath").stdout.strip())
                self.assertFalse((self.repo / ".git/index.lock").exists())

    def test_a_failed_install_keeps_commands_saved_meanwhile(self):
        self.install()
        self.commit()
        self.git("config", "core.hooksPath", "legacy")
        commands = self.repo / ".githooks/commands.sh"
        real, tools = shutil.which("git"), self.home / "tools"
        tools.mkdir()
        (tools / "git").write_text(f'#!/bin/sh\ncase "$*" in *" config core.hooksPath .githooks") echo "# 새로 적음" >>"{commands}"; exit 1 ;; esac\nexec "{real}" "$@"\n')
        (tools / "git").chmod(0o755)
        r = self.script("install", str(self.repo), "--replace", PATH=f"{tools}{os.pathsep}{self.env['PATH']}")
        self.assertEqual(1, r.returncode)
        self.assertIn("# 새로 적음", commands.read_text())

    def test_an_install_does_not_remove_a_lock_taken_after_it(self):
        tools = self.home / "tools"
        tools.mkdir()
        # 설치가 끝나고 임시 폴더를 치우는 사이 다른 git 이 잠근 때를 흉내 낸다.
        (tools / "rm").write_text(f'#!/bin/sh\ncase "$*" in *.new.*) : >"{self.repo}/.git/index.lock" ;; esac\nexec /bin/rm "$@"\n')
        (tools / "rm").chmod(0o755)
        r = self.script("install", str(self.repo), PATH=f"{tools}{os.pathsep}{self.env['PATH']}")
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertTrue((self.repo / ".git/index.lock").exists())

    def test_hooks_that_stay_off_are_not_called_on(self):
        self.git("config", "extensions.worktreeConfig", "true")
        self.git("config", "--worktree", "core.hooksPath", ".husky")
        r = self.script("install", str(self.repo), "--replace")
        self.assertEqual(1, r.returncode)
        self.assertNotIn("켰다", r.stdout)

    def test_a_byte_order_mark_does_not_hide_the_first_root(self):
        path = self.repo / "archcheck.toml"
        path.write_text('\ufeff[[root]]\npath = "api"\nlang = "python"\n[[root]]\npath = "src"\nlang = "typescript"\n')
        self.install()
        self.assertIn('in_project "api"', (self.repo / ".githooks/commands.sh").read_text())

    def test_an_install_into_another_index_is_refused(self):
        r = self.script("install", str(self.repo), GIT_INDEX_FILE=str(self.home / "draft"))
        self.assertEqual(1, r.returncode)
        self.assertEqual("", self.git("ls-files").stdout)

    def test_commands_the_shell_cannot_read_are_refused(self):
        self.assertEqual(1, self.script("install", str(self.repo), "--lint", "if").returncode)
        self.assertFalse((self.repo / ".githooks/run.sh").exists())

    def test_commands_with_only_a_name_in_git_are_added(self):
        self.install()
        self.git("rm", "-q", "--cached", ".githooks/commands.sh")
        self.git("add", "-N", ".githooks/commands.sh")
        self.install()
        self.assertIn("lint()", self.git("show", ":.githooks/commands.sh").stdout)

    def test_turning_on_that_fails_leaves_other_worktrees_alone(self):
        self.install()
        self.commit()
        self.git("config", "core.hooksPath", "legacy")
        self.git("config", "extensions.worktreeConfig", "true")
        self.git("config", "--worktree", "core.hooksPath", "local")
        self.assertEqual(1, self.script("on", str(self.repo), "--replace").returncode)
        self.assertEqual("legacy", self.git("config", "--local", "core.hooksPath").stdout.strip())

    def test_what_is_only_staged_is_kept_aside(self):
        for later in (None, "또 고침"):
            with self.subTest(later=later):
                (self.repo / ".githooks").mkdir(exist_ok=True)
                mine = self.repo / ".githooks/secret_names.txt"
                self.git("rm", "-rqf", "--cached", "--ignore-unmatch", ".githooks")
                for file in mine.parent.iterdir():
                    file.unlink()
                mine.write_text("내 것")
                self.git("add", "-A")
                mine.unlink() if later is None else mine.write_text(later)
                self.assertEqual(0, self.script("install", str(self.repo), "--replace").returncode)
                self.assertIn("내 것", [f.read_text() for f in self.backups.glob("*/*.staged")])
                subprocess.run(["rm", "-rf", str(self.backups)], check=True)

    def test_a_hook_changed_by_hand_is_kept_aside(self):
        self.install()
        self.commit()
        hook = self.repo / ".githooks/pre-push"
        ours = hook.read_text()
        hook.write_text("mine")
        self.install()
        self.assertEqual("mine", self.backup("pre-push").read_text())
        hook.write_text("added")
        self.git("add", ".githooks/pre-push")
        hook.write_text(ours)
        self.install()
        self.assertEqual("added", self.backup("pre-push.staged").read_text())

    def test_hooks_git_was_told_to_ignore_are_still_added(self):
        for flag in ("--assume-unchanged", "--skip-worktree"):
            with self.subTest(flag):
                self.git("config", "core.ignoreStat", "false")
                self.install()
                hook = self.repo / ".githooks/run.sh"
                new = hook.read_text()
                hook.write_text(new + f"# {flag}\n")
                self.git("add", "-A")
                self.without_hooks("commit", "-qm", "옛 훅")
                self.git("config", "core.ignoreStat", "true")
                self.git("update-index", flag, ".githooks/run.sh")
                self.install()
                self.assertEqual(new, self.git("show", ":.githooks/run.sh").stdout)

    def test_files_added_under_a_folder_of_the_same_name_are_kept_aside(self):
        folder = self.repo / ".githooks/pre-commit"
        folder.mkdir(parents=True)
        (folder / "lint.sh").write_text("added")
        self.git("add", ".githooks")
        self.git("update-index", "--assume-unchanged", ".githooks/pre-commit/lint.sh")
        (folder / "lint.sh").unlink()
        folder.rmdir()
        self.install()
        self.assertEqual("added", self.backup("staged/.githooks/pre-commit/lint.sh").read_text())

    def test_a_merge_conflict_in_the_hooks_stops_the_install(self):
        self.install()
        self.commit()
        hook = self.repo / ".githooks/pre-push"
        self.without_hooks("branch", "side")
        for branch in ("main", "side"):
            self.without_hooks("switch", "-q", branch) if branch == "side" else None
            hook.write_text(branch)
            self.without_hooks("commit", "-qam", branch)
        self.assertNotEqual(0, self.git("-c", "core.hooksPath=/dev/null", "merge", "-q", "-").returncode)
        r = self.script("install", str(self.repo))
        self.assertEqual(1, r.returncode)
        self.assertIn("병합 충돌", r.stderr)
        self.assertTrue(self.git("ls-files", "-u").stdout)

    def test_what_git_cannot_read_stops_the_install(self):
        self.commit()
        self.git("config", "core.hooksPath", "")
        real = shutil.which("git")
        bin_dir = self.repo.parent / "bin"
        bin_dir.mkdir()
        for broken in ("rev-parse -q --verify :.githooks/run.sh", "config --show-scope core.hooksPath"):
            with self.subTest(broken):
                (bin_dir / "git").write_text(f'#!/bin/sh\ncase "$*" in *"{broken}"*) exit 128 ;; esac\nexec "{real}" "$@"\n')
                (bin_dir / "git").chmod(0o755)
                r = self.script("install", str(self.repo), "--replace", PATH=f"{bin_dir}:{self.env['PATH']}")
                self.assertEqual(1, r.returncode, r.stderr)
                self.assertEqual("\n", self.git("config", "--local", "core.hooksPath").stdout)
                self.assertEqual("", self.git("ls-files", ".githooks").stdout)
                self.assertFalse((self.repo / ".git/index.lock").exists())

    def test_hooks_that_cannot_run_are_made_to_run(self):
        self.install()
        self.commit()
        self.git("config", "core.filemode", "false")
        (self.repo / ".githooks/pre-commit").chmod(0o644)
        self.assertIn("꺼져 있다", self.script("notice", CLAUDE_PROJECT_DIR=str(self.repo)).stdout)
        self.assertEqual(0, self.script("on", str(self.repo)).returncode)
        self.assertTrue(os.access(self.repo / ".githooks/pre-commit", os.X_OK))
        self.assertEqual("", self.script("notice", CLAUDE_PROJECT_DIR=str(self.repo)).stdout)

    def test_a_failed_install_leaves_what_another_worktree_turned_on(self):
        self.commit()
        peer = self.home / "peer"
        self.git("worktree", "add", "-q", str(peer))
        real = shutil.which("git")
        bin_dir = self.home / "bin"
        bin_dir.mkdir()
        (bin_dir / "git").write_text(f'#!/bin/sh\ncase "$*" in *--chmod=+x*) PATH="{self.env["PATH"]}" env -u GIT_INDEX_FILE sh "{SCRIPT}" install "{peer}" >&2; exit 1 ;; esac\nexec "{real}" "$@"\n')
        (bin_dir / "git").chmod(0o755)
        self.assertEqual(1, self.script("install", str(self.repo), PATH=f"{bin_dir}:{self.env['PATH']}").returncode)
        self.assertTrue((peer / ".githooks/pre-commit").exists())
        self.assertEqual(".githooks\n", self.git("config", "core.hooksPath", cwd=peer).stdout)

    def test_a_failed_install_does_not_touch_the_shared_setting(self):
        self.git("config", "core.hooksPath", "legacy")
        self.git("config", "extensions.worktreeConfig", "true")
        self.git("config", "--worktree", "core.hooksPath", "local")
        real, bin_dir, said = shutil.which("git"), self.home / "bin", self.home / "said"
        bin_dir.mkdir()
        (bin_dir / "git").write_text(f'#!/bin/sh\ncase "$*" in *"core.hooksPath .githooks"*) echo x >>"{said}" ;; esac\nexec "{real}" "$@"\n')
        (bin_dir / "git").chmod(0o755)
        r = self.script("install", str(self.repo), "--replace", PATH=f"{bin_dir}:{self.env['PATH']}")
        self.assertEqual(1, r.returncode)
        self.assertFalse(said.exists(), "바꿨다가 되돌리지 않는다")
        self.assertFalse((self.repo / ".githooks").exists())

    def test_an_install_stopped_right_after_turning_on_is_finished(self):
        self.git("config", "core.hooksPath", "legacy")
        real, bin_dir = shutil.which("git"), self.home / "bin"
        bin_dir.mkdir()
        (bin_dir / "git").write_text(f'#!/bin/sh\ncase "$*" in *" config core.hooksPath .githooks"*) "{real}" "$@"; kill -TERM $PPID; exit 0 ;; esac\nexec "{real}" "$@"\n')
        (bin_dir / "git").chmod(0o755)
        self.assertEqual(0, self.script("install", str(self.repo), "--replace", PATH=f"{bin_dir}:{self.env['PATH']}").returncode)
        self.assertTrue((self.repo / ".githooks/pre-commit").exists())
        self.assertIn(".githooks/run.sh", self.git("ls-files").stdout)

    def test_a_file_added_as_the_hooks_folder_is_kept_aside(self):
        (self.repo / ".githooks").write_text("added")
        self.git("add", ".githooks")
        (self.repo / ".githooks").unlink()
        self.install()
        self.assertEqual("added", self.backup("githooks.staged").read_text())

    def test_a_folder_with_a_spaced_name_can_be_replaced(self):
        folder = self.repo / ".githooks/pre-commit"
        folder.mkdir(parents=True)
        (folder / "내 file.sh").write_text("x")
        self.git("add", ".githooks")
        r = self.script("install", str(self.repo), "--replace")
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertEqual("x", self.backup("pre-commit/내 file.sh").read_text())

    def test_a_path_from_an_included_file_is_not_called_on(self):
        (self.repo / ".git/team.conf").write_text("[core]\nhooksPath = .team\n")
        self.git("config", "include.path", "team.conf")
        r = self.script("install", str(self.repo), "--replace")
        self.assertEqual(1, r.returncode)
        self.assertIn("team.conf", r.stderr)
        self.assertNotIn("켰다", r.stdout)
        self.assertFalse((self.repo / ".githooks").exists())

    def test_an_included_path_that_loses_does_not_stop_the_install(self):
        (self.repo / ".git/team.conf").write_text("[core]\nhooksPath = .team\n")
        config = self.repo / ".git/config"
        config.write_text("[include]\npath = team.conf\n" + config.read_text())
        r = self.script("install", str(self.repo), "--replace")
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertEqual(".githooks", self.git("config", "core.hooksPath").stdout.strip())
        self.assertEqual([], list((self.repo / ".git").glob("config.*")))

    def test_a_name_that_differs_only_in_case_stops_the_install(self):
        for name in (".githooks/Secret_Names.txt", ".GitHooks/run.sh"):
            with self.subTest(name=name):
                (self.repo / name).parent.mkdir(exist_ok=True)
                (self.repo / name).write_text("old")
                self.git("add", "-f", name)
                self.without_hooks("commit", "-q", "-m", "x")
                r = self.script("install", str(self.repo), "--replace")
                self.assertEqual(1, r.returncode)
                self.assertIn(name, r.stderr)
                self.git("rm", "-rq", name)

    def test_an_unchanged_install_leaves_no_copies(self):
        self.install()
        self.install()
        self.commit()
        self.install()
        self.assertFalse(self.backups.exists())

    def test_what_was_added_before_it_became_a_link_is_kept_aside(self):
        self.install()
        names = self.repo / ".githooks/secret_names.txt"
        names.write_text("mine")
        self.git("add", ".githooks/secret_names.txt")
        names.unlink()
        names.symlink_to("../archcheck.toml")
        self.assertEqual(0, self.script("install", str(self.repo), "--replace").returncode)
        self.assertEqual("mine", self.backup("secret_names.txt.staged").read_text())

    def test_an_emptied_hooks_path_is_put_back_empty(self):
        self.commit()
        self.git("config", "core.hooksPath", "")
        self.git("config", "extensions.worktreeConfig", "true")
        self.git("config", "--worktree", "core.hooksPath", "local")
        self.assertEqual(1, self.script("install", str(self.repo), "--replace").returncode)
        self.assertEqual((0, "\n"), (lambda r: (r.returncode, r.stdout))(self.git("config", "--local", "core.hooksPath")))

    def test_a_name_that_cannot_be_pasted_is_not_followed_by_a_rewrite(self):
        self.commit_a_secret('"quote".secret')
        r = self.push()
        self.assertEqual(1, r.returncode)
        self.assertNotIn("  sh ", r.stderr)

    def test_a_comment_after_a_root_may_hold_a_backslash(self):
        path = self.repo / "archcheck.toml"
        path.write_text(path.read_text().replace("[[root]]", "[[root]] # C:\\work"))
        self.install()

    def test_a_table_under_a_root_is_not_another_root(self):
        with (self.repo / "archcheck.toml").open("a") as f:
            f.write('[root.alias]\n"@/" = ""\n')
        self.install()

    def test_a_folder_where_a_hook_belongs_is_refused(self):
        self.install()
        hook = self.repo / ".githooks/pre-push"
        hook.unlink()
        hook.mkdir()
        (hook / "notes").write_text("x")
        before = self.git("ls-files", "-s").stdout
        r = self.script("install", str(self.repo))
        self.assertEqual(1, r.returncode)
        self.assertIn(".githooks/pre-push", r.stderr)
        self.assertEqual(["notes"], [f.name for f in hook.iterdir()])
        self.assertEqual(before, self.git("ls-files", "-s").stdout)

    def test_many_tags_on_the_remote_do_not_slow_the_push(self):
        self.with_remote()
        head = self.git("rev-parse", "HEAD").stdout.strip()
        for n in range(50):
            self.git("update-ref", f"refs/tags/t{n}", head, cwd=self.home / "remote.git")
        self.commit("b.txt")
        trace = self.home / "trace"
        self.env["GIT_TRACE"] = str(trace)
        r = self.push()
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertLess(trace.read_text().count("built-in: git cat-file"), 10)

    def test_what_git_hands_over_while_merging_does_not_reach_the_commands(self):
        self.install("--lint", "true", "--test", "env >../seen", "--build", "true")
        self.commit()
        self.git("switch", "-q", "-c", "other")
        self.commit("b.txt")
        self.git("switch", "-q", "main")
        self.commit("c.txt")
        r = self.git("merge", "-q", "--no-edit", "other")
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertNotIn("GITHEAD_", (self.home / "seen").read_text())

    def test_an_apostrophe_in_a_root_is_part_of_the_path(self):
        (self.repo / "archcheck.toml").write_text('[[root]]\npath = "dev\'s app"  # 설명\nlang = "python"\n')
        self.install()
        self.assertIn('in_project "dev\'s app" ', (self.repo / ".githooks/commands.sh").read_text())

    def test_a_tag_on_a_commit_that_a_colleague_built_on_is_not_checked_again(self):
        self.with_remote()
        built = (self.home / "log").read_text()
        peer = self.home / "peer"
        self.git("clone", "-q", "-b", "main", str(self.home / "remote.git"), str(peer))
        self.git("commit", "-q", "--allow-empty", "-m", "동료", cwd=peer)
        self.assertEqual(0, self.git("push", "-q", "origin", "main", cwd=peer).returncode)
        self.git("tag", "old")
        r = self.push("old")
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertEqual(built, (self.home / "log").read_text())

    def test_the_command_to_take_out_works_when_the_file_was_edited_again(self):
        self.with_remote()
        self.only_look_for_secret()
        secret = self.repo / "a.secret"
        secret.write_text("1")
        self.git("add", "a.secret")
        secret.write_text("2")
        r = self.git("commit", "-q", "-m", "x")
        self.assertEqual(1, r.returncode)
        self.paste(r.stderr)
        self.assertEqual("2", secret.read_text())
        self.assertEqual(["1"], self.kept(), "git add 한 내용을 말없이 버리지 않는다")

    def test_a_name_the_hooks_would_refuse_is_refused_when_installing(self):
        copy = self.home / "copy"
        for part in ("scripts/git_hooks.sh", "templates/githooks", "rules"):
            (copy / part).parent.mkdir(parents=True, exist_ok=True)
            self.run_in("cp", "-R", str(HARNESS / part), str(copy / part))
        (copy / "rules/rules.toml").write_text('[protected]\npaths = ["**/private key.x", "**/b"]\n', encoding="utf-8")
        self.assertEqual(1, self.run_in("sh", str(copy / "scripts/git_hooks.sh"), "install", str(self.repo)).returncode)
        self.assertFalse((self.repo / ".githooks").exists())

    def test_a_root_written_in_a_way_we_do_not_read_is_refused(self):
        config = self.repo / "archcheck.toml"
        good = '[[root]]\npath = "src"\nlang = "typescript"\n'
        for other in ('[[root]]\n"path" = "api"\nlang = "python"\n', '[["root"]]\npath = "api"\nlang = "python"\n', '[[root]]\npath = "w\\u0065b"\nlang = "python"\n', '[["r\\u006fot"]]\npath = "api"\nlang = "python"\n'):
            with self.subTest(other=other):
                config.write_text(good + other)
                self.assertEqual(2, len(tomllib.loads(config.read_text())["root"]))
                self.assertEqual(1, self.script("install", str(self.repo)).returncode)
                self.assertFalse((self.repo / ".githooks").exists())

    def test_the_first_push_to_a_new_address_is_checked(self):
        """이 컴퓨터가 기억하는 origin/main 은 옛 주소의 것이다."""
        self.with_remote()
        (self.home / "log").unlink(missing_ok=True)
        self.git("init", "-q", "--bare", str(self.home / "empty.git"))
        self.git("remote", "set-url", "origin", str(self.home / "empty.git"))
        self.assertEqual(0, self.push().returncode)
        self.assertEqual("B\n", (self.home / "log").read_text())

    def test_a_tag_on_an_old_commit_can_be_pushed_by_address(self):
        self.with_remote()
        self.git("tag", "old")
        remote, peer = str(self.home / "remote.git"), self.home / "peer"
        self.git("clone", "-q", "-b", "main", remote, str(peer))
        self.git("commit", "-q", "--allow-empty", "-m", "동료", cwd=peer)
        self.assertEqual(0, self.git("push", "-q", "origin", "main", cwd=peer).returncode)
        self.commit("b.txt")
        (self.repo / "하던 일.txt").write_text("x")
        r = self.push("old", remote)
        self.assertEqual(0, r.returncode, r.stderr)

    def test_a_remote_that_cannot_be_reached_is_told_apart_from_a_broken_list(self):
        self.with_remote()
        sha = self.git("rev-parse", "HEAD").stdout.strip()
        r = subprocess.run(
            ["sh", ".githooks/run.sh", "pre-push", "origin", str(self.home / "없는 곳.git")],
            input=f"refs/heads/main {sha} refs/heads/main {'0' * 40}\n", cwd=self.repo, env=self.env, capture_output=True, text=True,
        )
        self.assertEqual(1, r.returncode)
        self.assertIn("연결하지 못했다", r.stderr)
        self.assertNotIn("다시 설치", r.stderr)

    def test_a_secret_file_is_looked_for_where_the_push_really_goes(self):
        """git 은 주소를 이미 바꿔서 훅에 준다. 그것을 다시 바꾸면 다른 원격을 보게 된다."""
        self.legacy_secret()
        old, new = str(self.home / "remote.git"), str(self.home / "empty.git")
        self.git("init", "-q", "--bare", new)
        self.git("config", f"url.{new}.pushInsteadOf", old)
        self.git("config", f"url.{old}.insteadOf", new)
        self.assert_stopped_by_secret(self.push(), ".env")

    def test_a_secret_file_is_looked_for_in_the_history_that_is_really_sent(self):
        self.with_remote()
        (self.repo / ".env").write_text(self.SECRET)
        self.git("add", "-A")
        self.without_hooks("commit", "-q", "-m", "넣음")
        self.git("rm", "-q", ".env")
        self.without_hooks("commit", "-q", "-m", "뺌")
        self.git("replace", "--graft", "HEAD", "HEAD~2")
        self.assert_stopped_by_secret(self.push(), ".env")

    def test_what_is_pushed_can_be_named_with_spaces(self):
        """git 은 사용자가 적은 말을 그대로 준다. 낱말로 나누면 엉뚱한 것을 커밋으로 읽는다."""
        self.with_remote()
        self.commit("b.txt")
        said = "HEAD@{today 0 seconds ago}"
        r = self.push(f"{said}:refs/heads/fine")
        self.assertEqual(0, r.returncode, r.stderr)
        (self.repo / ".env").write_text(self.SECRET)
        self.git("add", "-A")
        self.without_hooks("commit", "-q", "-m", "x")
        self.assert_stopped_by_secret(self.push(f"{said}:refs/heads/bad"), "refs/heads/bad")

    def test_a_push_with_nothing_to_send_is_quiet(self):
        self.with_remote()
        r = self.push()
        self.assertEqual((0, ""), (r.returncode, r.stderr))
        for r in (self.commit("b.txt"), self.push()):
            self.assertEqual(0, r.returncode, r.stderr)
            self.assertNotIn("graft", r.stderr, "쓰지 않는 기능의 경고를 내지 않는다")

    def test_an_address_with_an_equals_sign_can_be_pushed_to(self):
        self.with_remote()
        odd = str(self.home / "team=a.git")
        self.git("init", "-q", "--bare", odd)
        r = self.push(remote=odd)
        self.assertEqual(0, r.returncode, r.stderr)

    def test_the_secret_names_are_not_lost_or_overwritten_when_installing(self):
        (self.repo / ".gitignore").write_text("*.txt\n")
        r = self.script("install", str(self.repo))
        self.assertEqual(1, r.returncode, "받은 사람은 목록이 없어 커밋하지 못한다")
        self.assertIn(".gitignore", r.stderr)
        self.assertFalse((self.repo / ".githooks").exists())
        (self.repo / ".gitignore").unlink()
        own = self.repo / ".githooks/secret_names.txt"
        own.parent.mkdir()
        own.write_text("이 레포의 것\n")
        self.assertEqual(1, self.script("install", str(self.repo)).returncode)
        self.install("--replace")
        self.assertEqual("이 레포의 것\n", self.backup(own.name).read_text())

    def test_nothing_passes_when_the_secret_files_cannot_be_looked_for(self):
        self.with_remote()
        names = self.repo / ".githooks/secret_names.txt"
        for broken in (None, ""):
            with self.subTest(broken=broken):
                kept = names.read_text()
                names.unlink() if broken is None else names.write_text(broken)
                r = self.commit("b.txt", str(broken))
                self.assertNotEqual(0, r.returncode)
                self.assertIn("확인하지 못", r.stderr)
                self.without_hooks("commit", "-q", "-m", "건너뜀")
                r = self.push()
                self.assertNotEqual(0, r.returncode)
                self.assertIn("확인하지 못", r.stderr)
                names.write_text(kept)

    def test_the_names_come_from_the_protected_list(self):
        self.install()
        protected = tomllib.loads((HARNESS / "rules/rules.toml").read_text(encoding="utf-8"))["protected"]["paths"]
        expected = [name for name in protected if name != "**/.claude/settings.json"]
        self.assertEqual(len(protected) - 1, len(expected))
        for folder in (self.repo, HARNESS):
            self.assertEqual(expected, (folder / ".githooks/secret_names.txt").read_text(encoding="utf-8").splitlines(), folder)

    def test_this_repo_runs_the_same_hooks_it_hands_out(self):
        for file in (HARNESS / "templates/githooks").iterdir():
            # 이 레포는 이미 있던 코드라 지금 비율을 바닥으로 적는다.
            if file.name == "coverage.toml":
                continue
            self.assertEqual(file.read_bytes(), (HARNESS / ".githooks" / file.name).read_bytes(), file.name)

    def test_tests_that_use_git_do_not_touch_this_repo(self):
        self.install("--lint", "true", "--test", "git init -q ../inner && git -C ../inner commit -q --allow-empty -m inner", "--build", "true")
        r = self.commit()
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertEqual("a.txt", self.git("log", "--format=%s").stdout.strip())

    def test_an_empty_new_repo_can_commit_and_starts_checking_when_code_appears(self):
        self.install()
        self.without_coverage()
        r = self.commit()
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertIn("src 에 코드가 아직 없어", r.stderr)
        r = self.commit("src/ordering/domain/a.ts", "export const a = 1;\n")
        self.assertNotEqual(0, r.returncode, "코드가 있는데 돌릴 것을 못 찾으면 통과가 아니다")
        self.assertIn("package.json 을 찾지 못해", r.stderr)
        self.package(self.repo, lint="exit 3")
        self.assertNotEqual(0, self.commit("b.txt").returncode)
        self.package(self.repo, lint="true", test="true")
        self.assertEqual(0, self.commit("b.txt").returncode)

    def test_settings_alone_are_not_code_whatever_the_root_is_called(self):
        for root in (".", "소스"):
            with self.subTest(root=root):
                (self.repo / "archcheck.toml").write_text(f'contexts = ["ordering"]\n[[root]]\nlang = "typescript"\npath = "{root}"\n')
                (self.repo / root).mkdir(exist_ok=True)
                (self.repo / root / ".gitkeep").write_text("")
                shutil.rmtree(self.repo / ".githooks", ignore_errors=True)
                self.install()
                r = self.commit(f"{root}.txt" if root != "." else "a.txt")
                self.assertEqual(0, r.returncode, r.stderr)
                self.assertIn("코드가 아직 없어", r.stderr)
                r = self.commit(f"{root}/ordering/domain/a.ts", "export const a = 1;\n")
                self.assertNotEqual(0, r.returncode)
                self.assertIn("package.json 을 찾지 못해", r.stderr)
                self.git("rm", "-q", "-f", "--", f"{root}/ordering/domain/a.ts")

    def test_a_project_in_a_subfolder_is_found_and_run_once_there(self):
        (self.repo / "archcheck.toml").write_text(
            'contexts = ["ordering"]\n' + "".join(f'[[root]]\nlang = "typescript"\npath = "{p}"\n' for p in ("web/src", "web/lib/", "admin/src"))
        )
        for root in ("web/src", "web/lib", "admin/src"):
            (self.repo / root / "ordering/domain").mkdir(parents=True)
            (self.repo / root / "ordering/domain/a.ts").write_text("export const a = 1;\n")
        log = self.home / "log"
        for name in ("web", "admin"):
            self.package(self.repo / name, lint=f"echo {name} >> '{log}'", test="true")
        self.install()
        r = self.commit()
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertEqual("web\nadmin\n", log.read_text())
        self.package(self.repo / "admin", lint="exit 3", test="true")
        self.assertNotEqual(0, self.commit("b.txt").returncode)

    def test_every_language_gets_commands_the_shell_can_read(self):
        langs = ["rust", "python", "typescript", "java", "kotlin", "swift"]
        roots = "".join(f'[[root]]\npath = "{lang}"\nlang = "{lang}"\n' for lang in langs)
        (self.repo / "archcheck.toml").write_text('contexts = ["ordering"]\n' + roots)
        self.install()
        commands = (self.repo / ".githooks/commands.sh").read_text()
        for word in ("cargo clippy", "ruff check", "npm test", "./gradlew check -x test", "./gradlew assemble", "swift build"):
            self.assertIn(word, commands)
        self.assertEqual(0, self.run_in("sh", "-n", ".githooks/commands.sh").returncode)

    def test_reinstall_keeps_the_commands_and_a_fresh_clone_only_needs_turning_on(self):
        self.install("--lint", "echo mine", "--test", "true", "--build", "true")
        self.assertEqual(1, self.script("install", str(self.repo), "--lint", "echo other").returncode, "옵션을 조용히 버리지 않는다")
        self.install()
        self.assertIn("echo mine", (self.repo / ".githooks/commands.sh").read_text())
        self.commit()
        clone = self.home / "clone"
        self.git("clone", "-q", str(self.repo), str(clone))
        self.assertIn(" on ", self.script("notice", CLAUDE_PROJECT_DIR=str(clone)).stdout)
        self.assertTrue(os.access(clone / ".githooks/pre-commit", os.X_OK))
        r = self.script("on", str(clone))
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertEqual("", self.script("notice", CLAUDE_PROJECT_DIR=str(clone)).stdout)
        self.assertIn("mine", self.git("commit", "--allow-empty", "-m", "x", cwd=clone).stderr)

    def test_hooks_the_repo_made_itself_in_the_same_folder_are_kept(self):
        own = self.repo / ".githooks/pre-commit"
        own.parent.mkdir()
        own.write_text("#!/bin/sh\necho 내 훅\n")
        own.chmod(0o755)
        for turned_on in (False, True):
            with self.subTest(turned_on=turned_on):
                if turned_on:
                    self.git("config", "core.hooksPath", ".githooks")
                self.assertEqual("", self.script("notice", CLAUDE_PROJECT_DIR=str(self.repo)).stdout)
                self.assertEqual(1, self.script("install", str(self.repo)).returncode)
                self.assertIn("내 훅", own.read_text())
        replace = ("--replace", "--lint", "true", "--test", "true", "--build", "true")
        self.backups.write_text("폴더를 만들 수 없다")
        self.assertEqual(1, self.script("install", str(self.repo), *replace).returncode)
        self.assertIn("내 훅", own.read_text(), "옮길 수 없으면 쓰던 훅이 그대로 돈다")
        self.backups.unlink()
        self.install(*replace)
        self.assertIn("내 훅", self.backup("pre-commit").read_text())
        self.assertEqual(0, self.commit().returncode)

    def test_other_hook_tools_are_noticed_before_they_are_installed(self):
        for name, text in {"lefthook.toml": "", ".lefthook.yaml": "", ".overcommit.yml": "", "package.json": '{"simple-git-hooks": {}}'}.items():
            with self.subTest(name=name):
                (self.repo / name).write_text(text)
                r = self.script("install", str(self.repo))
                self.assertEqual(1, r.returncode)
                self.assertIn(name, r.stderr)
                (self.repo / name).unlink()

    def test_an_ignored_folder_is_told_and_nothing_is_left_behind(self):
        (self.repo / ".gitignore").write_text(".githooks\n")
        r = self.script("install", str(self.repo))
        self.assertEqual(1, r.returncode)
        self.assertIn(".gitignore", r.stderr)
        self.assertFalse((self.repo / ".githooks").exists())

    def test_nothing_changes_when_any_of_the_files_would_be_ignored(self):
        own = self.repo / ".githooks/pre-commit"
        own.parent.mkdir()
        own.write_text("내 훅")
        for name in (".gitattributes", "commands.sh", "pre-push"):
            with self.subTest(name=name):
                (self.repo / ".gitignore").write_text(name + "\n")
                r = self.script("install", str(self.repo), "--replace")
                self.assertEqual(1, r.returncode)
                self.assertIn(name, r.stderr)
                self.assertEqual("내 훅", own.read_text())
                self.assertEqual("", self.git("diff", "--cached", "--name-only").stdout)

    def test_nothing_changes_when_git_cannot_say_what_is_ignored(self):
        r = self.script("install", str(self.repo), GIT_LITERAL_PATHSPECS="1")
        self.assertEqual(1, r.returncode)
        self.assertFalse((self.repo / ".githooks").exists())

    def test_attributes_the_repo_wrote_itself_are_kept(self):
        own = self.repo / ".githooks/.gitattributes"
        own.parent.mkdir()
        own.write_text("*.cmd text eol=crlf\n")
        self.assertEqual(1, self.script("install", str(self.repo)).returncode)
        self.install("--replace")
        self.assertEqual("*.cmd text eol=crlf\n", self.backup(".gitattributes").read_text())

    def test_a_merge_commit_is_checked_too(self):
        self.install("--lint", "test ! -e bad", "--test", "true", "--build", "true")
        self.commit("a.txt")
        self.git("switch", "-q", "-c", "other")
        self.commit("b.txt")
        self.git("switch", "-q", "main")
        self.commit("c.txt")
        (self.repo / "bad").write_text("")
        self.assertNotEqual(0, self.git("merge", "--no-edit", "other").returncode)

    def test_another_hook_tool_is_not_replaced_without_being_told(self):
        (self.repo / ".husky").mkdir()
        r = self.script("install", str(self.repo))
        self.assertEqual(1, r.returncode)
        self.assertIn(".husky", r.stderr)
        self.assertFalse((self.repo / ".githooks").exists())
        self.assertEqual("", self.script("notice", CLAUDE_PROJECT_DIR=str(self.repo)).stdout)
        self.install("--replace")
        shutil.rmtree(self.repo / ".husky")
        self.git("config", "--unset", "core.hooksPath")
        own = self.repo / ".git/hooks/pre-commit"
        own.parent.mkdir(exist_ok=True)
        own.write_text("#!/bin/sh\n")
        own.chmod(0o755)
        shutil.copy(own, own.with_name("commit-msg"))
        self.assertEqual(1, self.script("on", str(self.repo)).returncode)
        self.assertIn("commit-msg", self.install("--replace").stdout, "꺼지는 훅을 모두 알린다")

    def test_notice_speaks_only_in_a_service_without_hooks(self):
        self.assertIn("setup 스킬", self.script("notice", CLAUDE_PROJECT_DIR=str(self.repo)).stdout)
        (self.repo / "archcheck.toml").unlink()
        self.assertEqual("", self.script("notice", CLAUDE_PROJECT_DIR=str(self.repo)).stdout)
        self.assertEqual("", self.script("notice", CLAUDE_PROJECT_DIR=str(self.home)).stdout)

    def test_a_computer_without_the_plugin_says_the_structure_was_not_checked(self):
        self.install("--lint", "true", "--test", "true", "--build", "true")
        self.without_coverage()
        del self.env["BCODE_HOME"]
        r = self.commit()
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertIn("구조 검사를 하지 못했다", r.stderr)
        self.git("init", "-q", "--bare", str(self.home / "remote.git"))
        self.assertNotEqual(0, self.push(remote=str(self.home / "remote.git")).returncode, "대신 보는 곳이 없으면 올리지 않는다")
        ci = self.repo / ".github/workflows/arch.yml"
        ci.parent.mkdir(parents=True)
        ci.write_text("# uses: ghingtae/tool-rust-blueprint-bcode/.github/workflows/arch.yml@v0.2.9 는 지웠다\n")
        self.commit("a.txt", "주석")
        self.assertNotEqual(0, self.push(remote=str(self.home / "remote.git")).returncode)
        ci.write_text((HARNESS / "templates/arch.yml").read_text())
        self.commit("a.txt", "y")
        r = self.push(remote=str(self.home / "remote.git"))
        self.assertEqual(0, r.returncode, r.stderr)
        plugin = self.home / ".claude/plugins/cache/blueprint/bcode"
        for folder in (plugin / "0.2.9", plugin / "0.2.10", self.home / ".claude/plugins/cache/zfork/bcode/0.2.9"):
            (folder / "scripts").mkdir(parents=True)
            (folder / "scripts/git_hooks.sh").write_text(f"echo plugin {folder.name}\n")
        self.assertIn("plugin 0.2.10", self.commit("b.txt").stderr)


if __name__ == "__main__":
    unittest.main()
