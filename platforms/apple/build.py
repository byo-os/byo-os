"""Build the native shell and controllers. Run from the repository root."""
import os
from pathlib import Path
import plistlib
import re
import shutil
import subprocess
import sys

ROOT = Path.cwd()
HERE = Path(__file__).resolve().parent
TARGET = ROOT / "target"
APPS = {p.parent.name: re.search(r'^name = "([^"]+)"', p.read_text(), re.M)[1]
        for p in sorted(ROOT.glob("apps/*/Cargo.toml"))}
PROVIDERS = ["calendar","contacts","mail","fonts","weather","dictionary","clipboard","passwords","messages","backup","settings"]
SDK = sys.argv[1] if len(sys.argv) > 1 else "macosx"
RUST, SWIFT = {
    "macosx": ("", "arm64-apple-macos14"),
    "iphonesimulator": ("aarch64-apple-ios-sim", "arm64-apple-ios17.0-simulator"),
    "iphoneos": ("aarch64-apple-ios", "arm64-apple-ios17.0")
}[SDK]
WORK = TARGET / "apple" / SDK
BUNDLE = WORK / "BYO.app"
CARGO = ["cargo"]
if RUST:
    os.environ.setdefault("IPHONEOS_DEPLOYMENT_TARGET","17.0")
else:
    os.environ.setdefault("MACOSX_DEPLOYMENT_TARGET","14.0")


def write(path, content):
    if not path.exists() or path.read_text() != content:
        path.write_text(content)

def web_controller():
    # The installed site controller uses the web service's portable URL,
    # launch and address logic. It needs no Ladybird process or GPU transport.
    service = WORK / "web-types"
    service.mkdir(exist_ok=True)
    write(service / "Cargo.toml", """[package]
name = "byo-webview"
version = "0.1.0"
edition.workspace = true
[lib]
path = "types.rs"
[dependencies]
byo.workspace = true
byo-kit.workspace = true
serde_json = "1"
base64 = "0.22"
""")
    web = ROOT / "services/webview/src"
    write(service / "types.rs", "".join(
        f'#[path="{web}/{name}.rs"] pub mod {name};\n' for name in ("url", "address", "launch")))
    source = ROOT / "apps/web-app"
    target = WORK / "site-controller"
    target.mkdir(exist_ok=True)
    deps = (source / "Cargo.toml").read_text().split(".dependencies]\n", 1)[1]
    deps = deps.replace("../../services/webview", "../web-types")
    write(target / "Cargo.toml", """[package]
name = "entry-web-app"
version = "0.1.0"
edition.workspace = true
[lib]
path = "site.rs"
[dependencies]
""" + deps)
    # Each installed site owns its own pipes. No process-global stdin or
    # stdout, so multiple sites can stay alive at the same time.
    body = (source / "src/lib.rs").read_text()
    body = re.sub(r'^#!\[cfg\(.*$', '', body, flags=re.M)
    body = re.sub(r'^(pub )?mod (\w+);', lambda m:
                  f'#[path="{source}/src/{m[2]}.rs"] {m[0]}', body, flags=re.M)
    body = body.replace("pub fn main() {", """pub use byo_webview::url::Url;
pub fn run_embedded(input: std::fs::File, output: std::fs::File, args: &[String]) {""")
    body = body.replace("std::env::args()", "args.to_vec().into_iter()")
    body = body.replace("io::stdout()", "output").replace("byo_kit::input::read(", "byo_kit::input::read_from(input, ")
    body = body.replace("with_writer(io::stderr).init();", "with_writer(io::stderr).try_init().ok();")
    body = body.replace("std::process::exit(1);", "return;")
    write(target / "site.rs", body)


def manifest():
    web_controller()
    # Give each binary a library entry point without changing desktop crates.
    WORK.mkdir(parents=True, exist_ok=True)
    workspace = (ROOT / "Cargo.toml").read_text().split("[workspace.package]")[1].split("[profile.")[0]
    workspace = workspace.replace('path = "libs/', f'path = "{ROOT}/libs/').replace('path = "services/', f'path = "{ROOT}/services/')
    config = f'''[workspace]
resolver = "2"
[workspace.package]{workspace}
[profile.dev]
debug = false
incremental = false
[package]
name = "byo-apple"
version = "0.1.0"
edition.workspace = true
[lib]
path = "{HERE}/src/lib.rs"
crate-type = ["staticlib"]
[dependencies]
byo.workspace = true
byo-kit.workspace = true
toml_edit = "0.22"
tracing.workspace = true
byo-cameras.workspace = true
entry-web-app = {{ path = "site-controller" }}
byo-orchestrator = {{ path = "{ROOT}/system/orchestrator" }}
byo-runtime = {{ path = "{ROOT}/libs/runtime", features = ["bridge", "links", "layout"] }}
taffy = {{ version = "0.14", default-features = false, features = ["std", "taffy_tree", "flexbox"] }}
byo-calculator = {{ path = "{ROOT}/apps/calculator", default-features = false }}
byo-character-map = {{ path = "{ROOT}/apps/character-map", default-features = false }}
byo-characters = {{ path = "{ROOT}/services/characters", default-features = false }}
serde_json = "1"
alacritty_terminal = {{ version = "=0.25.1", default-features = false }}
base64 = "0.22"
image-webp = "0.2"
image = {{ version = "0.25", default-features = false, features = ["jpeg", "png", "webp"] }}
tiny-skia = {{ version = "0.12", default-features = false, features = ["simd", "std"] }}
ttf-parser = "0.25"
flate2 = "1"
'''
    if not RUST:
        config += 'tokio = { version = "1", features = ["sync"] }\n'
    modules = []
    for name in ("gallery","trails","tally"):
        modules.append(f'#[path="{ROOT}/examples/{name}/mod.rs"] mod {name};')
    # Reuse the web examples' platform-independent controller adapters.
    for name in ("characters","filepad"):
        source = (ROOT / f"platforms/web/examples/{name}.rs").read_text()
        source = source.split("#[unsafe(no_mangle)]")[0].split("fn main()")[0]
        source = source.replace("mod common;", "").replace("struct App {","pub struct App {")
        source = re.sub(r"    fn (new|start|update)\(",r"    pub fn \1(",source)
        write(WORK / f"{name}.rs",source)
        modules.append(f'#[path="{WORK}/{name}.rs"] mod {name};')
    write(WORK / "portable.rs","\n".join(modules))
    arms = ['"web-app" => entry_web_app::run_embedded(input,output,&arguments),']
    if RUST:
        config += f'byo-capture = {{ path = "{ROOT}/services/capture" }}\n'
        metrics = WORK / "metrics"
        metrics.mkdir(exist_ok=True)
        write(metrics / "Cargo.toml", f"""[package]
name = "byo-apple-metrics"
version = "0.1.0"
edition.workspace = true
[lib]
path = "{HERE}/src/metrics.rs"
[dependencies]
libc = "0.2"
mach2 = "0.5"
sysinfo = {{ version = "0.39.6", default-features = false, features = ["apple-sandbox", "component", "disk", "system", "user"] }}
""")
    if not (WORK / "assets").exists():
        (WORK / "assets").symlink_to(ROOT / "assets")
    packages = dict(APPS)
    packages.update({"service-"+name:"byo-"+name for name in PROVIDERS})
    for name, package in packages.items():
        if not RUST and name != "camera":
            continue
        if name in ("web-app", "browser", "calculator", "character-map"):
            continue  # WKWebView replaces the external engine
        source = ROOT / "services" / name[8:] if name.startswith("service-") else ROOT / "apps" / name
        dest = WORK / "apps" / name
        dest.mkdir(parents=True, exist_ok=True)
        dep = "entry-" + name
        config += f'{dep} = {{ path = "apps/{name}" }}\n'
        arms.append(f'"{name}" => {dep.replace("-", "_")}::run_embedded(input,output,&arguments),')
        original = (source / "Cargo.toml").read_text()
        if RUST:
            original = re.sub(r'^sysinfo = .*$', f'sysinfo = {{ package = "byo-apple-metrics", path = "{metrics}" }}', original, flags=re.M)
        original = re.sub(r'\[\[bin\]\].*?\[dependencies\]', '[dependencies]', original, flags=re.S)
        original = re.sub(r'\[lib\].*?\[dependencies\]', '[dependencies]', original, flags=re.S)
        original = re.sub(r'^default-run.*$', '', original, flags=re.M)
        original = original.replace("[package]", "[package]\nautobins = false")
        original = original.replace(f'name = "{package}"', f'name = "{dep}"', 1)
        original = original.replace('path = "..', f'path = "{source}/..')
        if (source / "src/lib.rs").exists():
            original = original.replace("[dependencies]", f'[dependencies]\n{package} = {{ path = "{source}" }}')
        write(dest / "Cargo.toml", original + '\n[lib]\npath = "src/main.rs"\n')
        (dest / "src").mkdir(exist_ok=True)
        for path in [*source.iterdir(), *(source / "src").iterdir()]:
            link = dest / path.relative_to(source)
            if not link.exists() and path.name not in ("main.rs", "Cargo.toml"):
                link.symlink_to(path)
        body = (source / "src/main.rs").read_text()
        body = body.replace("io::stdout()", "apple_io::output()").replace("io::stdin()", "apple_io::input()")
        body = body.replace("byo_kit::input::read(", "byo_kit::input::read_from(apple_io::input(), ")
        body = body.replace("tracing_subscriber::fmt().with_writer(io::stderr).init();", "let _ = tracing_subscriber::fmt().with_writer(io::stderr).try_init();")
        body = body.replace("std::env::args()", "apple_io::arguments()").replace("std::env::args_os()", "apple_io::arguments().map(std::ffi::OsString::from)")
        # End the controller's thread, never the entire iOS application.
        body = body.replace("std::process::exit(", "apple_io::exit(")
        write(dest / "src/main.rs", body + "\n" + (HERE / "src/entry.rs").read_text())
    write(WORK / "registry.rs", "match name {\n" + "\n".join(arms) + "\n_ => return false,\n}")
    write(WORK / "Cargo.toml", config)
    if not (WORK / "Cargo.lock").exists():
        shutil.copy(ROOT / "Cargo.lock", WORK / "Cargo.lock")

def rust():
    manifest()
    if not RUST and "--bridge" not in sys.argv:
        subprocess.check_call(CARGO + ["build", "--locked", "--bins"] + [s for package in list(APPS.values()) + ["byo-"+n for n in PROVIDERS] for s in ("-p", package)])
    subprocess.check_call(CARGO + ["build", "--manifest-path", WORK / "Cargo.toml", "--target-dir", TARGET,
                                    "--lib"] + (["--target", RUST] if RUST else []))

if __name__ == "__main__":
    if "--swift" not in sys.argv:
        rust()

def package():
    mac = not RUST
    executable = BUNDLE / "Contents/MacOS" if mac else BUNDLE
    executable.mkdir(exist_ok=True, parents=True)
    palette = (ROOT/"system/compositor/src/style/palette.rs").read_text()
    theme = (ROOT/"system/compositor/src/style/theme.rs").read_text()
    def spacings(section):
        body = theme.split("const " + section + ":", 1)[1].split("];", 1)[0]
        return {key: float(value) for key, value in re.findall(r'\("([\w-]+)", ([\d.]+)\)', body)}
    padding = spacings("PADDINGS")
    phone = spacings("PHONE")
    phone_padding = {key: max(value, phone.get(key + "-padding", 0))
                     for key, value in padding.items()}
    shades = re.findall(r'\("(\w+)", (\d+)\) => Some\(Color::srgba_u8\(0x(..), 0x(..), 0x(..), 255',palette)
    colors = {f"{family}-{number}": f"#{r}{g}{b}" for family,number,r,g,b in shades}
    symbols = set()
    for source in ("apps","services","libs/kit"):
        for path in (ROOT/source).rglob("*.rs"):
            symbols.update(re.findall(r"sf:([a-zA-Z0-9.]+)",path.read_text()))
    # Freedesktop icon names in the installed application descriptors.
    aliases = dict(line.split() for line in (HERE / "icons.txt").read_text().splitlines() if line.strip())
    catalog = {}
    for name in APPS:
        desktop = next((ROOT/"apps"/name).glob("*.desktop"),None)
        if desktop:
            data = dict(line.split("=",1) for line in desktop.read_text().split("\n[",1)[0].splitlines() if "=" in line)
            catalog[name] = {k:data.get(k,"") for k in ("Name","StartupWMClass","Categories","Comment","MimeType")}
            catalog[name]["Symbol"] = aliases.get(data.get("Icon"),"app")
    profile = os.environ.get("APPLE_PROFILE") if SDK == "iphoneos" else None
    identifier = "org.byo.Native"
    sign_options = []
    if profile:
        if not os.environ.get("APPLE_IDENTITY"):
            raise SystemExit("An iOS signing identity is required with APPLE_PROFILE")
        mobile = plistlib.loads(subprocess.check_output(["security","cms","-D","-i",profile]))
        grants = mobile["Entitlements"]
        prefix, allowed = grants["application-identifier"].split(".",1)
        identifier = os.environ.get("APPLE_BUNDLE_ID",identifier if allowed.endswith("*") else allowed)
        if not (identifier == allowed or allowed.endswith("*") and identifier.startswith(allowed[:-1])):
            raise SystemExit("The provisioning profile does not cover APPLE_BUNDLE_ID")
        permissions = {"application-identifier":prefix+"."+identifier,
                       "com.apple.developer.team-identifier":mobile["TeamIdentifier"][0],
                       "get-task-allow":bool(grants.get("get-task-allow"))}
        entitlements = WORK / "Entitlements.plist"
        entitlements.write_bytes(plistlib.dumps(permissions))
        sign_options = ["--entitlements",entitlements]
        shutil.copyfile(profile,BUNDLE / "embedded.mobileprovision")
    elif SDK == "iphoneos":
        (BUNDLE / "embedded.mobileprovision").unlink(missing_ok=True)
    handlers = {}
    for line in (ROOT/"services/apps/src/mimeapps.list").read_text().splitlines():
        if "=" in line and not line.startswith("#"):
            mime, descriptor = line.split("=", 1)
            name = descriptor.removeprefix("byo-").removesuffix(".desktop")
            if name in catalog:
                handlers[mime] = name
    # Only claim formats advertised by a controller. Alternate rank keeps
    # the user's preferred handler in charge of double-clicks.
    mimes = sorted({mime for entry in catalog.values() for mime in entry["MimeType"].split(";")
                    if mime and not mime.startswith(("x-scheme-handler/", "inode/"))})
    resolver = WORK / "document-extensions"
    subprocess.check_call(["rustc", "--edition=2024", HERE / "tools/extensions.rs", "-o", resolver])
    extensions = subprocess.check_output([resolver, *mimes])
    registry = plistlib.loads(subprocess.check_output(
        ["xcrun", "swift", HERE / "tools/DocumentTypes.swift", *mimes], input=extensions))
    document_types = registry["mime"]
    if "public.plain-text" not in document_types:
        raise SystemExit("The Apple type registry has no plain-text handler")
    info = dict(PortableMIMETypes=registry["portable"], DocumentExtensions=registry["extensions"], DocumentMIMETypes=document_types, CFBundleDocumentTypes=[dict(
                CFBundleTypeName="BYO Documents", CFBundleTypeRole="Viewer",
                LSHandlerRank="Alternate", LSItemContentTypes=sorted(document_types))],
                Paddings=padding, PhonePaddings=phone_padding, DefaultHandlers=handlers, Applications=catalog,IconAliases=aliases,Palette=colors, Symbols=sorted(symbols), CFBundleIdentifier=identifier, CFBundleName="BYO",
                CFBundleExecutable="BYO", CFBundlePackageType="APPL",
                CFBundleVersion="1", CFBundleShortVersionString="1.0",
                Controllers={**APPS, **{name:"" for name in ("trails","tally","gallery","filepad")}}, NSCameraUsageDescription="Take pictures and record video.",
                NSMicrophoneUsageDescription="Record sound and video.",
                NSPhotoLibraryUsageDescription="Open photos and videos.")
    # Ship the same faces and licenses used by the fonts provider. Never
    # depend on the compile-time checkout path on a device.
    assets = (BUNDLE / "Contents/Resources" if mac else BUNDLE) / "Assets"
    # Installed builds use the same data-directory lookup as Linux. The
    # source checkout is unavailable to a sandboxed phone or a copied app.
    guides = assets.parent / "Share/byo-os/help"
    guides.mkdir(parents=True, exist_ok=True)
    topics = {p.stem: p for p in (ROOT / "apps/help/pages").glob("*.md")}
    for page in (ROOT / "apps").glob("*/HELP.md"):
        if page.parent.name in topics:
            raise SystemExit(f"Duplicate Help topic: {page.parent.name}")
        topics[page.parent.name] = page
    for name, page in topics.items():
        shutil.copy2(page, guides / (name + ".md"))
    for stale in guides.glob("*.md"):
        if stale.stem not in topics:
            stale.unlink()
    source = ROOT / "assets/fonts"
    faces = []
    for item in sorted(source.rglob("*")):
        if not item.is_file() or item.suffix.lower() not in (".ttf", ".otf", ".ttc", ".txt"):
            continue
        dest = assets / "fonts" / item.relative_to(source)
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(item, dest)
        if item.suffix.lower() != ".txt":
            faces.append(str(dest.relative_to(BUNDLE)))
    if not faces:
        raise SystemExit("Missing BYO fonts in assets/fonts")
    if mac:
        info.update(ATSApplicationFontsPath="Assets/fonts")
    else:
        info.update(UIAppFonts=faces)
    if mac:
        info.update(LSMinimumSystemVersion="14.0", NSPrincipalClass="NSApplication")
        for binary in list(APPS.values()) + ["byo-"+n for n in PROVIDERS]:
            shutil.copy2(TARGET / "debug" / binary, executable / binary)
    else:
        info.update(MinimumOSVersion="17.0", UIApplicationSupportsIndirectInputEvents=True, UIDeviceFamily=[1,2], UILaunchScreen={},
                    LSSupportsOpeningDocumentsInPlace=True,
                    UIApplicationSceneManifest=dict(UIApplicationSupportsMultipleScenes=True),
                    UISupportedInterfaceOrientations=["UIInterfaceOrientationPortrait","UIInterfaceOrientationLandscapeLeft","UIInterfaceOrientationLandscapeRight"],
                    **{"UISupportedInterfaceOrientations~ipad":["UIInterfaceOrientationPortrait","UIInterfaceOrientationPortraitUpsideDown","UIInterfaceOrientationLandscapeLeft","UIInterfaceOrientationLandscapeRight"]},
                    CFBundleSupportedPlatforms=["iPhoneOS" if SDK=="iphoneos" else "iPhoneSimulator"])
    ((BUNDLE / "Contents" if mac else BUNDLE) / "Info.plist").write_bytes(plistlib.dumps(info))
    sdkpath = subprocess.check_output(["xcrun","--sdk",SDK,"--show-sdk-path"],text=True).strip()
    subprocess.check_call(["xcrun","--sdk",SDK,"swiftc","-sdk",sdkpath,"-target",SWIFT,"-swift-version","5",
        "-whole-module-optimization", "-num-threads", str(min(4, os.cpu_count() or 1)),
        "-import-objc-header", HERE / "Apple.h", "-parse-as-library", *sorted(HERE.glob("*.swift")),
        TARGET / RUST / "debug/libbyo_apple.a","-o",executable/"BYO","-Xlinker","-dead_strip",
        "-framework","Security","-framework","CoreFoundation","-framework","SystemConfiguration","-lc++",
        "-lz","-liconv","-lresolv"])
    if SDK != "iphoneos" or profile:
        identity = os.environ["APPLE_IDENTITY"] if profile else "-"
        subprocess.check_call(["codesign","--force","--sign",identity,*sign_options,BUNDLE])
        subprocess.check_call(["codesign","--verify",BUNDLE])
    print(BUNDLE)

if __name__ == "__main__" and "--bridge" not in sys.argv:
    package()
