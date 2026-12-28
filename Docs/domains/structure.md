# 구조 검사 (structure)

소스 파일이 정해진 자리에 있는지, 의존이 정해진 방향으로만 향하는지 판정한다. 코드가 업무에 맞게 짜였는지는 판정하지 않는다. 그것은 리뷰가 본다.

## 용어

| 말 | 뜻 | 코드의 이름 |
|---|---|---|
| 루트 | `archcheck.toml` 의 `[[root]]` 하나. 소스 폴더와 언어 | `RootDecl`, `RootLang` |
| 자리 | 파일이 놓인 곳. app, core, core/platform, shared/ui, 컨텍스트의 계층 가운데 하나 | `Place`, `Layer` |
| import | 글에서 읽은 의존에 뜻을 붙인 것. 우리 코드, 외부 라이브러리, 소스 루트 밖의 파일로 나뉜다 | `Import` |
| 위반 | 규칙 번호, 파일, 줄, 이유 | `Violation` |
| 못 본 것 | 읽지 못한 파일이나 폴더. 위반이 없어도 이것이 있으면 통과가 아니다 | `Gap` |

## 규칙

규칙의 글과 고치는 법은 [규칙 목록](../harness/rules.md)에 있다. 여기에는 어느 코드가 지키는지만 적는다.

| 규칙 | 어기면 | 코드 |
|---|---|---|
| 파일은 정해진 자리에만 두고, 컨텍스트는 선언한 것만 쓴다 | A01, A02 | `crates/structure/domain/src/place.rs`, `crates/structure/application/src/check.rs` |
| 의존은 안쪽으로만 향하고, 컨텍스트끼리와 inbound·outbound 끼리는 서로 모른다 | A03, A04, A05, A06, A07 | `crates/structure/domain/src/judge.rs` |
| domain 은 표준 라이브러리와 허락한 순수 라이브러리만 쓴다 | A08 | `crates/structure/domain/src/judge.rs` |
| 설정에 모르는 키, 틀린 이름, 겹친 루트가 있으면 검사하지 않고 실패한다 | A11 | `crates/structure/domain/src/config.rs` |
| 해석하지 못한 파일은 통과로 보지 않는다 | A12 | `crates/structure/application/src/check.rs` |
| TypeScript 와 Java 의 빈 catch 는 위반이다 | L01 | `crates/structure/application/src/check.rs` |

## 흐름

1. 부른 자리에서 위로 올라가며 `archcheck.toml` 을 찾고 읽는다.
2. 검사할 파일을 고른다. 파일을 주지 않으면 레포 전체다. 받아 온 코드와 도구가 만든 폴더는 뺀다.
3. 파일마다 자리를 정하고, 구문을 읽어 import 를 뽑고, 뜻을 붙여 판정한다.
4. 위반과 못 본 것을 함께 보고한다.

AI가 파일을 고친 직후에는 그 파일만, 셸 명령 뒤에는 git 이 바뀌었다고 한 파일만 본다. 무엇이 바뀌었는지 모르면 전체를 본다(`crates/structure/application/src/hook.rs`).

## 다른 업무와의 관계

다른 컨텍스트를 부르지 않는다. 문서 만들기([docs](docs.md))와 새 레포 만들기([scaffold](scaffold.md))가 설정 읽기와 검사를 필요로 하고, 그 연결은 `crates/app/src/main.rs` 가 한다.
