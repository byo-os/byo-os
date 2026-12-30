// Properties shared by labels, styled runs and editable text. Only recognize
// text utilities here. A span must not acquire layout or interaction classes.
const fontWeights = new Map<string, number>([
    ["thin", 100],
    ["hairline", 100],
    ["extralight", 200],
    ["ultralight", 200],
    ["light", 300],
    ["normal", 400],
    ["regular", 400],
    ["medium", 500],
    ["semibold", 600],
    ["demibold", 600],
    ["bold", 700],
    ["extrabold", 800],
    ["ultrabold", 800],
    ["black", 900],
    ["heavy", 900],
    ["extrablack", 950],
    ["ultrablack", 950],
]);
const fontFamilies = new Map([
    ["font-mono", "ui-monospace,monospace"],
    ["font-sans", "system-ui,sans-serif"],
    ["font-serif", "serif"],
]);
const typeSizes = new Map([
    ["xs", 12],
    ["sm", 14],
    ["base", 16],
    ["lg", 18],
    ["xl", 20],
    ["2xl", 24],
    ["3xl", 30],
    ["4xl", 36],
    ["5xl", 48],
    ["6xl", 60],
]);
const inkNames = new Set([
    "fg",
    "fg-muted",
    "accent",
    "on-accent",
    "selected",
    "surface",
    "danger",
    "control",
    "line",
    "raised",
    "field",
    "backdrop",
]);
function textInk(name: string) {
    if (inkNames.has(name)) return "var(--" + name + ")";
    return compositorColor(name.replace(/^\[(.*)\]$/, "$1"));
}
function fontFamily(value: string) {
    return fontFamilies.get(value) ?? value.replace(/\$font\(([a-zA-Z][\w-]*)\)/g, '"BYO-$1"');
}
function textUtilities(style: CSSStyleDeclaration, tokens: Iterable<string>) {
    for (const token of tokens) {
        const font = token.slice(5);
        if (fontFamilies.has(token)) style.fontFamily = fontFamilies.get(token)!;
        else if (token.startsWith("font-") && fontWeights.has(font))
            style.fontWeight = String(fontWeights.get(font));
        else if (token === "italic") style.fontStyle = "italic";
        else if (token === "not-italic") style.fontStyle = "normal";
        else if (token === "underline" || token === "line-through") {
            const lines = new Set(style.textDecorationLine.split(" ").filter((l) => l && l !== "none"));
            lines.add(token);
            style.textDecorationLine = [...lines].join(" ");
        } else if (token === "no-underline") style.textDecorationLine = "none";
        else if (token.startsWith("text-")) {
            const name = token.slice(5);
            const size = typeSizes.get(name) ?? layoutNumber(/^\[([\d.]+)px\]$/.exec(name)?.[1]);
            if (size !== undefined) style.fontSize = size + "px";
            else if (["left", "right", "center", "justify"].includes(name)) style.textAlign = name;
            else {
                const ink = textInk(name);
                if (ink) style.color = ink;
            }
        }
    }
}

function typography(el: HTMLElement, props: Props, tokens: Iterable<string>) {
    const { style } = el;
    textUtilities(style, tokens);
    const family = props["font-family"];
    if (typeof family === "string") style.fontFamily = fontFamily(family);
    if (typeof props.lang === "string") el.lang = props.lang;
    else el.removeAttribute("lang");
}

function labelStyle(el: HTMLElement, props: Props) {
    const { style } = el;
    typography(el, props, el.classList);
    const color = compositorColor(props.color);
    if (color) style.color = color;
    const weight = props["font-weight"];
    if (typeof weight === "string")
        style.fontWeight = String(fontWeights.get(weight.toLowerCase()) ?? weight);
    for (const key of ["font-style", "font-stretch", "text-align", "pointer-events"]) {
        const val = props[key];
        if (typeof val === "string") style.setProperty(key, val);
    }
    const size = layoutNumber(props["font-size"]);
    if (size !== undefined) style.fontSize = Math.min(512, Math.max(1, size)) + "px";
    const height = layoutNumber(props["line-height"]);
    if (height !== undefined) style.lineHeight = String(Math.min(100, Math.max(0.1, height)));
    const axes = props["font-variation-settings"];
    if (typeof axes === "string") {
        const list = [];
        for (const item of axes.split(",")) {
            const match = /^\s*["']?([a-zA-Z0-9]{4})["']?\s+([+-]?[\d.]+)\s*$/.exec(item);
            if (match && layoutNumber(match[2]) !== undefined) list.push('"' + match[1] + '" ' + match[2]);
        }
        style.fontVariationSettings = list.join(",");
    }
    const wrap = props["white-space"];
    if (wrap === "normal" || wrap === "nowrap" || wrap === "break-word") {
        style.whiteSpace = wrap === "nowrap" ? "pre" : "pre-wrap";
        style.overflowWrap = wrap === "break-word" ? "anywhere" : "normal";
    }
    if (props.underline !== undefined || props["line-through"] !== undefined) {
        const lines = ["underline", "line-through"].filter((name) =>
            props[name] === undefined ? el.classList.contains(name) : flag(props[name]),
        );
        style.textDecorationLine = lines.join(" ") || "none";
    }
    const shade = shadowParts(props["text-shadow"]).find((s) => !s.inset && s.lengths.length >= 2);
    if (shade) style.textShadow = shade.lengths.slice(0, 2).join(" ") + " " + shade.color;
    if (props["text-shadow"] === "none") style.textShadow = "none";
}

function markStyle(style: CSSStyleDeclaration, tokens: string[], caret: boolean) {
    let border = "",
        line = "solid",
        color = "currentColor";
    for (const token of tokens) {
        if (token.startsWith("bg-")) {
            const ink = textInk(token.slice(3));
            if (ink) style.backgroundColor = ink;
        } else if (token === "border-dotted") line = "dotted";
        else if (token === "border-dashed") line = "dashed";
        else if (/^border-b(-\d+)?$/.test(token)) border = (token.split("-")[2] ?? 1) + "px";
        else if (token.startsWith("border-")) color = textInk(token.slice(7)) ?? color;
        else if (token.startsWith("rounded")) {
            const size = new Map([
                ["rounded", 4],
                ["rounded-sm", 2],
                ["rounded-md", 6],
                ["rounded-lg", 8],
                ["rounded-full", 9999],
            ]).get(token);
            if (size) style.borderRadius = size + "px";
        } else if (caret && token.startsWith("w-")) {
            const width = safeSpacing(token.slice(2), false);
            if (width !== undefined) style.width = width + "px";
        }
    }
    if (border) style.borderBottom = border + " " + line + " " + color;
}

// Split only at boundaries. BYO ranges are half-open and indexed in Unicode
// scalars. Build text nodes so guest markup never becomes HTML.
function renderLabel(el: HTMLElement, props: Props) {
    labelStyle(el, props);
    const content = props.content ?? "";
    if (!props.spans && !props.marks) {
        if (el.firstElementChild || el.textContent !== content) el.textContent = content;
        return;
    }
    const letters = Array.from(content);
    type Run = { tokens: string[]; mark: boolean; order: number };
    const starts = new Map<number, Run[]>(),
        ends = new Map<number, Run[]>(),
        carets = new Map<number, Run[]>();
    let order = 0;
    for (const key of ["spans", "marks"]) {
        const raw = props[key];
        if (typeof raw !== "string") continue;
        for (const item of raw.split(",")) {
            const match = /^(\d+)(?:-(\d+))?\s+(.+)$/.exec(item.trim());
            if (!match) continue;
            const from = Number(match[1]),
                to = Math.min(letters.length, Number(match[2]));
            if (from > letters.length) continue;
            const run = { tokens: match[3].split(/\s+/), mark: key === "marks", order: order++ };
            const insert = (map: Map<number, Run[]>, index: number) => {
                const runs = map.get(index) ?? [];
                runs.push(run);
                map.set(index, runs);
            };
            if (!match[2] && run.mark) insert(carets, from);
            else if (to > from) {
                insert(starts, from);
                insert(ends, to);
            }
        }
    }
    const points = [...new Set([0, ...starts.keys(), ...ends.keys(), ...carets.keys(), letters.length])].sort(
        (a, b) => a - b,
    );
    const fragment = document.createDocumentFragment(),
        active = new Set<Run>();
    for (const [i, at] of points.entries()) {
        for (const run of ends.get(at) ?? []) active.delete(run);
        for (const run of starts.get(at) ?? []) active.add(run);
        for (const run of carets.get(at) ?? []) {
            const caret = document.createElement("span");
            caret.className = "byo-caret";
            caret.setAttribute("aria-hidden", "true");
            markStyle(caret.style, run.tokens, true);
            fragment.append(caret);
        }
        if (at === letters.length) break;
        const text = letters.slice(at, points[i + 1]).join("");
        if (!active.size) {
            fragment.append(text);
            continue;
        }
        const span = document.createElement("span");
        span.textContent = text;
        for (const run of [...active].sort((a, b) => a.order - b.order)) {
            if (run.mark) markStyle(span.style, run.tokens, false);
            else textUtilities(span.style, run.tokens);
        }
        fragment.append(span);
    }
    el.replaceChildren(fragment);
}

function fieldOptions(el: HostElement, props: Props, id: string) {
    const target = el.rich?.element ?? el;
    if (target !== el) {
        // EditorView keeps the same contenteditable element across patches.
        for (const name of [
            "font-family",
            "font-size",
            "font-style",
            "font-weight",
            "text-align",
            "color",
            "text-decoration-line",
            "white-space",
            "overflow-wrap",
        ])
            target.style.removeProperty(name);
        target.setAttribute("data-placeholder", props.placeholder ?? "");
        target.setAttribute("aria-placeholder", props.placeholder ?? "");
    }
    typography(target, props, String(props["text-class"] ?? "").split(/\s+/));
    target.setAttribute("aria-label", String(props["aria-label"] ?? props.label ?? props.placeholder ?? id));
    const enter = props.enter;
    if (typeof enter === "string" && ["return", "search", "go", "send", "next", "done"].includes(enter))
        target.enterKeyHint = enter === "return" ? "enter" : enter;
    else target.removeAttribute("enterkeyhint");
    const caps = props.capitals;
    if (typeof caps === "string" && ["none", "sentences", "words", "characters"].includes(caps))
        target.autocapitalize = caps;
    else target.removeAttribute("autocapitalize");
    target.spellcheck =
        (props.purpose ?? "text") === "text" &&
        props.variant !== "inline" &&
        !["off", "false"].includes(String(props.spelling));
    const purpose = props.purpose;
    if (purpose && ["email", "tel", "url", "numeric", "decimal", "search"].includes(purpose))
        target.inputMode = purpose;
    else target.removeAttribute("inputmode");
    el.oncontextmenu = props.menu === "none" ? (e) => e.preventDefault() : null;
    if (!flag(props.multiline) || props.purpose === "password") return;
    const nowrap = props.wrap === "off";
    const rows = Math.min(200, Math.max(1, /^\d+$/.test(String(props.rows)) ? Number(props.rows) : 4));
    const grow = flag(props.grow) && props.variant !== "plain";
    if (el instanceof HTMLTextAreaElement) {
        el.wrap = nowrap ? "off" : "soft";
        el.rows = rows;
        if (grow) {
            el.style.setProperty("field-sizing", "content");
            el.style.minHeight = `calc(${rows}lh + 22px)`;
            if (!el.style.width) el.style.width = "100%";
        }
    } else if (el.rich) {
        if (nowrap) {
            target.style.whiteSpace = "pre";
            target.style.overflowWrap = "normal";
        }
        if (props.variant !== "plain") {
            el.style.setProperty(grow ? "min-height" : "height", `calc(${rows}lh + 26px)`);
            el.style.overflow = "auto";
        }
    }
    for (const token of el.classList) {
        const match = /^max-h-(.+)$/.exec(token);
        if (match) {
            const n = safeSpacing(match[1], true);
            if (n !== undefined) el.style.maxHeight = n + "px";
        }
    }
}
