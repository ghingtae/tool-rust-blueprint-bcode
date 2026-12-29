# blueprint 와 bcode

팀의 모든 서비스(AI, 웹, 백엔드, 앱)가 같은 구조로 지어지게 하는 레포입니다. 두 가지가 들어 있습니다.

- **blueprint**: 폴더 구조와 개발 규칙을 설명하는 전자책입니다. [읽으러 가기](https://ghingtae.github.io/frontend-react-blueprint-book/)
- **bcode**(bluecode): AI와 사람이 그 구조를 지키게 하는 Claude Code 플러그인입니다.

## 설치

Claude Code 에서 한 줄을 입력합니다.

```text
/plugin install bcode --marketplace ghingtae/tool-rust-blueprint-bcode#stable
```

`/plugin` 의 **Marketplaces** 탭에서 `blueprint` 의 자동 업데이트를 켜면 새 버전을 저절로 받습니다. 처음이면 `/bcode:help` 를 입력해 보세요. 쓸 수 있는 명령과 말하는 예가 나옵니다. 자세한 내용은 [bcode 설치와 사용](https://ghingtae.github.io/frontend-react-blueprint-book/read/harness/install)에 있습니다.

## 하는 일

| 때 | 하는 일 |
|---|---|
| AI가 파일을 저장할 때 | 구조를 어겼는지 바로 검사하고 고치는 법을 알려 줍니다 |
| AI가 비밀 파일이나 중요한 설정을 건드릴 때 | 막거나 사람에게 묻습니다 |
| 커밋하고 푸시할 때 | 비밀 파일, 구조, 린트, 테스트, 빌드를 이 컴퓨터에서 먼저 봅니다. 막히면 따라 할 명령을 보여 줍니다 |
| 빌드할 때 | 구조를 어기면 빌드가 실패합니다 |
| PR 을 올리고 합칠 때 | 구조와 문서를 다시 검사하고, 실행해 본 기록과 다른 AI의 리뷰가 있는지 봅니다 |
| 문서를 만든 레포에서 | 문서가 코드와 달라지면 커밋을 막습니다 |

커밋·푸시 전 검사, 빌드 검사, PR 검사, 문서 검사는 레포마다 한 번 켜야 합니다. Claude 에게 "커밋 전에 검사하게 해 줘"처럼 말하면 됩니다.

지원하는 곳은 [Rust](Docs/languages/rust.md), [Node.js](Docs/languages/node.md), [Java](Docs/languages/java.md) 백엔드, [Python](Docs/languages/python.md) AI 서비스, [React](Docs/languages/react.md) 와 [Next.js](Docs/languages/next.md) 웹, [Swift](Docs/languages/swift.md) 와 [Kotlin](Docs/languages/kotlin.md) 앱입니다. 아직 못 하는 것은 [알려진 한계](Docs/harness/index.md#알려진-한계)에 있습니다.

## 이 레포의 폴더

| 폴더 | 들어 있는 것 |
|---|---|
| `crates/` | 구조 검사기와 훅의 소스(Rust). 이 코드도 blueprint 구조를 지킵니다. [구조](Docs/structure.md) |
| `rules/` | 규칙 목록. 검사기, 훅, 스킬, 전자책이 모두 이것을 읽습니다 |
| `skills/`, `agents/`, `hooks/` | Claude Code 가 읽는 스킬, 에이전트, 훅 목록 |
| `libraries/` | 구조를 어기면 빌드를 막는 언어별 라이브러리 |
| `specs/` | 큰 작업의 할 일 목록(WBS)과 끝났다고 볼 조건 |
| `templates/` | 다른 레포에 넣어 주는 설정, 커밋 전 검사, 배포 워크플로, 버전 확인의 원본 |
| `scripts/`, `launcher/` | 플러그인이 부르는 스크립트, 컴퓨터에 맞는 실행 파일을 고르는 런처 |
| `tests/` | 언어별 위반 사례와 검사기, 훅, 문서의 테스트 |
| `Docs/` | 전자책의 원본과 이 코드의 문서 |
| `Design/`, `Parity/` | 옛 Python 검사기를 Rust 로 옮긴 기록과, 구문을 똑같이 읽는지 견주는 도구 |
| `.claude-plugin/`, `.githooks/`, `.github/` | 플러그인 정보, 이 레포의 커밋 전 검사, 재사용 PR 검사와 배포 |

실행 파일(`bin/`)은 커밋하지 않습니다. 배포할 때 만들어 배포 태그에만 넣습니다.

## 고치기

```bash
sh scripts/dev_bin.sh                             # bin/bcode 를 지금 소스로 만든다
sh scripts/git_hooks.sh on .                      # 커밋·푸시 전 검사를 켠다. 컴퓨터마다 한 번
sh .githooks/run.sh pre-push                      # 구조, 문서, 린트, 테스트, 빌드
```

문서는 `Docs/` 에서 고칩니다. 책을 보여 주는 웹은 레포 `ghingtae/frontend-react-blueprint-book` 입니다. 글이 `main` 에 올라가고 그 버전의 배포가 끝나면 사이트에 저절로 공개됩니다. 문서를 고치고 새 버전을 내보내는 방법은 [고치는 방법](Docs/contributing.md)에 있습니다.

라이선스는 MIT 입니다.
