#!/bin/sh
# 커밋과 푸시 전에 이 컴퓨터에서 검사하게 한다.
#
#   git_hooks.sh install <레포> [--lint 명령] [--test 명령] [--build 명령] [--replace]
#       .githooks/ 를 만들고 켠다. 명령을 주지 않으면 archcheck.toml 의 언어를 보고 정한다. 옵션은 되풀이할 수 있다.
#       이미 있는 commands.sh 는 고치지 않는다.
#   git_hooks.sh on <레포> [--replace]
#       이미 .githooks/ 가 있는 레포를 새로 받았을 때 켠다. 켜는 것은 컴퓨터마다 한 번이다.
#   git_hooks.sh notice      SessionStart 훅. 없거나 꺼져 있으면 알린다.
#   git_hooks.sh structure   지금 폴더의 구조와 문서 검사. .githooks/run.sh 가 부른다.
set -u
# CDPATH 가 있으면 cd 가 옮겨 간 곳을 출력해 $( ) 로 받는 경로가 두 줄이 된다.
unset CDPATH
home="$(cd "$(dirname "$0")/.." && pwd)"
nl='
'
hook_files="pre-commit pre-push pre-merge-commit run.sh commands.sh secret_names.txt coverage.toml .gitattributes"

die() {
  echo "git_hooks: $1" >&2
  exit 1
}

# .githooks/ 가 bcode 의 것인가.
ours() {
  grep -q '^# bcode 가 만든 파일이다' "$1/.githooks/run.sh" 2>/dev/null
}

# git 은 실행 권한이 없는 훅을 말없이 건너뛴다.
runnable() {
  for name in pre-commit pre-push pre-merge-commit; do
    [ -f "$1/.githooks/$name" ] && [ -x "$1/.githooks/$name" ] || return 1
  done
}

# .githooks/ 의 파일 $2 가 bcode 가 만들지 않은 것인가. 0.4.0 까지는 secret_names.txt 를 만들지 않았다.
foreign() {
  [ -e "$1/.githooks/$2" ] || [ -L "$1/.githooks/$2" ] || return 1
  # 커버리지의 기준은 훅이 아니라 사람이 정한 값이다. 훅보다 먼저 적어 두었어도 그대로 쓴다.
  [ "$2" != coverage.toml ] || return 1
  ours "$1" || return 0
  [ "$2" = secret_names.txt ] || return 1
  # 링크에 쓰면 가리키는 파일이 바뀐다.
  [ -L "$1/.githooks/$2" ] || ! grep -q 'secret_names\.txt' "$1/.githooks/run.sh"
}

# git 이 지금 부르는 훅의 이름들.
active_hooks() {
  dir="$(cd "$1" && cd "$(git rev-parse --git-path hooks)" 2>/dev/null && pwd)" || return 0
  for file in "$dir"/*; do
    case "$file" in *.sample) continue ;; esac
    [ -f "$file" ] && [ -x "$file" ] && basename "$file"
  done
  return 0
}

# 이 레포가 이미 쓰는 다른 훅. 없으면 빈 글.
other_hooks() {
  if ! ours "$1"; then
    for name in $hook_files; do
      foreign "$1" "$name" && { echo ".githooks/$name"; return; }
    done
  fi
  path="$(git -C "$1" config core.hooksPath)"
  case "$path" in
    .githooks) return ;;
    ?*) echo "core.hooksPath=$path"; return ;;
  esac
  for name in .husky lefthook.yml lefthook.yaml lefthook.toml lefthook.json .lefthook.yml .lefthook.yaml .lefthook.toml .lefthook.json \
    .pre-commit-config.yaml .pre-commit-config.yml .overcommit.yml; do
    [ -e "$1/$name" ] && { echo "$name"; return; }
  done
  tool="$(grep -oE '"(husky|simple-git-hooks|lint-staged|yorkie)"[[:space:]]*:' "$1/package.json" 2>/dev/null | head -n 1)"
  [ -n "$tool" ] && { echo "package.json 의 ${tool%:}"; return; }
  active_hooks "$1" | head -n 1
}

# archcheck.toml 의 [[root]] 마다 "언어 경로" 한 줄. 모르는 표기가 있으면 그 루트가 조용히 빠지지 않게 실패한다.
roots() {
  LC_ALL=C awk '
    NR == 1 { sub(/^\357\273\277/, "") }
    function flush() { if (inside) { if (lang != "" && path != "") print lang, path; else strange = 1 } lang = ""; path = "" }
    /^[ \t]*\[[^]#]*\\/ { strange = 1 }
    /^[ \t]*\[/ { flush(); inside = ($0 ~ /^[ \t]*\[\[[ \t]*root[ \t]*\]\]/); if (!inside && /root/ && !/^[ \t]*\[[ \t]*root[ \t]*\./) strange = 1; next }
    inside && /^[ \t]*(lang|path)[ \t]*=/ {
      key = $0; sub(/^[ \t]*/, "", key); sub(/[ \t]*=.*/, "", key)
      value = $0; sub(/^[^=]*=[ \t]*/, "", value)
      quote = substr(value, 1, 1); value = substr(value, 2); end = index(value, quote)
      # 뒤에 남은 것이 설명이 아니거나, 셸이 다르게 읽을 글자가 있으면 읽지 못한 것이다.
      if (quote !~ /["\047]/ || !end || substr(value, end + 1) !~ /^[ \t\r]*(#.*)?$/) strange = 1
      value = substr(value, 1, end - 1)
      if (value ~ /[\\"$`]/) strange = 1
      if (key == "lang") lang = value; else path = value
    }
    END { flush(); exit strange }
  ' "$1/archcheck.toml"
}

# 언어 하나의 단계 하나. 첫 줄은 그 언어의 프로젝트 폴더에 있는 파일, 나머지는 그 폴더에서 돌릴 명령이다.
defaults() {
  case "$1:$2" in
    rust:lint) printf '%s\n' Cargo.toml "cargo fmt --all --check" "cargo clippy --workspace --all-targets -- -D warnings" ;;
    rust:test) printf '%s\n' Cargo.toml "cargo test --workspace" ;;
    rust:build) printf '%s\n' Cargo.toml "cargo build --workspace" ;;
    python:lint) printf '%s\n' pyproject.toml "python3 -m ruff check ." ;;
    python:test) printf '%s\n' pyproject.toml "python3 -m pytest" ;;
    python:build) printf '%s\n' pyproject.toml "python3 -m build" ;;
    typescript:lint) printf '%s\n' package.json "npm run lint" ;;
    typescript:test) printf '%s\n' package.json "npm test" ;;
    typescript:build) printf '%s\n' package.json "npm run build" ;;
    java:lint) printf '%s\n' gradlew "./gradlew check -x test" ;;
    java:test) printf '%s\n' gradlew "./gradlew test" ;;
    java:build) printf '%s\n' gradlew "./gradlew assemble" ;;
    kotlin:lint) printf '%s\n' gradlew "./gradlew lint" ;;
    kotlin:test) printf '%s\n' gradlew "./gradlew test" ;;
    kotlin:build) printf '%s\n' gradlew "./gradlew assemble" ;;
    swift:lint) printf '%s\n' Package.swift "swift format lint --strict --recursive Sources" ;;
    swift:test) printf '%s\n' Package.swift "swift test" ;;
    swift:build) printf '%s\n' Package.swift "swift build" ;;
  esac
}

# 커밋하거나 올리면 안 되는 파일의 이름. 원천은 rules.toml 의 보호 목록이다. .claude/settings.json 은 팀이 함께 쓰려고 커밋하는 파일이라 뺀다.
secret_names() {
  awk '
    /^[ \t]*\[/ { inside = ($0 ~ /^\[protected\]/); next }
    inside {
      rest = ""
      # 한 줄에 여러 개일 수 있다. # 뒤는 설명이다.
      while (match($0, /^[^#"]*"[^"]*"/)) {
        name = substr($0, 1, RLENGTH - 1)
        $0 = substr($0, RLENGTH + 1)
        before = name
        sub(/".*/, "", before)
        rest = rest before
        sub(/^[^"]*"/, "", name)
        if (name != "**/.claude/settings.json") print name
        # 훅이 거부할 이름은 여기서 거부한다. 설치한 뒤에는 모든 커밋이 막힌다.
        if (name !~ /^[A-Za-z0-9_.*\/-]+$/ || $0 ~ /^[ \t]*=/) strange = 1
      }
      # 모르는 표기를 건너뛰면 그 이름이 조용히 빠진다. 목록을 만들지 않고 멈춘다.
      sub(/#.*/, "")
      if (rest $0 !~ /^[] \t\r,=[A-Za-z_]*$/) strange = 1
    }
    END { exit strange }
  ' "$home/rules/rules.toml"
}

# 함수 하나를 적는다. $1 함수 이름, $2 단계, $3 직접 준 명령, $4 roots 의 출력
render() {
  echo ""
  echo "$1() {"
  if [ -n "$3" ]; then
    printf '%s\n' "$3" | sed 's/^/  /'
  else
    printf '%s\n' "$4" | while read -r lang path; do
      defaults "$lang" "$2" | {
        read -r marker
        printf '  in_project "%s" %s' "$path" "$marker"
        while read -r line; do printf ' "%s"' "$line"; done
        echo ""
      }
    done
  fi
  echo "}"
}

# --replace 로 꺼지는 훅을 알린다.
turned_off() {
  [ "$(git -C "$1" config core.hooksPath)" = .githooks ] && return
  names="$(active_hooks "$1" | tr '\n' ' ')"
  [ -z "$names" ] && return
  echo "이제 돌지 않는 옛 훅: $names"
  echo "더 필요한 것은 .githooks/ 로 옮긴다. commit-msg 나 Git LFS 의 훅은 --lint, --test, --build 로 옮길 수 없다."
}

# 레포 $1 의 git 폴더. 묻지 못하면 실패한다. cd 에 빈 글을 주면 레포 맨 위를 git 폴더로 안다.
git_dir() {
  dir="$(git -C "$1" rev-parse "$2")" && [ -n "$dir" ] && (cd "$1" && cd "$dir" && pwd)
}

# 비밀 파일 검사가 없는 0.4.0 까지의 훅인가.
outdated() {
  ! grep -q 'secret_names\.txt' "$1/.githooks/run.sh"
}

# 커버리지를 모르는 0.5.0 까지의 훅인가.
without_coverage() {
  ! grep -q 'coverage\.toml' "$1/.githooks/run.sh"
}

# commands.sh($1)의 테스트 명령이 보고서를 만드는가. 설명이나 다른 명령에 적힌 이름은 세지 않는다.
# 함수가 어디서 끝나는지는 셸이 안다. 선언부터 한 줄씩 늘려, 다 된 글이라고 하는 곳까지다.
makes_report() {
  first="$(grep -nE '^[[:space:]]*run_tests[[:space:]]*\([[:space:]]*\)' "$1" | head -n 1 | cut -d: -f1)"
  [ -n "$first" ] || return 1
  end="$first" lines="$(grep -c '' "$1")"
  until sed -n "$first,${end}p" "$1" | sh -n 2>/dev/null; do
    [ "$end" -lt "$lines" ] || return 1
    end=$((end + 1))
  done
  sed -n "$first,${end}p" "$1" | without_comments | grep -q BCODE_COVERAGE
}

# 셸의 설명을 뺀다. 따옴표 안의 # 은 글자다. "$(...)" 안에서는 따옴표를 새로 센다.
# 여러 줄에 걸친 글 안의 따옴표에 속지 않게 줄마다 새로 본다.
without_comments() {
  awk '{
    kept = quote = ""; before = " "; depth = 0
    for (at = 1; at <= length($0); at++) {
      c = substr($0, at, 1)
      if (quote == "" && c == "#" && before ~ /[[:space:];&|()]/) break
      if (c == "\\" && quote != "\047") { kept = kept substr($0, at, 2); at++; before = "x"; continue }
      if (c == "(" && quote != "\047" && (quote == "" || before == "$")) { outer[++depth] = quote; value[depth] = before == "$"; quote = "" }
      else if (c == ")" && quote == "" && depth > 0) {
        # $(uname)#1 의 # 은 이어진 글자고, (true)# 의 # 은 설명이다.
        if (value[depth]) before = "x"; else before = c
        quote = outer[depth--]; kept = kept c; continue
      }
      else if (quote == "" && (c == "\"" || c == "\047")) quote = c
      else if (c == quote) quote = ""
      kept = kept c; before = c
    }
    print kept
  }'
}

# 레포 $1 에 아직 비율을 잴 코드가 없는가. 보고서 없이 재 보면 안다. 읽지 못했으면 있는 것으로 본다.
nothing_to_measure() {
  # 설정이 링크면 --config 는 링크가 가리키는 폴더에서 소스를 찾는다. 그때는 이 폴더에서 스스로 찾게 한다.
  if [ -L "$1/archcheck.toml" ]; then
    (cd "$1" && "$home/bin/bcode" coverage floor </dev/null >/dev/null 2>&1)
  else
    "$home/bin/bcode" coverage floor --config "$1/archcheck.toml" </dev/null >/dev/null 2>&1
  fi
}

# 켜도 이 폴더에서는 다른 설정이 이기는가. 바꾸기 전에 본다. 훅의 자리는 worktree 들이 함께 쓰는 설정이라, 바꿨다가 되돌리면 그 사이 다른 폴더가 켠 것까지 끈다.
can_switch_on() {
  scope="$(git -C "$1" config --show-scope core.hooksPath)"
  [ $? -le 1 ] || die "git 설정을 읽지 못했다. 바꾼 것은 없다"
  case "$scope" in
    *"$(printf '\t').githooks") ;;
    local*)
      # .git/config 가 불러오는(include) 다른 파일의 값이, 새로 적은 것보다 뒤에 있어 이길 수 있다. 사본에 적어 본다.
      shared="$(git_dir "$1" --git-common-dir)" && trial="$(mktemp "$shared/config.XXXXXX")" || die "git 설정의 사본을 만들지 못했다. 바꾼 것은 없다"
      after="$(cp "$shared/config" "$trial" && git -C "$1" config -f "$trial" core.hooksPath .githooks && git -C "$1" config -f "$trial" --includes --show-origin core.hooksPath)"
      code=$?
      rm -f "$trial"
      [ "$code" = 0 ] || die "git 설정을 바꿔 볼 수 없다. 바꾼 것은 없다"
      case "$after" in
        *"$(printf '\t').githooks") ;;
        *) die "git 설정이 불러오는 다른 파일이 훅의 자리를 정해 훅이 켜지지 않는다($after). 그 파일에서 hooksPath 를 지우고 다시 한다. 바꾼 것은 없다" ;;
      esac
      ;;
    worktree* | command*) die "이 폴더에만 적용되는 다른 설정이 먼저라 훅이 켜지지 않는다. git config --worktree core.hooksPath .githooks 를 하고 다시 한다. 바꾼 것은 없다" ;;
  esac
}

# 넣을 파일과 대소문자만 다른 이름이 있으면 멈춘다. macOS 와 Windows 는 둘을 한 파일로 보아, 새 파일이 커밋에 들어가지 않는다.
same_letters() {
  known="$(git -C "$top" ls-files -- ':(top,icase).githooks')" || die "git 인덱스를 읽지 못했다. 바꾼 것은 없다"
  here="$(cd "$top" && ls -A)" || die "$top 을 읽지 못했다. 바꾼 것은 없다"
  inside=""
  [ ! -d "$top/.githooks" ] || inside="$(cd "$top/.githooks" && ls -A | sed 's|^|.githooks/|')" || die ".githooks 를 읽지 못했다. 바꾼 것은 없다"
  other="$(printf '%s\n' "$known" "$here" "$inside" | awk -F/ -v names=" $hook_files " '
    tolower($1) == ".githooks" && ($1 != ".githooks" || ($2 != tolower($2) && index(names, " " tolower($2) " ")))' | sort -u)"
  [ -z "$other" ] || die "대소문자만 다른 이름이 이미 있다($(echo $other)). git mv 로 모두 소문자로 바꿔 커밋하고 다시 한다. 바꾼 것은 없다"
}

switch_on() {
  git -C "$1" config core.hooksPath .githooks || die "git 설정을 바꾸지 못했다"
  echo "켰다. 이제 이 컴퓨터에서 커밋하면 린트와 테스트를, 푸시하면 빌드까지 검사한다."
}

# 옛 파일을 둘 폴더 $old 를 처음 한 번 만든다. worktree 들이 함께 쓰는 자리라 할 때마다 새로 만들어 서로 덮어쓰지 않게 한다.
set_aside() {
  [ -z "$old" ] || return 0
  old="$(git_dir "$top" --git-common-dir)" && old="$old/bcode-old-hooks" &&
    mkdir -p "$old" && old="$(mktemp -d "$old/XXXXXX")" || die "옛 파일을 옮겨 둘 폴더를 만들지 못했다. 쓰던 훅은 그대로다"
}

# git 이 아는 $1 의 내용 이름. 없으면 빈 글이다. 읽지 못한 것을 없다고 보지 않는다.
blob() {
  git -C "$top" rev-parse -q --verify "$1"
  [ $? -le 1 ] || die "git 이 $1 을 읽지 못했다. 바꾼 것은 없다"
}

# 바꿀 파일 "$@" 에 마지막 커밋에도 새 파일에도 없는 내용이 있으면 사본을 둔다. 누가 만든 파일인지는 가리지 않는다.
# 폴더의 것은 <이름>, git add 만 한 것은 <이름>.staged 다.
keep_unsaved() {
  kept=""
  # .githooks 라는 파일로 git add 해 둔 것
  staged="$(blob ":.githooks")" || exit 1
  if [ -n "$staged" ]; then
    set_aside
    git -C "$top" cat-file blob "$staged" >"$old/githooks.staged" || die "git add 한 .githooks 의 사본을 만들지 못했다. 바꾼 것은 없다"
    kept=" githooks.staged"
  fi
  for name in "$@"; do
    path=".githooks/$name"
    last="$(blob "HEAD:$path")" || exit 1
    # 같은 이름의 폴더로 git add 해 둔 것. 파일로 바꾸면 인덱스에서 사라진다.
    inside="$(git -C "$top" ls-files -- "$path/")" || die "git 인덱스를 읽지 못했다. 바꾼 것은 없다"
    if [ -n "$inside" ]; then
      set_aside
      (cd "$top" && git ls-files -z -- "$path/" >"$new/inside" && git checkout-index -z --stdin --prefix="$old/staged/" <"$new/inside") || die "git add 한 $name/ 의 사본을 만들지 못했다. 바꾼 것은 없다"
      kept="$kept staged/$path/"
    fi
    case " $moved " in
      *" $name "*) ;;
      *)
        if [ -L "$top/$path" ] || { [ -f "$top/$path" ] && ! cmp -s "$top/$path" "$new/$name" && ! { [ -n "$last" ] && git -C "$top" cat-file blob "$last" | cmp -s - "$top/$path"; }; }; then
          set_aside
          cp -pPR "$top/$path" "$old/$name" || die "쓰던 $name 의 사본을 만들지 못했다. 바꾼 것은 없다"
          kept="$kept $name"
        fi
        ;;
    esac
    staged="$(blob ":$path")" || exit 1
    # git add -N 만 한 파일은 내용이 비어 있다.
    if [ -z "$staged" ] || [ "$staged" = "$last" ] || [ "$(git -C "$top" cat-file -s "$staged")" = 0 ]; then continue; fi
    git -C "$top" cat-file blob "$staged" >"$new/staged" || die "git add 한 $name 을 읽지 못했다. 바꾼 것은 없다"
    if cmp -s "$new/staged" "$new/$name" || { [ ! -L "$top/$path" ] && cmp -s "$new/staged" "$top/$path"; }; then continue; fi
    set_aside
    cp "$new/staged" "$old/$name.staged" || die "git add 한 $name 의 사본을 만들지 못했다. 바꾼 것은 없다"
    kept="$kept $name.staged"
  done
  [ -z "$kept" ] || echo "커밋하지 않은 내용의 사본을 $old 에 두었다:$kept"
}

# 새로 만들 훅을 $hooks 에, 레포에서 고쳐 손대지 않을 훅을 $edited 에 둔다. Git LFS 처럼 commands.sh 로 옮길 수 없는 명령은 훅에 바로 넣는다.
# 검사(run.sh)를 부르지 않게 고친 것은 그대로 두면 검사가 돌지 않는다. 사본을 두고 새로 만든다.
keep_edited() {
  hooks="" edited=""
  for name in pre-commit pre-push pre-merge-commit; do
    mine="$top/.githooks/$name"
    if ours "$top" && [ -f "$mine" ] && [ ! -L "$mine" ]; then
      # Windows 에서 받은 파일은 줄 끝에 CR 이 있다.
      tr -d '\r' <"$mine" >"$new/mine" || die "쓰던 $name 을 읽지 못했다. 바꾼 것은 없다"
      # pre-merge-commit 은 run.sh 에 pre-commit 을 시킨다.
      stage="${name%pre-merge-commit}"
      if cmp -s "$new/mine" "$new/$name"; then
        :
      elif grep -Eq "^[^#]*run\.sh[\"']? [\"']?${stage:-pre-commit}" "$new/mine"; then
        edited="$edited $name"
        echo "$name: 이 레포에서 고친 것이라 그대로 두었다."
        continue
      else
        set_aside
        cp -p "$mine" "$old/$name" || die "쓰던 $name 의 사본을 만들지 못했다. 바꾼 것은 없다"
        echo "$name: 검사를 부르지 않아 새로 만들었다. 쓰던 것의 사본은 $old/$name 에 있다. 더 필요한 명령이 있으면 새 파일에 옮긴다."
      fi
    fi
    hooks="$hooks $name"
  done
}

# 바꾸다 멈추면 쓰던 훅으로 되돌린다. setup 이 끝날 때 늘 부른다.
put_back() {
  if [ -n "$swapping" ]; then
    for name in $hook_files; do
      # 바꾸지 않은 파일은 그 사이 사용자가 고쳤을 수 있어 건드리지 않는다.
      case " $changing " in *" $name "*) ;; *) continue ;; esac
      # 새 파일이 옮겨지지 않고 남아 있으면 바꾸지 못한 것이다.
      [ ! -e "$new/$name" ] || [ ! -e "$top/.githooks/$name" ] || continue
      rm -rf "$top/.githooks/$name"
      [ -e "$new/before/$name" ] || [ -L "$new/before/$name" ] || continue
      mv "$new/before/$name" "$top/.githooks/$name" || { echo "git_hooks: 쓰던 $name 을 되돌리지 못했다. 사본은 $new/before 에 있다" >&2; return; }
    done
    # 잠금을 쥔 채라 그 사이 다른 git 이 바꾼 것은 없다.
    if [ -n "$added" ]; then
      if [ -f "$new/before/index" ]; then mv -f "$new/before/index" "$index"; else rm -f "$index"; fi ||
        { echo "git_hooks: git add 해 둔 것을 되돌리지 못했다. 사본은 $new/before/index 에 있다" >&2; return; }
    fi
    echo "git_hooks: 쓰던 훅으로 되돌렸다" >&2
  fi
  [ -z "$new" ] || rm -rf "$new"
  [ -z "$locked" ] || rm -f "$index.lock"
}

# 지금 브랜치와 커밋. 브랜치 없이 꺼낸 커밋이거나 아직 커밋이 없으면 1 로 끝나 한쪽만 나온다. 그보다 큰 값은 묻지 못한 것이다.
checked_out() {
  git -C "$top" symbolic-ref -q HEAD
  [ $? -le 1 ] || return 1
  git -C "$top" rev-parse -q --verify HEAD
  [ $? -le 1 ]
}

# git 이 쓰는 잠금을 쥔다. 설치하는 사이 git add, 브랜치 바꾸기, 다른 설치가 섞이지 않는다.
# 레포를 보기 전에 부른다. 먼저 보면 그 사이 브랜치가 바뀌어, 거기 있는 훅을 묻지 않고 바꾼다.
lock() {
  [ -z "${GIT_INDEX_FILE:-}" ] || die "GIT_INDEX_FILE 이 설정돼 있다. 풀고 다시 한다. 바꾼 것은 없다"
  index="$(git_dir "$top" --git-dir)" || die "git 폴더를 찾지 못했다. 바꾼 것은 없다"
  index="$index/index"
  # git 은 링크가 가리키는 파일을 잠근다. 여기서 쥐는 잠금과 달라 서로 막지 못한다.
  [ ! -L "$index" ] || die "$index 가 링크다. 진짜 파일로 바꾸고 다시 한다. 바꾼 것은 없다"
  (set -C && : >"$index.lock") 2>/dev/null || die "git 이나 다른 설치가 이 레포를 고치고 있다. 끝나면 다시 한다. 도는 것이 없으면 $index.lock 을 지운다. 바꾼 것은 없다"
  new="" swapping="" added="" locked=1
  trap put_back EXIT
  trap 'exit 1' HUP INT TERM
  started="$(checked_out)" || die "지금 브랜치를 알 수 없다. 바꾼 것은 없다"
}

setup() {
  mode="$1"
  shift
  [ $# -gt 0 ] || die "레포 경로를 적는다"
  repo="$1"
  shift
  lint="" test="" build="" replace=0
  while [ $# -gt 0 ]; do
    case "$1" in
      --replace) replace=1; shift; continue ;;
      --lint | --test | --build) [ "$mode" = install ] && [ $# -gt 1 ] || die "$1 을 쓸 수 없다" ;;
      *) die "모르는 옵션이다: $1" ;;
    esac
    case "$1" in
      --lint) lint="$lint${lint:+$nl}$2" ;;
      --test) test="$test${test:+$nl}$2" ;;
      --build) build="$build${build:+$nl}$2" ;;
    esac
    shift 2
  done
  top="$(git -C "$repo" rev-parse --show-toplevel 2>/dev/null)" || die "$repo 는 git 레포가 아니다. git init 을 먼저 한다"
  [ "$mode" = on ] || lock
  other="$(other_hooks "$top")"
  if [ -n "$other" ] && [ "$replace" = 0 ]; then
    die "이 레포는 이미 다른 훅을 쓴다($other). 그 훅이 하던 일을 --lint, --test, --build 로 옮기고 --replace 를 붙인다. 옛 훅은 지우지 않고 끄기만 한다"
  fi
  if [ "$mode" = on ]; then
    ours "$top" || die "$top 에 bcode 의 .githooks/ 가 없다. install 을 쓴다"
    can_switch_on "$top"
    runnable "$top" || (cd "$top/.githooks" && chmod +x pre-commit pre-push pre-merge-commit) && runnable "$top" || die "훅에 실행 권한을 주지 못했다. install 을 다시 돌린다"
    turned_off "$top"
    switch_on "$top"
    return
  fi
  [ -f "$top/archcheck.toml" ] || die "$top 에 archcheck.toml 이 없다. new 스킬로 먼저 만든다"
  found="$(roots "$top")" && [ -n "$found" ] || die "archcheck.toml 에서 [[root]] 의 path 와 lang 을 모두 읽지 못했다. [[root]] 아래에 path = \"...\" 와 lang = \"...\" 를 한 줄씩 적는다. 바꾼 것은 없다"
  if ours "$top" && [ -f "$top/.githooks/commands.sh" ] && [ -n "$lint$test$build" ]; then
    die ".githooks/commands.sh 가 이미 있다. 명령은 그 파일에서 고친다"
  fi
  ignored="$(git -C "$top" check-ignore .githooks/pre-commit .githooks/pre-push .githooks/pre-merge-commit .githooks/run.sh .githooks/commands.sh .githooks/secret_names.txt .githooks/.gitattributes)"
  # 무시하는 것이 없으면 1, 확인하지 못하면 그보다 크다.
  case $? in
    0) die ".gitignore 가 다음을 무시하게 되어 있다. 그 줄을 지우거나 !.githooks/* 를 더하고 다시 한다: $(echo $ignored)" ;;
    1) ;;
    *) die ".gitignore 가 훅을 무시하는지 확인하지 못했다. 바꾼 것은 없다" ;;
  esac
  list="$(secret_names)" && [ -n "$list" ] || die "비밀 파일의 이름 목록을 만들지 못했다. 바꾼 것은 없다"
  can_switch_on "$top"
  same_letters
  turned_off "$top"
  mkdir -p "$top/.githooks" || die ".githooks 를 만들지 못했다"
  unmerged="$(git -C "$top" ls-files -u -- .githooks)" || die "git 인덱스를 읽지 못했다. 바꾼 것은 없다"
  [ -z "$unmerged" ] || die ".githooks/ 에 병합 충돌이 남아 있다. 어느 쪽을 살릴지 정해 git add 하고 다시 한다. 바꾼 것은 없다"
  # 옛 파일은 커밋에 섞이거나 푸시를 막지 않게 작업 폴더 밖에 둔다. 모두 복사한 뒤에야 지운다. 그 전에 멈추면 쓰던 훅이 그대로다.
  moved=""
  for name in $hook_files; do
    foreign "$top" "$name" && moved="$moved $name"
  done
  for name in $hook_files; do
    # 폴더가 있으면 mv 는 바꾸지 않고 그 안에 넣는다.
    case " $moved " in *" $name "*) ;; *) [ ! -d "$top/.githooks/$name" ] || die ".githooks/$name 자리에 폴더가 있다. 다른 곳으로 옮기고 다시 한다. 바꾼 것은 없다" ;; esac
  done
  old=""
  for name in $moved; do
    set_aside "$name"
    cp -pPR "$top/.githooks/$name" "$old/$name" || die "옛 $name 을 옮기지 못했다. 쓰던 훅은 그대로다"
  done
  # 새 파일을 모두 만든 뒤에 한꺼번에 바꾼다. 만들다 멈추면 쓰던 훅이 그대로다.
  new="$(mktemp -d "$top/.githooks/.new.XXXXXX")" || die ".githooks 에 쓸 수 없다. 바꾼 것은 없다"
  for name in pre-commit pre-push pre-merge-commit run.sh .gitattributes; do
    cp "$home/templates/githooks/$name" "$new/$name" || die "$name 을 만들지 못했다. 바꾼 것은 없다"
  done
  keep_edited
  printf '%s\n' "$list" >"$new/secret_names.txt" || die "비밀 파일의 이름 목록을 만들지 못했다. 바꾼 것은 없다"
  chmod +x "$new/pre-commit" "$new/pre-push" "$new/pre-merge-commit" || die "실행 권한을 주지 못했다. 바꾼 것은 없다"
  made="secret_names.txt .gitattributes"
  if [ -f "$top/.githooks/commands.sh" ] && ours "$top"; then
    echo "commands.sh 는 이미 있어 그대로 두었다."
  else
    {
      echo "# 커밋과 푸시 전에 돌릴 명령. 레포에 맞게 고친다. 한 줄이라도 실패하면 멈춘다."
      echo "# in_project <소스 루트> <파일> <명령>...: 소스 루트에서 위로 올라가며 <파일>이 있는 폴더를 찾아 거기서 명령을 돌린다."
      render lint lint "$lint" "$found"
      render run_tests test "$test" "$found"
      render build build "$build" "$found"
    } >"$new/commands.sh" || die "commands.sh 를 만들지 못했다. 바꾼 것은 없다"
    sh -n "$new/commands.sh" || die "명령을 셸이 읽지 못한다. --lint, --test, --build 를 본다. 바꾼 것은 없다"
    made="$made commands.sh"
  fi
  measure=""
  if [ ! -e "$top/.githooks/coverage.toml" ]; then
    commands="$new/commands.sh"
    unsaved=""
    if [ ! -f "$commands" ]; then
      commands="$top/.githooks/commands.sh"
      # 쓰던 commands.sh 의 고친 내용은 git add 하지 않는다. 기준은 커밋될 명령을 보고 켠다. 폴더의 것만 보면 다른 컴퓨터에서 막힌다.
      if git -C "$top" cat-file blob ":.githooks/commands.sh" >"$new/committed" 2>/dev/null && [ -s "$new/committed" ]; then
        makes_report "$commands" && ! makes_report "$new/committed" && unsaved=1
        commands="$new/committed"
      fi
    fi
    if ! nothing_to_measure "$top"; then
      measure="setup 스킬의 references/coverage.md 대로 지금 비율을 재서 켠다"
    elif [ -n "$unsaved" ]; then
      measure=".githooks/commands.sh 를 git add 하고 install 을 다시 돌린다"
    elif ! makes_report "$commands"; then
      # 보고서를 만들지 않는 명령에 기준만 켜면 첫 코드부터 커밋이 막힌다.
      measure="setup 스킬의 references/coverage.md 대로 테스트 명령이 보고서를 만들게 하고 install 을 다시 돌린다"
    elif git -C "$top" check-ignore -q .githooks/coverage.toml; then
      measure=".gitignore 가 .githooks/coverage.toml 을 무시하지 않게 고치고 install 을 다시 돌린다"
    else
      # 코드가 없는 새 레포는 처음부터 기준을 지킨다. 이미 있는 코드에 기준을 바로 대면 아무도 커밋하지 못한다.
      cp "$home/templates/githooks/coverage.toml" "$new/coverage.toml" || die "coverage.toml 을 만들지 못했다. 바꾼 것은 없다"
      made="$made coverage.toml"
    fi
  fi
  keep_unsaved $made run.sh $hooks
  mkdir "$new/before" || die ".githooks 에 쓸 수 없다. 바꾼 것은 없다"
  for name in $hook_files; do
    [ -e "$top/.githooks/$name" ] || [ -L "$top/.githooks/$name" ] || continue
    cp -pPR "$top/.githooks/$name" "$new/before/$name" || die "쓰던 $name 을 복사하지 못했다. 바꾼 것은 없다"
  done
  # git add 는 사본에 하고 마지막에 바꿔 넣는다. 그 전에 멈추면 git add 해 둔 것이 그대로다.
  [ ! -f "$index" ] || cp -p "$index" "$new/index" || die "git 인덱스를 읽지 못했다. 바꾼 것은 없다"
  # 손댄 파일만 적는다. 아직 바꾸지 않은 파일은 그 사이 고쳤을 수 있어 되돌리지 않는다.
  changing="$moved"
  # 인덱스를 따로 쓰는 git(GIT_INDEX_FILE)은 이 잠금에 막히지 않는다. 그 사이 브랜치가 바뀌었으면 앞에서 본 것이 맞지 않는다.
  now="$(checked_out)" && [ "$now" = "$started" ] || die "설치하는 사이 브랜치나 커밋이 바뀌었거나, 그대로인지 확인하지 못했다. 다시 한다. 바꾼 것은 없다"
  swapping=1
  if [ -n "$moved" ]; then
    (cd "$top/.githooks" && rm -rf $moved) || die "옛 파일을 치우지 못했다. 사본은 $old 에 있다"
    echo "옛 파일을 $old 로 옮겨 두었다:$moved"
  fi
  for name in $made run.sh $hooks; do
    changing="$changing $name"
    mv -f "$new/$name" "$top/.githooks/$name" || die "$name 을 바꾸지 못했다. install 을 다시 돌린다"
  done
  # 손대지 않은 훅도 실행 권한은 있어야 돈다. 아직 git 에 없는 것만 새 파일처럼 넣고, 고치고 있는 내용은 git add 하지 않는다.
  for name in $edited; do
    chmod +x "$top/.githooks/$name" || die "$name 에 실행 권한을 주지 못했다"
    tracked="$(git -C "$top" ls-files ".githooks/$name")" && empty="$(git -C "$top" diff-files --name-only --diff-filter=A -- ".githooks/$name")" || die "$name 을 git 이 아는지 확인하지 못했다"
    if [ -z "$tracked" ] || [ -n "$empty" ]; then
      hooks="$hooks $name"
    else
      # --chmod 는 폴더의 내용까지 넣는다. 있던 내용에 권한만 바꾼다.
      staged="$(blob ":.githooks/$name")" && (cd "$top" && GIT_INDEX_FILE="$new/index" git update-index --cacheinfo "100755,$staged,.githooks/$name") || die "git add 를 하지 못했다"
    fi
  done
  # Windows 에서 만들어도 다른 컴퓨터에서 실행할 수 있게 실행 권한을 함께 올린다.
  staged="run.sh $made"
  # 쓰던 commands.sh 에 아직 git add 하지 않은 변경이 있으면 그대로 둔다.
  tracked="$(git -C "$top" ls-files .githooks/commands.sh)" && empty="$(git -C "$top" diff-files --name-only --diff-filter=A -- .githooks/commands.sh)" ||
    die "commands.sh 를 git 이 아는지 확인하지 못했다"
  # git add -N 만 한 파일은 이름만 있고 내용이 없다.
  [ -n "$tracked" ] && [ -z "$empty" ] || case " $staged " in *" commands.sh "*) ;; *) staged="$staged commands.sh" ;; esac
  (
    export GIT_INDEX_FILE="$new/index"
    # 바뀌어도 모른 척하라고 해 둔 파일은 git add 가 말없이 건너뛴다. 풀고 넣은 뒤 정말 들어갔는지 본다.
    executable="$([ -z "$hooks" ] || printf '.githooks/%s ' $hooks)"
    others="$(printf '.githooks/%s ' $staged)"
    cd "$top" && git ls-files -z -- $executable $others >"$new/marked" &&
      git update-index --no-assume-unchanged -z --stdin <"$new/marked" && git update-index --no-skip-worktree -z --stdin <"$new/marked" &&
      { [ -z "$executable" ] || git -c core.ignoreStat=false add --chmod=+x $executable; } && git -c core.ignoreStat=false add $others &&
      git -c core.ignoreStat=false diff-files --quiet -- $executable $others
  ) || die "git add 를 하지 못했다"
  echo "만듦 $top/.githooks/"
  # 여기서부터는 끊기지 않는다. 켜는 것이 마지막이라, 실패하면 앞의 것만 되돌리면 된다.
  trap '' HUP INT TERM
  [ ! -f "$index" ] || cp -p "$index" "$new/before/index" || die "git 인덱스를 읽지 못했다"
  mv -f "$new/index" "$index" || die "git add 를 하지 못했다"
  added=1
  switch_on "$top"
  swapping=""
  rm -f "$index.lock"
  locked=""
  echo "남은 일: sh .githooks/run.sh pre-push 를 돌려 모두 통과하는지 본다."
  [ -z "$measure" ] || echo "남은 일: 이 레포는 아직 테스트가 덮은 비율을 보지 않는다. $measure."
}

notice() {
  top="$(git -C "${CLAUDE_PROJECT_DIR:-.}" rev-parse --show-toplevel 2>/dev/null)" || return 0
  [ -f "$top/archcheck.toml" ] || return 0
  if [ "$(git -C "$top" config core.hooksPath)" = .githooks ] && ours "$top" && runnable "$top"; then
    if outdated "$top"; then
      echo "이 레포의 커밋·푸시 전 검사는 옛 버전이라 비밀 파일이 든 커밋을 막지 못한다. 사용자에게 한 번 알리고, 올려도 된다고 하면 다음을 실행한 뒤 바뀐 .githooks/ 를 커밋한다: sh \"$home/scripts/git_hooks.sh\" install \"$top\""
    elif without_coverage "$top"; then
      echo "이 레포의 커밋·푸시 전 검사는 옛 버전이라 테스트가 코드를 얼마나 덮는지 보지 않는다. 사용자에게 한 번 알리고, 올려도 된다고 하면 다음을 실행한 뒤 바뀐 .githooks/ 를 커밋한다: sh \"$home/scripts/git_hooks.sh\" install \"$top\". 이어서 setup 스킬로 커버리지를 켠다."
    elif [ ! -e "$top/.githooks/coverage.toml" ]; then
      echo "이 레포는 테스트가 코드를 얼마나 덮는지 보지 않는다. 사용자에게 한 번 알리고, 원하면 setup 스킬로 커버리지를 켠다."
    fi
    return 0
  fi
  [ -z "$(other_hooks "$top")" ] || return 0
  if ours "$top" && { outdated "$top" || without_coverage "$top"; }; then
    echo "이 레포의 커밋·푸시 전 검사가 이 컴퓨터에서는 꺼져 있고, 옛 버전이라 켜도 비밀 파일이 든 커밋이나 테스트가 모자란 커밋을 막지 못한다. 사용자에게 알리고, 올려서 켜도 된다고 하면 다음을 실행한 뒤 바뀐 .githooks/ 를 커밋한다: sh \"$home/scripts/git_hooks.sh\" install \"$top\""
  elif ours "$top"; then
    echo "이 레포의 커밋·푸시 전 검사가 이 컴퓨터에서는 꺼져 있다. 사용자에게 알리고, 켜도 된다고 하면 다음을 실행한다: sh \"$home/scripts/git_hooks.sh\" on \"$top\""
  else
    echo "이 레포에는 커밋·푸시 전 검사가 없다. 사용자에게 한 번 알리고, 원하면 setup 스킬로 만든다."
  fi
}

command="${1:-}"
[ $# -gt 0 ] && shift
case "$command" in
  install | on) setup "$command" "$@" ;;
  notice) notice ;;
  structure) "$home/bin/bcode" check && exec "$home/bin/bcode" docs check ;;
  *) die "install, on, notice, structure 가운데 하나를 적는다" ;;
esac
