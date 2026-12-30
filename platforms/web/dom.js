// One mount owns its children. Protocol IDs are local keys, never selectors.
function renderer(root, send, decide) {
    const elements = new Map();
    const layouts = new Map();
    function dispose(el) {
        el?.scrollObserver?.disconnect();
        layouts.get(el)?.dispose();
        layouts.delete(el);
        if (el) { observer.unobserve(el); resize.unobserve(el); }
    }
    const observer = new ResizeObserver(entries => {
        for (const {target} of entries) { layouts.get(target)?.(); target.requestRows?.(); }
    });
    const tags = new Map([
        ["select", "select"], ["app-window", "section"], ["text", "span"], ["button", "button"],
        ["menu", "details"], ["menu-item", "button"], ["toolbar", "div"],
        ["text-field", "input"], ["slider", "input"], ["checkbox", "label"], ["switch","label"],
        ["view", "div"], ["layer", "div"],
    ]);

    // Keep geometry numeric. In particular, reject arbitrary style declarations.
    function geometry(el, props) {
        for (const key of ["left", "top", "width", "height"]) {
            const value = props[key];
            if (typeof value === "string" && /^-?\d+(?:\.\d+)?(?:px|%)$/.test(value))
                el.style[key] = value;
        }
        for (const token of el.classList) {
            const match = /^(gap|p|px|py|pt|pb|w|h|text)-(?:\[(\d+(?:\.\d+)?)px\]|(\d+(?:\.\d+)?))$/.exec(token);
            if (!match) continue;
            const key = {gap:"gap",p:"padding",px:"paddingInline",py:"paddingBlock",
                pt:"paddingTop",pb:"paddingBottom",w:"width",h:"height",text:"fontSize"}[match[1]];
            el.style[key] = (match[2] ? Number(match[2]) : Number(match[3]) * 4) + "px";
        }
        for (const key of ["variant","tone","size","pressed","raised"]) {
            if (props[key] === undefined) delete el.dataset[key];
            else el.dataset[key] = props[key];
        }
        if (props.transition && !matchMedia("(prefers-reduced-motion: reduce)").matches) {
            const parts = props.transition.split(",").map(s => s.trim());
            if (parts.every(s => /^(left|top|width|height|opacity) \d{1,4}ms ease(?:-in-out|-out|-in)?$/.test(s)))
                el.style.transition = parts.join(",");
        }
    }

    let groups = 0;
    function choices(el, node, disabled) {
        const {props,handle,kind} = node;
        const select = el.localName === "select";
        const radio = kind === "radio-group";
        const options = node.options || [];
        const value = props.value ?? el.localChoice ?? props["default-value"] ??
            (kind === "segmented" ? options[0]?.[0] : "");
        const choose = next => {
            if (props.value === undefined) el.localChoice = next;
            choices(el,node,disabled);
            send(handle,3,next);
        };
        el.setAttribute("aria-label", props.label || node.id);
        const signature = JSON.stringify([options,props.placeholder]);
        if (el.optionSignature !== signature) {
            el.optionSignature = signature;
            el.replaceChildren();
            const group = "byo-radio-" + (++groups);
            if (select && props.placeholder) {
                const placeholder = new Option(props.placeholder,"");
                placeholder.disabled = true;
                el.add(placeholder);
            }
            for (const [key,label] of options) {
                if (radio) {
                    const row = document.createElement("label");
                    const input = document.createElement("input");
                    input.type = "radio";
                    input.name = group;
                    input.value = key;
                    row.append(input,label);
                    el.append(row);
                } else {
                    const option = document.createElement(select ? "option" : "button");
                    option.value = key;
                    option.textContent = label;
                    el.append(option);
                }
            }
        }
        if (select) {
            el.disabled = disabled;
            el.value = value;
            el.onchange = () => choose(el.value);
        } else if (radio) {
            el.setAttribute("role","radiogroup");
            el.toggleAttribute("data-inline",!!props.inline);
            for (const input of el.querySelectorAll("input")) {
                input.disabled = disabled;
                input.checked = input.value === value;
                input.onchange = () => choose(input.value);
            }
        } else {
            el.setAttribute("role","group");
            for (const option of el.children) {
                option.disabled = disabled;
                option.setAttribute("aria-pressed", String(option.value === value));
                option.onclick = () => choose(option.value);
            }
        }
    }

    function stepper(el, node, disabled) {
        const {props,handle,id} = node;
        const name = props.label || id;
        if (!el.firstChild) {
            const minus = document.createElement("button");
            const plus = document.createElement("button");
            minus.textContent = "−";
            plus.textContent = "+";
            el.append(minus,document.createElement("output"),plus);
        }
        const [minus, output, plus] = el.children;
        const min = Number(props.min ?? -Number.MAX_VALUE);
        const max = Math.max(min, Number(props.max ?? Number.MAX_VALUE));
        const value = Number(props.value ?? el.localChoice ?? props["default-value"] ?? props.min ?? 0);
        const increment = Number(props.step) > 0 ? Number(props.step) : 1;
        output.textContent = value + (props.unit || "");
        output.hidden = !!props.plain;
        for (const [button, direction] of [[minus,-1],[plus,1]]) {
            button.setAttribute("aria-label",(direction > 0 ? "Increase " : "Decrease ") + name);
            const next = node.steps?.[direction < 0 ? 0 : 1] ?? Math.min(max,Math.max(min,value+direction*increment));
            button.disabled = disabled || next === value;
            button.onclick = () => {
                if (props.value === undefined) {
                    el.localChoice = next;
                    stepper(el,node,disabled);
                }
                send(handle,3,String(next));
            };
        }
    }

    function progress(el, {props,id}) {
        if (!el.firstChild) el.append(document.createElement("span"),document.createElement("progress"),document.createElement("span"));
        const [label,bar,detail] = el.children;
        label.textContent = props.label || "";
        detail.textContent = props.detail || "";
        bar.max = Number(props.max) || 1;
        if (props.value === undefined) bar.removeAttribute("value");
        else bar.value = Number(props.value);
        bar.setAttribute("aria-label",props.label || id);
        bar.dataset.state = props.state || "";
    }

    function viewInput(el, {handle,props}) {
        const events = new Set((props.events || "").split(","));
        const clickable = events.has("pointerdown") && props.cursor === "pointer";
        el.onclick = clickable ? () => send(handle,0) : null;
        if (clickable) el.setAttribute("role","button");
        else el.removeAttribute("role");
        if (clickable || props.focusable) el.tabIndex = 0;
        else el.removeAttribute("tabindex");
        const key = e => {
            if (e.isComposing || e.defaultPrevented || e.target.closest("select,input,textarea,summary")) return;
            if (clickable && ["Enter"," "].includes(e.key)) {
                e.preventDefault();
                if (e.type === "keydown") el.click();
                return;
            }
            if (!events.has(e.type) || e.key === "Tab") return;
            if (e.target.closest("button") && ["Enter"," "].includes(e.key)) return;
            if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "v" && !e.altKey) return;
            if (e.key.length === 1 || ["Backspace","Delete","Enter","Escape"].includes(e.key)) e.preventDefault();
            const mods = +e.ctrlKey + 2*e.shiftKey + 4*e.altKey + 8*e.metaKey;
            send(handle, e.type === "keydown" ? 7 : 8, JSON.stringify([e.key,e.code,mods]));
        };
        el.onkeydown = el.onkeyup = key;
        el.onblur = events.has("blur") ? () => queueMicrotask(() => {
            if (el.isConnected) send(handle,9);
        }) : null;
        el.oncontextmenu = events.has("pointerdown") ? e => {
            const row = e.target.closest("[data-index]");
            if (!row) return;
            e.preventDefault();
            row.click();
            send(handle,16,JSON.stringify([row.dataset.id,Math.round(e.clientX),Math.round(e.clientY)]));
        } : null;
        el.onpaste = events.has("paste") ? e => {
            e.preventDefault();
            const text = e.clipboardData.getData("text/plain");
            if (text.length <= 65536) send(handle,10,text);
        } : null;
        if (events.has("paste")) pasteTarget = handle;
    }

    let pasteTarget;
    function list(el, {handle,props}) {
        const count = Number(props.count);
        const height = Math.max(1,Number(props["item-height"]) || 40);
        el.dataset.selected = props.selected ?? "";
        el.style.setProperty("--row",height+"px");
        el.style.setProperty("--extent",count*height+"px");
        el.setAttribute("role","listbox");
        el.tabIndex = 0;
        const request = () => {
            if (!el.clientHeight || !el.isConnected || !count) return;
            const first = Math.max(0,Math.floor(el.scrollTop/height)-2);
            const last = Math.min(count-1,Math.ceil((el.scrollTop+el.clientHeight)/height)+2);
            const range = JSON.stringify([first,last]);
            if (first <= last && el.dataset.range !== range) {
                el.dataset.range = range;
                send(handle,12,range);
            }
        };
        if (!count) delete el.dataset.range;
        el.onscroll = request;
        el.onclick = event => {
            const row = event.target.closest("[data-index]");
            if (!row) return;
            el.dataset.selected = row.dataset.index;
            markRows(el);
            send(handle,13,row.dataset.index);
            if (event.detail === 2 || event.pointerType === "touch" && props.tap === "open")
                send(handle,14,row.dataset.index);
        };
        el.onkeydown = e => {
            if (!count || !["ArrowDown","ArrowUp","Enter"].includes(e.key)) return;
            e.preventDefault();
            e.stopPropagation();
            if (e.key === "Enter") {
                if (el.dataset.selected) send(handle,14,el.dataset.selected);
                return;
            }
            const i = Math.max(0, Math.min(count-1, Number(el.dataset.selected || -1) + (e.key === "ArrowDown" ? 1 : -1)));
            el.dataset.selected = String(i);
            if (i*height < el.scrollTop) el.scrollTop = i*height;
            else if ((i+1)*height > el.scrollTop + el.clientHeight) el.scrollTop = (i+1)*height - el.clientHeight;
            markRows(el);
            send(handle,13,String(i));
        };
        el.requestRows = request;
        observer.observe(el);
        queueMicrotask(request);
    }
    function markRows(el) {
        for (const row of el.children) row.setAttribute("aria-selected",String(row.dataset.index === el.dataset.selected));
    }

    function scrollView(el, {props,handle}) {
        if (!el.scrollBody) {
            el.scrollBody = document.createElement("div");
            el.append(el.scrollBody);
            el.scrollObserver = new ResizeObserver(() => {
                if (!el.isConnected || !el.reportResize) return;
                const size = JSON.stringify([el.clientWidth,el.clientHeight,el.scrollWidth,el.scrollHeight]);
                if (size !== el.reportedSize) {
                    el.reportedSize = size;
                    send(handle,18,size);
                }
            });
            el.scrollObserver.observe(el);
            el.scrollObserver.observe(el.scrollBody);
        }
        const events = String(props.events ?? "scroll,resize").split(",").map(s=>s.trim());
        el.onscroll = events.includes("scroll") ? () => {
            if (el.isConnected) send(handle,17,JSON.stringify([Math.round(el.scrollLeft), Math.round(el.scrollTop)]));
        } : null;
        if (!el.reportResize && events.includes("resize")) {
            el.reportedSize = undefined;
            el.scrollObserver.observe(el);
        }
        el.reportResize = events.includes("resize");
        el.dataset.direction = props.direction || "vertical";
        el.style.overflowX = ["both","horizontal"].includes(props.direction) ? "auto" : "hidden";
        el.style.overflowY = props.direction === "horizontal" ? "hidden" : "auto";
        if (props.scrollbar === "none") el.style.scrollbarWidth = "none";
        const inner = el.scrollBody;
        inner.className = "";
        inner.style.cssText = "";
        for (const token of Array.from(el.classList)) {
            if (/^(flex-(row|col|wrap)|gap-|items-|justify-|p[xybt]?-)/.test(token)) {
                inner.classList.add(token);
                el.classList.remove(token);
            }
        }
        geometry(inner,{});
    }

    function alertDialog(el, {props,handle,alert}) {
        if (!el.firstChild) {
            const label = document.createElement("label");
            const check = document.createElement("input");
            check.type = "checkbox";
            label.append(check,document.createElement("span"));
            el.append(document.createElement("strong"),document.createElement("span"),
                document.createElement("input"),label,document.createElement("footer"));
        }
        const [title,description,field,label,actions] = el.children;
        const check = label.firstChild;
        title.textContent = props.title || "";
        el.setAttribute("aria-label",title.textContent);
        description.textContent = props.text || "";
        description.hidden = !props.text;
        field.hidden = props.field === undefined;
        field.type = props.purpose === "password" ? "password" : "text";
        field.placeholder = props.placeholder || "";
        field.setAttribute("aria-label",field.placeholder || title.textContent);
        if (el.lastField !== props.field) field.value = typeof props.field === "string" ? props.field : "";
        el.lastField = props.field;
        label.hidden = !props.check;
        label.lastChild.textContent = props.check || "";
        if (el.lastCheck !== props.checked) check.checked = [true,"true"].includes(props.checked);
        el.lastCheck = props.checked;
        const danger = new Set(String(props.danger || "").split(/\s+/));
        const byName = new Map();
        const rank = name => danger.has(name) ? 0 : name === alert.primary ? 3 : name === alert.escape ? 2 : 1;
        actions.replaceChildren();
        for (const [key,text] of [...alert.buttons].sort(([a],[b]) => rank(a)-rank(b))) {
            const button = document.createElement("button");
            button.textContent = text;
            button.toggleAttribute("data-primary",key === alert.primary);
            button.toggleAttribute("data-danger",danger.has(key));
            button.onclick = () => send(handle,19,JSON.stringify([key,field.value,check.checked]));
            actions.append(button);
            byName.set(key,button);
        }
        const primary = byName.get(alert.primary);
        field.oninput = () => {
            if (primary) primary.disabled = !!props.required && !field.value.trim();
        };
        field.oninput();
        field.autofocus = !field.hidden;
        if (primary) primary.autofocus = field.hidden;
        else if (field.hidden) { el.tabIndex = -1; el.autofocus = true; }
        el.oncancel = e => { e.preventDefault(); byName.get(alert.escape)?.click(); };
        el.onkeydown = e => {
            if (e.isComposing) return;
            if (e.key === "Enter" || (e.metaKey && e.key === ".")) {
                e.preventDefault();
                if (e.repeat) return;
                if (e.key === ".") byName.get(alert.escape)?.click();
                else (e.target.localName === "button" ? e.target : primary)?.click();
            }
        };
    }

    function update(node) {
        const {id,kind,props,handle,navigation,children} = node;
        let el = elements.get(id);
        const submenu = kind === "menu-item" && children.length;
        const tag = kind === "alert" ? "dialog" : kind === "text-field" && props.multiline ? "textarea" :
            kind === "segmented" && node.needsMenu && root.clientWidth < 600 ? "select" :
            submenu ? "details" : kind === "menu-item" && props.type === "separator" ? "hr" : kind === "app-window" && props.parent ? "dialog" : tags.get(kind) ?? "div";
        if (el?.dataset.kind !== kind || el.localName !== tag) {
            const next = document.createElement(tag);
            next.dataset.kind = kind;
            next.dataset.id = id;
            dispose(el);
            el?.replaceWith(next);
            elements.set(id, next);
            el = next;
            if (props.enter === "opacity-0" && !matchMedia("(prefers-reduced-motion: reduce)").matches) {
                el.animate([{opacity:0},{opacity:1}],{duration:160,easing:"ease-out"});
            }
        }
        el.className = props.class ?? "";
        // Only accept numeric spacing utilities. Never copy arbitrary CSS or HTML.
        el.style.cssText = "";
        if (kind === "scroll-view") scrollView(el,node);
        geometry(el, props);
        el.toggleAttribute("data-dense",el.classList.contains("absolute") && parseFloat(props.width) <= 10);
        el.hidden = Boolean(props.hidden);
        if (kind === "app-window" && !props.parent) {
            el.style.setProperty("--window-width", Math.max(240,Number(props.width) || 480)+"px");
            el.toggleAttribute("data-fixed",!!props.fixed);
        }
        const disabled = "disabled" in props && !["false", "0"].includes(props.disabled);
        if (navigation) {
            if (!el.firstChild) {
                const back = document.createElement("button");
                back.textContent = "‹  Back";
                back.setAttribute("aria-label", "Back");
                el.append(back, document.createElement("div"));
                observer.observe(el);
            }
            if (!layouts.has(el)) {
                layouts.set(el, navigationLayout(el, () => send(handle, 5), decide));
            }
        } else if (kind === "view") {
            viewInput(el,node);
        } else if (kind === "select" || kind === "segmented" || kind === "radio-group") {
            choices(el,node,disabled);
        } else if (kind === "stepper") {
            stepper(el,node,disabled);
        } else if (kind === "progress-bar") {
            progress(el,node);
        } else if (kind === "list-view") {
            list(el,node);
        } else if (kind === "list-item") {
            el.dataset.index = props.index;
            el.style.top = "calc(var(--row) * " + Number(props.index) + ")";
            el.setAttribute("role","option");
        } else if (tag === "hr") {
            return;
        } else if (tag === "details") {
            if (!el.firstChild) el.append(document.createElement("summary"), document.createElement("div"));
            el.firstChild.textContent = props.label ?? "Menu";
            if (props.window) el.dataset.window = props.window;
            el.onkeydown = e => {
                if (e.key === "Escape") { el.open = false; el.firstChild.focus(); }
            };
            el.onfocusout = e => {
                if (e.relatedTarget && !el.contains(e.relatedTarget)) el.open = false;
            };
        } else if (kind === "toolbar") {
            el.setAttribute("role", "toolbar");
        } else if (kind === "toolbar-space" && props.flexible) {
            el.style.flex = "1";
        } else if (kind === "checkbox" || kind === "switch") {
            if (!el.firstChild) {
                const input = document.createElement("input");
                input.type = "checkbox";
                el.append(input, document.createTextNode(""));
            }
            const input = el.firstChild;
            if (kind === "switch") input.setAttribute("role","switch");
            const checked = props.checked ?? el.localChoice ?? props["default-checked"];
            input.checked = checked === true || checked === "true";
            input.indeterminate = props.checked === "mixed";
            input.disabled = disabled;
            input.onchange = () => {
                const next = input.checked;
                if (props.checked === undefined) el.localChoice = next;
                else {
                    input.checked = checked === true || checked === "true";
                    input.indeterminate = checked === "mixed";
                }
                send(handle,3,String(next));
            };
            el.lastChild.nodeValue = props.label ?? "";
        } else if (kind === "text-field" || kind === "slider") {
            const slider = kind === "slider";
            if (!props.multiline) el.type = slider ? "range" : "text";
            el.disabled = disabled;
            el.setAttribute("aria-label", props.label ?? props.placeholder ?? id);
            el.placeholder = props.placeholder ?? "";
            if (slider) {
                el.min = props.min ?? 0;
                el.max = props.max ?? 100;
                el.step = props.step ?? 1;
            }
            if (props.value !== undefined && el.value !== props.value) el.value = props.value;
            el.oninput = () => send(handle, 2, el.value);
            el.onchange = () => send(handle, 3, el.value);
            el.onkeydown = e => {
                if (!slider && !props.multiline && e.key === "Enter" && !e.isComposing) {
                    e.preventDefault();
                    send(handle, 4, el.value);
                }
            };
        } else if (kind === "button" || kind === "menu-item") {
            if (props.type === "checkbox" || props.type === "radio") {
                el.setAttribute("aria-checked",String(Boolean(props.checked)));
            }
            if (props.shortcut) el.title = props.shortcut;
            el.type = "button";
            el.disabled = disabled;
            el.toggleAttribute("data-primary", Boolean(props.primary));
            el.textContent = props.label ?? "";
            el.onclick = () => {
                const menu = el.closest('[data-kind="menu"]');
                if (menu) { menu.open = false; menu.firstChild.focus(); }
                send(handle, 0);
            };
            if ("selected" in props || el.hasAttribute("aria-pressed")) {
                el.setAttribute("aria-pressed", String("selected" in props));
            }
        } else if (kind === "text") {
            el.textContent = props.content ?? "";
            const size = Number(props["font-size"]);
            if (Number.isFinite(size)) el.style.fontSize = Math.min(512, Math.max(1, size)) + "px";
        } else if (kind === "alert") {
            alertDialog(el,node);
        } else if (kind === "app-window") {
            el.setAttribute("aria-label", props.title ?? "");
            if (tag === "dialog") {
                el.oncancel = event => {
                    event.preventDefault();
                    send(handle, 1);
                };
            }
        }
    }

    function toolbarSettings(bar) {
        const dialog = document.createElement("dialog");
        dialog.setAttribute("aria-label","Customize toolbar");
        const title = document.createElement("h3");
        title.textContent = "Customize toolbar";
        dialog.append(title);
        for (const button of bar.querySelectorAll(":scope > button")) {
            const checkbox = document.createElement("input");
            checkbox.type = "checkbox";
            checkbox.checked = !button.hidden;
            checkbox.onchange = () => {
                button.hidden = !checkbox.checked;
                toolbarOverrides.set(button.dataset.id,button.hidden);
                if (root.dataset.storage) {
                    try { localStorage.setItem(root.dataset.storage+".toolbar",JSON.stringify([...toolbarOverrides])); } catch {}
                }
            };
            const label = document.createElement("label");
            label.append(checkbox,button.textContent);
            dialog.append(label);
        }
        const done = document.createElement("button");
        done.textContent = "Done";
        done.onclick = () => dialog.close();
        dialog.onclose = () => dialog.remove();
        dialog.append(done);
        root.append(dialog);
        dialog.showModal();
    }
    let toolbarOverrides = new Map();
    if (root.dataset.storage) {
        try { toolbarOverrides = new Map(JSON.parse(localStorage.getItem(root.dataset.storage+".toolbar"))); } catch {}
    }

    const lastSize = new WeakMap();
    const resize = new ResizeObserver(entries => {
        for (const {target:el} of entries) {
            const {clientWidth:w,clientHeight:h} = el;
            const compact = root.clientWidth < 600;
            const size = JSON.stringify([w,h,compact]);
            if (el.isConnected && w && h && size !== lastSize.get(el)) {
                lastSize.set(el,size);
                el.toggleAttribute("data-compact",compact);
                send(Number(el.dataset.handle),11,size);
            }
        }
    });
    async function copy(text) {
        try { await navigator.clipboard.writeText(text); }
        catch { window.prompt("Copy this text",text); }
    }
    function service({kind,id,props,handle}, el) {
        if (kind === "app-window" && !props.parent && props.fixed) {
            el.dataset.handle = handle;
            if (root.dataset.screen === "web") resize.observe(el);
            if (root.dataset.screen === "desktop") {
                el.style.width = Number(props.width) + "px";
                el.style.height = Number(props.height) + "px";
            }
        }
        if (kind === "state" && root.dataset.storage && id === "settings") {
            try { localStorage.setItem(root.dataset.storage,props.text); } catch {}
        }
        if (kind === "state" && root.dataset.storage && id === "draft") {
            try { sessionStorage.setItem(root.dataset.storage+".draft",props.text); } catch {}
        }
        if (kind === "button" && el.parentElement?.dataset.kind === "toolbar" && toolbarOverrides.has(id))
            el.hidden = toolbarOverrides.get(id);
        if (kind === "popup") {
            el.popover = "auto";
            el.ontoggle = e => { if (e.newState === "closed" && el.isConnected) send(handle,1); };
            el.onclick = () => el.hidePopover();
            el.showPopover();
            el.style.left = Math.max(0, Math.min(Number(props.x),innerWidth-el.offsetWidth))+"px";
            el.style.top = Math.max(0, Math.min(Number(props.y),innerHeight-el.offsetHeight))+"px";
        }
        if (["clipboard","paste-request","share"].includes(kind) && !root.hasAttribute("data-allow-clipboard")) return;
        if (kind === "clipboard" && props.text != null) copy(props.text);
        if (kind === "paste-request" && pasteTarget) {
            queueMicrotask(async () => {
                let text;
                try { text = await navigator.clipboard.readText(); }
                catch { text = window.prompt("Paste text"); }
                send(pasteTarget,10,text && new TextEncoder().encode(text).length <= 65536 ? text : "");
            });
        }
        if (kind === "share") {
            const text = props.text || "";
            const result = navigator.share ? navigator.share({text}) : copy(text);
            result.catch(() => {}).finally(() => send(handle,15));
        }
    }

    function container(id) {
        const el = elements.get(id);
        if (el?.scrollBody) return el.scrollBody;
        return el?.localName === "details" || layouts.has(el) ? el.lastChild : el;
    }

    return ({nodes, removed, focus, customize}) => {
        for (const id of removed) {
            const el = elements.get(id);
            if (el?.dataset.kind === "state" && id === "draft" && root.dataset.storage) {
                try { sessionStorage.removeItem(root.dataset.storage+".draft"); } catch {}
            }
            if (el instanceof HTMLDialogElement && el.open) el.close();
            dispose(el);
            el?.remove();
            elements.delete(id);
        }
        // A batch is unordered. Allocate everything before linking children.
        for (const node of nodes) update(node);
        for (const {id, parent, children} of nodes) {
            const el = elements.get(id);
            if (parent === null && el.parentNode !== root) root.append(el);
            else if (parent !== null && el.parentNode !== container(parent)) el.remove();
            const wanted = new Set(children);
            for (const child of Array.from(container(id).children)) {
                if (!child.dataset.window && child.dataset.id !== undefined && !wanted.has(child.dataset.id)) child.remove();
            }
        }
        for (const {id, children} of nodes) {
            const el = container(id);
            children.forEach((key, i) => {
                const child = elements.get(key);
                if (el.children[i] !== child) el.insertBefore(child, el.children[i] ?? null);
            });
        }
        for (const {id,kind,props} of nodes) {
            const el = elements.get(id);
            if (kind === "scroll-view") {
                for (const [axis,key] of [["x","scrollLeft"],["y","scrollTop"]]) {
                    const offset = props["scroll-"+axis] ?? (el.positioned ? undefined : props["default-scroll-"+axis]);
                    if (offset !== undefined && Number.isFinite(Number(offset))) el[key] = Number(offset);
                }
                el.positioned = true;
            }
            if (kind === "list-view") markRows(el);
            if (kind === "list-item" && el.parentElement) markRows(el.parentElement);
            if (kind === "menu" && props.window) {
                const toolbar = elements.get(props.window)?.querySelector('[data-kind=toolbar]');
                if (toolbar) toolbar.append(el);
            }
            if (props.autofocus && document.activeElement === document.body) el.focus({preventScroll:true});
        }
        for (const node of nodes) service(node,elements.get(node.id));
        if (removed.length && root.dataset.storage && !root.querySelector("section")) {
            const reopen = document.createElement("button");
            reopen.textContent = "Reopen application";
            reopen.onclick = () => location.reload();
            root.replaceChildren(reopen);
        }
        if (customize && elements.has(customize)) toolbarSettings(elements.get(customize));
        if (focus) elements.get(focus)?.focus({preventScroll:true});
        const configs = new Map(nodes.filter(n => n.navigation).map(n => [elements.get(n.id), n.navigation]));
        for (const [el, layout] of layouts) layout(configs.get(el));
        // Mount all the content before letting the browser choose initial focus.
        for (const {id, props} of nodes) {
            const el = elements.get(id);
            if (el instanceof HTMLDialogElement && !el.open) {
                if (el.dataset.kind === "alert" || "sheet" in props || "modal" in props) el.showModal();
                else el.show();
            }
        }
    };
}

// One history entry represents the final public destinations of a whole batch.
// The primary path and query keys depend only on declared names.
function routeHistory(send, pathMode = false, reinstate = () => false) {
    // A new WASM instance has its own entry IDs. Never reuse a token after reload.
    const epoch = performance.timeOrigin + ":" + performance.now();
    let checkpoint;
    const views = new Map();
    const owned = new Set();
    let restoring = false;
    let ready = false;

    function read() {
        const raw = pathMode ? location.pathname + location.search : location.hash.slice(1);
        const [path, ...query] = raw.split("?");
        let primary;
        try { primary = decodeURIComponent(path); } catch { primary = "/"; }
        return {primary, params:new URLSearchParams(query.join("?"))};
    }

    function address() {
        const {primary, params} = read();
        let path = primary || "/";
        for (const key of owned) params.delete(key);
        const sorted = [...views.values()].sort((a,b) => a.name < b.name ? -1 : 1);
        for (const {name, route} of sorted) {
            if (name === "primary") path = route;
            else if (route !== "/") params.set(name, route);
        }
        const query = params.toString();
        const encoded = path.split("/").map(encodeURIComponent).join("/");
        const target = (encoded.startsWith("/") ? encoded : "/" + encoded) + (query ? "?" + query : "");
        // An absolute origin keeps a route beginning with // on this host.
        return pathMode ? location.origin + target + location.hash : "#" + target;
    }

    const stack = () => Array.isArray(history.state?.byoRoutes) ? history.state.byoRoutes : [];
    function state(entries) {
        return {byoRoutes:entries, byoEpoch:epoch, byoCheckpoint:checkpoint};
    }
    function replace(url, entries) {
        history.replaceState({...history.state, ...state(entries)}, "", url);
    }
    function restore(initial = false) {
        if (!views.size) return;
        const {primary, params} = read();
        restoring = true;
        try {
            for (const id of [...views.keys()]) {
                const view = views.get(id);
                if (!view) continue;
                const fallback = initial && !primary ? view.route : "/";
                const route = view.name === "primary" ? primary || fallback : params.get(view.name) ?? fallback;
                if (view.route !== route) send(view.handle, 6, route);
            }
        } finally { restoring = false; }
        const url = address();
        const valid = stack().at(-1) === url && new URL(url, location.href).href === location.href;
        const saved = history.state;
        if (valid && saved.byoEpoch === epoch && saved.byoCheckpoint && reinstate(saved.byoCheckpoint)) {
            checkpoint = saved.byoCheckpoint;
        } else {
            replace(url, valid ? stack() : [url]);
        }
    }
    return {
        start() {
            ready = true;
            restore(true);
            window.addEventListener("popstate", () => restore());
        },
        commit({nodes, removed, checkpoint:token}, back) {
            if (token) checkpoint = token;
            const operations = new Set();
            for (const id of removed) {
                if (views.delete(id)) operations.add("replace");
            }
            for (const {id, navigation, handle, props, operation} of nodes) {
                if (!navigation || typeof props.route !== "string") {
                    if (views.delete(id)) operations.add("replace");
                    continue;
                }
                const {name, route} = props;
                if (name !== "primary") owned.add(name);
                const previous = views.get(id);
                views.set(id, {name, route, handle});
                if (operation || previous?.route !== route) operations.add(operation ?? "navigate");
            }
            if (!ready || restoring || !operations.size) return;
            const url = address();
            const entries = stack();
            const push = operations.has("push");
            if (operations.has("reset")) return replace(url, [url]);
            if (!push && operations.size === 1 && operations.has("replace")) {
                return replace(url, [...entries.slice(0,-1), url]);
            }
            const pop = back || operations.has("pop") || operations.has("pop-to");
            if (!push && !pop && entries.at(-1) === url) return;
            // Never unwind another navigator to reach an earlier destination.
            const index = entries.slice(0,-1).lastIndexOf(url);
            if (!push && index >= 0) history.go(index + 1 - entries.length);
            else if (!push && pop) replace(url, [...entries.slice(0,-1), url]);
            else history.pushState(state([...entries.slice(-49), url]), "", url);
        },
    };
}

async function mount(root, wasm) {
    const decoder = new TextDecoder();
    const encoder = new TextEncoder();
    let back = false;
    function send(handle, code, value) {
        if (value !== undefined) {
            const bytes = encoder.encode(value);
            const offset = instance.exports.input_buffer(bytes.length);
            new Uint8Array(instance.exports.memory.buffer, offset, bytes.length).set(bytes);
        }
        back = code === 5;
        try { instance.exports.control(handle, code); }
        finally { back = false; }
    }
    const routes = routeHistory(send, root.dataset.routing === "path" && location.protocol !== "file:",
        token => instance.exports.restore_checkpoint(token));
    if (root.dataset.theme) applyTheme(root);
    const services = browserServices(root, send);
    const apply = renderer(root, send, (...args) => instance.exports.back_drag(...args));
    const {instance} = await WebAssembly.instantiate(wasm, {
        byo: {
            commit(ptr, size) {
                const bytes = new Uint8Array(instance.exports.memory.buffer, ptr, size);
                const batch = JSON.parse(decoder.decode(bytes));
                if (batch.error) throw new Error(batch.error);
                apply(batch);
                routes.commit(batch, back);
                services(batch);
            },
        },
    });
    if (instance.exports.initialize) {
        let saved = "", draft = "";
        try { draft = sessionStorage.getItem(root.dataset.storage+".draft") || ""; } catch {}
        try { saved = localStorage.getItem(root.dataset.storage) || ""; } catch {}
        const bytes = encoder.encode(navigator.language + "\n" + draft + "\n" + saved);
        const offset = instance.exports.input_buffer(bytes.length);
        new Uint8Array(instance.exports.memory.buffer, offset, bytes.length).set(bytes);
        instance.exports.initialize();
    }
    instance.exports.main(0, 0);
    routes.start();
}
