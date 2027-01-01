//! Permissions: all that someone may do on this device, in four sections.

use super::*;
use byo_kit::out::options;
use byo_kit::{tr, tr_now};
use jiff::tz::TimeZone;

/// Most people never want these for somebody else, so they are only there if someone has chosen them.
const PRIVATE: [&str; 5] = [
    "clipboard",
    "continue",
    "notifications",
    "settings",
    "agents",
];

pub(super) fn allowed(app: &Pages, to: &str) -> Vec<Part> {
    let (kind, id) = to.split_once(':').unwrap_or_default();
    let is_own = match kind {
        "group" => id == OWN,
        _ => app
            .model
            .device(id)
            .is_some_and(|d| kind == "device" && d.is_own && !d.is_shared),
    };
    let name = app.name_of_subject(to);
    let mut all = Vec::new();
    let Some(grants) = &app.grants else {
        if !app.has_no_grants {
            return all;
        }
        let note = tr!(
            "Can’t find out what is allowed. The service gave no answer that this app understands."
        );
        all.push(plain("dp-no-grants", note));
        return all;
    };
    // Only for those in which there can be some. They get what all members do until someone makes a difference.
    let children = app
        .child_grants
        .as_ref()
        .filter(|_| app.children().is_some());
    let is_different = app.is_for_children || children.is_some_and(|c| c.has_own(&app.model));
    let is_shared = kind == "group" && app.model.group(id).is_some_and(|g| g.is_shared);
    let title = match is_own {
        true if kind == "group" => tr!("What my devices may do here").to_owned(),
        true => tr!("What “{name}” may do here", name),
        false if is_shared => tr!("What members can do on my devices").to_owned(),
        false => tr!("What “{name}” may do here", name),
    };
    all.push(plain("dp-allowed-title", &title));
    let choices = card("dp-allowed", "", |page| {
        form::row("dp-allowed", tr!("New choices last"), "", page, |page| {
            let options = &options(&[
                ("0", tr!("Until changed")),
                ("1", tr!("1 hour")),
                ("24", tr!("1 day")),
                ("168", tr!("1 week")),
                ("720", tr!("30 days")),
            ]);
            form::select_as_wide("dp-lasts", options, &app.hours.to_string(), "w-40", page);
        });
        if children.is_none() {
            return;
        }
        let note = tr!("Only you decide this. The others don’t see it.");
        form::wide_row("dp-who", tr!("Who this is for"), note, page, |page| {
            if !is_different {
                return small(app, "children", tr!("Different for Children…"), page);
            }
            let props = [
                val(
                    "options",
                    options(&[("members", tr!("Members")), ("children", tr!("Children"))]),
                ),
                val(
                    "value",
                    if app.is_for_children {
                        "children"
                    } else {
                        "members"
                    },
                ),
                val("events", "change"),
            ];
            page.put("segmented", "dp-who", &props);
        });
    });
    // For one's own devices, it is how it is until someone changes it.
    if !is_own {
        all.push(choices);
    }
    let of = |feature: &Feature| match children.filter(|_| app.is_for_children) {
        Some(children) => children.of_children(feature, grants, &app.model),
        None => grants.of(feature, &app.model),
    };
    let sections = SECTIONS.iter().enumerate();
    all.extend(
        sections
            .filter_map(|(i, (title, features))| section(&of, i, tr_now!(title), features, is_own)),
    );
    if kind == "device" {
        all.extend(used(app, id));
        all.extend(refused(app, id));
        if is_own {
            all.push(card("dp-for-all", "", |page| {
                link("dp-go-allowed-own", "", tr!("For All My Devices"), "", page);
            }));
        }
    }
    all
}

fn section(
    of: &dyn Fn(&Feature) -> Grant,
    at: usize,
    title: &str,
    features: &[Feature],
    is_own: bool,
) -> Option<Part> {
    let all = features.iter().map(|f| (f, of(f)));
    let is_shown = |(feature, grant): &(&Feature, Grant)| {
        is_own
            || grant.answer != Allow::Never
            || grant.is_chosen
            || !PRIVATE.contains(&feature.name)
    };
    let all: Vec<_> = all.filter(is_shown).collect();
    if all.is_empty() {
        return None;
    }
    Some(card(&format!("dp-section-{at}"), title, |page| {
        for (feature, grant) in &all {
            let until = grant.until.map(|end| match end {
                End::Day(day) => {
                    let day = day.to_zoned(TimeZone::UTC).ok();
                    let day = day.map(|d| formats::time(&d, "%-d %B %Y"));
                    // Translators: {time} is a date or a time, such as “5 May 2027” or “tomorrow at 10:00”
                    tr!("Until {time}", time = day.unwrap_or_default())
                }
                // Translators: {time} is a date or a time, such as “5 May 2027” or “tomorrow at 10:00”
                End::At(time) => tr!("Until {time}", time = words::at(time)),
            });
            let note = until.unwrap_or_else(|| tr_now!(feature.note).to_owned());
            form::wide_row(
                &format!("dp-{}", feature.name),
                tr_now!(feature.label),
                &note,
                page,
                |page| {
                    let id = format!("dp-grant-{}", feature.name);
                    form::select_as_wide(&id, &grant.options(), grant.value(), "w-48", page);
                },
            );
        }
    }))
}

/// What this device has done here lately
fn used(app: &Pages, id: &str) -> Option<Part> {
    let all: Vec<_> = app.model.uses.iter().filter(|u| u.device == id).collect();
    if all.is_empty() {
        return None;
    }
    Some(card("dp-uses", tr!("Used recently"), |page| {
        for (i, used) in all.iter().enumerate() {
            // Newer versions may have more.
            let what = match (features::find(&used.feature), &*used.feature) {
                (Some(feature), _) => tr_now!(feature.used),
                (None, "manage") => tr!("Managed this device"),
                _ => tr!("Used something else"),
            };
            form::row(&format!("dp-use-{i}"), what, "", page, |page| {
                let ago = words::ago(app.now, used.time);
                page.text(&format!("dp-use-{i}"), &ago, MUTED);
            });
        }
    }))
}

/// What it wanted, but wasn't allowed. The numbers are those in the model.
fn refused(app: &Pages, id: &str) -> Option<Part> {
    let all = app.model.refusals.iter().enumerate();
    let all: Vec<_> = all.filter(|(_, r)| r.device == id).collect();
    if all.is_empty() {
        return None;
    }
    Some(card("dp-refusals", tr!("Not allowed"), |page| {
        for (i, refusal) in all {
            let what = features::find(&refusal.feature)
                .map_or(tr!("Something else"), |f| tr_now!(f.label));
            let note = words::ago(app.now, refusal.time);
            form::wide_row(&format!("dp-refused-{i}"), what, &note, page, |page| {
                button(
                    &format!("dp-refused-{i}"),
                    tr!("Allow…"),
                    "",
                    "sm",
                    true,
                    page,
                );
            });
        }
    }))
}
