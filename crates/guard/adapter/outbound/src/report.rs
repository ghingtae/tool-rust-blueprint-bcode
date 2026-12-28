use std::fs;
use std::io;
use std::path::Path;

use guard_application::port::ReportPort;
use serde_json::Value;

/// 파일로 받은 리뷰 보고서.
pub struct ReportFile;

impl ReportPort for ReportFile {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        fs::read(path)
    }

    fn merge_ready(&self, json: &[u8]) -> io::Result<bool> {
        let report: Value = serde_json::from_slice(json)?;
        Ok(report.get("merge_ready") == Some(&Value::Bool(true)))
    }
}
