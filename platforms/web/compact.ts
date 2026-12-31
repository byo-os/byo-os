// Projection only. Source lists and toolbars remain owned by the guest.
function compactNavigation(root: HTMLElement, elements: Map<string, HostElement>, icon: IconService, refit: (bar: HTMLElement) => void) {
    const data = new WeakMap<HTMLElement, Props>();
    const get = (el: HTMLElement): Props => data.get(el) ?? {};
    const navSelector = "[data-kind=navigation-view]";
    const ancestor = (el: HTMLElement) => el.parentElement?.closest<HTMLElement>(navSelector);
    const choices = new WeakMap<HTMLElement,number>();
    const heads = new Map<HTMLElement, HTMLElement>();
    const states = new Map<HTMLElement, {panes:Panes, back:HTMLElement, title:HTMLElement}>();
    function headings() {
        const desired = new Map<HTMLElement, {back?:HTMLElement,title?:string}>();
        // Walk in document order so the innermost visible navigator wins.
        for (const nav of root.querySelectorAll<HTMLElement>(navSelector)) {
            const state = states.get(nav);
            if (!state) continue;
            const {panes,back,title} = state;
            const props = get(nav);
            const single = panes.sidebar !== panes.content;
            const bar = typeof props.toolbar === "string" && elements.get(props.toolbar);
            const shared = bar && bar.dataset.kind === "toolbar" && bar.getClientRects().length ? bar : undefined;
            const text = String((panes.sidebar ? props["sidebar-title"] : props.title) || "");
            back.toggleAttribute("data-projected",!!shared);
            title.hidden = !single || !!shared || !text;
            if (title.textContent !== text) title.textContent = text;
            if (!single || !shared || nav.closest("[hidden],[inert]") || !nav.getClientRects().length) continue;
            const parent = ancestor(nav);
            const outer = parent && states.get(parent)?.panes;
            if (outer && !(props.inside==="sidebar" ? outer.sidebar : outer.content)) continue;
            const head = desired.get(shared) ?? {};
            if (panes.back) head.back = back;
            if (text) head.title = text;
            desired.set(shared,head);
        }
        // A heading takes space from the buttons next to it.
        const changed = new Set<HTMLElement>();
        for (const [bar,head] of heads) if (!desired.has(bar)) {
            head.remove();
            heads.delete(bar);
            changed.add(bar);
        }
        for (const [bar,state] of desired) {
            let head = heads.get(bar);
            if (!head) {
                head = document.createElement("span");
                head.className = "byo-nav-head";
                const action = document.createElement("button");
                action.type = "button";
                action.setAttribute("aria-label","Back");
                action.append(icon("sf:chevron.left"));
                head.append(action,document.createElement("strong"));
                bar.append(head);
                heads.set(bar,head);
                changed.add(bar);
            }
            const action = head.firstElementChild as HTMLButtonElement;
            const title = head.lastElementChild as HTMLElement;
            const look = () => [head.hidden,action.hidden,title.hidden,title.textContent].join();
            const before = look();
            action.hidden = !state.back || !!bar.querySelector(":scope > [data-back]:enabled:not([hidden])");
            action.onclick = () => state.back?.click();
            title.hidden = !state.title;
            if (title.textContent !== (state.title ?? "")) title.textContent = state.title ?? "";
            head.hidden = action.hidden && title.hidden;
            if (look() !== before) changed.add(bar);
        }
        for (const bar of changed) refit(bar);
    }
    function source(nav:HTMLElement, props:Props) {
        if (typeof props.tabs==="string") {
            const list = elements.get(props.tabs);
            return list?.dataset.kind==="source-list" ? list : undefined;
        }
        const all = [...root.querySelectorAll<HTMLElement>(navSelector)];
        // Of views in each other, the outermost has the tabs, or the one in its sidebar.
        const candidate = (el:HTMLElement) => (!ancestor(el) || get(el).inside==="sidebar") &&
            !all.some(n=>ancestor(n)===el && get(n).inside==="sidebar");
        if (all.find(candidate)!==nav) return;
        const lists = [...root.querySelectorAll<HostElement>("[data-kind=source-list]")];
        return lists.find(list=>ancestor(list)===nav) ?? (lists.length===1 ? lists[0] : undefined);
    }
    function tabs(nav: HTMLElement, props: Props, panes:Panes) {
        if (panes.content===panes.sidebar || root.dataset.screen==="desktop" ||
            (root.dataset.screen!=="phone" && root.clientWidth>=600)) return;
        if (props.compact!=="tabs" && props.compact!=="auto") return;
        const list = source(nav,props);
        if (!list || list.inert) return;
        const rows = hostChildren(list).filter(el=>el.dataset.kind==="source-item");
        if (rows.length<Number(get(list).count)) return;
        const entries = rows.filter(row=>!row.heading && !flag(row.itemHidden));
        const own = entries.filter(row=>!row.unavailable && !(Number(get(row).level)>0))
            .sort((a,b)=>Number(a.dataset.index)-Number(b.dataset.index));
        if (own.length<2 || own.some(row=>!get(row).label)) return;
        const more = entries.length!==own.length || own.length>5;
        if (props.compact==="auto" && (more || own.some(row=>!get(row).icon))) return;
        return {list,rows:own.slice(0,more?4:5),more};
    }
    function attach(nav:HTMLElement, back:HTMLElement, deck:HTMLElement, sendBack:()=>void, refresh:()=>void) {
        const title = document.createElement("strong");
        title.className = "byo-nav-title";
        const strip = document.createElement("nav");
        strip.className = "byo-bottom-tabs";
        strip.setAttribute("aria-label","Sections");
        deck.before(title,strip);
        let showMore = false, hadTabs = false, signature = "";
        let choice = 0;
        let local = false;
        function goBack() {
            if (!local) return sendBack();
            showMore = get(nav).first!=="content";
            refresh();
        }
        function project(base:Panes):Panes {
            const props = get(nav);
            const model = tabs(nav,props,base);
            strip.hidden = !model;
            let panes = base;
            local = false;
            if (model) {
                const {list,rows,more} = model;
                const selected = list.dataset.selected ?? "";
                const shown = rows.some(row=>row.dataset.index===selected);
                local = !["sidebar","content"].includes(String(props.panes));
                const latest = choices.get(list) ?? 0;
                if (choice!==latest) showMore=false;
                choice=latest;
                const sidebar = local ? showMore || !selected : base.sidebar;
                const back = props.first==="content" ? sidebar && !!selected : !sidebar && !shown;
                // Tabs are next to each other. Only what More has comes from the side.
                panes = {sidebar,content:!sidebar,back,still:shown};
                if (!hadTabs && !local && sidebar && shown)
                    queueMicrotask(()=>{ if (list.isConnected && !strip.hidden && list.dataset.selected===selected) list.selectRow?.(selected); });
                hadTabs = true;
                const entries = rows.map(row=>{
                    const p = get(row);
                    return {index:row.dataset.index!,label:p.label!,icon:p.icon || "sf:circle.fill fd:folder",
                        badge:p.badge || (p.count==="0" ? "" : p.count),count:!p.badge};
                });
                if (more) entries.push({index:"",label:"More",icon:"sf:ellipsis.circle sf:ellipsis fd:view-more",badge:"",count:false});
                const key = JSON.stringify(entries);
                if (signature!==key) {
                    signature=key;
                    strip.replaceChildren(...entries.map(item=>{
                        const button=document.createElement("button");
                        button.type="button";
                        button.value=item.index;
                        button.append(icon(item.icon));
                        const text=document.createElement("span");
                        text.textContent=item.label;
                        button.append(text);
                        if (item.badge) {
                            const badge=document.createElement("small");
                            badge.textContent=item.badge;
                            badge.toggleAttribute("data-count",item.count);
                            button.append(badge);
                        }
                        return button;
                    }));
                }
                for (const button of strip.querySelectorAll("button")) {
                    const active=button.value ? !sidebar && button.value===selected : sidebar || !shown;
                    button.setAttribute("aria-current",active?"page":"false");
                    button.onclick=()=>{
                        if (button.value) {
                            showMore=false;
                            list.selectRow?.(button.value);
                        } else if (local) showMore=true;
                        else if (!sidebar) sendBack();
                        refresh();
                    };
                }
            } else {
                showMore=false;
            }
            states.set(nav,{panes,back,title});
            return panes;
        }
        return {project,goBack,dispose:()=>states.delete(nav)};
    }
    return {attach,headings,chosen:(list:HTMLElement)=>choices.set(list,(choices.get(list)??0)+1),update:(el:HTMLElement,node:RenderNode)=>data.set(el,node.props)};
}
