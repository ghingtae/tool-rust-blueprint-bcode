#!/bin/sh
# iOS 앱을 시뮬레이터에 빌드해 켜고, 화면을 찍는다. 화면을 누르는 일은 XCUITest 나 화면 조작 도구가 한다.
# 부를 때마다 쓰고 버리는 기기를 새로 만든다. 사용자나 다른 작업이 쓰는 기기에는 손대지 않는다.
#
#   ios.sh open <프로젝트 폴더> <스킴> [기기 종류] [-- xcodebuild 인자...]   빌드하고, 설치하고, 켠다. 기기 id 와 고른 프로젝트를 낸다
#   ios.sh shot <기기 id> <파일.png>                 지금 화면을 찍는다
#   ios.sh shots <결과.xcresult> <새 폴더>           UI 테스트가 남긴 화면(XCTAttachment)을 이름대로 꺼낸다
#   ios.sh close <기기 id>                           open 이 만든 기기를 끄고 지운다
#
# 빌드 설정과 스킴의 $(이름) 은 부른 셸의 환경 변수를 읽는다. 환경에 있는 이름에 값을 넣으면 xcodebuild 에도 그 값이 가므로,
# 여기서 쓰는 변수는 모두 show_ 로 시작하고 환경은 그대로 둔다. 부른 쪽도 같은 이름을 쓰면 시작하지 않는다.
set -eu

# 기기의 이름은 "bcode show <프로세스>-<시각>" 이다. 사용자가 비슷하게 지은 이름과 겹치지 않게 끝까지 견준다.
show_prefix="bcode show"

die() {
  echo "show: $1" >&2
  exit 1
}

# 사용자가 볼 창을 띄운다. 지금 고른 Xcode 의 것을 경로로 연다. 이름으로 열면 다른 Xcode 의 옛 것이 떴다가 바로 죽을 수 있다.
window() {
  show_apps="$(xcode-select -p)/Applications" show_beside="$(xcode-select -p)/../Applications"
  for show_app in "$show_apps/Simulator.app" "$show_beside/Simulator.app" "$show_beside/DeviceHub.app"; do
    [ -d "$show_app" ] || continue
    show_app="$(CDPATH= cd "$show_app" && pwd -P)"
    # pgrep 은 정규식으로 찾는다. 경로의 괄호와 점을 글자로 본다.
    show_process="$(printf '%s' "$show_app/" | sed 's/[][\.*^$+?(){}|]/\\&/g')"
    case "$show_app" in
      # Xcode 27 부터는 이 앱이 기기의 창을 띄운다. 그냥 열면 마지막에 본 다른 기기가 나온다.
      */DeviceHub.app) open -a "$show_app" "devices://device/open?id=$1" || return 1 ;;
      # 이미 떠 있으면 기기를 고르는 인자가 가지 않아 사용자가 보던 기기의 창이 남는다. 그것을 새 기기의 창이라고 하지 않는다.
      # 1 만 떠 있지 않다는 뜻이다. 목록을 읽지 못한 것(3)은 모르는 것이다.
      *) show_up=0
        pgrep -f "$show_process" >/dev/null || show_up=$?
        [ "$show_up" -eq 1 ] || return 1
        open "$show_app" --args -CurrentDeviceUDID "$1" || return 1 ;;
    esac
    sleep 4
    # 떴다가 죽은 것을 떴다고 하지 않는다.
    pgrep -f "$show_process" >/dev/null
    return
  done
  return 1
}

# 기기 목록. 목록을 내고도 실패로 끝나면 믿지 않는다. 파이프로 바로 넘기면 앞 명령의 실패를 모른다.
devices() {
  show_listed="$(xcrun simctl list devices "$@" -j)" || die "시뮬레이터의 목록을 읽지 못했다"
  printf '%s' "$show_listed"
}

# 만들 기기의 종류와 iOS. 이미 있는 기기 가운데 가장 새 iOS 의 것을 고른다. 종류를 주지 않으면 아이폰이다. 이름은 사용자가 바꿀 수 있어 아이폰인지는 종류로 본다.
kind_of_device() {
  show_known="$(devices available)" || exit 1
  printf '%s' "$show_known" | python3 -I -c '
import json, re, sys
wanted = sys.argv[1]
version = lambda runtime: [int(n) for n in re.findall(r"[0-9]+", runtime.rpartition("iOS")[2])]
found = [(d, runtime) for runtime, all in json.load(sys.stdin)["devices"].items() if "iOS" in runtime for d in all]
# 이름을 바꾼 다른 종류의 기기보다 정말 그 종류인 것이 먼저다.
kind = lambda device: device.get("deviceTypeIdentifier", "").rpartition(".")[2]
spelled = re.sub(r"[^A-Za-z0-9]+", "-", wanted).strip("-")
real = [(d, r) for d, r in found if wanted and kind(d) == spelled]
found = real or [(d, r) for d, r in found if (d["name"] == wanted if wanted else d.get("deviceTypeIdentifier", "").rpartition(".")[2].startswith("iPhone"))]
if found:
    newest = max(version(r) for _, r in found)
    device, runtime = [(d, r) for d, r in found if version(r) == newest][-1]
    print(device["deviceTypeIdentifier"], runtime)' "$1"
}

# 스킴이 실행하는 앱의 빌드 설정 이름과 경로. 한 스킴이 앱을 여럿 빌드하면 고른 프로젝트의 스킴 파일에서 실행 대상을 찾는다.
# 스킴의 Run 에 적힌 실행 인자와 환경 변수는 $3 에 적는다. 빼고 켜면 시험 서버 대신 진짜 서버에 붙을 수 있다.
app_of() {
  python3 -I -c '
import json, os, pathlib, pwd, re, shlex, subprocess, sys, unicodedata
import xml.etree.ElementTree as xml
# Xcode 는 한글 경로를 자모로 풀어서 내기도 한다. 같은 파일을 다른 것으로 보지 않는다.
real = lambda path: unicodedata.normalize("NFC", os.path.realpath(path))
scheme, project = sys.argv[1], pathlib.Path(sys.argv[2])
apps = []
for target in json.load(sys.stdin):
    b = target["buildSettings"]
    # 읽지 못한 타깃을 없는 것으로 보면 다른 앱을 켠다.
    if target.get("error") or not b:
        sys.exit("show: 타깃 " + target["target"] + " 의 빌드 설정을 읽지 못했다: " + str(target.get("error")))
    if b.get("WRAPPER_EXTENSION") == "app":
        apps.append(((target["target"], real(b.get("PROJECT_FILE_PATH", ""))), b))

def projects(node, folder):
    """워크스페이스에 든 프로젝트. 폴더에만 있는 예제 프로젝트는 들지 않는다."""
    for child in node:
        kind, _, where = child.get("location", "group:").partition(":")
        path = pathlib.Path(where) if kind == "absolute" else (project.parent if kind == "container" else folder) / where
        if child.tag == "Group":
            yield from projects(child, path)
        elif path.suffix == ".xcodeproj":
            yield path

def target_of(product, near):
    """타깃의 이름과 그것이 든 프로젝트. 프로젝트를 읽을 수 없으면 이름만 안다. Xcode 는 이름이 아니라 식별자로 타깃을 찾는다. 이름은 타깃을 고친 뒤 옛것이 남아 있기도 하다."""
    where = product.get("ReferencedContainer", "container:").partition(":")[2]
    file = near / where / "project.pbxproj"
    inside = real(file.parent)
    if where and not file.parent.exists():
        sys.exit("show: 스킴의 Run 이 켜는 프로젝트가 없다: " + where + ". 스킴의 Run 에서 앱을 다시 고른다")
    if where.endswith(".xcodeproj") and not file.exists():
        # 브랜치를 옮기면 git 이 모르는 xcuserdata 때문에 빈 폴더가 남는다.
        sys.exit("show: 스킴의 Run 이 켜는 프로젝트에 project.pbxproj 가 없다: " + where + ". 스킴의 Run 에서 앱을 다시 고른다")
    if not file.exists():
        return product.get("BlueprintName"), None
    objects = json.loads(subprocess.run(["plutil", "-convert", "json", "-o", "-", file], check=True, capture_output=True).stdout)["objects"]
    identifier = product.get("BlueprintIdentifier")
    if identifier and identifier not in objects:
        sys.exit("show: 스킴의 Run 이 켜는 타깃 " + str(product.get("BlueprintName")) + " 이 프로젝트에 없다. 지우고 새로 만든 타깃이면 스킴에서 다시 고른다")
    return objects.get(identifier, {}).get("name") or product.get("BlueprintName"), inside

def schemes_in(place):
    for folder in (place / "xcshareddata", place / "xcuserdata" / (pwd.getpwuid(os.getuid()).pw_name + ".xcuserdatad")):
        file = folder / "xcschemes" / (scheme + ".xcscheme")
        # 읽지 못한 스킴을 없는 것으로 보면, 시험 서버를 고르는 실행 설정 없이 앱을 켠다.
        for part in (folder, file.parent, file):
            if os.path.islink(part) and not os.path.exists(part):
                sys.exit("show: 스킴의 링크가 끊어졌다: " + str(part))
        try:
            os.stat(file)
        except (FileNotFoundError, NotADirectoryError):
            continue
        except OSError as why:
            sys.exit("show: 스킴을 읽지 못했다: " + str(why))
        yield xml.parse(file), place.parent

def nested(place):
    """프로젝트 안에 넣은 다른 프로젝트. Xcode 는 그 스킴도 이 프로젝트의 것으로 보인다."""
    file = place / "project.pbxproj"
    if not file.exists():
        return
    objects = json.loads(subprocess.run(["plutil", "-convert", "json", "-o", "-", file], check=True, capture_output=True).stdout)["objects"]
    above = {child: key for key, node in objects.items() for child in node.get("children", [])}
    def where(key):
        node = objects[key]
        base = where(above[key]) if node.get("sourceTree") == "<group>" and key in above else place.parent
        return base / node.get("path", "")
    for node in objects.values():
        for made in node.get("projectReferences", []):
            yield where(made["ProjectRef"])

places = [project]
if project.suffix == ".xcworkspace" and (project / "contents.xcworkspacedata").exists():
    places += projects(xml.parse(project / "contents.xcworkspacedata").getroot(), project.parent)
schemes, seen = [], set()
while places and not schemes:
    # 가까운 것부터 본다. 스킴이 없을 때만 안에 넣은 프로젝트로 내려간다.
    schemes = [found for place in places for found in schemes_in(place)]
    seen.update(map(real, places))
    places = [inner for place in places for inner in nested(place) if real(inner) not in seen]
# 이름이 같은 스킴(공유와 개인) 가운데 Xcode 가 어느 것을 고르는지 알 수 없다. 실행 설정이 다르면 다른 서버에 붙을 수 있어 멈춘다.
# Run 이 없는 것도 다른 것이다.
settings = lambda file: "".join(xml.canonicalize(xml.tostring(run, "unicode"), strip_text=True) for run in file.findall("./LaunchAction"))
if len({settings(file) for file, _ in schemes}) > 1:
    sys.exit("show: 이름이 " + scheme + " 인 스킴이 여럿이고 Run 의 설정이 서로 다르다. 하나의 이름을 바꾼다")
# 빌드한 뒤에 되돌리면 빌드에 쓴 설정을 알 수 없다. 전에 만든 운영용 앱을 켤 수 있다.
if any("xcconfig" in action.get("scriptText", "") for file, _ in schemes for action in file.findall("./BuildAction/PostActions//ActionContent")):
    sys.exit("show: 스킴의 Build Post-action 이 xcconfig 를 바꾼다. 무엇으로 빌드했는지 알 수 없으니 그 동작을 뺀 스킴으로 켠다")
if any(file.find("./LaunchAction/PreActions//ActionContent") is not None for file, _ in schemes):
    print("show: 스킴의 Run 에 Pre-action 이 있는데 돌리지 않는다. 서버를 고르는 것이면 그 앱은 다른 서버에 붙는다", file=sys.stderr)
if apps:
    run = set()
    for file, near in schemes:
        for product in file.findall("./LaunchAction/BuildableProductRunnable/BuildableReference"):
            run.add(target_of(product, near))
        # 다른 것을 켜라고 정한 스킴에서 빌드한 앱을 대신 켜지 않는다.
        if file.find("./LaunchAction/PathRunnable") is not None or file.find("./LaunchAction/RemoteRunnable") is not None:
            sys.exit("show: 스킴 " + scheme + " 의 Run 은 이 프로젝트가 만들지 않는 앱을 켠다. 스킴의 Run 에서 앱을 고른다")
    # 켤 것이 없다고 적은 스킴이다. 스킴 파일이 없는 것(Xcode 가 저절로 만든 스킴)은 앱을 켠다.
    if schemes and not run:
        sys.exit("show: 스킴 " + scheme + " 의 Run 에 켤 앱이 없다. 스킴의 Run 에서 앱을 고른다")
    # 타깃이 다른 앱이 제품 이름은 같을 수 있어 타깃으로 고른다. 다른 프로젝트에 같은 이름의 타깃이 있으면 프로젝트까지 본다.
    if len(run) == 1:
        ((name, inside),) = run
        named = [app for app in apps if app[0][0] == name and inside in (None, app[0][1])]
        # 지운 타깃을 가리키는 스킴도 빌드는 된다. 남은 보조 앱을 대신 켜지 않는다.
        if not named:
            sys.exit("show: 스킴의 Run 이 켜는 타깃 " + str(name) + " 을 스킴이 만들지 않는다" + (" (" + inside + ")" if inside else "") + ". 만드는 앱은 " + ", ".join(sorted(target for (target, _), _ in apps)))
        apps = named
if not apps:
    sys.exit("show: 스킴 " + scheme + " 이 앱을 만들지 않는다")
if len(apps) > 1:
    sys.exit("show: 스킴이 앱을 여럿 만들고 어느 것을 켜는지 알 수 없다: " + ", ".join(sorted(target for (target, _), _ in apps)))
b = apps[0][1]
# 프로젝트에 없는 이름을 주면 Xcode 는 말없이 기본 설정(대개 Release)으로 만든다. 시험용 대신 운영용 앱이 켜진다.
asked = sys.argv[4] or next((run.get("buildConfiguration") for file, _ in schemes for run in file.findall("./LaunchAction")), None)
if asked and asked != b.get("CONFIGURATION"):
    sys.exit("show: 빌드 설정 " + asked + " 이 프로젝트에 없어 Xcode 가 " + str(b.get("CONFIGURATION")) + " 로 만든다. 이름을 확인한다")
# Xcode 처럼 $(이름) 을 빌드 설정의 값으로 바꾼다. 진짜 Xcode 가 만든 xctestrun 과 견준 규칙이다.
# Xcode 는 한글을 자모로, 그림 글자를 둘로 풀어 센다.
units = lambda text: "".join(c if ord(c) < 0x10000 else "??" for c in unicodedata.normalize("NFD", text))
CHANGES = {
    "": str,
    "lower": str.lower,
    "upper": str.upper,
    "identifier": lambda text: re.sub(r"^[0-9]|[^A-Za-z0-9_]", "_", units(text)),
    "c99extidentifier": lambda text: re.sub(r"^[0-9]|\W", "_", text),
    "rfc1034identifier": lambda text: re.sub(r"^[0-9]|[^A-Za-z0-9-]", "-", units(text)),
}

# Xcode 는 아는데 여기서는 하지 못하는 변환.
NOT_KNOWN = {"dir", "file", "base", "suffix", "quote", "standardizepath", "relativeto"}
CLOSES = {"(": ")", "[": "]", "{": "}"}

def parted(text, closes):
    """closes 로 닫힐 때까지를 : 에서 나누고, 남은 글과 함께 낸다. 안에 든 $(URL:lower) 는 나누지 않는다. 보통의 괄호는 글자다."""
    parts, open_ones, before = [""], [closes], ""
    for at, c in enumerate(text):
        if c == open_ones[-1]:
            open_ones.pop()
            if not open_ones:
                return parts, text[at + 1:]
        elif before == "$" and c in CLOSES:
            open_ones.append(CLOSES[c])
        if c == ":" and len(open_ones) == 1:
            parts.append("")
        else:
            parts[-1] += c
        # $$ 는 글자라 다음의 괄호를 열지 않는다.
        before = "" if before == c == "$" else c
    return parts, ""

looking = []
def named(name):
    """프로젝트가 정한 값. 없으면 셸의 환경 변수다(CI 와 xcodebuild 를 부른 셸이 서버를 고르기도 한다). 어디에도 없으면 None 이다."""
    if name == "SDKROOT" and "SDK_NAME" in b:
        # 빌드 설정을 물으면 경로를 내지만, 스킴에는 이름을 넣는다.
        name = "SDK_NAME"
    if name in b:
        return str(b[name])
    if name not in os.environ or name in looking:
        return None
    # 환경 변수의 글에 든 $(이름) 도 바꾼다.
    looking.append(name)
    value = filled(os.environ[name])
    looking.pop()
    return value

def value_of(name, *changes):
    value, spare = named(filled(name)) or "", False
    for change in changes:
        if change.startswith("default="):
            # 기본값을 쓰면 뒤의 변환은 하지 않는다.
            if not value:
                return filled(change[len("default="):])
            spare = True
        elif change in CHANGES:
            value = CHANGES[change](value)
        elif not spare or change.partition("=")[0] in NOT_KNOWN:
            # 기본값의 : 뒤는 변환이 아니라 값의 나머지(`default=http://b`)일 수 있다. Xcode 도 모르는 것은 넘긴다.
            # 기본값과 변환의 값에는 비밀이 있을 수 있어 이름만 말한다. 이름 안에 든 $(이름:default=값) 도 그렇다.
            told = [re.split(r"[=$]", text)[0] + ("$(…)" if "$" in text else "") for text in (name, change)]
            sys.exit("show: 스킴의 실행 설정에 있는 " + told[0] + " 의 " + told[1] + " 를 바꿀 줄 모른다")
    return value

def filled(text):
    done = ""
    while "$" in text:
        before, _, text = text.partition("$")
        done += before
        if text.startswith("$"):
            # $$ 는 글자 $ 다.
            done, text = done + "$", text[1:]
        elif text[:1] in CLOSES:
            parts, text = parted(text[1:], CLOSES[text[0]])
            done += value_of(*parts)
        else:
            # 괄호가 없으면 정한 이름만 바꾼다. 점도 이름의 글자로 본다.
            name = re.match(r"(?:[A-Za-z_][A-Za-z0-9_.]*)?", text)[0]
            value = named(name)
            done, text = done + ("$" + name if value is None else value), text[len(name):]
    return done + text
used = lambda path: [node for node in schemes[0][0].findall("./LaunchAction/" + path) if node.get("isEnabled") == "YES"] if schemes else []
try:
    given = [part for node in used("CommandLineArguments/CommandLineArgument") for part in shlex.split(filled(node.get("argument", "")))]
except ValueError as why:
    sys.exit("show: 스킴의 실행 인자를 읽지 못했다: " + str(why))
values = {node.get("key"): filled(node.get("value", "")) for node in used("EnvironmentVariables/EnvironmentVariable")}
json.dump({"arguments": given, "environment": values}, open(sys.argv[3], "w"))
print(b.get("CONFIGURATION", "") + "\n" + b["TARGET_BUILD_DIR"] + "/" + b["WRAPPER_NAME"])' "$@"
}

# 기기 $1 에서 앱 $2 를 $3 에 적힌 실행 설정으로 켠다. 값에는 비밀이 있을 수 있어 이름만 낸다.
launch() {
  python3 -I -c '
import json, os, subprocess, sys
device, bundle, file = sys.argv[1:]
run = json.load(open(file))
# 셸에 남아 있던 것을 앱에 주지 않는다. 스킴에서 끈 설정이 들어갈 수 있다.
env = {key: value for key, value in os.environ.items() if not key.startswith("SIMCTL_CHILD_")}
env |= {"SIMCTL_CHILD_" + key: value for key, value in run["environment"].items()}
code = subprocess.run(["xcrun", "simctl", "launch", device, bundle, *run["arguments"]], env=env, stdout=sys.stderr).returncode
if code:
    sys.exit(code)
if run["arguments"] or run["environment"]:
    print("실행 설정 인자 " + str(len(run["arguments"])) + "개, 환경 변수 " + (", ".join(run["environment"]) or "없음"))' "$@"
}

# 이 폴더의 $1(xcworkspace 나 xcodeproj). 브랜치를 옮기면 git 이 모르는 xcuserdata 때문에 빈 폴더가 남는데, 그것은 프로젝트가 아니다.
projects_here() {
  show_inside=project.pbxproj
  [ "$1" = xcodeproj ] || show_inside=contents.xcworkspacedata
  for show_file in *."$1"; do
    [ ! -e "$show_file/$show_inside" ] || echo "$show_file"
  done
}

# 스킴 $1 이 든 프로젝트. 워크스페이스가 있으면 그것이 먼저다. 여럿이면 스킴이 든 것을 고르고, 그래도 여럿이면 짐작하지 않는다.
project_with() {
  show_scheme="$1"
  # 하나뿐이면 묻지 않는다. 목록을 읽는 데 오래 걸리기도 한다.
  show_only="$(projects_here xcworkspace; projects_here xcodeproj)"
  case "$show_only" in
    "") die "Xcode 프로젝트가 없다: $PWD" ;;
    *"
"*) ;;
    *) echo "$show_only"; return ;;
  esac
  for show_kind in xcworkspace xcodeproj; do
    show_listing="$(projects_here "$show_kind")"
    show_option=-project
    [ "$show_kind" = xcodeproj ] || show_option=-workspace
    show_has=""
    # 이름에 빈칸이 있을 수 있어 한 줄씩 읽는다.
    while IFS= read -r show_file; do
      [ -n "$show_file" ] || continue
      show_listed="$(xcodebuild "$show_option" "$show_file" -list -json 2>/dev/null)" || die "스킴의 목록을 읽지 못했다: $show_file"
      show_found="$(printf '%s' "$show_listed" | python3 -I -c '
import json, sys, unicodedata
# 한글 이름은 자모로 풀려 있기도 하다.
same = lambda name: unicodedata.normalize("NFC", name)
print("yes" if any(same(sys.argv[1]) == same(name) for part in json.load(sys.stdin).values() for name in part.get("schemes", [])) else "no")' "$show_scheme")" ||
        die "스킴의 목록을 읽지 못했다: $show_file"
      if [ "$show_found" = yes ]; then
        [ -z "$show_has" ] || die "스킴 $show_scheme 이 $show_has 와 $show_file 에 모두 있다. -- $show_option <파일> 로 고른다"
        show_has="$show_file"
      fi
    done <<EOF
$show_listing
EOF
    [ -z "$show_has" ] || { echo "$show_has"; return; }
  done
  die "스킴 $show_scheme 이 든 Xcode 프로젝트가 없다: $PWD"
}

# 지금의 빌드 설정에서 켤 앱($show_app)과 실행 설정($show_work/run.json)을 읽는다.
read_settings() {
  show_settings="$(xcodebuild "$@" -showBuildSettings -json 2>"$show_log" 8<&- 9<&-)" || {
    grep 'error:' "$show_log" | head -n 20 >&2
    die "빌드 설정을 읽지 못했다"
  }
  show_app="$(printf '%s' "$show_settings" | app_of "$show_scheme" "$show_file" "$show_work/run.json" "$show_asked")"
  show_configuration="$(printf '%s\n' "$show_app" | head -n 1)" show_app="$(printf '%s\n' "$show_app" | tail -n +2)"
}

open_app() {
  [ $# -ge 2 ] || die "프로젝트 폴더와 스킴을 적는다"
  [ -z "$show_theirs" ] || die "환경 변수 $show_theirs 를 이 스크립트도 쓴다. 빌드와 앱이 다른 값을 받지 않게, 이름을 바꾸거나 unset 하고 다시 한다"
  CDPATH= cd "$1"
  show_scheme="$2" show_wanted=""
  shift 2
  if [ $# -gt 0 ] && [ "$1" != -- ]; then
    show_wanted="$1"
    shift
  fi
  if [ $# -gt 0 ]; then
    [ "$1" = -- ] || die "xcodebuild 에 넘길 인자는 -- 뒤에 적는다"
    shift
  fi
  show_kind="$(kind_of_device "$show_wanted")"
  [ -n "$show_kind" ] || die "쓸 수 있는 시뮬레이터가 없다${show_wanted:+: $show_wanted}. xcrun simctl list devices available 로 이름을 본다"
  # -- 뒤에 프로젝트를 적었으면 그것을 쓴다.
  show_file="" show_option="" show_asked="" show_before=""
  for show_given in "$@"; do
    case "$show_before" in
      -project | -workspace) show_file="$show_given" show_option="$show_before" ;;
      -configuration) show_asked="$show_given" ;;
    esac
    show_before="$show_given"
  done
  if [ -z "$show_file" ]; then
    show_file="$(project_with "$show_scheme")"
    case "$show_file" in *.xcworkspace) show_option=-workspace ;; *) show_option=-project ;; esac
    set -- "$@" "$show_option" "$show_file"
  fi
  show_chosen="$show_option $(python3 -I -c 'import shlex, sys; print(shlex.quote(sys.argv[1]))' "$show_file")"
  show_name="$show_prefix $$-$(date +%s)"
  # 끝까지 켜지 못했으면 만든 기기를 남기지 않는다. 만드는 도중에 멈춰 id 를 모르면 이름으로 찾는다.
  show_device=""
  show_work="$(mktemp -d)"
  trap 'clear_away "$show_work"; [ -n "$show_device" ] || show_device="$(device_named "$show_name")"; [ -z "$show_device" ] || remove "$show_device"' EXIT
  trap 'exit 1' HUP INT TERM
  show_device="$(xcrun simctl create "$show_name" "${show_kind% *}" "${show_kind#* }")"
  set -- "$@" -scheme "$show_scheme" -destination "id=$show_device"
  show_log="$show_work/log"
  # 잘못 적은 이름을 오래 빌드하기 전에 안다.
  read_settings "$@"
  # 같은 폴더의 프로젝트를 켜는 다른 실행은 만든 앱을 옮길 때까지 기다린다. 워크스페이스와 그 안의 프로젝트는 만든 앱의 자리가 같아, 파일이 아니라 그것이 진짜로 있는 폴더를 잠근다.
  # 있던 폴더를 잠가 남는 파일이 없고, 어떻게 멈춰도 풀린다. 잠근 9번은 xcodebuild 에 주지 않는다. 뒤에 남는 프로그램이 쥐고 있으면 풀리지 않는다.
  # 끝의 '/.' 은 폴더 이름이 줄바꿈으로 끝나도 셸이 지우지 않게 한다.
  # 폴더를 읽을 권한이 없어도 켤 수는 있다. 열지 못하면 잠그는 데서 알린다.
  show_beside="$(python3 -I -c 'import os, sys; print(os.path.dirname(os.path.realpath(sys.argv[1])), end="/.")' "$show_file")"
  if (exec 9<"$show_beside") 2>/dev/null; then exec 9<"$show_beside"; else exec 9<&-; fi
  # 프로젝트도 함께 잠근다. 0.6.1 은 그것만 잠갔고, 폴더는 읽을 수 없어도 프로젝트는 읽을 수 있기도 하다.
  if (exec 8<"$show_file") 2>/dev/null; then exec 8<"$show_file"; else exec 8<&-; fi
  python3 -I -c '
import fcntl, sys
def tell(text):
    print("show: " + text, file=sys.stderr, flush=True)
def lock(held):
    """잠그지 못했으면 그 까닭."""
    try:
        try:
            fcntl.flock(held, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            tell("같은 폴더의 프로젝트를 다른 실행이 빌드하고 있어 끝나기를 기다린다")
            fcntl.flock(held, fcntl.LOCK_EX)
    except OSError as why:
        return why
folder, project = lock(9), lock(8)
if folder and project:
    tell(f"프로젝트를 잠글 수 없어 다른 빌드를 기다리지 않는다. 함께 돌리지 않는다: {folder}")
elif folder:
    tell(f"프로젝트의 폴더를 잠글 수 없어 같은 이름의 프로젝트만 기다린다. 워크스페이스와 그 안의 프로젝트를 번갈아 켜면 기다리지 않는다: {folder}")
elif project:
    tell(f"프로젝트 자체는 잠글 수 없어 0.6.1 이하의 bcode 가 하는 빌드를 기다리지 않는다: {project}")'
  if ! xcodebuild "$@" build >"$show_log" 2>&1 8<&- 9<&-; then
    grep -E 'error:|BUILD FAILED' "$show_log" | head -n 20 >&2
    show_kept="$(mktemp)"
    cp "$show_log" "$show_kept"
    die "빌드가 실패했다. 모든 글은 $show_kept 에 있다"
  fi
  # Xcode 에서 한 빌드도 같은 자리에 쓴다. 그것은 기다리게 할 수 없다. 설정을 다시 읽고 기기가 켜지기를 기다리는 사이 바뀌지 않게 바로 옮겨 둔다.
  show_built="$show_app"
  mkdir "$show_work/app"
  [ ! -d "$show_built" ] || cp -RP "$show_built" "$show_work/app/" || die "만든 앱을 읽지 못했다: $show_built"
  # 빌드가 설정을 바꾸기도 한다(스킴의 Pre-action). 앞서 읽은 값을 주면 시험용 앱이 진짜 서버에 붙을 수 있다.
  read_settings "$@"
  if [ "$show_app" != "$show_built" ] || [ ! -d "$show_work/app/$(basename "$show_app")" ]; then
    # 앞서 옮긴 것은 이번에 만든 앱이 아니다.
    clear_away "$show_work/app"
    mkdir "$show_work/app"
    cp -RP "$show_app" "$show_work/app/" || die "만든 앱을 읽지 못했다: $show_app"
  fi
  exec 8<&- 9<&-
  show_app="$show_work/app/$(basename "$show_app")"
  xcrun simctl boot "$show_device"
  xcrun simctl bootstatus "$show_device" >/dev/null
  # 설정에 적힌 번들 id 는 만들어진 앱의 것과 다르기도 하다.
  show_bundle="$(python3 -I -c 'import plistlib, sys; print(plistlib.load(open(sys.argv[1], "rb"))["CFBundleIdentifier"])' "$show_app/Info.plist")"
  xcrun simctl install "$show_device" "$show_app"
  show_settings="$(launch "$show_device" "$show_bundle" "$show_work/run.json" 2>"$show_log")" || {
    cat "$show_log" >&2
    die "앱을 켜지 못했다"
  }
  echo "기기 $show_device"
  echo "앱 $show_bundle"
  echo "프로젝트 $show_chosen"
  echo "빌드 설정 $show_configuration"
  [ -z "$show_settings" ] || echo "$show_settings"
  if window "$show_device"; then
    echo "창 떴다"
  else
    echo "창 띄우지 못했다. 화면은 찍을 수 있지만 사용자는 직접 눌러 볼 수 없다"
  fi
  trap - EXIT HUP INT TERM
  clear_away "$show_work"
}

shot() {
  [ $# -eq 2 ] || die "기기 id 와 파일 이름을 적는다"
  must_be_ours "$1"
  xcrun simctl io "$1" screenshot --type=png "$2" >/dev/null 2>&1 || die "화면을 찍지 못했다. 기기가 켜져 있는지 본다"
  echo "$2"
}

shots() {
  [ $# -eq 2 ] || die "xcresult 와 꺼낼 폴더를 적는다"
  show_raw="$(mktemp -d)"
  trap 'rm -rf "$show_raw"' EXIT
  xcrun xcresulttool export attachments --path "$1" --output-path "$show_raw" >/dev/null || die "화면을 꺼내지 못했다: $1"
  # 새로 만든 폴더에만 넣는다. 지난번이나 다른 실행의 그림과 섞이면 어느 것이 이번 결과인지 알 수 없다.
  mkdir -p "$(dirname "$2")"
  mkdir "$2" || die "이미 있는 폴더다. 새 폴더를 준다: $2"
  python3 -I -c '
import json, os, re, shutil, sys
raw, out = sys.argv[1:]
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
sys.exit(0 if found else "show: 테스트가 남긴 화면이 없다. XCTAttachment 의 lifetime 을 .keepAlways 로 둔다")' "$show_raw" "$2"
}

# 앱에 읽기만 되는 폴더가 있으면 그대로는 지워지지 않는다. 지우지 못해도 기기는 정리한다.
clear_away() {
  chmod -R u+w "$1" 2>/dev/null || true
  rm -rf "$1" || echo "show: 임시 폴더를 지우지 못했다. 앱의 실행 설정이 남아 있으니 직접 지운다: $1" >&2
}

remove() {
  xcrun simctl shutdown "$1" 2>/dev/null || true
  xcrun simctl delete "$1"
}

device_named() {
  show_known="$(devices)" || exit 1
  printf '%s' "$show_known" | python3 -I -c '
import json, sys
print(next((d["udid"] for found in json.load(sys.stdin)["devices"].values() for d in found if d["name"] == sys.argv[1]), ""))' "$1"
}

must_be_ours() {
  show_known="$(devices)" || exit 1
  printf '%s' "$show_known" | python3 -I -c '
import json, re, sys
prefix, wanted = sys.argv[1:]
name = next((d["name"] for found in json.load(sys.stdin)["devices"].values() for d in found if d["udid"] == wanted), None)
if name is None:
    sys.exit("show: 그런 기기가 없다: " + wanted)
if not re.fullmatch(re.escape(prefix) + " [0-9]+-[0-9]+", name):
    sys.exit("show: open 이 만든 기기가 아니라 손대지 않았다: " + name)' "$show_prefix" "$1"
}

close_device() {
  [ $# -eq 1 ] || die "기기 id 를 적는다"
  must_be_ours "$1"
  remove "$1"
}

# 여기서 쓰는 이름 가운데 부른 쪽의 환경에 있는 것.
show_theirs="$(awk '
  { while (match($0, /show_[a-z_]+/)) { used[substr($0, RSTART, RLENGTH)]; $0 = substr($0, RSTART + RLENGTH) } }
  END { for (name in used) if (name in ENVIRON) { print name; exit } }' "$0")"
show_action="${1:-}"
[ $# -gt 0 ] && shift
case "$show_action" in
  open) open_app "$@" ;;
  shot) shot "$@" ;;
  shots) shots "$@" ;;
  close) close_device "$@" ;;
  *) die "open, shot, shots, close 가운데 하나를 쓴다" ;;
esac
