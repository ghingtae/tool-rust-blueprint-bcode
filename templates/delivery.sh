#!/bin/sh
# 버전 하나에는 코드 하나만 나간다. dev, stg, prod, TestFlight 어디든 같다.
# 같은 버전에 다른 동작이 있으면 QA 는 무엇을 시험했는지, 고친 것이 들어왔는지 알 수 없다.
#
#   sh scripts/delivery.sh version   지금 코드의 버전
#   sh scripts/delivery.sh check     지금 폴더를 이 버전으로 내보내도 되는가. 커밋하기 전에도 본다
#   sh scripts/delivery.sh claim     내보내기 바로 전에 부른다. 이 버전이 지금 커밋의 것이라고 원격에 적는다
#
# 기록은 원격의 태그 delivered/v<버전> 이다. 지우거나 옮기지 않는다.
set -u
cd "$(dirname "$0")/.." || exit 1
# 이 컴퓨터에서만 다른 커밋으로 바꿔 보게 한 것(git replace)을 따르지 않는다.
export GIT_NO_REPLACE_OBJECTS=1

# 버전은 한 곳에만 적고 여기서 읽는다.
read_version() {
  <버전을 찍는 명령>
}

stop() {
  echo "delivery: $1" >&2
  exit 1
}

# 이 버전으로 나간 커밋을 $sent 에 둔다. 나간 적이 없으면 비운다.
look_up() {
  found="$(git ls-remote origin "refs/tags/$tag")" || stop "원격에 물어보지 못했다. 인터넷 연결과 로그인을 확인한다"
  sent="${found%%[!0-9a-f]*}"
  if [ -n "$sent" ] && ! git cat-file -e "$sent^{commit}" 2>/dev/null; then
    # 온전한 레포에서 --depth 를 쓰면 이 컴퓨터의 이력이 잘린다. 러너처럼 이미 얕을 때만 쓴다.
    depth=""
    [ "$(git rev-parse --is-shallow-repository)" != true ] || depth="--depth=1"
    git fetch -q --no-tags --no-write-fetch-head $depth origin "refs/tags/$tag" || stop "$tag 를 받지 못했다"
  fi
}

# 나간 코드($sent)와 $1 이 다르면 멈춘다. 사용자의 git 설정을 타지 않는 명령으로 견준다.
compare() {
  # 문서와 AI·검사 설정은 나가는 것을 바꾸지 않는다. 배포 워크플로는 만드는 법이 들어 있어 빼지 않는다.
  git diff-tree -r --quiet --no-ext-diff --ignore-submodules=none "$sent" "$1" -- . ':(exclude)Docs' ':(exclude)README.md' ':(exclude)CLAUDE.md' ':(exclude)AGENTS.md' ':(exclude).claude' ':(exclude).githooks' ':(exclude).github/workflows/arch.yml'
  case $? in
    0) ;;
    1) stop "$version 은 이미 다른 코드로 나갔다. QA 가 구분할 수 있게 버전을 올리고 다시 한다. 기능을 더했으면 가운데 자리, 고치기만 했으면 끝자리를 올린다" ;;
    *) stop "이미 나간 코드와 견주지 못했다" ;;
  esac
}

# git 에게 바뀌어도 모른 척하라고 해 둔 파일이 있으면 무엇이 나가는지 알 수 없다.
nothing_hidden() {
  hidden="$(git ls-files -v | sed -n 's/^[a-zS] //p' | while IFS= read -r file; do [ ! -e "$file" ] || echo "$file"; done)"
  [ -z "$hidden" ] || stop "git 이 바뀐 것을 알려 주지 않게 해 둔 파일이 있다. git update-index --no-assume-unchanged --no-skip-worktree 로 풀고 다시 한다: $hidden"
}

# 지금 폴더가 HEAD 그대로인가. $1 아닐 때 할 말
clean() {
  changes="$(git status --porcelain --untracked-files=normal --ignore-submodules=none)" || stop "git 상태를 읽지 못했다"
  [ -z "$changes" ] || stop "$1"
}

# 아직 커밋하지 않은 것과 새 파일까지 담은 지금 폴더를 $now 에 둔다. git add 해 둔 것도, 레포의 저장소도 건드리지 않는다.
snapshot() {
  copy="$(mktemp -d)" || return 1
  trap 'rm -rf "$copy"' EXIT
  objects="$(cd "$(git rev-parse --git-path objects)" && pwd)" && index="$(git rev-parse --git-path index)" && mkdir "$copy/objects" || return 1
  [ ! -f "$index" ] || cp "$index" "$copy/index" || return 1
  export GIT_INDEX_FILE="$copy/index" GIT_OBJECT_DIRECTORY="$copy/objects" GIT_ALTERNATE_OBJECT_DIRECTORIES="$objects"
  git add -A . ':(exclude).claude' && now="$(git write-tree)"
}

version="$(read_version)" || stop "버전을 읽지 못했다"
printf '%s\n' "$version" | grep -Eqx '[0-9]+\.[0-9]+\.[0-9]+' && [ "$(printf '%s\n' "$version" | wc -l)" -eq 1 ] || stop "버전이 1.2.3 꼴 하나가 아니다: $version"
tag="delivered/v$version"

case "${1:-}" in
  version) echo "$version" ;;
  check)
    nothing_hidden
    look_up
    if [ -n "$sent" ]; then
      snapshot || stop "지금 폴더를 읽지 못했다"
      compare "$now"
      echo "$version: 이미 같은 코드로 나갔다. 그대로 써도 된다."
    else
      echo "$version: 아직 나간 적이 없다. 써도 된다."
    fi
    ;;
  claim)
    nothing_hidden
    clean "커밋하지 않은 변경이 있다. 무엇이 나갔는지 알 수 있게 커밋하고 다시 한다"
    if [ "${GITHUB_REF_TYPE:-}" = tag ] && [ "$GITHUB_REF_NAME" != "v$version" ]; then
      stop "태그는 $GITHUB_REF_NAME 인데 코드의 버전은 $version 이다"
    fi
    commit="$(git rev-parse HEAD)" || stop "지금 커밋을 읽지 못했다"
    look_up
    if [ -z "$sent" ]; then
      # 둘이 동시에 올리면 먼저 적은 쪽만 이긴다. 올렸다는 말을 믿지 않고 다시 물어서 견준다.
      git push -q --no-follow-tags origin "$commit:refs/tags/$tag" || echo "delivery: $tag 를 올리지 못했다. 누가 먼저 적었는지 본다" >&2
      look_up
      [ -n "$sent" ] || stop "$tag 가 원격에 없다. 올릴 권한이 없거나, origin 의 받는 주소와 올리는 주소(pushurl)가 다르다"
    fi
    compare "$commit"
    # 올릴 때 돈 검사가 파일을 바꿨으면 나가는 것이 적은 것과 다르다.
    [ "$(git rev-parse HEAD)" = "$commit" ] || stop "그 사이 커밋이 바뀌었다. 다시 한다"
    clean "올리는 동안 파일이 바뀌었다. 바뀐 것을 커밋하거나 되돌리고 다시 한다"
    echo "$version ($(git rev-parse --short HEAD))"
    ;;
  *)
    echo "쓰는 법: sh scripts/delivery.sh version|check|claim" >&2
    exit 2
    ;;
esac
