// Classes mean what system/compositor/src/style/tailwind.rs says, not what a
// stylesheet happens to have. Each distinct class string becomes one set of
// rules in the order of its words, so that the last one wins as it does there.
// Values are parsed and written again: no text of a guest gets into the CSS.
interface ClassNames {
    skins: Record<string, string>;
    colors: Record<string, string>;
    grays: Record<string, [string, string]>;
    radius: Record<string, number>;
    size: Record<string, number>;
    padding: Record<string, number>;
    phone: Record<string, number>;
}
declare const compositorClasses: ClassNames;
type Declarations = Record<string, string>;

const windowSteps: Record<string, number> = { sm: 640, md: 768, lg: 1024, xl: 1280, "2xl": 1536 };
const containerSizes: Record<string, number> = {
    "3xs": 256, "2xs": 288, xs: 320, sm: 384, md: 448, lg: 512, xl: 576,
    "2xl": 672, "3xl": 768, "4xl": 896, "5xl": 1024, "6xl": 1152, "7xl": 1280,
};
const own = <T>(names: Record<string, T>, name: string) => (Object.hasOwn(names, name) ? names[name] : undefined);

const classWords: Record<string, Declarations> = {
    flex: { display: "flex" }, "inline-flex": { display: "flex" }, block: { display: "block" },
    grid: { display: "grid" }, hidden: { display: "none" }, invisible: { visibility: "hidden" },
    relative: { position: "relative" }, static: { position: "relative" },
    absolute: { position: "absolute" }, fixed: { position: "absolute" },
    "flex-row": { "flex-direction": "row" }, "flex-col": { "flex-direction": "column" },
    "flex-row-reverse": { "flex-direction": "row-reverse" }, "flex-col-reverse": { "flex-direction": "column-reverse" },
    "flex-wrap": { "flex-wrap": "wrap" }, "flex-nowrap": { "flex-wrap": "nowrap" },
    "flex-wrap-reverse": { "flex-wrap": "wrap-reverse" },
    grow: { "flex-grow": "1" }, "flex-grow": { "flex-grow": "1" },
    "grow-0": { "flex-grow": "0" }, "flex-grow-0": { "flex-grow": "0" },
    shrink: { "flex-shrink": "1" }, "flex-shrink": { "flex-shrink": "1" },
    "shrink-0": { "flex-shrink": "0" }, "flex-shrink-0": { "flex-shrink": "0" },
    // A percentage, so that it is as large as its content if the size around it depends on that
    "flex-1": { flex: "1 1 0%" }, "flex-auto": { flex: "1 1 auto" },
    "flex-initial": { flex: "0 1 auto" }, "flex-none": { flex: "0 0 auto" },
    "pointer-events-none": { "pointer-events": "none" }, "pointer-events-auto": { "pointer-events": "auto" },
    "text-left": { "text-align": "left" }, "text-center": { "text-align": "center" },
    "text-right": { "text-align": "right" }, "text-start": { "text-align": "start" }, "text-end": { "text-align": "end" },
    "text-auto": { "unicode-bidi": "plaintext", "text-align": "start" }, "text-justify": { "text-align": "justify" },
    "whitespace-normal": { "white-space": "pre-wrap", "text-overflow": "clip" },
    "whitespace-nowrap": { "white-space": "pre" },
    "break-words": { "white-space": "pre-wrap", "overflow-wrap": "anywhere" },
    truncate: { "white-space": "pre", overflow: "hidden", "text-overflow": "ellipsis" },
    "text-ellipsis": { "white-space": "pre", overflow: "hidden", "text-overflow": "ellipsis" },
    italic: { "font-style": "italic" }, "not-italic": { "font-style": "normal" },
    underline: { "--byo-under": "underline" }, "line-through": { "--byo-through": "line-through" },
    "no-underline": { "--byo-under": " ", "--byo-through": " " },
    "text-shadow": { "text-shadow": "0 1px 2px #0008" }, "text-shadow-none": { "text-shadow": "none" },
    "bg-none": { "background-image": "none" },
    "edge-none": { "--byo-edge": "0 0 #0000" }, "shadow-none": { "--byo-shadow": "0 0 #0000" },
    ring: { "--byo-ring-width": "1px" },
    transition: {
        "transition-property": "color,background-color,border-color,opacity,box-shadow,translate,scale,rotate,backdrop-filter",
        "transition-duration": ".15s",
    },
    "transition-all": { "transition-property": "all", "transition-duration": ".15s" },
    "transition-colors": { "transition-property": "color,background-color,border-color", "transition-duration": ".15s" },
    "transition-opacity": { "transition-property": "opacity", "transition-duration": ".15s" },
    "transition-transform": { "transition-property": "translate,scale,rotate", "transition-duration": ".15s" },
    "transition-none": { "transition-property": "none" },
};
const classShadows: Record<string, string> = {
    "shadow-sm": "0 1px 2px #0000000d",
    shadow: "0 1px 3px #0000001a,0 1px 2px -1px #0000001a",
    "shadow-md": "0 4px 6px -1px #0000001a,0 2px 4px -2px #0000001a",
    "shadow-lg": "0 10px 15px -3px #0000001a,0 4px 6px -4px #0000001a",
    "shadow-xl": "0 20px 25px -5px #0000001a,0 8px 10px -6px #0000001a",
    "shadow-2xl": "0 25px 50px -12px #00000040",
    "shadow-inner": "inset 0 2px 4px #0000000d",
};
const classEdges: Record<string, [string, string][]> = {
    raised: [["edge-light", "edge-darker"], ["edge-lighter", "edge-dark"]],
    pressed: [["edge-darker", "edge-light"], ["edge-dark", "edge-lighter"]],
    sunken: [["edge-dark", "edge-light"]],
    field: [["edge-dark", "edge-light"], ["edge-darker", "edge-lighter"]],
    etched: [["edge-dark", "edge-light"], ["edge-light", "edge-dark"]],
};
const classAlign: Record<string, string> = {
    start: "flex-start", end: "flex-end", center: "center", baseline: "baseline", stretch: "stretch",
    between: "space-between", around: "space-around", evenly: "space-evenly", auto: "auto",
};
const classLeading: Record<string, number> = { none: 1, tight: 1.25, snug: 1.375, normal: 1.5, relaxed: 1.625, loose: 2 };
const classRadii: Record<string, number> = { "": 4, none: 0, sm: 2, md: 6, lg: 8, xl: 12, "2xl": 16, "3xl": 24, full: 9999 };
const classBlurs: Record<string, number> = { "-none": 0, "-xs": 4, "": 8, "-sm": 8, "-md": 12, "-lg": 16, "-xl": 24, "-2xl": 40, "-3xl": 64 };
const classEasing: Record<string, string> = {
    linear: "linear", in: "ease-in", out: "ease-out", "in-out": "ease-in-out",
    spring: "cubic-bezier(.3,1.2,.4,1)",
};
const classDirections: Record<string, string> = {
    t: "to top", tr: "to top right", r: "to right", br: "to bottom right",
    b: "to bottom", bl: "to bottom left", l: "to left", tl: "to top left",
};
const boxSides: Record<string, string[]> = {
    "": ["top", "right", "bottom", "left"], x: ["right", "left"], y: ["top", "bottom"],
    t: ["top"], r: ["right"], b: ["bottom"], l: ["left"], s: ["inline-start"], e: ["inline-end"],
};
const boxCorners: Record<string, string[]> = {
    "": ["top-left", "top-right", "bottom-right", "bottom-left"],
    t: ["top-left", "top-right"], r: ["top-right", "bottom-right"],
    b: ["bottom-right", "bottom-left"], l: ["top-left", "bottom-left"],
    tl: ["top-left"], tr: ["top-right"], br: ["bottom-right"], bl: ["bottom-left"],
    s: ["start-start", "end-start"], e: ["start-end", "end-end"],
    ss: ["start-start"], se: ["start-end"], es: ["end-start"], ee: ["end-end"],
};
/** Where lines begin and end, which is on the other side from right to left. `--byo-sign` is -1 then, see page.css. */
const places: Record<string, string> = { start: "inset-inline-start", end: "inset-inline-end" };
const each = (names: string[], prefix: string, value: string, suffix = "") =>
    Object.fromEntries(names.map((name) => [prefix + name + suffix, value]));
const bracketed = (value: string) => /^\[(.*)\]$/.exec(value)?.[1];

function classNumber(value: string) {
    return /^\d+(?:\.\d+)?$/.test(value) ? Number(value) : undefined;
}

function classColor(value: string): string | undefined {
    const inner = bracketed(value);
    if (inner !== undefined) return compositorColor(inner);
    const [base, opacity, more] = value.split("/");
    if (more !== undefined) return;
    if (opacity !== undefined) {
        const alpha = classNumber(opacity);
        const color = classColor(base);
        return alpha === undefined || !color
            ? undefined
            : `color-mix(in srgb,${color} ${Math.min(100, alpha)}%,transparent)`;
    }
    if (["transparent", "black", "white"].includes(base)) return base;
    return themeColor(base) ?? own(compositorClasses.colors, base);
}

// A palette can have any of these. What it leaves out follows from the others.
function themeColor(name: string): string | undefined {
    const mix = (color: string, other: string, much: number) =>
        `color-mix(in srgb,${classColor(color)},${other} ${much}%)`;
    const pair = (light: string, dark: string) => `light-dark(${classColor(light)},${classColor(dark)})`;
    const gray = own(compositorClasses.grays, name);
    let usual: string | undefined;
    if (gray) {
        usual = `light-dark(${gray[0]},${gray[1]})`;
        if (name === "selected-inactive") usual = `color-mix(in srgb,${usual} 30%,transparent)`;
    } else {
        const others: Record<string, () => string> = {
            accent: () => pair("blue-600", "blue-500"),
            "accent-hover": () => mix("accent", "white", 20),
            "accent-pressed": () => mix("accent", "black", 15),
            "accent-light": () => mix("accent", "white", 40),
            "on-accent": () => "white",
            selected: () =>
                `light-dark(color-mix(in srgb,${classColor("accent")} 30%,transparent),color-mix(in srgb,${classColor("accent")} 50%,transparent))`,
            highlight: () => `color-mix(in srgb,${classColor("control-hover")} 60%,transparent)`,
            danger: () => classColor("red-500")!,
            "danger-hover": () => classColor("red-400")!,
            "danger-pressed": () => classColor("red-600")!,
            "on-danger": () => "white",
            success: () => pair("green-600", "green-500"),
            warning: () => pair("amber-600", "amber-400"),
            "titlebar-end": () => classColor("titlebar")!,
            "titlebar-inactive-end": () => classColor("titlebar-inactive")!,
            "on-titlebar": () => classColor("fg")!,
            "on-titlebar-inactive": () => classColor("fg-faint")!,
            "on-field": () => classColor("fg")!,
            "on-tooltip": () => classColor("fg")!,
            tooltip: () => classColor("raised")!,
            "edge-light": () => mix("control", "white", 80),
            "edge-lighter": () => mix("control", "white", 40),
            "edge-dark": () => mix("control", "black", 35),
            "edge-darker": () => mix("control", "black", 80),
        };
        usual = own(others, name)?.();
        if (!usual && name.endsWith("-line")) {
            const fill = classColor(name.slice(0, -5));
            if (fill) usual = `color-mix(in srgb,${fill},${classColor("fg")} 8%)`;
        }
    }
    return usual && `var(--${name},${usual})`;
}

function themeLength(kind: "radius" | "size" | "padding", name: string) {
    const usual = own(compositorClasses[kind], name);
    if (usual === undefined) return;
    const length = `var(--${name}-${kind},${usual}px)`;
    // Large enough for fingers. `--byo-phone` is 1 there.
    const least = own(compositorClasses.phone, `${name}-${kind}`);
    return least ? `max(${length},calc(var(--byo-phone,0)*${least}px))` : length;
}

function classSpacing(value: string): string | undefined {
    const inner = bracketed(value);
    if (inner !== undefined) return layoutLength(inner);
    if (value === "px") return "1px";
    if (value === "full") return "100%";
    const n = classNumber(value);
    if (n !== undefined) return n * 4 + "px";
    const parts = value.split("/").map(classNumber);
    if (parts.length === 2 && parts[0] !== undefined && parts[1]) return Math.round((parts[0] / parts[1]) * 1000) / 10 + "%";
    return themeLength("padding", value);
}

function classSize(value: string, height: boolean): string | undefined {
    if (["auto", "min", "max", "fit", "none"].includes(value)) return "auto";
    if (value === "screen") return height ? "100vh" : "100vw";
    if (/^[sld]v[wh]$/.test(value)) return "100" + value;
    const container = height ? undefined : own(containerSizes, value);
    return themeLength("size", value) ?? classSpacing(value) ?? (container === undefined ? undefined : container + "px");
}

function negative(value: string | undefined, sign: number) {
    return value && sign < 0 ? `calc(-1*${value})` : value;
}

function classDeclarations(word: string): Declarations | undefined {
    const known = own(classWords, word);
    if (known) return known;
    const shadow = own(classShadows, word);
    if (shadow) return { "--byo-shadow": shadow };
    const sign = word.startsWith("-") ? -1 : 1;
    const name = sign < 0 ? word.slice(1) : word;
    const cut = name.indexOf("-");
    const key = cut < 0 ? name : name.slice(0, cut),
        rest = cut < 0 ? "" : name.slice(cut + 1);
    const one = (property: string, value: string | undefined) => (value === undefined ? undefined : { [property]: value });

    if (sign > 0) {
        const aligned = { items: "align-items", justify: "justify-content", self: "align-self" }[key];
        if (aligned) return one(aligned, own(classAlign, rest));
        const sized = /^(min-|max-)?([wh])-(.+)$/.exec(name);
        if (sized) {
            const [, limit = "", axis, amount] = sized;
            const value = classSize(amount, axis === "h");
            return one(limit + (axis === "h" ? "height" : "width"), limit === "max-" && value === "auto" ? "none" : value);
        }
        const padded = /^p([xytrblse]?)$/.exec(key);
        if (padded) {
            const value = classSpacing(rest);
            return value === undefined ? undefined : each(boxSides[padded[1]], "padding-", value);
        }
        if (key === "size") {
            const value = classSize(rest, false);
            return value === undefined ? undefined : { width: value, height: value };
        }
        if (key === "basis") return one("flex-basis", classSize(rest, false));
        if (key === "gap") {
            const axis = /^([xy])-(.+)$/.exec(rest);
            return one(!axis ? "gap" : axis[1] === "x" ? "column-gap" : "row-gap", classSpacing(axis?.[2] ?? rest));
        }
        if (key === "overflow") {
            const match = /^(?:([xy])-)?(hidden|visible|scroll|auto|clip)$/.exec(rest);
            return match
                ? { ["overflow" + (match[1] ? "-" + match[1] : "")]: match[2] === "scroll" ? "auto" : match[2] }
                : undefined;
        }
        if (key === "cursor") return /^[a-z-]+$/.test(rest) && CSS.supports("cursor", rest) ? { cursor: rest } : undefined;
        if (key === "opacity") return one("opacity", /^\d+$/.test(rest) ? String(Number(rest) / 100) : undefined);
        if (key === "leading") {
            const factor = own(classLeading, rest) ?? layoutNumber(bracketed(rest));
            return one("line-height", factor === undefined ? undefined : String(factor));
        }
        if (key === "font") {
            const family = fontFamilies.get(name);
            if (family) return { "font-family": family };
            return one("font-weight", fontWeights.get(rest)?.toString());
        }
        if (name.startsWith("text-shadow-")) {
            const color = classColor(name.slice(12));
            return color ? { "text-shadow": "0 1px 2px " + color } : undefined;
        }
        if (key === "text") {
            const size = typeSizes.get(rest);
            if (size) return { "font-size": size + "px" };
            const length = layoutLength(bracketed(rest));
            return length && length !== "auto" ? { "font-size": length } : one("color", classColor(rest));
        }
        if (key === "rounded") {
            const [, corners = "", size = ""] = /^(?:(tl|tr|br|bl|ss|se|es|ee|t|r|b|l|s|e)(?:-|$))?(.*)$/.exec(rest)!;
            // Those follow the corners around them, which needs a layout first.
            if (size.startsWith("concentric")) return {};
            const pixels = own(classRadii, size);
            const value = pixels !== undefined ? pixels + "px" : (layoutLength(bracketed(size)) ?? themeLength("radius", size));
            return value ? each(boxCorners[corners], "border-", value, "-radius") : undefined;
        }
        if (key === "border") {
            const [, side = "", size = ""] = /^(?:([trblxyse])(?:-|$))?(.*)$/.exec(rest)!;
            const inner = bracketed(size);
            const pixels = size === "" ? 1 : classNumber(size);
            const width = pixels !== undefined ? pixels + "px" : layoutLength(inner);
            if (width && width !== "auto") return each(boxSides[side], "border-", width, "-width");
            const color = classColor(size);
            return color ? each(boxSides[side], "border-", color, "-color") : undefined;
        }
        if (key === "edge") {
            const rings = own(classEdges, rest)?.flatMap(([start, end], i) => [
                `inset ${i + 1}px ${i + 1}px ${classColor(start)}`,
                `inset -${i + 1}px -${i + 1}px ${classColor(end)}`,
            ]);
            return rings && { "--byo-edge": rings.join(",") };
        }
        if (key === "shadow") {
            const inner = bracketed(rest);
            const parts = inner ? shadowParts(inner.replaceAll("_", " ")) : [];
            if (!parts.length || parts.some((p) => p.lengths.length < 2 || p.lengths.length > 4)) return;
            return { "--byo-shadow": parts.map((p) => `${p.inset ? "inset " : ""}${p.lengths.join(" ")} ${p.color}`).join(",") };
        }
        if (key === "ring") {
            const width = classNumber(bracketed(rest)?.replace(/px$/, "") ?? rest);
            if (width !== undefined) return { "--byo-ring-width": Math.min(100, width) + "px" };
            return one("--byo-ring-color", classColor(rest));
        }
        if (name.startsWith("backdrop-blur")) {
            const suffix = name.slice(13);
            const inner = bracketed(suffix.slice(1));
            const blur = inner ? layoutNumber(inner.replace(/px$/, "")) : own(classBlurs, suffix);
            return one("--byo-blur", blur === undefined ? undefined : `blur(${Math.max(0, blur)}px)`);
        }
        if (name.startsWith("backdrop-saturate-")) {
            const much = classNumber(name.slice(18));
            return one("--byo-saturate", much === undefined ? undefined : `saturate(${much}%)`);
        }
        if (name === "backdrop-invert" || name === "backdrop-invert-0") return { "--byo-invert": `invert(${name.endsWith("0") ? 0 : 1})` };
        const stop = { from: "--byo-from", via: "--byo-via", to: "--byo-to" }[key];
        if (stop) {
            const color = classColor(rest);
            if (!color) return;
            return key === "via"
                ? { "--byo-stops": `var(--byo-from),${color},var(--byo-to)` }
                : { [stop]: color };
        }
        if (key === "bg") {
            const direction = own(classDirections, rest.replace(/^(?:linear|gradient)-to-/, ""));
            if (direction && rest.includes("-to-")) return { "background-image": `linear-gradient(${direction},var(--byo-stops))` };
            if (rest === "radial" || rest === "conic") return { "background-image": `${rest}-gradient(var(--byo-stops))` };
            const gradient = compositorGradient(bracketed(rest)?.replaceAll("_", " "));
            return gradient ? { "background-image": gradient } : one("background-color", classColor(rest));
        }
        if (key === "duration" || key === "delay") {
            const ms = classNumber(rest);
            return one("transition-" + key, ms === undefined ? undefined : Math.min(10000, ms) + "ms");
        }
        if (key === "ease") return one("transition-timing-function", own(classEasing, rest) ?? (rest.includes("spring") ? classEasing.spring : undefined));
    }

    const placed = /^(m[xytrblse]?|inset(?:-[xy](?=-))?|top|right|bottom|left|start|end)-(.+)$/.exec(name);
    if (placed) {
        const value = placed[2] === "auto" && sign > 0 ? "auto" : negative(classSpacing(placed[2]), sign);
        if (value === undefined) return;
        if (placed[1].startsWith("m")) return each(boxSides[placed[1].slice(1)], "margin-", value);
        if (placed[1].startsWith("inset")) return each(boxSides[placed[1].slice(6)], "", value);
        return { [places[placed[1]] ?? placed[1]]: value };
    }
    if (key === "order") {
        const amount = { first: -9999, last: 9999, none: 0 }[rest] ?? layoutNumber(bracketed(rest) ?? rest);
        return amount !== undefined && Number.isInteger(amount) ? { "z-index": String(amount * sign) } : undefined;
    }
    const moved = /^translate-([xy])-(.+)$/.exec(name);
    if (moved) return one("--byo-" + moved[1], negative(classSpacing(moved[2]), sign));
    if (name.startsWith("translate-start-")) {
        const far = negative(classSpacing(name.slice(16)), sign);
        return one("--byo-x", far && `calc(${far}*var(--byo-sign))`);
    }
    const scaled = /^scale-(?:([xy])-)?(.+)$/.exec(name);
    if (scaled) {
        const inner = bracketed(scaled[2]);
        const n = inner !== undefined ? layoutNumber(inner) : classNumber(scaled[2]);
        if (n === undefined) return;
        const factor = String(inner !== undefined ? n : n / 100);
        return scaled[1]
            ? { ["--byo-scale-" + scaled[1]]: factor }
            : { "--byo-scale-x": factor, "--byo-scale-y": factor };
    }
    if (key === "rotate") return one("rotate", negative(layoutAngle(bracketed(rest) ?? rest), sign));
    return;
}

// What several classes make together. Custom properties are inherited, so
// each element that uses one of them starts with its own.
const classParts: [RegExp, Declarations][] = [
    [/^border-(?:top|right|bottom|left|inline-start|inline-end)-width$/, { "border-style": "solid", "border-width": "0", "border-color": "transparent" }],
    [/^--byo-(?:shadow|edge|ring-)/, {
        "--byo-shadow": "0 0 #0000", "--byo-edge": "0 0 #0000", "--byo-ring-width": "0px", "--byo-ring-color": "",
        "box-shadow": "var(--byo-edge),0 0 0 var(--byo-ring-width) var(--byo-ring-color),var(--byo-shadow)",
    }],
    [/^--byo-(?:blur|saturate|invert)$/, {
        "--byo-blur": "blur(0px)", "--byo-saturate": "saturate(100%)", "--byo-invert": "invert(0)",
        "backdrop-filter": "var(--byo-blur) var(--byo-saturate) var(--byo-invert)",
    }],
    [/^--byo-[xy]$/, { "--byo-x": "0px", "--byo-y": "0px", translate: "var(--byo-x) var(--byo-y)" }],
    [/^--byo-scale-/, { "--byo-scale-x": "1", "--byo-scale-y": "1", scale: "var(--byo-scale-x) var(--byo-scale-y)" }],
    [/^--byo-(?:under|through)$/, {
        "--byo-under": " ", "--byo-through": " ", "text-decoration-line": "var(--byo-under) var(--byo-through)",
    }],
    [/^--byo-(?:from|to|stops)$/, {
        "--byo-from": "transparent", "--byo-to": "transparent", "--byo-stops": "var(--byo-from),var(--byo-to)",
    }],
];

// The selectors and conditions of a word such as `phone:@max-md:hidden`.
// Nothing if it can't apply here, such as in the title bar of a window.
function classVariant(word: string): { where: string; media: string[]; word: string } | undefined {
    let where = "";
    const media: string[] = [];
    // An arbitrary value may have a colon of its own.
    for (let match; (match = /^(@?[a-z0-9-]+):/.exec(word)); ) {
        const name = match[1];
        word = word.slice(match[0].length);
        const step = /^(@?)(max-)?([a-z0-9]+)$/.exec(name);
        const width = step && own(step[1] ? containerSizes : windowSteps, step[3]);
        if (name === "phone") where += ":where([data-phone])";
        else if (name === "desktop") where += ":where(:not([data-phone]))";
        else if (name === "dark" || name === "light") where += `:where([data-scheme=${name}] *)`;
        else if (name === "rtl" || name === "ltr") where += `:dir(${name})`;
        else if (name === "contrast-more") media.push("@media(prefers-contrast:more)");
        else if (name === "motion-reduce") media.push("@media(prefers-reduced-motion:reduce)");
        else if (name === "motion-safe") media.push("@media(prefers-reduced-motion:no-preference)");
        else if (width) media.push(`@container ${step![1] ? "" : "byo-window "}(width ${step![2] ? "<" : ">="} ${width}px)`);
        else return;
    }
    return { where, media, word };
}

const textWord = /^(?:text-|font-|leading-|whitespace-|break-words$|truncate$|italic$|not-italic$|underline$|no-underline$|line-through$)/;

function* classTokens(text: string, depth = 0): Generator<string> {
    for (const word of text.split(/\s+/)) {
        const [, variants = "", skin] = /^((?:@?[a-z0-9-]+:)*)skin-([a-z0-9-]+)$/.exec(word) ?? [];
        if (!skin) {
            if (word) yield word;
        } else if (depth < 4)
            for (const inner of classTokens(own(compositorClasses.skins, skin) ?? "", depth + 1)) yield variants + inner;
    }
}

function classRules(selector: string, text: string, isBox: boolean) {
    const rules: { where: string; media: string[]; body: Declarations }[] = [];
    const base: Declarations = {};
    for (const token of classTokens(text)) {
        if (token.includes("-safe")) continue;
        const variant = classVariant(token);
        // Text in a view has the look of its own classes, never of those around it.
        if (!variant || (isBox && textWord.test(variant.word))) continue;
        const body = variant.word === "@container"
            ? { "container-type": "inline-size" }
            : variant.word === "@window"
              ? { container: "byo-window / inline-size" }
              : classDeclarations(variant.word);
        if (!body) continue;
        for (const key of Object.keys(body))
            for (const [pattern, parts] of classParts) if (pattern.test(key)) Object.assign(base, parts);
        const last = rules.at(-1);
        const media = variant.media;
        if (Object.keys(body).some((key) => key.startsWith("transition")) && !media.length)
            media.push("@media(prefers-reduced-motion:no-preference)");
        if (last && last.where === variant.where && last.media.join() === media.join()) {
            // The place of a property counts, too: a longhand after its shorthand.
            for (const [key, value] of Object.entries(body)) {
                delete last.body[key];
                last.body[key] = value;
            }
        } else rules.push({ where: variant.where, media, body: { ...body } });
    }
    if (base["--byo-ring-color"] === "") base["--byo-ring-color"] = classColor("accent")!;
    if (Object.keys(base).length) rules.unshift({ where: "", media: [], body: base });
    return rules.map(({ where, media, body }) => {
        const text = Object.entries(body).map(([key, value]) => `${key}:${value}`).join(";");
        return media.reduceRight((rule, condition) => `${condition}{${rule}}`, `${selector}${where}{${text}}`);
    });
}

const classSheet = (() => {
    let sheet: CSSStyleSheet | undefined;
    const names = new Map<string, string>();
    return (text: string, isBox: boolean) => {
        const key = (isBox ? "b " : "t ") + text;
        const known = names.get(key);
        if (known !== undefined) return known;
        const name = "byo-c" + names.size;
        if (!sheet) {
            sheet = new CSSStyleSheet();
            document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
        }
        // Three times, to come before the usual look of a control.
        const rules = classRules(`.${name}.${name}.${name}`, text, isBox);
        for (const rule of rules) sheet.insertRule(rule, sheet.cssRules.length);
        names.set(key, rules.length ? name : "");
        return rules.length ? name : "";
    };
})();

function applyClasses(el: HTMLElement, text: string) {
    el.className = text;
    const name = classSheet(text.trim(), ["view", "layer", "window", "native", "native-window"].includes(el.dataset.kind ?? "view"));
    if (name) el.classList.add(name);
}
