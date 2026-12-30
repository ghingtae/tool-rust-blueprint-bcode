---
name: status
description: 하던 일이 지금 어디까지 왔는지, 돌고 있는 작업, 열린 PR, 사용자가 정할 것을 쉬운 말로 보여 준다. "지금 어디까지 했어?", "뭐 돌아가고 있어?", "PR 뭐 있어?", "내가 할 거 있어?"에 쓰고, 오랜만에 돌아와 하던 일을 이을 때도 쓴다.
---

# status

지금 상태를 **직접 보고** 짧게 답한다. 기억이나 앞의 대화만으로 답하지 않는다. 아무것도 고치지 않고, 새 일을 시작하지 않는다.

## 볼 것

한 번에 함께 돌린다. 안 되는 것은 건너뛰고 못 봤다고 말한다.

- 지금 브랜치와 커밋하지 않은 변경, 올리지 않은 커밋: `git status -sb`, `git log --oneline -5`
- 열린 PR 과 검사 결과: `gh pr list --author @me --json number,title,url,baseRefName,mergeStateStatus,statusCheckRollup`
- 최근 배포와 도는 워크플로: `gh run list --limit 5`
- 버전이 있는 레포면 지금 폴더의 버전: `sh scripts/delivery.sh check`. 환경마다 지금 떠 있는 버전은 배포된 곳에 물어보거나, 그 환경의 마지막으로 성공한 배포(`gh run list --workflow deploy-stg.yml --status success --limit 1`)에서 본다. `delivered/` 태그는 쓴 버전의 목록일 뿐이다. 실패한 배포도 남고 순서도 알 수 없다
- 지금 커밋의 동작 확인과 리뷰 기록: `sh "${CLAUDE_PLUGIN_ROOT}/scripts/evidence.sh" show`
- 할 일 목록이 있으면(`Docs/specs/<이름>/tasks.md`, 다른 자리에 모으는 레포도 있다) 몇 개 가운데 몇 개를 만들었고 다음이 무엇인지: `git grep --untracked -nE '^## |^- \[[xX ]\] [TX][0-9]' -- ':(top,glob)**/tasks.md'`. `T1` 같은 번호가 있는 파일만 할 일 목록이다. 나온 것이 이번 일의 목록이 아니거나 나오지 않으면, 마지막 묶음을 끝내며 지웠는지 본다: `git log -1 --diff-filter=D --name-only --format=%H <기준 브랜치>.. -- ':(top,glob)**/tasks.md'` 가 낸 커밋을 쓴다. 이미 합쳤으면 여기에도 나오지 않으므로 기준 브랜치에서 찾는다: `git log -5 --full-history --diff-filter=D --name-only --format='%H %cs' <기준 브랜치> -- ':(top,glob)**/tasks.md'`. 이름과 날짜로 이번 일의 것을 고른다. 고른 커밋으로 `git show <커밋>^:<경로>` 를 읽는다. `[x]` 는 만들고 확인했다는 뜻이다. 리뷰를 통과했는지는 위의 기록과 PR 의 본문으로 본다. 지금 커밋의 기록에는 앞 묶음의 것이 나오지 않고 열린 PR 에는 합친 것이 없으므로, 그 파일을 바꾼 커밋이 든 PR 을 합친 것까지 찾아 본문의 리뷰 기록을 본다: `for c in $(git log --full-history --format=%H -- ":(top)<tasks.md>"); do gh pr list --state all --search "$c" --json number,title,state,body,headRefOid; done`. 리뷰받은 커밋과 PR 의 마지막 커밋(`headRefOid`)의 내용이 같아야 지금의 PR 이 통과한 것이다. `git rev-parse <커밋>^{tree}` 를 견준다. 커밋이 없으면 `git fetch origin pull/<번호>/head` 로 받는다. 다르면 "리뷰 뒤에 바뀌었다"고 쓴다. 통과했다는 기록이 없는 묶음은 끝났다고 하지 않고, 찾지 못했으면 모른다고 쓴다
- 이 대화에서 켠 백그라운드 작업과 에이전트

## 답

정할 것이 있으면 그것부터 쓴다. 아래에서 해당하는 것만 쓰고, 전체를 열 줄 안팎으로 한다.

- **정해 주실 것**: 무엇을 정하면 되는지, 내 추천, 고르면 무엇이 달라지는지. 없으면 없다고 쓴다
- **끝난 것**: 이제 되는 것. 합쳤는지, 배포했는지를 나눠 쓴다
- **하는 중**: 무엇을 기다리는지, 끝나면 무엇을 할지
- **막힌 것**: 이유와 푸는 법

번호와 이름만 쓰지 않는다. "PR 12"가 아니라 "쿠폰 기능 PR(12번)"처럼 쓴다. 검사가 실패로 보이면 코드가 틀린 것인지 장비를 받지 못한 것인지 확인하고 쓴다.
