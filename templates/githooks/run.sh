#!/bin/sh
# bcode 가 만든 파일이다. 레포마다 다른 명령은 commands.sh 에 적는다.
#   pre-commit: 비밀 파일 검사, 구조와 문서 검사, 린트, 테스트, 테스트가 덮은 비율
#   pre-push:   위의 것과 빌드
# 손으로 돌려 볼 때: sh .githooks/run.sh pre-push (올릴 커밋을 몰라 비밀 파일은 보지 않는다)
#   take-out:   비밀 파일을 git 에서 뺀다. 막혔을 때 화면에 나온 명령이 부른다
stage="$1"
# CDPATH 가 있으면 cd 가 옮겨 간 곳을 출력해 $( ) 로 받는 경로가 두 줄이 된다.
unset CDPATH

# 소스 루트에서 위로 올라가며 $2 가 있는 폴더를 찾아 나머지 명령을 거기서 돌린다. commands.sh 가 부른다.
in_project() {
  dir="${1%/}" root="$1" marker="$2"
  shift 2
  while [ ! -f "$dir/$marker" ]; do
    if [ "$dir" = . ]; then
      # 설정 파일만 있는 새 레포는 막지 않는다. git 은 한글 경로를 따옴표로 감싸 낸다.
      if git ls-files -- "$root" | grep -qE '\.(rs|pyi?|[cm]?[jt]sx?|kts?|java|swift)"?$'; then
        echo "bcode: $root 에 코드가 있는데 $marker 을 찾지 못해 무엇을 돌릴지 모른다. .githooks/commands.sh 에 이 레포의 명령을 적는다."
        return 1
      fi
      echo "bcode: $root 에 코드가 아직 없어 건너뛴다."
      return 0
    fi
    dir="$(dirname "$dir")"
  done
  # 소스 루트가 여럿이어도 같은 폴더에서는 한 번만 돌린다.
  case "$visited" in *"|$dir/$marker|"*) return 0 ;; esac
  visited="$visited|$dir/$marker|"
  for command in "$@"; do
    (cd "$dir" && sh -ec "$command")
  done
}

# 명령 하나라도 실패하면 멈추도록 -e 를 켠 새 셸에서 돌린다. 아래의 step 이 부른다.
if [ "$stage" = step ]; then
  visited=""
  . ./.githooks/commands.sh
  "$2"
  exit
fi

cd "$(git rev-parse --show-toplevel)" || exit 1

failed() {
  echo "" >&2
  echo "bcode: '$1' 에서 멈췄다. 아직 $([ "$stage" = pre-push ] && echo 올라가지 || echo 커밋되지) 않았다." >&2
  echo "바로 위에 나온 내용을 고치고 다시 한다. 혼자 풀기 어려우면 Claude 에게 '커밋이 막혔어. 고쳐 줘'라고 말한다." >&2
  exit 1
}

# 비밀 파일은 이름으로만 본다. 파일을 열지 않고 내용도 내지 않는다. 볼 이름은 install 이 bcode 의 보호 목록에서 만든다.
names=.githooks/secret_names.txt
# git --literal-pathspecs 로 부른 커밋에서는 이 변수가 넘어와 이름의 무늬가 아무것도 잡지 못한다.
unset GIT_LITERAL_PATHSPECS GIT_GLOB_PATHSPECS GIT_NOGLOB_PATHSPECS GIT_ICASE_PATHSPECS

# git 이 실제로 보내는 기록을 본다. git replace 와 grafts 는 이 컴퓨터에서만 기록을 다르게 보이게 한다.
export GIT_NO_REPLACE_OBJECTS=1
# 쓰지 않는 곳에서도 정하면 git 이 명령마다 경고를 낸다.
[ -s "$(git rev-parse --git-path info/grafts)" ] && export GIT_GRAFT_FILE=/dev/null
cr="$(printf '\r')"
bom="$(printf '\357\273\277')"
# git 이 이름만 내게 한다. 여기서 정하지 않으면 바깥의 같은 이름의 환경 변수가 들어온다.
shape=--name-only

# 푸시가 실제로 가는 원격에 묻는다. git 은 url.*.insteadOf 를 이미 적용한 주소를 주는데, 그대로 넘기면 한 번 더 바꾼다.
# 아무도 쓰지 않는 이름을 그 주소로 바꾸게 하면 한 번만 바뀐다. $1 주소, 나머지는 git 명령
at_remote() {
  url="$1"
  shift
  case "$url" in
    # -c 는 첫 = 에서 이름과 값을 나눈다. 환경 변수로 주는 법은 git 2.31 부터 있다.
    *=*)
      at="${GIT_CONFIG_COUNT:-0}"
      env "GIT_CONFIG_COUNT=$((at + 1))" "GIT_CONFIG_KEY_$at=url.$url.insteadOf" "GIT_CONFIG_VALUE_$at=bcode-push-target:" git "$@" </dev/null
      ;;
    *) git -c "url.$url.insteadOf=bcode-push-target:" "$@" </dev/null ;;
  esac
}

# git 의 비교 명령이 내는 것 가운데 새로 넣거나 고친 비밀 파일의 이름만 낸다.
secrets() {
  [ -s "$names" ] || return 1
  # 셸은 NUL 을 말없이 버려, 망가진 이름을 멀쩡한 이름으로 읽는다.
  tr -d '\000' <"$names" | cmp -s - "$names" || return 1
  set -- "$@" --no-renames --no-abbrev --diff-filter=d "$shape" --
  count=$#
  # 마지막 줄에 줄바꿈이 없으면 read 는 읽고도 실패라고 한다. 편집기가 줄 끝에 붙인 CR 은 이름이 아니다.
  while IFS= read -r name || [ -n "$name" ]; do
    name="${name%"$cr"}"
    name="${name#"$bom"}"
    # 모르는 글자가 섞인 이름은 아무 파일도 잡지 못한다. 조용히 지나가지 않고 멈춘다.
    case "$name" in *[!A-Za-z0-9_.*/-]*) return 1 ;; esac
    [ -z "$name" ] || set -- "$@" ":(top,icase,glob)$name"
  done <"$names"
  # 이름이 하나도 없으면 git 은 모든 파일을 낸다.
  [ $# -gt "$count" ] || return 1
  git -c core.quotePath=false "$@"
}

# 커밋마다 본다. 넣었다가 다음 커밋에서 지운 파일도 기록에 남는다. 병합은 어느 부모에도 없던 것만 본다.
secrets_in() {
  [ -n "$1" ] || return 0
  shown="$(printf '%s\n' "$1" | secrets diff-tree --stdin --root -r -c)" || return 1
  printf '%s\n' "$shown" | awk 'length($0) >= 40 && !/[^0-9a-f]/ { commit = substr($0, 1, 10); next } NF { print commit " " $0 }'
}

# 원격에 없는 것만 본다. 이 컴퓨터가 기억하는 origin/main 은 옛 주소의 것이거나 뒤처졌을 수 있어, 원격이 방금 말한 것($there)만 믿는다.
new_secrets() {
  case "$(git cat-file -t "$1^{}")" in
    commit)
      commits="$(printf '%s\n' "$not_there" | git rev-list --ignore-missing --stdin "$1^{commit}")" || return 1
      secrets_in "$commits"
      ;;
    # 커밋이 아닌 것에 붙인 태그. 파일 하나면 이름이 없어 볼 것이 없다.
    tree)
      inside="$(shape=--raw && secrets diff-tree -r "$(git hash-object -t tree --stdin </dev/null)" "$1^{tree}")" || return 1
      [ -n "$inside" ] || return 0
      # 커밋이 없어 언제 넣었는지 모른다. 내용이 원격에 이미 있는 파일은 뺀다.
      have="$(printf '%s\n' "$tips" | git rev-list --objects --ignore-missing --stdin)" || return 1
      printf '%s\n' "$inside" | while read -r _ _ _ id _ file; do
        printf '%s\n' "$have" | grep "^$id" >/dev/null || printf '%s\n' "$file"
      done
      ;;
    blob) ;;
    *) return 1 ;;
  esac
}

# $1 이유. 없으면 이름 목록이 망가진 것으로 본다.
cannot_look() {
  echo "bcode: 비밀 파일이 들어 있는지 확인하지 못했다." >&2
  echo "${1:-$names 가 없거나 망가졌을 수 있다. Claude 에게 '커밋 전 검사를 다시 설치해 줘'라고 말한다.}" >&2
  failed "비밀 파일 검사"
}

# 셸에 붙여 넣어도 그대로인 글
quoted() {
  printf '%s\n' "$1" | sed -e "s/'/'\\\\''/g" -e "s/^/'/" -e "s/\$/'/"
}

# $1 의 파일들을 빼는 명령 한 줄. $2 는 어디서 빼는가: staged 는 git add 해 둔 것, commit 은 마지막 커밋도. $3 과 $4 는 검사한 브랜치와 커밋이다. 여기서 다시 읽으면 그 사이 바뀐 것을 가리킬 수 있다. 붙여 넣을 때는 상태가 달라졌을 수 있어, 판단은 모두 아래의 take-out 이 그때 한다.
take_out() {
  if printf '%s\n' "$1" | grep '^"' >/dev/null; then
    echo "  (이름에 특수 문자가 있는 파일이 있다. Claude 에게 이 화면을 보여 준다.)"
    return
  fi
  printf '  sh "$(git rev-parse --show-toplevel)/.githooks/run.sh" take-out %s %s %s' "$2" "$(quoted "$3")" "$(quoted "$4")"
  printf '%s\n' "$1" | sort -u | while IFS= read -r name; do printf ' %s' "$(quoted "$name")"; done
  echo
}

not_taken() {
  echo "bcode: $1. 바꾼 것은 없다." >&2
  exit 1
}

# take_out 이 안내한 명령. 사람이 붙여 넣는다.
if [ "$stage" = take-out ]; then
  from_commit=""
  [ "$2" != commit ] || from_commit=yes
  branch="$3" commit="$4"
  shift 4
  [ -z "${GIT_INDEX_FILE:-}" ] || not_taken "GIT_INDEX_FILE 로 따로 만든 인덱스를 쓰고 있다. 그 인덱스에서 직접 뺀다"
  gitdir="$(git rev-parse --absolute-git-dir)" || exit 1
  # 끝날 때까지 다른 git add 가 섞이지 않게 git 의 잠금을 쥔다. 잠그지 못하면 커밋도 고치지 않는다.
  real="$gitdir/index" work="$gitdir/bcode-take-out.$$"
  (set -C && : >"$real.lock") 2>/dev/null || not_taken "다른 git 이 이 레포를 고치고 있다. 끝나면 다시 붙여 넣는다. 도는 것이 없으면 $real.lock 을 지운다"
  trap 'rm -f "$real.lock" "$work".*' EXIT
  trap 'exit 1' HUP INT TERM
  # 잠근 뒤에 본다. 먼저 보면 그 사이 브랜치가 바뀔 수 있다.
  now="$(git symbolic-ref -q HEAD || echo HEAD)"
  if [ "$now" != "$branch" ] || [ "$(git rev-parse -q --verify HEAD)" != "$commit" ]; then
    not_taken "그 사이 브랜치나 커밋이 바뀌었다. 다시 커밋하거나 올려서 새로 나온 명령을 쓴다"
  fi
  for name in "$@"; do
    conflict="$(git ls-files -u -- ":(top,literal)$name")" || not_taken "git 이 $name 을 읽지 못했다"
    [ -z "$conflict" ] || not_taken "$name 에 병합 충돌이 있다. 충돌을 먼저 푼다"
  done
  # 폴더에 있는 파일은 건드리지 않는다. git 에만 있는 내용은 먼저 사본을 둔다.
  umask 077
  kept="" seen=""
  for name in "$@"; do
    for from in ${from_commit:+HEAD} :0; do
      id="$(git rev-parse -q --verify "$from:$name")"
      case $? in 0) ;; 1) continue ;; *) not_taken "git 이 $name 을 읽지 못했다" ;; esac
      case "$seen" in *"|$id $name|"*) continue ;; esac
      seen="$seen|$id $name|"
      if [ -f "$name" ] && [ "$(git hash-object -- "$name")" = "$id" ]; then continue; fi
      [ -n "$kept" ] || { mkdir -p "$gitdir/bcode-kept" && kept="$(mktemp -d "$gitdir/bcode-kept/XXXXXX")"; } || not_taken "사본을 둘 폴더를 만들지 못했다"
      copy="$kept/$([ "$from" = HEAD ] && echo HEAD || echo staged)/$name"
      mkdir -p "$(dirname "$copy")" && git cat-file blob "$id" >"$copy" || not_taken "$name 의 사본을 만들지 못했다"
    done
  done
  cp -p "$real" "$work.index" && GIT_INDEX_FILE="$work.index" git update-index --force-remove -- "$@" || not_taken "git add 해 둔 것에서 빼지 못했다"
  new=""
  if [ -n "$from_commit" ]; then
    # 처음 본 그 커밋에서 파일만 뺀 커밋을 따로 만들고, 브랜치가 아직 그 커밋일 때만 바꾼다. --amend 는 그 사이 바뀐 커밋을 고칠 수 있다.
    # 작성자와 글은 그대로 옮긴다. 서명은 내용이 바뀌어 맞지 않으므로 뺀다.
    export GIT_INDEX_FILE="$work.commit"
    git read-tree "$commit" && git update-index --force-remove -- "$@" && tree="$(git write-tree)" || not_taken "커밋을 고치지 못했다"
    unset GIT_INDEX_FILE
    # 빈 줄까지가 머리이고 그 뒤가 글이다. 글은 한 글자도 바꾸지 않는다.
    git cat-file commit "$commit" >"$work.old" && LC_ALL=C sed '/^$/q' "$work.old" >"$work.head" && LC_ALL=C awk -v tree="$tree" '
      NR == 1 { print "tree " tree; next }
      /^gpgsig/ { signature = 1; next }
      signature && /^ / { next }
      { signature = 0; print }' "$work.head" >"$work.new" && size="$(wc -c <"$work.head")" && [ "$size" -gt 0 ] && tail -c "+$((size + 1))" "$work.old" >>"$work.new" && new="$(git hash-object -t commit -w "$work.new")" &&
      # 커밋과 인덱스를 다 바꿀 때까지 멈추라는 신호를 받지 않는다.
      trap '' HUP INT TERM && git update-ref -m "bcode: 비밀 파일을 뺀다" "$branch" "$new" "$commit" || not_taken "커밋을 고치지 못했다"
  fi
  # 같은 커밋에서 새 브랜치를 만드는 것(git switch -c)은 잠가도 막히지 않는다.
  if [ "$(git symbolic-ref -q HEAD || echo HEAD)" != "$branch" ] || ! mv -f "$work.index" "$real"; then
    [ -z "$new" ] || git update-ref -m "bcode: 되돌린다" "$branch" "$commit" "$new" || { echo "bcode: 커밋은 고쳤지만 git add 해 둔 것에서 빼지 못했다. git status 로 확인한다. 고치기 전의 커밋은 $commit 이다." >&2; exit 1; }
    not_taken "git add 해 둔 것에서 빼지 못했다"
  fi
  echo "뺐다. 폴더에 있는 파일은 그대로다. 다시 $([ -n "$from_commit" ] && echo 올린다 || echo 커밋한다)."
  [ -z "$kept" ] || echo "폴더에 없거나 폴더의 것과 다른 내용의 사본을 $kept 에 두었다. 쓸 일이 없으면 지운다."
  exit 0
fi

# $1 찾은 것, $2 빼는 법
stop_if_secret() {
  [ -n "$1" ] || return 0
  echo "bcode: 비밀 파일이 들어 있다. 한 번 올라간 값은 파일을 지워도 기록에 남아 모두 새로 발급해야 한다." >&2
  printf '%s\n' "$1" | sed 's/^/  /' >&2
  echo "$2" >&2
  echo "다시 들어가지 않게 .gitignore 에 적는다. 견본이 필요하면 값을 비워 env.example 로 둔다." >&2
  failed "비밀 파일 검사"
}

# 앞 커밋에 이미 든 것은 여기서 보지 않는다. git 은 커밋을 고쳐 쓰는 중인지(--amend) 알려 주지 않는다. 올릴 때 커밋마다 보므로 그때 막힌다.
if [ "$stage" = pre-commit ]; then
  # 커밋이 하나도 없으면 1, 알아보지 못하면 그보다 크다.
  current="$(git symbolic-ref -q HEAD || echo HEAD)"
  head="$(git rev-parse -q --verify HEAD)"
  case $? in
    0) base="$head" ;;
    1) base="$(git hash-object -t tree --stdin </dev/null)" || cannot_look ;;
    *) cannot_look ;;
  esac
  found="$(secrets diff-index --cached --ita-invisible-in-index "$base")" || cannot_look
  # 병합하는 커밋이면 합치는 쪽에 이미 있던 파일은 뺀다. 저절로 하는 병합은 아직 MERGE_HEAD 가 없고 이름을 환경 변수로 준다.
  for other in $(env | sed -n 's/^GITHEAD_\([0-9a-f]*\)=.*/\1/p') $(cat "$(git rev-parse --git-path MERGE_HEAD)" 2>/dev/null); do
    [ -n "$found" ] || break
    changed="$(secrets diff-index --cached --ita-invisible-in-index "$other")" || cannot_look
    # grep 은 없으면 1, 고장 나면 2 이상이다.
    found="$(printf '%s\n' "$found" | grep -Fx -e "$changed")" || [ $? -eq 1 ] || cannot_look
  done
  way="커밋에서 빼려면 아래를 그대로 붙여 넣고 다시 커밋한다. 폴더에 있는 파일은 그대로 남는다.
$(take_out "$found" staged "$current" "$head")"
  own="따로 만든 인덱스(${GIT_INDEX_FILE:-})로 하는 커밋이다. 그 인덱스에서 이 파일을 빼고 다시 커밋한다."
  # 명령을 붙여 넣는 터미널은 git 이 기본으로 쓰는 인덱스만 안다.
  case "$(basename "${GIT_INDEX_FILE:-index}")" in
    index | index.lock) ;;
    # 파일을 지정한 커밋은 폴더의 것을 다시 담는다. 빼고 같은 명령을 다시 쓰면 또 들어간다.
    next-index-*) way="$way
다시 커밋할 때는 파일이나 폴더를 지정하지 않는다. 넣을 것만 git add 하고 git commit 만 쓴다. 이번에 넣지 않을 것이 이미 git add 되어 있으면 git restore --staged <파일> 로 먼저 뺀다(폴더의 파일은 그대로다)." ;;
    *) way="$own" ;;
  esac
  if [ -n "${GIT_INDEX_FILE:-}" ] && [ "$(cd "$(dirname "$GIT_INDEX_FILE")" && pwd -P)" != "$(cd "$(git rev-parse --git-dir)" && pwd -P)" ]; then
    way="$own"
  fi
  stop_if_secret "$found" "$way"
fi

# 원격의 커밋 가운데 이 컴퓨터에 없는 것이 있으면, 이미 올라간 것인지 알 수 없다. 한 번만 받는다. 브랜치와 태그는 바꾸지 않는다. PR 의 기록은 수천 개일 수 있어 받지 않는다.
receive() {
  [ -z "$received" ] || return 0
  received=1
  # 태그가 수천 개일 수 있어 git 을 한 번만 부른다.
  names_there="$(printf '%s\n' "$there" | grep -v -e '\^{}$' -e '^$' -e 'refs/pull/' -e 'refs/merge-requests/')" || [ $? -eq 1 ] || cannot_look
  known="$(printf '%s\n' "$names_there" | sed -n 's/^\([0-9a-f][0-9a-f]*\).*/\1/p' | git cat-file --batch-check)" || cannot_look "원격에 이미 있는 기록인지 알아보지 못했다. 다시 올린다."
  unseen="$(printf '%s\n' "$known" "$names_there" | awk '$2 == "missing" { missing[$1]; next } NF == 2 && $1 in missing { print $2 }')" || cannot_look
  [ -z "$unseen" ] || at_remote "$address" fetch -q --no-tags --no-recurse-submodules --no-write-fetch-head bcode-push-target: $unseen ||
    cannot_look "올릴 곳의 기록을 받지 못했다. 인터넷 연결과 로그인을 확인하고 다시 올린다."
}

# 원격의 브랜치와 태그에 아직 없는 커밋이면 그 이름을 낸다. PR 에만 있는 커밋은 검사받은 적이 없다.
not_checked() {
  printf '%s\n' "$checked" | git rev-list -n 1 --ignore-missing --stdin "$1"
}

# git 은 pre-push 에 원격 이름과 주소를 넘기고, 올릴 것을 표준 입력으로 준다.
pushing=""
if [ "$stage" = pre-push ] && [ $# -gt 1 ]; then
  # 검사가 도는 사이 다른 브랜치로 옮겨도 처음의 커밋과 견준다.
  pushing="$(git rev-parse -q --verify HEAD)" || pushing=HEAD
  # 한 줄은 "올릴 것 커밋 원격의-ref 원격의-커밋"이다. 올릴 것은 HEAD@{1 day ago} 처럼 공백이 들 수 있어 뒤에서부터 읽고 맨 뒤로 옮긴다. 모르는 꼴은 ? 로 두어 막는다.
  refs="$(sed -e '/^$/d' -e 's/^\(.*\) \([0-9a-f]\{40,\}\) \([^ ]*\) [0-9a-f]\{40,\}$/\2 \3 \1/' -e t -e 's/^/? /')" || cannot_look
  asked="" received="" address="$3"
  # amend 는 지금 브랜치만 옮긴다. 함께 올리는 태그와 다른 브랜치는 옛 커밋에 남는다.
  current="$(git symbolic-ref -q HEAD || echo HEAD)"
  # Git LFS 처럼 레포에서 pre-push 에 더한 명령이 올릴 것을 먼저 읽으면 여기에는 아무것도 오지 않는다. 지금 브랜치를 올린다고 보고 검사한다.
  if [ -z "$refs" ] && grep -Eqv '^(#.*|exec sh "\$\(dirname "\$0"\)/run\.sh" pre-push "\$@")?.?$' .githooks/pre-push; then
    refs="$(git rev-parse HEAD) $current $current" || cannot_look
  fi
  stays="$(printf '%s\n' "$refs" | while read -r sha ref from; do
    case "$sha" in (*[!0]*) ;; (*) continue ;; esac
    [ "$from" = HEAD ] || [ "$from" = "$current" ] || echo "$ref"
  done)"
  while read -r sha ref from; do
    # 브랜치를 지우는 푸시는 0 으로만 된 이름을 준다.
    case "$sha" in *[!0]*) ;; *) continue ;; esac
    if [ -z "$asked" ]; then
      there="$(at_remote "$3" ls-remote bcode-push-target:)" || cannot_look "올릴 곳에 연결하지 못했다. 인터넷 연결과 로그인을 확인하고 다시 올린다."
      # git 에 바로 이어 주면 sed 의 실패가 사라진다.
      tips="$(printf '%s\n' "$there" | sed -n 's/^\([0-9a-f][0-9a-f]*\).*/\1/p')" || cannot_look
      not_there="$(printf '%s\n' "$tips" | sed -n 's/^./^&/p')" || cannot_look
      asked=1
    fi
    found="$(new_secrets "$sha")" || cannot_look
    if [ -n "$found" ]; then
      receive
      found="$(new_secrets "$sha")" || cannot_look
    fi
    if [ -n "$found" ] && [ -s "$(git rev-parse --git-path shallow)" ]; then
      echo "bcode: 얕은 복제(--depth)라 원격에 이미 있는 기록인지 다 알 수 없다. 아래가 내가 넣은 것이 아니면 git fetch --unshallow 로 이력을 받고 다시 올린다." >&2
    fi
    [ -n "$found" ] || continue
    way=""
    last="$(git rev-parse HEAD | cut -c 1-10)"
    if [ -z "$stays" ] && [ "$sha" = "$(git rev-parse HEAD)" ] && ! printf '%s\n' "$found" | grep -v -e "^$last [^\"]" >/dev/null; then
      way="$ref 의 마지막 커밋에 들어 있다. 아래를 그대로 붙여 넣고 다시 올린다. 폴더에 있는 파일과 git add 해 둔 다른 변경은 그대로 남고 올라가지 않는다.
$(take_out "$(printf '%s\n' "$found" | sed 's/^[0-9a-f]* //')" commit "$current" "$sha")"
    else
      way="$ref 에 담긴 기록이라 지우는 커밋을 더해도 남는다. 위에 적힌 커밋을 고쳐야 한다. 익숙하지 않으면 여기서 멈추고 Claude 에게 이 화면을 보여 준다. 직접 하려면 git rebase -i 로 그 커밋에서 git rm --cached <파일> 을 한다. 태그는 지우고 고친 커밋에 다시 붙인다."
    fi
    stop_if_secret "$found" "$way"
  done <<EOF || cannot_look
$refs
EOF
  # 브랜치를 지우거나, 이미 올린 커밋에 태그를 붙이는 푸시는 새로 검사할 코드가 없다. 이 컴퓨터가 기억하는 origin/main 은 옛 주소의 것일 수 있어 원격이 방금 말한 것만 믿는다.
  fresh=0
  while read -r sha _; do
    case "$sha" in *[!0]*) ;; *) continue ;; esac
    checked="$(printf '%s\n' "$there" | sed -n -e 's|^\([0-9a-f]*\)[[:space:]]*refs/heads/.*|^\1|p' -e 's|^\([0-9a-f]*\)[[:space:]]*refs/tags/.*|^\1|p')" || cannot_look
    new="$(not_checked "$sha")" || cannot_look
    [ -n "$new" ] || continue
    # 원격에 이미 있는데 이 컴퓨터가 모르는 것은 아닌지 본다.
    receive
    new="$(not_checked "$sha")" || cannot_look
    [ -n "$new" ] || continue
    fresh=1
    if [ "$(git rev-parse -q --verify "$sha^{tree}")" != "$(git rev-parse -q --verify "HEAD^{tree}")" ]; then
      echo "bcode: 지금 꺼내 둔 커밋이 아닌 것을 올리려 해서 멈췄다. 검사는 지금 폴더에서 한다. 올릴 브랜치를 git switch 로 꺼내고, 하나씩 올린다." >&2
      exit 1
    fi
  done <<EOF || cannot_look
$refs
EOF
  [ "$fresh" = 0 ] && exit 0
  # 폴더에만 있는 파일로 검사를 통과하면 깨진 커밋이 올라간다.
  uncommitted() { git -c core.quotePath=false status --porcelain --untracked-files=normal -- . ':(exclude,glob)**/.DS_Store'; }
  left="$(uncommitted)" || exit 1
  if [ -n "$left" ]; then
    echo "bcode: 커밋하지 않은 파일이 있어 멈췄다. 검사하는 것과 올라가는 것이 달라진다." >&2
    printf '%s\n' "$left" | head -n 10 >&2
    echo "함께 올릴 것이면 커밋하고, 아니면 git stash -u 로 잠시 치우거나 .gitignore 에 적는다." >&2
    exit 1
  fi
fi

# 문서 검사는 폴더가 아니라 만들고 있는 커밋을 본다. git commit -a 는 따로 만든 인덱스를 쓴다.
index=""
if [ "$stage" = pre-commit ] && [ -n "${GIT_INDEX_FILE:-}" ]; then
  case "$GIT_INDEX_FILE" in
    /* | ?:*) index="$GIT_INDEX_FILE" ;;
    *) index="$PWD/$GIT_INDEX_FILE" ;;
  esac
fi

# git 이 훅에 넘긴 GIT_DIR, GIT_INDEX_FILE 이 남으면 테스트가 부르는 git 이 이 레포를 건드린다. 병합하는 동안에는 GITHEAD_<커밋> 도 넘긴다.
unset $(git rev-parse --local-env-vars) $(env | sed -n 's/^\(GITHEAD_[0-9a-f]*\)=.*/\1/p')

step() {
  echo "bcode: $1" >&2
  sh -e .githooks/run.sh step "$2" </dev/null >&2 || failed "$1"
}

# 이 컴퓨터에 설치된 bcode 의 폴더. 없으면 빈 글이다.
plugin="${BCODE_HOME:-}"
if [ -z "$plugin" ]; then
  # 마켓플레이스가 여럿일 수 있어 경로가 아니라 버전으로 가장 높은 것을 고른다.
  plugin="$(ls -d "${CLAUDE_CONFIG_DIR:-$HOME/.claude}"/plugins/cache/*/bcode/*/scripts/git_hooks.sh 2>/dev/null |
    sed 's|.*/bcode/\([^/]*\)/scripts/git_hooks\.sh$|\1 &|' | sort -V | tail -n 1 | cut -d ' ' -f 2-)"
  plugin="${plugin%/scripts/git_hooks.sh}"
fi
install_it="claude plugin marketplace add ghingtae/tool-rust-blueprint-bcode#stable 과 claude plugin install bcode@blueprint 로 설치한다."

structure() {
  echo "bcode: 구조 검사" >&2
  if [ -z "$plugin" ]; then
    echo "bcode: 이 컴퓨터에 bcode 0.2.9 이상이 없어 구조 검사를 하지 못했다." >&2
    # PR 에서 같은 검사를 하는 레포가 아니면 여기가 마지막이다.
    if [ "$stage" = pre-push ] && ! grep -qsE '^[^#]*/tool-rust-blueprint-bcode/\.github/workflows/arch\.yml@' .github/workflows/*; then
      echo "$install_it" >&2
      failed "구조 검사"
    fi
    return
  fi
  # 테스트가 부르는 git 에 새지 않게 이 단계에만 넘긴다.
  BCODE_INDEX="$index" sh "$plugin/scripts/git_hooks.sh" structure </dev/null >&2 || failed "구조 검사"
}

# 기준 파일이 있는 레포만 잰다. 테스트 명령은 보고서를 $BCODE_COVERAGE 폴더에 만든다. 비어 있는 새 폴더라 지난번의 보고서를 읽지 않는다.
coverage_rule=.githooks/coverage.toml
# 만들고 있는 커밋(git 이 부른 푸시는 HEAD)에 든 파일 $1 의 내용 번호. 들어 있지 않으면 빈 글이다. git commit <파일> 과 -a 는 따로 만든 인덱스를 쓴다.
committed() {
  if [ -n "$pushing" ]; then
    git rev-parse -q --verify "$pushing:./$1"
  else
    GIT_INDEX_FILE="${index:-$(git rev-parse --git-path index)}" git rev-parse -q --verify ":./$1"
  fi
}

# 커밋되는 기준과 다른 기준으로 재지 않는다. 고쳐 놓고 git add 하지 않으면 낮춘 기준이 커밋에 보이지 않는다. git diff 는 무시하라고 적어 둔 변경을 말하지 않아 내용을 견준다.
same_as_committed() {
  # 손으로 돌려 보는 것은 커밋도 푸시도 아니다. 설치하고 첫 커밋 전에 그렇게 확인한다.
  [ -n "$pushing$index" ] || return 0
  for file in "$coverage_rule" archcheck.toml; do
    # 링크면 git 에는 가리키는 글이 들어 있다. 링크와 그 끝의 파일이 모두 커밋의 것과 같아야 한다.
    while [ -L "$file" ] && [ -e "$file" ]; do
      to="$(readlink "$file")"
      [ "$(committed "$file")" = "$(printf %s "$to" | git hash-object --stdin)" ] || break
      # 레포 밖의 것은 커밋에 없으므로 아래에서 멈춘다.
      case "$to" in /*) file="$to" ;; *) file="$(dirname "$file")/$to" ;; esac
    done
    [ -L "$file" ] || [ "$(committed "$file")" != "$(git hash-object "$file")" ] || continue
    echo "bcode: $file 의 지금 내용이 커밋에 들어 있지 않다. git add -f $file 로 넣거나 git restore $file 로 되돌린다." >&2
    failed "커버리지"
  done
}

tests() {
  # 기준을 켜기 전에도 준다. 보고서를 만드는 명령부터 넣고 지금 비율을 재기 때문이다.
  # TMPDIR 가 상대 경로여도 하위 프로젝트로 옮겨 간 명령이 같은 폴더를 찾게 한다.
  if BCODE_COVERAGE="$(made="$(mktemp -d)" && cd "$made" && pwd)"; then
    export BCODE_COVERAGE
    trap 'rm -rf "$BCODE_COVERAGE"' EXIT
    trap 'exit 1' HUP INT TERM
  elif [ -e "$coverage_rule" ]; then
    failed "커버리지"
  fi
  if [ ! -e "$coverage_rule" ]; then
    # 지우기만 해서 검사를 끄지 못하게 한다. 끄려면 지운 것을 커밋하는 사람이 이 줄을 본다.
    if [ -n "$(committed "$coverage_rule")" ]; then
      echo "bcode: $coverage_rule 가 지워졌는데 커밋에는 남아 있다. git restore --staged --worktree $coverage_rule 로 되살린다." >&2
      failed "커버리지"
    fi
    step "테스트" run_tests
    return
  fi
  same_as_committed
  step "테스트" run_tests
  echo "bcode: 커버리지" >&2
  # 테스트가 도는 동안 바뀌었을 수 있다.
  same_as_committed
  if [ -z "$plugin" ]; then
    echo "bcode: 이 컴퓨터에 bcode 가 없어 테스트가 덮은 비율을 재지 못했다." >&2
    [ "$stage" = pre-push ] || return 0
    echo "$install_it" >&2
    failed "커버리지"
  fi
  # 보고서 폴더를 스스로 비우는 도구(Vitest)가 있어 하위 폴더를 하나씩 줄 수 있다. 맞는 것이 없으면 무늬가 그대로 남는다.
  set --
  for report in "$BCODE_COVERAGE"/*.info "$BCODE_COVERAGE"/*.json "$BCODE_COVERAGE"/*.xml "$BCODE_COVERAGE"/*/*.info "$BCODE_COVERAGE"/*/*.json "$BCODE_COVERAGE"/*/*.xml; do
    # Vitest 는 잴 코드가 없는 프로젝트에 빈 파일을 만든다. 코드가 있는데 비었으면 보고서에 없는 파일로 드러난다.
    [ ! -f "$report" ] || [ ! -s "$report" ] || set -- "$@" "$report"
  done
  # 설정이 링크면 --config 는 링크가 가리키는 폴더에서 소스를 찾는다. 스스로 찾게 하면 구조 검사와 같은 이 폴더를 읽는다.
  [ -L archcheck.toml ] || set -- --config archcheck.toml "$@"
  "$plugin/bin/bcode" coverage check "$@" </dev/null >&2
  code=$?
  # 0.5.0 까지의 bcode 는 이 명령을 모른다.
  [ "$code" != 2 ] || echo "bcode: 설치된 bcode 가 옛 버전이다. claude plugin update bcode@blueprint 로 올린다." >&2
  [ "$code" = 0 ] || failed "커버리지"
}

structure
step "린트" lint
tests
[ "$stage" = pre-push ] && step "빌드" build
if [ -n "$pushing" ] && [ "$pushing" != "$(git rev-parse -q --verify HEAD || echo HEAD)" ]; then
  echo "bcode: 검사하는 동안 꺼내 둔 커밋이 바뀌었다. 올릴 것을 검사한 것인지 알 수 없다. 올릴 브랜치를 git switch 로 꺼내고, 끝날 때까지 그대로 둔다." >&2
  failed "올릴 커밋 확인"
fi
if [ -n "$pushing" ]; then
  # TMPDIR 가 레포 안이면 이 훅이 만든 보고서도 바뀐 파일로 보인다. 다 읽었으니 먼저 치운다.
  [ -z "${BCODE_COVERAGE:-}" ] || rm -rf "$BCODE_COVERAGE"
  # 도는 동안 저장한 테스트로 통과하면, 올라가는 커밋은 검사하지 않은 것이다.
  left="$(uncommitted)" || failed "올릴 커밋 확인"
  if [ -n "$left" ]; then
    echo "bcode: 검사하는 동안 파일이 바뀌었다. 올라가는 것을 검사한 것인지 알 수 없다." >&2
    printf '%s\n' "$left" | head -n 10 >&2
    echo "고친 것이면 커밋하거나 git stash -u 로 치우고 다시 올린다. 테스트나 빌드가 만든 파일이면 .gitignore 에 적는다." >&2
    failed "올릴 커밋 확인"
  fi
fi
echo "bcode: 모두 통과했다." >&2
