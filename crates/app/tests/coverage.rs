//! `bcode coverage` 를 실행 파일로 돌려 종료 코드와 출력을 확인한다. git 훅에서의 동작은 tests/test_coverage_hook.py 가 본다.

use std::error::Error;
use std::fs;
use std::path::Path;
use std::process::Command;

type Check = Result<(), Box<dyn Error>>;

struct Service(tempfile::TempDir);

impl Service {
    fn new(roots: &[(&str, &str)]) -> Result<Self, Box<dyn Error>> {
        let service = Self(tempfile::tempdir()?);
        let mut config = "contexts = [\"ordering\"]\n".to_owned();
        for (path, lang) in roots {
            config.push_str(&format!("[[root]]\npath = \"{path}\"\nlang = \"{lang}\"\n"));
            fs::create_dir_all(service.path().join(path))?;
        }
        service.write("archcheck.toml", &config)?;
        Ok(service)
    }

    fn path(&self) -> &Path {
        self.0.path()
    }

    fn write(&self, name: &str, text: &str) -> Check {
        let file = self.path().join(name);
        fs::create_dir_all(file.parent().ok_or("폴더가 없다")?)?;
        Ok(fs::write(file, text)?)
    }

    /// 종료 코드, stdout, stderr.
    fn run(&self, args: &[&str]) -> Result<(Option<i32>, String, String), Box<dyn Error>> {
        let output = Command::new(env!("CARGO_BIN_EXE_bcode"))
            .arg("coverage")
            .args(args)
            .current_dir(self.path())
            .output()?;
        Ok((
            output.status.code(),
            String::from_utf8(output.stdout)?,
            String::from_utf8(output.stderr)?,
        ))
    }
}

/// `covered` 줄을 덮고 `missed` 줄을 비운 LCOV.
fn lcov(files: &[(&str, usize, usize)]) -> String {
    let file = |(path, covered, missed): &(&str, usize, usize)| {
        let lines: String = (1..=covered + missed)
            .map(|n| format!("DA:{n},{}\n", u8::from(n <= *covered)))
            .collect();
        format!("SF:{path}\n{lines}end_of_record\n")
    };
    files.iter().map(file).collect()
}

#[test]
fn an_empty_screen_fails_even_when_the_whole_is_enough() -> Check {
    let service = Service::new(&[("src", "typescript")])?;
    let (rule, screen) = ("src/ordering/domain/rule.ts", "src/ordering/adapter/inbound/Screen.tsx");
    service.write(rule, "export const a = 1\n")?;
    service.write(screen, "export const b = 1\n")?;
    service.write(".githooks/coverage.toml", "minimum = 80\n")?;
    service.write("r.info", &lcov(&[(rule, 99, 1), (screen, 1, 4)]))?;
    let (code, _, shown) = service.run(&["check", "r.info"])?;
    assert_eq!(Some(1), code, "{shown}");
    assert!(
        shown.contains("통과 전체 95.2%") && shown.contains("모자람 화면과 API(adapter/inbound) 20.0% (기준 80.0%)"),
        "{shown}"
    );
    assert!(
        shown.contains("Screen.tsx 20.0% (4줄이 비었다)") && !shown.contains("rule.ts"),
        "{shown}"
    );

    let (code, floor, _) = service.run(&["floor", "r.info"])?;
    assert_eq!(Some(0), code);
    assert!(floor.ends_with("[floor]\ninbound = 20.0\n"), "{floor}");
    service.write(".githooks/coverage.toml", &floor)?;
    let (code, _, shown) = service.run(&["check", "r.info"])?;
    assert_eq!(Some(0), code, "{shown}");
    assert!(!shown.contains("올리면"), "{shown}");
    service.write("r.info", &lcov(&[(rule, 99, 1), (screen, 2, 3)]))?;
    let (code, _, shown) = service.run(&["check", "r.info"])?;
    assert!(code == Some(0) && shown.contains("[floor] 를 올리면"), "{shown}");
    Ok(())
}

/// 바닥을 다시 재도 사람이 정한 기준은 그대로다.
#[test]
fn the_minimum_that_was_written_is_kept_when_the_floor_is_measured_again() -> Check {
    let service = Service::new(&[("src", "typescript")])?;
    let rule = "src/ordering/domain/rule.ts";
    service.write(rule, "export const a = 1\n")?;
    service.write("r.info", &lcov(&[(rule, 85, 15)]))?;
    for (written, kept, below, used, lower) in [
        (
            "minimum = 90\n",
            "minimum = 90.0\n",
            "[floor]\ntotal = 85.0\ndomain = 85.0\n",
            "85.0",
            84,
        ),
        ("minimum = 72.5\n", "minimum = 72.5\n", "", "72.5", 72),
    ] {
        service.write(".githooks/coverage.toml", written)?;
        let (code, floor, shown) = service.run(&["floor", "r.info"])?;
        assert_eq!(Some(0), code, "{shown}");
        assert!(
            floor.contains(&format!("\n{kept}")) && floor.ends_with(below) && floor.contains("[floor]") != below.is_empty(),
            "{floor}"
        );
        // 낸 것을 그대로 두고 다시 재도 그 기준이다.
        service.write(".githooks/coverage.toml", &floor)?;
        let (_, again, _) = service.run(&["floor", "r.info"])?;
        assert_eq!(floor, again);
        let (code, _, shown) = service.run(&["check", "r.info"])?;
        assert!(
            code == Some(0) && shown.contains(&format!("통과 전체 85.0% (기준 {used}%)")),
            "{shown}"
        );
        // 그 기준보다 조금만 낮아도 멈춘다.
        service.write("low.info", &lcov(&[(rule, lower, 100 - lower)]))?;
        let (code, _, shown) = service.run(&["check", "low.info"])?;
        assert!(code == Some(1) && shown.contains(&format!("(기준 {used}%)")), "{shown}");
    }
    Ok(())
}

/// 줄의 기록이 빠진 보고서로 재면 비지 않은 것처럼 보인다.
#[test]
fn a_report_that_lost_its_lines_is_not_measured() -> Check {
    for (lang, file, lines, passes) in [
        ("typescript", "a.ts", "DA:1,1\nDA:2,0\nLF:2\n", true),
        ("typescript", "a.ts", "DA:1,1\nLF:2\n", false),
        ("python", "a.py", "DA:1,1\nLF:2\n", false),
        // 적은 것보다 줄이 많으면 잃은 것이 없다.
        ("typescript", "a.ts", "DA:1,1\nDA:2,0\nLF:1\n", true),
        // 같은 줄을 두 번 적은 것은 한 줄이다.
        ("python", "a.py", "DA:1,1\nDA:1,1\nLF:2\n", false),
        // 앞의 기록이 멀쩡해도 뒤의 기록이 깨졌으면 잰 것이 아니다.
        (
            "typescript",
            "a.ts",
            "DA:1,1\nDA:2,0\nLF:2\nend_of_record\nSF:src/ordering/domain/a.ts\nDA:1,1\nLF:2\n",
            false,
        ),
        // 합계를 먼저 적어도 같다.
        ("typescript", "a.ts", "LF:2\nDA:1,1\nDA:2,0\n", true),
        ("typescript", "a.ts", "LF:2\nDA:1,1\n", false),
        // 합계를 두 번 적었으면 큰 것과 견준다.
        ("typescript", "a.ts", "DA:1,1\nLF:2\nLF:1\n", false),
        // 파일 밖에 적은 합계는 다음 파일의 것이 아니다.
        (
            "typescript",
            "a.ts",
            "DA:1,1\nLF:1\nend_of_record\nLF:9\nSF:src/ordering/domain/a.ts\nDA:1,1\n",
            true,
        ),
        // llvm-cov 는 같은 줄을 함수마다 따로 세어 합계가 더 크다.
        ("rust", "a.rs", "DA:1,1\nLF:2\n", true),
        ("swift", "a.swift", "DA:1,1\nLF:2\n", true),
    ] {
        let service = Service::new(&[("src", lang)])?;
        let path = format!("src/ordering/domain/{file}");
        service.write(
            &path,
            match lang {
                "rust" => "fn a() {}\n",
                "swift" => "func a() -> Int { 1 }\n",
                _ => "a = 1\n",
            },
        )?;
        let record = format!("SF:{path}\n{lines}LH:1\nend_of_record\n");
        // 여러 번 나온 파일은 나올 때마다 따로 센다.
        service.write("r.info", &record.repeat(2))?;
        let (code, _, shown) = service.run(&["floor", "r.info"])?;
        assert_eq!(passes, code == Some(0), "{file} {lines}: {shown}");
        assert_eq!(!passes, shown.contains("줄의 기록이 빠졌다"), "{file} {lines}: {shown}");
        service.write("r.info", &record.replace("LF:", "LF:x"))?;
        let (code, _, shown) = service.run(&["floor", "r.info"])?;
        assert!(code != Some(0) && shown.contains("읽지 못했다: LF:x"), "{file} {lines}: {shown}");
    }
    Ok(())
}

/// 단위 테스트와 통합 테스트의 보고서를 따로 만들면, 어느 쪽이 깨졌든 잰 것이 아니다.
#[test]
fn a_lost_line_is_told_whichever_report_lost_it() -> Check {
    let service = Service::new(&[("src", "typescript")])?;
    let path = "src/ordering/domain/a.ts";
    service.write(path, "export const a = 1\n")?;
    service.write("whole.info", &format!("SF:{path}\nDA:1,1\nLF:1\nend_of_record\n"))?;
    service.write("lost.info", &format!("SF:{path}\nDA:1,1\nLF:2\nend_of_record\n"))?;
    for reports in [["lost.info", "whole.info"], ["whole.info", "lost.info"]] {
        let (code, _, shown) = service.run(&["floor", reports[0], reports[1]])?;
        assert!(
            code != Some(0) && shown.contains("lost.info 를 읽을 수 없다") && shown.contains("줄의 기록이 빠졌다"),
            "{reports:?}: {shown}"
        );
    }
    // 한 보고서에 같은 파일이 두 번 나와도 같다.
    let (whole, lost) = (
        format!("SF:{path}\nDA:1,1\nLF:1\nend_of_record\n"),
        format!("SF:{path}\nDA:1,1\nLF:2\nend_of_record\n"),
    );
    for both in [format!("{whole}{lost}"), format!("{lost}{whole}")] {
        service.write("both.info", &both)?;
        let (code, _, shown) = service.run(&["floor", "both.info"])?;
        assert!(code != Some(0) && shown.contains("줄의 기록이 빠졌다"), "{both}: {shown}");
    }
    // 커밋할 때처럼 저장한 기준으로 재도 같다.
    service.write(".githooks/coverage.toml", "minimum = 80\n")?;
    for (report, told) in [("lost.info", true), ("both.info", true), ("whole.info", false)] {
        let (code, _, shown) = service.run(&["check", report])?;
        assert_eq!(!told, code == Some(0), "{report}: {shown}");
        assert_eq!(told, shown.contains("줄의 기록이 빠졌다"), "{report}: {shown}");
    }
    // 줄의 기록이 하나도 없는 파일은 실행할 코드가 없는 파일처럼 보인다.
    let other = "src/ordering/domain/b.ts";
    service.write(other, "export const b = 1\n")?;
    service.write("none.info", &format!("{whole}SF:{other}\nLF:1\nend_of_record\n"))?;
    for command in ["check", "floor"] {
        let (code, _, shown) = service.run(&[command, "none.info"])?;
        assert!(code != Some(0) && shown.contains("줄의 기록이 빠졌다"), "{command}: {shown}");
    }
    Ok(())
}

/// 보고서에 소스의 자리를 어떻게 적었든, 빠진 기록을 알린다.
#[test]
fn a_lost_line_is_told_however_its_path_is_written() -> Check {
    let service = Service::new(&[("api/src", "python"), ("web/src", "typescript")])?;
    service.write(".githooks/coverage.toml", "minimum = 80\n")?;
    for (project, path) in [("api", "src/ordering/domain/a.py"), ("web", "src/ordering/domain/a.ts")] {
        let whole = format!("{project}/{path}");
        service.write(&whole, "\n")?;
        let absolute = fs::canonicalize(service.path().join(&whole))?.to_string_lossy().into_owned();
        let written = [whole.clone(), format!("./{whole}"), absolute, path.to_owned(), format!("./{path}")];
        for (path, command) in written.iter().flat_map(|path| [(path, "check"), (path, "floor")]) {
            for (lines, fine) in [(1, true), (4, false)] {
                service.write("r.info", &format!("SF:{path}\nDA:1,1\nLF:{lines}\nend_of_record\n"))?;
                let (code, _, shown) = service.run(&[command, "r.info"])?;
                assert_eq!(fine, code == Some(0), "{command} {path} {lines}: {shown}");
                assert_eq!(!fine, shown.contains("줄의 기록이 빠졌다"), "{command} {path} {lines}: {shown}");
            }
        }
    }
    Ok(())
}

/// 소수점까지 적은 기준에 꼭 맞으면 통과한다.
#[test]
fn a_minimum_with_a_fraction_is_not_rounded() -> Check {
    let service = Service::new(&[("src", "typescript")])?;
    let path = "src/ordering/domain/a.ts";
    service.write(path, "export const a = 1\n")?;
    service.write(".githooks/coverage.toml", "minimum = 72.5\n")?;
    for (covered, code) in [(290, 0), (289, 1)] {
        service.write("r.info", &lcov(&[(path, covered, 400 - covered)]))?;
        let (said, _, shown) = service.run(&["check", "r.info"])?;
        assert_eq!(Some(code), said, "{shown}");
    }
    Ok(())
}

/// 우리가 세는 파일이 아니면 그 기록이 빠져도 비율은 맞다. Rust 는 `include!` 로 다른 이름의 파일도 부른다.
#[test]
fn a_record_that_was_lost_from_a_file_that_is_not_counted_does_not_stop() -> Check {
    for (lang, file, text) in [("rust", "a.rs", "pub fn a() {}\n"), ("python", "a.py", "a = 1\n")] {
        let service = Service::new(&[("src", lang)])?;
        let path = format!("src/ordering/domain/{file}");
        service.write(&path, text)?;
        service.write("src/ordering/domain/extra.inc", text)?;
        service.write("src/ordering/domain/test_b.py", text)?;
        // 만들어진 코드와 설정으로 뺀 파일도 세지 않는다.
        let left_out = [
            format!("src/ordering/domain/gen_{file}"),
            format!("src/ordering/domain/skip_{file}"),
        ];
        service.write(&left_out[0], text)?;
        let config = fs::read_to_string(service.path().join("archcheck.toml"))?;
        let config = config
            .lines()
            .filter(|line| !line.starts_with("generated"))
            .collect::<Vec<_>>()
            .join("\n");
        service.write("archcheck.toml", &format!("generated = [\"**/gen_*\"]\n{config}\n"))?;
        service.write(&left_out[1], text)?;
        service.write(".githooks/coverage.toml", "minimum = 80\nexclude = [\"**/skip_*\"]\n")?;
        for other in [
            left_out[0].as_str(),
            left_out[1].as_str(),
            "src/ordering/domain/extra.inc",
            "src/ordering/domain/test_b.py",
            "/usr/lib/other.py",
        ] {
            let record = |path: &str| format!("SF:{path}\nDA:1,1\nLF:2\nend_of_record\n");
            service.write("r.info", &format!("{}{}", lcov(&[(&path, 1, 0)]), record(other)))?;
            let (code, _, shown) = service.run(&["floor", "r.info"])?;
            assert_eq!(Some(0), code, "{other}: {shown}");
        }
        // 세지 않는 파일 다음에 온 세는 파일의 기록이 빠졌으면 알린다. llvm-cov 의 보고서는 견주지 않는다.
        if lang == "python" {
            service.write("src/ordering/domain/z.py", text)?;
            let lost: String = ["src/ordering/domain/test_b.py", "src/ordering/domain/z.py"]
                .map(|path| format!("SF:{path}\nDA:1,1\nLF:2\nend_of_record\n"))
                .concat();
            service.write("r.info", &lost)?;
            let (code, _, shown) = service.run(&["check", "r.info"])?;
            assert!(code != Some(0) && shown.contains("domain/z.py"), "{shown}");
        }
    }
    Ok(())
}

/// 보고서에는 링크를 푼 이름이 적힌다. 링크와 원본 가운데 하나라도 Rust 나 Swift 면 llvm-cov 의 보고서라 견주지 않는다.
#[cfg(unix)]
#[test]
fn a_link_to_or_from_an_llvm_language_is_not_compared() -> Check {
    for (lang, link, real) in [
        // 어느 쪽도 아니면 견준다.
        ("python", "a.py", "shared.inc"),
        ("typescript", "a.ts", "shared.swift"),
        ("python", "a.py", "shared.rs"),
        ("rust", "a.rs", "shared.inc"),
        ("swift", "a.swift", "shared.inc"),
    ] {
        let service = Service::new(&[("src", lang)])?;
        service.write(real, "\n")?;
        service.write(".githooks/coverage.toml", "minimum = 80\n")?;
        fs::create_dir_all(service.path().join("src/ordering/domain"))?;
        std::os::unix::fs::symlink(format!("../../../{real}"), service.path().join("src/ordering/domain").join(link))?;
        service.write("r.info", &format!("SF:{real}\nDA:1,1\nLF:2\nLH:2\nend_of_record\n"))?;
        let (code, said, shown) = service.run(&["check", "r.info"])?;
        let expected = if (lang, real) == ("python", "shared.inc") {
            (false, "줄의 기록이 빠졌다")
        } else {
            (true, "전체 100.0%")
        };
        assert_eq!(expected.0, code == Some(0), "{link}: {shown}");
        assert!(format!("{said}{shown}").contains(expected.1), "{link}: {said}{shown}");
    }
    Ok(())
}

/// 앱과 서버, Gradle 의 모듈처럼 프로젝트가 여럿인 레포.
#[test]
fn reports_of_several_projects_are_matched_to_their_own_files() -> Check {
    let service = Service::new(&[("api/src", "python"), ("app/src/main/java/com/shop", "kotlin")])?;
    let (rule, screen) = ("api/src/ordering/domain/a.py", "app/src/main/java/com/shop/ordering/domain/A.kt");
    service.write(rule, "a = 1\n")?;
    // Kotlin 은 package 의 앞부분을 폴더로 만들지 않아도 된다.
    service.write(screen, "package com.shop.server.ordering.domain\n\nfun a() = 1\n")?;
    let absolute = fs::canonicalize(service.path().join(rule))?;
    let jacoco = r#"<report name="x"><package name="com/shop/server/ordering/domain"><sourcefile name="A.kt"><line nr="1" mi="0" ci="1"/><line nr="2" mi="1" ci="0"/><line nr="3" mi="1" ci="0"/><line nr="4" mi="1" ci="0"/></sourcefile></package></report>"#;
    service.write("jvm.xml", jacoco)?;
    for path in [
        "src/ordering/domain/a.py",
        "./src/ordering/domain/a.py",
        &absolute.to_string_lossy(),
    ] {
        service.write("py.info", &lcov(&[(path, 5, 0), ("/somewhere/else/a.py", 0, 90)]))?;
        let (code, floor, shown) = service.run(&["floor", "py.info", "jvm.xml"])?;
        assert_eq!(Some(0), code, "{path} {shown}");
        assert!(floor.contains("total = 66.6"), "{path} {floor}");
    }
    Ok(())
}

/// 도구를 돌린 폴더는 보고서에 적히지 않는다. 다른 프로젝트의 비율로 알면 재지 않은 것이 통과한다.
#[test]
fn a_report_belongs_to_the_folder_its_other_files_are_in() -> Check {
    let service = Service::new(&[("src", "python"), ("server/src", "python")])?;
    for path in [
        "src/ordering/domain/a.py",
        "server/src/ordering/domain/a.py",
        "server/src/ordering/domain/b.py",
    ] {
        service.write(path, "a = 1\n")?;
    }
    let (a, b) = ("src/ordering/domain/a.py", "src/ordering/domain/b.py");
    service.write("server.info", &lcov(&[(a, 5, 0), (b, 5, 0)]))?;
    let (code, _, shown) = service.run(&["check", "server.info"])?;
    assert!(code == Some(1) && shown.contains("  src/ordering/domain/a.py"), "{shown}");
    assert!(!shown.contains("server/src"), "{shown}");
    // 뺀 파일의 비율을 이름이 같은 다른 프로젝트의 것으로 알지 않는다.
    service.write(".githooks/coverage.toml", "exclude = [\"src/**\", \"**/b.py\"]\n")?;
    service.write("root.info", &lcov(&[(a, 5, 0)]))?;
    let (code, _, shown) = service.run(&["check", "root.info"])?;
    assert_eq!(Some(1), code, "{shown}");
    Ok(())
}

/// 소스 폴더 밖의 파일을 이름이 같은 소스의 것으로 알면 빈 파일이 덮인 것으로 나온다.
#[test]
fn a_file_outside_the_sources_is_not_taken_for_one_of_them() -> Check {
    let service = Service::new(&[("src", "python")])?;
    let inside = "src/ordering/domain/run.py";
    for path in ["run.py", inside] {
        service.write(path, "a = 1\nb = 2\n")?;
    }
    service.write(".githooks/coverage.toml", "minimum = 80\n")?;
    service.write("r.info", &lcov(&[("run.py", 2, 0), (inside, 0, 2)]))?;
    let (code, _, shown) = service.run(&["check", "r.info"])?;
    assert!(code == Some(1) && shown.contains("전체 0.0%"), "{shown}");
    // 도구를 tests/ 에서 돌렸으면 어느 run.py 인지 이름만으로는 모른다.
    fs::remove_file(service.path().join("run.py"))?;
    service.write("tests/run.py", "a = 1\n")?;
    service.write("r.info", &lcov(&[("run.py", 2, 0)]))?;
    assert_eq!(Some(1), service.run(&["check", "r.info"])?.0);
    Ok(())
}

/// 앱에서 돌린 테스트가 옆 폴더의 공용 코드도 지나간다.
#[test]
fn a_path_that_goes_up_is_followed() -> Check {
    let service = Service::new(&[("web/src", "python"), ("shared/src", "python")])?;
    for root in ["web", "shared"] {
        service.write(&format!("{root}/src/ordering/domain/{root}.py"), "a = 1\n")?;
    }
    let (own, shared) = ("src/ordering/domain/web.py", "../shared/src/ordering/domain/shared.py");
    service.write("r.info", &lcov(&[(own, 1, 0), (shared, 1, 1)]))?;
    let (code, floor, shown) = service.run(&["floor", "r.info"])?;
    assert!(code == Some(0) && floor.contains("total = 66.6"), "{floor} {shown}");
    fs::remove_file(service.path().join("web/src/ordering/domain/web.py"))?;
    service.write("r.info", &lcov(&[(shared, 1, 1)]))?;
    let (code, floor, shown) = service.run(&["floor", "r.info"])?;
    assert!(
        code == Some(0) && floor.contains("total = 50.0"),
        "공용 코드만 지나갔다: {floor} {shown}"
    );
    Ok(())
}

#[test]
fn a_name_the_disk_writes_apart_is_still_excluded() -> Check {
    let service = Service::new(&[("src", "python")])?;
    service.write("src/app/\u{1100}\u{1167}\u{11af}\u{110c}\u{1166}.py", "a = 1\n")?;
    service.write(".githooks/coverage.toml", "exclude = [\"src/app/결제.py\"]\n")?;
    let (code, _, shown) = service.run(&["check"])?;
    assert_eq!(Some(0), code, "{shown}");
    Ok(())
}

/// 모듈이나 테스트 묶음마다 같은 파일이 다시 나온다.
#[test]
fn a_file_named_twice_in_one_jacoco_report_adds_up() -> Check {
    let service = Service::new(&[("src", "kotlin")])?;
    service.write("src/ordering/domain/A.kt", "package ordering.domain\nfun a() = 1\nfun b() = 1\n")?;
    let group = |lines: &str| {
        format!(r#"<group name="g"><package name="ordering/domain"><sourcefile name="A.kt">{lines}</sourcefile></package></group>"#)
    };
    let (both, one) = (
        group(r#"<line nr="2" ci="1"/><line nr="3" ci="0"/>"#),
        group(r#"<line nr="2" ci="1"/>"#),
    );
    for groups in [format!("{both}{one}"), format!("{one}{both}")] {
        service.write("j.xml", &format!("<report>{groups}</report>"))?;
        let (_, floor, shown) = service.run(&["floor", "j.xml"])?;
        assert!(floor.contains("total = 50.0"), "{floor} {shown}");
    }
    Ok(())
}

/// Vitest 는 다시 내보내기와 번역 문자열을 LF:0 으로 적는다. 보고서에 아예 없는 파일은 재지 않은 것이다.
#[test]
fn a_script_the_tool_read_and_found_no_lines_in_is_not_missing() -> Check {
    let service = Service::new(&[("src", "typescript")])?;
    let (rule, words) = ("src/ordering/domain/rule.ts", "src/ordering/domain/words.ts");
    service.write(rule, "export const a = 1\n")?;
    service.write(words, "export default { hello: '안녕' } as const\n")?;
    service.write(".githooks/coverage.toml", "minimum = 80\n")?;
    service.write(
        "r.info",
        &format!("{}SF:{words}\nLF:0\nLH:0\nend_of_record\n", lcov(&[(rule, 1, 0)])),
    )?;
    let (code, _, shown) = service.run(&["check", "r.info"])?;
    assert!(code == Some(0) && shown.contains("전체 100.0%"), "{shown}");
    // 도구가 적지 않지만 부를 때 실행되는 것은 재지 못한 것이다.
    service.write(words, "export default load()\n")?;
    let (code, _, shown) = service.run(&["check", "r.info"])?;
    assert!(code == Some(1) && shown.contains("words.ts"), "{shown}");
    service.write(words, "export default { hello: '안녕' } as const\n")?;
    // 줄이 0 이어도 지나가지 않은 분기가 있으면 실행할 코드다.
    let branch = format!(
        "{}SF:{words}\nLF:0\nBRDA:1,0,0,0\nBRDA:1,0,1,0\nend_of_record\n",
        lcov(&[(rule, 1, 0)])
    );
    service.write("r.info", &branch)?;
    let (code, _, shown) = service.run(&["check", "r.info"])?;
    assert!(code == Some(1) && shown.contains("전체 50.0%"), "{shown}");
    service.write("r.info", &lcov(&[(rule, 1, 0)]))?;
    let (code, _, shown) = service.run(&["check", "r.info"])?;
    assert!(code == Some(1) && shown.contains("words.ts"), "{shown}");
    Ok(())
}

/// 소스 폴더가 링크면 도구는 링크의 이름을 적기도 한다.
#[cfg(unix)]
#[test]
fn a_report_that_names_the_link_is_matched() -> Check {
    let service = Service::new(&[("code", "python")])?;
    service.write("code/ordering/domain/a.py", "a = 1\n")?;
    std::os::unix::fs::symlink("code", service.path().join("src"))?;
    service.write(
        "archcheck.toml",
        "contexts = [\"ordering\"]\n[[root]]\npath = \"src\"\nlang = \"python\"\n",
    )?;
    service.write("r.info", &lcov(&[("src/ordering/domain/a.py", 1, 1)]))?;
    let (code, floor, shown) = service.run(&["floor", "r.info"])?;
    assert!(code == Some(0) && floor.contains("total = 50.0"), "{floor} {shown}");
    Ok(())
}

/// coverage.py 는 링크로 부른 파일도 원본의 이름으로만 적는다.
#[cfg(unix)]
#[test]
fn a_link_to_a_source_is_counted_once_as_the_source() -> Check {
    let service = Service::new(&[("src", "python")])?;
    service.write("src/ordering/domain/a.py", "a = 1\n")?;
    std::os::unix::fs::symlink("a.py", service.path().join("src/ordering/domain/b.py"))?;
    for shown in ["src/ordering/domain/a.py", "src/ordering/domain/b.py"] {
        service.write("r.info", &lcov(&[(shown, 1, 1)]))?;
        let (code, floor, told) = service.run(&["floor", "r.info"])?;
        assert!(code == Some(0) && floor.contains("total = 50.0"), "{shown} {floor} {told}");
    }
    Ok(())
}

/// coverage.py 가 적은 원본의 이름이 소스의 확장자가 아니어도 그 링크를 잰 것이다.
#[cfg(unix)]
#[test]
fn a_link_to_a_file_that_is_no_source_is_matched_by_its_end() -> Check {
    let service = Service::new(&[("src", "python")])?;
    service.write("src/ordering/domain/rates.inc", "a = 1\n")?;
    for name in ["rates.py", "same.py"] {
        std::os::unix::fs::symlink("rates.inc", service.path().join("src/ordering/domain").join(name))?;
    }
    for shown in ["src/ordering/domain/rates.inc", "src/ordering/domain/rates.py"] {
        service.write("r.info", &lcov(&[(shown, 1, 1)]))?;
        let (code, floor, told) = service.run(&["floor", "r.info"])?;
        assert!(code == Some(0) && floor.contains("total = 50.0"), "{shown} {floor} {told}");
    }
    Ok(())
}

/// 단위 테스트와 화면 테스트가 서로 다른 줄을 덮는다. 보고서의 순서가 결과를 바꾸지 않는다.
#[test]
fn reports_of_one_file_add_up_line_by_line() -> Check {
    let service = Service::new(&[("src", "python")])?;
    let path = "src/ordering/domain/결제.py";
    service.write(path, "a = 1\nb = 2\n")?;
    service.write(".githooks/coverage.toml", "minimum = 80\n")?;
    service.write("one.info", &format!("SF:{path}\nDA:1,1\nDA:2,0\nend_of_record\n"))?;
    // macOS 의 도구는 한글을 풀어 적기도 한다.
    let apart = "src/ordering/domain/\u{1100}\u{1167}\u{11af}\u{110c}\u{1166}.py";
    service.write("two.info", &format!("SF:{apart}\nDA:1,0\nDA:2,1\nend_of_record\n"))?;
    for order in [["one.info", "two.info"], ["two.info", "one.info"]] {
        let (code, _, shown) = service.run(&["check", order[0], order[1]])?;
        assert!(code == Some(0) && shown.contains("전체 100.0%"), "{shown}");
    }
    assert_eq!(Some(1), service.run(&["check", "one.info"])?.0);
    Ok(())
}

/// 한글을 모아 적든 풀어 적든 같은 파일이다. 디스크와 설정이 서로 달라도 뺀다.
#[test]
fn a_file_is_left_out_however_its_name_is_spelled() -> Check {
    let (whole, apart) = ("결제.py", "\u{1100}\u{1167}\u{11af}\u{110c}\u{1166}.py");
    for (on_disk, written) in [(whole, apart), (apart, whole)] {
        let service = Service::new(&[("src", "python")])?;
        service.write(&format!("src/ordering/domain/{on_disk}"), "a = 1\n")?;
        service.write(
            ".githooks/coverage.toml",
            &format!("minimum = 80\nexclude = [\"src/ordering/domain/{written}\"]\n"),
        )?;
        let (code, out, shown) = service.run(&["check"])?;
        assert!(code == Some(0), "{on_disk:?} {written:?} {out} {shown}");
    }
    Ok(())
}

/// 두 단계 위의 이름이 같은 파일은 다른 레포의 것이다. 설정 폴더 밖이라도 소스 폴더로 적었으면 안다.
#[test]
fn a_file_above_the_repo_is_known_only_when_it_is_a_source() -> Check {
    let outer = tempfile::tempdir()?;
    let service = Service::new(&[("src", "python")])?;
    let rule = "src/ordering/domain/a.py";
    service.write(rule, "a = 1\n")?;
    service.write("r.info", &lcov(&[(&format!("../../{rule}"), 1, 0)]))?;
    assert_eq!(Some(1), service.run(&["floor", "r.info"])?.0);

    let repo = Service(tempfile::tempdir_in(outer.path())?);
    fs::create_dir_all(outer.path().join("shared/src/ordering/domain"))?;
    fs::write(outer.path().join("shared").join(rule), "a = 1\n")?;
    repo.write(
        "archcheck.toml",
        "contexts = [\"ordering\"]\n[[root]]\npath = \"../shared/src\"\nlang = \"python\"\n",
    )?;
    repo.write("r.info", &lcov(&[(&format!("../shared/{rule}"), 1, 1)]))?;
    let (code, floor, shown) = repo.run(&["floor", "r.info"])?;
    assert!(code == Some(0) && floor.contains("total = 50.0"), "{floor} {shown}");

    // 그 소스 폴더에서 돌린 보고서는 거기의 것이다. 이쪽의 이름이 같은 파일을 덮은 것으로 알지 않는다.
    fs::write(outer.path().join("shared/src/test_a.py"), "")?;
    repo.write("r.info", &lcov(&[("ordering/domain/a.py", 1, 1), ("test_a.py", 1, 0)]))?;
    let (code, floor, shown) = repo.run(&["floor", "r.info"])?;
    assert!(code == Some(0) && floor.contains("total = 50.0"), "{floor} {shown}");
    repo.write(rule, "a = 1\n")?;
    repo.write(
        "archcheck.toml",
        "contexts = [\"ordering\"]\n[[root]]\npath = \"src\"\nlang = \"python\"\n[[root]]\npath = \"../shared/src\"\nlang = \"python\"\n",
    )?;
    let (code, _, shown) = repo.run(&["floor", "r.info"])?;
    assert!(code == Some(1) && shown.contains("  src/ordering/domain/a.py"), "{shown}");
    Ok(())
}

/// 같은 파일에 적은 테스트가 스스로 지나간 줄로 비율을 올리지 않는다.
#[test]
fn tests_beside_the_code_do_not_raise_the_share() -> Check {
    let service = Service::new(&[("crates", "rust")])?;
    let path = "crates/ordering/domain/src/lib.rs";
    service.write(
        path,
        "fn a() {}\nfn b() {}\n#[cfg(test)]\nmod tests {\n    fn c() {}\n    fn d() {}\n}\n",
    )?;
    service.write(".githooks/coverage.toml", "minimum = 80\n")?;
    service.write("r.info", &format!("SF:{path}\nDA:1,1\nDA:2,0\nDA:5,1\nDA:6,1\nend_of_record\n"))?;
    let (code, _, shown) = service.run(&["check", "r.info"])?;
    assert!(code == Some(1) && shown.contains("전체 50.0%"), "{shown}");
    // 수만 적은 보고서에서는 테스트를 뺄 수 없다.
    let counts = format!(
        r#"{{"data":[{{"files":[{{"filename":"{}","summary":{{"lines":{{"count":9,"covered":9}}}}}}]}}]}}"#,
        fs::canonicalize(service.path().join(path))?.to_string_lossy()
    );
    service.write("r.json", &counts)?;
    assert_eq!(Some(1), service.run(&["check", "r.json"])?.0);
    // 테스트의 줄만 나온 보고서는 제품의 코드를 재지 않은 것이다.
    service.write("only.info", &format!("SF:{path}\nDA:5,1\nDA:6,1\nend_of_record\n"))?;
    let (code, _, shown) = service.run(&["check", "only.info"])?;
    assert!(code == Some(1) && shown.contains("재지 못했다"), "{shown}");
    // 테스트에서만 부르는 다른 파일도 테스트다.
    let support = "crates/ordering/domain/src/support.rs";
    service.write(path, "fn a() {}\n#[cfg(test)]\nmod support;\n")?;
    service.write(support, "pub fn help() {}\n")?;
    service.write("r.info", &lcov(&[(path, 0, 1), (support, 9, 0)]))?;
    let (code, _, shown) = service.run(&["check", "r.info"])?;
    assert!(code == Some(1) && shown.contains("전체 0.0%"), "{shown}");
    // Cargo 가 따로 빌드하는 파일은 이름의 폴더가 아니라 제 폴더에서 모듈을 찾는다.
    let (tool, beside) = (
        "crates/ordering/domain/src/bin/tool.rs",
        "crates/ordering/domain/src/bin/help/mod.rs",
    );
    service.write(tool, "fn main() {}\n#[cfg(test)]\nmod help;\n")?;
    service.write(beside, "pub fn help() {}\n")?;
    service.write("r.info", &lcov(&[(path, 0, 1), (tool, 0, 1), (beside, 9, 0)]))?;
    let (code, _, shown) = service.run(&["check", "r.info"])?;
    assert!(code == Some(1) && shown.contains("전체 0.0%"), "{shown}");
    std::fs::remove_dir_all(service.path().join("crates/ordering/domain/src/bin"))?;
    // 테스트에서만 다른 파일로 바꿔 끼워도 제품의 파일은 센다.
    service.write(
        path,
        "#[cfg(not(test))]\nmod support;\n#[cfg(test)]\n#[path = \"fake.rs\"]\nmod support;\nfn a() {}\n",
    )?;
    service.write("crates/ordering/domain/src/fake.rs", "pub fn help() {}\n")?;
    service.write("r.info", &lcov(&[(path, 1, 0), ("crates/ordering/domain/src/fake.rs", 9, 0)]))?;
    let (code, _, shown) = service.run(&["check", "r.info"])?;
    assert!(
        code == Some(1) && shown.contains("support.rs") && !shown.contains("fake.rs"),
        "{shown}"
    );
    Ok(())
}

/// 테스트에서 부른 파일이 다시 부르는 파일까지 테스트다. 이름만 같은 제품의 파일은 아니다.
#[test]
fn files_named_by_a_test_file_are_tests() -> Check {
    let service = Service::new(&[("crates", "rust")])?;
    let at = |name: &str| format!("crates/ordering/domain/src/{name}");
    let sources = [
        (
            "lib.rs",
            "pub fn a() {}\npub mod expected;\n#[cfg(test)]\n#[path = \"fixtures/mod.rs\"]\nmod fixtures;\n#[cfg(test)]\nmod help;\nmod deep {\n    #[cfg(test)]\n    #[path = \"b.rs\"]\n    mod a;\n}\n",
        ),
        ("expected.rs", "pub fn a() {}\n"),
        ("fixtures/mod.rs", "mod expected;\n"),
        ("fixtures/expected.rs", "mod inner;\npub fn a() {}\n"),
        ("fixtures/expected/inner.rs", "pub fn a() {}\n"),
        ("help/mod.rs", "mod more;\n#[path = \"../told.rs\"]\nmod told;\n"),
        ("help/more.rs", "pub fn a() {}\n"),
        ("told.rs", "pub fn a() {}\n"),
        ("deep/b.rs", "mod c;\n"),
        ("deep/c.rs", "pub fn a() {}\n"),
    ];
    let mut shown = Vec::new();
    for (name, text) in sources {
        service.write(&at(name), text)?;
        shown.push((at(name), if name == "expected.rs" { (0, 1) } else { (1, 0) }));
    }
    let files: Vec<_> = shown.iter().map(|(name, (hit, missed))| (name.as_str(), *hit, *missed)).collect();
    service.write("r.info", &lcov(&files))?;
    service.write(".githooks/coverage.toml", "minimum = 80\n")?;
    let (_, _, shown) = service.run(&["check", "r.info"])?;
    assert!(shown.contains("전체 50.0%"), "{shown}");
    Ok(())
}

/// 테스트 보조 파일을 `tests/` 의 통합 테스트가 다시 불러도 제품이 아니다.
#[test]
fn a_helper_that_an_integration_test_also_names_is_a_test() -> Check {
    let service = Service::new(&[("crates", "rust")])?;
    let at = |name: &str| format!("crates/ordering/domain/{name}");
    service.write(&at("src/lib.rs"), "pub fn a() {}\npub fn b() {}\n#[cfg(test)]\nmod support;\n")?;
    service.write(&at("src/support.rs"), "pub fn a() {}\n")?;
    service.write(&at("tests/all.rs"), "#[path = \"../src/support.rs\"]\nmod support;\n")?;
    service.write(".githooks/coverage.toml", "minimum = 80\n")?;
    let (lib, support) = (at("src/lib.rs"), at("src/support.rs"));
    service.write("r.info", &lcov(&[(&lib, 1, 1), (&support, 9, 0)]))?;
    let (_, _, shown) = service.run(&["check", "r.info"])?;
    assert!(shown.contains("전체 50.0%"), "{shown}");
    Ok(())
}

/// 테스트에서도 부른다고 제품의 파일을 빼지 않는다.
#[test]
fn a_product_file_that_a_test_also_names_is_counted() -> Check {
    let service = Service::new(&[("crates", "rust")])?;
    let at = |name: &str| format!("crates/ordering/domain/src/{name}");
    service.write(
        &at("lib.rs"),
        "pub fn a() {}\n#[path = \"rules/policy.rs\"]\npub mod policy;\n#[cfg(test)]\n#[path = \"rules/policy.rs\"]\nmod policy_test;\n",
    )?;
    service.write(&at("rules/policy.rs"), "mod more;\npub fn a() {}\n#[cfg(test)]\nmod help;\n")?;
    service.write(&at("rules/more.rs"), "pub fn a() {}\n")?;
    service.write(&at("rules/help.rs"), "pub fn a() {}\n")?;
    service.write(".githooks/coverage.toml", "minimum = 80\n")?;
    let files = [
        ("lib.rs", 1, 0),
        ("rules/policy.rs", 0, 2),
        ("rules/more.rs", 0, 1),
        ("rules/help.rs", 9, 0),
    ]
    .map(|(name, hit, missed)| (at(name), hit, missed));
    let files: Vec<_> = files.iter().map(|(name, hit, missed)| (name.as_str(), *hit, *missed)).collect();
    service.write("r.info", &lcov(&files))?;
    let (_, _, shown) = service.run(&["check", "r.info"])?;
    assert!(shown.contains("전체 25.0%"), "{shown}");
    Ok(())
}

#[test]
fn a_path_that_fits_two_files_is_not_guessed() -> Check {
    let service = Service::new(&[("a/src", "python"), ("b/src", "python")])?;
    for root in ["a", "b"] {
        service.write(&format!("{root}/src/ordering/domain/x.py"), "a = 1\n")?;
    }
    service.write("r.info", &lcov(&[("src/ordering/domain/x.py", 5, 0)]))?;
    let (code, _, shown) = service.run(&["floor", "r.info"])?;
    assert!(
        code == Some(1) && shown.contains("알 수 없다") && shown.contains("절대 경로"),
        "{shown}"
    );
    Ok(())
}

#[test]
fn many_files_left_out_of_the_report_are_counted_for_the_reader() -> Check {
    let service = Service::new(&[("src", "python")])?;
    service.write("src/ordering/domain/seen.py", "a = 1\n")?;
    for n in 0..12 {
        service.write(&format!("src/ordering/domain/never{n}.py"), "a = 1\n")?;
    }
    service.write("r.info", &lcov(&[("src/ordering/domain/seen.py", 5, 0)]))?;
    let (code, _, shown) = service.run(&["check", "r.info"])?;
    assert!(
        code == Some(1) && shown.contains("never0.py") && shown.contains("그 밖에 2개"),
        "{shown}"
    );
    Ok(())
}

/// `tests/page.tsx` 가 화면인 것은 Next.js 의 `app/` 안에서뿐이다.
#[test]
fn a_tests_folder_is_a_screen_only_in_next() -> Check {
    for (framework, share) in [("framework = \"next\"\n", "50.0%"), ("", "100.0%")] {
        let service = Service::new(&[("src", "typescript")])?;
        service.write(
            "archcheck.toml",
            &format!("contexts = [\"ordering\"]\n[[root]]\npath = \"src\"\nlang = \"typescript\"\n{framework}"),
        )?;
        service.write(".githooks/coverage.toml", "minimum = 1\n")?;
        let (rule, screen) = ("src/ordering/domain/rule.ts", "src/app/tests/page.tsx");
        service.write(rule, "export const a = 1\n")?;
        service.write(screen, "export const a = 1\n")?;
        service.write("r.info", &lcov(&[(rule, 1, 0), (screen, 0, 1)]))?;
        let (_, _, shown) = service.run(&["check", "r.info"])?;
        assert!(shown.contains(&format!("전체 {share}")), "{framework} {shown}");
    }
    Ok(())
}

/// macOS 에서 만든 폴더의 이름은 자모로 풀려 있기도 하다.
#[test]
fn a_test_module_in_a_folder_the_disk_writes_apart_is_a_test() -> Check {
    let folder = "\u{1109}\u{1165}\u{1107}\u{1165}/crates"; // 자모로 푼 "서버"
    let service = Service::new(&[(folder, "rust")])?;
    service.write(".githooks/coverage.toml", "minimum = 1\n")?;
    let file = |name: &str| format!("{folder}/ordering/domain/src/{name}");
    service.write(&file("lib.rs"), "#[cfg(test)]\nmod fixture;\npub fn a() {}\n")?;
    service.write(&file("fixture.rs"), "pub fn b() {}\n")?;
    service.write("r.info", &lcov(&[(&file("lib.rs"), 3, 1), (&file("fixture.rs"), 8, 0)]))?;
    let (_, _, shown) = service.run(&["check", "r.info"])?;
    assert!(shown.contains("전체 50.0%"), "{shown}");
    Ok(())
}

#[test]
fn a_run_that_cannot_judge_never_passes() -> Check {
    let service = Service::new(&[("src", "python")])?;
    assert_eq!(Some(1), service.run(&["check"])?.0, "기준 파일이 없다");
    service.write(".githooks/coverage.toml", "minimum = 80\n")?;
    let (code, _, shown) = service.run(&["check"])?;
    assert!(code == Some(0) && shown.contains("아직 잴 코드가 없다"), "{shown}");
    // 잴 코드가 없어도 적어 준 보고서는 읽는다. 빈 프로젝트의 보고서는 막지 않는다.
    assert_eq!(Some(1), service.run(&["check", "없는파일.info"])?.0);
    for (text, passes) in [
        ("SF:src/a.py\nDA:1", false),
        ("<report name=\"x\"/>", true),
        (r#"{"data":[{"files":[]}]}"#, true),
        ("SF:/other/a.py\nDA:1,1\nend_of_record\n", true),
    ] {
        service.write("r.info", text)?;
        let (code, _, shown) = service.run(&["check", "r.info"])?;
        assert_eq!(passes, code == Some(0), "{text} {shown}");
    }
    service.write("src/ordering/domain/a.py", "a = 1\n")?;
    let (code, _, shown) = service.run(&["check"])?;
    assert!(code == Some(1) && shown.contains("BCODE_COVERAGE"), "{shown}");
    service.write("empty.info", "SF:src/ordering/domain/a.py\nend_of_record\n")?;
    let (code, _, shown) = service.run(&["check", "empty.info"])?;
    assert!(
        code == Some(1) && shown.contains("  src/ordering/domain/a.py"),
        "줄이 하나도 없는 보고서: {shown}"
    );
    service.write("src/ordering/domain/b.py", "a = 1\n")?;
    service.write(
        "half.info",
        "SF:src/ordering/domain/a.py\nDA:1,1\nend_of_record\nSF:src/ordering/domain/b.py\nend_of_record\n",
    )?;
    let (code, _, shown) = service.run(&["check", "half.info"])?;
    assert!(
        code == Some(1) && shown.contains("  src/ordering/domain/b.py"),
        "한 파일만 줄이 없다: {shown}"
    );
    assert_eq!(Some(1), service.run(&["check", "없는파일.info"])?.0);
    service.write("src/ordering/domain/b.py", "")?;
    service.write("dot.info", "SF:src/./ordering/domain/a.py\nDA:1,1\nend_of_record\n")?;
    let (code, _, shown) = service.run(&["check", "dot.info"])?;
    assert_eq!(Some(0), code, "경로 중간의 ./: {shown}");
    for wrong in [&[][..], &["show"], &["check", "--fast"], &["check", "--config"]] {
        assert_eq!(Some(2), service.run(wrong)?.0, "{wrong:?}");
    }
    service.write("archcheck.toml", "contexts = [\n")?;
    assert_eq!(Some(1), service.run(&["check"])?.0);
    let nowhere = tempfile::tempdir()?;
    let missing = nowhere.path().join("archcheck.toml");
    assert_eq!(Some(1), service.run(&["check", "--config", &missing.to_string_lossy()])?.0);
    Ok(())
}

/// Django 는 앱 폴더의 `tests.py` 에 테스트를 둔다. 스스로를 덮은 줄로 제품의 비율을 올리지 않는다.
#[test]
fn the_tests_file_of_a_python_app_is_not_product_code() -> Check {
    let service = Service::new(&[("src", "python")])?;
    let at = |name: &str| format!("src/ordering/domain/{name}");
    for name in ["rule.py", "tests.py", "test.py", "testing.py"] {
        service.write(&at(name), "def f():\n    return 1\n")?;
    }
    service.write(".githooks/coverage.toml", "minimum = 80\n")?;
    let (rule, tests, test, testing) = (at("rule.py"), at("tests.py"), at("test.py"), at("testing.py"));
    service.write("r.info", &lcov(&[(&rule, 1, 1), (&tests, 9, 0), (&test, 9, 0), (&testing, 1, 1)]))?;
    let (code, _, shown) = service.run(&["check", "r.info"])?;
    assert_eq!(Some(1), code);
    assert!(shown.contains("전체 50.0%"), "{shown}");
    Ok(())
}
