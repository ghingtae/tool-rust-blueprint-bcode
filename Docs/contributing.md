# 고치는 방법

이 전자책의 원본은 레포 [`ghingtae/tool-rust-blueprint-bcode`](https://github.com/ghingtae/tool-rust-blueprint-bcode)의 `Docs/` 폴더에 있습니다. 책을 보여 주는 웹은 레포 [`ghingtae/frontend-react-blueprint-book`](https://github.com/ghingtae/frontend-react-blueprint-book)입니다. 원본의 `main` 에 글이 올라가면 웹이 가져와 사이트에 저절로 공개합니다.

## 바로 고치기

1. [원본의 `Docs/` 폴더](https://github.com/ghingtae/tool-rust-blueprint-bcode/tree/develop/Docs)에서 고칠 파일을 열고 연필 버튼을 누릅니다. 권한이 없으면 GitHub 가 내 계정으로 복사본(fork)을 만들고 수정 제안(Pull Request)을 보내게 해 줍니다.
2. 고치고 **Commit changes**를 누릅니다.
3. 원본의 `develop`에 병합되고, 다음 버전을 낼 때 `main` 에 올라가면 사이트에 저절로 나옵니다. 그 전에 모양을 보려면 웹 레포를 내려받아 글을 가져옵니다.

    ```bash
    npm run content -- <원본 레포 경로>
    ```

폴더 구조 페이지(`Docs/structure.md`)는 `bin/bcode docs write` 가 소스에서 만듭니다. 손으로 고치지 않습니다. 규칙 목록 페이지는 `rules/rules.toml`에서 자동으로 만들어집니다. 규칙을 바꾸려면 그 파일을 고치고, 그 규칙이 막는 위반 사례를 `tests/fixtures/`에 함께 넣습니다.

웹 레포의 `content/`는 직접 고치지 않습니다. 다음에 글을 가져올 때 원본으로 덮어씁니다.

## 이해가 안 되는 곳 남기기

[원본 레포의 이슈](https://github.com/ghingtae/tool-rust-blueprint-bcode/issues/new)로 남깁니다. 제목에 페이지와 절 번호를 적으면 됩니다. 예: `1편 8.3절: app 폴더와 shared/ui 차이가 헷갈림`.

모아 둔 이슈는 Claude Code에서 "blueprint 전자책 이슈 정리해 줘"라고 하면 원본에서 한꺼번에 고칩니다.

## 내 컴퓨터에서 미리 보기

웹 레포에서 실행합니다. 원본 레포가 같은 폴더에 나란히 있으면 경로는 `../tool-rust-blueprint-bcode` 입니다.

```bash
npm ci
npm run content -- <원본 레포 경로>
npm run dev
```

화면에 나온 주소를 브라우저에서 엽니다.

## 브랜치

작업은 `develop` 에서 `feature/<이름>` 을 따서 하고 `develop` 으로 PR 을 엽니다. `develop` 이 GitHub 의 기본 브랜치입니다. `main` 에는 내보낼 코드만 들어갑니다. `stable` 은 사람들이 설치하는 버전이고, 아래 순서로만 옮깁니다. 급한 수정만 `main` 에서 `hotfix/<이름>` 을 따고, `main` 에 합친 뒤 `develop` 에도 합칩니다.

## 이 레포에 커밋하고 푸시하기

커밋과 푸시 전 검사는 이 컴퓨터에 설치된 bcode 를 부릅니다. 아직 내보내지 않은 명령을 검사가 쓰면 설치된 것이 그 명령을 몰라 멈춥니다. 고치고 있는 bcode 로 검사하게 합니다.

```bash
sh scripts/dev_bin.sh && export BCODE_HOME="$PWD"
git commit
git push
```

배포 브랜치를 푸시할 때도 같은 터미널에서 합니다. 그때는 새 버전이 아직 `stable` 에 없어, 이 설정이 빠지면 설치된 옛 bcode 로 검사하다 멈춥니다.

테스트가 덮은 비율도 재므로 `cargo install cargo-llvm-cov` 가 필요합니다.

## bcode 새 버전 내보내기

`stable` 브랜치에 올라간 버전은 자동 업데이트를 켠 모든 사람에게 저절로 갑니다. 그래서 다음을 마친 뒤에만 올립니다.

1. `develop` 에서 `release/<버전>` 브랜치를 따고, 버전이 아직 옛 것이면 올립니다. `.claude-plugin/plugin.json` 의 `version`, `Cargo.toml` 과 `libraries/rust/Cargo.toml` 과 `package.json` 과 `pyproject.toml` 과 `libraries/gradle/bcode.gradle` 의 `version`, `templates/arch.yml`, `Docs/harness/install.md`, 1편의 CI 예제에 적힌 태그입니다.
2. `tests/test_still_works.py` 가 바로 앞에 배포한 실행 파일과 결과를 견줍니다. 배포 태그가 있어야 하므로 `git fetch origin --tags` 를 먼저 합니다. 달라진 것은 그 파일의 `CHANGED` 에 까닭을 적습니다. 리뷰가 앞 버전에서 되던 것이 안 된다고 하면 드문 모양이어도 낮음으로 넘기지 않고, 그 예를 `tests/still_works/` 나 이 테스트에 더하고 고친 뒤에 내보냅니다. 독립 리뷰와 푸시 전 검사(`.githooks/pre-push`)를 통과하면 이 브랜치를 PR 로 `main` 에 병합합니다. 브랜치에 커밋을 더했으면 `develop` 에도 병합합니다. 푸시 전 검사에는 Python 3.12 가 필요합니다. 없으면 `uv python install 3.12` 로 설치합니다. Swift 와 Gradle 이 없는 컴퓨터에서는 그 라이브러리의 테스트를 건너뜁니다. 라이브러리를 고쳤으면 둘 다 있는 컴퓨터에서 돌립니다.
3. `main` 의 병합 커밋에 소스 태그를 붙여 올립니다. GitHub 가 여섯 장비용 실행 파일을 만들고, 소스와 맞는지 확인한 뒤 배포 태그 `v<버전>` 과 Release 를 냅니다. 이때까지는 아무에게도 가지 않습니다.

    ```bash
    git fetch origin --tags && \
    git tag -a src-v<버전> <병합 커밋> -m "bcode <버전>: <바뀐 것>" && \
    git push --no-follow-tags origin refs/tags/src-v<버전>:refs/tags/src-v<버전>
    ```

    GitHub 의 장비를 받지 못해 빌드가 취소되면 Actions 의 `release` 실행에서 실패한 작업만 다시 돌립니다.

4. 배포 태그로 새로 설치해 훅과 검사가 도는지 봅니다.

    ```bash
    claude plugin marketplace add ghingtae/tool-rust-blueprint-bcode#v<버전>
    ```

5. `stable` 을 배포 태그로 옮깁니다. 이때 모두에게 갑니다.

    ```bash
    git fetch origin --tags && \
    git push --no-follow-tags origin 'v<버전>^{}:refs/heads/stable'
    ```

6. 책 사이트가 바뀌었는지 봅니다. 새 버전의 `release` 가 끝나면 `book` 워크플로가 [책 웹 레포](https://github.com/ghingtae/frontend-react-blueprint-book)에 알리고, 그쪽의 `content` 워크플로가 가져와 테스트하고 공개합니다. 버전은 그대로 두고 글만 고쳤으면 `main` 에 올라갈 때 바로 알립니다. 그래서 새 설명은 5번보다 먼저 나옵니다. 실패하면 사이트는 옛 글 그대로입니다. 웹 레포에서 원인을 고치고 `content` 를 손으로 다시 실행합니다.
7. GitHub 레포 첫 화면의 설명(About)과 공개 범위가 지금과 맞는지 봅니다. 이 글은 레포 밖에 있어 검사가 보지 못합니다.

문제가 있는 버전을 내보냈다면 `stable` 을 옛 커밋으로 되돌리지 않습니다. 고친 코드를 더 높은 버전으로 내보냅니다.
