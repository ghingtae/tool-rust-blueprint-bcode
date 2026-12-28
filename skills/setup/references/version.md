# 내보낼 때마다 버전

**버전 하나에는 코드 하나만 나간다.** 서버, 웹, iOS, Android 가 같고, dev, stg, prod, TestFlight 가 같다. 운영에 냈는지는 상관없다. QA 가 받은 뒤에 코드가 바뀌었으면 다음에 내보내기 전에 버전을 올린다. 같은 버전에 다른 동작이 있으면 QA 는 무엇을 시험했는지, 고쳤다는 것이 들어왔는지 알 수 없다.

- 기능을 더했으면 가운데 자리(`1.40.0` → `1.41.0`), 고치기만 했으면 끝자리(`1.41.0` → `1.41.1`)를 올린다. 첫 자리는 사람이 정한다.
- 아직 내보내지 않은 버전에는 변경을 더 넣어도 된다. PR 마다 올리는 것이 아니라 **나간 버전을 다시 쓰지 않는 것**이다. `develop` 에 합칠 때마다 dev 에 저절로 배포하는 레포에서는 합칠 때마다 나가므로 PR 마다 오른다.
- 같은 코드는 같은 버전으로 여러 환경에 나간다. stg 에서 검수한 버전이 그대로 prod 에 간다.
- 환경마다 지금 떠 있는 버전은 달라도 된다. dev 는 `1.42.0`, stg 는 `1.41.1`, prod 는 `1.40.0` 일 수 있다.
- iOS 와 Android 의 빌드 번호는 스토어가 같은 번호를 두 번 받지 않아서 따로 오르는 값이다. 빌드 번호만 올리고 버전을 그대로 두지 않는다.
- 문서와 AI·커밋 전 검사 설정만 바뀌었으면 올리지 않아도 된다. 배포 워크플로는 만드는 법이 들어 있어 바뀌면 올린다.

## 만들기

1. **버전이 적힌 곳을 하나로 정한다.** 두 군데에 적혀 있으면 하나만 남기고 나머지는 거기서 읽게 한다.

   | 레포 | 적는 곳의 예 | 찍는 명령의 예 |
   |---|---|---|
   | React, Next.js, Node.js | `package.json` | `node -p "require('./package.json').version"` |
   | Rust | `Cargo.toml` | `sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml` |
   | Python | `pyproject.toml` | `sed -n 's/^version = "\(.*\)"/\1/p' pyproject.toml` |
   | Java, Kotlin 서버 | `gradle.properties` 의 `version=` | `sed -n 's/^version=//p' gradle.properties` |
   | iOS(Tuist) | `Project.swift` 의 `MARKETING_VERSION` | `sed -n 's/.*"MARKETING_VERSION": *"\([^"]*\)".*/\1/p' <경로>/Project.swift` |
   | iOS(Xcode 프로젝트) | `project.pbxproj` 의 `MARKETING_VERSION` | `awk '/MARKETING_VERSION/ && !s[$3]++ { sub(";", "", $3); print $3 }' <경로>/project.pbxproj` |
   | Android | `build.gradle.kts` 의 `versionName` | `sed -n 's/.*versionName = "\(.*\)"/\1/p' app/build.gradle.kts` |

   명령은 `1.41.0` 한 줄만 찍어야 한다. dev, stg, prod 앱이 따로 있어도 버전은 함께 쓴다.
2. `../../../templates/delivery.sh` 를 레포의 `scripts/delivery.sh` 로 복사하고 `<버전을 찍는 명령>` 을 채운다. 한 레포에서 여러 제품을 따로 내보내면 제품마다 이 파일을 두고, 태그 이름에 제품 이름을 넣는다. 견주는 것은 레포 전체로 둔다. 그러면 다른 제품만 고쳐도 버전을 올려야 하지만, 빠뜨리는 것은 없다. 좁히려면 그 제품에 들어가는 것(제품 폴더, 함께 쓰는 모듈, 루트의 잠금 파일과 빌드 설정)을 모두 적는다. 하나라도 빠지면 그것이 바뀌어도 같은 버전으로 나간다.
3. **내보내는 길마다 맨 앞에서 `sh scripts/delivery.sh claim` 을 부른다.** `_deploy.yml` 의 원본에는 들어 있다. TestFlight 나 Google Play 에 올리는 스크립트가 있으면 앱을 만들기 전에 부르고, 실패하면 올리지 않게 한다. 빌드 번호는 날짜와 시각으로 저절로 붙인다. 하나라도 빠지면 그 길로 같은 버전이 두 번 나간다.
4. **QA 가 버전을 볼 수 있게 한다.** 앱은 설정 화면, 웹은 화면 아래나 `/version.json`, 서버는 상태 확인 응답에 버전을 낸다. 이미 보이는 곳이 있으면 그것을 쓴다. 없으면 만들지 사용자에게 묻는다.
5. `CLAUDE.md` 의 명령에 한 줄을 적는다. `- 버전: <적는 곳>. 나간 버전은 다시 쓰지 않는다. 확인: sh scripts/delivery.sh check`
6. `sh scripts/delivery.sh version` 을 돌려 지금 버전이 맞게 나오는지 본다. `check` 는 첫 커밋을 하고 원격을 연결한 뒤에 돌린다. **전에 나간 버전은 기록이 없어 새 버전으로 보인다.** 지금 버전이 이미 어디엔가 나가 있으면 처음 한 번은 직접 올린다.

`claim` 은 git 이 알 수 있는 것까지만 막는다. `.gitignore` 에 적힌 파일, git 필터(`.gitattributes` 의 `filter=`)가 커밋할 때 바꾸는 내용, 설치된 도구와 라이브러리의 차이는 알 수 없다. 이런 것이 앱의 동작을 바꾸는 레포는 개발자의 작업 폴더가 아니라 CI 나 새로 꺼낸 폴더(`git worktree add`)에서만 내보낸다.

`claim` 을 시작할 때부터 앱을 다 만들 때까지 브랜치를 바꾸거나 파일을 고치지 않는다. 그 사이의 변경은 다 알 수 없다. 이 컴퓨터에서 다른 일을 함께 하면 `git worktree add` 로 따로 꺼낸 폴더에서 내보낸다.

`claim` 은 원격에 `delivered/v<버전>` 태그를 적는다. 배포를 시작하는 `v*` 태그와 이름이 달라 배포를 시작하지 않는다. 지우거나 옮기지 않는다.

앱의 동작을 바꾸는 파일을 `.gitignore` 에 적었으면 그것만 바꿔도 버전을 올린다.

## 막혔을 때

- "커밋하지 않은 것이 있다"에 앱과 상관없는 파일이 나오면 팀의 `.gitignore` 에 적는다. 이 컴퓨터에서만 무시하는 설정(`.git/info/exclude`, 전역 설정)은 따르지 않는다. 그런 파일도 앱에 들어갈 수 있기 때문이다.

- "이미 다른 코드로 나갔다"면 버전을 올려 커밋하고 다시 내보낸다. 태그를 지워 지나가지 않는다.
- 내보내다 실패했어도 그 버전은 쓴 것이다. 코드를 그대로 다시 내보내는 것은 되고, 고쳤으면 버전을 올린다.
- GitHub 가 태그를 받지 않으면 `cd.yml` 과 `deploy-*.yml`, `_deploy.yml` 모두에 `contents: write` 가 있는지 본다. 그래도 받지 않으면 같은 커밋을 꺼내 이 컴퓨터에서 `claim` 을 한 번 하고 워크플로를 다시 돌린다. 같은 코드면 통과한다.
