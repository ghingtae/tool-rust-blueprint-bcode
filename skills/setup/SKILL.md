---
name: setup
description: 레포에 검사와 배포를 설정한다. 커밋·푸시 전 검사(pre-commit, pre-push), 테스트가 덮은 비율(커버리지)이 모자라면 커밋을 막는 기준, 구조를 어기면 빌드가 실패하게 하는 라이브러리, dev·stg·prod 배포 워크플로, 같은 버전에 다른 코드가 나가지 못하게 하는 확인을 만든다. 린트, 테스트, 빌드는 GitHub 가 아니라 이 컴퓨터에서 돌린다. new 와 rebuild 가 끝에 스스로 쓴다. 이미 bcode 를 쓰는 레포에 "커밋 전에 검사하게 해 줘", "커버리지 80% 안 되면 막아 줘", "빌드에서도 막아 줘", "CI 붙여 줘", "배포 워크플로 만들어 줘", "QA 가 버전을 구분하게 해 줘"라고 하거나, 레포를 새로 받았을 때, "커밋이 막혔어"라고 할 때 쓴다. 만들어 둔 워크플로로 배포하는 일은 deploy 가 한다.
---

# setup

플러그인 폴더(`<bcode>`)는 `${CLAUDE_PLUGIN_ROOT}` 다.

| 요청 | 할 일 |
|---|---|
| new 나 rebuild 가 불렀다, "이 레포 설정해 줘" | 아래 순서를 모두 |
| "커밋 전에 검사하게 해 줘", "커밋이 막혔어", 새로 받은 레포에서 켜기 | `references/hooks.md` 만 |
| "커버리지로 막아 줘", "80% 안 되면 커밋 못 하게 해 줘" | `references/coverage.md` 만. 훅이 없거나 `.githooks/run.sh` 에 `BCODE_COVERAGE` 가 없는 옛 훅이면 `references/hooks.md` 의 `install` 을, 이 컴퓨터에서 켜지 않았으면 그 문서의 "켜기"를 먼저 |
| "빌드에서도 막아 줘" | `references/build.md` 만 |
| "배포 워크플로 만들어 줘" | `references/workflows.md` 만 |
| "버전이 그대로라 헷갈려", "QA 가 버전을 구분하게 해 줘" | `references/version.md` 만 |
| "CI 붙여 줘", "GitHub 에서도 테스트해 줘" | `references/workflows.md` 의 "GitHub 에서도 린트와 테스트를 돌릴 때"만 |

## 순서

1. 이미 있는 것을 본다. 있는 것은 덮어쓰지 않고 빠진 것만 만든다.
2. `references/hooks.md` 로 커밋·푸시 전 검사를 만들고 돌려서 통과하는 것을 본다.
3. `references/coverage.md` 로 테스트가 덮은 비율을 재고, 모자라면 커밋이 멈추게 한다. 지금 비율을 알린다.
4. `references/build.md` 로 빌드가 구조를 검사하게 한다.
5. **GitHub 에서 린트, 테스트, 빌드를 돌리는 워크플로(`ci.yml`)는 만들지 않는다.** 2번의 훅이 이미 한다. 이미 있으면 `references/workflows.md` 의 "GitHub 에서도 린트와 테스트를 돌릴 때"를 따른다.
6. **배포할 곳을 한 번 묻는다.** 어디에 배포하는지, 환경이 몇 개인지다. 정해졌으면 `references/workflows.md` 로 배포 워크플로까지 만든다. 앱처럼 워크플로 없이 내보내는 레포면 `references/version.md` 만 한다. 아직이면 만들지 않고, 정해지면 "배포 워크플로 만들어 줘"라고 말하면 된다고 알린다. 지어내지 않는다.
7. 무엇이 켜졌고 무엇이 남았는지 알린다. 돌려 보지 않은 것은 그렇게 말한다.
