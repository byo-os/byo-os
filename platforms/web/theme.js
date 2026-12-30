// Theme changes leave the mounted app and its focus, list and form state intact.
function applyTheme(root) {
    const params = new URLSearchParams(location.search);
    const requested = params.get("theme");
    if (Object.hasOwn(themes, requested)) root.dataset.theme = requested;
    if (["light","dark"].includes(params.get("mode"))) root.dataset.mode = params.get("mode");
    if (!root.hasAttribute("data-theme-picker")) return;

    const bar = document.createElement("header");
    bar.className = "theme-picker";
    const label = document.createElement("label");
    label.append("Theme");
    const select = document.createElement("select");
    select.setAttribute("aria-label","Theme");
    for (const [key,name] of Object.entries(themes)) select.add(new Option(name,key));
    select.value = root.dataset.theme;
    select.onchange = () => { root.dataset.theme = select.value; };
    label.append(select);
    const mode = document.createElement("select");
    mode.setAttribute("aria-label","Color scheme");
    for (const name of ["System","Light","Dark"]) mode.add(new Option(name,name.toLowerCase()));
    mode.value = root.dataset.mode || "system";
    mode.onchange = () => { root.dataset.mode = mode.value; };
    function update() {
        const single = !["standard","paper"].includes(root.dataset.theme);
        mode.disabled = single;
        mode.value = single ? "light" : root.dataset.mode || "system";
        mode.title = single ? "This theme only defines a light palette" : "";
    }
    select.addEventListener("change",update);
    update();
    bar.append(label,mode);
    root.prepend(bar);
}
