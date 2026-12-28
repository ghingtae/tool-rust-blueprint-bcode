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

# 버전은 한 곳에만 적고 여기서 읽는다.
read_version() {
  <버전을 찍는 명령>
}

stop() {
  echo "delivery: $1" >&2
  exit 1
}

# 이 버전으로 나간 코드와 $1 이 다르면 멈춘다. 나간 적이 없으면 1 을 돌려준다.
compare() {
  found="$(git ls-remote origin "refs/tags/$tag")" || stop "원격에 물어보지 못했다. 인터넷 연결과 로그인을 확인한다"
  [ -n "$found" ] || return 1
  sent="${found%%[!0-9a-f]*}"
  if ! git cat-file -e "$sent^{commit}" 2>/dev/null; then
    # 온전한 레포에서 --depth 를 쓰면 이 컴퓨터의 이력이 잘린다. 러너처럼 이미 얕을 때만 쓴다.
    depth=""
    [ "$(git rev-parse --is-shallow-repository)" != true ] || depth="--depth=1"
    git fetch -q --no-tags --no-write-fetch-head $depth origin "refs/tags/$tag" || stop "$tag 를 받지 못했다"
  fi
  # 문서와 AI·검사 설정은 나가는 것을 바꾸지 않는다. 배포 워크플로는 만드는 법이 들어 있어 빼지 않는다.
  git diff --quiet "$sent" "$1" -- . ':(exclude)Docs' ':(exclude)README.md' ':(exclude)CLAUDE.md' ':(exclude)AGENTS.md' ':(exclude).claude' ':(exclude).githooks' ':(exclude).github/workflows/arch.yml'
  case $? in
    0) return 0 ;;
    1) stop "$version 은 이미 다른 코드로 나갔다. QA 가 구분할 수 있게 버전을 올리고 다시 한다. 기능을 더했으면 가운데 자리, 고치기만 했으면 끝자리를 올린다" ;;
    *) stop "이미 나간 코드와 견주지 못했다" ;;
  esac
}

# 아직 커밋하지 않은 것과 새 파일까지 담은 지금 폴더. git add 해 둔 것은 건드리지 않는다.
folder() {
  copy="$(mktemp -d)" || return 1
  index="$(git rev-parse --git-path index)"
  { [ ! -f "$index" ] || cp "$index" "$copy/index"; } &&
    GIT_INDEX_FILE="$copy/index" git add -A . && GIT_INDEX_FILE="$copy/index" git write-tree
  code=$?
  rm -rf "$copy"
  return $code
}

version="$(read_version)" || stop "버전을 읽지 못했다"
printf '%s\n' "$version" | grep -Eqx '[0-9]+\.[0-9]+\.[0-9]+' && [ "$(printf '%s\n' "$version" | wc -l)" -eq 1 ] || stop "버전이 1.2.3 꼴 하나가 아니다: $version"
tag="delivered/v$version"

case "${1:-}" in
  version) echo "$version" ;;
  check)
    now="$(folder)" || stop "지금 폴더를 읽지 못했다"
    if compare "$now"; then
      echo "$version: 이미 같은 코드로 나갔다. 그대로 써도 된다."
    else
      echo "$version: 아직 나간 적이 없다. 써도 된다."
    fi
    ;;
  claim)
    changes="$(git status --porcelain --untracked-files=normal --ignore-submodules=none)" || stop "git 상태를 읽지 못했다"
    [ -z "$changes" ] || stop "커밋하지 않은 변경이 있다. 무엇이 나갔는지 알 수 있게 커밋하고 다시 한다"
    if [ "${GITHUB_REF_TYPE:-}" = tag ] && [ "$GITHUB_REF_NAME" != "v$version" ]; then
      stop "태그는 $GITHUB_REF_NAME 인데 코드의 버전은 $version 이다"
    fi
    # 둘이 동시에 올리면 먼저 적은 쪽만 이긴다. 진 쪽은 다시 견준다.
    compare HEAD || git push -q --no-follow-tags origin "HEAD:refs/tags/$tag" || compare HEAD || stop "$tag 를 원격에 적지 못했다"
    echo "$version ($(git rev-parse --short HEAD))"
    ;;
  *)
    echo "쓰는 법: sh scripts/delivery.sh version|check|claim" >&2
    exit 2
    ;;
esac
