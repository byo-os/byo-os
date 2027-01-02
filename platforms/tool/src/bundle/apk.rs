//! An APK, for Android. We only write a small project, and Gradle builds it: our programs are in a library, and what has the windows is
//! the module of the host, which is the same for all apps.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::{Made, Place};
use crate::apps::{App, Names, folders, name_of};
use crate::build::run_command;
use crate::platforms::{Gradle, Platform};
use crate::{Result, icon};

/// Where everything of the app is in the project
const MAIN: &str = "app/src/main";

/// How signing for others is said, as nothing secret should be in a file or an argument. Gradle reads them itself.
const KEYS: [&str; 4] = [
    "BYO_ANDROID_KEYSTORE",
    "BYO_ANDROID_KEYSTORE_PASSWORD",
    "BYO_ANDROID_KEY",
    "BYO_ANDROID_KEY_PASSWORD",
];

/// Links are text for apps there, and have no type of their own.
const LINKS: &str = "text/uri-list";

/// What we have to know of a catalog of versions
#[derive(Debug, Deserialize)]
pub struct Catalog {
    versions: BTreeMap<String, String>,
    plugins: BTreeMap<String, toml::Value>,
}

impl Catalog {
    fn version(&self, name: &str) -> Result<&str> {
        let found = self.versions.get(name).map(String::as_str);
        found.ok_or_else(|| format!("There is no version “{name}” in the catalog for Gradle."))
    }
}

fn gradle(platform: &Platform) -> Result<&Gradle> {
    let found = platform.gradle.as_ref();
    found.ok_or_else(|| format!("{} doesn’t say anything about Gradle.", platform.title))
}

pub fn place(
    platform: &Platform,
    folder: &Path,
    work: &Path,
    app: &App,
    target: Option<&str>,
) -> Result<Place> {
    let target = target.unwrap_or_default();
    let Some(processor) = platform.name_of_target(target) else {
        let title = &platform.title;
        return Err(format!("{title} has no devices for the target “{target}”."));
    };
    let project = work.join("project");
    let main = project.join(MAIN);
    Ok(Place {
        bundle: folder.join(format!("{}.apk", app.name)),
        programs: main.join("jniLibs").join(processor),
        share: main.join("assets/share"),
        config: project,
        source: Some(main),
    })
}

/// For a value in XML
fn escape(text: &str) -> String {
    let text = text.replace('&', "&amp;").replace('<', "&lt;");
    text.replace('>', "&gt;").replace('"', "&quot;")
}

/// Text in a file with resources that isn't the name of something else, which begins with one of these
fn string(text: &str) -> String {
    let text = text.replace('\\', "\\\\").replace('\'', "\\'");
    let text = escape(&text.replace('"', "\\\""));
    let start = if text.starts_with(['@', '?']) {
        "\\"
    } else {
        ""
    };
    format!("{start}{text}")
}

/// What a folder for a language is called, whose names are those that Java once had for two of them
fn folder_of(language: &str) -> String {
    match language {
        "he" => "values-iw".into(),
        "id" => "values-in".into(),
        _ => format!("values-b+{}", language.replace('-', "+")),
    }
}

/// What the app is called, in a file for each language. They also say which languages it has.
pub fn names(root: &Path, app: &App) -> Vec<(String, String)> {
    let file = |folder: &str, name: &str| {
        let text = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<resources>\n    \
             <string name=\"app_name\">{}</string>\n</resources>\n",
            string(name)
        );
        (format!("res/{folder}/strings.xml"), text)
    };
    let all = Names::all(root);
    let translated = all
        .iter()
        .map(|names| file(&folder_of(&names.language), names.of_app(app)));
    translated.chain([file("values", &app.name)]).collect()
}

/// Text in Kotlin
fn quote(text: &str) -> String {
    let text = text.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{}\"", text.replace('$', "\\$"))
}

fn filter(out: &mut String, actions: &[&str], categories: &[&str], data: &[(&str, String)]) {
    out.push_str("            <intent-filter>\n");
    let actions = actions.iter().map(|a| ("action", "name", *a, "action."));
    let categories = categories
        .iter()
        .map(|c| ("category", "name", *c, "category."));
    for (tag, key, value, group) in actions.chain(categories) {
        let _ = writeln!(
            out,
            "                <{tag} android:{key}=\"android.intent.{group}{value}\" />"
        );
    }
    for (key, value) in data {
        // Android compares them as they are, and others write them in lower case.
        let value = escape(&value.to_lowercase());
        let _ = writeln!(out, "                <data android:{key}=\"{value}\" />");
    }
    out.push_str("            </intent-filter>\n");
}

/// What Android has to know about the app, and what it and its services make use of. The rest is in the manifest of the host.
pub fn manifest<'a>(
    platform: &Platform,
    app: &App,
    uses: impl Iterator<Item = &'a String>,
    icon: bool,
) -> Result<String> {
    let activity = &gradle(platform)?.activity;
    let mut permissions: Vec<&String> = uses
        .filter_map(|need| platform.permissions.get(need))
        .flatten()
        .collect();
    permissions.sort();
    permissions.dedup();
    let mut text = String::from(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
         <!-- Made by byo-native. -->\n\
         <manifest xmlns:android=\"http://schemas.android.com/apk/res/android\">\n",
    );
    for name in permissions {
        let _ = writeln!(text, "    <uses-permission android:name=\"{name}\" />");
    }
    let icon = if icon {
        "\n        android:icon=\"@mipmap/app_icon\""
    } else {
        ""
    };
    let _ = write!(
        text,
        "    <application\n        android:label=\"@string/app_name\"{icon}\n        android:theme=\"@style/Start\">\n        \
         <activity\n            android:name=\"{activity}\"\n            android:exported=\"true\">\n"
    );
    let typed = |types: Vec<String>| -> Vec<(&str, String)> {
        types.into_iter().map(|t| ("mimeType", t)).collect()
    };
    if !app.types.is_empty() {
        filter(
            &mut text,
            &["VIEW"],
            &["DEFAULT"],
            &typed(app.types.clone()),
        );
    }
    if !app.schemes.is_empty() {
        let schemes: Vec<_> = app.schemes.iter().map(|s| ("scheme", s.clone())).collect();
        filter(&mut text, &["VIEW"], &["DEFAULT", "BROWSABLE"], &schemes);
    }
    if !app.shares.is_empty() {
        let mut types: Vec<String> = Vec::new();
        for kind in &app.shares {
            let kind = if kind == LINKS { "text/plain" } else { kind };
            if !types.iter().any(|t| t == kind) {
                types.push(kind.to_owned());
            }
        }
        filter(
            &mut text,
            &["SEND", "SEND_MULTIPLE"],
            &["DEFAULT"],
            &typed(types),
        );
    }
    text.push_str("        </activity>\n    </application>\n</manifest>\n");
    Ok(text)
}

/// What there is until the host draws: only the background, dark or light as the system
const STYLES: &str = "\
<?xml version=\"1.0\" encoding=\"utf-8\"?>
<resources>
    <style name=\"Start\" parent=\"@android:style/Theme.DeviceDefault.DayNight\">
        <item name=\"android:windowNoTitle\">true</item>
        <item name=\"android:windowActionBar\">false</item>
    </style>
</resources>
";

const PROPERTIES: &str = "\
# Made by byo-native.
org.gradle.jvmargs=-Xmx3g
# What is the same in several apps, such as the host, is only compiled once.
org.gradle.caching=true
android.useAndroidX=true
";

/// A number that only grows, as Android doesn't install older ones over newer ones
pub fn number_of(version: &str) -> u32 {
    let mut parts = version.split('.').map(|p| {
        let digits = p.split(|c: char| !c.is_ascii_digit()).next();
        digits.and_then(|d| d.parse::<u32>().ok()).unwrap_or(0)
    });
    let mut next = || parts.next().unwrap_or(0);
    let number = next() * 1_000_000 + next().min(999) * 1000 + next().min(999);
    number.max(1)
}

/// Whether it can be the ID of an app, which has fewer rules elsewhere
fn is_id(id: &str) -> bool {
    let is_part = |part: &str| {
        part.starts_with(|c: char| c.is_ascii_alphabetic())
            && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    id.contains('.') && id.split('.').all(is_part)
}

/// The files of the project that Gradle reads, with their places in there
pub fn project(
    root: &Path,
    platform: &Platform,
    app: &App,
    processor: &str,
) -> Result<Vec<(&'static str, String)>> {
    let gradle = gradle(platform)?;
    if !is_id(&app.id) {
        return Err(format!("“{}” can’t be the ID of an app there.", app.id));
    }
    let catalog = root.join(&gradle.versions);
    let known: Catalog = crate::parse(&catalog)?;
    let path = |path: PathBuf| quote(&path.display().to_string().replace('\\', "/"));
    let settings = format!(
        "// Made by byo-native.
pluginManagement {{
    repositories {{
        google()
        mavenCentral()
        gradlePluginPortal()
    }}
}}
dependencyResolutionManagement {{
    repositoriesMode = RepositoriesMode.FAIL_ON_PROJECT_REPOS
    repositories {{
        google()
        mavenCentral()
    }}
    versionCatalogs {{
        create(\"libs\") {{ from(files({catalog})) }}
    }}
}}
rootProject.name = {name}
include(\":app\", \":host\")
project(\":host\").projectDir = file({host})
",
        catalog = path(catalog),
        name = quote(&app.program),
        host = path(root.join(&gradle.host)),
    );

    let mut plugins = String::new();
    for name in known.plugins.keys() {
        let name = name.replace(['-', '_'], ".");
        let _ = writeln!(plugins, "    alias(libs.plugins.{name}) apply false");
    }
    let build = format!(
        "// Made by byo-native.
buildscript {{
    repositories {{
        google()
        mavenCentral()
    }}
    // The plugin for Android has an older one in it.
    dependencies {{ classpath({kotlin}) }}
}}
plugins {{
{plugins}}}

// Nothing is written next to the code of the host.
project(\":host\").layout.buildDirectory = file(\"build/host\")
",
        kotlin = quote(&format!(
            "org.jetbrains.kotlin:kotlin-gradle-plugin:{}",
            known.version("kotlin")?
        )),
    );

    let version = env!("CARGO_PKG_VERSION");
    let [store, store_password, key, key_password] = KEYS;
    let own = format!(
        "// Made by byo-native.
plugins {{
    id(\"com.android.application\")
}}

val store: String? = System.getenv(\"{store}\")

android {{
    namespace = {id}
    compileSdk {{
        version = release({compile}) {{ minorApiLevel = {minor} }}
    }}
    buildToolsVersion = {tools}
    ndkVersion = {ndk}

    defaultConfig {{
        applicationId = {id}
        minSdk = {min}
        targetSdk = {target}
        versionCode = {number}
        versionName = {version}
        // Libraries of others have more, but the app only works where ours is.
        ndk {{ abiFilters += {processor} }}
    }}
    signingConfigs {{
        if (store != null) create(\"release\") {{
            storeFile = file(store)
            storePassword = System.getenv(\"{store_password}\")
            keyAlias = System.getenv(\"{key}\")
            keyPassword = System.getenv(\"{key_password}\") ?: storePassword
        }}
    }}
    buildTypes {{
        release {{
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile(\"proguard-android-optimize.txt\"))
            signingConfig = signingConfigs.getByName(if (store != null) \"release\" else \"debug\")
        }}
    }}
    // Otherwise, files whose names begin with “_” or “.” would be left out.
    androidResources {{ ignoreAssetsPattern = \"!.git\" }}
    lint {{ checkReleaseBuilds = false }}
}}

dependencies {{
    implementation(project(\":host\"))
}}
",
        id = quote(&app.id),
        compile = known.version("compile-sdk")?,
        minor = known.version("compile-sdk-minor")?,
        tools = quote(known.version("build-tools")?),
        ndk = quote(known.version("ndk")?),
        min = known.version("min-sdk")?,
        target = known.version("target-sdk")?,
        number = number_of(version),
        version = quote(version),
        processor = quote(processor),
    );

    let wrapper = format!(
        "# Made by byo-native.
distributionBase=GRADLE_USER_HOME
distributionPath=wrapper/dists
distributionUrl=https\\://services.gradle.org/distributions/gradle-{}-bin.zip
distributionSha256Sum={}
zipStoreBase=GRADLE_USER_HOME
zipStorePath=wrapper/dists
",
        gradle.version, gradle.sum
    );
    Ok(vec![
        ("settings.gradle.kts", settings),
        ("build.gradle.kts", build),
        ("gradle.properties", PROPERTIES.to_owned()),
        ("app/build.gradle.kts", own),
        ("gradle/wrapper/gradle-wrapper.properties", wrapper),
    ])
}

fn hex(hash: impl AsRef<[u8]>) -> String {
    hash.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

fn add_files(folder: &Path, path: &str, names: &mut String, hash: &mut Sha256) -> Result<()> {
    for file in folders(folder)? {
        let name = name_of(&file);
        let path = if path.is_empty() {
            name
        } else {
            format!("{path}/{name}")
        };
        if file.is_dir() {
            add_files(&file, &path, names, hash)?;
            continue;
        }
        let data = std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        // With lengths, so that nothing can move from one file to the next without another hash
        hash.update(format!("{path}\n{}\n", data.len()));
        hash.update(data);
        names.push_str(&path);
        names.push('\n');
    }
    Ok(())
}

/// A hash of everything in a folder, and then a line for each file, as nobody can look into a folder in an APK quickly
pub fn list(folder: &Path) -> Result<String> {
    let (mut names, mut hash) = (String::new(), Sha256::new());
    add_files(folder, "", &mut names, &mut hash)?;
    Ok(format!("{}\n{names}", hex(hash.finalize())))
}

/// Get the program that gets Gradle, unless it is there already.
fn wrapper(gradle: &Gradle, folder: &Path) -> Result<Vec<u8>> {
    let is_right = |data: &[u8]| hex(Sha256::digest(data)) == gradle.wrapper_sum;
    let file = folder.join(format!("gradle-wrapper-{}.jar", gradle.version));
    if let Ok(data) = std::fs::read(&file)
        && is_right(&data)
    {
        return Ok(data);
    }
    let mut command = Command::new("curl");
    let output = command
        .args(["--proto", "=https", "--proto-redir", "=https"])
        .args(["-fsSL", "--max-time", "120", &gradle.wrapper])
        .stderr(std::process::Stdio::inherit())
        .output()
        .map_err(|e| format!("curl can’t be started: {e}"))?;
    if !output.status.success() {
        return Err(format!("{} can’t be downloaded.", gradle.wrapper));
    }
    if !is_right(&output.stdout) {
        return Err(format!(
            "{} isn’t the file that it was, so it isn’t used.",
            gradle.wrapper
        ));
    }
    crate::write(&file, &output.stdout)?;
    Ok(output.stdout)
}

/// The Java that people have chosen, or else the usual one
fn java() -> PathBuf {
    let home = std::env::var_os("JAVA_HOME").filter(|h| !h.is_empty());
    let own = home.map(|h| PathBuf::from(h).join("bin/java"));
    own.filter(|p| p.is_file()).unwrap_or_else(|| "java".into())
}

pub fn finish(made: &Made) -> Result<String> {
    let (platform, app, place) = (made.platform, made.app, made.place);
    let gradle = gradle(platform)?;
    let project_folder = &place.config;
    let main = project_folder.join(MAIN);
    let processor = name_of(&place.programs);
    for (path, text) in project(made.root, platform, app, &processor)? {
        crate::write(&project_folder.join(path), text)?;
    }
    let has_icon = icon::write_adaptive(made.root, app, &main.join("res"))?;
    let manifest = manifest(platform, app, made.uses.iter(), has_icon)?;
    crate::write(&main.join("AndroidManifest.xml"), manifest)?;
    crate::write(&main.join("res/values/styles.xml"), STYLES)?;
    for (file, text) in names(made.root, app) {
        crate::write(&main.join(file), text)?;
    }
    crate::write(&main.join("assets/share.txt"), list(&place.share)?)?;

    let jar = project_folder.join("gradle/wrapper/gradle-wrapper.jar");
    let downloads = made.root.join("target/native/downloads");
    crate::write(&jar, wrapper(gradle, &downloads)?)?;
    let (task, kind) = match made.is_release {
        true => ("assembleRelease", "release"),
        false => ("assembleDebug", "debug"),
    };
    let mut command = Command::new(java());
    platform.prepare(&mut command, made.words);
    command.arg("-cp").arg(&jar);
    command.arg("org.gradle.wrapper.GradleWrapperMain");
    command.args(["--console=plain", &format!(":app:{task}")]);
    run_command(command.current_dir(project_folder))?;
    let built = project_folder.join(format!("app/build/outputs/apk/{kind}/app-{kind}.apk"));
    crate::data::put(&built, &place.bundle, crate::data::Way::Copy)?;
    if made.is_release && std::env::var_os(KEYS[0]).is_none() {
        println!(
            "It is only signed for trying it out. {} and the other variables in platforms/tool/TOOL.md say what to sign it with.",
            KEYS[0]
        );
    }
    Ok(name_of(&place.bundle))
}
