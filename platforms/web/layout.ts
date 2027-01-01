// Explicit compositor properties override class utilities. Only translate
// values from the BYO grammar, never arbitrary declarations or resource URLs.
function layoutNumber(value: Prop) {
    if (typeof value !== "string" || !/^[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?$/i.test(value)) return;
    const n = Number(value);
    return Number.isFinite(n) ? n : undefined;
}

function layoutLength(value: Prop) {
    if (value === "auto") return value;
    if (typeof value !== "string") return;
    const unit = /(?:vmin|vmax|vw|vh|%|px|rem)$/.exec(value)?.[0] ?? "";
    const n = layoutNumber(value.slice(0, value.length - unit.length));
    if (n === undefined) return;
    return unit === "rem" ? n * 16 + "px" : n + (unit || "px");
}

function layoutAngle(value: Prop) {
    if (typeof value !== "string") return;
    const unit = /(?:turn|tau|grad|rad|pi|deg)$/.exec(value)?.[0] ?? "";
    const n = layoutNumber(value.slice(0, value.length - unit.length));
    if (n === undefined) return;
    if (unit === "pi" || unit === "tau") return n * (unit === "pi" ? 180 : 360) + "deg";
    return n + (unit || "deg");
}

const layoutKeywords: Record<string, string> = {
    display: "flex block grid none",
    "flex-direction": "row row-reverse column column-reverse",
    "flex-wrap": "nowrap wrap wrap-reverse",
    "align-items": "default start end flex-start flex-end center baseline stretch",
    "align-self": "auto start end flex-start flex-end center baseline stretch",
    "justify-content":
        "default start end flex-start flex-end center stretch space-between space-around space-evenly",
    overflow: "visible hidden scroll clip",
    "overflow-x": "visible hidden scroll clip",
    "overflow-y": "visible hidden scroll clip",
    position: "relative absolute",
    "transform-style": "flat preserve-3d",
    "pointer-events": "auto none",
};

function layoutTransform(style: CSSStyleDeclaration, props: Props, spatial: boolean) {
    const far = layoutLength(props["translate-start"]);
    const x = far && far !== "auto" ? `calc(${far}*var(--byo-sign))` : layoutLength(props["translate-x"]),
        y = layoutLength(props["translate-y"]);
    const z = layoutNumber(props["translate-z"]);
    const rx = layoutAngle(props["rotate-x"]),
        ry = layoutAngle(props["rotate-y"]);
    const rz = layoutAngle(props["rotate-z"]) ?? layoutAngle(props.rotate);
    const scale = layoutNumber(props.scale);
    const sx = layoutNumber(props["scale-x"]) ?? scale,
        sy = layoutNumber(props["scale-y"]) ?? scale;
    const sz = spatial ? (layoutNumber(props["scale-z"]) ?? scale) : undefined;
    const parts: string[] = [];
    const offset = (v: string | undefined) => (v && v !== "auto" ? v : "0px");
    if (x || y || z !== undefined) parts.push(`translate3d(${offset(x)},${offset(y)},${z ?? 0}px)`);
    if (rz) parts.push(`rotateZ(${rz})`);
    if (ry) parts.push(`rotateY(${ry})`);
    if (rx) parts.push(`rotateX(${rx})`);
    if (sx !== undefined || sy !== undefined || sz !== undefined)
        parts.push(`scale3d(${sx ?? 1},${sy ?? 1},${sz ?? 1})`);
    if (parts.length) style.transform = parts.join(" ");
}

function compositorLayout(el: HTMLElement, props: Props) {
    const style = el.style;
    for (const [key, allowed] of Object.entries(layoutKeywords)) {
        const value = props[key];
        if (typeof value === "string" && allowed.split(" ").includes(value))
            style.setProperty(key, value === "default" ? "initial" : value);
    }
    for (const key of [
        "width",
        "height",
        "min-width",
        "min-height",
        "max-width",
        "max-height",
        "left",
        "top",
        "right",
        "bottom",
        "flex-basis",
        "gap",
        "column-gap",
        "row-gap",
    ]) {
        const length = layoutLength(props[key]);
        if (length) style.setProperty(key, length);
    }
    for (const [key, place] of Object.entries(places)) {
        const length = layoutLength(props[key]);
        if (length) style.setProperty(place, length);
    }
    for (const key of ["margin", "padding", "border-width"]) {
        const value = props[key];
        if (typeof value !== "string") continue;
        const values = value.trim().split(/\s+/).map(layoutLength);
        if (values.length !== 1 && values.length !== 4 && values.length !== 2) continue;
        if (values.every(Boolean)) style.setProperty(key, values.join(" "));
    }
    if (style.borderWidth) style.borderStyle = "solid";
    for (const key of ["flex-grow", "flex-shrink", "opacity"]) {
        const n = layoutNumber(props[key]);
        if (n !== undefined) style.setProperty(key, String(n));
    }
    const order = layoutNumber(props.order);
    if (order !== undefined && Number.isInteger(order)) {
        style.zIndex = String(order);
        if (!style.position && !el.classList.contains("absolute")) style.position = "relative";
    }
    const blur = layoutNumber(props["backdrop-blur"]),
        saturation = layoutNumber(props["backdrop-saturate"]);
    const filters = [];
    if (blur !== undefined) filters.push(`blur(${Math.max(0, blur)}px)`);
    if (saturation !== undefined) filters.push(`saturate(${Math.max(0, saturation)})`);
    if (props["backdrop-invert"] !== undefined) filters.push(`invert(${String(props["backdrop-invert"]) === "false" ? 0 : 1})`);
    if (filters.length) style.backdropFilter = filters.join(" ");
    layoutTransform(style, props, el.dataset.kind !== "view");
    if (typeof props.cursor === "string" && /^[a-z-]+$/.test(props.cursor)) style.cursor = props.cursor;
    if (props["touch-action"] === "none") style.touchAction = "none";
    if (props["touch-action"] === "scroll") style.touchAction = "pan-x pan-y";
    if (props.tooltip !== undefined) el.title = String(props.tooltip);
    else el.removeAttribute("title");
}

// Match style/concentric.rs. Work outside in, after the batch links children.
// For clipping use the farther edge so a title bar squares the corners below it.
function cornerLayout(root: HTMLElement) {
    const corners = ["TopLeft", "TopRight", "BottomRight", "BottomLeft"] as const;
    const sides: Record<string, number[]> = {
        all: [0, 1, 2, 3],
        t: [0, 1],
        r: [1, 2],
        b: [2, 3],
        l: [0, 3],
        tl: [0],
        tr: [1],
        br: [2],
        bl: [3],
    };
    const sizes: Record<string, number> = {
        none: 0,
        sm: 2,
        md: 6,
        lg: 8,
        xl: 12,
        "2xl": 16,
        "3xl": 24,
        full: 9999,
    };
    const marked = new Map<HTMLElement, { minimum: (string | undefined)[]; cuts: boolean }>();
    const watched = new Set<HTMLElement>();
    let frame = 0;
    const observer = new ResizeObserver(schedule);

    function schedule() {
        if (!frame && (marked.size || watched.size)) frame = requestAnimationFrame(resolve);
    }
    function resolve() {
        frame = 0;
        const next = new Set<HTMLElement>();
        const ordered = [...marked.keys()]
            .filter((el) => root.contains(el))
            .sort((a, b) => (a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING ? -1 : 1));
        for (const el of ordered) {
            next.add(el);
            const { minimum, cuts } = marked.get(el)!;
            const rect = el.getBoundingClientRect();
            let beforeX = 0,
                beforeY = 0,
                afterX = 0,
                afterY = 0;
            const radii = [0, 0, 0, 0];
            for (
                let parent = el.parentElement;
                parent && root.contains(parent);
                parent = parent.parentElement
            ) {
                next.add(parent);
                const css = getComputedStyle(parent);
                const outer = parent.getBoundingClientRect();
                const max = Math.min(outer.width, outer.height) / 2;
                const inherited = corners.map((corner) => {
                    const value = css[`border${corner}Radius`];
                    return Math.min(max, parseFloat(value) * (value.endsWith("%") ? max / 50 : 1));
                });
                if (["auto", "scroll"].includes(css.overflowX)) {
                    beforeX += parent.scrollLeft;
                    afterX += Math.max(0, parent.scrollWidth - parent.clientWidth - parent.scrollLeft);
                }
                if (["auto", "scroll"].includes(css.overflowY)) {
                    beforeY += parent.scrollTop;
                    afterY += Math.max(0, parent.scrollHeight - parent.clientHeight - parent.scrollTop);
                }
                if (!inherited.some(Boolean)) continue;
                const left = rect.left - outer.left + beforeX,
                    right = outer.right - rect.right + afterX;
                const top = rect.top - outer.top + beforeY,
                    bottom = outer.bottom - rect.bottom + afterY;
                const inset = cuts ? Math.max : Math.min;
                [inset(left, top), inset(right, top), inset(right, bottom), inset(left, bottom)].forEach(
                    (v, i) => {
                        radii[i] = Math.max(0, inherited[i] - Math.max(0, v));
                    },
                );
                break;
            }
            corners.forEach((corner, i) => {
                const min = minimum[i];
                if (min)
                    el.style[`border${corner}Radius`] =
                        `min(${Math.min(rect.width, rect.height) / 2}px,max(${min},${radii[i]}px))`;
            });
            if (cuts) {
                const css = getComputedStyle(el);
                el.style.setProperty("--byo-corners", corners.map((c) => css[`border${c}Radius`]).join(" "));
            }
        }
        for (const el of watched)
            if (!next.has(el)) {
                observer.unobserve(el);
                watched.delete(el);
            }
        for (const el of next)
            if (!watched.has(el)) {
                observer.observe(el);
                watched.add(el);
            }
    }

    function update(el: HTMLElement, props: Props) {
        marked.delete(el);
        const cuts = flag(props["clip-corners"]);
        if (cuts) el.style.clipPath = "inset(0 round var(--byo-corners, 0px))";
        const minimum: (string | undefined)[] = [];
        for (const token of el.classList) {
            const match = /^rounded-(?:(tl|tr|br|bl|l|b|r|t)-)?concentric(?:-([a-z0-9-]+))?$/.exec(token);
            if (!match) continue;
            const size = match[2] ?? "none";
            const min = Object.hasOwn(sizes, size) ? sizes[size] + "px" : `var(--${size}-radius,0px)`;
            for (const i of sides[match[1] ?? "all"]) minimum[i] = min;
        }
        if (typeof props["border-radius"] === "string") {
            const values = props["border-radius"].trim().split(/\s+/);
            if (values.length === 1 || values.length === 4) {
                minimum.length = 0;
                corners.forEach((corner, i) => {
                    const token = values[i % values.length];
                    const match = /^concentric(?:\(([^)]+)\))?$/.exec(token);
                    if (match) minimum[i] = layoutLength(match[1] ?? "0");
                    else {
                        const radius = layoutLength(token);
                        if (radius) el.style[`border${corner}Radius`] = radius;
                    }
                });
            }
        }
        if (minimum.some(Boolean) || cuts) marked.set(el, { minimum, cuts });
    }
    return { update, schedule, remove: (el: HTMLElement) => marked.delete(el) };
}

function compositorColor(value: Prop) {
    if (typeof value !== "string") return;
    const color = value.trim().replaceAll("_", " ");
    if (
        /^(?:#[a-f0-9]{3,8}|[a-z]+|(?:rgba?|hsla?|color)\([a-z0-9.,%+\s/-]+\))$/i.test(color) &&
        CSS.supports("color", color)
    )
        return color;
    return undefined;
}

// Only gradient and color functions. In particular image-set("…") can fetch
// a remote resource even without an explicit url().
function compositorGradient(value: Prop) {
    if (typeof value !== "string" || !/^(?:linear|radial|conic)-gradient\(/.test(value)) return;
    const stops = value.replace(/(?:rgba?|hsla?|color)\([a-z0-9.,%+\s/-]+\)/gi, "red");
    if (
        /^(?:linear|radial|conic)-gradient\([a-z0-9.,%+\s-]+\)$/i.test(stops) &&
        CSS.supports("background-image", value)
    )
        return value;
    return undefined;
}

function shadowParts(value: Prop) {
    if (typeof value !== "string") return [];
    const parts: string[][] = [[]];
    for (const [word] of value.matchAll(/(?:rgba?|hsla?|color)\([^()]*\)|[^\s,]+|,/g)) {
        if (word === ",") parts.push([]);
        else parts[parts.length - 1].push(word);
    }
    return parts.map((tokens) => {
        const lengths: string[] = [];
        let color = "black";
        for (const token of tokens) {
            const length = token === "hairline" ? 1 / devicePixelRatio + "px" : layoutLength(token);
            if (length && length !== "auto") lengths.push(length);
            else color = compositorColor(token) ?? color;
        }
        return { lengths, color, inset: tokens.includes("inset") };
    });
}

function compositorPaint(style: CSSStyleDeclaration, props: Props) {
    const background = compositorColor(props["background-color"]);
    if (background) style.backgroundColor = background;
    const border = compositorColor(props["border-color"]);
    if (border) style.borderColor = border;
    const gradient = compositorGradient(props["background-gradient"]);
    if (gradient) style.backgroundImage = gradient;
    const picture = /^\$img\((\d+)\)$/.exec(String(props["background-image"]))?.[1];
    if (picture) style.background = `var(--img-${picture}) 0 0 / 100% 100% no-repeat ${background ?? ""}`;
    const shadows: string[] = [];
    for (const { lengths, color, inset } of shadowParts(props.outline)) {
        if (lengths.length === 1) shadows.push(`${inset ? "inset " : ""}0 0 0 ${lengths[0]} ${color}`);
    }
    for (const { lengths, color, inset } of shadowParts(props["box-shadow"])) {
        if (lengths.length >= 2 && lengths.length <= 4)
            shadows.push(`${inset ? "inset " : ""}${lengths.join(" ")} ${color}`);
    }
    if (shadows.length) style.boxShadow = shadows.join(",");
    else if (props["box-shadow"] === "none") style.boxShadow = "none";
    for (const { lengths, color, inset } of shadowParts(props["drop-shadow"])) {
        if (inset || lengths.length < 2) continue;
        const px = lengths.map((v) => (v.endsWith("px") ? parseFloat(v) : 0));
        const blur = Math.min(200, Math.max(0, px[2] ?? 0)) / 2;
        style.filter = `drop-shadow(${px[0]}px ${px[1]}px ${blur}px ${color})`;
        break;
    }
}
