// These controls have host-owned content alongside the app's children.
function windowSample(el: HostElement, props: Props) {
    if (!el.body) {
        el.body = document.createElement("div");
        el.append(document.createElement("header"),el.body);
    }
    el.inert = true;
    el.firstChild!.textContent = props.title ?? "";
    el.toggleAttribute("data-active",yes(props.active));
    for (const key of ["width","height","left","top"] as const) {
        if (Number.isFinite(Number(props[key]))) el.style[key] = Number(props[key])+"px";
    }
}

// Mail sends untrusted documents. Parse in an inert template and copy only
// text and structural tags. No attributes, links, scripts, CSS or subresources.
function offlineDocument(el: HostElement, props: Props, links=false) {
    if (!el.body) {
        el.body = document.createElement("div");
        el.append(el.body,document.createElement("article"));
    }
    const article = el.lastElementChild as HTMLElement;
    const html = props.html;
    el.body.hidden = html !== undefined || Boolean(props.url);
    article.hidden = !el.body.hidden;
    if (html === undefined) {
        article.textContent = props.url ? "External pages are unavailable in this offline view." : "";
        if (links && props.url) {
            article.textContent = "Enter an HTTP or HTTPS address.";
            try {
                const url = new URL(props.url);
                if (["https:","http:"].includes(url.protocol) && !url.username && !url.password) {
                    const link = document.createElement("a");
                    link.href = url.href;
                    link.rel = "noreferrer";
                    link.textContent = "Open " + url.href;
                    article.replaceChildren(link);
                }
            } catch { /* Keep the address hint. */ }
        }
        delete el.lastHTML;
        return;
    }
    if (html === el.lastHTML) return;
    el.lastHTML = html;
    const allowed = new Set("p br hr div span b i u em strong s small pre code ol ul li dl dt dd blockquote h1 h2 h3 h4 h5 h6 table caption thead tbody tfoot tr th td sub sup".split(" "));
    const template = document.createElement("template");
    template.innerHTML = html;
    function copy(source: ParentNode,parent: HTMLElement) {
        for (const child of source.childNodes) {
            if (child instanceof Text) parent.append(child.data);
            if (!(child instanceof Element) || child.namespaceURI !== "http://www.w3.org/1999/xhtml") continue;
            const tag = child.localName;
            if (["script","style","noscript","iframe","object","template","title"].includes(tag)) continue;
            const next = allowed.has(tag) ? document.createElement(tag) : parent;
            if (next !== parent) parent.append(next);
            copy(child,next);
        }
    }
    article.replaceChildren();
    copy(template.content,article);
}

function fontPanel(el: HostElement,{props,handle}: RenderNode,send: Send,disabled: boolean) {
    const modal = yes(props.modal);
    const title = props.title || "Fonts";
    el.setAttribute("aria-label",title);
    const parts = new Set((props.parts ?? "search style size preview").split(/\s+/));
    const make = <K extends "select"|"input"|"button">(tag: K,label: string) => {
        const control = document.createElement(tag);
        control.setAttribute("aria-label",label);
        control.disabled = disabled;
        return control;
    };
    const family = make("select","Font Family");
    const search = make("input","Search Fonts");
    search.type = "search";
    search.placeholder = "Search Fonts";
    const size = make("input","Font Size");
    size.type = "number";
    size.min = "1";
    size.max = "512";
    size.step = "any";
    const style = make("select","Font Style");
    for (const name of ["Regular","Bold","Italic","Bold Italic"]) style.add(new Option(name));
    const sample = document.createElement("p");
    sample.textContent = "The quick brown fox jumps over the lazy dog.";
    const choices = new Map([["","System"],["sans-serif","Sans Serif"],["serif","Serif"],
        ["monospace","Monospace"],["cursive","Cursive"],["fantasy","Fantasy"]]);
    if (props.category === "monospace") {
        choices.clear();
        choices.set("monospace","Monospace");
    }
    if (props.family && !choices.has(props.family)) choices.set(props.family,props.family);
    for (const [key,name] of choices) {
        const option = new Option(name,key);
        option.style.fontFamily = key || "system-ui";
        family.add(option);
    }
    family.value = props.family || family.options[0].value;
    search.oninput = () => {
        for (const option of family.options)
            option.hidden = !option.text.toLowerCase().includes(search.value.toLowerCase());
    };
    size.value = props.size ?? "14";
    style.selectedIndex = (Number(props.weight) >= 600 ? 1 : 0) + (yes(props.italic) ? 2 : 0);
    const choose = make("button","Choose");
    choose.textContent = "Choose";
    function update(event?: "input"|"change"|"select") {
        const weight = style.selectedIndex % 2 ? 700 : 400;
        const italic = style.selectedIndex >= 2;
        sample.style.fontFamily = family.value || "system-ui";
        sample.style.fontWeight = String(weight);
        sample.style.fontStyle = italic ? "italic" : "normal";
        choose.disabled = disabled || !size.value || !size.validity.valid;
        if (choose.disabled) return;
        sample.style.fontSize = size.value+"px";
        if (event && (!modal || event === "select"))
            send(handle,22,[event,family.value,+size.value,weight,italic]);
    }
    size.oninput = () => update("input");
    family.onchange = style.onchange = size.onchange = () => update("change");
    choose.onclick = () => update("select");
    const close = make("button",modal ? "Cancel" : "Close");
    close.textContent = close.getAttribute("aria-label");
    close.disabled = false;
    close.onclick = () => send(handle,1);
    el.oncancel = e => { e.preventDefault(); close.click(); };
    const heading = document.createElement("strong");
    heading.textContent = title;
    el.replaceChildren(heading);
    if (parts.has("search")) el.append(search);
    el.append(family);
    if (parts.has("size")) el.append(size);
    if (parts.has("style")) el.append(style);
    if (parts.has("preview")) el.append(sample);
    el.append(close);
    if (modal) el.append(choose);
    update();
}
