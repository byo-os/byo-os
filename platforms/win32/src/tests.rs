//! Exercise real HWND notifications on Windows or on Wine with a display.
use super::*;

fn widget(host: &Host, id: &str, part: usize) -> HWND {
    host.widgets[&(id.into(), part)].handle
}

fn dispatch(host: &mut Host, app: &mut gallery::App, send: impl FnOnce()) {
    QUEUE.set(Some(vec![]));
    send();
    let pending = QUEUE.take().unwrap();
    assert!(!pending.is_empty());
    for notice in pending {
        assert!(host.handle(notice, &mut |e| app.update(e)));
    }
}

fn click(host: &mut Host, app: &mut gallery::App, id: &str, part: usize) {
    let handle = widget(host, id, part);
    dispatch(host, app, || unsafe {
        SendMessageW(handle, BM_CLICK, 0, 0);
    });
}

#[test]
fn gallery_round_trip() {
    register();
    let mut host = Host::new(false);
    let mut app = gallery::App::default();
    host.runtime.apply(&app.start());
    host.render();
    let main = host.windows["gallery"];
    let job = widget(&host, "job", 0);
    let review = widget(&host, "review", 0);
    unsafe {
        dispatch(&mut host, &mut app, || {
            SetWindowTextW(job, w!(""));
        });
        assert_eq!(IsWindowEnabled(review), 0);
        dispatch(&mut host, &mut app, || {
            SetWindowTextW(job, w!("Expedition 水"));
        });
        let paper = widget(&host, "paper", 0);
        dispatch(&mut host, &mut app, || {
            SendMessageW(paper, CB_SETCURSEL, 2, 0);
            SendMessageW(
                main,
                WM_COMMAND,
                (CBN_SELCHANGE as usize) << 16,
                paper as isize,
            );
        });
        let slider = widget(&host, "scaling-value", 0);
        dispatch(&mut host, &mut app, || {
            SendMessageW(slider, TBM_SETPOS, 1, 6);
            SendMessageW(main, WM_HSCROLL, 0, slider as isize);
        });
        for (id, part) in [("quality", 2), ("ink", 1), ("copies", 2), ("cover", 0)] {
            click(&mut host, &mut app, id, part);
        }
        assert_eq!(
            caption(widget(&host, "sheets", 0)),
            "35 of 48 sheets needed"
        );
        click(&mut host, &mut app, "duplex", 0);
        assert_eq!(caption(widget(&host, "sheets", 0)), "Add 17 more sheets");
        assert_eq!(IsWindowEnabled(review), 0);
        click(&mut host, &mut app, "duplex", 0);
        click(&mut host, &mut app, "review", 0);
        assert_eq!(IsWindowEnabled(main), 0);
        assert_eq!(GetWindow(host.windows["preview"], GW_OWNER), main);
        assert_eq!(caption(widget(&host, "document", 0)), "Expedition 水");
        assert!(caption(widget(&host, "summary", 0)).contains("80%"));
        assert_eq!(
            caption(widget(&host, "choices", 0)),
            "A5  ·  best  ·  grayscale"
        );
        click(&mut host, &mut app, "done", 0);
        assert_eq!(host.windows.len(), 1);
        assert_ne!(IsWindowEnabled(main), 0);
        click(&mut host, &mut app, "reset", 0);
        assert_eq!(caption(job), "Coastal field guide");
        assert_eq!(
            caption(widget(&host, "sheets", 0)),
            "24 of 48 sheets needed"
        );
        let mut before = RECT::default();
        GetWindowRect(job, &mut before);
        SetWindowPos(
            main,
            null_mut(),
            0,
            0,
            before.right - before.left + 300,
            780,
            SWP_NOZORDER | SWP_NOMOVE,
        );
        host.render();
        let mut after = RECT::default();
        GetWindowRect(job, &mut after);
        assert!(after.right > before.right);
        assert_eq!(job, widget(&host, "job", 0));
    }
}

fn resize(window: HWND, width: i32, height: i32) {
    unsafe {
        SetWindowPos(
            window,
            null_mut(),
            0,
            0,
            width,
            height,
            SWP_NOZORDER | SWP_NOMOVE,
        );
    }
}

#[test]
fn independent_routes_survive_resize_and_back() {
    register();
    let mut app = trails::App;
    let mut host = Host::new(false);
    let initial =
        byo_runtime::links::launch(app.start(), "/ridge?tips=gear", |e| app.update(e)).unwrap();
    host.runtime.apply(&initial);
    host.render();
    let main = host.windows["guide"];
    assert_eq!(caption(widget(&host, "ridge", 0)), "Sunset Ridge");
    assert_eq!(caption(widget(&host, "name", 0)), "Sunset Ridge");
    resize(main, 380, 580);
    host.render();
    assert!(!host.widgets.contains_key(&("ridge".into(), 0)));
    let back = widget(&host, "trails", 0);
    assert!(
        host.handle(Notice(main, WM_COMMAND, 0, back as isize), &mut |e| app
            .update(e))
    );
    assert!(!host.widgets.contains_key(&("name".into(), 0)));
    assert_eq!(caption(widget(&host, "ridge", 0)), "Sunset Ridge");
    assert_ne!(
        unsafe { IsWindowVisible(widget(&host, "close-gear", 0)) },
        0
    );
}

#[test]
fn virtual_rows_follow_the_viewport() {
    register();
    let mut host = Host::new(false);
    let mut app = lines::App::default();
    host.apply(app.start(), &mut |e| app.update(e));
    let h = widget(&host, "rows", 0);
    let main = host.windows["lines"];
    unsafe {
        UpdateWindow(main);
    }
    let backend = layers::backend(main);
    println!("Layers: {backend}, DPI: {}", unsafe {
        GetDpiForWindow(main)
    });
    if std::env::var("BYO_WIN32_RENDERER").as_deref() == Ok("gdi") {
        assert_eq!(backend, "GDI");
    }
    assert_eq!(unsafe { SendMessageW(h, LB_GETCOUNT, 0, 0) }, 100000);
    for first in [0, 55000, 99999] {
        unsafe {
            SendMessageW(h, LB_SETTOPINDEX, first, 0);
        }
        let range = lists::range(h).unwrap();
        let event = host.runtime.control("rows", range).unwrap();
        host.apply(app.update(event), &mut |e| app.update(e));
        let rows = host.runtime.tree().objects_of_type("list-item");
        assert!(!rows.is_empty() && rows.len() < 40);
        assert!(rows.iter().any(|n| prop(n, "index") == first.to_string()));
        assert!(lists::range(h).is_none());
    }
    unsafe {
        SendMessageW(h, LB_SETCURSEL, 99999, 0);
    }
    host.handle(
        Notice(main, WM_COMMAND, (LBN_SELCHANGE as usize) << 16, h as isize),
        &mut |e| app.update(e),
    );
    assert!(caption(widget(&host, "status", 0)).contains("100.0%"));
    assert_eq!(unsafe { SendMessageW(h, LB_GETCURSEL, 0, 0) }, 99999);
}
