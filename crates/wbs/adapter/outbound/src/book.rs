//! 계획을 엑셀로 쓴다. 완료일을 적으면 바뀌어야 하는 칸은 모두 WBS 시트를 읽는 수식이다.

mod side;
mod times;
mod work;

use std::fs::OpenOptions;
use std::io::{ErrorKind, Write};
use std::path::Path;

use rust_xlsxwriter::{Workbook, XlsxError};
use wbs_application::port::{BookPort, CreateError};
use wbs_domain::Plan;

use crate::sheet::Page;
use work::Table;

pub struct ExcelBook;

impl BookPort for ExcelBook {
    fn create(&self, file: &Path, plan: &Plan) -> Result<Vec<String>, CreateError> {
        // 다 만든 뒤에 파일을 연다. 만들지 못하면 파일도 없다.
        let (bytes, sheets) = bytes(plan).map_err(|why| CreateError::Failed(told(&why)))?;
        let mut target = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(file)
            .map_err(|why| match why.kind() {
                ErrorKind::AlreadyExists => CreateError::Exists,
                _ => CreateError::Failed(why.to_string()),
            })?;
        target
            .write_all(&bytes)
            .and_then(|()| target.sync_all())
            .map_err(|why| CreateError::Partial(why.to_string()))?;
        Ok(sheets)
    }
}

fn told(why: &XlsxError) -> String {
    match why {
        XlsxError::MaxStringLengthExceeded => {
            "한 칸에 다 들어가지 않는 글이 있다. 엑셀의 한 칸은 32,767자까지다. 작업의 조건이나 설명을 줄인다".to_owned()
        }
        other => other.to_string(),
    }
}

/// 파일의 내용과, 사람에게 보이는 시트의 이름.
fn bytes(plan: &Plan) -> Result<(Vec<u8>, Vec<String>), XlsxError> {
    let table = Table::new(plan);
    let mut pages = vec![side::guide(plan)?, work::sheet(plan, &table)?];
    if let Some(timeline) = &plan.timeline {
        pages.push(times::sheet(plan, timeline, &table)?);
        pages.push(times::progress(plan, timeline, &table)?);
    }
    if !plan.requirements.is_empty() {
        pages.push(side::requirements(plan)?);
    }
    if !plan.risks.is_empty() || plan.tasks().any(|task| task.waits()) {
        pages.push(side::waits(plan, &table)?);
    }
    let sheets = pages.iter().filter(|page| !page.hidden).map(|page| page.name.to_owned()).collect();
    let mut book = Workbook::new();
    for Page { sheet, .. } in pages {
        book.push_worksheet(sheet);
    }
    Ok((book.save_to_buffer()?, sheets))
}
