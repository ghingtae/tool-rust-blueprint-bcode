use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use core_platform::RawPath;
use guard_application::port::{FoldersPort, Unknown};

fn is_absent(error: &io::Error) -> bool {
    matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory)
}

/// 이 컴퓨터의 폴더.
pub struct DiskFolders;

impl FoldersPort for DiskFolders {
    fn resolve(&self, path: &Path) -> Result<PathBuf, Unknown> {
        // 있는 경로는 운영체제에 묻는다. `on_disk` 는 폴더 목록을 읽어 느리고, `cd` 가 수만 번인 명령이 있을 수 있다.
        if let Ok(found) = fs::canonicalize(path) {
            return Ok(found);
        }
        match RawPath::new(path).on_disk() {
            Ok(dir) => Ok(dir.as_path().to_path_buf()),
            Err(_) => Err(Unknown),
        }
    }

    fn is_dir(&self, path: &Path) -> Result<bool, Unknown> {
        match fs::metadata(path) {
            Ok(meta) => Ok(meta.is_dir()),
            Err(e) if is_absent(&e) => Ok(false),
            Err(_) => Err(Unknown),
        }
    }

    fn has(&self, folder: &Path, name: &str) -> Result<bool, Unknown> {
        match fs::metadata(folder.join(name)) {
            Ok(_) => Ok(true),
            Err(e) if is_absent(&e) => Ok(false),
            Err(_) => Err(Unknown),
        }
    }

    fn home(&self) -> Option<PathBuf> {
        std::env::home_dir().filter(|home| !home.as_os_str().is_empty())
    }
}
