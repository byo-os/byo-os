// A compositor made of elements: what Bevy does in system/compositor, for a page. It is an ordinary client of the
// orchestrator, and gets what the daemons have already drawn, as `view` and `text`, and what the browser has as `native`.
const observedTypes = "view,text,layer,window,icon,text-edit,native,native-window,appearance,G";

interface PageOptions {
    root: HTMLElement;
    /** Whose controls: ours or those of the browser */
    look: "byo" | "native";
    /** What all addresses of the app begin with, with a `/` at the end */
    base: URL;
    /** Whether the path is after the `#` */
    inFragment: boolean;
    /** All that is next to the page in `share` */
    files: string[];
    /** Other names for some of them */
    links: Record<string, string>;
    write(text: string): void;
}

function compositor({ root, look, base, inFragment, files, links, write }: PageOptions) {
    // One escape sequence for all that is said at once
    let said: string[] = [];
    const flush = () => {
        const text = said.join("\n");
        said = [];
        if (text) write(`\x1b_B${text}\x1b\\`);
    };
    const send = (text: string) => {
        if (!said.length) queueMicrotask(flush);
        said.push(text);
    };

    const picture = pictures(root, write);
    const resized = new ResizeObserver(() => sizes());
    const watched = new Set<Item>();
    const icon = iconService(files, links);
    const place = (el: Element) => {
        const outer = root.getBoundingClientRect(), { left, top, width, height } = el.getBoundingClientRect();
        return [left - outer.left, top - outer.top, width, height].map((n) => Math.round(n * 10) / 10).join(" ");
    };
    const frames = windowFrames(root, (kind, id, props) => {
        input.tell(kind, id, props);
    });
    const tree = objectTree(root, icon, {
        frame: (item) => frames.open(item),
        made(item) {
            if (item.type === "native")
                item.native = nativeWidget(item, { ask: (kind, id, props) => input.ask(kind, id, props), place, icon });
            if (item.type === "text-edit") {
                item.edit = textEdit(item, {
                    tell: (kind, id, props) => input.tell(kind, id, props),
                    key: (e) => void input.keys(() => input.key("keydown", e, true)),
                    move: input.moveFocus,
                });
                item.edit.update(item.props);
            }
            queueMicrotask(() => tree.items.has(item.id) && input.made(item));
        },
        gone(item) {
            input.gone(item);
            watched.delete(item);
            resized.unobserve(item.el);
        },
    });
    const input = inputEvents(root, tree, send);
    const routes = pageRoutes(base, inFragment, tree.items, async (item, route) =>
        (await input.ask("navigate", item.id, { route })).handled);

    // Not scaled, and with fractions
    function size(el: HTMLElement) {
        const style = getComputedStyle(el);
        const width = parseFloat(style.width) || 0, height = parseFloat(style.height) || 0;
        const borderX = el.offsetWidth - el.clientWidth, borderY = el.offsetHeight - el.clientHeight;
        return [width, height, Math.max(width, el.scrollWidth + borderX), Math.max(height, el.scrollHeight + borderY)];
    }
    const scale = () => Math.max(1, Math.ceil(devicePixelRatio));
    function sizes() {
        for (const item of watched) {
            const now = item.el.checkVisibility() ? size(item.el) : [0, 0, 0, 0];
            const before = item.size;
            if (before ? now.every((n, i) => Math.abs(n - before[i]) <= 0.5) : !now[0] && !now[1]) continue;
            item.size = now;
            const [width, height, contentWidth, contentHeight] = now;
            if (item.frame) input.tell("resize", item.id, { width, height, state: document.fullscreenElement ? "fullscreen" : "normal" });
            if (item.events.has("resize"))
                input.tell("resize", item.id, {
                    width, height, "content-width": contentWidth, "content-height": contentHeight, scale: scale(),
                });
        }
        for (const item of tree.items.values()) {
            if (!item.events.has("fit") || !item.el.checkVisibility()) continue;
            const [width, height] = size(item.el);
            let [moreX, moreY] = [0, 0];
            for (const el of item.el.querySelectorAll<HTMLElement>("[data-kind=view]")) {
                const style = getComputedStyle(el);
                if (/auto|scroll/.test(style.overflowY)) moreY = Math.max(moreY, el.scrollHeight - el.clientHeight);
                if (/auto|scroll/.test(style.overflowX)) moreX = Math.max(moreX, el.scrollWidth - el.clientWidth);
            }
            const fit = [Math.ceil(width + moreX), Math.ceil(height + moreY)];
            if (item.fit?.join() === fit.join()) continue;
            item.fit = fit;
            input.tell("fit", item.id, { width: fit[0], height: fit[1] });
        }
    }

    function measure(item: Item): Sent {
        const outer = root.getBoundingClientRect(), rect = item.el.getBoundingClientRect();
        const [width, height, contentWidth, contentHeight] = size(item.el);
        let seen = item.el.checkVisibility({ visibilityProperty: true });
        for (let at = item.el.parentElement; seen && at && at !== root; at = at.parentElement) {
            if (getComputedStyle(at).overflow === "visible") continue;
            const around = at.getBoundingClientRect();
            seen = rect.bottom > around.top && rect.top < around.bottom && rect.right > around.left && rect.left < around.right;
        }
        return {
            width, height, "content-width": contentWidth, "content-height": contentHeight,
            x: rect.left - outer.left, y: rect.top - outer.top, hidden: !seen,
        };
    }
    function caretIn(item: Item, index: number): Sent | undefined {
        const letters = [...String(item.props.content ?? "")];
        let units = letters.slice(0, index).join("").length;
        const walker = document.createTreeWalker(item.el, NodeFilter.SHOW_TEXT);
        for (let node; (node = walker.nextNode() as Text | null); units -= node.length) {
            if (units > node.length) continue;
            const range = document.createRange();
            range.setStart(node, units);
            const rect = range.getBoundingClientRect(), outer = root.getBoundingClientRect();
            return { width: 0, height: rect.height, x: rect.left - outer.left, y: rect.top - outer.top };
        }
        return undefined;
    }

    function answer(command: Command) {
        const { type, seq, id, props } = command;
        const item = tree.items.get(id);
        const reply = (found: Sent) => send(`.${type} ${seq}${written(found)}`);
        if (!item) reply({ error: "not-found" });
        else if (type === "measure") {
            const index = props.get("index");
            reply((typeof index === "string" ? caretIn(item, Number(index)) : measure(item)) ?? { error: "not-found" });
        } else if (type === "frame")
            requestAnimationFrame((time) => reply({ time: String(Math.round(time * 1000)), refresh: "16667" }));
        else reply({ error: "unhandled" });
    }

    function message(command: Command) {
        const { type, id, props } = command;
        const item = tree.items.get(id);
        if (!item) return;
        const amount = (name: string) => Number(props.get(name) ?? 0) || 0;
        if (type === "focus") input.focus(item);
        else if (type === "blur") input.blur(item);
        else if (item.edit?.message(command)) return;
        else if (type === "raise") frames.raise(item);
        else if (type === "scroll-to")
            item.el.scrollTo({
                left: props.has("x") ? amount("x") : undefined, top: props.has("y") ? amount("y") : undefined,
                behavior: props.has("smooth") ? "smooth" : "instant",
            });
        else if (type === "scroll-by") item.el.scrollBy({ left: amount("x"), top: amount("y") });
        else if (type === "reveal") item.el.scrollIntoView({ block: "nearest", inline: "nearest" });
    }

    const read = apcReader((kind, payload) => {
        if (kind === "G") return picture(payload);
        if (kind !== "B") return;
        const commands = parseCommands(payload);
        // For `dark:`, `light:` and all colors
        for (const { op, type, props } of commands) {
            if (type !== "appearance" || (op !== "+" && op !== "@")) continue;
            if (props.has("color-scheme")) root.dataset.scheme = String(props.get("color-scheme"));
            if (op === "+" || props.has("direction")) {
                root.dataset.dir = props.get("direction") === "rtl" ? "rtl" : "ltr";
                for (const el of root.querySelectorAll<HTMLElement>("[data-dir-auto]")) el.dir = root.dataset.dir;
            }
        }
        tree.apply(commands.filter((c) => c.type !== "appearance" && (c.op === "+" || c.op === "@" || c.op === "-")));
        for (const item of tree.items.values()) {
            item.edit?.update(item.props);
            if (!(item.frame || item.events.has("resize")) || watched.has(item)) continue;
            watched.add(item);
            resized.observe(item.el);
        }
        // What asks about something comes after what makes it.
        for (const command of commands) {
            if (command.op === "?") answer(command);
            else if (command.op === "." && command.id) message(command);
            else if (command.op === "!" && command.type === "ack") input.acknowledge(command);
            else if (command.op === "!" && command.type === "ping") send(`!ack ping ${command.seq}`);
        }
        input.showFocus();
        sizes();
        routes.update();
    });

    const screen = () => {
        const { clientWidth: width, clientHeight: height } = root;
        const pixels = `${Math.round(width * devicePixelRatio)} ${Math.round(height * devicePixelRatio)}`;
        const device = root.dataset.screen === "phone" ? "phone" : undefined;
        return `+screen screen name=Browser x=0 y=0 main window${written({ device, width, height, scale: scale(), "pixel-ratio": String(devicePixelRatio), pixels })}`;
    };
    // There is no desktop around the windows. If people want our look, the browser only does that, and what is
    // typed: a phone only shows its keyboard for a field of the browser.
    const types = look === "native" ? ["window", "text-edit", ...nativeWidgets] : ["window", "text-edit"];
    // Whether it is dark is chosen in the browser, unless someone has chosen something else in the app.
    const dark = matchMedia("(prefers-color-scheme: dark)");
    const keys = /Mac|iPhone|iPad/.test(navigator.platform) ? "mac" : "pc";
    const announce = () =>
        send(`+native-widgets widgets${written({ types: types.join(" "), keys, "color-scheme": dark.matches ? "dark" : "light" })}`);
    dark.addEventListener("change", announce);
    announce();
    send(`#observe ${observedTypes}
        #handle view?measure,text?measure,layer?measure,window?measure
        #handle view?frame,layer?frame,window?frame
        #handle view?focus,view?blur,view?scroll-to,view?scroll-by
        #handle view?reveal,text?reveal,layer?reveal
        #handle text-edit?focus,text-edit?blur,text-edit?measure
        #handle text-edit?select,text-edit?select-all,text-edit?undo,text-edit?redo
        #handle text-edit?copy,text-edit?cut,text-edit?delete
        #handle native?measure,native?reveal,native?focus,native?blur
        #handle native-window?measure,native-window?frame,native-window?raise
        +seat seat +keyboard keyboard seat=seat +pointer pointer seat=seat`);
    watchSize(root);
    send(screen());
    new ResizeObserver(() => {
        watchSize(root);
        send(screen());
    }).observe(root);
    return { read, tree, input, send };
}

/** A small screen that is touched is that of a phone, also if it is on its side. */
function watchSize(root: HTMLElement) {
    const isSmall = Math.min(root.clientWidth, root.clientHeight) < 600;
    root.dataset.screen = isSmall && matchMedia("(pointer: coarse)").matches ? "phone" : "desktop";
}
