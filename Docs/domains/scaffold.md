# 새 레포 만들기 (scaffold)

새 서비스 레포에 필요한 설정 파일을 만든다. 업무 코드는 만들지 않고, 린트와 테스트 명령도 정하지 않는다. 그것은 `new` 와 `setup` 스킬이 한다.

## 용어

| 말 | 뜻 | 코드의 이름 |
|---|---|---|
| 입력 | 명령줄에서 받은 이름, 언어, 소스 폴더, 컨텍스트 | `Inputs`, `NewService` |
| 계획 | 만들 파일과 내용. 만들기 전에 모두 정한다 | `FilePlan`, `PlannedFile` |
| 이미 있는 것 | 없음, 내용이 같음, 내용이 다름 | `Existing` |
| 하네스 버전 | 새 레포의 PR 검사가 쓸 bcode 의 태그 | `harness_ref` |

## 규칙

| 규칙 | 어기면 | 코드 |
|---|---|---|
| 이름, 버전, 경로에는 설정 파일에 그대로 넣어도 뜻이 바뀌지 않는 글자만 쓴다 | `InputError` | `crates/scaffold/domain/src/lib.rs` |
| 경로는 레포 밖으로 나가지 못한다 | `InputError` | `crates/scaffold/domain/src/lib.rs` |
| 두 파일이 한 자리를 다투는 계획은 만들지 않는다 | `InputError` | `crates/scaffold/domain/src/lib.rs` |
| 내용이 다른 파일이 하나라도 있으면 아무것도 만들지 않는다 | `CreateError::Different` | `crates/scaffold/domain/src/lib.rs` |
| 같은 입력으로 다시 돌리면 빠진 것만 만든다 | 해당 없음 | `crates/scaffold/domain/src/lib.rs` |
| Claude Code 의 권한 파일은 사람이 옵션을 줄 때만 만든다 | 만들지 않았다고 알린다 | `crates/scaffold/application/src/lib.rs` |

## 흐름

1. 입력을 검증하고 템플릿을 채워 계획을 세운다.
2. 만들 설정이 구조 검사의 규칙에 맞는지 본다.
3. 이미 있는 파일과 견주고, 없는 것만 만든다.
4. 만든 레포에 구조 검사를 한 번 돌려 결과를 보여 준다. 위반이 나와도 만든 파일은 남긴다.

## 다른 업무와의 관계

설정 검증과 구조 검사는 [structure](structure.md)의 일이다. 포트(`ConfigRulePort`, `StructureCheckPort`)로 묻고, `crates/app/src/main.rs` 가 잇는다. 파일의 원본은 `templates/` 에 있다.
