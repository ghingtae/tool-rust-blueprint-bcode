#!/bin/sh
# iOS 앱을 시뮬레이터에 빌드해 켜고, 화면을 찍는다. 화면을 누르는 일은 XCUITest 나 화면 조작 도구가 한다.
# 부를 때마다 쓰고 버리는 기기를 새로 만든다. 사용자나 다른 작업이 쓰는 기기에는 손대지 않는다.
#
#   ios.sh open <프로젝트 폴더> <스킴> [기기 종류] [-- xcodebuild 인자...]   빌드하고, 설치하고, 켠다. 기기 id 와 고른 프로젝트를 낸다
#   ios.sh shot <기기 id> <파일.png>                 지금 화면을 찍는다
#   ios.sh shots <결과.xcresult> <빈 폴더>           UI 테스트가 남긴 화면(XCTAttachment)을 이름대로 꺼낸다
#   ios.sh close <기기 id>                           open 이 만든 기기를 끄고 지운다
set -eu
unset CDPATH

# 기기의 이름은 "bcode show <프로세스>-<시각>" 이다. 사용자가 비슷하게 지은 이름과 겹치지 않게 끝까지 견준다.
prefix="bcode show"

die() {
  echo "show: $1" >&2
  exit 1
}

# 사용자가 볼 창을 띄운다. 지금 고른 Xcode 의 것을 경로로 연다. 이름으로 열면 다른 Xcode 의 옛 것이 떴다가 바로 죽을 수 있다.
window() {
  apps="$(xcode-select -p)/Applications" beside="$(xcode-select -p)/../Applications"
  for app in "$apps/Simulator.app" "$beside/Simulator.app" "$beside/DeviceHub.app"; do
    [ -d "$app" ] || continue
    app="$(cd "$app" && pwd -P)"
    case "$app" in
      # Xcode 27 부터는 이 앱이 기기의 창을 띄운다. 그냥 열면 마지막에 본 다른 기기가 나온다.
      */DeviceHub.app) open -a "$app" "devices://device/open?id=$1" || return 1 ;;
      *) open "$app" --args -CurrentDeviceUDID "$1" || return 1 ;;
    esac
    sleep 4
    # 떴다가 죽은 것을 떴다고 하지 않는다.
    pgrep -f "$app/" >/dev/null
    return
  done
  return 1
}

# 만들 기기의 종류와 iOS. 이미 있는 기기 가운데 고른다. 종류를 주지 않으면 아이폰이다.
kind_of_device() {
  xcrun simctl list devices available -j | python3 -I -c '
import json, sys
wanted = sys.argv[1]
found = [(d, runtime) for runtime, all in json.load(sys.stdin)["devices"].items() if "iOS" in runtime for d in all]
found = [(d, r) for d, r in found if (d["name"] == wanted if wanted else d["name"].startswith("iPhone"))]
if found:
    print(found[-1][0]["deviceTypeIdentifier"], found[-1][1])' "$1"
}

# 스킴이 실행하는 앱의 "번들 id 경로". 한 스킴이 앱을 여럿 빌드하면 스킴 파일에서 실행 대상을 찾는다.
app_of() {
  python3 -I -c '
import json, pathlib, sys
import xml.etree.ElementTree as xml
scheme, project = sys.argv[1:]
apps = []
for target in json.load(sys.stdin):
    b = target["buildSettings"]
    if b.get("WRAPPER_EXTENSION") == "app":
        apps.append((target["target"], b["PRODUCT_BUNDLE_IDENTIFIER"] + " " + b["TARGET_BUILD_DIR"] + "/" + b["WRAPPER_NAME"]))
if len(apps) > 1:
    run = set()
    # 고른 프로젝트의 스킴을 본다. 워크스페이스의 스킴은 그 안의 프로젝트에 있기도 하다.
    for folder in [project] + ["."] * project.endswith(".xcworkspace"):
        files = [file for file in pathlib.Path(folder).rglob("*.xcscheme") if file.stem == scheme]
        for file in files:
            for product in xml.parse(file).findall("./LaunchAction/BuildableProductRunnable/BuildableReference"):
                run.add(product.get("BlueprintName"))
        if files:
            break
    # 타깃이 다른 앱이 제품 이름은 같을 수 있어 타깃으로 고른다.
    apps = [app for app in apps if app[0] in run] if len(run) == 1 else apps
if not apps:
    sys.exit("show: 스킴 " + scheme + " 이 앱을 만들지 않는다")
if len(apps) > 1:
    sys.exit("show: 스킴이 앱을 여럿 만들고 어느 것을 켜는지 알 수 없다: " + ", ".join(sorted(target for target, _ in apps)))
print(apps[0][1])' "$@"
}

open_app() {
  [ $# -ge 2 ] || die "프로젝트 폴더와 스킴을 적는다"
  cd "$1"
  scheme="$2" wanted=""
  shift 2
  if [ $# -gt 0 ] && [ "$1" != -- ]; then
    wanted="$1"
    shift
  fi
  if [ $# -gt 0 ]; then
    [ "$1" = -- ] || die "xcodebuild 에 넘길 인자는 -- 뒤에 적는다"
    shift
  fi
  kind="$(kind_of_device "$wanted")"
  [ -n "$kind" ] || die "쓸 수 있는 시뮬레이터가 없다${wanted:+: $wanted}. xcrun simctl list devices available 로 이름을 본다"
  # 워크스페이스가 있으면 그것이 먼저다.
  for file in *.xcworkspace *.xcodeproj; do [ -e "$file" ] && break; done
  case "$file" in
    *.xcworkspace) kind_of_file=-workspace ;;
    *) [ -e "$file" ] || die "Xcode 프로젝트가 없다: $PWD"; kind_of_file=-project ;;
  esac
  set -- "$@" "$kind_of_file" "$file"
  chosen="$kind_of_file $(python3 -I -c 'import shlex, sys; print(shlex.quote(sys.argv[1]))' "$file")"
  name="$prefix $$-$(date +%s)"
  # 끝까지 켜지 못했으면 만든 기기를 남기지 않는다. 만드는 도중에 멈춰도 지울 수 있게 id 가 아니라 이름으로 찾는다.
  trap 'made="$(find_device name "$name" udid)"; [ -z "$made" ] || remove "$made"' EXIT
  trap 'exit 1' HUP INT TERM
  device="$(xcrun simctl create "$name" "${kind% *}" "${kind#* }")"
  set -- "$@" -scheme "$scheme" -destination "id=$device" -configuration Debug
  log="$(mktemp)"
  if ! xcodebuild "$@" build >"$log" 2>&1; then
    grep -E 'error:|BUILD FAILED' "$log" | head -n 20 >&2
    die "빌드가 실패했다. 모든 글은 $log 에 있다"
  fi
  rm -f "$log"
  settings="$(xcodebuild "$@" -showBuildSettings -json 2>/dev/null)" || die "빌드 설정을 읽지 못했다"
  app="$(printf '%s' "$settings" | app_of "$scheme" "$file")"
  xcrun simctl boot "$device"
  xcrun simctl bootstatus "$device" >/dev/null
  xcrun simctl install "$device" "${app#* }"
  xcrun simctl launch "$device" "${app%% *}" >/dev/null
  trap - EXIT HUP INT TERM
  echo "기기 $device"
  echo "앱 ${app%% *}"
  echo "프로젝트 $chosen"
  if window "$device"; then
    echo "창 떴다"
  else
    echo "창 띄우지 못했다. 화면은 찍을 수 있지만 사용자는 직접 눌러 볼 수 없다"
  fi
}

shot() {
  [ $# -eq 2 ] || die "기기 id 와 파일 이름을 적는다"
  must_be_ours "$1"
  xcrun simctl io "$1" screenshot --type=png "$2" >/dev/null 2>&1 || die "화면을 찍지 못했다. 기기가 켜져 있는지 본다"
  echo "$2"
}

shots() {
  [ $# -eq 2 ] || die "xcresult 와 꺼낼 폴더를 적는다"
  raw="$(mktemp -d)"
  trap 'rm -rf "$raw"' EXIT
  xcrun xcresulttool export attachments --path "$1" --output-path "$raw" >/dev/null || die "화면을 꺼내지 못했다: $1"
  mkdir -p "$2"
  python3 -I -c '
import json, os, re, shutil, sys
raw, out = sys.argv[1:]
# 지난번의 그림과 섞이면 어느 것이 이번 결과인지 알 수 없다.
if os.listdir(out):
    sys.exit("show: 폴더가 비어 있지 않다. 새 폴더를 준다: " + out)
found = False
for test in json.load(open(os.path.join(raw, "manifest.json"))):
    for shot in test["attachments"]:
        if not shot["exportedFileName"].endswith((".png", ".jpg", ".jpeg", ".heic")):
            continue
        # 도구가 이름 뒤에 _번호_UUID 를 붙인다. / 가 든 이름은 다른 폴더에 쓴다.
        name = re.sub(r"_\d+_[0-9A-F-]{36}(?=\.)", "", shot["suggestedHumanReadableName"]).replace("/", "-")
        stem, end = os.path.splitext(name)
        # 여러 테스트가 같은 이름을 쓰면 번호를 붙인다. 덮어쓰면 실패한 화면이 사라질 수 있다.
        # 같은 이름인지는 파일시스템이 안다. macOS 는 Home.png 와 home.png 를 같은 파일로 본다.
        number = 1
        while True:
            try:
                with open(os.path.join(out, name), "xb") as to, open(os.path.join(raw, shot["exportedFileName"]), "rb") as made:
                    shutil.copyfileobj(made, to)
                break
            except FileExistsError:
                number += 1
                name = f"{stem} ({number}){end}"
        found = True
        print(os.path.join(out, name))
sys.exit(0 if found else "show: 테스트가 남긴 화면이 없다. XCTAttachment 의 lifetime 을 .keepAlways 로 둔다")' "$raw" "$2"
}

remove() {
  xcrun simctl shutdown "$1" 2>/dev/null || true
  xcrun simctl delete "$1"
}

# 값이 $2 인 기기를 찾아 $3 을 낸다. 없으면 빈 글이다.
find_device() {
  xcrun simctl list devices -j | python3 -I -c '
import json, sys
key, value, wanted = sys.argv[1:]
print(next((d[wanted] for found in json.load(sys.stdin)["devices"].values() for d in found if d[key] == value), ""))' "$@"
}

must_be_ours() {
  name="$(find_device udid "$1" name)"
  [ -n "$name" ] || die "그런 기기가 없다: $1"
  python3 -I -c 'import re, sys; sys.exit(not re.fullmatch(sys.argv[1] + " [0-9]+-[0-9]+", sys.argv[2]))' "$prefix" "$name" ||
    die "open 이 만든 기기가 아니라 손대지 않았다: $name"
}

close_device() {
  [ $# -eq 1 ] || die "기기 id 를 적는다"
  must_be_ours "$1"
  remove "$1"
}

action="${1:-}"
[ $# -gt 0 ] && shift
case "$action" in
  open) open_app "$@" ;;
  shot) shot "$@" ;;
  shots) shots "$@" ;;
  close) close_device "$@" ;;
  *) die "open, shot, shots, close 가운데 하나를 쓴다" ;;
esac
