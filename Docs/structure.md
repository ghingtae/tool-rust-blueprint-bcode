<!-- bcode 가 만든 문서다. 손으로 고치지 않는다. -->

# 구조

소스 폴더에서 만든다. 폴더가 바뀌면 함께 바뀐다.

## 업무 단위

- [docs](domains/docs.md)
- [guard](domains/guard.md)
- [scaffold](domains/scaffold.md)
- [structure](domains/structure.md)
- [update](domains/update.md)
- [wbs](domains/wbs.md)

## `crates` (rust)

```text
crates/
  app/                            여러 컨텍스트를 모으는 시작점
    build/
    src/
    tests/
      common/
  core/                           공통 기본 타입
    platform/                     공통 절차
      src/
        python/
      tests/
    types/
      src/
  docs/                           업무 단위
    adapter/                      바깥과 만나는 코드
      inbound/                    바깥이 먼저 부르는 코드
        src/
      outbound/                   바깥을 부르는 코드
        src/
    application/                  유스케이스와 포트
      src/
    domain/                       업무 규칙
      src/
        api/
    infrastructure/               설정과 조립
      src/
  guard/                          업무 단위
    adapter/                      바깥과 만나는 코드
      inbound/                    바깥이 먼저 부르는 코드
        src/
      outbound/                   바깥을 부르는 코드
        src/
    application/                  유스케이스와 포트
      src/
    domain/                       업무 규칙
      src/
      tests/
    infrastructure/               설정과 조립
      src/
  scaffold/                       업무 단위
    adapter/                      바깥과 만나는 코드
      inbound/                    바깥이 먼저 부르는 코드
        src/
      outbound/                   바깥을 부르는 코드
        src/
        tests/
    application/                  유스케이스와 포트
      src/
      tests/
    domain/                       업무 규칙
      src/
      tests/
    infrastructure/               설정과 조립
      src/
  structure/                      업무 단위
    adapter/                      바깥과 만나는 코드
      inbound/                    바깥이 먼저 부르는 코드
        src/
      outbound/                   바깥을 부르는 코드
        examples/
        src/
    application/                  유스케이스와 포트
      src/
      tests/
    domain/                       업무 규칙
      src/
      tests/
    infrastructure/               설정과 조립
      src/
      tests/
  update/                         업무 단위
    adapter/                      바깥과 만나는 코드
      inbound/                    바깥이 먼저 부르는 코드
        src/
      outbound/                   바깥을 부르는 코드
        src/
        tests/
    application/                  유스케이스와 포트
      src/
    domain/                       업무 규칙
      src/
      tests/
    infrastructure/               설정과 조립
      src/
  wbs/                            업무 단위
    adapter/                      바깥과 만나는 코드
      inbound/                    바깥이 먼저 부르는 코드
        src/
      outbound/                   바깥을 부르는 코드
        src/
          book/
    application/                  유스케이스와 포트
      src/
    domain/                       업무 규칙
      src/
      tests/
    infrastructure/               설정과 조립
      src/
```
