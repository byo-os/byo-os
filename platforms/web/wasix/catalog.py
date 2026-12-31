"""Explicit boundaries for the standalone launcher's app pages."""
import html
from pathlib import Path

# Keep applications discoverable even when their providers are unavailable.
providers = {
    "agents": "External agents need a host.",
    "backup": "System backups require a host and a backup destination.",
    "chat": "Conversations need a signed-in messaging service.",
    "containers": "Managing containers requires a container engine on a host.",
    "desktop": "Desktop windows and background settings require a host.",
    "devices": "Pairing needs the devices service.",
    "forecast": "Weather data needs a provider.",
    "keyring": "The system keyring is unavailable. Do not enter real passwords.",
    "machines": "Running machines requires a virtualization host.",
    "mail": "Email needs a signed-in mail service.",
    "maps": "Map tiles, search and location providers are unavailable.",
    "mixer": "Mixing system audio requires a host.",
    "panel": "Only a host can show and control other running applications.",
    "podcasts": "Updating feeds needs network access.",
    "remote-apps": "Opening remote applications requires a BYO host.",
    "remote-desktop": "Remote sessions require a transport and a host.",
    "rules": "Changing system rules requires a host.",
    "stocks": "Live prices need a market data provider.",
    "task-manager": "Inspecting and controlling system processes requires a host.",
    "torrents": "Transfers require a networked torrent engine.",
    "trackpad": "Remote input requires a paired device.",
    "translate": "Translation requires a language service.",
    "video-editor": "Encoding requires an external video engine.",
}

limits = {
    "clipboard-history": "Only text added here is kept. History ends when you leave this page.",
    "lexicon": "Includes a small computing glossary. System dictionaries are unavailable.",
    "font-book": "Preview a TTF or OTF file. System installation and font collections are unavailable.",
    "feedback": "Save reports to Session Files, or open them on GitHub.",
    "help": "Includes the bundled guides. System manual pages are unavailable.",
    "licenses": "Lists project dependencies for the WASIX target. See the Applications page for the browser SDK license.",
    "contacts": "Local address books only. Save a copy to keep your contacts.",
    "agenda": "Local calendar only. Save a copy to keep your events.",
    "reminders": "Local lists only. Background alerts are unavailable.",
    "camera": "Take a still photo with your browser’s camera permission.",
    "audio-recorder": "Record up to five minutes. Download the recording before leaving.",
    "color-meter": "Sample an image you choose. Transparent pixels are composited over white.",
    "commands": "Search for an exported app to open it in this tab.",
    "launcher": "Only applications exported to this site are available.",
    "browser": "Open links in this tab. Use your browser’s Back button to return.",
    "config-editor": "Changes stay in the app sandbox.",
    "device-info": "Hardware details describe the app sandbox.",
    "disk-usage": "Scans copies of selected files. Hidden entries are skipped.",
    "disk-utility": "Read-only inspection of raw disk images with 512-byte sectors.",
    "editor": "Use Session Files to download edited copies.",
    "explorer": "Browse only folders you choose.",
    "photos": "The system photo library is unavailable.",
    "preferences": "Changes apply only inside this sandbox.",
    "reader": "Saved app data includes imported books. Updating feeds needs network access.",
    "screenshot": "Choose a screen, window or tab in the browser prompt.",
    "terminal": "Built-in commands run in a private filesystem. Type help for a list.",
    "web-app": "Create a bookmark using your browser. System installation is unavailable.",
}


def entry(name):
    """What the .desktop file of an app says, the same as on a desktop."""
    files = sorted((Path(__file__).resolve().parents[3] / "apps" / name).glob("*.desktop"))
    fields = {}
    for line in files[0].read_text().splitlines() if files else []:
        if line.startswith("[") and line != "[Desktop Entry]":
            break
        key, found, value = line.partition("=")
        if found:
            fields.setdefault(key, value)
    return {
        "id": name, "name": fields.get("Name", name.replace("-", " ").title()),
        "icon": fields.get("Icon", ""), "appId": fields.get("StartupWMClass", ""),
        "genericName": fields.get("GenericName", ""), "comment": fields.get("Comment", ""),
        "keywords": fields.get("Keywords", ""), "categories": fields.get("Categories", ""),
        # Such as the desktop itself, which isn't something that one opens
        "listed": bool(files) and fields.get("NoDisplay") != "true",
    }


def index(results):
    sections = []
    for group, title in [(False, "Local apps"), (True, "Apps that need services")]:
        links = []
        for name, built in results.items():
            if (name in providers) != group:
                continue
            label = html.escape(entry(name)["name"])
            note = providers.get(name, limits.get(name, ""))
            if built:
                links.append(f'<li><a href="{name}.html">{label}</a><small>{note}</small></li>')
            else:
                links.append(f'<li>{label}<small>Build failed</small></li>')
        if links:
            sections.append(f'<h2>{title}</h2><ul>{"".join(links)}</ul>')
    return """<!doctype html>
<html lang="en">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Applications · BYO/OS</title>
<style>
:root { color-scheme:light dark; font:16px/1.45 system-ui; background:light-dark(#f5f6fa,#14171c); }
body { margin:4vw auto; max-width:1040px; padding:0 5vw; }
h1 { font-size:2.4rem; letter-spacing:-.04em; margin-bottom:0; }
h2 { margin:2em 0 .75em; font-size:1.2rem; }
p { max-width:68ch; }
ul { padding:0; list-style:none; display:grid; gap:.75em; grid-template-columns:repeat(auto-fit,minmax(min(100%,15em),1fr)); }
li { background:light-dark(white,#232730); position:relative; padding:1em; border-radius:.8em; box-shadow:0 2px 6px #0001; }
a { color:light-dark(#184a9f,#94bcff); font-weight:600; text-decoration:none; }
li a::after { content:""; position:absolute; inset:0; }
li:has(a:hover) { outline:2px solid #6e94e8; }
small { display:block; margin-top:.3em; opacity:.8; }
footer { margin:2rem 0; }
</style>
<h1>BYO/OS</h1>
<p>Each app runs in its own browser session. Features vary by app. Download your work or save app data before leaving the page.</p>
""" + "\n".join(sections) + '<footer>WASIX runtime by <a href="sdk/LICENSE">Wasmer</a></footer></html>\n'
