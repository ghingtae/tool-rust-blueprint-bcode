//! git 을 부른다.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

pub(crate) struct Git {
    index: Option<OsString>,
}

impl Git {
    pub(crate) fn new(index: Option<OsString>) -> Self {
        Self { index }
    }

    pub(crate) fn reads_an_index(&self) -> bool {
        self.index.is_some()
    }

    /// `folder` 가 레포 안인가. git 이 다른 까닭으로 답하지 못하면(권한, 깨진 레포) 오류다. 레포가 아니라고 보지 않는다.
    pub(crate) fn in_a_repo(&self, folder: &Path) -> Result<bool, String> {
        let output = self.output(folder, &["rev-parse", "--git-dir"])?;
        // 종료 코드는 까닭과 관계없이 같다. 가리키는 곳이 없어진 worktree 는 `(or any` 없이 경로를 적는다.
        if !output.status.success() && String::from_utf8_lossy(&output.stderr).contains("not a git repository (or any") {
            return Ok(false);
        }
        answered(output).map(|_| true)
    }

    /// 인덱스에 있는 파일의 내용. 없으면 `None` 이다.
    pub(crate) fn show(&self, folder: &Path, path: &str) -> Result<Option<Vec<u8>>, String> {
        let listed = self.run(folder, &["--literal-pathspecs", "ls-files", "--cached", "-z", "--", path])?;
        if !names(&listed).contains(path) {
            return Ok(None);
        }
        self.run(folder, &["show", &format!(":./{path}")]).map(Some)
    }

    /// `folder` 기준의 이름. 작업 폴더에 없는 폴더에서는 git 을 돌릴 수 없으므로 있는 윗폴더에서 묻고 추린다.
    fn names_under(&self, folder: &Path, args: &[&str]) -> Result<BTreeSet<String>, String> {
        let (from, rest) = nearest(folder);
        let found = names(&self.run(&from, args)?);
        Ok(found
            .iter()
            .filter_map(|name| name.strip_prefix(&rest))
            .map(str::to_owned)
            .collect())
    }

    /// 표준 출력. git 이 실패하면 오류다.
    fn run(&self, folder: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
        answered(self.output(folder, args)?)
    }

    fn output(&self, folder: &Path, args: &[&str]) -> Result<Output, String> {
        let mut command = Command::new("git");
        // 까닭을 글로 가리므로 번역되지 않게 한다.
        command
            .env("LC_ALL", "C")
            .arg("-C")
            .arg(nearest(folder).0)
            .args(args)
            .stdin(Stdio::null());
        if let Some(index) = &self.index {
            command.env("GIT_INDEX_FILE", index);
        }
        command.output().map_err(|e| format!("git 을 돌리지 못했다: {e}"))
    }

    /// `folder` 아래에서 커밋에 들어가는 이름. ls-files 는 `git add -N` 으로 이름만 올린 파일도 내므로, 인덱스를 빈 tree 와 견준다.
    pub(crate) fn committed(&self, folder: &Path) -> Result<BTreeSet<String>, String> {
        // 빈 tree 의 이름은 레포의 해시 방식에 따라 다르다.
        let nothing = self.run(folder, &["hash-object", "-t", "tree", "--stdin"])?;
        let nothing = String::from_utf8_lossy(&nothing);
        let args = [
            "diff-index",
            "--cached",
            "--ita-invisible-in-index",
            "--ignore-submodules=none",
            "--relative",
            "--name-only",
            nothing.trim_end(),
            "-z",
        ];
        self.names_under(folder, &args)
    }

    /// `folder` 아래에서 git 이 아는 이름과, 모르지만 무시하지도 않는 이름.
    pub(crate) fn named(&self, folder: &Path) -> Result<BTreeSet<String>, String> {
        self.names_under(folder, &["ls-files", "--cached", "--others", "--exclude-standard", "-z"])
    }
}

/// 작업 폴더에 있는 가장 가까운 윗폴더와, 거기서 `folder` 까지의 경로(`a/b/`).
fn nearest(folder: &Path) -> (PathBuf, String) {
    let from = folder.ancestors().find(|parent| parent.is_dir()).unwrap_or(folder);
    let rest = folder.strip_prefix(from).unwrap_or(Path::new(""));
    let rest = rest
        .components()
        .map(|part| format!("{}/", part.as_os_str().to_string_lossy()))
        .collect();
    (from.to_path_buf(), rest)
}

fn answered(output: Output) -> Result<Vec<u8>, String> {
    if output.status.success() {
        return Ok(output.stdout);
    }
    Err(format!("git 이 실패했다: {}", String::from_utf8_lossy(&output.stderr).trim_end()))
}

/// git 이 준 이름을 그대로 쓴다. macOS 는 디스크의 한글 이름을 풀어 적기도 한다.
fn names(output: &[u8]) -> BTreeSet<String> {
    let text = String::from_utf8_lossy(output);
    text.split('\0').filter(|name| !name.is_empty()).map(str::to_owned).collect()
}
