use base64::{Engine as _, engine::general_purpose::STANDARD};
use entry_web_app::{
    Url,
    fetch::{Found, plain},
    manifest::{Manifest, sort},
    store::Store,
};
use serde_json::{Value, json};

fn candidate(input: &Value, page: &Url) -> Found {
    let parsed = (|| {
        let source = Url::parse(input["source"].as_str()?)?;
        let data = input["manifest"].as_str()?;
        if !source.is_safe() || data.len() > 1 << 20 {
            return None;
        }
        Manifest::parse(data.as_bytes(), &source, page)
    })();
    let is_app = parsed.is_some();
    let mut manifest = parsed.unwrap_or_else(|| {
        plain(
            page,
            input["title"]
                .as_str()
                .or_else(|| input["name"].as_str())
                .unwrap_or_default(),
        )
    });
    // Installing a launch target does not grant file or protocol handling.
    manifest.handlers = Default::default();
    sort(&mut manifest.icons, 256);
    let icon = input["png"]
        .as_str()
        .filter(|text| text.len() <= 512 * 1024)
        .and_then(|text| STANDARD.decode(text).ok())
        .filter(|bytes| bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
    Found {
        manifest,
        is_app,
        icon,
    }
}

pub fn request(input: &Value) -> Option<Vec<u8>> {
    let store = Store::of_user();
    let url = || Url::parse(input["url"].as_str()?);
    let result = match input["site"].as_str()? {
        "scope" => json!({"inside":url()?.is_within(&Url::parse(input["scope"].as_str()?)?)}),
        "list" => {
            let folder = byo_kit::folders::data().join("byo-os/web-apps");
            let mut sites = vec![];
            if let Ok(entries) = std::fs::read_dir(folder) {
                for entry in entries.flatten() {
                    if let Some(app) = entry.file_name().to_str().and_then(|id| store.load(id)) {
                        sites
                            .push(json!({"id":app.id,"name":app.name,"url":app.start.to_string(),"icon":entry.path().join("icon.png")}));
                    }
                }
            }
            json!({"sites":sites})
        }
        "preview" | "install" => {
            let page = url()?;
            if !page.is_safe() {
                return None;
            }
            let found = candidate(input, &page);
            if input["site"] == "preview" {
                let info = &found.manifest;
                let icons: Vec<_> = info
                    .icons
                    .iter()
                    .filter(|icon| icon.url.is_safe())
                    .take(4)
                    .map(|icon| icon.url.to_string())
                    .collect();
                let existing = store.of(info);
                return serde_json::to_vec(&json!({
                    "name":existing.as_ref().map_or(&info.name, |app| &app.name),
                    "start":existing.as_ref().map_or(&info.start, |app| &app.start).to_string(),
                    "installed":existing.map(|app| app.id), "icons":icons
                }))
                .ok();
            }
            let name = input["name"].as_str()?;
            // A shortcut must never overwrite an existing manifest, its
            // handlers or its icon when the start address is the same.
            if let Some(app) = store.of(&found.manifest) {
                json!({"id":app.id})
            } else {
                match store.install(&found, name) {
                    Ok(app) => json!({"id":app.id}),
                    Err(error) => json!({"error":error.to_string()}),
                }
            }
        }
        _ => return None,
    };
    serde_json::to_vec(&result).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn manifest_start_scope_and_fallback() {
        let page = Url::parse("https://orchard.invalid/a").unwrap();
        let mut input = json!({"source":"https://orchard.invalid/apps/site.json","title":"Tree","manifest":r#"{"name":"Pear","start_url":"home","scope":"./","display":"standalone"}"#});
        let found = candidate(&input, &page);
        assert!(found.is_app);
        assert_eq!(
            found.manifest.start.to_string(),
            "https://orchard.invalid/apps/home"
        );
        assert_eq!(
            found.manifest.scope.to_string(),
            "https://orchard.invalid/apps/"
        );
        assert_eq!(found.manifest.display.name(), "standalone");
        input["manifest"] = json!(r#"{"name":"Pear","start_url":"https://different.invalid/"}"#);
        assert_eq!(candidate(&input, &page).manifest.start, page);
        input["manifest"] = json!("broken");
        assert_eq!(candidate(&input, &page).manifest.name, "Tree");
        assert!(request(&json!({"site":"preview","url":"http://orchard.invalid/"})).is_none());
    }

    #[test]
    fn scope_uses_parsed_origins_and_paths() {
        for (url, inside) in [
            ("https://example.invalid/app/start", true),
            ("https://example.invalid/other", false),
            ("https://example.invalid.example/app/", false),
        ] {
            let bytes =
                request(&json!({"site":"scope","url":url,"scope":"https://example.invalid/app/"}))
                    .unwrap();
            assert_eq!(
                serde_json::from_slice::<Value>(&bytes).unwrap()["inside"],
                inside
            );
        }
    }
}
