// `icon` objects, as `byo-icons` can't draw them here: it would need the files of all icons. The names mean the same, see
// services/icons/ICONS.md. The pictures are in `share`, next to the page.
interface IconIndex {
    /** Files of symbols and of icons of the theme, by their names */
    sf: Record<string, string>;
    fd: Record<string, string>;
}
/** What libs/kit knows about names, see names.py: the icons of folders that are for something, and what stands for one of our
 *  apps if it has no icon of its own */
declare const iconNames: { roles: Record<string, string>; apps: Record<string, string> };
type IconService = ReturnType<typeof iconService>;

function iconService(files: string[], links: Record<string, string>) {
    const all: IconIndex = { sf: {}, fd: {} };
    for (const [name, file] of [...files.map((f) => [f, f]), ...Object.entries(links)]) {
        const [, symbol, group, icon] =
            /^share\/(?:symbols\/Nudge\/64\/([^/]+)|icons\/Nudge\/64x64\/([^/]+)\/([^/]+))\.png$/.exec(name) ?? [];
        if (symbol) all.sf[symbol] = file;
        // Those have many colors, and are only for where they are named themselves.
        else if (icon && group !== "pictures") all.fd[icon] ??= file;
    }

    /** The start of a name is the name of something more general. */
    function inTheme(name: string) {
        const names = [name, name.replace(/-symbolic$/, "")];
        for (let at = names[1].lastIndexOf("-"); at > 0; at = names[1].lastIndexOf("-", at - 1)) names.push(names[1].slice(0, at));
        const app = own(iconNames.apps, name);
        if (app) names.push(app);
        return names.map((n) => own(all.fd, n)).find(Boolean);
    }
    function ofType(type: string) {
        const [kind, ...parameters] = type.split(";");
        if (kind === "inode/directory") {
            const role = parameters.find((p) => p.startsWith("role="))?.slice(5);
            const folder = role && (own(iconNames.roles, role) ?? "folder-" + role);
            return (folder && own(all.fd, folder)) || own(all.fd, "folder");
        }
        const group = kind.split("/")[0];
        const names = [kind.replace("/", "-"), group === "application" ? "unknown" : group + "-x-generic", "text-x-generic"];
        return names.map((n) => own(all.fd, n)).find(Boolean);
    }
    function find(names: string) {
        for (const full of names.split(/\s+/).filter(Boolean)) {
            const [, set, name] = /^(?:([a-z]+):)?(.*)$/s.exec(full)!;
            if (set === "emoji") return { text: name.split("+")[0] };
            let file: string | undefined;
            if (set === "sf") file = own(all.sf, name);
            else if (set === "fd") file = inTheme(name);
            else if (set === "mime") file = ofType(name);
            else if (!set) file = inTheme(name) ?? own(all.sf, name);
            if (file) return { file };
        }
        return undefined;
    }

    /** An element with the first of these icons. If there is none, it has the attribute `data-missing`. */
    return (names: string) => {
        const el = document.createElement("span");
        el.className = "byo-icon";
        el.setAttribute("aria-hidden", "true");
        const found = find(names);
        if (found?.text) el.textContent = found.text;
        else if (found?.file) el.style.backgroundImage = `url(${JSON.stringify(new URL(encodeURI(found.file), document.baseURI).href)})`;
        else el.dataset.missing = "";
        return el;
    };
}
