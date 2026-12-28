# 보호 (guard)

AI가 도구를 쓰기 직전에, 그대로 둘지, 사람에게 물을지, 막을지 정한다. 리뷰 보고서가 통과인지도 여기서 읽는다. 코드의 구조는 보지 않는다. 그것은 [structure](structure.md)가 본다.

## 용어

| 말 | 뜻 | 코드의 이름 |
|---|---|---|
| 도구 호출 | AI가 하려는 일. 셸 명령이거나 파일 하나를 읽거나 고치는 것 | `ToolCall`, `Access` |
| 보호 파일 | AI가 읽지도 쓰지도 못하는 파일. 비밀 값, 서명 키, Claude Code 설정 | `PROTECTED_PATHS` |
| 잠근 파일 | 고치려면 사람이 승인해야 하는 파일. 구조 선언, 빌드 설정, 워크플로 | `LOCKED_PATHS` |
| 생성 파일 | 스키마에서 만든 계약 코드. `archcheck.toml` 의 `generated` 에 적는다 | `Generated` |
| 표기 | 같은 파일을 가리키는 여러 이름. 링크와 별칭이 있어 하나로 줄이지 않는다 | `Spelling` |
| 판정 | 그대로 둔다, 사람에게 묻는다, 막는다 | `Verdict` |

## 규칙

| 규칙 | 어기면 | 코드 |
|---|---|---|
| 생성 파일은 고치지 못한다. 읽기는 된다 | A09 로 막는다 | `crates/guard/domain/src/lib.rs` |
| 보호 파일은 읽지도 쓰지도 못한다. 셸 명령에 이름이 나와도 막는다 | A10 으로 막는다 | `crates/guard/domain/src/lib.rs` |
| `archcheck.toml` 이 있는 레포에서 잠근 파일을 고치려 하면 묻는다 | A13 으로 묻는다 | `crates/guard/domain/src/locked.rs` |
| 막을 이유가 하나라도 있으면 묻지 않고 막는다 | 막는다 | `crates/guard/application/src/lib.rs` |
| 생성 파일의 목록을 읽지 못하면 수정을 막는다. 깨진 설정 파일 자신은 고칠 수 있다 | A09 로 막는다 | `crates/guard/domain/src/lib.rs` |
| 확인 기록을 거치지 않고 PR 을 합치려 하면 묻는다. 어느 레포인지 모르면 묻는다 | 묻는다 | `crates/guard/application/src/merge_gate.rs` |
| 리뷰는 JSON 의 `merge_ready` 가 참이거나, 글의 마지막 줄이 "머지해도 된다"일 때만 통과다 | 통과로 보지 않는다 | `crates/guard/domain/src/report.rs` |

셸을 완전히 해석하지는 않는다. 놓치는 것은 [도구 안내](../harness/index.md)의 "알려진 한계"에 있다.

## 흐름

1. 도구 호출을 받아 파일이면 가리키는 표기를 모두 모으고, 셸 명령이면 낱말로 가른다.
2. 보호 파일이나 생성 파일에 걸리면 막는다.
3. 걸리지 않았고 잠근 파일을 고치면 묻는다.
4. 판정하지 못하면 막는다.

## 다른 업무와의 관계

다른 컨텍스트를 부르지 않는다. `scripts/evidence.sh` 가 리뷰 보고서의 판정을 이 업무에 묻는다. 커밋과 푸시에서 비밀 파일을 막는 일은 git 훅(`templates/githooks/run.sh`)이 하고, 볼 이름은 같은 보호 목록에서 만든다.
