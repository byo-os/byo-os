//! What is drawn around a page for what it wants to know, so that it looks the same everywhere.

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, flag_if};

use crate::asks::Ask;
use crate::wire::Value;

/// What a field of a page is for, as `input-purpose` says it. `ime` is the `InputMethodState` of the engine, with the
/// `inputmode` of the field. It is empty for ordinary text, and if the page has no field.
pub fn purpose(ime: &Value) -> &'static str {
    if !ime.get("is_enabled").flag() {
        return "";
    }
    if ime.get("is_sensitive").flag() {
        return "password";
    }
    match &*ime.get("input_mode").text() {
        "Telephone" => "tel",
        "URL" => "url",
        "Email" => "email",
        "Numeric" => "numeric",
        "Decimal" => "decimal",
        "Search" => "search",
        // `None` is for pages with keys of their own, which not all of them have.
        _ => "",
    }
}

/// What a page is told about. Input methods only see those that take text. A finger scrolls it.
pub fn input(takes_text: bool, purpose: &'static str) -> Vec<Prop> {
    let mut events = String::from(
        "pointerdown,pointerup,pointercancel,pointermove,pointerleave,scroll,pinch,keydown,keyup,focus,blur",
    );
    if takes_text {
        events += ",textinput,composition";
    }
    let purpose = match purpose {
        "" => Prop::remove("input-purpose"),
        purpose => val("input-purpose", purpose),
    };
    vec![
        val("events", events),
        val("touch-action", "scroll"),
        purpose,
    ]
}

/// What is in the card in front of the page `t`: `field-0-t` for what is typed, and buttons such as `say-yes-t`.
/// `prefix` is what these IDs begin with.
pub fn card(prefix: &str, t: u64, url: &str, ask: &Ask, page: &mut Page) {
    let id = |name: &str| format!("{prefix}{name}-{t}");
    let class = "w-[380px] max-w-full flex-col gap-3 p-4 skin-prompt";
    let props = [
        val("class", class),
        val("events", "keydown"),
        flag("focusable"),
    ];
    page.put_with("view", &id("card"), &props, |page| {
        let class = "text-sm font-semibold text-fg w-full break-words";
        page.text(&id("card-title"), &ask.title(url), class);
        let body = byo_kit::page::cut(&ask.body(), 1500);
        if !body.is_empty() {
            // Lines are a part of what it says.
            let class = "min-h-0 max-h-[240px] -mx-4";
            page.scroll(&id("card-body"), class, "flex-col px-4", |page| {
                for (i, line) in body.lines().enumerate() {
                    let line = if line.is_empty() { " " } else { line };
                    let class = "text-sm text-fg-muted w-full break-words";
                    page.text(&id(&format!("card-line-{i}")), line, class);
                }
            });
        }
        for (i, (hint, value, is_secret)) in ask.fields().into_iter().enumerate() {
            let mut props = vec![
                val("default-value", value),
                val("placeholder", hint),
                val("spelling", "off"),
                val("events", "input,change"),
                val("class", "w-full"),
            ];
            props.extend(is_secret.then(|| val("purpose", "password")));
            page.put("text-field", &id(&format!("field-{i}")), &props);
        }
        let class = "w-full flex-row justify-end gap-buttons pt-1";
        page.view(&id("card-buttons"), class, |page| {
            for (name, label, variant) in ask.buttons() {
                let props = [val("label", label), val("variant", variant)];
                page.put("button", &id(&format!("say-{name}")), &props);
            }
        });
    });
}

/// The items of a `select`, as `option-5-t`. Groups are titles that can't be chosen.
pub fn options(prefix: &str, t: u64, items: &[Value], page: &mut Page) {
    let option = |option: &Value, page: &mut Page| {
        let label = option.get("label").text();
        let label = if label.trim().is_empty() {
            option.get("value").text()
        } else {
            label
        };
        let mut props = vec![val(
            "label",
            if label.is_empty() { " ".into() } else { label },
        )];
        if option.get("selected").flag() {
            props.extend([val("type", "radio"), flag("checked")]);
        } else if option.get("highlighted").exists() {
            props.push(val("type", "normal"));
        } else {
            props.push(val("type", "radio"));
        }
        flag_if(&mut props, "disabled", option.get("disabled").flag());
        let id = format!("{prefix}option-{}-{t}", option.get("id").id());
        page.put("menu-item", &id, &props);
    };
    for (i, item) in items.iter().enumerate() {
        match item {
            Value::Variant(1, group) => {
                let props = [val("label", group.get("label").text()), flag("disabled")];
                page.put("menu-item", &format!("{prefix}group-{i}-{t}"), &props);
                let options = group.get("items").list().iter();
                options.for_each(|o| option(o, page));
            }
            Value::Variant(2, _) => page.put(
                "menu-item",
                &format!("{prefix}rule-{i}-{t}"),
                &[val("type", "separator")],
            ),
            Value::Variant(_, one) => option(one, page),
            _ => {}
        }
    }
}
