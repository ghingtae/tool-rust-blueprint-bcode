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
# CDPATH 가 있으면 같은 이름의 다른 폴더로 갈 수 있다.
CDPATH= cd -- "$(dirname "$0")" || exit 1
# 다른 폴더나 다른 인덱스를 보라고 해 둔 것을 따르지 않는다. 빌드는 이 폴더에서 돈다.
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_COMMON_DIR GIT_PREFIX
# 제품 폴더 안에 두어도 레포 전체를 본다. 버전을 찍는 명령도 레포의 맨 위에서 돈다.
top="$(git rev-parse --show-toplevel)" && cd "$top" || exit 1
# 이 컴퓨터에서만 다른 커밋으로 바꿔 보게 한 것(git replace)을 따르지 않는다.
export GIT_NO_REPLACE_OBJECTS=1
# 견줄 자리의 이름을 적힌 그대로 읽는다. 대소문자를 가리지 않게 해 두면 docs/ 의 코드까지 문서로 본다.
unset GIT_LITERAL_PATHSPECS GIT_GLOB_PATHSPECS GIT_NOGLOB_PATHSPECS GIT_ICASE_PATHSPECS

# 버전은 한 곳에만 적고 여기서 읽는다.
read_version() {
  <버전을 찍는 명령>
}

# Windows 에서 저장한 파일은 줄 끝에 CR 이 있다.
one_version() {
  found="$(read_version)" || return 1
  printf '%s\n' "${found%"$(printf '\r')"}"
}

stop() {
  echo "delivery: $1" >&2
  exit 1
}

# 이 버전으로 나간 커밋을 $sent 에 둔다. 나간 적이 없으면 비운다.
look_up() {
  found="$(git ls-remote origin "refs/tags/$tag")" || stop "원격에 물어보지 못했다. 인터넷 연결과 로그인을 확인한다"
  # 이름의 끝만 같은 브랜치도 함께 나온다.
  sent="$(printf '%s\n' "$found" | awk -v name="refs/tags/$tag" '$2 == name { print $1 }')" || stop "원격의 답을 읽지 못했다"
  if [ -n "$sent" ] && ! git cat-file -e "$sent^{commit}" 2>/dev/null; then
    # 온전한 레포에서 --depth 를 쓰면 이 컴퓨터의 이력이 잘린다. 러너처럼 이미 얕을 때만 쓴다.
    depth=""
    [ "$(git rev-parse --is-shallow-repository)" != true ] || depth="--depth=1"
    # --refmap= 이 없으면 이 레포의 fetch 설정에 따라 로컬 태그까지 옮긴다.
    git fetch -q --no-tags --no-prune --no-recurse-submodules --refmap= --no-write-fetch-head $depth origin "refs/tags/$tag" || stop "$tag 를 받지 못했다"
  fi
}

used() {
  stop "$version 은 이미 다른 코드로 나갔다. QA 가 구분할 수 있게 버전을 올리고 다시 한다. 기능을 더했으면 가운데 자리, 고치기만 했으면 끝자리를 올린다"
}

# 받는 곳과 올리는 곳이 같은 레포인가. 주소의 꼴(https, ssh)은 달라도 된다. 다르면 엉뚱한 레포에 기록이 남는다.
one_remote() {
  from="$(git remote get-url origin)" && to="$(git remote get-url --push --all origin)" || stop "origin 의 주소를 읽지 못했다"
  set -- "$(plain "$from")" "$(plain "$to")"
  [ "$1" = "$2" ] || stop "origin 의 받는 주소와 올리는 주소(pushurl)가 다르다. 같은 레포로 맞추고 다시 한다"
}

# git@host:a/b.git 과 https://host/a/b 를 같은 꼴로 만든다. 이 컴퓨터의 폴더는 a.git 과 a 가 다른 레포일 수 있어 그대로 둔다.
plain() {
  case "$1" in
    file:* | /* | .* | ?:*) printf '%s\n' "$1"; return ;;
    *:*) ;;
    *) printf '%s\n' "$1"; return ;;
  esac
  printf '%s\n' "$1" | sed -e 's|^[a-z+]*://||' -e 's|^[^/@]*@||' -e 's|^\([^/:]*\):|\1/|' -e 's|/*$||' -e 's|\.git$||'
}

# 나간 코드($sent)와 $commit 이 다르면 멈춘다. 사용자의 git 설정을 타지 않는 명령으로 견준다. "$@" 견줄 자리
compare() {
  git diff-tree -r --quiet --no-ext-diff --ignore-submodules=none "$sent" "$commit" -- "$@"
  case $? in
    0) ;;
    1) used ;;
    *) stop "이미 나간 코드와 견주지 못했다" ;;
  esac
}

# $1 레포에서 커밋과 다른 파일의 이름을 $changes 에 더한다. 새 파일은 비밀 파일일 수 있어 이름만 보고 내용은 읽지 않는다. 나머지는 볼 자리
look_in() {
  folder="$1"
  shift
  # git 에게 바뀌어도 모른 척하라고 해 둔 파일이 있으면 무엇이 나가는지 알 수 없다.
  flags="$(git -C "$folder" -c core.quotePath=false ls-files -v)" && hidden="$(printf '%s\n' "$flags" | LC_ALL=C sed -n 's/^[a-zS] //p')" || stop "git 이 아는 파일을 읽지 못했다"
  [ -z "$hidden" ] || stop "git 이 바뀐 것을 알려 주지 않게 해 둔 파일이 있다. git sparse-checkout disable 이나 git update-index --no-assume-unchanged --no-skip-worktree 로 풀고 다시 한다: $folder: $hidden"
  # 서브모듈은 가리키는 커밋이 바뀌었는지만 본다. 그 안은 look_for_changes 가 따로 본다.
  edited="$(git -C "$folder" status --porcelain --untracked-files=no --ignore-submodules=dirty -- "$@")" || stop "git 상태를 읽지 못했다"
  # 읽지 못한 폴더가 있으면 git 은 경고만 하고 성공한다.
  warned="$(git -C "$folder" ls-files --others --exclude-per-directory=.gitignore -- "$@" 2>&1 >/dev/null)" && [ -z "$warned" ] || stop "새 파일이 있는지 다 보지 못했다: $warned"
  # 팀의 .gitignore 만 따른다. 이 컴퓨터에서만 무시하는 파일도 앱에 들어갈 수 있다.
  # 대소문자를 가리는 것과 가리지 않는 것에 따라 .gitignore 가 다르게 읽힌다. 어느 한쪽에서라도 새 파일이면 센다.
  added=""
  for case_blind in true false; do
    more="$(git -C "$folder" -c core.quotePath=false -c core.ignorecase=$case_blind ls-files --others --exclude-per-directory=.gitignore -- "$@" ':(exclude).claude' ':(exclude,glob)**/.DS_Store')" || stop "git 상태를 읽지 못했다"
    [ "$more" = "$added" ] || added="$added${added:+
}$more"
  done
  changes="$changes$edited${added:+
새 파일: $added}"
}

# 이 레포와 서브모듈에서 커밋과 다른 것을 $changes 에 둔다. "$@" 이 레포에서 볼 자리
look_for_changes() {
  changes=""
  # 받지 않은 서브모듈은 git 이 안을 보지 않는다. 있고 없고에 따라 다르게 만들어지는 앱도 있다.
  absent="$(git submodule status --recursive)" && absent="$(printf '%s\n' "$absent" | LC_ALL=C sed -n 's/^-[0-9a-f]* //p')" || stop "서브모듈을 읽지 못했다"
  [ -z "$absent" ] || stop "받지 않은 서브모듈이 있다. git submodule update --init --recursive 로 받고 다시 한다(워크플로면 checkout 에 submodules: recursive): $absent"
  modules="$(git submodule --quiet foreach --recursive 'printf "%s\n" "$toplevel/$sm_path"')" || stop "서브모듈을 읽지 못했다"
  while IFS= read -r module; do
    [ -z "$module" ] || look_in "$module" .
  done <<EOF
$modules
EOF
  # 가장 자주 바뀌는 이 레포를 마지막에 본다.
  look_in . "$@"
}

same_commit() {
  now="$(git rev-parse HEAD)" && [ "$now" = "$commit" ] || stop "그 사이 커밋이 바뀌었다. 다시 한다"
}

# 처음 읽은 버전과 커밋이 그대로인가. 폴더를 본 뒤에 부른다. 보는 사이에 브랜치를 바꿨으면 본 것은 다른 커밋의 것이다.
same_version() {
  again="$(one_version)" || stop "버전을 읽지 못했다"
  [ "$again" = "$version" ] || stop "그 사이 버전이 바뀌었다. 다시 한다"
  same_commit
}

# 지금 폴더가 $commit 그대로이고 버전도 처음 읽은 것인가
unchanged() {
  same_commit
  look_for_changes .
  [ -z "$changes" ] || stop "커밋하지 않은 것이 있다. 무엇이 나갔는지 알 수 있게 커밋하고 다시 한다. 앱에 들어가지 않는 파일이면 .gitignore 에 적는다: $changes"
  same_version
}

action="${1:-}"
# 견줄 자리. 문서와 AI·검사 설정은 나가는 것을 바꾸지 않는다. 배포 워크플로는 만드는 법이 들어 있어 빼지 않는다.
set -- . ':(exclude)README.md' ':(exclude)CLAUDE.md' ':(exclude)AGENTS.md' ':(exclude).claude' ':(exclude).agents' ':(exclude).githooks' ':(exclude).github/workflows/arch.yml'
# 이름은 문서 폴더라도 archcheck.toml 에 나오면 소스가 들었을 수 있다. 적는 꼴이 여럿이라 이름만 보고, macOS 처럼 대소문자를 가리지 않는 곳이 있어 대소문자도 가리지 않는다.
may_hold_code() {
  [ -e archcheck.toml ] || return 1
  grep -Eiq "^[^#]*[\"'/]$1[/\"']" archcheck.toml && return 0
  # 읽지 못한 것을 나오지 않는 것으로 보면 바뀐 코드를 놓친다.
  [ $? -eq 1 ] || stop "archcheck.toml 을 읽지 못했다"
  return 1
}
for folder in Docs Design; do
  may_hold_code "$folder" || set -- "$@" ":(exclude)$folder"
done
# 할 일 목록과 명세(wbs 스킬이 쓴다). 같은 이름의 폴더에 코드를 두는 레포가 있어 글만 뺀다.
may_hold_code specs || set -- "$@" ':(exclude,glob)specs/**/*.md'
# 커밋을 먼저 정하고 버전을 읽는다. 그 사이 브랜치가 바뀌면 unchanged 가 안다.
commit="$(git rev-parse -q --verify HEAD)" || commit=""
version="$(one_version)" || stop "버전을 읽지 못했다"
# 1.040.0 처럼 0 을 앞에 붙인 것은 받지 않는다. 도구에 따라 1.40.0 과 같은 버전이 된다.
printf '%s\n' "$version" | grep -Eqx '(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)' && [ "$(printf '%s\n' "$version" | wc -l)" -eq 1 ] || stop "버전이 1.2.3 꼴 하나가 아니다: $version"
tag="delivered/v$version"

case "$action" in
  version) echo "$version" ;;
  check)
    [ -n "$commit" ] || stop "아직 커밋이 없다. 커밋하고 다시 한다"
    look_up
    look_for_changes "$@"
    same_version
    if [ -n "$sent" ]; then
      [ -z "$changes" ] || used
      compare "$@"
      echo "$version: 이미 같은 코드로 나갔다. 그대로 써도 된다."
    else
      echo "$version: 아직 나간 적이 없다. 써도 된다."
    fi
    ;;
  claim)
    [ -n "$commit" ] || stop "아직 커밋이 없다. 커밋하고 다시 한다"
    if [ "${GITHUB_REF_TYPE:-}" = tag ] && [ "$GITHUB_REF_NAME" != "v$version" ]; then
      stop "태그는 $GITHUB_REF_NAME 인데 코드의 버전은 $version 이다"
    fi
    look_up
    unchanged
    if [ -z "$sent" ]; then
      one_remote
      # 둘이 동시에 올리면 먼저 적은 쪽만 이긴다. 올렸다는 말을 믿지 않고 다시 물어서 견준다.
      git push -q --no-follow-tags origin "$commit:refs/tags/$tag" || echo "delivery: $tag 를 올리지 못했다. 누가 먼저 적었는지 본다" >&2
      look_up
      [ -n "$sent" ] || stop "$tag 가 원격에 없다. 올릴 권한이 있는지 본다"
    fi
    compare "$@"
    # 올릴 때 돈 검사가 파일을 바꿨으면 나가는 것이 적은 것과 다르다.
    unchanged
    echo "$version ($(git rev-parse --short "$commit"))"
    ;;
  *)
    echo "쓰는 법: sh scripts/delivery.sh version|check|claim" >&2
    exit 2
    ;;
esac
