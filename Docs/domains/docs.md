# 문서 (docs)

코드에서 만들 수 있는 문서를 만들고, 커밋된 문서가 코드와 같은지 본다. 사람이 쓴 글이 맞는 말인지는 판정하지 않는다. 그것은 리뷰가 본다.

## 용어

| 말 | 뜻 | 코드의 이름 |
|---|---|---|
| 만든 문서 | 첫 줄에 bcode 의 표시가 있는 문서. 손으로 고치지 않는다 | `is_generated` |
| 구조 문서 | 소스 폴더와 업무 단위의 목록. `Docs/structure.md` | `structure_page` |
| API 문서 | `openapi.json` 으로 만드는 주소, 타입, 오류 문서 | `api_pages` |
| 도메인 문서 | 사람이 쓰는 업무 설명. 컨텍스트마다 하나 | `DomainPage` |

## 규칙

| 규칙 | 어기면 | 코드 |
|---|---|---|
| 사람이 쓴 문서가 같은 자리에 있으면 아무것도 만들지 않는다 | `DocsError::Taken` | `crates/docs/application/src/lib.rs` |
| 소스는 커밋되는 파일(`git add` 한 것)만 본다. 만든 문서는, 커밋 전 검사에서는 커밋에 들어갈 글을 보고 손으로 돌리면 폴더의 글을 본다 | 문서가 코드와 다르다고 알린다 | `crates/docs/application/src/port.rs` |
| 만든 문서는 코드에서 다시 만든 것과 글자까지 같아야 한다 | 커밋과 PR 이 막힌다 | `crates/docs/application/src/lib.rs` |
| 코드가 있는 컨텍스트마다 도메인 문서가 있어야 한다 | 커밋과 PR 이 막힌다 | `crates/docs/domain/src/domain_page.rs` |
| 도메인 문서가 가리키는 코드 경로는 레포에 있어야 한다 | 커밋과 PR 이 막힌다 | `crates/docs/domain/src/domain_page.rs` |
| 만든 문서가 하나도 없는 레포는 검사하지 않는다 | 해당 없음 | `crates/docs/application/src/lib.rs` |

## 흐름

`bcode docs write` 는 커밋될 소스의 목록과 API 명세를 읽어 문서를 쓰고, 명세가 없어진 API 문서를 지운다. `bcode docs check` 는 같은 것을 다시 만들어 지금 글과 견준다. 손으로 돌려 통과해도 새로 만든 글을 `git add` 하지 않았으면 커밋 전 검사가 막는다. 만든 문서를 하나도 `git add` 한 적이 없는 레포는 아직 켜지 않은 것으로 보고 막지 않는다.

## 다른 업무와의 관계

소스가 어디에 있는지는 [structure](structure.md)가 안다. 직접 부르지 않고 포트(`LayoutPort`)로 묻고, `crates/app/src/main.rs` 가 잇는다.
