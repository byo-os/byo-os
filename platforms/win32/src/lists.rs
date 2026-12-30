//! LBS_NODATA allocates no Windows strings per row. Windows requests paint
//! synchronously, so cache only the supplied row text and defer BYO events.
use super::*;
use byo::tree::ObjectTree;

pub const RANGE: u32 = WM_APP + 0x410;
#[derive(Default)]
struct Rows {
    text: HashMap<u32, String>,
    requested: Option<(usize, usize)>,
    pending: bool,
    count: usize,
}
thread_local! {static LISTS:RefCell<HashMap<HWND,Rows>>=RefCell::new(HashMap::new());}

pub fn remove(h: HWND) {
    LISTS.with_borrow_mut(|all| all.remove(&h));
}

fn collect(tree: &ObjectTree, n: &Node, parts: &mut Vec<String>) {
    let value = if kind(n) == "text" {
        prop(n, "content")
    } else {
        prop(n, "label")
    };
    if !value.is_empty() {
        parts.push(value.into());
    }
    for id in &n.children {
        if let Some(child) = tree.get(id) {
            collect(tree, child, parts)
        }
    }
}

fn schedule(h: HWND) {
    LISTS.with_borrow_mut(|all| {
        if let Some(rows) = all.get_mut(&h)
            && !rows.pending
            && rows.count > 0
        {
            rows.pending = unsafe { PostMessageW(h, RANGE, 0, 0) != 0 };
        }
    });
}

pub fn refresh(h: HWND, tree: &ObjectTree, n: &Node, scale: f32) {
    let count = prop(n, "count")
        .parse::<usize>()
        .unwrap_or_default()
        .min(i32::MAX as usize);
    let height = number(n, "item-height")
        .or_else(|| number(n, "row-height"))
        .unwrap_or(32.);
    let mut text = HashMap::new();
    for row in n.children.iter().filter_map(|id| tree.get(id)) {
        if let Ok(index) = prop(row, "index").parse() {
            let mut parts = Vec::new();
            collect(tree, row, &mut parts);
            text.insert(index, parts.join("    "));
        }
    }
    LISTS.with_borrow_mut(|all| {
        let rows = all.entry(h).or_default();
        if rows.count != count {
            rows.requested = None;
        }
        rows.count = count;
        rows.text = text;
    });
    unsafe {
        SendMessageW(
            h,
            LB_SETITEMHEIGHT,
            0,
            (height * scale as f64).round().clamp(1., 255.) as isize,
        );
        if SendMessageW(h, LB_GETCOUNT, 0, 0) != count as isize {
            SendMessageW(h, LB_SETCOUNT, count, 0);
        }
        if n.props.contains_key("selected") {
            let selected = prop(n, "selected").parse::<usize>().unwrap_or(usize::MAX);
            if SendMessageW(h, LB_GETCURSEL, 0, 0) as usize != selected {
                SendMessageW(h, LB_SETCURSEL, selected, 0);
            }
        }
        InvalidateRect(h, null_mut(), 0);
    }
    schedule(h);
}

pub fn range(h: HWND) -> Option<Action> {
    let mut rect = RECT::default();
    let (first, visible) = unsafe {
        GetClientRect(h, &mut rect);
        let height = SendMessageW(h, LB_GETITEMHEIGHT, 0, 0).max(1) as usize;
        (
            SendMessageW(h, LB_GETTOPINDEX, 0, 0).max(0) as usize,
            (rect.bottom.max(0) as usize).div_ceil(height),
        )
    };
    LISTS.with_borrow_mut(|all| {
        let rows = all.get_mut(&h)?;
        rows.pending = false;
        if visible == 0 || first >= rows.count {
            return None;
        }
        let bounds = (first, (first + visible - 1).min(rows.count - 1));
        if rows.requested == Some(bounds) {
            return None;
        }
        rows.requested = Some(bounds);
        Some(Action::Range(bounds.0, bounds.1))
    })
}

pub fn draw(item: &DRAWITEMSTRUCT) {
    schedule(item.hwndItem);
    let mut rect = item.rcItem;
    let (bg, fg) = if item.itemState & ODS_SELECTED != 0 {
        (COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT)
    } else {
        (COLOR_WINDOW, COLOR_WINDOWTEXT)
    };
    unsafe {
        FillRect(item.hDC, &rect, GetSysColorBrush(bg));
        let saved = SaveDC(item.hDC);
        SetTextColor(item.hDC, GetSysColor(fg));
        SetBkMode(item.hDC, TRANSPARENT as i32);
        rect.left += 8;
        rect.right -= 6;
        let text = LISTS.with_borrow(|all| {
            all.get(&item.hwndItem)
                .and_then(|r| r.text.get(&item.itemID))
                .cloned()
        });
        if let Some(text) = text {
            DrawTextW(
                item.hDC,
                wide(&text).as_ptr(),
                -1,
                &mut rect,
                DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
        RestoreDC(item.hDC, saved);
        if item.itemState & ODS_FOCUS != 0 {
            DrawFocusRect(item.hDC, &item.rcItem);
        }
    }
}
