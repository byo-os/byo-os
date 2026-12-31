// A compositor made of elements: what Bevy does in system/compositor, for a page. It is an ordinary client of the
// orchestrator, and gets what the daemons have already drawn, as `view` and `text`.
const observedTypes = "view,text,layer,window,icon,text-edit";

function compositor(root: HTMLElement, icons: WebExports, write: (text: string) => void) {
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

    const resized = new ResizeObserver(() => sizes());
    const watched = new Set<Item>();
    const tree = objectTree(root, iconService(root, icons), {
        made(item) {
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
        else if (type === "scroll-to")
            item.el.scrollTo({
                left: props.has("x") ? amount("x") : undefined, top: props.has("y") ? amount("y") : undefined,
                behavior: props.has("smooth") ? "smooth" : "instant",
            });
        else if (type === "scroll-by") item.el.scrollBy({ left: amount("x"), top: amount("y") });
        else if (type === "reveal") item.el.scrollIntoView({ block: "nearest", inline: "nearest" });
    }

    const read = apcReader((kind, payload) => {
        if (kind !== "B") return;
        const commands = parseCommands(payload);
        tree.apply(commands.filter((c) => c.op === "+" || c.op === "@" || c.op === "-"));
        for (const item of tree.items.values()) {
            item.edit?.update(item.props);
            if (!item.events.has("resize") || watched.has(item)) continue;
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
    });

    const screen = () => {
        const { clientWidth: width, clientHeight: height } = root;
        const pixels = `${Math.round(width * devicePixelRatio)} ${Math.round(height * devicePixelRatio)}`;
        return `+screen screen name=Browser x=0 y=0 main window${written({ width, height, scale: scale(), "pixel-ratio": String(devicePixelRatio), pixels })}`;
    };
    const appearance = () => `+appearance look color-scheme=${root.dataset.scheme ?? "dark"}`;
    send(`#observe ${observedTypes}
        #handle view?measure,text?measure,layer?measure,window?measure
        #handle view?frame,layer?frame,window?frame
        #handle view?focus,view?blur,view?scroll-to,view?scroll-by
        #handle view?reveal,text?reveal,layer?reveal
        #handle text-edit?focus,text-edit?blur,text-edit?measure
        +seat seat +keyboard keyboard seat=seat +pointer pointer seat=seat`);
    send(screen());
    send(appearance());
    new ResizeObserver(() => send(screen())).observe(root);
    new MutationObserver(() => send(appearance())).observe(root, { attributes: true, attributeFilter: ["data-scheme"] });
    return { read, tree, input, send };
}
