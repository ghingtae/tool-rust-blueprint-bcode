//! structure 의 포트. outbound 가 구현하고 infrastructure 가 꽂는다. outbound 는 application 에서 이 모듈만 쓴다(A06).
//!
//! 경로를 다루는 일(디스크 표기, 있는지 묻기, 폴더 훑기, 글 읽기)은 포트가 아니다. core-platform 의 타입이
//! 디스크를 만져야만 만들어지므로 가짜로 바꿀 수 없고, 그 절차는 여러 컨텍스트가 그대로 함께 쓴다.

use std::ops::RangeInclusive;

use core_platform::{DiskDir, DiskFile, RawPath};
use core_types::Lang;
use structure_domain::{Hits, RawConfig, RawCoverageRule, RawImport, SourceFacts, SourceKind, Unparseable};

/// archcheck.toml 의 글을 타입만 맞춘 값으로 읽는다. 뜻의 검증은 domain 이 한다.
pub trait ConfigPort {
    /// 실패하면 무엇이 틀렸는지 적은 문장을 돌려준다.
    fn parse(&self, text: &str) -> Result<RawConfig, String>;
}

/// 소스의 글에서 import 와 그 밖의 사실을 읽는다.
pub trait SyntaxPort {
    fn facts(&self, kind: SourceKind, text: &str) -> Result<SourceFacts, Unparseable>;
}

/// TypeScript, JavaScript 파일을 TypeScript 컴파일러로 읽는다. 컴파일러는 바깥 프로그램이라 한 번에 여러 파일을 넘긴다.
pub trait ScriptPort {
    /// `files` 와 같은 순서, 같은 길이로 돌려준다. typescript 패키지는 `config_dir` 과 `root` 에서도 찾는다.
    fn read(
        &self,
        config_dir: &DiskDir,
        root: &DiskDir,
        files: &[DiskFile],
    ) -> Result<Vec<Result<SourceFacts, Unparseable>>, ScriptToolError>;
}

/// 컴파일러를 돌리지 못했다. 넘긴 파일은 하나도 읽지 못했다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptToolError {
    /// node 나 typescript 패키지가 없다. 같은 루트에서는 다시 물어도 같다.
    Unavailable(String),
    /// 이번 실행이 실패했다. 다른 파일로 물으면 될 수 있다.
    Failed(String),
}

/// Cargo.toml 과 workspace 상속을 읽어 의존 목록으로 바꾼다.
pub trait ManifestPort {
    /// `rust_roots` 는 path 의존이 어느 루트 안을 가리키는지 정하는 데 쓴다. 실패하면 이유를 적은 문장을 돌려준다.
    fn dependencies(&self, manifest: &DiskFile, rust_roots: &[DiskDir]) -> Result<Vec<RawImport>, String>;
}

/// 셸 명령 뒤에 바뀐 파일을 버전 관리 도구에 묻는다.
pub trait ChangedFilesPort {
    /// `repo` 는 설정 파일이 있는 폴더다.
    fn changed(&self, repo: &DiskDir) -> Changed;
}

/// 바뀐 파일을 모르는 것과 바뀐 파일이 없는 것은 다르다. 모르면 부르는 쪽이 레포 전체를 검사한다.
#[derive(Debug)]
pub enum Changed {
    Files(Vec<RawPath>),
    Unknown,
}

/// 다른 파일에 있는 모듈.
#[derive(Debug, PartialEq, Eq)]
pub struct Module {
    pub file: ModuleFile,
    pub only_in_tests: bool,
}

/// 모듈이 있는 파일을 찾는 법.
#[derive(Debug, PartialEq, Eq)]
pub enum ModuleFile {
    /// `mod support;` 의 이름.
    Named(String),
    /// `#[path = "fake.rs"]` 로 적은 경로.
    At(String),
    /// 안에 적은 모듈(`mod a { ... }`)에서 `#[path]` 로 적은 경로. 그 모듈의 폴더에서 센다.
    Inside(String),
}

/// 커버리지의 기준 파일과, 언어마다 다른 도구가 낸 보고서를 읽는다.
pub trait CoveragePort {
    /// 실패하면 무엇이 틀렸는지 적은 문장을 돌려준다.
    fn rule(&self, text: &str) -> Result<RawCoverageRule, String>;
    /// 보고서에 적힌 파일마다의 줄 수. 모르는 모양이면 실패한다.
    fn report(&self, text: &str) -> Result<Vec<Reported>, String>;
    /// 이 소스에 실행할 코드가 있는가. 타입만 적은 파일은 도구가 원래 보고서에 넣지 않는다.
    /// 없음이 확실할 때만 거짓이다. 모르면서 없다고 하면 재지 않은 파일이 통과한다.
    fn runs(&self, lang: Lang, path: &str, text: &str) -> bool;
    /// 소스에 적은 `package`. JVM 의 보고서는 파일의 자리 대신 이것을 적는다.
    fn package(&self, text: &str) -> String;
    /// 보고서에 이름만 있고 아무것도 적히지 않은 TypeScript 에, 도구가 적지 않는 실행 코드가 있는가.
    fn runs_unseen(&self, path: &str, text: &str) -> bool;
    /// 이 소스가 부르는 다른 파일의 모듈. `within_tests` 면 이 소스부터 테스트에서만 부르는 것이다. Rust 가 아니면 비어 있다.
    fn modules(&self, lang: Lang, text: &str, within_tests: bool) -> Result<Vec<Module>, String>;
    /// 소스 안에 함께 적은 테스트의 줄 번호.
    fn inline_tests(&self, lang: Lang, text: &str) -> Result<Vec<RangeInclusive<u64>>, String>;
}

/// 보고서가 말한 파일 하나.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reported {
    pub at: ReportedAt,
    pub hits: Hits,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReportedAt {
    /// 도구가 적은 그대로다. 절대 경로일 수도, 어떤 폴더 기준일 수도 있다.
    Path(String),
    /// `com.shop.ordering` 과 `Order.kt`. Kotlin 은 package 와 폴더가 달라도 된다.
    Package { package: String, name: String },
}
