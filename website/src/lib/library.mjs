// Which pages the two manuals have, and in what order.
//
// Most pages are files that are in the repository anyway: what the app Help shows, and what is written next to the code. They
// are read from there, so nobody has to change anything twice. What is only for the website is in src/content.
//
// A page is [address, file] or [address, file, title], with files from the root of the repository.

const own = (manual, name) => [name, `website/src/content/${manual}/${name || "index"}.md`];
const app = (name) => [`apps/${name}`, `apps/${name}/HELP.md`];
const topic = (name) => [name, `apps/help/pages/${name}.md`];

export const manuals = {
  docs: {
    title: "User Guide",
    sections: [
      { title: "Start", pages: [own("docs", ""), own("docs", "try"), own("docs", "install"), own("docs", "add-to-your-system"), app("installer"), topic("welcome"), own("docs", "apps")] },
      { title: "Everyday", pages: ["windows", "keyboard", "search", "looks", "sharing", "widgets", "phone", "privacy"].map(topic) },
      { title: "Your system", pages: [own("docs", "themes-and-icons"), own("docs", "existing-apps"), own("docs", "displays"), own("docs", "languages"), app("preferences"), app("task-manager"), app("device-info"), app("disk-usage"), app("disk-utility"), app("backup"), app("rules"), app("config-editor"), app("licenses"), app("feedback")] },
      { title: "Your devices", pages: ["devices", "remote-desktop", "remote-apps", "trackpad"].map(app) },
      { title: "Internet and people", pages: ["browser", "mail", "chat", "contacts", "agenda", "reminders", "maps", "forecast", "stocks", "torrents"].map(app) },
      { title: "Files and writing", pages: ["explorer", "notes", "editor", "viewer", "keyring", "clipboard-history", "lexicon", "translate", "character-map", "calculator"].map(app) },
      { title: "Pictures and sound", pages: ["photos", "camera", "paint", "player", "video-editor", "audio-recorder", "mixer", "podcasts", "reader", "screenshot", "color-meter"].map(app) },
      { title: "For developers", pages: ["terminal", "agents", "containers", "machines", "font-book", "icon-browser", "translations"].map(app) },
      { title: "Games", pages: ["solitaire", "minefield"].map(app) },
    ],
  },
  developers: {
    title: "Developer Documentation",
    sections: [
      { title: "Start", pages: [own("developers", ""), own("developers", "first-app"), own("developers", "how-it-works"), own("developers", "any-language"), own("developers", "rust"), own("developers", "building")] },
      { title: "Guides", pages: [own("developers", "layout-and-style"), own("developers", "events"), own("developers", "daemons"), own("developers", "drawing"), own("developers", "remote")] },
      { title: "BYO Native", pages: [own("developers", "native"), ["native/platforms", "platforms/PLATFORMS.md", "How It Works"], ["native/tool", "platforms/tool/TOOL.md", "The Tool"], ["native/apps", "platforms/tool/APPS.md", "app.toml"], ["native/widgets", "platforms/WIDGETS.md", "Native Widgets"], ["native/routes", "platforms/ROUTES.md", "Routes"], ["native/engine", "system/compositor/ENGINE.md", "The Engine"]] },
      { title: "Protocol reference", pages: [own("developers", "reference/commands"), ["reference/grammar", "GRAMMAR.md", "Grammar"], ["reference/session", "system/orchestrator/SESSION.md", "Sessions"], ["reference/firewall", "system/orchestrator/FIREWALL.md", "Rules"], ["reference/permissions", "system/orchestrator/PERMISSIONS.md", "Permissions"], ["reference/sandbox", "system/orchestrator/SANDBOX.md", "Sandboxes"]] },
      { title: "Compositor reference", pages: [
        ["reference/theme", "system/compositor/THEME.md", "Colors and Classes"], ["reference/text", "system/compositor/TEXT.md", "Text"], ["reference/layers", "system/compositor/LAYERS.md", "Layers and Effects"],
        ["reference/relief", "system/compositor/RELIEF.md", "Relief"], ["reference/input", "system/compositor/INPUT.md", "Input and Focus"], ["reference/clipboard", "system/compositor/CLIPBOARD.md", "Clipboard and Dragging"],
        ["reference/buffers", "system/compositor/BUFFERS.md", "Buffers"], ["reference/terminal", "system/compositor/TERMINAL.md", "Terminals"], ["reference/screens", "system/compositor/SCREENS.md", "Screens"],
        ["reference/scale", "system/compositor/SCALE.md", "Scale"], ["reference/safe-areas", "system/compositor/SAFE_AREAS.md", "Safe Areas"], ["reference/color", "system/compositor/COLOR.md", "HDR and Wide Gamut"],
        ["reference/software", "system/compositor/SOFTWARE.md", "Software Rendering and E-Ink"], ["reference/kms", "system/compositor/KMS.md", "Without Another Desktop"]] },
      { title: "Controls reference", pages: [
        ["reference/controls", "services/controls/CONTROLS.md", "Controls"], ["reference/buttons", "services/controls/BUTTONS.md", "Buttons"], ["reference/toolbars", "services/controls/TOOLBARS.md", "Toolbars"],
        ["reference/lists", "services/controls/LISTS.md", "Lists"], ["reference/tabs", "services/controls/TABS.md", "Tabs"], ["reference/dialogs", "services/controls/DIALOGS.md", "Dialogs"],
        ["reference/alerts", "services/controls/ALERTS.md", "Alerts"], ["reference/pickers", "services/pickers/PICKERS.md", "Pickers"], ["reference/popups", "services/popups/POPUPS.md", "Menus and Popovers"],
        ["reference/icons", "services/icons/ICONS.md", "Icons"], ["reference/themes", "assets/themes/THEMES.md", "Writing Themes"], ["reference/skins", "system/compositor/THEMES.md", "Skins"]] },
      { title: "Desktop reference", pages: [
        ["reference/windows", "services/windows/WINDOWS.md", "Windows"], ["reference/desktop", "services/DESKTOP.md", "Menus, Notifications, Tasks"], ["reference/apps", "services/apps/APPS.md", "Installed Apps"],
        ["reference/phones", "services/PHONES.md", "Phones"], ["reference/keyboard", "services/keyboard/KEYBOARD.md", "On-Screen Keyboard"], ["reference/input-methods", "services/input/INPUT_METHODS.md", "Input Methods"],
        ["reference/settings", "services/settings/SETTINGS.md", "Settings"], ["reference/files", "services/files/FILES.md", "Files"], ["reference/share", "services/share/SHARE.md", "Sharing"],
        ["reference/widgets", "services/widgets/WIDGETS.md", "Widgets"], ["reference/wayland", "services/wayland/WAYLAND.md", "Wayland and X11"], ["reference/wording", "services/WORDING.md", "Words in the Interface"]] },
      { title: "Connected devices", pages: [
        ["reference/connected", "services/devices/CONNECTED.md", "Accounts and Devices"], ["reference/together", "services/together/TOGETHER.md", "Several Devices as One"], ["reference/transfer", "services/transfer/TRANSFER.md", "Sending Files"],
        ["reference/folders", "services/folders/FOLDERS.md", "Shared Folders"], ["reference/remote", "services/remote/REMOTE.md", "Remote Apps"], ["reference/remote-objects", "libs/remote-objects/REMOTE-OBJECTS.md", "Remote Sessions"], ["reference/reach", "services/reach/REACH.md", "Pointers Across Devices"]] },
      { title: "Your own system", pages: [["distribution", "distro/README.md", "Making a Distribution"], ["distribution/live", "distro/LIVE.md", "The Live System"], ["distribution/boot", "system/boot/README.md", "Starting BYO/OS"]] },
    ],
  },
};

/** All pages of a manual in the order that one reads them */
export function pages(manual) {
  return manuals[manual].sections.flatMap((s) => s.pages.map(([path, file, title]) => ({ path, file, title, section: s.title })));
}

/** Where each file is on the website */
export const places = new Map(
  Object.keys(manuals).flatMap((manual) => pages(manual).map((p) => [p.file, `/${manual}/${p.path ? p.path + "/" : ""}`])),
);
