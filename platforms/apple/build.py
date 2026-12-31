"""Build one native app bundle for each application. Run from the repository root.

    python3 platforms/apple/build.py <sdk> [--swift | --bridge] [--app NAME]...

The host is a framework. Every bundle has a copy of it (an APFS clone, which
takes no space), a tiny executable, and only the programs that its app needs."""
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
# These parts of the desktop are what macOS and iOS have themselves.
SHELL = ("commands", "desktop", "launcher", "panel")
APPS = {p.parent.name: re.search(r'^name = "([^"]+)"', p.read_text(), re.M)[1]
        for p in sorted(ROOT.glob("apps/*/Cargo.toml"))
        if p.parent.name not in SHELL}
SDK = sys.argv[1] if len(sys.argv) > 1 else "macosx"
RUST, SWIFT = {
    "macosx": ("", "arm64-apple-macos14"),
    "iphonesimulator": ("aarch64-apple-ios-sim", "arm64-apple-ios17.0-simulator"),
    "iphoneos": ("aarch64-apple-ios", "arm64-apple-ios17.0")
}[SDK]
WORK = TARGET / "apple" / SDK
FRAMEWORK = WORK / "BYOHost.framework"
BUNDLES = WORK / "Applications"
# Each with what makes its controller
EXAMPLES = {"trails": "trails::App", "tally": "tally::Tally::default()",
            "gallery": "gallery::App::default()", "filepad": "filepad::App::default()"}
# BYO/OS has a web engine of its own for these two, and the system has another
# one. So the host is the browser itself, and web-app runs without the engine.
# They are the only apps that the host knows by name, see WebShell in Sites.swift.
WEB = ("browser", "web-app")
ONLY = [sys.argv[i + 1] for i, arg in enumerate(sys.argv[:-1]) if arg == "--app"]
# Which kinds of objects each service has. The host uses the same list.
KINDS = {line.split()[0]: line.split()[1:] for line in
         (HERE / "providers.txt").read_text().splitlines() if line and line[0] != "#"}
PROVIDERS = [*KINDS, "settings"]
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


def is_inside(name):
    """Whether the controller of an app or service runs in the host: always on
    iOS, and on a Mac if it has a camera, which only the app itself may use"""
    cargo = ROOT / "apps" / name / "Cargo.toml"
    return bool(RUST) or name in EXAMPLES or cargo.exists() and "byo-cameras" in cargo.read_text()


def check_streams(name, source):
    # Only main.rs gets the streams of its own app below. Anything else that
    # used those of the process would break it silently, so stop here instead.
    for path in sorted((source / "src").rglob("*.rs")):
        relative = path.relative_to(source / "src")
        if str(relative) == "main.rs" or relative.parts[0] == "bin" or "test" in path.name:
            continue
        if (name, str(relative)) == ("remote-desktop", "ask.rs"):
            continue  # The program that ssh starts to ask for a password
        body = path.read_text().split("#[cfg(test)]")[0]
        for used in ("io::stdout()", "io::stdin()", "input::read(", "env::args", "process::exit("):
            if used in body:
                raise SystemExit(f"{path} uses {used}, which has to be in main.rs")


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
byo-characters = {{ path = "{ROOT}/services/characters" }}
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
    for name in ("filepad",):
        source = (ROOT / f"platforms/web/examples/{name}.rs").read_text()
        source = source.split("#[unsafe(no_mangle)]")[0].split("fn main()")[0]
        source = source.replace("mod common;", "").replace("struct App {","pub struct App {")
        source = re.sub(r"    fn (start|update)\(",r"    pub fn \1(",source)
        write(WORK / f"{name}.rs",source)
        modules.append(f'#[path="{WORK}/{name}.rs"] mod {name};')
    write(WORK / "portable.rs","\n".join(modules))
    write(WORK / "providers.txt", (HERE / "providers.txt").read_text())
    arms = [f'"{name}" => run!({made}),' for name, made in EXAMPLES.items()]
    arms += ['"web-app" => entry_web_app::run_embedded(input,output,&arguments),']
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
        if name in WEB or not is_inside(name):
            continue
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
        check_streams(name, source)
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

def clone(source, dest):
    if dest.is_dir() and not dest.is_symlink():
        shutil.rmtree(dest)
    dest.parent.mkdir(parents=True, exist_ok=True)
    subprocess.check_call(["cp", "-cR", source, dest])


def descriptors():
    """What the .desktop files say, by the name of the folder"""
    aliases = dict(line.split() for line in (HERE / "icons.txt").read_text().splitlines() if line.strip())
    catalog = {}
    for name in APPS:
        desktop = next((ROOT / "apps" / name).glob("*.desktop"), None)
        if desktop:
            data = dict(line.split("=", 1) for line in desktop.read_text().split("\n[", 1)[0].splitlines() if "=" in line)
            catalog[name] = {k: data.get(k, "") for k in ("Name", "StartupWMClass", "Categories", "Comment", "MimeType")}
            catalog[name]["Symbol"] = aliases.get(data.get("Icon"), "app")
            catalog[name]["Icon"] = data.get("Icon", "")
            catalog[name]["Accent"] = data.get("X-BYO-Accent", "")
    catalog["web-app"] = dict(Name="Web App", StartupWMClass="org.byo.WebApp", Categories="Network;",
                              Comment="Websites as apps", MimeType="", Symbol="globe", Icon="web-browser", Accent="")
    return catalog, aliases


def signing():
    """The identity, and what gives each app its identifier and entitlements"""
    profile = os.environ.get("APPLE_PROFILE") if SDK == "iphoneos" else None
    if not profile:
        return None, "-", lambda identifier, name: (identifier, None)
    identity = os.environ.get("APPLE_IDENTITY")
    if not identity:
        raise SystemExit("An iOS signing identity is required with APPLE_PROFILE")
    mobile = plistlib.loads(subprocess.check_output(["security", "cms", "-D", "-i", profile]))
    grants = mobile["Entitlements"]
    prefix, allowed = grants["application-identifier"].split(".", 1)

    def covers(identifier):
        return identifier == allowed or allowed.endswith("*") and identifier.startswith(allowed[:-1])

    def of(identifier, name):
        if chosen := os.environ.get("APPLE_BUNDLE_ID"):
            if len(ONLY) != 1:
                raise SystemExit("APPLE_BUNDLE_ID is for one app. Choose it with --app.")
            identifier = chosen
        elif not covers(identifier) and allowed.endswith(".*"):
            identifier = allowed[:-1] + name
        if not covers(identifier):
            raise SystemExit(f"The provisioning profile does not cover {identifier}")
        permissions = {"application-identifier": prefix + "." + identifier,
                       "com.apple.developer.team-identifier": mobile["TeamIdentifier"][0],
                       "get-task-allow": bool(grants.get("get-task-allow"))}
        groups = grants.get("com.apple.security.application-groups", [])
        if groups:
            permissions["com.apple.security.application-groups"] = groups[:1]
        return identifier, permissions
    return profile, identity, of


def framework(catalog, aliases, identity):
    """The host, with all that is the same for every app"""
    mac = not RUST
    inside = FRAMEWORK / "Versions/A" if mac else FRAMEWORK
    resources = inside / "Resources" if mac else inside
    resources.mkdir(parents=True, exist_ok=True)
    if mac:
        for link, target in (("Versions/Current", "A"), ("BYOHost", "Versions/Current/BYOHost"),
                             ("Resources", "Versions/Current/Resources")):
            if not (FRAMEWORK / link).is_symlink():
                (FRAMEWORK / link).symlink_to(target)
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
    handlers = {}
    for line in (ROOT/"services/apps/src/mimeapps.list").read_text().splitlines():
        if "=" in line and not line.startswith("#"):
            mime, descriptor = line.split("=", 1)
            name = descriptor.removeprefix("byo-").removesuffix(".desktop")
            if name in catalog:
                handlers[mime] = name
    # Only claim formats advertised by a controller.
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
    # An empty name is a controller inside of the host.
    controllers = {name: "" if is_inside(name) else APPS[name] for name in (*APPS, *EXAMPLES)}
    info = dict(PortableMIMETypes=registry["portable"], DocumentExtensions=registry["extensions"],
                DocumentMIMETypes=document_types, Paddings=padding, PhonePaddings=phone_padding,
                DefaultHandlers=handlers, Applications=catalog, IconAliases=aliases, Palette=colors,
                Symbols=sorted(symbols), Controllers=controllers,
                CFBundleIdentifier="org.byo.Host", CFBundleName="BYOHost", CFBundleExecutable="BYOHost",
                CFBundlePackageType="FMWK", CFBundleVersion="1", CFBundleShortVersionString="1.0")
    if RUST:
        info.update(MinimumOSVersion="17.0", CFBundleSupportedPlatforms=[PLATFORM])
    # Installed builds use the same data-directory lookup as Linux. The
    # source checkout is unavailable to a sandboxed phone or a copied app.
    guides = resources / "Share/byo-os/help"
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
    # Ship the same faces and licenses used by the fonts provider. Never
    # depend on the compile-time checkout path on a device.
    source = ROOT / "assets/fonts"
    faces = 0
    for item in sorted(source.rglob("*")):
        if not item.is_file() or item.suffix.lower() not in (".ttf", ".otf", ".ttc", ".txt"):
            continue
        dest = resources / "Assets/fonts" / item.relative_to(source)
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(item, dest)
        faces += item.suffix.lower() != ".txt"
    if not faces:
        raise SystemExit("Missing BYO fonts in assets/fonts")
    (resources / "Info.plist").write_bytes(plistlib.dumps(info))
    sdkpath = subprocess.check_output(["xcrun","--sdk",SDK,"--show-sdk-path"],text=True).strip()
    subprocess.check_call(["xcrun","--sdk",SDK,"swiftc","-sdk",sdkpath,"-target",SWIFT,"-swift-version","5",
        "-whole-module-optimization", "-num-threads", str(min(4, os.cpu_count() or 1)),
        "-emit-library", "-module-name", "BYOHost",
        "-import-objc-header", HERE / "Apple.h", "-parse-as-library", *sorted(HERE.glob("*.swift")),
        TARGET / RUST / "debug/libbyo_apple.a","-o",inside/"BYOHost","-Xlinker","-dead_strip",
        "-Xlinker","-install_name","-Xlinker",
        "@rpath/BYOHost.framework/" + ("Versions/A/BYOHost" if mac else "BYOHost"),
        "-Xlinker","-exported_symbol","-Xlinker","_byo_main",
        "-framework","Security","-framework","CoreFoundation","-framework","SystemConfiguration","-lc++",
        "-lz","-liconv","-lresolv"])
    if SDK != "iphoneos" or identity != "-":
        subprocess.check_call(["codesign", "--force", "--sign", identity, FRAMEWORK])
    main = WORK / "main.c"
    write(main, "void byo_main(void);\nint main(void) { byo_main(); return 0; }\n")
    # A simulator takes entitlements from this section, not from the signature.
    shared = []
    if SDK == "iphonesimulator":
        (WORK / "Shared.plist").write_bytes(plistlib.dumps({"com.apple.security.application-groups": [GROUP]}))
        shared = [f"-Wl,-sectcreate,__TEXT,__entitlements,{WORK / 'Shared.plist'}"]
    subprocess.check_call(["xcrun", "--sdk", SDK, "clang", "-isysroot", sdkpath, "-target", SWIFT, main,
        "-F", WORK, "-framework", "BYOHost", "-o", WORK / "main",
        "-Wl,-rpath," + ("@executable_path/../Frameworks" if mac else "@executable_path/Frameworks"), *shared])
    return document_types


# Apps on iOS only see the same calendars, contacts and so on in a common folder.
GROUP = "group.org.byo"
PLATFORM = "iPhoneOS" if SDK == "iphoneos" else "iPhoneSimulator"


def providers(name):
    """The services whose objects an app mentions in its source"""
    body = "".join(p.read_text() for p in (ROOT / "apps" / name / "src").rglob("*.rs"))
    return ["settings", *(domain for domain, kinds in KINDS.items()
                          if any(f'"{kind}"' in body for kind in kinds))]


def bundle(name, entry, document_types, sign):
    mac = not RUST
    profile, identity, permit = sign
    title = entry["Name"]
    path = BUNDLES / (title + ".app")
    if path.exists():
        shutil.rmtree(path)
    contents = path / "Contents" if mac else path
    executable = contents / "MacOS" if mac else path
    resources = contents / "Resources" if mac else path
    executable.mkdir(parents=True)
    resources.mkdir(exist_ok=True)
    clone(FRAMEWORK, contents / "Frameworks/BYOHost.framework")
    shutil.copy2(WORK / "main", executable / title)
    declared = [m for m in entry["MimeType"].split(";") if m]
    identifier, permissions = permit(entry["StartupWMClass"], name)
    own = sorted(uti for uti, mimes in document_types.items() if set(mimes) & set(declared))
    # The scheme of an app itself is how the others open it on iOS.
    schemes = [identifier.lower()] if RUST else []
    schemes += [m.removeprefix("x-scheme-handler/") for m in declared if m.startswith("x-scheme-handler/")
                and m.removeprefix("x-scheme-handler/") not in ("http", "https", "about")]
    info = dict(BYOApplication=name, CFBundleIdentifier=identifier, CFBundleName=title,
                CFBundleDisplayName=title, CFBundleExecutable=title, CFBundlePackageType="APPL",
                CFBundleVersion="1", CFBundleShortVersionString="1.0", **devices(name))
    if name in APPS:
        info["BYOServices"] = [p for p in providers(name) if p != "settings"]
    if own:
        # Alternate rank keeps the user's preferred handler in charge of double-clicks.
        info["CFBundleDocumentTypes"] = [dict(CFBundleTypeName=title + " Document", CFBundleTypeRole="Viewer",
                                              LSHandlerRank="Alternate", LSItemContentTypes=own)]
    if schemes:
        info["CFBundleURLTypes"] = [dict(CFBundleURLName=identifier, CFBundleURLSchemes=schemes)]
    if mac:
        info.update(LSMinimumSystemVersion="14.0", NSPrincipalClass="NSApplication",
                    LSApplicationCategoryType=category(entry["Categories"]))
        programs = ["byo-" + p for p in providers(name)] if name in APPS else ["byo-settings"]
        if name != "browser" and not is_inside(name):
            programs.append(APPS[name])
        for program in programs:
            clone(TARGET / "debug" / program, executable / program)
    else:
        info.update(MinimumOSVersion="17.0", UIApplicationSupportsIndirectInputEvents=True, UIDeviceFamily=[1,2],
                    UILaunchScreen={}, UIApplicationSceneManifest=dict(UIApplicationSupportsMultipleScenes=False),
                    UISupportedInterfaceOrientations=["UIInterfaceOrientationPortrait","UIInterfaceOrientationLandscapeLeft","UIInterfaceOrientationLandscapeRight"],
                    **{"UISupportedInterfaceOrientations~ipad":["UIInterfaceOrientationPortrait","UIInterfaceOrientationPortraitUpsideDown","UIInterfaceOrientationLandscapeLeft","UIInterfaceOrientationLandscapeRight"]},
                    CFBundleSupportedPlatforms=[PLATFORM])
        if own:
            info["LSSupportsOpeningDocumentsInPlace"] = True
    picture = WORK / "icons" / (name + (".icns" if mac else ".png"))
    if picture.exists():
        clone(picture, resources / picture.name)
        info["CFBundleIconFile"] = picture.name
        if not mac:
            info["CFBundleIcons"] = dict(CFBundlePrimaryIcon=dict(CFBundleIconFiles=[picture.name]))
    if permissions and (groups := permissions.get("com.apple.security.application-groups")):
        info["BYOGroup"] = groups[0]
    elif SDK == "iphonesimulator":
        info["BYOGroup"] = GROUP
    options = []
    if permissions:
        entitlements = WORK / "Entitlements.plist"
        entitlements.write_bytes(plistlib.dumps(permissions))
        options = ["--entitlements", entitlements]
        shutil.copyfile(profile, path / "embedded.mobileprovision")
    (contents / "Info.plist").write_bytes(plistlib.dumps(info))
    if SDK != "iphoneos" or profile:
        subprocess.check_call(["codesign", "--force", "--sign", identity, *options, path],
                              stderr=subprocess.DEVNULL)
        subprocess.check_call(["codesign", "--verify", "--strict", path])
    return title


def devices(name):
    """Why an app wants the camera and the microphone, if anything in it can use them"""
    folder = ROOT / "apps" / name
    needs = (folder / "Cargo.toml").read_text() if (folder / "Cargo.toml").exists() else ""
    source = "".join(p.read_text() for p in folder.glob("src/**/*.rs"))
    web = name in WEB
    reasons = {}
    if web or "byo-cameras" in needs or "code-scanner" in source:
        reasons["NSCameraUsageDescription"] = "Take pictures and record video."
    if web or "byo-capture" in needs:
        reasons["NSMicrophoneUsageDescription"] = "Record sound and video."
    return reasons


def category(names):
    known = dict(Game="games", Development="developer-tools", Graphics="graphics-design", Music="music",
                 Audio="music", Video="video", AudioVideo="entertainment", Education="education",
                 Finance="finance", News="news", Network="social-networking", Office="productivity")
    found = next((known[c] for c in names.split(";") if c in known), "utilities")
    return "public.app-category." + found


def icons(catalog):
    """Pictures of Nudge if they were fetched, or else a tile with the first letter"""
    folder = WORK / "icons"
    folder.mkdir(exist_ok=True)
    jobs = []
    for name, entry in catalog.items():
        found = sorted((ROOT / "assets/nudge/icons/Nudge").glob(f"512x512/apps/{entry['Icon']}.png"))
        accent = entry["Accent"] or "#64748b"
        jobs += [name, entry["Name"], accent, str(found[0]) if found else ""]
    subprocess.run(["xcrun", "swift", HERE / "tools/AppIcons.swift", folder, "mac" if not RUST else "ios"],
                   input="\n".join(jobs).encode(), check=True)


def package():
    catalog, aliases = descriptors()
    for name in EXAMPLES:
        catalog[name] = dict(Name=name.capitalize(), StartupWMClass="org.byo.examples." + name.capitalize(),
                             Categories="", Comment="", MimeType="", Symbol="app", Icon="", Accent="")
    if unknown := set(ONLY) - set(catalog):
        raise SystemExit("There is no app " + ", ".join(sorted(unknown)))
    sign = signing()
    documents = framework(catalog, aliases, sign[1])
    icons(catalog)
    titles = [bundle(name, entry, documents, sign) for name, entry in sorted(catalog.items())
              if not ONLY or name in ONLY]
    if not ONLY:
        for path in BUNDLES.glob("*.app"):
            if path.stem not in titles:
                shutil.rmtree(path)
    print(f"{len(titles)} apps in {BUNDLES}")

if __name__ == "__main__" and "--bridge" not in sys.argv:
    package()
