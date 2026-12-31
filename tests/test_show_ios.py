"""show 스킬의 ios.sh 가 남의 기기와 앱을 건드리지 않는지 가짜 xcrun, xcodebuild 로 확인한다."""

import contextlib
import fcntl
import json
import os
import plistlib
import pwd
import re
import shlex
import shutil
import signal
import subprocess
import tempfile
import time
import unicodedata
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[1] / "skills/show/scripts/ios.sh"

# 부른 명령을 적고, 기기 목록을 파일로 흉내 낸다. FAIL 에 적은 명령은 실패한다.
XCRUN = """#!/usr/bin/env python3
import json, os, sys
home = os.environ["FAKE"]
args = sys.argv[1:]
open(home + "/log", "a").write(" ".join(args) + "\\n")
devices = json.load(open(home + "/devices"))
if args[1] == os.environ.get("FAIL"):
    sys.exit("fail")
if args[:2] == ["simctl", "list"]:
    runtimes = os.environ.get("RUNTIMES", "27-2").split()
    if "available" not in args:
        # 지운 시스템의 기기도 목록에는 남는다.
        runtimes.append("99-0")
    print(json.dumps({"devices": {"com.apple.CoreSimulator.SimRuntime.iOS-" + r: devices for r in runtimes}}))
    if os.environ.get("BROKEN"):
        sys.exit(9)
elif args[1] == "create":
    for left in ("/installed", "/booted"):
        if os.path.exists(home + left):
            os.remove(home + left)
    devices.append({"udid": "NEW", "name": args[2], "deviceTypeIdentifier": args[3]})
    json.dump(devices, open(home + "/devices", "w"))
    if os.environ.get("STOP"):
        os.kill(os.getppid(), 15)
    if os.environ.get("STOP") == "아이디를 내기 전":
        sys.exit(1)
    print("NEW")
elif args[1] == "boot":
    open(home + "/booted", "w").write("켜는 중")
elif args[1:] == ["bootstatus", "NEW"]:
    if not os.path.exists(home + "/booted"):
        sys.exit("not booting")
    open(home + "/booted", "w").write("켜짐")
    if os.environ.get("OTHER") == "켜는 사이":
        # 기기가 켜지는 사이 다른 실행이 같은 자리에 빌드한다.
        import plistlib
        plistlib.dump({"CFBundleIdentifier": "org.Other"}, open(home + "/build path/Main/Main.app/Info.plist", "wb"))
elif args[1] in ("install", "launch") and not (os.path.exists(home + "/booted") and open(home + "/booted").read() == "켜짐"):
    sys.exit("not booted")
elif args[1] == "launch":
    # 설치하지 않은 앱은 켜지지 않는다.
    if not os.path.exists(home + "/installed") or open(home + "/installed").read() != args[3]:
        sys.exit("not installed")
    child = {k: v for k, v in os.environ.items() if k.startswith("SIMCTL_CHILD_")}
    json.dump([args[4:], child], open(home + "/launched", "w"))
elif args[1] == "io" and args[3:5] == ["screenshot", "--type=png"] and len(args) == 6:
    open(args[-1], "w").write("그림")
elif args[1] == "install":
    import plistlib
    open(home + "/installed", "w").write(plistlib.load(open(args[3] + "/Info.plist", "rb"))["CFBundleIdentifier"])
elif args[1] == "delete":
    devices = [d for d in devices if d["udid"] not in args[2:]]
elif args[:3] == ["xcresulttool", "export", "attachments"]:
    out = args[args.index("--output-path") + 1]
    kind = os.environ.get("KIND", "png")
    names = ["Home_0_" + "A" * 8 + "-0000-0000-0000-" + n * 12 + "." + kind for n in "12"]
    for n, name in enumerate(names):
        open(f"{out}/{n}.{kind}", "w").write(str(n))
    # 로그도 첨부로 남는다.
    open(f"{out}/log.txt", "w").write("로그")
    log = {"exportedFileName": "log.txt", "suggestedHumanReadableName": "log.txt"}
    shots = [{"exportedFileName": f"{n}.{kind}", "suggestedHumanReadableName": name} for n, name in enumerate(names)]
    if os.environ.get("EMPTY"):
        shots = []
    if os.environ.get("CASE"):
        shots[1]["suggestedHumanReadableName"] = names[1].replace("Home", "home")
    shots.append(log)
    # 한 테스트가 여러 장을 남기기도 한다.
    tests = [{"attachments": shots}] if os.environ.get("ONE_TEST") else [{"attachments": [shot]} for shot in shots]
    json.dump(tests, open(out + "/manifest.json", "w"))
    if os.environ.get("BROKEN_EXPORT"):
        sys.exit(9)
elif args[1] != "shutdown":
    sys.exit("모르는 명령: " + " ".join(args))
json.dump(devices, open(home + "/devices", "w"))
"""
XCODEBUILD = """#!/bin/sh
# 빈칸이 든 인자 하나와 인자 둘을 나눠 적는다.
line=""
for fake_given in "$@"; do
  case "$fake_given" in *" "*) fake_given="'$fake_given'" ;; esac
  line="$line${line:+ }$fake_given"
done
echo "$line" >> "$FAKE/builds"
env > "$FAKE/environment $(($(wc -l < "$FAKE/builds")))"
case "$*" in
  *-showBuildSettings*)
    # 설정을 다시 읽는 사이 다른 실행이 같은 자리에 빌드한다.
    if [ "$OTHER" = "읽는 사이" ] && [ -e "$FAKE/build path/Main" ]; then cp "$FAKE/made/Other/Other.app/Info.plist" "$FAKE/build path/Main/Main.app/Info.plist"; fi
    cat "$FAKE/settings"; [ -z "$BROKEN_SETTINGS" ] || exit 65 ;;
  *"Tools.xcworkspace -list"*) echo '{"workspace": {"schemes": ["Tools"]}}' ;;
  *"Other.xcodeproj -list"*) echo '{"project": {"schemes": ["Other"]}}' ;;
  *-list*) echo '{"project": {"schemes": ["App", "Both"]}}' ;;
  # 빌드해야 앱이 생긴다.
  *" build")
    [ -z "$BROKEN_BUILD" ] || { echo "a.swift:1: error: 틀렸다"; exit 65; }
    # 진짜 xcodebuild 처럼, 같은 자리에 두 빌드가 함께 쓴다.
    if [ -n "$ORDER" ]; then echo 시작 >> "$ORDER"; sleep 1; echo 끝 >> "$ORDER"; fi
    cp -R "$FAKE/made/." "$FAKE/build path"
    [ ! -e "$FAKE/settings after" ] || cp "$FAKE/settings after" "$FAKE/settings" ;;
esac
"""


class ShowIos(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name)
        self.project = self.home / "내 앱"
        self.schemes = self.project / "App.xcodeproj/xcshareddata/xcschemes"
        self.schemes.mkdir(parents=True)
        self.add_project("App.xcodeproj")
        (self.home / "bin").mkdir()
        (self.home / "build path").mkdir()
        for name, text in {"xcrun": XCRUN, "xcodebuild": XCODEBUILD, "xcode-select": '#!/bin/sh\necho "$FAKE/no/Developer"\n'}.items():
            (self.home / "bin" / name).write_text(text)
            (self.home / "bin" / name).chmod(0o755)
        self.theirs = {"udid": "THEIRS", "name": "iPhone 17", "state": "Booted", "deviceTypeIdentifier": "type.iPhone-17"}
        (self.home / "devices").write_text(json.dumps([self.theirs]))
        self.builds("Main")

    def add_project(self, name):
        inside = "contents.xcworkspacedata" if name.endswith(".xcworkspace") else "project.pbxproj"
        (self.project / name).mkdir(exist_ok=True)
        (self.project / name / inside).write_text("<Workspace/>" if name.endswith(".xcworkspace") else "{ objects = {}; }")

    def builds(self, *apps):
        for app in apps:
            name = "Demo" if len(apps) > 1 else app
            plist = self.home / f"made/{app}/{name}.app/Info.plist"
            plist.parent.mkdir(parents=True, exist_ok=True)
            plist.write_bytes(plistlib.dumps({"CFBundleIdentifier": f"org.{app}"}))
        settings = lambda app: {
            "WRAPPER_EXTENSION": "app",
            "WRAPPER_NAME": f"{app}.app",
            "PRODUCT_BUNDLE_IDENTIFIER": "설정에만 적힌 것",
            "CONFIGURATION": "Staging",
            "PROJECT_FILE_PATH": str(self.project / "App.xcodeproj"),
            "TARGET_BUILD_DIR": f"{self.home}/build path/{app}",
        } | ({"WRAPPER_NAME": "Demo.app"} if len(apps) > 1 else {})
        (self.home / "settings").write_text(json.dumps([{"target": app, "buildSettings": settings(app)} for app in apps]))

    def ios(self, *args, **env):
        # 시험을 돌리는 사람이 CDPATH 를 쓸 수도 있다.
        mine = {name: value for name, value in os.environ.items() if name != "CDPATH"}
        env = mine | {"FAKE": str(self.home), "PATH": f"{self.home}/bin:{os.environ['PATH']}"} | env
        r = subprocess.run(["sh", str(SCRIPT), *args], env=env, capture_output=True, text=True)
        # 성공하든 실패하든, 만들지 않은 기기에는 어떤 명령도 보내지 않는다.
        for line in self.log().splitlines() if (self.home / "log").exists() else []:
            if line.startswith("simctl") and line.split()[1] not in ("list", "create"):
                self.assertEqual("NEW", line.split()[2], line)
                # 지우고 끄는 명령은 기기를 여럿 받는다.
                self.assertTrue(line.split()[1] not in ("shutdown", "delete") or len(line.split()) == 3, line)
            if line.startswith("simctl launch") and r.returncode == 0 and args[0] == "open":
                ran = line.split()[3]
        if args[0] == "open" and r.returncode == 0:
            self.assertEqual((self.home / "installed").read_text(), ran, "설치한 앱을 켠다")
        return r

    def log(self):
        return (self.home / "log").read_text()

    def devices(self):
        return [d["udid"] for d in json.loads((self.home / "devices").read_text())]

    def test_the_app_runs_on_a_device_of_its_own(self):
        r = self.ios("open", str(self.project), "App")
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertIn("기기 NEW\n앱 org.Main\n프로젝트 -project App.xcodeproj\n빌드 설정 Staging\n창 띄우지 못했다", r.stdout)
        self.assertEqual("org.Main", (self.home / "installed").read_text())
        self.assertIn("simctl install NEW ", self.log())
        self.assertEqual([[], {}], json.loads((self.home / "launched").read_text()))
        self.assertNotIn("실행 설정", r.stdout)
        built = (self.home / "builds").read_text().splitlines()
        self.assertEqual("-project App.xcodeproj -scheme App -destination id=NEW build", built[-2])
        self.assertIn("simctl launch NEW org.Main\n", self.log())
        self.assertNotIn("THEIRS", self.log())
        self.assertNotIn("-configuration", (self.home / "builds").read_text(), "빌드 설정은 스킴이 정한다")
        shown = self.home / "화면.png"
        self.assertEqual(0, self.ios("shot", "NEW", str(shown)).returncode)
        self.assertEqual("그림", shown.read_text())
        self.assertIn("simctl io NEW screenshot", self.log())
        self.assertNotEqual(0, self.ios("shot", "NEW", str(shown), FAIL="io").returncode)
        self.assertNotEqual(0, self.ios("close", "NEW", FAIL="delete").returncode, "지우지 못한 것을 지웠다고 하지 않는다")
        self.assertEqual(0, self.ios("close", "NEW", FAIL="shutdown").returncode, "이미 꺼진 기기도 지운다")
        self.assertEqual(["THEIRS"], self.devices())
        touched = [line.split()[1:3] for line in self.log().splitlines() if line.split()[1] not in ("list", "create")]
        self.assertEqual({"NEW"}, {device for _, device in touched}, "켜고 끄는 것까지 만든 기기에만 한다")
        self.assertLessEqual({"boot", "bootstatus", "install", "launch", "io", "shutdown", "delete"}, {step for step, _ in touched})

    def test_the_window_of_the_new_device_is_opened(self):
        # 스크립트는 고른 Xcode 의 Developer 옆 Applications 를 본다.
        app = self.home / "no/Applications/DeviceHub.app"
        app.mkdir(parents=True)
        (self.home / "no/Developer").mkdir()
        for name, text in {"open": 'printf "%s\\n" "$@" > "$FAKE/opened"', "pgrep": '[ -e "$FAKE/opened" ]', "sleep": ":"}.items():
            (self.home / "bin" / name).write_text(f"#!/bin/sh\n{text}\n")
            (self.home / "bin" / name).chmod(0o755)
        r = self.ios("open", str(self.project), "App")
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertNotIn("띄우지 못했다", r.stdout)
        self.assertEqual(["-a", str(app.resolve()), "devices://device/open?id=NEW"], (self.home / "opened").read_text().splitlines())

    def test_a_folder_that_a_project_left_is_not_a_choice(self):
        for left in ("Old.xcodeproj", "Old.xcworkspace"):
            (self.project / left / "xcuserdata").mkdir(parents=True)
        r = self.ios("open", str(self.project), "App")
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertIn("프로젝트 -project App.xcodeproj\n", r.stdout)
        self.assertNotIn("-list", (self.home / "builds").read_text(), "하나뿐이면 목록을 읽지 않는다")

    def test_a_project_that_only_left_its_folder_is_told(self):
        (self.project / "Old.xcodeproj/xcuserdata").mkdir(parents=True)
        (self.schemes / "App.xcscheme").write_text(
            '<Scheme><LaunchAction><BuildableProductRunnable><BuildableReference BlueprintIdentifier="OLD" BlueprintName="Main" ReferencedContainer="container:Old.xcodeproj"/></BuildableProductRunnable></LaunchAction></Scheme>'
        )
        r = self.ios("open", str(self.project), "App", "--", "-project", "App.xcodeproj")
        self.assertNotEqual(0, r.returncode)
        self.assertIn("project.pbxproj 가 없다: Old.xcodeproj", r.stderr)

    def test_the_app_gets_what_the_scheme_runs_it_with(self):
        """빼고 켜면 시험 서버 대신 진짜 서버에 붙을 수 있다."""
        (self.schemes / "App.xcscheme").write_text(
            """<Scheme><LaunchAction><BuildableProductRunnable><BuildableReference BlueprintName="Main"/></BuildableProductRunnable>
            <CommandLineArguments><CommandLineArgument argument="-UseMocks 'YES NO'" isEnabled="YES"/><CommandLineArgument argument="-server $(CONFIGURATION)" isEnabled="YES"/><CommandLineArgument argument="-Off" isEnabled="NO"/></CommandLineArguments>
            <EnvironmentVariables><EnvironmentVariable key="API_ENV" value="sandbox-$(CONFIGURATION)" isEnabled="YES"/><EnvironmentVariable key="OFF" value="1" isEnabled="NO"/></EnvironmentVariables>
            </LaunchAction><TestAction><EnvironmentVariables><EnvironmentVariable key="TEST" value="1" isEnabled="YES"/></EnvironmentVariables></TestAction></Scheme>"""
        )
        r = self.ios("open", str(self.project), "App")
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertEqual([["-UseMocks", "YES NO", "-server", "Staging"], {"SIMCTL_CHILD_API_ENV": "sandbox-Staging"}], json.loads((self.home / "launched").read_text()))
        self.assertIn("실행 설정 인자 4개, 환경 변수 API_ENV\n", r.stdout)
        self.assertNotIn("sandbox", r.stdout, "값에는 비밀이 있을 수 있다")

    def test_the_values_of_the_scheme_are_filled_as_xcode_fills_them(self):
        made = json.loads((self.home / "settings").read_text())
        made[0]["buildSettings"] |= {"API_Staging": "https://a", "NAME": "a b.c", "DIGIT": "1a.앱", "URL": "https://h:1/a", "DOLLAR": "$NAME", "FACE": "😀xé", "SERVER": "", "POINTER": "NAME", "SDKROOT": "/Xcode/iPhoneSimulator27.2.sdk", "SDK_NAME": "iphonesimulator27.2"}
        (self.home / "settings").write_text(json.dumps(made))
        run = '<Scheme><LaunchAction><BuildableProductRunnable><BuildableReference BlueprintName="Main"/></BuildableProductRunnable><EnvironmentVariables><EnvironmentVariable key="A" value="{}" isEnabled="YES"/></EnvironmentVariables></LaunchAction></Scheme>'
        for value, filled in {
            "$(CONFIGURATION:lower)-${CONFIGURATION:upper}": "staging-STAGING",
            "x$(NOT_SET)y": "xy",
            "$(API_$(CONFIGURATION))": "https://a",
            # 여기부터는 진짜 Xcode 27 이 만든 값이다.
            "$(NOT_SET:default=b)": "b",
            "$(NOT_SET:default=http://b)": "http",
            "$(NOT_SET:default=$(URL))": "https://h:1/a",
            "$(NOT_SET:default=STAGE:lower)": "STAGE",
            "$(NOT_SET:upper:default=q)": "q",
            "$(NOT_SET:default=(a))z": "(a)z",
            # 값 안의 보통 괄호는 콜론을 감싸지 않는다. $ 다음의 괄호만 감싼다.
            "$(NOT_SET:default=[::1])": "[",
            "$(NOT_SET:default={test:foo})": "{test",
            "$(NOT_SET:default=(a:b)c:upper)": "(ac:upper)",
            "$(NOT_SET:default=${URL:upper}):lower)": "HTTPS://H:1/A:lower)",
            "$(NOT_SET:default=$[URL:upper]:lower)": "HTTPS://H:1/A",
            "$(CONFIGURATION:default=[::1])": "Staging",
            "$(SDKROOT)": "iphonesimulator27.2",
            # 스크립트가 안에서 쓰는 이름이어도 셸의 값이다.
            "$(configuration) $(app) $(scheme) $(log)": "mine-1 mine-2 mine-3 mine-4",
            "$(CONFIGURATION:default=b)": "Staging",
            "$(CONFIGURATION:default=a/b:upper)": "STAGING",
            # $$ 는 글자라 다음의 괄호를 열지 않는다.
            "$(NOT_SET:default=$$(NAME:lower))": "$(NAME)",
            "$(CDPATH:default=prod)": "prod",
            "$(CONFIGURATION:default=$(URL):upper)": "STAGING",
            "$CONFIGURATION/$CONFIGURATION앱:lower": "Staging/Staging앱:lower",
            "$NOT_SET $CONFIGURATION.x $1 cost$": "$NOT_SET $CONFIGURATION.x $1 cost$",
            "$$CONFIGURATION $$(CONFIGURATION) $$$CONFIGURATION": "$CONFIGURATION $(CONFIGURATION) $Staging",
            "$(DOLLAR) $DOLLAR": "$NAME $NAME",
            "$($(POINTER)) $(API_$CONFIGURATION)": "a b.c https://a",
            "$[CONFIGURATION] $(CONFIGURATION:)": "Staging Staging",
            "$(CONFIGURATION": "Staging",
            # 셸의 환경 변수도 값이다. 프로젝트가 정한 이름이 먼저다.
            "$(SHELL_ENV:default=prod) $SHELL_ENV": "sandbox sandbox",
            "$(SHELL_REF)|$(SHELL_ITSELF)": "Staging|",
            "$(SERVER:default=prod)": "prod",
            "$(NAME:rfc1034identifier) $(NAME:identifier:upper)": "a-b-c A_B_C",
            # 한글은 자모로 풀어 센다.
            "$(DIGIT:rfc1034identifier) $(DIGIT:identifier) $(DIGIT:c99extidentifier)": "-a---- _a____ _a_앱",
            "$(FACE:identifier) $(FACE:rfc1034identifier) $(FACE:c99extidentifier)": "__xe_ --xe- _xé",
            "$5 (a)": "$5 (a)",
        }.items():
            with self.subTest(value):
                (self.schemes / "App.xcscheme").write_text(run.format(value))
                r = self.ios("open", str(self.project), "App", SHELL_ENV="sandbox", SHELL_REF="$(CONFIGURATION)", SHELL_ITSELF="$(SHELL_ITSELF)", SERVER="shell", configuration="mine-1", app="mine-2", scheme="mine-3", log="mine-4")
                self.assertEqual(0, r.returncode, r.stderr)
                self.assertEqual({"SIMCTL_CHILD_A": filled}, json.loads((self.home / "launched").read_text())[1])
                (self.home / "devices").write_text(json.dumps([self.theirs]))
        for value in ("$(NAME:dir)", "$(NAME:default=foo:file)", "$(NAME:default=foo:relativeto=/a)", "$(NAME:default=foo:quote)", "$(NAME:default=foo:standardizepath)", "$(NAME:default=a:base)", "$(NAME:default=a:suffix)"):
            with self.subTest(value):
                (self.schemes / "App.xcscheme").write_text(run.format(value))
                (self.home / "log").write_text("")
                r = self.ios("open", str(self.project), "App")
                self.assertNotEqual(0, r.returncode)
                self.assertIn("바꿀 줄 모른다", r.stderr)
                self.assertNotIn("simctl launch", self.log())

    def test_xcodebuild_gets_the_environment_as_it_was(self):
        """빌드 설정도 셸의 환경 변수를 읽는다. 스크립트가 안에서 쓰는 변수가 그것을 바꾸지 않는다."""
        text = re.sub("'[^']*'", "''", SCRIPT.read_text(encoding="utf-8"))
        used = set(re.findall(r"(?:^|[\s;(])([A-Za-z_]+)=", text)) | set(re.findall(r"\b(?:for|read -r) ([A-Za-z_]+)", text))
        used -= {"CDPATH", "IFS"}
        self.assertEqual([], [name for name in used if not name.startswith("show_")])
        self.assertGreater(len(used), 20)
        theirs = {name.replace("show_", ""): "부른 쪽" for name in used} | {"CDPATH": "/부른/쪽"}
        r = self.ios("open", str(self.project), "App", "--", "-configuration", "Staging", **theirs)
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertEqual("", r.stderr)
        calls = list(self.home.glob("environment *"))
        self.assertGreaterEqual(len(calls), 3, "설정을 두 번 읽고 한 번 빌드한다")
        for call in calls:
            got = dict(line.split("=", 1) for line in call.read_text().splitlines() if "=" in line)
            self.assertEqual([], [name for name in theirs if got.get(name) != theirs[name]])

    def test_a_name_the_script_uses_is_not_changed_for_the_app(self):
        """환경에 있는 이름에 값을 넣으면 빌드와 앱이 그 값을 받는다. 말없이 바꾸지 않고 멈춘다."""
        for name in ("show_scheme", "show_given", "show_app", "show_listed"):
            r = self.ios("open", str(self.project), "App", **{name: "mine"})
            self.assertNotEqual(0, r.returncode)
            self.assertIn(f"환경 변수 {name} ", r.stderr)
        self.assertFalse((self.home / "builds").exists())
        r = self.ios("open", str(self.project), "App", show_extra="mine")
        self.assertEqual(0, r.returncode, r.stderr)
        for call in self.home.glob("environment *"):
            self.assertIn("show_extra=mine", call.read_text().splitlines())

    def test_a_value_is_not_told_when_it_cannot_be_changed(self):
        (self.schemes / "App.xcscheme").write_text(
            '<Scheme><LaunchAction><BuildableProductRunnable><BuildableReference BlueprintName="Main"/></BuildableProductRunnable><EnvironmentVariables><EnvironmentVariable key="A" value="$(EXTRA)" isEnabled="YES"/></EnvironmentVariables></LaunchAction></Scheme>'
        )
        for change in ("file", "relativeto=example-value"):
            r = self.ios("open", str(self.project), "App", EXTRA=f"$(CONFIGURATION:default=example-value:{change})")
            self.assertNotEqual(0, r.returncode)
            self.assertIn(f"CONFIGURATION 의 {change.split('=')[0]} ", r.stderr)
            self.assertNotIn("example-value", r.stdout + r.stderr)
        r = self.ios("open", str(self.project), "App", EXTRA="$(API_$(MISSING:default=example-value):file)")
        self.assertNotEqual(0, r.returncode)
        self.assertIn("API_", r.stderr)
        self.assertNotIn("example-value", r.stdout + r.stderr)

    def test_the_folder_given_is_the_one_opened(self):
        """CDPATH 가 있으면 cd 는 다른 자리의 같은 이름으로 가고, 간 자리를 출력한다."""
        (self.home / "다른 자리/내 앱").mkdir(parents=True)
        env = os.environ | {"FAKE": str(self.home), "PATH": f"{self.home}/bin:{os.environ['PATH']}", "CDPATH": str(self.home / "다른 자리")}
        r = subprocess.run(["sh", str(SCRIPT), "open", self.project.name, "App"], cwd=self.home, env=env, capture_output=True, text=True)
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertTrue(r.stdout.startswith("기기 NEW\n"), r.stdout)

    def test_nothing_is_left_when_the_build_fails(self):
        """임시 폴더에는 앱의 실행 설정이 들어 있다."""
        left = self.home / "tmp"
        left.mkdir()
        # macOS 의 mktemp 는 TMPDIR 을 따르지 않는다.
        fake = self.home / "bin/mktemp"
        fake.write_text(f'#!/bin/sh\nexec "{shutil.which("mktemp")}" "$@" "$FAKE/tmp/XXXXXX"\n')
        fake.chmod(0o755)
        r = self.ios("open", str(self.project), "App", BROKEN_BUILD="1")
        self.assertNotEqual(0, r.returncode)
        self.assertEqual(1, len(list(left.iterdir())), "알려 준 빌드 기록만 남는다")
        self.assertEqual([], [one for one in left.iterdir() if one.is_dir()])

    def test_the_app_gets_the_values_it_was_built_with(self):
        """스킴의 Pre-action 이 빌드하면서 서버를 바꾼다."""
        made = json.loads((self.home / "settings").read_text())
        for name, server in {"settings": "production", "settings after": "sandbox"}.items():
            made[0]["buildSettings"]["SERVER"] = server
            (self.home / name).write_text(json.dumps(made))
        (self.schemes / "App.xcscheme").write_text(
            '<Scheme><LaunchAction><BuildableProductRunnable><BuildableReference BlueprintName="Main"/></BuildableProductRunnable><EnvironmentVariables><EnvironmentVariable key="SERVER" value="$(SERVER)" isEnabled="YES"/></EnvironmentVariables></LaunchAction></Scheme>'
        )
        r = self.ios("open", str(self.project), "App")
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertEqual({"SIMCTL_CHILD_SERVER": "sandbox"}, json.loads((self.home / "launched").read_text())[1])

    def test_the_app_is_taken_from_where_the_build_put_it(self):
        """빌드가 설정을 바꾸면 앱이 놓이는 자리도 바뀐다. 앞서 읽은 자리에는 옛 앱이 남아 있다."""
        made = json.loads((self.home / "settings").read_text())
        old = self.home / "build path/Old/Main.app/Info.plist"
        old.parent.mkdir(parents=True)
        old.write_bytes(plistlib.dumps({"CFBundleIdentifier": "org.Old"}))
        (self.home / "settings after").write_text(json.dumps(made))
        made[0]["buildSettings"]["TARGET_BUILD_DIR"] = f"{self.home}/build path/Old"
        (self.home / "settings").write_text(json.dumps(made))
        r = self.ios("open", str(self.project), "App")
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertIn("앱 org.Main\n", r.stdout)
        self.assertEqual("org.Main", (self.home / "installed").read_text())

    def test_an_xcode_with_brackets_in_its_name_is_found(self):
        """떠 있는지는 pgrep 이 정규식으로 찾는다. 받은 파일을 풀면 이름에 괄호가 붙기도 한다."""
        app = self.home / "Xcode (1).app/Applications/DeviceHub.app"
        app.mkdir(parents=True)
        (self.home / "Xcode (1).app/Developer").mkdir()
        for name, text in {
            "xcode-select": 'echo "$FAKE/Xcode (1).app/Developer"',
            "open": 'echo "$2/Contents/MacOS/DeviceHub" > "$FAKE/running"',
            "pgrep": 'grep -Eq -- "$2" "$FAKE/running"',
            "sleep": ":",
        }.items():
            (self.home / "bin" / name).write_text(f"#!/bin/sh\n{text}\n")
            (self.home / "bin" / name).chmod(0o755)
        r = self.ios("open", str(self.project), "App")
        self.assertIn("창 떴다", r.stdout, r.stderr)

    def test_the_kind_that_is_asked_for_is_made(self):
        """다른 종류의 기기에 같은 이름을 붙여 두었다."""
        pad = {"udid": "PAD", "name": "iPhone 17", "deviceTypeIdentifier": "type.iPad-Pro"}
        (self.home / "devices").write_text(json.dumps([self.theirs, pad]))
        self.assertEqual(0, self.ios("open", str(self.project), "App", "iPhone 17").returncode)
        self.assertIn(" type.iPhone-17 ", next(line for line in self.log().splitlines() if line.startswith("simctl create")))

    def test_a_folder_that_is_left_is_told(self):
        (self.home / "bin/rm").write_text("#!/bin/sh\nexit 1\n")
        (self.home / "bin/rm").chmod(0o755)
        self.assertIn("임시 폴더를 지우지 못했다", self.ios("open", str(self.project), "App", TMPDIR=str(self.home)).stderr)

    def test_a_setting_left_in_the_shell_is_not_given_to_the_app(self):
        (self.schemes / "App.xcscheme").write_text(
            '<Scheme><LaunchAction><BuildableProductRunnable><BuildableReference BlueprintName="Main"/></BuildableProductRunnable><EnvironmentVariables><EnvironmentVariable key="API" value="1" isEnabled="NO"/></EnvironmentVariables></LaunchAction></Scheme>'
        )
        self.assertEqual(0, self.ios("open", str(self.project), "App", SIMCTL_CHILD_API="production").returncode)
        self.assertEqual([[], {}], json.loads((self.home / "launched").read_text()))

    def test_the_settings_are_read_for_the_app_that_is_built(self):
        r = self.ios("open", str(self.project), "App", "--", "CODE_SIGNING_ALLOWED=NO", "A=b c")
        self.assertEqual(0, r.returncode, r.stderr)
        asked, built, again = (self.home / "builds").read_text().splitlines()[-3:]
        self.assertEqual("CODE_SIGNING_ALLOWED=NO 'A=b c' -project App.xcodeproj -scheme App -destination id=NEW build", built)
        self.assertEqual(built.removesuffix("build") + "-showBuildSettings -json", asked)
        self.assertEqual(asked, again, "빌드한 뒤에도 같은 인자로 읽는다")

    def test_the_window_shows_the_device_it_made(self):
        for app, shown in (("Developer/Applications/Simulator.app", "--args -CurrentDeviceUDID NEW"), ("Applications/DeviceHub.app", "devices://device/open?id=NEW")):
            with self.subTest(app):
                shutil.rmtree(self.home / "no", ignore_errors=True)
                (self.home / "no/Developer").mkdir(parents=True)
                (self.home / "no" / app).mkdir(parents=True)
                for name, text in {"open": 'echo "$*" > "$FAKE/opened"', "sleep": "", "pgrep": '[ -e "$FAKE/opened" ]'}.items():
                    (self.home / "bin" / name).write_text(f"#!/bin/sh\n{text}\n")
                    (self.home / "bin" / name).chmod(0o755)
                r = self.ios("open", str(self.project), "App")
                self.assertIn("창 떴다", r.stdout, r.stderr)
                self.assertIn(shown, (self.home / "opened").read_text())
                (self.home / "devices").write_text(json.dumps([self.theirs]))
                # 앱은 이미 떠 있는데 새 기기를 열지 못했다.
                if "DeviceHub" in app:
                    (self.home / "bin/open").write_text("#!/bin/sh\nexit 1\n")
                    self.assertIn("창 띄우지 못했다", self.ios("open", str(self.project), "App").stdout)
                    (self.home / "devices").write_text(json.dumps([self.theirs]))
                # 창이 떴다가 바로 죽는다.
                (self.home / "bin/pgrep").write_text("#!/bin/sh\nexit 1\n")
                self.assertIn("창 띄우지 못했다", self.ios("open", str(self.project), "App").stdout)
                (self.home / "bin/pgrep").write_text('#!/bin/sh\n[ -e "$FAKE/opened" ]\n')
                (self.home / "devices").write_text(json.dumps([self.theirs]))
                if "Simulator" in app:
                    (self.home / "opened").write_text("사용자가 띄운 것")
                    self.assertIn("창 띄우지 못했다", self.ios("open", str(self.project), "App").stdout)
                    self.assertEqual("사용자가 띄운 것", (self.home / "opened").read_text())
                    # 떠 있는지 알 수 없을 때도 사용자의 창을 건드리지 않는다.
                    (self.home / "devices").write_text(json.dumps([self.theirs]))
                    (self.home / "bin/pgrep").write_text("#!/bin/sh\nexit 3\n")
                    self.assertIn("창 띄우지 못했다", self.ios("open", str(self.project), "App").stdout)
                    self.assertEqual("사용자가 띄운 것", (self.home / "opened").read_text())
                    (self.home / "devices").write_text(json.dumps([self.theirs]))
                (self.home / "opened").unlink()

    @unittest.skipUnless(shutil.which("plutil"), "plutil 은 macOS 에만 있다")
    def test_a_scheme_of_a_project_inside_the_project_is_read(self):
        inner = self.project / "libs/Sub/Inner.xcodeproj/xcshareddata/xcschemes"
        inner.mkdir(parents=True)
        (self.project / "App.xcodeproj/project.pbxproj").write_text(
            "{ objects = { P = { isa = PBXProject; projectReferences = ( { ProjectRef = R; } ); }; G = { isa = PBXGroup; children = ( R ); path = libs; sourceTree = \"<group>\"; }; R = { isa = PBXFileReference; path = Sub/Inner.xcodeproj; sourceTree = \"<group>\"; }; }; }"
        )
        # 서로를 넣은 프로젝트여도 끝난다.
        (self.project / "libs/Sub/Inner.xcodeproj/project.pbxproj").write_text(
            "{ objects = { P = { isa = PBXProject; projectReferences = ( { ProjectRef = R; } ); }; R = { isa = PBXFileReference; path = ../../App.xcodeproj; sourceTree = SOURCE_ROOT; }; }; }"
        )
        self.assertEqual(0, self.ios("open", str(self.project), "App").returncode)
        (inner / "App.xcscheme").write_text(
            '<Scheme><LaunchAction><BuildableProductRunnable><BuildableReference BlueprintName="Main"/></BuildableProductRunnable><EnvironmentVariables><EnvironmentVariable key="API" value="sandbox" isEnabled="YES"/></EnvironmentVariables></LaunchAction></Scheme>'
        )
        r = self.ios("open", str(self.project), "App")
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertEqual([[], {"SIMCTL_CHILD_API": "sandbox"}], json.loads((self.home / "launched").read_text()))

    def test_schemes_with_one_name_that_run_differently_are_not_guessed(self):
        scheme = '<Scheme>{}<LaunchAction><BuildableProductRunnable><BuildableReference BlueprintName="Main"/></BuildableProductRunnable><EnvironmentVariables><EnvironmentVariable key="API" value="{}" isEnabled="YES"/></EnvironmentVariables></LaunchAction></Scheme>'
        mine = self.project / f"App.xcodeproj/xcuserdata/{pwd.getpwuid(os.getuid()).pw_name}.xcuserdatad/xcschemes"
        mine.mkdir(parents=True)
        (self.schemes / "App.xcscheme").write_text(scheme.format("", "production"))
        (mine / "App.xcscheme").write_text(scheme.format("\n", "sandbox"))
        r = self.ios("open", str(self.project), "App")
        self.assertNotEqual(0, r.returncode)
        self.assertIn("Run 의 설정이 서로 다르다", r.stderr)
        # 셸의 이름을 바꿔도 Xcode 가 쓰는 폴더는 계정의 이름이다.
        self.assertIn("Run 의 설정이 서로 다르다", self.ios("open", str(self.project), "App", LOGNAME="other", USER="other").stderr)
        self.assertNotIn("launch", self.log())
        (mine / "App.xcscheme").write_text(scheme.format("\n", "production"))
        self.assertEqual(0, self.ios("open", str(self.project), "App").returncode)

    def test_another_app_is_not_shown_for_a_target_that_is_gone(self):
        self.builds("Helper")
        (self.schemes / "App.xcscheme").write_text(
            '<Scheme><LaunchAction><BuildableProductRunnable><BuildableReference BlueprintName="Deleted"/></BuildableProductRunnable></LaunchAction></Scheme>'
        )
        r = self.ios("open", str(self.project), "App")
        self.assertNotEqual(0, r.returncode)
        self.assertIn("타깃 Deleted", r.stderr)
        self.assertNotIn("install", self.log())

    def test_an_app_built_by_another_run_meanwhile_is_not_installed(self):
        self.builds("Other")
        self.builds("Main")
        for when in ("켜는 사이", "읽는 사이"):
            with self.subTest(when):
                shutil.rmtree(self.home / "build path")
                (self.home / "build path").mkdir()
                r = self.ios("open", str(self.project), "App", OTHER=when)
                self.assertIn("앱 org.Main\n", r.stdout, r.stderr)
                self.assertEqual("org.Main", (self.home / "installed").read_text())
                (self.home / "devices").write_text(json.dumps([self.theirs]))

    def test_two_runs_of_one_project_build_one_after_the_other(self):
        """빌드가 끝나고 앱을 옮기기 전에 다른 실행의 앱이 그 자리에 오면, 남의 앱을 켠다."""
        # 시뮬레이터는 실행마다 따로이고, 프로젝트와 만든 앱의 자리는 같다.
        theirs = self.home / "다른 실행"
        shutil.copytree(self.home / "made", theirs / "made")
        for name in ("devices", "settings"):
            shutil.copy(self.home / name, theirs / name)
        (theirs / "build path").symlink_to(self.home / "build path")
        (theirs / "made/Main/Main.app/Info.plist").write_bytes(plistlib.dumps({"CFBundleIdentifier": "org.Theirs"}))
        # 앱을 옮기는 데 시간이 걸려도 그사이 다른 빌드가 시작하지 않는다.
        slow = self.home / "bin/cp"
        slow.write_text('#!/bin/sh\n[ "$1" = -RP ] || exec /bin/cp "$@"\nsleep 1\n/bin/cp "$@" && echo 옮김 >> "$ORDER"\n')
        slow.chmod(0o755)
        order = self.home / "order"
        env = os.environ | {"PATH": f"{self.home}/bin:{os.environ['PATH']}", "ORDER": str(order)}
        # 워크스페이스로 켜든 그 안의 프로젝트로 켜든 만든 앱의 자리는 같다.
        run = lambda home, *given, folder=self.project: subprocess.Popen(
            ["sh", str(SCRIPT), "open", str(folder), "App", *given],
            env=env | {"FAKE": str(home)},
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        (self.project / "App.xcworkspace").mkdir()
        # 다른 폴더의 링크로 켜도 같은 프로젝트다.
        (self.project / "링크").mkdir()
        (self.project / "링크/App.xcodeproj").symlink_to(self.project / "App.xcodeproj")
        # 이름이 줄바꿈으로 끝나는 폴더.
        (self.project / "내 앱\n").mkdir()
        shutil.copytree(self.project / "App.xcodeproj", self.project / "내 앱\n/App.xcodeproj", symlinks=True)
        for mine, other in (
            ((), ()),
            (("--", "-workspace", "App.xcworkspace"), ("--", "-project", "App.xcodeproj")),
            (("--", "-project", "App.xcodeproj"), ("--", "-project", "링크/App.xcodeproj")),
            # 켜는 파일도 놓인 폴더도 다르고, 링크를 풀어야 같은 폴더다.
            (("--", "-workspace", "App.xcworkspace"), ("--", "-project", "링크/App.xcodeproj")),
            (("--", "-project", "내 앱\n/App.xcodeproj"),) * 2,
            # 다른 폴더에서 켠다.
            (("--", "-project", "App.xcodeproj"), ("--", "-project", str(self.project / "App.xcodeproj"))),
        ):
            with self.subTest(other):
                order.unlink(missing_ok=True)
                elsewhere = self.home if any(one.startswith("/") for one in other) else self.project
                runs = [run(self.home, *mine), run(theirs, *other, folder=elsewhere)]
                said = [one.communicate(timeout=60) for one in runs]
                self.assertEqual([0, 0], [one.returncode for one in runs], said)
                self.assertEqual(["시작", "끝", "옮김"] * 2, order.read_text().split())
                self.assertIn("앱 org.Main\n", said[0][0])
                self.assertIn("앱 org.Theirs\n", said[1][0])
                self.assertEqual(1, sum("기다린다" in err for _, err in said), said)

    def test_a_project_that_cannot_be_locked_is_told(self):
        """잠글 수 없는 디스크에서도 켜기는 하되, 기다리지 않는다는 것을 알린다."""
        python = self.home / "bin/python3"
        python.write_text(
            f"""#!{shutil.which("python3")} -I
import errno, fcntl, os, sys
if sys.argv[1:3] == ["-I", "-c"] and "flock" in sys.argv[3]:
    def flock(*_):
        raise OSError(errno.ENOTSUP, "잠글 수 없다")
    fcntl.flock = flock
    exec(sys.argv[3])
else:
    os.execv(sys.executable, [sys.executable, *sys.argv[1:]])
"""
        )
        python.chmod(0o755)
        r = self.ios("open", str(self.project), "App")
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertIn("기다리지 않는다", r.stderr)

    def test_a_project_that_cannot_be_listed_is_still_opened(self):
        self.project.chmod(0o111)
        self.addCleanup(self.project.chmod, 0o755)
        r = self.ios("open", str(self.project), "App", "--", "-project", "App.xcodeproj")
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertIn("기다리지 않는다", r.stderr)

    def test_a_project_in_a_folder_that_cannot_be_listed_is_still_waited_for(self):
        self.project.chmod(0o111)
        self.addCleanup(self.project.chmod, 0o755)
        self.waits_for_the_project()

    def test_a_run_of_the_last_release_is_waited_for(self):
        """0.6.1 은 폴더가 아니라 프로젝트를 잠갔다. 업데이트하는 사이 함께 돌 수 있다."""
        self.waits_for_the_project()

    def waits_for_the_project(self):
        order, said = self.home / "order", self.home / "said"
        held = os.open(self.project / "App.xcodeproj", os.O_RDONLY)
        self.addCleanup(os.close, held)
        fcntl.flock(held, fcntl.LOCK_EX)
        with said.open("w") as err:
            run = subprocess.Popen(
                ["sh", str(SCRIPT), "open", str(self.project), "App", "--", "-project", "App.xcodeproj"],
                env=os.environ | {"PATH": f"{self.home}/bin:{os.environ['PATH']}", "FAKE": str(self.home), "ORDER": str(order)},
                stdout=subprocess.DEVNULL,
                stderr=err,
            )
        try:
            end = time.monotonic() + 30
            while "끝나기를 기다린다" not in said.read_text() and time.monotonic() < end and run.poll() is None:
                time.sleep(0.1)
            self.assertIn("끝나기를 기다린다", said.read_text())
            # 말만 하고 빌드를 시작하지 않는지 본다. 기다리지 않으면 바로 시작한다.
            with self.assertRaises(subprocess.TimeoutExpired):
                run.wait(timeout=3)
            self.assertFalse(order.exists())
        finally:
            fcntl.flock(held, fcntl.LOCK_UN)
            # 잠금이 풀리면 스스로 끝나며 만든 기기를 치운다.
            run.wait(timeout=60)
        self.assertEqual(0, run.returncode, said.read_text())
        self.assertIn("시작", order.read_text())

    def test_a_project_that_cannot_be_read_is_told(self):
        """폴더는 잠갔어도, 프로젝트만 잠그는 앞 버전은 기다리지 못한다."""
        project = self.project / "App.xcodeproj"
        project.chmod(0o111)
        self.addCleanup(project.chmod, 0o755)
        r = self.ios("open", str(self.project), "App", "--", "-project", "App.xcodeproj")
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertIn("0.6.1 이하의 bcode 가 하는 빌드를 기다리지 않는다", r.stderr)

    def test_a_program_the_build_left_does_not_keep_the_next_one_waiting(self):
        """xcodebuild 는 끝난 뒤에도 남는 프로그램을 띄운다. 그것이 잠근 것을 물려받으면 끝날 때까지 풀리지 않는다."""
        xcodebuild = self.home / "bin/xcodebuild"
        left = self.home / "left"
        xcodebuild.write_text(xcodebuild.read_text() + f'\nsleep 30 >/dev/null 2>&1 </dev/null &\necho $! >> "{left}"\n')

        def stop():
            for pid in left.read_text().split():
                with contextlib.suppress(ProcessLookupError):
                    os.kill(int(pid), signal.SIGKILL)

        self.addCleanup(stop)
        for _ in range(2):
            r = self.ios("open", str(self.project), "App")
            self.assertEqual(0, r.returncode, r.stderr)
            self.assertNotIn("기다린다", r.stderr)

    def test_a_run_that_was_stopped_does_not_keep_the_next_one_waiting(self):
        r = self.ios("open", str(self.project), "App", BROKEN_BUILD="1")
        self.assertNotEqual(0, r.returncode)
        r = self.ios("open", str(self.project), "App")
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertNotIn("기다린다", r.stderr)

    def test_a_scheme_that_cannot_be_read_is_not_taken_for_none(self):
        scheme = self.schemes / "App.xcscheme"
        scheme.symlink_to("없는 파일")
        self.assertIn("링크가 끊어졌다", self.ios("open", str(self.project), "App").stderr)
        scheme.unlink()
        self.schemes.chmod(0)
        self.addCleanup(self.schemes.chmod, 0o755)
        self.assertIn("스킴을 읽지 못했다", self.ios("open", str(self.project), "App").stderr)
        self.assertNotIn("simctl install", self.log())

    def test_what_the_scheme_does_around_the_build_is_seen(self):
        scheme = '<Scheme><BuildAction>{}</BuildAction><LaunchAction>{}<BuildableProductRunnable><BuildableReference BlueprintName="Main"/></BuildableProductRunnable></LaunchAction></Scheme>'
        action = "<{0}><ExecutionAction><ActionContent scriptText='{1}'/></ExecutionAction></{0}>"
        (self.schemes / "App.xcscheme").write_text(scheme.format(action.format("PostActions", "cp Prod.xcconfig Now.xcconfig"), ""))
        r = self.ios("open", str(self.project), "App")
        self.assertNotEqual(0, r.returncode)
        self.assertIn("Post-action", r.stderr)
        self.assertNotIn("simctl install", self.log())
        (self.schemes / "App.xcscheme").write_text(scheme.format(action.format("PostActions", "say done"), action.format("PreActions", "cp a b")))
        r = self.ios("open", str(self.project), "App")
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertIn("Pre-action 이 있는데 돌리지 않는다", r.stderr)

    def test_a_device_that_was_not_made_is_a_failure(self):
        self.assertNotEqual(0, self.ios("open", str(self.project), "App", FAIL="create").returncode)
        self.assertEqual(["THEIRS"], self.devices())

    def test_a_build_that_fails_says_why_and_leaves_nothing(self):
        r = self.ios("open", str(self.project), "App", BROKEN_BUILD="1", TMPDIR=str(self.home))
        self.assertNotEqual(0, r.returncode)
        self.assertIn("error: 틀렸다", r.stderr)
        self.assertIn("error: 틀렸다", Path(r.stderr.split("모든 글은 ")[1].split(" 에 있다")[0]).read_text())
        self.assertNotIn("install", self.log())
        self.assertEqual(["THEIRS"], self.devices())

    def test_a_device_it_did_not_make_is_left_alone(self):
        (self.home / "devices").write_text(json.dumps([self.theirs, self.theirs | {"udid": "NAMED", "name": "bcode show QA"}, self.theirs | {"udid": "LINES", "name": "iPhone\nbcode show 1-2\nQA"}, self.theirs | {"udid": "TAIL", "name": "bcode show 1-2\n"}]))
        for device in ("THEIRS", "NAMED", "LINES", "TAIL", "booted", "없는 기기"):
            self.assertNotEqual(0, self.ios("close", device).returncode)
            self.assertNotEqual(0, self.ios("shot", device, str(self.home / "a.png")).returncode)
        self.assertNotIn("screenshot", self.log())
        self.assertNotIn("shutdown", self.log())
        self.assertNotIn("delete", self.log())

    def test_the_newest_system_is_used_whatever_the_order(self):
        for runtimes in ("27-2 18-1 9-3", "18-1 9-3 27-2", "27-2 27-1 27-0"):
            self.assertEqual(0, self.ios("open", str(self.project), "App", RUNTIMES=runtimes).returncode)
            made = [line for line in self.log().splitlines() if "simctl create" in line][-1]
            self.assertTrue(made.endswith("iOS-27-2"), made)
            (self.home / "devices").write_text(json.dumps([self.theirs]))

    def test_a_list_that_ends_in_failure_is_not_believed(self):
        self.assertNotEqual(0, self.ios("open", str(self.project), "App", BROKEN="1").returncode)
        self.assertNotIn("create", self.log())
        self.assertEqual(0, self.ios("open", str(self.project), "App").returncode)
        self.assertNotEqual(0, self.ios("shot", "NEW", str(self.home / "a.png"), BROKEN="1").returncode)
        self.assertNotEqual(0, self.ios("close", "NEW", BROKEN="1").returncode)
        self.assertNotIn("screenshot", self.log())
        self.assertNotIn("delete", self.log())

    def test_nothing_is_left_when_it_cannot_start(self):
        left = self.home / "tmp"
        left.mkdir()
        for step in ("boot", "bootstatus", "install", "launch"):
            with self.subTest(step):
                (self.home / "log").write_text("")
                self.assertNotEqual(0, self.ios("open", str(self.project), "App", FAIL=step, TMPDIR=str(left)).returncode)
                done = [line.split()[1] for line in self.log().splitlines() if line.split()[1] not in ("list", "create", "shutdown", "delete")]
                self.assertEqual(step, done[-1], "실패한 뒤에 다음 일을 하지 않는다")
                # xcrun_db 는 macOS 의 python3 가 스스로 만든다.
                self.assertEqual([], [one for one in left.iterdir() if one.name != "xcrun_db"])
                self.assertEqual(["THEIRS"], self.devices())

    def test_nothing_is_left_when_it_is_stopped_while_making_the_device(self):
        for when in ("아이디를 낸 뒤", "아이디를 내기 전"):
            with self.subTest(when):
                self.assertNotEqual(0, self.ios("open", str(self.project), "App", STOP=when).returncode)
                self.assertEqual(["THEIRS"], self.devices())

    def test_the_device_is_removed_even_when_the_list_cannot_be_read(self):
        xcrun = self.home / "bin/xcrun"
        xcrun.write_text(XCRUN.replace('if args[1] == os.environ.get("FAIL"):', 'if args[1] == "launch" or args[1:] == ["list", "devices", "-j"]:'))
        self.assertNotEqual(0, self.ios("open", str(self.project), "App").returncode)
        self.assertEqual(["THEIRS"], self.devices())

    def test_the_project_that_has_the_scheme_is_chosen(self):
        self.add_project("Other.xcodeproj")
        chosen = lambda *args: self.ios("open", str(self.project), *args)
        self.assertIn("프로젝트 -project App.xcodeproj\n", chosen("App").stdout)
        self.assertIn("프로젝트 -project Other.xcodeproj\n", chosen("Other").stdout)
        self.assertIn("프로젝트 -project Other.xcodeproj\n", chosen("App", "--", "-project", "Other.xcodeproj").stdout)
        for line in (self.home / "builds").read_text().splitlines()[-3:]:
            self.assertTrue(line.startswith("-project Other.xcodeproj -scheme App "), line)
        self.add_project("Tools.xcworkspace")
        self.assertIn("프로젝트 -project Other.xcodeproj\n", chosen("Other").stdout, "스킴이 없는 워크스페이스")
        self.add_project("Third.xcodeproj")
        for scheme, why in (("Both", "모두 있다"), ("None", "없다")):
            r = chosen(scheme)
            self.assertNotEqual(0, r.returncode)
            self.assertIn(why, r.stderr)

    def test_a_list_that_cannot_be_read_is_not_taken_as_no_scheme(self):
        self.add_project("Other.xcodeproj")
        xcodebuild = self.home / "bin/xcodebuild"
        xcodebuild.write_text(XCODEBUILD.replace("""echo '{"project": {"schemes": ["Other"]}}'""", "echo broken"))
        self.assertNotEqual(0, self.ios("open", str(self.project), "App").returncode)
        self.assertEqual(["THEIRS"], self.devices())

    def test_a_korean_scheme_is_found_however_it_is_written(self):
        self.add_project("Other.xcodeproj")
        listed = json.dumps({"project": {"schemes": [unicodedata.normalize("NFD", "개발")]}})
        (self.home / "bin/xcodebuild").write_text(XCODEBUILD.replace("""'{"project": {"schemes": ["Other"]}}'""", f"'{listed}'".replace("\\", "\\\\")))
        r = self.ios("open", str(self.project), unicodedata.normalize("NFC", "개발"))
        self.assertIn("프로젝트 -project Other.xcodeproj\n", r.stdout, r.stderr)

    def test_a_list_of_schemes_that_ends_in_failure_is_not_believed(self):
        self.add_project("Other.xcodeproj")
        xcodebuild = self.home / "bin/xcodebuild"
        xcodebuild.write_text(XCODEBUILD.replace("""echo '{"project": {"schemes": ["Other"]}}'""", """echo '{"project": {"schemes": ["Other"]}}'; exit 65"""))
        r = self.ios("open", str(self.project), "App")
        self.assertNotEqual(0, r.returncode)
        self.assertIn("목록을 읽지 못했다: Other.xcodeproj", r.stderr)

    def test_an_iphone_is_told_by_its_kind(self):
        """기기의 이름은 사용자가 바꿀 수 있다."""
        phone = {"udid": "QA", "name": "QA", "deviceTypeIdentifier": "type.iPhone-17"}
        pad = {"udid": "PAD", "name": "iPhone 테스트", "deviceTypeIdentifier": "type.iPad-Pro"}
        (self.home / "devices").write_text(json.dumps([phone, pad]))
        r = self.ios("open", str(self.project), "App")
        self.assertEqual(0, r.returncode, r.stderr)
        self.assertIn(" type.iPhone-17 ", next(line for line in self.log().splitlines() if line.startswith("simctl create")))

    @unittest.skipUnless(shutil.which("plutil"), "plutil 은 macOS 에만 있다")
    def test_a_korean_path_is_the_same_however_it_is_written(self):
        """Xcode 는 한글 경로를 자모로 풀어서 내기도 한다."""
        (self.project / "App.xcodeproj/project.pbxproj").write_text("{ objects = { AA = { isa = PBXNativeTarget; name = Main; }; }; }")
        (self.schemes / "App.xcscheme").write_text(
            '<Scheme><LaunchAction><BuildableProductRunnable><BuildableReference BlueprintIdentifier="AA" BlueprintName="Main" ReferencedContainer="container:App.xcodeproj"/></BuildableProductRunnable></LaunchAction></Scheme>'
        )
        made = json.loads((self.home / "settings").read_text())
        for form in ("NFC", "NFD"):
            made[0]["buildSettings"]["PROJECT_FILE_PATH"] = unicodedata.normalize(form, str(self.project / "App.xcodeproj"))
            (self.home / "settings").write_text(json.dumps(made))
            r = self.ios("open", str(self.project), "App")
            self.assertIn("앱 org.Main", r.stdout, r.stderr)
            (self.home / "devices").write_text(json.dumps([self.theirs]))

    def test_nothing_is_left_when_it_is_stopped_while_the_window_opens(self):
        (self.home / "no/Applications/Simulator.app").mkdir(parents=True)
        (self.home / "no/Developer").mkdir()
        for name, text in {"open": "kill -TERM $PPID", "pgrep": "exit 1"}.items():
            (self.home / "bin" / name).write_text(f"#!/bin/sh\n{text}\n")
            (self.home / "bin" / name).chmod(0o755)
        self.assertNotEqual(0, self.ios("open", str(self.project), "App").returncode)
        self.assertEqual(["THEIRS"], self.devices())

    @unittest.skipUnless(shutil.which("plutil"), "plutil 은 macOS 에만 있다")
    def test_a_target_is_found_by_its_identifier(self):
        self.builds("Helper", "Main")
        (self.project / "App.xcodeproj/project.pbxproj").write_text("{ objects = { AA = { isa = PBXNativeTarget; name = Main; }; }; }")
        (self.schemes / "App.xcscheme").write_text(
            '<Scheme><LaunchAction><BuildableProductRunnable><BuildableReference BlueprintIdentifier="AA" BlueprintName="Helper" ReferencedContainer="container:App.xcodeproj"/></BuildableProductRunnable></LaunchAction></Scheme>'
        )
        r = self.ios("open", str(self.project), "App")
        self.assertIn("앱 org.Main", r.stdout, r.stderr)
        # 지우고 같은 이름으로 새로 만든 타깃은 스킴이 가리키던 것이 아니다.
        scheme = self.schemes / "App.xcscheme"
        scheme.write_text(scheme.read_text().replace('"AA"', '"DEAD"'))
        r = self.ios("open", str(self.project), "App")
        self.assertNotEqual(0, r.returncode)
        self.assertIn("프로젝트에 없다", r.stderr)

    @unittest.skipUnless(shutil.which("plutil"), "plutil 은 macOS 에만 있다")
    def test_targets_with_one_name_are_told_apart_by_their_project(self):
        self.builds("Helper", "Main")
        made = json.loads((self.home / "settings").read_text())
        for target, project in zip(made, ("Lib/Other.xcodeproj", "App.xcodeproj")):
            target["target"] = "Main"
            target["buildSettings"]["PROJECT_FILE_PATH"] = str(self.project / project)
        (self.project / "Lib/Other.xcodeproj").mkdir(parents=True)
        for project, app in (("App.xcodeproj", "Main"), ("Lib/Other.xcodeproj", "Helper")):
            (self.project / project / "project.pbxproj").write_text("{ objects = { AA = { isa = PBXNativeTarget; name = Main; }; }; }")
            (self.schemes / "App.xcscheme").write_text(
                f'<Scheme><LaunchAction><BuildableProductRunnable><BuildableReference BlueprintIdentifier="AA" BlueprintName="Main" ReferencedContainer="container:{project}"/></BuildableProductRunnable></LaunchAction></Scheme>'
            )
            for order in (made, made[::-1]):
                (self.home / "settings").write_text(json.dumps(order))
                r = self.ios("open", str(self.project), "App")
                self.assertIn(f"앱 org.{app}\n", r.stdout, r.stderr)
                (self.home / "devices").write_text(json.dumps([self.theirs]))
        # 스킴은 Lib 의 것을 켜는데 이름만 같은 앱의 것만 만든다.
        (self.home / "settings").write_text(json.dumps(made[1:]))
        r = self.ios("open", str(self.project), "App")
        self.assertNotEqual(0, r.returncode)
        self.assertIn("Lib/Other.xcodeproj", r.stderr)

    def test_settings_that_were_not_read_are_not_taken_as_no_app(self):
        settings = json.loads((self.home / "settings").read_text())
        (self.home / "settings").write_text(json.dumps([*settings, {"target": "Main2", "buildSettings": {}, "error": "Code=513"}]))
        r = self.ios("open", str(self.project), "App")
        self.assertNotEqual(0, r.returncode)
        self.assertIn("Code=513", r.stderr)

        (self.home / "settings").write_text(json.dumps(settings))
        r = self.ios("open", str(self.project), "App", BROKEN_SETTINGS="1")
        self.assertNotEqual(0, r.returncode, "다 내지 못하고 실패한 설정을 믿지 않는다")
        self.assertIn("빌드 설정을 읽지 못했다", r.stderr)
        self.assertEqual(["THEIRS"], self.devices())
        self.assertNotIn("install", self.log())

    def test_a_build_setting_that_the_project_does_not_have_is_not_replaced(self):
        """Xcode 는 없는 이름을 받으면 말없이 기본 설정으로 만든다."""
        r = self.ios("open", str(self.project), "App", "--", "-configuration", "Stagin")
        self.assertNotEqual(0, r.returncode)
        self.assertIn("빌드 설정 Stagin 이 프로젝트에 없어 Xcode 가 Staging 로", r.stderr)
        runs = '<Scheme><LaunchAction buildConfiguration="{}"><BuildableProductRunnable><BuildableReference BlueprintName="Main"/></BuildableProductRunnable></LaunchAction></Scheme>'
        (self.schemes / "App.xcscheme").write_text(runs.format("Debug"))
        self.assertIn("빌드 설정 Debug 이", self.ios("open", str(self.project), "App").stderr)
        self.assertNotIn("install", self.log())
        self.assertEqual(["THEIRS"], self.devices())
        r = self.ios("open", str(self.project), "App", "--", "-configuration", "Staging", "-project", "App.xcodeproj")
        self.assertIn("프로젝트 -project App.xcodeproj\n빌드 설정 Staging\n", r.stdout, r.stderr)

    def test_a_scheme_that_runs_nothing_or_a_missing_project_starts_nothing(self):
        for run, why in (
            ("<Scheme><BuildAction/></Scheme>", "켤 앱이 없다"),
            ("<Scheme><LaunchAction><MacroExpansion/></LaunchAction></Scheme>", "켤 앱이 없다"),
            (
                '<Scheme><LaunchAction><BuildableProductRunnable><BuildableReference BlueprintName="Main" ReferencedContainer="container:Deleted.xcodeproj"/></BuildableProductRunnable></LaunchAction></Scheme>',
                "프로젝트가 없다: Deleted.xcodeproj",
            ),
        ):
            with self.subTest(why):
                (self.schemes / "App.xcscheme").write_text(run)
                r = self.ios("open", str(self.project), "App")
                self.assertNotEqual(0, r.returncode)
                self.assertIn(why, r.stderr)
                self.assertNotIn("install", self.log())

    def test_the_device_is_removed_even_when_the_copied_app_is_read_only(self):
        left = self.home / "tmp"
        left.mkdir()
        inside = self.home / "made/Main/Main.app/Sub"
        inside.mkdir()
        (inside / "a").write_text("")
        inside.chmod(0o555)
        self.addCleanup(lambda: [folder.chmod(0o755) for folder in self.home.rglob("Sub")])
        self.assertNotEqual(0, self.ios("open", str(self.project), "App", FAIL="launch", TMPDIR=str(left)).returncode)
        self.assertEqual(["THEIRS"], self.devices())
        self.assertEqual([], [one for one in left.iterdir() if one.name != "xcrun_db"])

    def test_a_scheme_that_runs_something_else_does_not_start_the_app_it_builds(self):
        folder = self.project / "App.xcodeproj/xcshareddata/xcschemes"
        folder.mkdir(parents=True, exist_ok=True)
        for kind in ("Path", "Remote"):
            with self.subTest(kind):
                (folder / "App.xcscheme").write_text(f'<Scheme><LaunchAction><{kind}Runnable FilePath="/Other.app"/></LaunchAction></Scheme>')
                r = self.ios("open", str(self.project), "App")
                self.assertNotEqual(0, r.returncode)
                self.assertIn("이 프로젝트가 만들지 않는 앱", r.stderr)
                self.assertNotIn("install", self.log())
                self.assertEqual(["THEIRS"], self.devices())

    def test_a_scheme_without_a_run_differs_from_one_that_has_it(self):
        runs = '<Scheme><LaunchAction><BuildableProductRunnable><BuildableReference BlueprintName="Main"/></BuildableProductRunnable><EnvironmentVariables><EnvironmentVariable key="API" value="sandbox" isEnabled="YES"/></EnvironmentVariables></LaunchAction></Scheme>'
        for folder, text in (("xcshareddata", "<Scheme><TestAction/></Scheme>"), (f"xcuserdata/{pwd.getpwuid(os.getuid()).pw_name}.xcuserdatad", runs)):
            there = self.project / "App.xcodeproj" / folder / "xcschemes"
            there.mkdir(parents=True, exist_ok=True)
            (there / "App.xcscheme").write_text(text)
        r = self.ios("open", str(self.project), "App")
        self.assertNotEqual(0, r.returncode)
        self.assertIn("설정이 서로 다르다", r.stderr)

    def test_the_app_that_the_scheme_runs_is_chosen(self):
        self.builds("Helper", "Main")
        r = self.ios("open", str(self.project), "App")
        self.assertNotEqual(0, r.returncode)
        self.assertIn("알 수 없다: Helper, Main", r.stderr)
        self.assertNotIn("install", self.log())
        (self.schemes / "App.xcscheme").write_text(
            '<Scheme><LaunchAction><BuildableProductRunnable><BuildableReference BuildableName = "Demo.app" BlueprintName = "Main"/></BuildableProductRunnable></LaunchAction></Scheme>'
        )
        self.assertIn("앱 org.Main", self.ios("open", str(self.project), "App").stdout)
        # 이름이 무늬로 읽히는 스킴, 실행 전 스크립트가 다른 타깃을 가리키는 스킴.
        launch = '<Scheme><LaunchAction><PreActions><BuildableReference BlueprintName = "Helper"/></PreActions><BuildableProductRunnable><BuildableReference BlueprintName = "{}"/></BuildableProductRunnable></LaunchAction></Scheme>'
        (self.schemes / "[Dev] App.xcscheme").write_text(launch.format("Main"))
        (self.schemes / "D App.xcscheme").write_text(launch.format("Helper"))
        self.assertIn("앱 org.Main", self.ios("open", str(self.project), "[Dev] App").stdout)
        # Xcode 가 읽지 않는 스킴: 다른 사용자의 것, 워크스페이스에 들지 않은 프로젝트의 것.
        for unused in ("App.xcodeproj/xcuserdata/other.xcuserdatad", "Sample/Old.xcodeproj/xcshareddata"):
            folder = self.project / unused / "xcschemes"
            folder.mkdir(parents=True)
            (folder / "App.xcscheme").write_text(launch.format("Helper"))
        self.assertIn("앱 org.Main", self.ios("open", str(self.project), "App").stdout)
        (self.project / "App.xcworkspace").mkdir()
        (self.project / "App.xcworkspace/contents.xcworkspacedata").write_text('<Workspace><Group location="group:"><FileRef location="group:App.xcodeproj"/></Group></Workspace>')
        r = self.ios("open", str(self.project), "App")
        self.assertIn("앱 org.Main\n프로젝트 -workspace App.xcworkspace", r.stdout, r.stderr)
        for line in (self.home / "builds").read_text().splitlines()[-3:]:
            self.assertIn(" -workspace App.xcworkspace ", f" {line} ")
            self.assertNotIn("-project", line)

    def test_the_project_can_be_pasted_into_a_command(self):
        (self.project / "App.xcodeproj").rename(self.project / "John's App.xcodeproj")
        shown = self.ios("open", str(self.project), "App").stdout.split("프로젝트 ")[1].splitlines()[0]
        self.assertEqual(["-project", "John's App.xcodeproj"], shlex.split(shown))

    def test_the_device_that_was_named_is_made(self):
        other = {"udid": "OTHER", "name": "iPhone Air", "deviceTypeIdentifier": "type.iPhone-Air"}
        for name, kind in (("iPhone 17", "type.iPhone-17"), ("iPhone Air", "type.iPhone-Air")):
            (self.home / "devices").write_text(json.dumps([self.theirs, other]))
            r = self.ios("open", str(self.project), "App", name)
            self.assertEqual(0, r.returncode, r.stderr)
            self.assertIn(f" {kind} ", [line for line in self.log().splitlines() if line.startswith("simctl create")][-1])

    def test_a_device_kind_that_is_not_here_is_reported(self):
        r = self.ios("open", str(self.project), "App", "iPhone 3")
        self.assertNotEqual(0, r.returncode)
        self.assertIn("iPhone 3", r.stderr)

    def test_screens_with_the_same_name_are_all_kept(self):
        out = self.home / "out"
        self.assertEqual(0, self.ios("shots", "ui.xcresult", str(out)).returncode)
        self.assertIn("--path ui.xcresult ", self.log())
        self.assertNotEqual(0, self.ios("shots", "ui.xcresult", str(self.home / "broken"), BROKEN_EXPORT="1").returncode, "일부만 꺼낸 것을 다 꺼냈다고 하지 않는다")
        kept = {p.name: p.read_text() for p in out.iterdir()}
        self.assertEqual({"Home.png": "0", "Home (2).png": "1"}, kept)
        self.assertNotEqual(0, self.ios("shots", "ui.xcresult", str(out)).returncode, "지난번의 그림을 덮어쓰지 않는다")
        self.assertEqual(kept, {p.name: p.read_text() for p in out.iterdir()})
        self.assertEqual(0, self.ios("shots", "ui.xcresult", str(self.home / "one"), ONE_TEST="1").returncode)
        self.assertEqual(kept, {p.name: p.read_text() for p in (self.home / "one").iterdir()}, "한 테스트가 남긴 화면도 모두 꺼낸다")
        other = self.home / "other"
        other.mkdir()
        self.assertNotEqual(0, self.ios("shots", "ui.xcresult", str(other)).returncode, "있던 폴더에 섞지 않는다")
        other.rmdir()
        r = self.ios("shots", "ui.xcresult", str(self.home / "none"), EMPTY="1")
        self.assertNotEqual(0, r.returncode)
        self.assertIn("남긴 화면이 없다", r.stderr)
        self.assertEqual(0, self.ios("shots", "ui.xcresult", str(other), CASE="1").returncode)
        self.assertEqual(["0", "1"], sorted(p.read_text() for p in other.iterdir()))
        for kind in ("jpg", "jpeg", "heic"):
            self.assertEqual(0, self.ios("shots", "ui.xcresult", str(self.home / kind), KIND=kind).returncode, kind)
            self.assertEqual({f"Home.{kind}", f"Home (2).{kind}"}, {p.name for p in (self.home / kind).iterdir()})
            self.assertEqual(["0", "1"], sorted(p.read_text() for p in (self.home / kind).iterdir()))


if __name__ == "__main__":
    unittest.main()
