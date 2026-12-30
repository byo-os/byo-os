// Theme changes leave the mounted app and its focus, list and form state intact.
declare const themes: Record<string,string>;
function applyTheme(root: HTMLElement) {
    const params = new URLSearchParams(location.search);
    const requested = params.get("theme");
    if (requested && Object.hasOwn(themes, requested)) root.dataset.theme = requested;
    const scheme = params.get("mode");
    if (scheme === "light" || scheme === "dark") root.dataset.mode = scheme;
    if (!root.hasAttribute("data-theme-picker")) return;

    const bar = document.createElement("header");
    bar.className = "theme-picker";
    const label = document.createElement("label");
    label.append("Theme");
    const select = document.createElement("select");
    select.setAttribute("aria-label","Theme");
    for (const [key,name] of Object.entries(themes)) select.add(new Option(name,key));
    select.value = root.dataset.theme ?? "standard";
    select.onchange = () => { root.dataset.theme = select.value; };
    label.append(select);
    const mode = document.createElement("select");
    mode.setAttribute("aria-label","Color scheme");
    for (const name of ["System","Light","Dark"]) mode.add(new Option(name,name.toLowerCase()));
    mode.value = root.dataset.mode || "system";
    mode.onchange = () => { root.dataset.mode = mode.value; };
    function update() {
        const single = !["standard","paper"].includes(root.dataset.theme ?? "standard");
        mode.disabled = single;
        mode.value = single ? "light" : root.dataset.mode || "system";
        mode.title = single ? "This theme only defines a light palette" : "";
    }
    select.addEventListener("change",update);
    update();
    bar.append(label,mode);
    root.prepend(bar);
}
