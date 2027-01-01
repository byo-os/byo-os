//! What the moon looks like tonight.

use byo::tree::ObjectTree;
use byo_kit::widgets::{self, Answers, Ask, Draw, Size, Timeline};
use byo_kit::{tr, tr_later, trn};

/// How many days there are from one new moon to the next
const MONTH: f64 = 29.530_588_853;
/// A new moon, on 6 January 2000 at 18:14
const NEW: f64 = 947_182_440.0;

#[derive(Default)]
pub struct Provider;

/// How far it is, from 0 (new) over 0.5 (full) to 1. That is right within half a day.
fn phase(time: i64) -> f64 {
    ((time as f64 - NEW) / 86_400.0 / MONTH).rem_euclid(1.0)
}

fn name(phase: f64) -> &'static str {
    const ALL: [&str; 8] = [
        tr_later!("New Moon"),
        tr_later!("Waxing Crescent"),
        tr_later!("First Quarter"),
        tr_later!("Waxing Gibbous"),
        tr_later!("Full Moon"),
        tr_later!("Waning Gibbous"),
        tr_later!("Last Quarter"),
        tr_later!("Waning Crescent"),
    ];
    ALL[(phase * 8.0).round() as usize % 8]
}

/// The moon as one sees it on the northern half of the world
fn drawing(phase: f64) -> String {
    // The edge of the light is half of an ellipse, from one end of the moon to the other.
    let wide = 46.0 * (phase * std::f64::consts::TAU).cos();
    let (side, edge) = match phase < 0.5 {
        true => (1, u8::from(wide < 0.0)),
        false => (0, u8::from(wide > 0.0)),
    };
    let wide = wide.abs();
    format!(
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 100 100' width='100' height='100'>\
         <defs><radialGradient id='l' cx='.42' cy='.38' r='.7'><stop offset='0' stop-color='#fffdf2'/><stop offset='1' stop-color='#cfcbb8'/></radialGradient>\
         <clipPath id='c'><path d='M50 4A46 46 0 0 {side} 50 96A{wide:.2} 46 0 0 {edge} 50 4Z'/></clipPath></defs>\
         <circle cx='50' cy='50' r='46' fill='#2b3050'/>\
         <g clip-path='url(#c)'><circle cx='50' cy='50' r='46' fill='url(#l)'/>\
         <g fill='#a9a592' fill-opacity='.5'><circle cx='36' cy='34' r='11'/><circle cx='58' cy='28' r='7'/><circle cx='64' cy='52' r='9'/>\
         <circle cx='40' cy='62' r='6'/><circle cx='56' cy='74' r='5'/><circle cx='26' cy='50' r='5'/></g></g></svg>"
    )
}

impl widgets::Provider for Provider {
    fn draw(&mut self, ask: &Ask, _: &ObjectTree, _: &Answers) -> Timeline {
        let class = "bg-linear-to-b from-[#0d1130] to-[#333a70]";
        let mut all = Timeline::new();
        // Every six hours for a week, so nobody has to be asked until then
        for i in 0..28 {
            let at = ask.now + i * 6 * 3600;
            let phase = phase(at);
            let light = (1.0 - (phase * std::f64::consts::TAU).cos()) / 2.0;
            let next = ((0.5 - phase).rem_euclid(1.0) * MONTH).round() as usize;
            all = all.at(at, class, |page| {
                let is_wide = ask.is(Size::Medium);
                let side = if is_wide { 104.0 } else { 74.0 };
                let class = match is_wide {
                    true => "w-full h-full flex-row items-center gap-4",
                    false => "w-full h-full flex-col justify-between",
                };
                page.view("all", class, |page| {
                    page.picture("moon", &drawing(phase), (side, side), "shrink-0");
                    page.view(
                        "words",
                        if is_wide {
                            "flex-1 min-w-0 flex-col"
                        } else {
                            "w-full flex-col"
                        },
                        |page| {
                            page.text(
                                "name",
                                name(phase),
                                "w-full truncate text-sm font-semibold text-white",
                            );
                            page.text(
                                "light",
                                &tr!(
                                    "{share} illuminated",
                                    share = byo_kit::formats::percent(light)
                                ),
                                "w-full truncate text-xs text-white/75",
                            );
                            if is_wide {
                                page.text(
                                    "next",
                                    &trn!(
                                        "Full moon in {count} day",
                                        "Full moon in {count} days",
                                        next
                                    ),
                                    "w-full mt-2 truncate text-xs text-white/75",
                                );
                            }
                        },
                    );
                });
            });
        }
        all.reload(ask.now + 6 * 86_400)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_moons() {
        // Full on 3 January 2026 at 10:03, new on 17 February 2026 at 12:01, full on 29 July 2026 at 14:36
        for (time, is) in [
            (1_767_434_580, "Full Moon"),
            (1_771_329_660, "New Moon"),
            (1_785_335_760, "Full Moon"),
        ] {
            assert_eq!(name(phase(time)), is);
        }
        for i in 0..40 {
            let svg = drawing(f64::from(i) / 40.0);
            assert!(byo_kit::icons::drawing(&svg, 100).is_some(), "{svg}");
        }
        crate::tests::all_sizes(&mut Provider, &Vec::new());
    }
}
