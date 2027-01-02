// `native-window` objects. The first window is the page itself, with its title as that of the document. All others are in
// front of it, as `<dialog>` elements, which wait for people if they are `modal`.
interface Frame {
    /** All of it, with the bar for the title */
    outer: HTMLElement;
    update(props: Props): void;
    close(): void;
}

function windowFrames(root: HTMLElement, tell: (kind: string, id: string, props: Sent) => void) {
    interface Open {
        item: Item;
        outer: HTMLElement;
        bar: HTMLElement;
        title: HTMLElement;
        button: HTMLElement;
        scrim: HTMLElement;
    }
    const open: Open[] = [];
    let active: Item | undefined;

    const main = () => open.find((w) => w.item.props.parent === undefined);

    /** Who has the focus. Nobody has it while the page doesn't. */
    function focus(item: Item | undefined) {
        if (item === active) return;
        if (active && open.some((w) => w.item === active)) tell("blur", active.id, {});
        active = item;
        if (item) tell("focus", item.id, {});
    }
    function arrange() {
        const page = main();
        if (page) document.title = words(page.item.props.title) || document.title;
        open.forEach((window, i) => {
            const { item, outer, bar, title, button, scrim } = window;
            const { props } = item, isPage = window === page, isModal = !isPage && flag(props.modal);
            outer.className = isPage ? "byo-page" : "byo-dialog";
            outer.toggleAttribute("open", true);
            bar.hidden = isPage || props.decorations === "none";
            title.textContent = words(props.title);
            button.setAttribute("aria-label", words(props["close-label"]));
            // Programs also have what belongs in front of all windows, such as menus. That has a much higher `order`.
            outer.style.zIndex = isPage ? "" : String(1001 + 2 * i);
            scrim.style.zIndex = String(1000 + 2 * i);
            if (isModal) {
                outer.setAttribute("aria-modal", "true");
                if (!scrim.isConnected) root.append(scrim);
            } else {
                outer.removeAttribute("aria-modal");
                scrim.remove();
            }
            if (isPage) {
                outer.setAttribute("role", "presentation");
                outer.style.width = outer.style.height = "";
            } else {
                outer.removeAttribute("role");
                outer.setAttribute("aria-label", title.textContent);
                const size = (name: string, usual: number) => Math.min(16384, Math.max(1, layoutNumber(props[name]) ?? usual));
                outer.style.width = size("width", 800) + "px";
                // Without the bar
                outer.style.setProperty("--byo-height", size("height", 600) + "px");
            }
        });
        // What a dialog is about waits until it is gone.
        for (const { item, outer } of open)
            outer.inert = open.some((other) => other.item !== item && other !== page && flag(other.item.props.modal)
                && (other.item.props.parent === undefined || other.item.props.parent === item.id));
    }

    root.addEventListener("pointerdown", (e) => {
        const found = open.find((w) => w.outer.contains(e.target as Element));
        if (found && !found.outer.inert) focus(found.item);
    }, { capture: true });
    window.addEventListener("blur", () => focus(undefined));
    window.addEventListener("focus", () => focus(open.findLast((w) => !w.outer.inert)?.item));

    return {
        open(item: Item): Frame {
            // A `<dialog>` works as the page, too, so it can become that if the first window closes.
            const outer = document.createElement("dialog"), bar = document.createElement("header");
            const title = document.createElement("span"), button = document.createElement("button");
            const scrim = document.createElement("div");
            scrim.className = "byo-scrim";
            button.type = "button";
            button.textContent = "×";
            button.addEventListener("click", () => tell("close", item.id, {}));
            bar.append(title, button);
            outer.append(bar, item.el);
            const own: Open = { item, outer, bar, title, button, scrim };
            open.push(own);
            queueMicrotask(() => {
                if (open.includes(own) && document.hasFocus()) focus(item);
            });
            return {
                outer,
                update: arrange,
                close() {
                    open.splice(open.indexOf(own), 1);
                    scrim.remove();
                    arrange();
                    if (active === item) {
                        active = undefined;
                        focus(open.findLast((w) => !w.outer.inert)?.item);
                    }
                },
            };
        },
        raise: (item: Item) => focus(item),
    };
}
