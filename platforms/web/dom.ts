async function copyText(text: string) {
    try { await navigator.clipboard.writeText(text); }
    catch { window.prompt("Copy this text",text); }
}

// One mount owns its children. Protocol IDs are local keys, never selectors.
function renderer(root: HTMLElement, send: Send, decide: Decide, preview: ReturnType<typeof browserServices>["preview"], icon: IconService, graphics = kittyGraphics()) {
    const elements = new Map<string,HostElement>();
    const compact = compactNavigation(root,elements,icon,bar => toolbars.fit(bar));
    const toolbars = toolbarManager(root,icon,elements);
    const corners = cornerLayout(root);
    const safe = safeLayout(root);
    watchScheme(root);
    function element(id: string) {
        const el = elements.get(id);
        if (!el) throw new Error("Missing render node " + id);
        return el;
    }
    const layouts = new Map<HostElement,ReturnType<typeof navigationLayout>>();
    // A window can have a phone-only sidebar toolbar and a detail toolbar.
    // Re-evaluate after navigation, even if the menu itself was not patched.
    const windowMenus = new Set<HTMLElement>();
    function placeMenus() {
        for (const menu of windowMenus) {
            const frame = elements.get(menu.dataset.window!);
            if (!frame) continue;
            const bars = frame.querySelectorAll<HTMLElement>('[data-kind=toolbar]');
            const bar = [...bars].find(el => !el.closest("[inert]") && el.getClientRects().length);
            const target = bar ?? frame;
            if (menu.parentElement !== target) target.append(menu);
        }
    }
    function dispose(el?: HostElement) {
        if (!el) return;
        windowMenus.delete(el);
        toolbars.remove(el);
        safe.remove(el);
        corners.remove(el);
        el.rich?.destroy();
        el?.preview?.dispose();
        el?.popupListeners?.abort();
        el?.scrollObserver?.disconnect();
        layouts.get(el)?.dispose();
        layouts.delete(el);
        if (el) { observer.unobserve(el); resize.unobserve(el); }
    }
    const observer = new ResizeObserver(entries => {
        for (const {target} of entries) {
            const el = target as HostElement;
            layouts.get(el)?.(); el.requestRows?.(); el.reportViewSize?.();
        }
        compact.headings();
        placeMenus();
    });
    const tags = new Map([
        ["select", "select"], ["app-window", "section"], ["text", "span"], ["button", "button"],
        ["menu", "details"], ["menu-item", "button"], ["toolbar", "div"],
        ["text-field", "input"], ["slider", "input"], ["checkbox", "label"], ["switch","label"],
        ["view", "div"], ["layer", "div"],
    ]);

    // Keep geometry numeric. In particular, reject arbitrary style declarations.
    function geometry(el: HostElement, props: Props) {
        for (const key of ["left", "top", "width", "height"] as const) {
            const value = props[key];
            if (typeof value === "string" && /^-?\d+(?:\.\d+)?(?:px|%)$/.test(value))
                el.style[key] = value;
            else if (root.hasAttribute("data-app") && el.dataset.kind !== "app-window" && typeof value === "string" && /^-?\d+(?:\.\d+)?$/.test(value))
                el.style[key] = value+"px";
        }
        if (props["pointer-events"] === "none") el.style.pointerEvents = "none";
        compositorPaint(el.style,props);
        for (const key of ["variant","tone","size","pressed","raised"]) {
            if (props[key] === undefined) delete el.dataset[key];
            else el.dataset[key] = String(props[key]);
        }
        if (props.transition && !matchMedia("(prefers-reduced-motion: reduce)").matches) {
            const parts = props.transition.split(",").map(s => s.trim());
            if (parts.every(s => /^(left|top|width|height|opacity) \d{1,4}ms ease(?:-in-out|-out|-in)?$/.test(s)))
                el.style.transition = parts.join(",");
        }
    }

    // What a screen reader says: the name of the row that a control is in, if it has none. Never its ID.
    function named(el: HTMLElement, ...names: Prop[]) {
        const own = names.find(name => typeof name === "string" && name);
        if (own) el.setAttribute("aria-label",String(own));
        else el.removeAttribute("aria-label");
        el.toggleAttribute("data-unnamed",!own);
    }
    function nameAfterRows(changed: HTMLElement[]) {
        for (const el of changed) {
            for (const part of [el,...el.querySelectorAll<HTMLElement>("[data-unnamed]")]) {
                if (!part.hasAttribute("data-unnamed")) continue;
                const label = part.closest('[data-kind="form-row"]')?.getAttribute("aria-label");
                if (label) part.setAttribute("aria-label",label);
            }
        }
    }

    let groups = 0;
    function choices(el: HostElement, node: RenderNode, disabled: boolean) {
        const {props,handle,kind} = node;
        const select = el instanceof HTMLSelectElement;
        const radio = kind === "radio-group";
        const options = node.options || [];
        const value = props.value ?? (typeof el.localChoice === "string" ? el.localChoice : undefined) ?? props["default-value"] ??
            (["segmented","tabs"].includes(kind) ? options[0]?.[0] : "");
        const choose = (next: string) => {
            if (props.value === undefined) el.localChoice = next;
            choices(el,node,disabled);
            send(handle,3,next);
        };
        named(el,props["aria-label"],props.label);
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
            el.setAttribute("role",kind === "tabs" ? "tablist" : "group");
            for (const option of el.querySelectorAll("button")) {
                option.disabled = disabled;
                if (kind === "tabs") option.setAttribute("role","tab");
                option.setAttribute(kind === "tabs" ? "aria-selected" : "aria-pressed", String(option.value === value));
                option.onclick = () => choose(option.value);
            }
            if (kind === "tabs") {
                groupKeys(el,"button");
                const parent = el.parentElement as HostElement;
                parent.showPage = () => {
                    for (const panel of hostChildren(parent.body!)) {
                        panel.setAttribute("role","tabpanel");
                        panel.hidden = panel.dataset.id !== "/slot/"+node.id+"/"+value;
                    }
                };
                parent.showPage();
            }
        }
    }

    function stepper(el: HostElement, node: RenderNode, disabled: boolean) {
        const {props,handle} = node;
        const name = props["aria-label"] || props.label || "Value";
        if (!el.firstChild) {
            const minus = document.createElement("button");
            const plus = document.createElement("button");
            minus.append(icon("sf:minus"));
            plus.append(icon("sf:plus"));
            el.append(minus,document.createElement("output"),plus);
        }
        const [minus, output, plus] = Array.from(el.children) as [HTMLButtonElement, HTMLOutputElement, HTMLButtonElement];
        const min = Number(props.min ?? -Number.MAX_VALUE);
        const max = Math.max(min, Number(props.max ?? Number.MAX_VALUE));
        const value = Number(props.value ?? el.localChoice ?? props["default-value"] ?? props.min ?? 0);
        const increment = Number(props.step) > 0 ? Number(props.step) : 1;
        output.textContent = value + (props.unit || "");
        output.hidden = !!props.plain;
        for (const [button, direction] of [[minus,-1],[plus,1]] as const) {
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

    function progress(el: HostElement, {props}: RenderNode) {
        if (!el.firstChild) el.append(document.createElement("span"),document.createElement("progress"),document.createElement("span"));
        const [label,bar,detail] = Array.from(el.children) as [HTMLElement, HTMLProgressElement, HTMLElement];
        label.textContent = props.label || "";
        detail.textContent = props.detail || "";
        bar.max = Number(props.max) || 1;
        if (props.value === undefined) bar.removeAttribute("value");
        else bar.value = Number(props.value);
        named(bar,props["aria-label"],props.label);
        bar.dataset.state = props.state || "";
    }

    function viewInput(el: HostElement, {handle,props}: RenderNode) {
        const events = new Set((props.events || "").split(",").map(s=>s.trim().split(/\s+/)[0]));
        if (events.has("resize")) {
            el.reportViewSize = () => {
                const dimensions: ViewSize = [el.clientWidth,el.clientHeight,el.scrollWidth,el.scrollHeight];
                const size = dimensions.join(",");
                if (el.isConnected && el.lastSize !== size) {
                    el.lastSize = size;
                    send(handle,18,dimensions);
                }
            };
            observer.observe(el);
        } else if (el.reportViewSize) {
            observer.unobserve(el);
            delete el.reportViewSize;
            delete el.lastSize;
        }
        const clickable = events.has("click") || (events.has("pointerdown") && props.cursor === "pointer");
        const pointer = (e:MouseEvent) => {
            const clicked = (e.target as Element).closest('[role="button"]');
            if (clicked && clicked !== el) return;
            if (!events.has(e.type) || e.defaultPrevented || (e.target as Element).closest("button:not([data-kind=view]),input,select,textarea,[contenteditable]")) return;
            if (e instanceof PointerEvent && e.type==="pointerdown" && events.has("pointermove")) el.setPointerCapture(e.pointerId);
            const rect=el.getBoundingClientRect();
            const mods = +e.ctrlKey + 2*Number(e.shiftKey) + 4*Number(e.altKey) + 8*Number(e.metaKey);
            send(handle,26,[e.type,Math.round(e.clientX-rect.left),Math.round(e.clientY-rect.top),
                Math.round(e.clientX),Math.round(e.clientY),e.button,mods]);
            e.stopPropagation();
        };
        const direct = root.hasAttribute("data-app") && [...events].some(name=>name.startsWith("pointer") || name==="dblclick");
        el.onpointerdown = el.onpointermove = el.onpointerup = el.onpointercancel = el.onpointerleave = el.ondblclick = direct ? pointer : null;
        if (direct && events.has("pointermove")) el.style.touchAction = "none";
        el.onclick = clickable ? e => {
            if (direct && e.detail && !events.has("click")) return;
            // A click with the keyboard has no place.
            if (e.detail && events.has("click") && root.hasAttribute("data-app")) return pointer(e);
            e.stopPropagation();
            send(handle,0);
        } : null;
        if (props["aria-label"]) el.setAttribute("aria-label",String(props["aria-label"]));
        else el.removeAttribute("aria-label");
        if (clickable) el.setAttribute("role","button");
        else el.removeAttribute("role");
        if (clickable || props.focusable) el.tabIndex = 0;
        else el.removeAttribute("tabindex");
        const key = (e: KeyboardEvent) => {
            if (e.isComposing || e.defaultPrevented || (e.target as Element).closest("select,input,textarea,summary,[contenteditable]")) return;
            if (clickable && ["Enter"," "].includes(e.key)) {
                e.preventDefault();
                if (e.type === "keydown") el.click();
                return;
            }
            if (!events.has(e.type) || e.key === "Tab") return;
            if ((e.target as Element).closest("button") && ["Enter"," "].includes(e.key)) return;
            if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "v" && !e.altKey) return;
            if (e.key.length === 1 || ["Backspace","Delete","Enter","Escape"].includes(e.key)) e.preventDefault();
            if (events.has("textinput") && e.key.length === 1 && !(e.ctrlKey || e.altKey || e.metaKey)) {
                if (e.type === "keydown") send(handle,2,e.key);
                return;
            }
            const mods = +e.ctrlKey + 2*Number(e.shiftKey) + 4*Number(e.altKey) + 8*Number(e.metaKey);
            send(handle, e.type === "keydown" ? 7 : 8, [e.key,e.code,mods]);
        };
        el.onkeydown = el.onkeyup = key;
        el.onblur = events.has("blur") ? () => queueMicrotask(() => {
            if (el.isConnected) send(handle,9);
        }) : null;
        el.oncontextmenu = events.has("pointerdown") ? e => {
            const row = (e.target as Element).closest<HostElement>("[data-index]");
            if (!row?.dataset.id) return;
            e.preventDefault();
            row.click();
            send(handle,16,[row.dataset.id,Math.round(e.clientX),Math.round(e.clientY)]);
        } : null;
        el.onpaste = events.has("paste") ? e => {
            e.preventDefault();
            const text = e.clipboardData?.getData("text/plain") ?? "";
            if (text.length <= 65536) send(handle,10,text);
        } : null;
        if (events.has("paste")) pasteTarget = handle;
    }

    let pasteTarget: Handle = null;
    function label<K extends keyof HTMLElementTagNameMap>(tag: K, text?: string) {
        const el = document.createElement(tag);
        el.textContent = text ?? "";
        return el;
    }

    function shareBar(el: HostElement, {props,options,handle}: Pick<RenderNode,"props"|"options"|"handle">, disabled: boolean) {
        const colors = new Map([["blue","#0ea5e9"],["orange","#f59e0b"],["purple","#8b5cf6"],
            ["green","#10b981"],["pink","#f472b6"],["yellow","#fde047"],["teal","#5eead4"],
            ["red","#ef4444"],["gray","#888"],["accent","var(--accent,Highlight)"]]);
        const parts = (options ?? []).map(([key,text],i) => {
            const [amount,color,...name] = text.split(" ");
            const paint = colors.get(color) ?? Array.from(colors.values())[i%8];
            return {key,paint,amount:Number(amount),name:name.join(" ") || key};
        }).filter(p => Number.isFinite(p.amount) && p.amount > 0);
        const total = Math.max(Number(props.total) || 0,parts.reduce((n,p) => n+p.amount,0));
        const track = document.createElement("div");
        const legend = document.createElement("div");
        track.className = "share-track";
        legend.className = "share-legend";
        const selectable = flag(props.selectable);
        const selected = props.value ?? el.localChoice ?? "";
        const focused = document.activeElement;
        const restore = focused instanceof HTMLButtonElement && el.contains(focused) ? focused.value : null;
        const part = (p: typeof parts[number],inLegend: boolean) => {
            const piece = label(selectable ? "button" : "span",inLegend ? p.name : "");
            piece.title = p.name+" ("+p.amount+")";
            piece.setAttribute("aria-label",piece.title);
            piece.style.setProperty("--part",p.paint);
            if (!inLegend) piece.style.width = (100*p.amount/total)+"%";
            if (piece instanceof HTMLButtonElement) {
                piece.disabled = disabled;
                piece.value = p.key;
                piece.setAttribute("aria-pressed",String(p.key === selected));
                piece.onclick = () => {
                    const next = selected === p.key ? "" : p.key;
                    if (props.value === undefined) {
                        el.localChoice = next;
                        shareBar(el,{props,options,handle},disabled);
                    }
                    send(handle,3,next);
                };
                if (selected && selected !== p.key) piece.style.opacity = ".5";
            }
            return piece;
        };
        for (const p of parts) {
            track.append(part(p,false));
            if (flag(props.legend)) legend.append(part(p,true));
        }
        el.replaceChildren(label("strong",props.label),label("small",props.detail),track,legend);
        if (restore != null) Array.from((focused?.textContent ? legend : track).querySelectorAll("button"))
            .find(b => b.value === restore)?.focus({preventScroll:true});
    }

    function sourceItem(el: HostElement, {props,handle}: RenderNode, disabled: boolean) {
        el.dataset.index = props.index;
        el.heading = flag(props.heading);
        el.unavailable = disabled || flag(props.hidden);
        el.itemHidden = props.hidden;
        el.style.paddingInlineStart = (8 + Math.max(0, Number(props.level) || 0)*16)+"px";
        el.setAttribute("role",el.heading ? "presentation" : "option");
        el.setAttribute("aria-disabled",String(disabled));
        const title = label("span",props.label);
        if (props.detail) title.append(label("small",props.detail));
        if (!el.body) el.body = document.createElement("div");
        el.replaceChildren(title,el.body);
        if (props.icon) el.prepend(icon(props.icon,props));
        if (el.heading) el.removeAttribute("aria-selected");
        if (el.heading && flag(props.collapsible)) {
            if (el.lastCollapsed !== props.collapsed || el.collapsed === undefined)
                el.collapsed = flag(props.collapsed);
            el.lastCollapsed = props.collapsed;
            const toggle = label("button",props.label);
            toggle.disabled = disabled;
            toggle.prepend(icon("sf:chevron.right"));
            const sync = () => toggle.setAttribute("aria-expanded",String(!el.collapsed));
            sync();
            toggle.onclick = () => {
                el.collapsed = !el.collapsed;
                sync();
                if (el.parentElement) markRows(el.parentElement);
                send(handle,3,String(el.collapsed));
            };
            title.replaceWith(toggle);
        } else el.collapsed = false;
        if (props.badge != null || props.count != null) el.append(label("small",props.badge ?? props.count));
        if (props.action || props["action-icon"]) {
            const action = label("button",props.action);
            if (props["action-icon"]) {
                action.prepend(icon(props["action-icon"],props));
                if (!props.action) action.setAttribute("aria-label",props.tooltip || props["action-icon"]);
            }
            action.disabled = disabled;
            action.onclick = () => send(handle,0);
            el.append(action);
        }
    }

    // LISTS.md encodes cells by slot name. The order of the slots may
    // differ from the columns, and an empty cell may be absent entirely.
    function table(el: HostElement, props: Props, handle: Handle) {
        const columns = String(props.columns || "").split("\n").filter(line => line.trim()).map(line => {
            const split = line.indexOf("=");
            const name = split < 0 ? line : line.slice(0,split);
            const rest = line.slice(split+1);
            const right = rest.endsWith(" right");
            const title = right ? rest.slice(0,-6) : rest;
            const size = / (\d+(?:\.\d+)?)$/.exec(title);
            return {name,right,title:size ? title.slice(0,size.index) : title,
                width:size ? Math.max(40,Number(size[1])) : 120};
        });
        el.tableColumns = columns;
        el.toggleAttribute("data-table",!!columns.length);
        if (!columns.length) {
            el.tableHeader?.remove();
            el.removeAttribute("data-folded");
            return columns;
        }
        const header = el.tableHeader ??= document.createElement("header");
        header.replaceChildren(...columns.map(column => {
            const sorted = column.name === props.sort;
            const cell = label(props.sort === undefined ? "span" : "button",
                column.title + (sorted ? flag(props.descending) ? " ↓" : " ↑" : ""));
            // The app sorts, and says so with other props. Another column begins with what is smallest.
            if (cell instanceof HTMLButtonElement) {
                cell.type = "button";
                if (sorted) cell.setAttribute("aria-description",flag(props.descending) ? "Descending" : "Ascending");
                cell.onclick = () => send(handle,30,[column.name,sorted && !flag(props.descending)]);
            }
            cell.toggleAttribute("data-right",column.right);
            return cell;
        }));
        el.append(header);
        // The first track yields space to the remaining fixed widths.
        // The last takes any surplus, even when the first requests 4000px.
        const others = columns.slice(1).reduce((sum,c) => sum+c.width,0);
        const tracks = columns.map(({width},i) => i === columns.length-1 ? "minmax(40px,1fr)" :
            i === 0 ? `clamp(100px,100% - ${others}px,${width}px)` : width+"px");
        el.style.setProperty("--tracks",tracks.join(" "));
        el.style.setProperty("--table-min",(columns.length > 1 ? 100+others : 40)+"px");
        return columns;
    }

    function list(el: HostElement, {kind,handle,props}: RenderNode, disabled: boolean) {
        const source = kind === "source-list", grid = kind === "grid-view";
        const count = Number(props.count);
        const fields = kind === "list-view" ? table(el,props,handle) : [];
        // Keep the name, type and value together across phone widths.
        const typed = fields.length === 3 && fields[0].name === "name" && fields[1].name === "kind";
        el.toggleAttribute("data-typed",typed);
        const fullWidth = fields.reduce((sum,c) => sum+c.width,0);
        const itemHeight = Math.max(1,Number(props["item-height"]) || (grid ? 112 : 28));
        let height = itemHeight, headerHeight = 0;
        const width = Math.max(1,Number(props["item-width"]) || 112);
        if (el.lastSelected !== props.selected || el.dataset.selected === undefined) {
            el.lastSelected = props.selected;
            el.dataset.selected = props.selected ?? "";
        }
        el.style.setProperty("--row",height+"px");
        el.setAttribute("role","listbox");
        el.tabIndex = disabled ? -1 : 0;
        el.inert = disabled;
        const request = () => {
            if (!el.isConnected || el.requestRows !== request) return;
            if (fields.length) {
                const folded = fields.length > 1 && root.clientWidth < 600 && (typed || el.clientWidth < fullWidth);
                el.toggleAttribute("data-folded",folded);
                // Distribute the remaining space over whole phone rows so the
                // footer doesn't split a title from its value at either end.
                const minimum = Math.max(60,itemHeight);
                const rows = Math.floor(el.clientHeight/minimum);
                height = !folded ? itemHeight : rows >= 4 ? el.clientHeight/rows : minimum;
                headerHeight = folded ? 0 : 30;
                el.style.setProperty("--row",height+"px");
                el.style.setProperty("--header-height",headerHeight+"px");
            }
            el.columns = grid ? Math.max(1,Math.floor(el.clientWidth/width)) : 1;
            if (!source) el.style.setProperty("--extent",Math.ceil(count/el.columns)*height+"px");
            if (el.layoutColumns !== el.columns) {
                el.layoutColumns = el.columns;
                markRows(el);
            }
            if (disabled || !count || (!source && !el.clientHeight)) return;
            // One and a half screenfuls more on both sides, and again once half of that is used up
            const seen = [Math.floor(el.scrollTop/height),Math.ceil((el.scrollTop+el.clientHeight-headerHeight)/height)];
            const rows = Math.max(1,seen[1]-seen[0]), columns = el.columns;
            const around = (much: number) => source ? [0,count-1] : [Math.max(0,seen[0]-Math.ceil(rows*much))*columns,
                Math.min(count-1,(seen[1]+Math.ceil(rows*much))*columns-1)];
            const [first,last] = around(1.5), [from,to] = around(.75);
            const old: number[] = JSON.parse(el.dataset.range ?? "[]");
            const enough = old[2] === count && old[3] === columns && old[0] <= from && old[1] >= to;
            if (first <= last && !enough) {
                el.dataset.range = JSON.stringify([first,last,count,columns]);
                send(handle,12,[first,last]);
            }
        };
        if (!count) delete el.dataset.range;
        el.onscroll = source ? null : request;
        const many = props.selection === "multiple" && !source;
        const select = (index: string, how: "only"|"toggle"|"extend"|"all" = "only") => {
            if (props.selection === "none") return;
            el.setAttribute("aria-multiselectable",String(many));
            const at = Number(index);
            const chosen = many && how !== "only" ? parseRanges(el.dataset.selected ?? "",count) : [];
            if (many && how === "all") el.dataset.selected = count ? "0-"+(count-1) : "";
            else if (many && how === "toggle") {
                const others = chosen.flatMap(([a,b]) => at < a || at > b ? [[a,b]] : [[a,at-1],[at+1,b]].filter(([c,d]) => c <= d));
                el.dataset.selected = writeRanges(others.length === chosen.length && !chosen.some(([a,b]) => at >= a && at <= b)
                    ? [...others,[at,at]] : others);
            } else if (many && how === "extend") {
                const start = el.anchor ?? at;
                el.dataset.selected = writeRanges([[Math.min(start,at),Math.max(start,at)]]);
            } else el.dataset.selected = index;
            if (how !== "extend") el.anchor = at;
            el.current = index;
            markRows(el);
            if (source) compact.chosen(el);
            if (many) send(handle,29,[el.dataset.selected,at]);
            else send(handle,13,index);
            if (source) {
                for (const layout of layouts.values()) layout();
                compact.headings();
            }
        };
        if (source) el.selectRow = select;
        el.onclick = event => {
            if ((event.target as Element).closest("button,input,select,textarea,[contenteditable]")) return;
            const row = (event.target as Element).closest<HostElement>("[data-index]");
            if (!row || row.parentElement !== el || row.heading || row.unavailable) return;
            const index = row.dataset.index!;
            select(index,event.shiftKey ? "extend" : event.metaKey || event.ctrlKey ? "toggle" : "only");
            if (event.detail === 2 || event.pointerType === "touch" && props.tap === "open")
                send(handle,14,index);
        };
        el.onkeydown = e => {
            if (e.target !== el) return;
            const columns = el.columns || 1;
            const page = Math.max(1,Math.floor((el.clientHeight-headerHeight)/height)-1)*columns;
            const delta: Record<string,number> = {ArrowDown:columns,ArrowUp:-columns,ArrowLeft:-1,ArrowRight:1,
                PageDown:page,PageUp:-page,Home:-Infinity,End:Infinity};
            if (many && count && (e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "a") {
                e.preventDefault();
                e.stopPropagation();
                return select(el.current ?? "0","all");
            }
            if (!grid && ["ArrowLeft","ArrowRight"].includes(e.key)) return;
            if (!Object.hasOwn(delta,e.key) && e.key !== "Enter") return;
            e.preventDefault();
            e.stopPropagation();
            const selected = el.dataset.selected;
            const rows = source ? hostChildren(el).filter(r => !r.hidden && !r.heading && !r.unavailable) : [];
            const last = parseRanges(selected ?? "",count).at(-1)?.[1];
            const current = source ? rows.findIndex(r => r.dataset.index === selected) :
                many && el.current && last !== undefined ? Number(el.current) : last ?? -1;
            const length = source ? rows.length : count;
            if (!length) return;
            if (e.key === "Enter") {
                if (current >= 0 && current < length) send(handle,14,source ? selected! : String(current));
                return;
            }
            const i = current < 0 ? 0 : Math.max(0,Math.min(length-1,current+delta[e.key]));
            if (source) {
                rows[i].scrollIntoView({block:"nearest"});
                select(rows[i].dataset.index!);
            } else {
                const top = Math.floor(i/columns)*height;
                if (top < el.scrollTop) el.scrollTop = top;
                else if (top+height > el.scrollTop+el.clientHeight-headerHeight) el.scrollTop = top+height+headerHeight-el.clientHeight;
                select(String(i),e.shiftKey ? "extend" : "only");
            }
        };
        el.reveal = value => {
            if (!/^\d+$/.test(value)) return;
            if (source) {
                hostChildren(el).find(row => row.dataset.index === value)?.scrollIntoView({block:"nearest"});
            } else if (Number(value) < count) {
                const columns = grid ? Math.max(1,Math.floor(el.clientWidth/width)) : 1;
                const top = Math.floor(Number(value)/columns)*height;
                if (top < el.scrollTop) el.scrollTop = top;
                else if (top+height > el.scrollTop+el.clientHeight-headerHeight) el.scrollTop = top+height+headerHeight-el.clientHeight;
            }
        };
        el.requestRows = request;
        observer.observe(el);
        queueMicrotask(request);
    }

    // `selected` is a list of ranges such as "0-4 7", or "all".
    function parseRanges(text: string, count: number): number[][] {
        if (text === "all") return count ? [[0,count-1]] : [];
        return text.split(/\s+/).filter(Boolean).map(part => part.split("-").map(Number)).map(([a,b = a]) => [a,b])
            .filter(([a,b]) => Number.isInteger(a) && Number.isInteger(b) && a <= b);
    }
    function writeRanges(ranges: number[][]) {
        const all: number[][] = [];
        for (const [a,b] of ranges.sort((x,y) => x[0]-y[0])) {
            const last = all.at(-1);
            if (last && a <= last[1]+1) last[1] = Math.max(last[1],b);
            else all.push([a,b]);
        }
        return all.map(([a,b]) => a === b ? String(a) : a+"-"+b).join(" ");
    }

    function markRows(el: HostElement) {
        const chosen = parseRanges(el.dataset.selected ?? "",Number.MAX_SAFE_INTEGER);
        let collapsed = false;
        for (const row of hostChildren(el)) {
            if (row.dataset.kind === "source-item") {
                row.hidden = flag(row.itemHidden) || (!row.heading && collapsed);
                if (row.heading) { collapsed = !!row.collapsed; continue; }
            } else if (row.dataset.kind === "list-item") {
                const columns = el.columns || 1;
                const index = Number(row.dataset.index);
                // Classes such as h-full are about the row, not the list.
            row.style.height = "var(--row)";
            row.style.top = "calc(var(--header-height,0px) + var(--row) * "+Math.floor(index/columns)+")";
                row.style.left = (index%columns)*100/columns+"%";
                row.style.width = 100/columns+"%";
                if (el.tableColumns) for (const cell of hostChildren(row)) {
                    const i = el.tableColumns.findIndex(c => c.name === cell.dataset.slot);
                    cell.style.setProperty("--column",i < 0 ? "" : String(i+1));
                    cell.dataset.column = String(i+1);
                    cell.toggleAttribute("data-right",!!el.tableColumns[i]?.right);
                }
            } else if (row === el.tableHeader) {
                continue;
            }
            row.setAttribute("aria-selected",String(chosen.some(([a,b]) => Number(row.dataset.index) >= a && Number(row.dataset.index) <= b)));
        }
    }

    function groupKeys(el: HostElement, selector: string) {
        const buttons = Array.from(el.querySelectorAll<HTMLButtonElement>(selector)).filter(b => !b.disabled && !b.hidden);
        const stop = buttons.find(b => b === document.activeElement) ??
            buttons.find(b => b.getAttribute("aria-selected") === "true") ?? buttons[0];
        for (const b of buttons) b.tabIndex = b === stop ? 0 : -1;
        el.onkeydown = e => {
            const index = buttons.indexOf(e.target as HTMLButtonElement);
            if (index < 0 || !["ArrowLeft","ArrowRight","ArrowUp","ArrowDown"].includes(e.key)) return;
            e.preventDefault();
            e.stopPropagation();
            const step = ["ArrowLeft","ArrowUp"].includes(e.key) ? -1 : 1;
            const next = buttons[(index+step+buttons.length)%buttons.length];
            for (const b of buttons) b.tabIndex = b === next ? 0 : -1;
            next.focus();
            if (next.getAttribute("role") === "tab") next.click();
        };
    }

    function tabs(el: HostElement) {
        const {props,handle} = el.tabNode!;
        const panels = hostChildren(el.body!).filter(p => p.tabNode);
        const order = (props.order ?? "").split(/\s+/);
        const rank = (p: HostElement) => order.includes(p.dataset.id!) ? order.indexOf(p.dataset.id!) : Infinity;
        const pinned = (p: HostElement) => flag(p.tabNode!.props.pinned) ? 0 : 1;
        panels.sort((a,b) => pinned(a)-pinned(b) || rank(a)-rank(b));
        const known = panels.find(p => p.dataset.id === (props.active ?? el.current));
        // The one after a tab that is gone takes its place, or else the one before.
        const active = known ?? panels[Math.min(el.tabPlace ?? 0,panels.length-1)];
        if (!known && el.current !== undefined && active) {
            const {handle} = active.tabNode!;
            queueMicrotask(() => { if (active.isConnected) send(handle,0); });
        }
        el.current = active?.dataset.id;
        el.tabPlace = Math.max(0,panels.indexOf(active));
        el.stepTab = (by, to) => {
            const next = to === undefined ? panels[(panels.indexOf(active)+by+panels.length)%panels.length]
                : typeof to === "number" ? panels[to] : panels.find(p => p.dataset.id === to);
            next?.tabButton?.click();
        };
        el.onkeydown = e => {
            const turn = e.ctrlKey && ["Tab","PageDown","PageUp"].includes(e.key) || e.metaKey && e.shiftKey && "{}[]".includes(e.key);
            const digit = (e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && /^[1-9]$/.test(e.key) ? Number(e.key) : 0;
            if (e.defaultPrevented || (!turn && !digit)) return;
            e.preventDefault();
            e.stopPropagation();
            if (digit) el.stepTab!(0,digit === 9 ? panels.length-1 : digit-1);
            else el.stepTab!(e.key === "PageUp" || e.key === "Tab" && e.shiftKey || "{[".includes(e.key) ? -1 : 1);
        };
        const bar = el.firstElementChild as HTMLElement;
        const vertical = props.orientation === "vertical";
        bar.setAttribute("aria-orientation",vertical ? "vertical" : "horizontal");
        el.toggleAttribute("data-vertical",vertical);
        bar.hidden = props.bar === "never" || (panels.length < 2 && props.bar !== "always");
        const buttons = [];
        for (const panel of panels) {
            const node = panel.tabNode!;
            panel.hidden = panel !== active;
            const title = node.props.label ?? node.id;
            panel.setAttribute("aria-label",title);
            const button = panel.tabButton ??= document.createElement("button");
            // Only the icon of a pinned tab is there, if it has one.
            const small = flag(node.props.pinned) && !!node.props.icon;
            button.textContent = small ? "" : title;
            button.title = small ? title : "";
            if (small) button.setAttribute("aria-label",title);
            else button.removeAttribute("aria-label");
            button.onauxclick = e => {
                if (e.button === 1 && !flag(node.props.fixed) && !flag(node.props.pinned)) send(node.handle,1);
            };
            if (node.props.icon) button.prepend(icon(node.props.icon,node.props));
            button.setAttribute("role","tab");
            button.setAttribute("aria-selected",String(panel === active));
            button.onclick = () => {
                if (props.active === undefined) {
                    el.current = node.id;
                    tabs(el);
                }
                send(node.handle,0);
            };
            buttons.push(button);
            if (!flag(node.props.fixed) && !flag(node.props.pinned)) {
                const close = panel.closeButton ??= label("button");
                const edited = flag(node.props.edited);
                close.replaceChildren(icon(edited ? "sf:circle.fill" : "sf:xmark"));
                close.toggleAttribute("data-edited",edited);
                close.setAttribute("aria-label","Close "+title+(edited ? ", edited" : ""));
                close.onclick = () => send(node.handle,1);
                buttons.push(close);
            }
        }
        if (flag(props.new)) {
            const add = el.addButton ??= label("button");
            if (!add.firstChild) add.append(icon("sf:plus"));
            add.setAttribute("aria-label","New Tab");
            add.onclick = () => send(handle,0);
            buttons.push(add);
        }
        buttons.forEach((button,i) => {
            if (bar.children[i] !== button) bar.insertBefore(button,bar.children[i] ?? null);
        });
        while (bar.children.length > buttons.length) bar.lastChild!.remove();
        groupKeys(bar,"[role=tab]");
    }

    function form(el: HostElement, {kind,props}: RenderNode, disabled: boolean) {
        const group = kind === "form-group";
        if (!el.body) {
            el.body = document.createElement("div");
            el.append(document.createElement("header"),el.body,document.createElement("footer"));
        }
        const title = group ? props.title : props.label;
        el.setAttribute("role","group");
        el.setAttribute("aria-label",title ?? "");
        el.firstElementChild!.textContent = title ?? "";
        if (props.note) el.firstElementChild!.append(label("small",props.note));
        el.lastChild!.textContent = props.footer ?? "";
        el.inert = disabled;
        el.toggleAttribute("data-disabled",disabled);
        el.toggleAttribute("data-stacked",flag(props.stacked) && props.stacked !== "auto");
        el.toggleAttribute("data-plain",flag(props.plain));
    }

    function color(el: HostElement, {props,handle,kind,id}: RenderNode, disabled: boolean) {
        const dialog = kind === "color-dialog";
        if (!el.firstChild) {
            const rgb = document.createElement("input");
            rgb.type = "color";
            const alpha = document.createElement("input");
            alpha.type = "range";
            alpha.max = "255";
            alpha.setAttribute("aria-label","Opacity");
            el.append(rgb,alpha);
            if (dialog) el.append(label("button","Close"));
        }
        const [rgb,alpha,close] = Array.from(el.children) as [HTMLInputElement, HTMLInputElement, HTMLButtonElement];
        if (dialog) {
            el.setAttribute("aria-label",props.title ?? "Colors");
            close.onclick = () => send(handle,1);
            el.oncancel = e => { e.preventDefault(); send(handle,1); };
        }
        rgb.setAttribute("aria-label",props.label ?? props.title ?? id);
        if (!el.initialized || props.value !== el.lastColor) {
            el.initialized = true;
            el.lastColor = props.value;
            const value = /^#[0-9a-f]{6}([0-9a-f]{2})?$/i.test(props.value ?? "") ? props.value! : "#000000";
            rgb.value = value.slice(0,7);
            alpha.value = String(parseInt(value.slice(7) || "ff",16));
        }
        alpha.hidden = !flag(props.alpha);
        const value = () => rgb.value + (alpha.hidden ? "" : Number(alpha.value).toString(16).padStart(2,"0"));
        for (const input of [rgb,alpha]) {
            input.disabled = disabled;
            input.oninput = () => send(handle,2,value());
            input.onchange = () => send(handle,3,value());
        }
    }

    const contentWords = (text: string) => text.split(/\s+/).filter(word =>
        /^(?:@?[a-z0-9-]+:)*(?:flex-(?:row|col|wrap)|gap-|items-|justify-|p[xytrbl]?-)/.test(word) && !word.includes("-safe"));
    function scrollView(el: HostElement, {props,handle}: RenderNode, words: string[]) {
        if (!el.scrollBody) {
            el.scrollBody = document.createElement("div");
            el.append(el.scrollBody);
            el.scrollObserver = new ResizeObserver(() => {
                if (!el.isConnected || !el.reportResize) return;
                const dimensions: ViewSize = [el.clientWidth,el.clientHeight,el.scrollWidth,el.scrollHeight];
                const size = dimensions.join(",");
                if (size !== el.reportedSize) {
                    el.reportedSize = size;
                    send(handle,18,dimensions);
                }
            });
            el.scrollObserver!.observe(el);
            el.scrollObserver.observe(el.scrollBody);
        }
        const events = String(props.events ?? "scroll,resize").split(",").map(s=>s.trim());
        el.onscroll = events.includes("scroll") ? () => {
            if (el.isConnected) send(handle,17,[Math.round(el.scrollLeft), Math.round(el.scrollTop)]);
        } : null;
        if (!el.reportResize && events.includes("resize")) {
            el.reportedSize = undefined;
            el.scrollObserver!.observe(el);
        }
        el.reportResize = events.includes("resize");
        el.dataset.direction = props.direction || "vertical";
        el.style.overflowX = ["both","horizontal"].includes(props.direction ?? "") ? "auto" : "hidden";
        el.style.overflowY = props.direction === "horizontal" ? "hidden" : "auto";
        if (props.scrollbar === "none") el.style.scrollbarWidth = "none";
        const inner = el.scrollBody;
        inner.style.cssText = "";
        applyClasses(inner,words.join(" "));
    }

    function toggleSidebar(el: HostElement) {
        el.toggleAttribute("data-collapsed");
        layouts.get(el)?.();
        el.sidebarChanged?.();
    }

    function alertDialog(el: HostElement, {props,handle,alert}: RenderNode) {
        if (!el.firstChild) {
            const label = document.createElement("label");
            const check = document.createElement("input");
            check.type = "checkbox";
            label.append(check,document.createElement("span"));
            el.append(document.createElement("strong"),document.createElement("span"),
                document.createElement("input"),label,document.createElement("footer"));
        }
        const [title,description,field,label,actions] = Array.from(el.children) as [HTMLElement, HTMLElement, HTMLInputElement, HTMLLabelElement, HTMLElement];
        const check = label.firstChild as HTMLInputElement;
        if (!alert) throw new Error("Missing alert buttons");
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
        label.lastChild!.textContent = props.check || "";
        if (el.lastCheck !== props.checked) check.checked = props.checked === true || props.checked === "true";
        el.lastCheck = props.checked;
        const danger = new Set(String(props.danger || "").split(/\s+/));
        const byName = new Map<string,HTMLButtonElement>();
        const rank = (name: string) => danger.has(name) ? 0 : name === alert.primary ? 3 : name === alert.escape ? 2 : 1;
        actions.replaceChildren();
        for (const [key,text] of [...alert.buttons].sort(([a],[b]) => rank(a)-rank(b))) {
            const button = document.createElement("button");
            button.textContent = text;
            button.toggleAttribute("data-primary",key === alert.primary);
            button.toggleAttribute("data-danger",danger.has(key));
            button.onclick = () => send(handle,19,[key,field.value,check.checked]);
            actions.append(button);
            byName.set(key,button);
        }
        const primary = byName.get(alert.primary);
        const validate = () => {
            if (primary) primary.disabled = !!props.required && !field.value.trim();
        };
        field.oninput = validate;
        validate();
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
                else (e.target instanceof HTMLButtonElement ? e.target : primary)?.click();
            }
        };
    }

    function update(node: RenderNode) {
        const {id,kind,props,handle,navigation,children} = node;
        let previous = elements.get(id);
        const submenu = kind === "menu-item" && children.length;
        const rich = kind === "text-field" && flag(props.rich) && flag(props.multiline) &&
            props.purpose !== "password" && !flag(props["read-only"]) && window.byoRichField;
        const tag = rich ? "div" : ["alert","color-dialog","font-dialog","image-picker","print-dialog"].includes(kind) ? "dialog" : kind === "text-field" && flag(props.multiline) && props.purpose !== "password" ? "textarea" :
            kind === "segmented" && node.needsMenu && root.clientWidth < 600 ? "select" :
            submenu ? "details" : kind === "menu-item" && props.type === "separator" ? "hr" : kind === "app-window" && props.parent ? "dialog" : tags.get(kind) ?? "div";
        if (previous?.dataset.kind !== kind || previous.localName !== tag) {
            const next = document.createElement(tag);
            next.dataset.kind = kind;
            next.dataset.id = id;
            if (previous) graphics.bind(previous);
            dispose(previous);
            previous?.replaceWith(next);
            elements.set(id, next);
            previous = next;
            if (props.enter === "opacity-0" && !matchMedia("(prefers-reduced-motion: reduce)").matches) {
                previous.animate([{opacity:0},{opacity:1}],{duration:160,easing:"ease-out"});
            }
        }
        const el = previous;
        if (id.startsWith("/slot/")) el.dataset.slot = id.split("/").at(-1);
        const classes = props.class ?? "";
        // What a scroll view says about its content is for the box that scrolls.
        const inside = kind === "scroll-view" ? contentWords(classes) : [];
        applyClasses(el,inside.length ? classes.split(/\s+/).filter(w => !inside.includes(w)).join(" ") : classes);
        // A range reply can replace all the visible rows. Keep the spacer
        // and the header sized until requestRows measures the new viewport, otherwise a
        // layout read in this batch clamps scrollTop back to zero.
        const sizes = ["--extent","--header-height","--row"].map(name => [name,el.style.getPropertyValue(name)]);
        el.style.cssText = "";
        for (const [name,size] of sizes) if (size) el.style.setProperty(name,size);
        if (kind === "scroll-view") scrollView(el,node,inside);
        geometry(el, props);
        corners.update(el,props);
        safe.update(el,props);
        toolbars.update(el,node);
        if (navigation || kind==="source-list" || kind==="source-item") compact.update(el,node);
        graphics.bind(el,props["background-image"]);
        el.toggleAttribute("data-dense",el.classList.contains("absolute") && parseFloat(props.width ?? "") <= 10);
        el.hidden = flag(props.hidden);
        if (kind === "app-window") windowLimits(el,props);
        if (kind === "app-window" && !props.parent) {
            // An app answers !configure with that size. It gets its own back once there is space for it.
            if (!el.wanted || props.width !== el.configured?.[0] || props.height !== el.configured?.[1])
                el.wanted = [props.width,props.height];
            const [width,height] = el.wanted ?? [];
            el.style.setProperty("--window-width", Math.max(240,Number(width) || 480)+"px");
            if (root.dataset.app) el.style.setProperty("--window-height",Math.max(240,Number(height)||560)+"px");
            el.toggleAttribute("data-fixed",!!props.fixed);
        } else if (kind === "app-window") {
            const width = Number(props.width), height = Number(props.height);
            // The button to close it is above the content.
            const bar = flag(props.fixed) || props.closable === "false" ? 0 : 46;
            if (width) el.style.setProperty("--window-width",width+"px");
            if (height) el.style.setProperty("--window-height",height+bar+"px");
        }
        const disabled = flag(props.disabled);
        if (navigation) {
            if (!el.firstChild) {
                const back = document.createElement("button");
                back.append(icon("sf:chevron.left")," Back");
                back.setAttribute("aria-label", "Back");
                el.append(back, document.createElement("div"));
                observer.observe(el);
            }
            el.sidebarChanged = () => send(handle,3,String(el.hasAttribute("data-collapsed")));
            if (!layouts.has(el)) {
                layouts.set(el, navigationLayout(root,compact,el, () => send(handle, 5), decide));
            }
        } else if (kind === "tty") {
            el.tabIndex = 0;
            el.setAttribute("role","log");
            el.reportViewSize = () => {
                if (el.isConnected && el.clientWidth && el.clientHeight)
                    send(handle,18,[el.clientWidth,el.clientHeight,0,0]);
            };
            observer.observe(el);
        } else if (kind === "view" || kind === "layer" || kind === "window") {
            viewInput(el,node);
            compositorLayout(el,props);
            if (kind === "window" && props.title) el.title = props.title;
        } else if (kind === "select" || kind === "segmented" || kind === "radio-group") {
            choices(el,node,disabled);
        } else if (["image-picker","annotation-view","print-dialog"].includes(kind)) {
            preview?.(el,node);
        } else if (kind === "font" && root.dataset.app==="font-book") {
            el.hidden=true;
            preview?.(el,node);
        } else if (kind === "font-dialog") {
            fontPanel(el,node,send,disabled);
        } else if (kind === "web-view") {
            offlineDocument(el,props,root.hasAttribute("data-allow-links"));
        } else if (kind === "window-sample") {
            windowSample(el,props);
        } else if (kind === "share-bar") {
            shareBar(el,node,disabled);
        } else if (["thumbnail","file-preview","media-view","file-view","file-browser"].includes(kind)) {
            if (!el.body) {
                el.body = document.createElement("div");
                el.append(el.body);
            }
            if (kind === "thumbnail") {
                el.style.width = el.style.height = Math.min(4096,Math.max(1,Number(props.size) || 64))+"px";
                el.toggleAttribute("data-fill",flag(props.fill));
            }
            preview?.(el,node);
        } else if (kind === "file-icon" || kind === "icon") {
            const file = kind === "file-icon";
            const size = Math.min(512,Math.max(1,Number(props.size) || (file ? 32 : 16)))+"px";
            el.style.width = el.style.height = el.style.fontSize = size;
            const names = file ? (props.type ? "mime:"+props.type : "") : props.name ?? "";
            el.body ??= document.createElement("div");
            el.replaceChildren(icon(names,props,file ? props.path ?? "" : undefined),el.body);
            if (flag(props.accent)) el.style.color = "var(--accent,Highlight)";
        } else if (kind === "document-title") {
            el.textContent = props.title ?? props.path?.split("/").pop() ?? "";
            const note = flag(props.edited) ? "Edited" : props.note;
            if (note) el.append(label("small",note));
        } else if (kind === "tabs") {
            if (!el.body) {
                el.body = document.createElement("div");
                el.append(document.createElement("div"),el.body);
            }
            choices(el.firstChild as HostElement,node,disabled);
        } else if (kind === "stepper") {
            stepper(el,node,disabled);
        } else if (kind === "progress-bar") {
            progress(el,node);
        } else if (["list-view","source-list","grid-view"].includes(kind)) {
            list(el,node,disabled);
        } else if (kind === "source-item") {
            sourceItem(el,node,disabled);
        } else if (kind === "list-item") {
            el.dataset.index = props.index;
            el.setAttribute("role","option");
        } else if (kind === "form-group" || kind === "form-row") {
            form(el,node,disabled);
        } else if (kind === "button-group") {
            el.setAttribute("role","group");
            el.toggleAttribute("data-separators",flag(props.separators));
            el.toggleAttribute("data-outline",disabled);
            if (props.label) el.setAttribute("aria-label",props.label);
            else el.removeAttribute("aria-label");
        } else if (kind === "color-dialog" || kind === "color-well") {
            color(el,node,disabled);
        } else if (kind === "tab-view") {
            el.tabNode = node;
            if (!el.body) {
                const bar = document.createElement("div");
                bar.setAttribute("role","tablist");
                el.body = document.createElement("div");
                el.append(bar,el.body);
            }
        } else if (kind === "tab") {
            el.tabNode = node;
            el.setAttribute("role","tabpanel");
        } else if (kind === "toolbar-separator") {
            el.setAttribute("role","separator");
        } else if (tag === "hr") {
            return;
        } else if (el instanceof HTMLDetailsElement) {
            if (!el.firstChild) {
                el.append(document.createElement("summary"), document.createElement("div"));
                el.addEventListener("focusout", e => {
                    if (e.relatedTarget instanceof Node && !el.contains(e.relatedTarget)) el.open = false;
                });
            }
            const summary = el.firstElementChild!;
            summary.textContent = props.label ?? "Menu";
            if (kind === "menu-item") summary.append(icon("sf:chevron.right"));
            else if (root.dataset.theme) summary.prepend(icon(props.icon || "sf:ellipsis",props));
            if (props.window) el.dataset.window = props.window;
            else delete el.dataset.window;
            if (kind === "menu" && props.window) windowMenus.add(el);
            else windowMenus.delete(el);
            el.onkeydown = e => {
                if (e.key === "Escape") { el.open = false; (el.firstElementChild as HTMLElement).focus(); }
            };
        } else if (kind === "toolbar") {
            observer.observe(el);
        } else if ((kind === "toolbar-space" || kind === "toolbar-item") && flag(props.flexible)) {
            el.style.flex = "1";
        } else if (kind === "checkbox" || kind === "switch") {
            if (!el.firstChild) {
                const input = document.createElement("input");
                input.type = "checkbox";
                el.append(input, document.createTextNode(""));
            }
            const input = el.firstChild as HTMLInputElement;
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
            el.lastChild!.nodeValue = props.label ?? "";
            if (props.label) { input.removeAttribute("aria-label"); input.removeAttribute("data-unnamed"); }
            else named(input,props["aria-label"]);
        } else if (rich) {
            const value: RichValue = [props.value ?? props["default-value"] ?? "",String(props.spans || ""),String(props.paragraphs || "")];
            el.rich ??= rich(el,value,data => send(handle,27,data),data => send(handle,28,data),value => send(handle,4,value));
            el.rich.update(value,disabled,flag(props.tabs),flag(props.submit));
            fieldOptions(el,props,id);
        } else if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) {
            const slider = kind === "slider";
            if (el instanceof HTMLInputElement) el.type = slider ? "range" :
                ["password","email","tel","url","search"].includes(props.purpose ?? "") ? props.purpose! : "text";
            if (!slider) el.readOnly = flag(props["read-only"]);
            el.disabled = disabled;
            named(el,props["aria-label"],props.label,props.placeholder);
            el.placeholder = props.placeholder ?? "";
            if (slider && el instanceof HTMLInputElement) {
                el.min = props.min ?? "0";
                el.max = props.max ?? "100";
                el.step = props.step ?? "1";
            }
            // A range is moved into its limits, so those come first.
            if (!previous.initialized) {
                if (!slider || props["default-value"] !== undefined) el.value = props["default-value"] ?? "";
                else if (props.value === undefined) el.value = props.min ?? "0";
                previous.committed = props.value ?? el.value;
            }
            previous.initialized = true;
            // An unrelated patch repeats the last guest value. Keep local edits
            // until the guest actually changes the value.
            if (props.value !== undefined && (slider || props.value !== previous.lastGuestValue) && el.value !== props.value)
                el.value = props.value;
            if (props.value !== undefined && props.value !== previous.lastGuestValue) previous.committed = props.value;
            previous.lastGuestValue = props.value;
            if (!slider) fieldOptions(el,props,id);
            const listens = (event: string) => slider || props.events === undefined ||
                props.events.split(",").some(e => e.trim() === event);
            el.oninput = () => { if (listens("input")) send(handle, 2, el.value); };
            // Only what differs from the last time that someone was done
            const done = (code: 3|4) => {
                const value = el.value;
                if (code === 3 && value === previous.committed) return;
                previous.committed = value;
                if (slider && props.value !== undefined) el.value = props.value;
                if (code === 4 || listens("change")) send(handle, code, value);
            };
            el.onchange = () => done(3);
            el.onkeydown = e => {
                if (slider || e.isComposing || disabled || el.readOnly) return;
                if (el instanceof HTMLTextAreaElement && e.key === "Tab" && flag(props.tabs) &&
                    !e.shiftKey && !e.metaKey && !e.ctrlKey && !e.altKey) {
                    e.preventDefault();
                    el.setRangeText("\t",el.selectionStart,el.selectionEnd,"end");
                    el.dispatchEvent(new InputEvent("input",{bubbles:true,inputType:"insertText",data:"\t"}));
                } else if (e.key === "Enter" && (tag === "input" || (flag(props.submit) && !e.shiftKey && !e.ctrlKey && !e.metaKey && !e.altKey))) {
                    e.preventDefault();
                    done(4);
                }
            };
        } else if (el instanceof HTMLButtonElement) {
            if (props.type === "checkbox" || props.type === "radio") {
                el.setAttribute("aria-checked",String(Boolean(props.checked)));
            }
            el.title = props.shortcut || props.tooltip || (props.icon ? props.label || "" : "");
            el.type = "button";
            el.disabled = disabled;
            el.toggleAttribute("data-primary",flag(props.primary) || props.variant === "primary");
            el.textContent = props.label ?? "";
            el.dataset.label = props.label || props.tooltip || props.icon || id;
            el.toggleAttribute("data-back",props.name === "back");
            const sign = !props.tone && !flag(props.primary) && props.variant!=="primary" && props.variant!=="danger" &&
                (props.sign==="close" || props.sign==="add") ? props.sign : undefined;
            if (sign) el.textContent = sign==="close" ? "×" : "+";
            else if (props.icon) el.prepend(icon(props.icon,props));
            const accessible = props["aria-label"] || (sign && (props.label || (sign==="close"?"Close":"Add"))) ||
                (!props.label && (props.tooltip || props.icon));
            if (accessible) el.setAttribute("aria-label",String(accessible));
            else el.removeAttribute("aria-label");
            el.toggleAttribute("data-solid",flag(props.solid));
            const opens = flag(props["opens-menu"]);
            if (opens) el.setAttribute("aria-haspopup","menu");
            else el.removeAttribute("aria-haspopup");
            el.onpointerdown = opens ? e => {
                if (e.button===0 && !el.disabled) { e.stopPropagation(); send(handle,0); }
            } : null;
            el.onclick = e => {
                if (opens && e.detail) return;
                const target = props.toggles && elements.get(props.toggles);
                if (target && layouts.has(target)) {
                    toggleSidebar(target);
                    return;
                }
                const menu = el.closest<HTMLDetailsElement>('[data-kind="menu"]');
                if (menu) { menu.open = false; (menu.firstElementChild as HTMLElement).focus(); }
                send(handle, 0);
            };
            if ("selected" in props || el.hasAttribute("aria-pressed")) {
                el.setAttribute("aria-pressed", String(flag(props.selected)));
            }
        } else if (kind === "text") {
            renderLabel(el,props);
            viewInput(el,node);
        } else if (kind === "alert") {
            alertDialog(el,node);
        } else if (kind === "app-window") {
            el.setAttribute("aria-label", props.title ?? "");
            if (tag === "dialog") {
                el.oncancel = event => {
                    event.preventDefault();
                    if (props.closable !== "false") send(handle, 1);
                };
                // Questions have buttons of their own. All others can be closed without a keyboard, too.
                const shut = !flag(props.fixed) && props.closable !== "false";
                if (shut && !el.windowClose) {
                    el.windowClose = document.createElement("button");
                    el.windowClose.type = "button";
                    el.windowClose.className = "byo-window-close";
                    el.windowClose.setAttribute("aria-label","Close");
                    el.windowClose.append(icon("sf:xmark"));
                }
                if (shut) {
                    el.windowClose!.onclick = event => { event.stopPropagation(); send(handle,1); };
                    if (el.windowClose!.parentElement !== el) el.append(el.windowClose!);
                } else el.windowClose?.remove();
            }
        }
    }

    const lastSize = new WeakMap<Element,string>();
    const resize = new ResizeObserver(entries => {
        for (const {target:el} of entries) {
            const {clientWidth:w,clientHeight:h} = el;
            const compact = root.clientWidth < 600;
            const size = JSON.stringify([w,h,compact]);
            if (el.isConnected && w && h && size !== lastSize.get(el)) {
                lastSize.set(el,size);
                el.toggleAttribute("data-compact",compact);
                (el as HostElement).configured = [String(w),String(h)];
                send(Number((el as HTMLElement).dataset.handle),11,[w,h,compact]);
            }
        }
    });
    function service({kind,id,props,handle}: RenderNode, el: HostElement) {
        if (kind === "app-window" && !props.parent) {
            el.dataset.handle = String(handle);
            if (root.dataset.screen === "web") resize.observe(el);
            if (props.fixed && root.dataset.screen === "desktop") {
                el.style.width = Number(props.width) + "px";
                el.style.height = Number(props.height) + "px";
            }
        }
        if (kind === "state" && root.dataset.storage && id === "settings") {
            try { localStorage.setItem(root.dataset.storage,props.text ?? ""); } catch {}
        }
        if (kind === "state" && root.dataset.storage && id === "draft") {
            try { sessionStorage.setItem(root.dataset.storage+".draft",props.text ?? ""); } catch {}
        }
        if (kind === "popup") {
            // A native light-dismiss popover can be dismissed by the pointerup
            // of the right-click that just opened it. Dismiss on the next press.
            el.popover = "manual";
            el.popupListeners?.abort();
            el.popupListeners = new AbortController();
            const options = {capture:true,signal:el.popupListeners.signal};
            document.addEventListener("pointerdown", e => {
                if (e.target instanceof Node && !el.contains(e.target)) el.hidePopover();
            },options);
            document.addEventListener("keydown", e => {
                if (e.key === "Escape") {
                    e.stopPropagation();
                    el.hidePopover();
                }
            },options);
            el.ontoggle = e => {
                if (e.newState === "closed" && el.isConnected) {
                    el.popupListeners?.abort();
                    if (el.contains(document.activeElement) && before instanceof HTMLElement) before.focus({preventScroll:true});
                    send(handle,1);
                }
            };
            // Only an item closes it, not a line or the title of a menu inside.
            el.onclick = e => {
                const item = (e.target as Element).closest("button");
                if (item && !item.disabled) el.hidePopover();
            };
            const before = document.activeElement;
            const items = () => [...el.querySelectorAll<HTMLElement>("button[data-kind=menu-item],[data-kind=menu-item] > summary")]
                .filter(item => !(item as HTMLButtonElement).disabled && item.getClientRects().length);
            el.onkeydown = e => {
                const all = items(), at = all.indexOf(document.activeElement as HTMLElement);
                const step: Record<string,number> = {ArrowDown:at+1,ArrowUp:(at < 0 ? 0 : at)-1,Home:0,End:-1};
                const letter = e.key.length === 1 && e.key !== " " && !(e.ctrlKey || e.metaKey || e.altKey);
                let next = Object.hasOwn(step,e.key) ? all.at(step[e.key] % all.length) : undefined;
                if (letter) next = [...all.slice(at+1),...all].find(item =>
                    item.textContent?.trim().toLowerCase().startsWith(e.key.toLowerCase()));
                const inside = (document.activeElement as HTMLElement)?.parentElement;
                if (e.key === "ArrowRight" && inside instanceof HTMLDetailsElement) inside.open = true;
                else if (e.key === "ArrowLeft") {
                    const open = document.activeElement?.closest<HTMLDetailsElement>("details[open]");
                    if (!open || !el.contains(open)) return;
                    open.open = false;
                    next = open.firstElementChild as HTMLElement;
                } else if (!next) return;
                e.preventDefault();
                e.stopPropagation();
                next?.focus();
            };
            el.showPopover();
            el.tabIndex = -1;
            el.focus({preventScroll:true});
            const target = typeof props.at==="string" ? elements.get(props.at) : undefined;
            const anchor = target && toolbars.anchor(target);
            if (anchor) placePopup(el,anchor);
            else {
                el.style.left = Math.max(0, Math.min(Number(props.x)||0,innerWidth-el.offsetWidth))+"px";
                el.style.top = Math.max(0, Math.min(Number(props.y)||0,innerHeight-el.offsetHeight))+"px";
            }
        }
        if (["clipboard","paste-request","share"].includes(kind) && !root.hasAttribute("data-allow-clipboard")) return;
        if (kind === "clipboard" && props.text != null) copyText(props.text);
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
            const result = navigator.share ? navigator.share({text}) : copyText(text);
            result.catch(() => {}).finally(() => send(handle,15));
        }
    }

    // Messages say what to do once. An object ignores those that aren't for it.
    function receive({id,kind,props}: NonNullable<Batch["messages"]>[number]) {
        const el = elements.get(id);
        if (!el) return;
        const number = (key: string) => layoutNumber(props[key]);
        const smooth = flag(props.smooth) && !matchMedia("(prefers-reduced-motion: reduce)").matches;
        const behavior = smooth ? "smooth" as const : "auto" as const;
        const media = el.querySelector<HTMLMediaElement>("audio,video");
        if (el.dataset.kind === "media-view") {
            if (!media) return;
            if (kind === "play") void media.play().catch(() => { media.controls = true; });
            else if (kind === "pause") media.pause();
            else if (kind === "toggle") media.paused ? void media.play().catch(() => { media.controls = true; }) : media.pause();
            else if (kind === "stop") { media.pause(); media.currentTime = 0; }
            else if (kind === "seek") {
                const to = number("position") ?? media.currentTime+(number("by") ?? 0);
                media.currentTime = Math.max(0,Math.min(media.duration || 0,to));
            } else if (kind === "step") { media.pause(); media.currentTime = Math.max(0,media.currentTime+(number("by") ?? 1)/30); }
            else if (kind === "set") el.preview?.update?.({...el.mediaProps,...props});
        } else if (kind === "scroll-to") {
            el.scrollTo({left:number("x") ?? number("scroll-x") ?? el.scrollLeft,top:number("y") ?? number("scroll-y") ?? el.scrollTop,behavior});
        } else if (kind === "scroll-by") {
            el.scrollBy({left:number("x") ?? 0,top:number("y") ?? 0,behavior});
        } else if (kind === "reveal" && !el.reveal) el.scrollIntoView({block:"nearest",inline:"nearest",behavior});
        else if (kind === "toggle" && layouts.has(el)) toggleSidebar(el);
        else if (kind === "step") el.stepTab?.(number("by") ?? 1,typeof props.to === "string" ? props.to : undefined);
        else if (kind === "blur" && el.contains(document.activeElement)) (document.activeElement as HTMLElement).blur();
    }

    function container(id: string) {
        const el = element(id);
        if (el?.body) return el.body;
        if (el?.scrollBody) return el.scrollBody;
        return el?.localName === "details" || layouts.has(el) ? el.lastElementChild as HTMLElement : el;
    }

    return ({nodes, removed, focus, customize, formats = [], listMessages = [], messages = []}: Batch) => {
        for (const id of removed) {
            const el = elements.get(id);
            if (el?.dataset.kind === "state" && id === "draft" && root.dataset.storage) {
                try { sessionStorage.removeItem(root.dataset.storage+".draft"); } catch {}
            }
            if (el instanceof HTMLDialogElement && el.open) el.close();
            if (el) graphics.bind(el);
            dispose(el);
            el?.remove();
            elements.delete(id);
        }
        // A batch is unordered. Allocate everything before linking children.
        for (const node of nodes) update(node);
        for (const {id, parent, children} of nodes) {
            const el = element(id);
            if (parent === null && el.parentNode !== root) root.append(el);
            else if (parent !== null && el.parentNode !== container(parent)) el.remove();
            const wanted = new Set(children);
            for (const child of hostChildren(container(id))) {
                if (!child.dataset.window && child.dataset.id !== undefined && !wanted.has(child.dataset.id)) child.remove();
            }
        }
        for (const {id, children} of nodes) {
            const el = container(id);
            children.forEach((key, i) => {
                const child = element(key);
                if (el.children[i] !== child) el.insertBefore(child, el.children[i] ?? null);
            });
        }
        safe.resolve();
        const groups = new Set<HostElement>();
        for (const {id,parent} of nodes) {
            for (const key of [id,parent]) {
                const group = key && elements.get(key);
                if (group && group.dataset.kind === "list-item" && group.parentElement?.hasAttribute("data-table"))
                    groups.add(group.parentElement);
                if (group && ["source-list","grid-view","list-view","tabs","tab-view","button-group"].includes(group.dataset.kind ?? ""))
                    groups.add(group);
            }
        }
        for (const group of groups) {
            if (group.showPage) group.showPage();
            else if (group.dataset.kind === "tab-view") tabs(group);
            else if (group.dataset.kind === "button-group") {
                if (group.parentElement?.dataset.kind==="toolbar") group.onkeydown=null;
                else groupKeys(group,":scope > button");
            }
            else markRows(group);
        }
        for (const {id,kind,props} of nodes) {
            const el = element(id);
            if (kind === "scroll-view" || kind === "view" || kind === "layer") {
                for (const [axis,key] of [["x","scrollLeft"],["y","scrollTop"]] as const) {
                    const offset = props["scroll-"+axis] ?? (el.positioned ? undefined : props["default-scroll-"+axis]);
                    if (offset !== undefined && Number.isFinite(Number(offset))) el[key] = Number(offset);
                }
                el.positioned = true;
            }
            if (props.autofocus && document.activeElement === document.body) el.focus({preventScroll:true});
        }
        for (const {id,kind,value} of listMessages) {
            const el = elements.get(id);
            if (!el?.reveal) continue;
            if (kind === "select") {
                el.dataset.selected = value;
                markRows(el);
            }
            el.reveal(value);
        }
        for (const message of messages) receive(message);
        nameAfterRows(nodes.map(node => element(node.id)));
        for (const node of nodes) service(node,element(node.id));
        if (removed.length && root.dataset.storage && !root.querySelector("section")) {
            const reopen = document.createElement("button");
            reopen.textContent = "Reopen Application";
            reopen.onclick = () => location.reload();
            root.replaceChildren(reopen);
        }
        if (customize && elements.has(customize)) toolbars.customize(element(customize));
        // Formatting may send input back to the guest. Let the current WASM
        // commit return before making another call through its input buffer.
        for (const message of formats) {
            const field = elements.get(message.id)?.rich;
            if (field) queueMicrotask(() => {
                if (elements.get(message.id)?.rich === field) field.format(message);
            });
        }
        if (focus) {
            const target = elements.get(focus);
            if (target?.rich) target.rich.focus();
            else target?.focus({preventScroll:true});
        }
        const configs = new Map(nodes.filter(n => n.navigation).map(n => [element(n.id), n]));
        for (const [el, layout] of layouts) layout(configs.get(el)?.navigation ?? undefined, configs.get(el)?.props);
        compact.headings();
        placeMenus();
        toolbars.fitAll();
        corners.schedule();
        // Mount all the content before letting the browser choose initial focus.
        for (const {id, props} of nodes) {
            const el = element(id);
            if (el instanceof HTMLDialogElement && !el.open) {
                if (el.dataset.kind === "alert" || "sheet" in props || "modal" in props) el.showModal();
                else el.show();
            }
        }
    };
}

// One history entry represents the final public destinations of a whole batch.
// The primary path and query keys depend only on declared names.
function routeHistory(send: Send, pathMode = false, reinstate: (token:number) => boolean = () => false) {
    // A new WASM instance has its own entry IDs. Never reuse a token after reload.
    const epoch = performance.timeOrigin + ":" + performance.now();
    let checkpoint: number|undefined;
    const views = new Map<string,{name:string; route:string; handle:Handle}>();
    const owned = new Set<string>();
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

    const stack = (): string[] => Array.isArray(history.state?.byoRoutes) ? history.state.byoRoutes : [];
    function state(entries: string[]) {
        return {byoRoutes:entries, byoEpoch:epoch, byoCheckpoint:checkpoint};
    }
    function replace(url: string, entries: string[]) {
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
        commit({nodes, removed, checkpoint:token}: Batch, back: boolean) {
            if (token) checkpoint = token;
            const operations = new Set<string>();
            for (const id of removed) {
                if (views.delete(id)) operations.add("replace");
            }
            for (const {id, navigation, handle, props, operation} of nodes) {
                if (!navigation || typeof props.route !== "string") {
                    if (views.delete(id)) operations.add("replace");
                    continue;
                }
                const {name = "primary", route} = props;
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

async function mount(root: HTMLElement, wasm: BufferSource, pipes?: GuestPipes) {
    const decoder = new TextDecoder();
    const encoder = new TextEncoder();
    let back = false;
    let api: WebExports;
    const send: Send = (handle, ...[code, value]) => {
        if (handle === null) return;
        if (value !== undefined) {
            const bytes = encoder.encode(typeof value === "string" ? value : JSON.stringify(value));
            const offset = api.input_buffer(bytes.length);
            new Uint8Array(api.memory.buffer, offset, bytes.length).set(bytes);
        }
        back = code === 5;
        try { api.control(handle, code); }
        finally { back = false; }
    }
    const routes = routeHistory(send, root.dataset.routing === "path" && location.protocol !== "file:",
        token => !!api.restore_checkpoint(token));
    if (root.dataset.theme) applyTheme(root);
    const graphics = kittyGraphics();
    const {instance} = await WebAssembly.instantiate(wasm, {
        byo: {
            launch(ptr:number,size:number) {
                pipes?.launch(decoder.decode(new Uint8Array(api.memory.buffer,ptr,size)));
            },
            capture() { pipes?.capture(); },
            graphics(ptr:number,size:number) {
                graphics.receive(decoder.decode(new Uint8Array(api.memory.buffer,ptr,size)));
            },
            theme_changed(ptr:number,size:number) {
                const name=decoder.decode(new Uint8Array(api.memory.buffer,ptr,size));
                if (root.dataset.daemon==="settings" && Object.hasOwn(themes,name)) root.dataset.theme=name;
            },
            daemon_stdin(ptr:number,size:number) {
                pipes?.daemon?.write(new Uint8Array(api.memory.buffer,ptr,size).slice());
            },
            stdin(ptr: number, size: number) {
                pipes?.write(new Uint8Array(api.memory.buffer,ptr,size).slice());
            },
            copied(ptr: number, size: number) {
                if (root.hasAttribute("data-allow-clipboard"))
                    void copyText(decoder.decode(new Uint8Array(api.memory.buffer,ptr,size)));
            },
            commit(ptr: number, size: number) {
                const bytes = new Uint8Array(api.memory.buffer, ptr, size);
                const batch: Batch = JSON.parse(decoder.decode(bytes));
                if (batch.error) throw new Error(batch.error);
                apply(batch);
                routes.commit(batch, back);
                services(batch);
            },
        },
    });
    api = instance.exports as WebAssembly.Exports & WebExports;
    const icon = iconService(root,api);
    const services = browserServices(root, send, icon, pipes?.files, pipes?.pixels, pipes?.live);
    const apply = renderer(root, send, (...args) => api.back_drag(...args), services.preview, icon, graphics);
    if (api.initialize && (!pipes || pipes.characters)) {
        let saved = "", draft = "";
        try { draft = sessionStorage.getItem(root.dataset.storage+".draft") || ""; } catch {}
        try { saved = localStorage.getItem(root.dataset.storage ?? "") || ""; } catch {}
        const bytes = encoder.encode(navigator.language + "\n" + draft + "\n" + saved);
        const offset = api.input_buffer(bytes.length);
        new Uint8Array(api.memory.buffer, offset, bytes.length).set(bytes);
        api.initialize();
    }
    api.main(0, 0);
    routes.start();
    if (pipes) {
        if (!api.stdout_chunk) throw new Error("The bridge has no APC input");
        async function pump(stream: AsyncIterable<Uint8Array>, consume: () => void) {
            for await (const bytes of stream) {
                const offset = api.input_buffer(bytes.length);
                new Uint8Array(api.memory.buffer, offset, bytes.length).set(bytes);
                consume();
            }
        }
        if (root.dataset.daemon === "settings") api.use_settings?.();
        if (root.dataset.daemon === "clipboard" && api.import_text) {
            const panel = document.createElement("section");
            const field = document.createElement("textarea");
            field.placeholder = "Paste text to add to this session";
            const add = document.createElement("button");
            add.textContent = "Add to History";
            add.onclick = () => {
                const bytes = encoder.encode(field.value);
                if (bytes.length > 65536) {
                    field.setCustomValidity("Text is limited to 64 KiB.");
                    field.reportValidity();
                    return;
                }
                field.setCustomValidity("");
                const offset = api.input_buffer(bytes.length);
                new Uint8Array(api.memory.buffer, offset, bytes.length).set(bytes);
                api.import_text!();
                field.value = "";
            };
            panel.append(field, add);
            root.before(panel);
        }
        const app = pump(pipes.stdout, api.stdout_chunk);
        if (pipes.daemon && api.daemon_chunk) {
            const service = pump(pipes.daemon.stdout, api.daemon_chunk).then(() => {
                throw Error("The app’s local service stopped.");
            });
            await Promise.race([app, service]);
        } else await app;
    }
}
