# 테스트가 덮은 비율(커버리지)

`<bcode>` 는 `../SKILL.md` 에 적힌 플러그인 폴더다.

`.githooks/coverage.toml` 이 있는 레포는 커밋하고 푸시할 때 테스트가 지나간 줄의 비율을 잰다. 전체와 계층(업무 규칙, 유스케이스, 화면과 API, 외부 연결, 조립, 공통)마다 80% 가 기준이다. 하나라도 낮으면 멈추고 지금 비율, 기준, 가장 많이 빈 파일을 보인다. 전체만 보면 잘 덮인 안쪽이 빈 화면을 가리기 때문이다.

- 코드가 없는 새 레포는 `hooks.md` 의 `install` 에 아래의 명령을 `--test` 로 주면 이 파일을 함께 만든다. 첫 코드부터 80% 를 지킨다. 그 명령을 주지 않으면 켜지 않고 남은 일로 알린다.
- 이미 코드가 있는 레포는 아래 "켜기"로 지금 비율에서 시작한다.

## 켜기

먼저 `grep -c BCODE_COVERAGE .githooks/run.sh` 를 본다. 0 이면 비율을 모르는 옛 훅이다. 그대로 켜면 낮은 비율이 말없이 통과하므로 `hooks.md` 의 `install` 로 훅부터 새로 한다.

이어서 `git config core.hooksPath` 를 본다. `.githooks` 가 나오지 않으면 이 컴퓨터에서는 훅이 꺼져 있다. 새로 받은 레포가 그렇다. 손으로 돌리면 통과해도 커밋할 때는 아무것도 돌지 않으므로 `hooks.md` 의 "켜기"부터 한다.

1. **테스트 명령이 보고서를 만들게 한다.** 훅이 비어 있는 폴더를 만들어 `$BCODE_COVERAGE` 로 알려 준다. 그 폴더나 바로 아래 폴더에 `.info`, `.json`, `.xml` 로 둔다. 테스트를 두 번 돌리지 않도록 원래 명령을 아래로 바꾼다. 처음 만드는 훅이면 `install` 의 `--test` 로 준다. 이미 있으면 `.githooks/commands.sh` 의 `run_tests` 를 고치고(사람이 승인한다) `git add` 한다.

   `in_project <소스 루트> <파일> '<명령>'...` 은 훅에 있는 함수다. 소스 루트(`archcheck.toml` 의 `[[root]]` 의 `path`)에서 위로 올라가며 그 파일이 있는 폴더를 찾아 명령을 돌리고, 코드도 그 파일도 아직 없는 새 레포에서는 건너뛴다. 이것 없이 명령만 적으면 새 레포의 첫 커밋이 막힌다. 같은 언어의 프로젝트가 여럿이면 프로젝트마다 하나씩 적고, 보고서의 이름(`python.info`, `.coverage`, `web`)을 서로 다르게 고친다. 같으면 뒤의 것이 앞의 것을 덮어쓴다. 찾은 폴더와 파일이 같으면(모듈이 여럿인 Gradle 의 `gradlew`) 한 번만 돌리므로, 그때는 한 `in_project` 에 모든 모듈의 복사 명령을 이어 적는다.

   ```bash
   # Rust (cargo install cargo-llvm-cov). 문서 속 예제 테스트가 있으면 'cargo test --workspace --doc' 을 하나 더 준다
   in_project <루트> Cargo.toml 'cargo llvm-cov --workspace --lcov --output-path "$BCODE_COVERAGE/rust.info"'
   # pytest. pyproject.toml 의 [tool.coverage.report] 에 include_namespace_packages = true 를 적는다. 테스트가 하나도 없으면 5, 잰 것이 없으면 1 로 끝난다. 5 면 잰 것을 지운다. 준비 코드가 부른 것을 테스트로 세지 않게 해, 실행할 코드가 있으면 커버리지에서 멈춘다
   in_project <루트> pyproject.toml 'python3 -m coverage run --data-file="$BCODE_COVERAGE/.coverage" --source=. -m pytest || { [ $? -eq 5 ] && rm -f "$BCODE_COVERAGE/.coverage"; }' 'python3 -m coverage lcov --data-file="$BCODE_COVERAGE/.coverage" -o "$BCODE_COVERAGE/python.info" || [ $? -eq 1 ]'
   # Vitest (@vitest/coverage-v8)
   in_project <루트> package.json 'npx --no vitest run --passWithNoTests --coverage --coverage.include="src/**" --coverage.reporter=lcovonly --coverage.reportsDirectory="$BCODE_COVERAGE/web"'
   # Jest
   in_project <루트> package.json 'npx --no jest --passWithNoTests --coverage --collectCoverageFrom="src/**/*.{ts,tsx,js,jsx}" --coverageReporters=lcovonly --coverageDirectory="$BCODE_COVERAGE/web"'
   # SwiftPM
   in_project <루트> Package.swift 'swift test --enable-code-coverage' 'cp "$(swift test --show-codecov-path)" "$BCODE_COVERAGE/swift.json"'
   # Gradle. JaCoCo 플러그인에 xml.required = true 를 켠다. 모듈이 여럿이어도 gradlew 가 있는 맨 위에서 돌린다
   in_project <루트> gradlew './gradlew test jacocoTestReport' 'cp <모듈 1 의 XML> "$BCODE_COVERAGE/<모듈 1>.xml"' 'cp <모듈 2 의 XML> "$BCODE_COVERAGE/<모듈 2>.xml"'
   # Xcode. 프로젝트는 폴더라 in_project 로 찾지 못한다. 프로젝트를 만든 뒤에 켠다
   xcodebuild test -scheme <스킴> -destination '<시뮬레이터>' -enableCodeCoverage YES -resultBundlePath "$BCODE_COVERAGE/app.xcresult"
   xcrun xccov view --report --json "$BCODE_COVERAGE/app.xcresult" > "$BCODE_COVERAGE/app.json"
   ```

   Vitest 와 Jest 명령의 `src/**` 도 소스 루트에 맞게 바꾼다. `package.json` 이 있는 폴더에서 본 경로다(루트가 `web/app` 이고 `web/package.json` 이 있으면 `app/**`). 그대로 두면 테스트한 파일도 보고서에서 빠진다.

   코드가 있는데 보고서가 없으면 훅이 멈춘다. Cargo, SwiftPM, Gradle 은 프로젝트 파일만 있고 crate 나 테스트가 없으면 명령이 실패한다. 프로젝트 파일을 첫 코드와 테스트와 함께 커밋한다.

   화면을 누르는 테스트(XCUITest 등)가 있으면 같은 명령에 넣는다. 도구를 새로 설치하기 전에 사용자에게 묻는다.
2. **지금 비율을 잰다.** 위 명령을 임시 폴더로 한 번 돌리고, 나온 보고서로 기준 파일의 글을 만든다.
   ```bash
   "<bcode>/bin/bcode" coverage floor <보고서>...
   ```
   `minimum`(적지 않았으면 80%)에 모자란 묶음만 `[floor]` 에 지금 비율로 적혀 나온다. 그 아래로 내려가면 멈춘다. 지금 비율을 사용자에게 보이고, 이 글을 `.githooks/coverage.toml` 로 저장한다. 보호 파일이라 사람에게 묻는다.
   방금 새로 만든 코드(new, rebuild)면 `[floor]` 를 쓰지 않는다. 80% 를 채운다.
3. **막히는 것을 본다.** `git add -f .githooks/coverage.toml` 로 넣은 뒤 `sh .githooks/run.sh pre-commit` 이 통과하는지 보고, 테스트 하나를 잠깐 빼서 멈추는지도 본 뒤 되돌린다.
4. `.githooks/` 를 커밋한다.

모두 통과하고 어느 묶음이 적어 둔 `[floor]` 보다 1%포인트 이상 오르면 올리라는 안내가 나온다. 사용자에게 알리고 올린다. `minimum` 에 닿은 줄은 안내가 없어도 지운다.

## 재지 못했다고 나올 때

재지 못한 것은 통과가 아니다.

- **보고서에 없는 파일이 있다**: 여러 도구가 테스트가 한 번도 부르지 않은 파일을 말없이 뺀다. 그대로 세면 비율이 실제보다 높게 나온다. 위 명령의 `include`, `--source`, `collectCoverageFrom` 을 확인한다.
- Java 와 Kotlin 은 클래스마다 생성자의 줄이 있어, 클래스가 든 파일은 모두 보고서에 나와야 한다. 몸통이 있는 메서드(`default`, `static`)와 부를 때 값을 정하는 필드가 없는 interface 만 있는 파일은 나오지 않아도 된다.
- **보고서를 만들지 않았다**: 테스트 명령이 `$BCODE_COVERAGE` 에 쓰는지 본다.
- **줄의 기록이 빠졌다**: LCOV 에 적힌 모든 줄의 수(`LF`)보다 줄의 기록(`DA`)이 적다. 보고서를 고치거나 바꾼 단계가 있으면 빼고 도구가 낸 것을 그대로 쓴다. 세지 않는 파일(테스트, 라이브러리)의 기록은 보지 않는다. Rust 와 Swift 는 도구가 원래 다르게 세어 견주지 않는다.
- **어느 폴더 기준인지 알 수 없다**: 프로젝트가 여럿인 레포에서 상대 경로가 겹친 것이다. 도구가 절대 경로를 적게 한다. 여러 프로젝트의 보고서는 하나로 합치지 말고 따로 둔다.
- 이 컴퓨터에서 잴 수 없는 파일(다른 운영체제용 코드)이나 도구가 만든 코드는 `exclude` 에 적는다. 만든 코드는 `archcheck.toml` 의 `generated` 에 있으면 이미 빠진다. 사람이 승인한다.

## 알아 둘 것

- 비율은 테스트가 지나간 줄이다. 결과를 확인했는지는 모른다. 그것은 리뷰가 본다.
- TypeScript 는 도구가 줄도 함수도 분기도 없다고 적은 파일을 세지 않는다. `export default load()`, `export default [...rows]`, `class A extends mixin() {}` 만 있는 파일은 실행되는데도 도구가 적지 않아 재지 못했다고 나온다. `const a = load()` 처럼 이름을 붙이면 잰다.
- Rust 의 `thread_local!` 만 있는 파일은 테스트가 써도 cargo llvm-cov 가 적지 않는다. 세지 못하고 지나간다.
- cargo llvm-cov 는 이름이 `_tests.rs` 로 끝나는 파일을 테스트로 보고 적지 않는다. 제품 코드가 그런 이름이면 재지 못했다고 나온다. 파일 이름을 바꾼다.
- Swift 의 `static let a = b()` 와 바깥의 값은 도구가 적지 않아 세지 못한다. `??`, `&&`, `||` 가 들었거나 `map(String.init)`, `map(\.count)`, `sorted(by: >)` 처럼 함수를 넘기면 적는다. 메서드를 이름만으로 담은 `static let a = "a".uppercased` 는 값과 구별하지 못해, 보고서에 없어도 알리지 못한다.
- 테스트 파일과 타입만 있는 파일은 세지 않는다. Vitest 의 `setupFiles` 로 부르는 준비 파일은 `setupTests.ts`, `vitest.setup.ts`, `test-setup.ts` 로 짓거나 `tests/` 에 둔다. 다른 이름이면 제품 코드로 보고 막는다. 자리가 틀린 파일은 전체에만 센다.
- 테스트를 여러 번 나눠 돌려 보고서가 여럿이면 줄마다 합친다. JSON 에는 줄 번호가 없어 서로 합치지 못하고 많이 덮은 것 하나를 쓴다. Xcode 와 SwiftPM 은 한 번에 돌린다.
- Rust 는 소스 안의 `#[cfg(test)]` 와 `#[test]` 를 빼고 센다. 줄 번호가 없는 JSON 으로는 뺄 수 없어 재지 못한 것으로 본다. 위 명령대로 LCOV 로 낸다.
- 한 레포에 언어가 여럿이면 같은 계층끼리 더한다.
- bcode 가 없는 컴퓨터에서는 재지 못한다. 커밋할 때는 알리기만 하고, 푸시할 때 멈춘다.
- 재면 테스트가 느려진다. 오래 걸리면 커밋 명령의 제한 시간을 늘리거나 백그라운드로 돌린다.
