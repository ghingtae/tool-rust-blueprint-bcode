#!/bin/sh
# iOS 앱을 시뮬레이터에 빌드해 켜고, 화면을 찍는다. 화면을 누르는 일은 XCUITest 나 화면 조작 도구가 한다.
#
#   ios.sh open <프로젝트 폴더> <스킴> [기기 이름] [-- xcodebuild 인자...]   빌드하고, 설치하고, 켠다. 끝에 기기와 앱의 이름을 낸다
#   ios.sh shot <기기 id> <파일.png>                 지금 화면을 찍는다
#   ios.sh shots <결과.xcresult> <폴더>               UI 테스트가 남긴 화면(XCTAttachment)을 이름대로 꺼낸다
#   ios.sh close <기기 id>                           이 스크립트가 켠 기기만 끈다
set -eu
unset CDPATH

die() {
  echo "show: $1" >&2
  exit 1
}

# 내가 켠 기기의 표시. TMPDIR 은 부를 때마다 다를 수 있어 고정된 자리를 쓴다.
mark() { echo "/tmp/bcode-show-$(id -u)-$1"; }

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

# 켜진 기기를 돌리는 프로세스. 켤 때마다 달라진다.
booted_as() { pgrep -f "launchd_sim .*/$1/" || true; }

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
  # 이미 켜 둔 기기가 있으면 그것을 쓴다. 이름을 주면 그 기기다.
  device="$(xcrun simctl list devices available -j | python3 -I -c '
import json, sys
wanted = sys.argv[1]
devices = [d for runtime, found in json.load(sys.stdin)["devices"].items() if "iOS" in runtime for d in found]
if wanted:
    devices = [d for d in devices if wanted in (d["name"], d["udid"])]
else:
    devices = [d for d in devices if d["state"] == "Booted"] or [d for d in devices if d["name"].startswith("iPhone")]
print(next((d["udid"] + " " + d["state"] for d in devices), ""))' "$wanted")"
  [ -n "$device" ] || die "쓸 수 있는 시뮬레이터가 없다${wanted:+: $wanted}. xcrun simctl list devices available 로 이름을 본다"
  state="${device#* }" device="${device%% *}"
  # 확장자가 있는 것 하나만 고른다. 워크스페이스가 있으면 그것이 먼저다.
  for file in *.xcworkspace *.xcodeproj; do [ -e "$file" ] && break; done
  case "$file" in
    *.xcworkspace) set -- "$@" -workspace "$file" ;;
    *) [ -e "$file" ] || die "Xcode 프로젝트가 없다: $PWD"; set -- "$@" -project "$file" ;;
  esac
  set -- "$@" -scheme "$scheme" -destination "id=$device" -configuration Debug
  log="$(mktemp)"
  if ! xcodebuild "$@" build >"$log" 2>&1; then
    grep -E 'error:|BUILD FAILED' "$log" | head -n 20 >&2
    die "빌드가 실패했다. 모든 글은 $log 에 있다"
  fi
  rm -f "$log"
  settings="$(xcodebuild "$@" -showBuildSettings -json 2>/dev/null)"
  app="$(printf '%s' "$settings" | python3 -I -c '
import json, sys
for target in json.load(sys.stdin):
    b = target["buildSettings"]
    if b.get("WRAPPER_EXTENSION") == "app":
        print(b["PRODUCT_BUNDLE_IDENTIFIER"] + " " + b["TARGET_BUILD_DIR"] + "/" + b["WRAPPER_NAME"])
        break')"
  [ -n "$app" ] || die "스킴 $scheme 이 앱을 만들지 않는다"
  id="${app%% *}" path="${app#* }"
  if [ "$state" = Booted ] && [ -e "$(mark "$device")" ] && [ "$(cat "$(mark "$device")")" != "$(booted_as "$device")" ]; then
    # 내가 켠 뒤에 꺼졌다가 다른 사람이 다시 켰다.
    rm -f "$(mark "$device")"
  elif [ "$state" != Booted ]; then
    xcrun simctl boot "$device"
    booted_as "$device" >"$(mark "$device")"
  fi
  xcrun simctl bootstatus "$device" >/dev/null
  xcrun simctl install "$device" "$path"
  xcrun simctl launch --terminate-running-process "$device" "$id" >/dev/null
  echo "기기 $device"
  echo "앱 $id"
  if window "$device"; then
    echo "창 떴다"
  else
    echo "창 띄우지 못했다. 화면은 찍을 수 있지만 사용자는 직접 눌러 볼 수 없다"
  fi
}

shot() {
  [ $# -eq 2 ] || die "기기 id 와 파일 이름을 적는다"
  xcrun simctl io "$1" screenshot --type=png "$2" >/dev/null 2>&1 || die "화면을 찍지 못했다. 기기가 켜져 있는지 본다"
  echo "$2"
}

shots() {
  [ $# -eq 2 ] || die "xcresult 와 꺼낼 폴더를 적는다"
  raw="$(mktemp -d)"
  xcrun xcresulttool export attachments --path "$1" --output-path "$raw" >/dev/null || die "화면을 꺼내지 못했다: $1"
  mkdir -p "$2"
  python3 -I -c '
import json, os, re, shutil, sys
raw, out = sys.argv[1:]
found = 0
for test in json.load(open(os.path.join(raw, "manifest.json"))):
    for shot in test["attachments"]:
        if not shot["exportedFileName"].endswith((".png", ".jpg", ".jpeg", ".heic")):
            continue
        # 도구가 이름 뒤에 _번호_UUID 를 붙인다. / 가 든 이름은 다른 폴더에 쓴다.
        name = re.sub(r"_\d+_[0-9A-F-]{36}(?=\.)", "", shot["suggestedHumanReadableName"]).replace("/", "-")
        shutil.copy(os.path.join(raw, shot["exportedFileName"]), os.path.join(out, name))
        print(os.path.join(out, name))
        found += 1
sys.exit(0 if found else "show: 테스트가 남긴 화면이 없다. XCTAttachment 의 lifetime 을 .keepAlways 로 둔다")' "$raw" "$2"
  rm -rf "$raw"
}

close_device() {
  [ $# -eq 1 ] || die "기기 id 를 적는다"
  if [ ! -e "$(mark "$1")" ] || [ "$(cat "$(mark "$1")")" != "$(booted_as "$1")" ]; then
    echo "이 스크립트가 켠 기기가 아니라 끄지 않았다"
    return
  fi
  xcrun simctl shutdown "$1"
  rm -f "$(mark "$1")"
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
