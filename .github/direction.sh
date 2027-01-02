# For a while: what AppKit and UIKit go by for the direction of an app. It makes the smallest app there can be in several ways.
set -u
T=$(mktemp -d); cd "$T"
cat > mac.swift <<'X'
import AppKit
let e = ProcessInfo.processInfo.environment
switch e["WAY"] ?? "" {
case "register": UserDefaults.standard.register(defaults: ["AppleTextDirection": true, "NSForceRightToLeftWritingDirection": true])
case "volatile": UserDefaults.standard.setVolatileDomain(["AppleTextDirection": "YES", "NSForceRightToLeftWritingDirection": "YES"], forName: UserDefaults.argumentDomain)
case "stored": UserDefaults.standard.set(true, forKey: "AppleTextDirection"); UserDefaults.standard.set(true, forKey: "NSForceRightToLeftWritingDirection")
default: break
}
let app = NSApplication.shared
let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 300), styleMask: [.titled, .closable, .miniaturizable], backing: .buffered, defer: false)
let split = NSSplitView()
print("RESULT mac \(e["NAME"] ?? "") app=\(app.userInterfaceLayoutDirection.rawValue) view=\(split.userInterfaceLayoutDirection.rawValue) title=\(window.windowTitlebarLayoutDirection.rawValue) close=\(window.standardWindowButton(.closeButton)!.frame.minX) \(Bundle.main.preferredLocalizations) \(Bundle.main.localizations)")
X
cat > phone.swift <<'X'
import UIKit
@main class D: UIResponder, UIApplicationDelegate {
  func application(_ a: UIApplication, didFinishLaunchingWithOptions o: [UIApplication.LaunchOptionsKey: Any]?) -> Bool {
    print("RESULT phone \(Bundle.main.bundleIdentifier!) app=\(a.userInterfaceLayoutDirection.rawValue) view=\(UITabBar().effectiveUserInterfaceLayoutDirection.rawValue) \(Bundle.main.preferredLocalizations) \(Bundle.main.localizations)")
    exit(0)
  }
}
X
swiftc mac.swift -o mac || exit 1
xcrun --sdk iphonesimulator swiftc -parse-as-library -sdk "$(xcrun --sdk iphonesimulator --show-sdk-path)" -target arm64-apple-ios17.0-simulator phone.swift -o phone || exit 1
info() { # id program more
  echo "<?xml version=\"1.0\" encoding=\"UTF-8\"?><plist version=\"1.0\"><dict><key>CFBundleIdentifier</key><string>$1</string><key>CFBundleExecutable</key><string>$2</string><key>CFBundleName</key><string>T</string><key>CFBundlePackageType</key><string>APPL</string><key>CFBundleDevelopmentRegion</key><string>en</string><key>CFBundleShortVersionString</key><string>1</string><key>CFBundleVersion</key><string>1</string>$3</dict></plist>"
}
list='<key>CFBundleLocalizations</key><array><string>ar</string><string>en</string></array>'
strings() { mkdir -p "$1/ar.lproj" "$1/en.lproj"; for l in ar en; do echo '"CFBundleDisplayName" = "T";' > "$1/$l.lproj/InfoPlist.strings"; done; }
mac() { # name way list|"" strings|""
  a=$1.app/Contents; mkdir -p $a/MacOS $a/Resources; cp mac $a/MacOS/mac; info org.byo.t.$1 mac "$3" > $a/Info.plist
  [ -n "$4" ] && strings $a/Resources
  env -u LC_ALL -u LANG NAME=$1 WAY=$2 $a/MacOS/mac
}
defaults write -g AppleLanguages -array ar en; defaults write -g AppleLocale ar_EG
mac none "" "" ""; mac listed "" "$list" ""; mac strings "" "" yes; mac both "" "$list" yes
mac register register "$list" ""; mac volatile volatile "$list" ""; mac stored stored "$list" ""
mkdir empty.app; cp -R listed.app/Contents empty.app/; mkdir empty.app/Contents/Resources/ar.lproj; NAME=empty env -u LC_ALL -u LANG empty.app/Contents/MacOS/mac
NAME=arguments listed.app/Contents/MacOS/mac -AppleTextDirection YES -NSForceRightToLeftWritingDirection YES
defaults write -g AppleLanguages -array en-US; defaults write -g AppleLocale en_US
phone=$(xcrun simctl list devices available -j | python3 -c "import json,sys; print([d['udid'] for a in json.load(sys.stdin)['devices'].values() for d in a if 'iPhone' in d['name']][0])")
xcrun simctl boot "$phone"; xcrun simctl bootstatus "$phone" -b > /dev/null
xcrun simctl spawn "$phone" defaults write -g AppleLanguages -array ar en; xcrun simctl spawn "$phone" defaults write -g AppleLocale ar_EG
for w in listed strings; do
  a=p-$w.app; mkdir $a; cp phone $a/; [ $w = listed ] && m=$list || { m=; strings $a; }
  info org.byo.t.$w phone "$m" > $a/Info.plist; codesign -s - $a
  xcrun simctl install "$phone" $a; xcrun simctl launch --console-pty "$phone" org.byo.t.$w 2>&1 | grep RESULT
done
true
