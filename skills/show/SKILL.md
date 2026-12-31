---
name: show
description: 앱을 진짜로 켜서 원하는 동작이 되는지 써 보고 화면을 보여 준다. iOS 앱은 시뮬레이터, Android 앱은 에뮬레이터, 웹은 브라우저로 한다. "잘 되는지 보여 줘", "시뮬레이터로 확인해 줘", "화면 보여 줘", "켜서 눌러 봐 줘"에 쓴다. mode 가 화면을 바꾼 뒤 동작을 확인할 때 스스로 쓴다.
---

# show

테스트가 통과했다는 말 대신, 켜서 써 본 화면을 보여 준다. 아무 코드도 고치지 않는다. 틀린 동작을 찾으면 알리고, 고치는 일은 mode 스킬이 한다.

플러그인 폴더(`<bcode>`)는 `${CLAUDE_PLUGIN_ROOT}` 다. 켜는 법, 끄는 법, 기록하는 법의 공통 규칙은 `../mode/references/run.md` 에 있다. 먼저 읽는다.

## 순서

1. **무엇을 볼지 적는다.** "쿠폰을 넣으면 합계가 줄어든다"처럼 한 일과 보여야 하는 것을 짝으로 적는다. 잘되는 길, 빈 값이나 실패, 바꾸지 않은 옆 화면 하나를 넣는다. 사용자가 고른 것이 있으면 그것부터 한다. 무엇을 볼지 모르면 이번 브랜치에서 바뀐 화면을 본다.
2. **켜고 누른다.** 아래에서 맞는 것을 쓴다. 켜는 데 비밀 값이나 계정이 필요하면 사용자에게 맡긴다.
3. **화면마다 찍고, 찍은 그림을 직접 연다.** 보여야 하는 것이 정말 있는지, 글이 잘리거나 겹치지 않는지, 오류가 떠 있지 않은지 본다. 열어 보지 않은 그림을 됐다고 하지 않는다. 고객 정보가 보이면 시험 자료로 바꿔 다시 찍는다.
4. **보여 준다.** 그림의 전체 경로를 적고, 사용자의 화면에 `open <폴더>` 로 띄운다. 앱이나 브라우저는 사용자가 직접 눌러 볼 수 있게 켜 둔다고 알리고, 다 봤다고 하면 내가 켠 것만 끈다. 다른 스킬이 불렀으면 확인하고 바로 끈다.
5. 커밋한 코드로 확인했으면 `run.md` 의 "써 보기"대로 기록한다.

그림은 레포 밖의 임시 폴더에 둔다. 커밋하지 않는다.

## iOS 앱 (시뮬레이터)

```bash
sh "<bcode>/skills/show/scripts/ios.sh" open <프로젝트 폴더> <스킴> ["iPhone 17"] [-- CODE_SIGNING_ALLOWED=NO]
sh "<bcode>/skills/show/scripts/ios.sh" shot <기기 id> <파일.png>
```

`open` 은 빌드하고, 쓰고 버리는 시뮬레이터를 새로 만들어 앱을 켜고, 사용자가 볼 창을 띄운다. 사용자가 켜 둔 시뮬레이터에는 설치하지 않는다. 새 기기라 앱의 자료와 로그인은 비어 있다. 같은 폴더의 프로젝트나 워크스페이스를 다른 실행이 빌드하고 있으면 끝날 때까지 기다린다. 끝에 `창 띄우지 못했다`가 나오면 사용자에게 직접 눌러 보라고 하지 않는다. 종류를 주지 않으면 가장 새 iOS 의 아이폰을 쓴다. 빌드 설정(Debug, Staging)은 스킴의 Run 을 따르고, 끝에 `빌드 설정 <이름>` 으로 나온다. 스킴의 Run 에 켜 둔 실행 인자와 환경 변수도 함께 준다. Run 의 Pre-action 은 돌리지 못하고, 있으면 있다고 알린다. 그것이 서버를 고르면 앱을 누르지 않고 사용자에게 말한다. 서명처럼 빌드에 줄 설정은 `--` 뒤에 적고, 아래의 테스트 명령에도 똑같이 준다. 스킴의 이름은 `xcodebuild -list` 로 본다. 처음에는 1~2분 걸린다.

`simctl` 은 화면을 누르지 못한다. 누르는 방법은 위에서부터 되는 것을 쓴다.

1. **UI 테스트.** 레포에 XCUITest 가 있으면 볼 동작의 테스트를 만들거나 있는 것을 쓰고, 화면마다 그림을 남긴다. 다음에도 저절로 확인되고 커버리지에도 들어간다. 테스트를 레포에 더하는 것은 코드를 고치는 일이므로, 보여 달라고만 했으면 레포의 사본에서 한다. 레포에 더했으면 커밋하고 그 커밋으로 확인한다. 동작 확인의 기록은 커밋한 코드에만 남는다.
   ```swift
   let shot = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
   shot.name = "2-쿠폰을 넣은 뒤"
   shot.lifetime = .keepAlways
   add(shot)
   ```
   ```bash
   cd <프로젝트 폴더>
   xcodebuild test <open 이 낸 프로젝트> -scheme <스킴> -configuration <open 이 낸 빌드 설정> -destination 'id=<기기 id>' -only-testing:<타깃/클래스/메서드> -resultBundlePath <새 폴더>/ui.xcresult
   sh "<bcode>/skills/show/scripts/ios.sh" shots <새 폴더>/ui.xcresult <아직 없는 그림 폴더>
   ```
   누르기 전에 UI 테스트가 켜는 앱이 `open` 이 낸 `앱 <번들 id>` 와 같은지 본다. 운영용 앱을 켜는 테스트일 수 있다. 위의 테스트 명령에서 `test` 와 그 뒤의 `-only-testing`, `-resultBundlePath` 를 빼고 `-showBuildSettings build-for-testing` 을 붙여 돌린다. UI 테스트 타깃의 `TEST_TARGET_NAME` 이 켜는 타깃이고, 그 타깃의 `PRODUCT_BUNDLE_IDENTIFIER` 를 견준다. 테스트가 `XCUIApplication(bundleIdentifier:)` 로 켜면 거기에 적힌 것을 본다. 다르면 돌리지 않는다.
   UI 테스트가 켜는 앱에는 스킴의 실행 인자와 환경 변수가 가지 않는다. `open` 이 `실행 설정` 을 냈으면 테스트에서 `app.launchArguments` 와 `app.launchEnvironment` 에 같은 것을 준다. 시험 서버를 고르는 값이 빠지면 진짜 서버를 누르게 된다.
   스킴의 Test 가 Run 과 다른 빌드 설정을 쓰면 `-configuration` 없이는 다른 서버에 붙은 다른 앱을 보게 된다. `-project`, `-workspace`, `-configuration` 은 두 번 주면 실패한다. `--` 뒤에 이미 적은 것은 한 번만 쓴다. 그 설정으로 테스트를 빌드할 수 없으면 `-configuration` 을 빼고 돌리지 않는다. 진짜 서버에 붙은 앱을 누를 수 있다. 까닭을 답에 적고 아래의 다른 방법을 쓴다.
2. **바로 여는 주소.** 앱이 딥링크를 받으면 `xcrun simctl openurl <기기 id> <주소>` 로 그 화면을 연다.
3. **화면 조작 도구.** `open` 이 `창 떴다`를 냈고 Mac 화면을 누를 수 있는 도구가 있으면 시뮬레이터 창을 누른다. 누르기 전에 그 창이 새 기기의 것인지 `shot` 으로 찍은 그림과 견준다. `창 띄우지 못했다`가 나왔으면 보이는 창은 사용자의 기기이므로 누르지 않는다.

셋 다 안 되면 첫 화면까지만 봤다고 말한다. 사용자가 다 봤다고 하면(다른 스킬이 불렀으면 확인을 마치면) `sh "<bcode>/skills/show/scripts/ios.sh" close <기기 id>` 로 끄고 지운다. `open` 이 만들지 않은 기기는 찍지도 끄지도 않는다. 창을 띄운 앱은 그대로 둔다.

## 웹

1. `run.md` 대로 개발 서버를 켜고 주소가 열리는지 본다. 이미 쓰는 포트면 다른 포트를 쓴다.
2. 브라우저를 다루는 도구가 있으면 그것으로 열어 누르고 화면마다 찍는다. 없고 레포에 Playwright 가 있으면 짧은 스크립트를 임시 폴더에 써서 같은 일을 한다. 둘 다 없으면 깔려 있는 Chrome 으로 첫 화면만 찍고, 누르는 데 무엇을 설치할지 묻는다. 이 방법은 누르지 못하고, 창의 너비가 500px 아래로 내려가지 않는다.
   ```bash
   "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" --headless=new --user-data-dir=<새 폴더> --window-size=1280,900 --virtual-time-budget=6000 --screenshot=<파일.png> <주소>
   ```
3. 좁은 화면(390px)과 넓은 화면(1280px)을 모두 찍고, 콘솔의 오류와 실패한 요청도 본다.

## Android 앱 (에뮬레이터)

연결된 진짜 휴대폰을 건드리지 않게 에뮬레이터 하나를 정해 두고 한다. `emulator -list-avds` 의 하나를 `emulator -avd <이름> -read-only -no-snapshot` 으로 켠다. 사용자가 쓰던 에뮬레이터여도 바꾼 것이 저장되지 않고 끄면 사라진다. 이 옵션 없이 켜지 않고, 이미 켜져 있던 에뮬레이터는 쓰지 않는다. 이어서 `adb devices` 에서 새로 생긴 `emulator-<번호>` 를 `export ANDROID_SERIAL=emulator-<번호>` 로 정한다. 셸을 새로 열 때마다 다시 정한다. 에뮬레이터를 켤 수 없으면 휴대폰으로 대신하지 않고 못 했다고 말한다.

`./gradlew installDebug` 로 설치하고 `adb shell am start -n <앱/화면>` 으로 켠다. 누르기는 Compose UI 테스트나 `adb shell input tap`, 찍기는 `adb exec-out screencap -p > <파일.png>` 다.

## 답

| 한 일 | 보여야 하는 것 | 본 것 | 그림 |
|---|---|---|---|

이 표를 먼저 쓴다. 다르게 나온 것은 맨 위에 쓴다. 누르지 못해 보지 못한 것도 적는다.
