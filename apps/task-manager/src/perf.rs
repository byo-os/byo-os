//! How busy the computer is: the pages Performance, and what is above the list on Energy.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::objects::Object;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts};
use byo_kit::{formats, tr, tr_now, trc};

use crate::gpu::{self, Gpu};
use crate::groups::local;
use crate::history::{Counter, History, missed};
use crate::machine::{Disk, Fact, Network};
use crate::plot::{self, Color, Graph, POINTS, Pictures, Size};
use crate::power::{self, Awake, Power, Source, describe_watts};
use crate::sampler::Sample;
use crate::words::{describe_duration, describe_part, describe_rate, describe_size, scale_for};

/// Less than that isn't worth a graph that fills everything.
const LEAST_RATE: f64 = 100_000.0;

/// The same for watts
const LEAST_POWER: f64 = 5.0;

/// How large the graphs in the list are
const SMALL: Size = Size {
    width: 60.0,
    height: 36.0,
    scale: 2.0,
};

/// Each has a color of its own, which can be seen on dark and light.
const CPU: Color = [43, 140, 207];
const MEMORY: Color = [154, 92, 208];
const DISK: Color = [76, 154, 42];
const NETWORK: Color = [197, 116, 31];
const GPU: Color = [208, 80, 138];
const POWER: Color = [26, 156, 140];

/// Something that is there as long as the computer has it
struct Track {
    counters: [Counter; 3],
    histories: [History; 3],
}

impl Default for Track {
    fn default() -> Self {
        let new = || History::new(POINTS);
        Self {
            counters: Default::default(),
            histories: [new(), new(), new()],
        }
    }
}

impl Track {
    /// What was counted, which becomes how much there is each second
    fn count(&mut self, now: Instant, totals: [Option<u64>; 3]) {
        let all = self.counters.iter_mut().zip(&mut self.histories);
        for ((counter, history), total) in all.zip(totals) {
            history.push(total.and_then(|t| counter.rate(now, t)));
        }
    }
}

pub struct Performance {
    last: Option<Sample>,
    cpu: History,
    cores: Vec<History>,
    memory: History,
    swap: History,
    /// Disks and networks, by their IDs here
    tracks: HashMap<String, Track>,
    /// When they were read, how busy they are, and how much memory they use
    gpus: Option<(Instant, Vec<Gpu>)>,
    gpu_histories: Vec<[History; 2]>,
    power: Option<(Instant, Power)>,
    power_history: History,
    level_history: History,

    /// The ID of what is shown, and whether each core has a graph
    chosen: String,
    pub each_core: bool,
    /// How large the views for graphs are
    sizes: HashMap<String, Size>,
    is_framed: bool,
    side: Parts,
    main: Parts,
    /// What the list has as chosen. It only looks at something new.
    is_told_again: bool,
}

/// One graph, or one for each core
struct Chart<'a> {
    /// What it is about and what is at its top
    label: String,
    top: String,
    graph: Graph<'a>,
    cores: Option<&'a [History]>,
}

/// One of the list
struct Resource<'a> {
    id: String,
    color: Color,
    name: String,
    /// What it is
    model: String,
    /// The line below its name in the list
    value: String,
    charts: Vec<Chart<'a>>,
    /// What changes, in large
    figures: Vec<Fact>,
    /// What doesn't
    facts: Vec<Fact>,
}

fn percent(value: Option<f64>) -> String {
    value.map_or("–".to_owned(), |v| formats::percent(v / 100.0))
}

fn rate(value: Option<f64>) -> String {
    value.map_or("–".to_owned(), describe_rate)
}

fn figure(label: &str, value: impl Into<String>) -> Fact {
    (label.to_owned(), value.into())
}

fn in_percent<'a>(label: &str, history: &'a History) -> Chart<'a> {
    Chart {
        label: label.to_owned(),
        top: formats::percent(1.0),
        graph: Graph {
            lines: vec![history],
            top: 100.0,
        },
        cores: None,
    }
}

/// With a round number at the top that everything fits below
fn fitting<'a>(
    label: &str,
    lines: Vec<&'a History>,
    least: f64,
    show: impl Fn(f64) -> String,
) -> Chart<'a> {
    let most = lines.iter().map(|l| l.most()).fold(0.0, f64::max);
    let top = scale_for(most, least);
    Chart {
        label: label.to_owned(),
        top: show(top),
        graph: Graph { lines, top },
        cores: None,
    }
}

fn describe_speed(megahertz: u64) -> String {
    tr!(
        "{number} GHz",
        number = formats::fixed(megahertz as f64 / 1000.0, 2)
    )
}

/// Names of devices can have anything in them.
fn id_of(start: &str, name: &str) -> String {
    let clean = |c: char| if c.is_ascii_alphanumeric() { c } else { '_' };
    format!("{start}-{}", name.chars().map(clean).collect::<String>())
}

/// If there are several, one has to know which one it is.
fn number_if(name: &str, index: usize, count: usize) -> String {
    match count {
        1 => name.to_owned(),
        // Translators: such as “Disk 0”
        _ => tr!("{name} {number}", name, number = index),
    }
}

impl Default for Performance {
    fn default() -> Self {
        let new = || History::new(POINTS);
        Self {
            last: None,
            cpu: new(),
            cores: Vec::new(),
            memory: new(),
            swap: new(),
            tracks: HashMap::new(),
            gpus: None,
            gpu_histories: Vec::new(),
            power: None,
            power_history: new(),
            level_history: new(),
            chosen: "cpu".to_owned(),
            each_core: false,
            sizes: HashMap::new(),
            is_framed: false,
            side: Parts::default(),
            main: Parts::default(),
            is_told_again: false,
        }
    }
}

impl Performance {
    pub fn sample(&self) -> Option<&Sample> {
        self.last.as_ref()
    }

    pub fn learn_gpus(&mut self, gpus: Vec<Gpu>, now: Instant) {
        self.gpus = (!gpus.is_empty()).then_some((now, gpus));
    }

    pub fn learn_power(&mut self, power: Power, now: Instant) {
        self.power = Some((now, power));
    }

    /// What was measured lately
    fn fresh<T>(of: &Option<(Instant, T)>, now: Instant, most: Duration) -> Option<&T> {
        let (at, value) = of.as_ref()?;
        (now.saturating_duration_since(*at) < most).then_some(value)
    }

    fn histories(&mut self) -> impl Iterator<Item = &mut History> {
        let single = [
            &mut self.cpu,
            &mut self.memory,
            &mut self.swap,
            &mut self.power_history,
            &mut self.level_history,
        ];
        let tracks = self.tracks.values_mut();
        let all = single.into_iter().chain(&mut self.cores);
        all.chain(self.gpu_histories.iter_mut().flatten())
            .chain(tracks.flat_map(|t| &mut t.histories))
    }

    pub fn learn(&mut self, sample: Sample) {
        let time = self
            .last
            .as_ref()
            .map(|l| sample.at.saturating_duration_since(l.at));
        if self.cores.len() != sample.cores.len() {
            self.cores = vec![History::new(POINTS); sample.cores.len()];
        }
        // They are still there if nobody asks for them at the moment.
        if let Some((_, gpus)) = &self.gpus {
            let new = || [History::new(POINTS), History::new(POINTS)];
            self.gpu_histories.resize_with(gpus.len(), new);
        }
        let gap = time.map_or(0, missed);
        if gap > 0 {
            self.histories().for_each(|h| h.skip(gap));
        }
        self.cpu.push(Some(sample.cpu));
        for (history, busy) in self.cores.iter_mut().zip(&sample.cores) {
            history.push(Some(*busy));
        }
        self.memory.push(Some(sample.memory.0 as f64));
        self.swap.push(Some(sample.swap.0 as f64));
        self.learn_tracks(&sample);

        let gpus = Self::fresh(&self.gpus, sample.at, gpu::FRESH);
        for (i, [load, memory]) in self.gpu_histories.iter_mut().enumerate() {
            let gpu = gpus.and_then(|all| all.get(i));
            load.push(gpu.and_then(|g| g.load));
            memory.push(gpu.and_then(|g| g.memory.map(|(used, _)| used).or(g.shared)));
        }
        let power = Self::fresh(&self.power, sample.at, power::FRESH);
        let used = power.and_then(|p| p.used).map(|(watts, _)| watts);
        let level = power.and_then(|p| p.battery.as_ref()).map(|b| b.level);
        self.power_history.push(used);
        self.level_history.push(level);
        self.last = Some(sample);
    }

    fn learn_tracks(&mut self, sample: &Sample) {
        let disks = sample.disks.iter().map(|d| {
            let totals = [d.busy, Some(d.read), Some(d.written)];
            (id_of("disk", &d.name), totals)
        });
        let networks = sample.networks.iter().map(|n| {
            let totals = [Some(n.received), Some(n.sent), None];
            (id_of("network", &n.name), totals)
        });
        let all: HashMap<String, _> = disks.chain(networks).collect();
        self.tracks.retain(|id, _| all.contains_key(id));
        for (id, totals) in all {
            let track = self.tracks.entry(id).or_default();
            track.count(sample.at, totals);
        }
    }

    // -- What there is ------------------------------------------------------------

    fn resources(&self) -> Vec<Resource<'_>> {
        let Some(sample) = &self.last else {
            return Vec::new();
        };
        let mut all = vec![self.cpu(sample), self.memory(sample)];
        let count = sample.disks.len();
        for (i, disk) in sample.disks.iter().enumerate() {
            all.extend(self.disk(disk, &number_if(tr!("Disk"), i, count)));
        }
        let networks = sample.networks.iter();
        all.extend(networks.filter_map(|n| self.network(n)));
        if let Some((_, gpus)) = &self.gpus {
            let histories = gpus.iter().zip(&self.gpu_histories);
            for (i, (gpu, histories)) in histories.enumerate() {
                let name = number_if(tr!("GPU"), i, gpus.len());
                all.push(graphics(gpu, histories, format!("gpu-{i}"), name));
            }
        }
        all.extend(self.energy());
        all
    }

    fn cpu<'a>(&'a self, sample: &Sample) -> Resource<'a> {
        let speed = (sample.speed > 0).then(|| describe_speed(sample.speed));
        let mut figures = vec![figure(tr!("Utilization"), percent(Some(sample.cpu)))];
        figures.extend(speed.clone().map(|s| figure(tr!("Speed"), s)));
        if let Some((processes, threads)) = sample.counts {
            figures.push(figure(tr!("Processes"), processes.to_string()));
            // Translators: Parts of processes that run at the same time
            figures.push(figure(tr!("Threads"), threads.to_string()));
        }
        figures.push(figure(tr!("Uptime"), describe_duration(sample.uptime)));
        let mut chart = in_percent(tr!("Utilization (%)"), &self.cpu);
        if self.each_core {
            chart.label = tr!("Utilization per core (%)").to_owned();
            chart.cores = Some(&self.cores);
        }
        let used = percent(Some(sample.cpu));
        Resource {
            id: "cpu".to_owned(),
            color: CPU,
            name: "CPU".to_owned(),
            model: sample.chip.name.clone(),
            value: match speed {
                Some(speed) => format!("{used}  {speed}"),
                None => used,
            },
            charts: vec![chart],
            figures,
            facts: sample.chip.facts.clone(),
        }
    }

    fn memory<'a>(&'a self, sample: &Sample) -> Resource<'a> {
        let (used, total) = (sample.memory.0 as f64, sample.memory.1 as f64);
        let share = percent((total > 0.0).then_some(used / total * 100.0));
        let show = |label: &str, history: &'a History, total: f64| Chart {
            label: label.to_owned(),
            top: describe_size(total),
            graph: Graph {
                lines: vec![history],
                top: total.max(1.0),
            },
            cores: None,
        };
        // Translators: How much memory is used
        let mut charts = vec![show(trc!("memory", "In use"), &self.memory, total)];
        // Translators: How much memory is used
        let mut figures = vec![figure(trc!("memory", "In use"), describe_size(used))];
        figures.extend(sample.facts.iter().cloned());
        let mut facts = Vec::new();
        let (swapped, swap) = (sample.swap.0 as f64, sample.swap.1 as f64);
        if swap > 0.0 {
            // Translators: Space on a disk that is used when memory is full
            charts.push(show(tr!("Swap"), &self.swap, swap));
            // Translators: Space on a disk that is used when memory is full
            facts.push(figure(tr!("Swap"), describe_part(swapped, swap)));
        }
        Resource {
            id: "memory".to_owned(),
            color: MEMORY,
            name: tr!("Memory").to_owned(),
            model: describe_size(total),
            value: format!("{} ({share})", describe_part(used, total)),
            charts,
            figures,
            facts,
        }
    }

    fn disk<'a>(&'a self, disk: &Disk, name: &str) -> Option<Resource<'a>> {
        let id = id_of("disk", &disk.name);
        let [busy, read, written] = &self.tracks.get(&id)?.histories;
        // It counts the milliseconds of each second.
        let share = busy.last().map(|b| (b / 10.0).min(100.0));
        let rates = tr!("Read (solid), written (dashed)");
        let mut charts = vec![fitting(
            rates,
            vec![read, written],
            LEAST_RATE,
            describe_rate,
        )];
        let mut figures = Vec::new();
        if disk.busy.is_some() {
            let chart = Chart {
                graph: Graph {
                    lines: vec![busy],
                    top: 1000.0,
                },
                ..in_percent(tr!("Active time (%)"), busy)
            };
            charts.insert(0, chart);
            figures.push(figure(tr!("Active time"), percent(share)));
        }
        figures.push(figure(trc!("bytes", "Read"), rate(read.last())));
        figures.push(figure(trc!("bytes", "Written"), rate(written.last())));
        let facts = [
            (tr!("Capacity"), describe_size(disk.size as f64)),
            (tr!("Kind"), disk.kind.clone()),
            (tr!("Read since startup"), describe_size(disk.read as f64)),
            (
                tr!("Written since startup"),
                describe_size(disk.written as f64),
            ),
        ];
        let sum = read.last().zip(written.last()).map(|(a, b)| a + b);
        let model = match disk.model.is_empty() {
            true => disk.name.clone(),
            false => disk.model.clone(),
        };
        Some(Resource {
            id,
            color: DISK,
            name: match disk.mount.is_empty() {
                true => name.to_owned(),
                false => format!("{name} ({})", disk.mount),
            },
            model,
            value: match share {
                Some(share) => format!("{}  {}", percent(Some(share)), rate(sum)),
                None => rate(sum),
            },
            charts,
            figures,
            facts: filled(facts),
        })
    }

    fn network<'a>(&'a self, network: &Network) -> Option<Resource<'a>> {
        let id = id_of("network", &network.name);
        let [received, sent, _] = &self.tracks.get(&id)?.histories;
        let label = tr!("Received (solid), sent (dashed)");
        let chart = fitting(label, vec![received, sent], LEAST_RATE, describe_rate);
        let facts = [
            // Translators: A network interface, such as eth0
            (tr!("Interface"), network.name.clone()),
            (tr!("Addresses"), network.addresses.join("\n")),
            (tr!("MAC address"), network.hardware.clone()),
            (
                tr!("Total received"),
                describe_size(network.received as f64),
            ),
            (tr!("Total sent"), describe_size(network.sent as f64)),
        ];
        Some(Resource {
            id,
            color: NETWORK,
            name: network.kind.to_owned(),
            model: network.name.clone(),
            value: format!("↓ {}  ↑ {}", rate(received.last()), rate(sent.last())),
            charts: vec![chart],
            figures: vec![
                figure(trc!("bytes", "Received"), rate(received.last())),
                figure(trc!("bytes", "Sent"), rate(sent.last())),
            ],
            facts: filled(facts),
        })
    }

    /// Only if anyone knows something about it
    fn energy(&self) -> Option<Resource<'_>> {
        let (_, power) = self.power.as_ref()?;
        let mut charts = Vec::new();
        let mut figures = Vec::new();
        let mut value = Vec::new();
        if let Some((watts, source)) = power.used {
            charts.push(self.power_chart(source));
            figures.push(figure(name_of(source), describe_watts(watts)));
            value.push(describe_watts(watts));
        }
        let mut facts = Vec::new();
        let mut model = String::new();
        if let Some(battery) = &power.battery {
            charts.push(in_percent(tr!("Charge (%)"), &self.level_history));
            let level = percent(Some(battery.level));
            // Translators: A noun: how full the battery is
            figures.push(figure(tr!("Charge"), &*level));
            value.insert(0, level);
            if let Some(charge) = battery.power.filter(|_| battery.is_charging) {
                figures.push(figure(tr!("Charging power"), describe_watts(charge)));
            }
            model = power::describe(battery);
            facts.clone_from(&battery.facts);
        }
        let name = match power.battery {
            Some(_) => tr!("Battery"),
            None => trc!("battery", "Power"),
        };
        (!charts.is_empty()).then(|| Resource {
            id: "power".to_owned(),
            color: POWER,
            name: name.to_owned(),
            model,
            value: value.join("  "),
            charts,
            figures,
            facts,
        })
    }

    fn power_chart(&self, source: Source) -> Chart<'_> {
        let lines = vec![&self.power_history];
        fitting(name_of(source), lines, LEAST_POWER, describe_watts)
    }

    // -- What people do -----------------------------------------------------------

    /// A view for a graph has another size. Returns whether it is one of ours.
    pub fn resize(&mut self, id: &str, size: Size) -> bool {
        let is_ours = id.starts_with("plot-");
        if is_ours {
            self.sizes.insert(id.to_owned(), size);
        }
        is_ours
    }

    /// Someone has chosen one in the list, or none.
    pub fn choose_at(&mut self, index: Option<usize>) {
        let resources = self.resources();
        let id = index.and_then(|i| Some(resources.get(i)?.id.clone()));
        match id {
            Some(id) => self.chosen = id,
            // There is always one. The list has to hear something new for that.
            None => self.is_told_again = !self.is_told_again,
        }
    }

    pub fn choose(&mut self, id: &str) {
        id.clone_into(&mut self.chosen);
    }

    pub fn shows_cpu(&self) -> bool {
        self.chosen == "cpu"
    }

    // -- Drawing ------------------------------------------------------------------

    /// Where it was is gone, with its graphs.
    pub fn redraw(&mut self) {
        self.is_framed = false;
        self.sizes.clear();
        self.side.clear();
        self.main.clear();
    }

    /// Everything is in the view `parent`.
    pub fn draw(&mut self, parent: &str, pictures: &mut Pictures, page: &mut Page) {
        if !self.is_framed {
            page.patch_with("view", parent, draw_frame);
            self.is_framed = true;
        }
        let has_chosen = self.resources().iter().any(|r| r.id == self.chosen);
        if !has_chosen {
            "cpu".clone_into(&mut self.chosen);
        }
        // They are changed while the rest looks at what there is.
        let mut side = std::mem::take(&mut self.side);
        let mut main = std::mem::take(&mut self.main);
        let resources = self.resources();
        let index = resources.iter().position(|r| r.id == self.chosen);
        if let Some(index) = index {
            let again = if self.is_told_again { " " } else { "" };
            let list = [
                val("count", resources.len().to_string()),
                val("selected", format!("{index}{again}")),
            ];
            page.patch("list-view", "side", &list);
            let items = resources.iter().enumerate();
            let items = items.map(|(i, r)| draw_item(i, r, pictures)).collect();
            side.update_in("list-view", "side", items, page);
            let options = resources.iter().map(|r| format!("{}={}", r.id, r.name));
            let options = options.collect::<Vec<_>>().join("\n");
            let menu = [val("options", options), val("value", &*self.chosen)];
            page.patch("select", "side-menu", &menu);
            let parts = self.draw_main(&resources[index], pictures);
            main.update("res-main", parts, page);
        }
        self.side = side;
        self.main = main;
    }

    fn draw_main(&self, resource: &Resource, pictures: &mut Pictures) -> Vec<Part> {
        let mut parts = vec![self.draw_head(resource)];
        for (i, chart) in resource.charts.iter().enumerate() {
            let height = if i == 0 { "h-64" } else { "h-28" };
            // Each has views of its own, as they can have other sizes.
            let id = format!("{}-{i}", resource.id);
            parts.push(self.draw_chart(&id, height, chart, resource.color, pictures));
        }
        parts.push(draw_facts(resource));
        parts
    }

    fn draw_head(&self, resource: &Resource) -> Part {
        let has_cores = resource.id == "cpu" && self.cores.len() > 1;
        Part::new("view", "res-head", |id, page| {
            let class = "w-full flex-row items-center justify-between gap-4 shrink-0";
            page.view(id, class, |page| {
                let class = "text-xl font-semibold text-fg whitespace-nowrap";
                page.text("res-name", &resource.name, class);
                let class = "text-sm text-fg-muted truncate min-w-0 flex-1 text-end";
                page.text("res-model", &resource.model, class);
                if has_cores {
                    let value = if self.each_core { "each" } else { "all" };
                    let props = [
                        val(
                            "options",
                            // Translators: One chart for all cores of the processor together
                            format!("all={}\neach={}", tr!("Overall"), tr!("Each core")),
                        ),
                        val("value", value),
                        val("class", "shrink-0"),
                    ];
                    page.put("segmented", "cpu-mode", &props);
                }
            });
        })
    }

    /// The view `plot-<id>` with what it is about around it. It is empty until its size is known.
    fn draw_chart(
        &self,
        id: &str,
        height: &str,
        chart: &Chart,
        color: Color,
        pictures: &mut Pictures,
    ) -> Part {
        let plot = format!("plot-{id}");
        let size = self.sizes.get(&plot).copied();
        let png = size.and_then(|size| match chart.cores {
            Some(cores) => plot::each(size, cores, color),
            None => plot::one(size, &chart.graph, color, true),
        });
        let picture = png.map(|png| pictures.put(&plot, png));
        let has_frame = chart.cores.is_none();
        Part::new("view", format!("chart-{id}"), |part, page| {
            let line = |page: &mut Page, name: &str, texts: [&str; 2]| {
                let class = "w-full flex-row justify-between gap-4 shrink-0";
                page.view(&format!("{part}-{name}"), class, |page| {
                    for (i, text) in texts.into_iter().enumerate() {
                        let class = "text-xs text-fg-muted whitespace-nowrap";
                        page.text(&format!("{part}-{name}{i}"), text, class);
                    }
                });
            };
            page.view(part, "w-full flex-col gap-1 shrink-0", |page| {
                line(page, "above", [&chart.label, &chart.top]);
                draw_plot(&plot, height, has_frame, picture, page);
                line(page, "below", ["60 seconds", "0"]);
            });
        })
    }

    /// What is above the list on the page Energy
    pub fn draw_energy(
        &self,
        note: &str,
        apps: &[&Object],
        pictures: &mut Pictures,
        page: &mut Page,
        parts: &mut Parts,
    ) {
        let power = self.power.as_ref().map(|(_, power)| power);
        let mut all = Vec::new();
        if let Some((watts, source)) = power.and_then(|p| p.used) {
            let mut chart = self.power_chart(source);
            chart.label = tr!(
                "{name}: {power}",
                name = name_of(source),
                power = describe_watts(watts)
            );
            all.push(self.draw_chart("energy", "h-20", &chart, POWER, pictures));
        }
        let battery = power.and_then(|p| p.battery.as_ref());
        let battery = battery.map(|b| {
            // Translators: {state} is such as “On battery, 2 h 10 min remaining”
            tr!(
                "{percent}, {state}",
                percent = formats::percent(b.level / 100.0),
                state = power::describe(b)
            )
        });
        let awake = power.map(|p| describe_awake(&p.awake, apps));
        let lines = [
            (tr!("Battery"), battery),
            (tr!("Preventing sleep"), awake.filter(|a| !a.is_empty())),
        ];
        for (i, (label, value)) in lines.into_iter().enumerate() {
            let Some(value) = value else {
                continue;
            };
            all.push(Part::new("view", format!("energy-{i}"), |id, page| {
                draw_fact(id, label, &value, page);
            }));
        }
        all.push(Part::new("text", "energy-note", |id, page| {
            page.text(id, note, "text-xs text-fg-muted break-words w-full");
        }));
        if let Some(why) = power.and_then(|p| p.missing) {
            all.push(Part::new("text", "energy-missing", move |id, page| {
                page.text(id, tr_now!(why), "text-xs text-fg-faint break-words w-full");
            }));
        }
        parts.update("energy-top", all, page);
    }
}

/// Without those that nobody knows
fn filled<const N: usize>(facts: [(&str, String); N]) -> Vec<Fact> {
    let facts = facts.into_iter().filter(|(_, value)| !value.is_empty());
    facts.map(|(label, v)| (label.to_owned(), v)).collect()
}

fn name_of(source: Source) -> &'static str {
    match source {
        Source::Computer => tr!("System power"),
        Source::Processor => tr!("Processor power"),
    }
}

fn graphics<'a>(
    gpu: &Gpu,
    [load, memory]: &'a [History; 2],
    id: String,
    name: String,
) -> Resource<'a> {
    let mut charts = Vec::new();
    let mut figures = Vec::new();
    if gpu.load.is_some() {
        charts.push(in_percent(tr!("Utilization (%)"), load));
        figures.push(figure(tr!("Utilization"), percent(gpu.load)));
    }
    if let Some((used, total)) = gpu.memory {
        charts.push(Chart {
            label: tr!("Memory").to_owned(),
            top: describe_size(total),
            graph: Graph {
                lines: vec![memory],
                top: total,
            },
            cores: None,
        });
        figures.push(figure(tr!("Memory"), describe_part(used, total)));
    } else if let Some(used) = gpu.shared {
        let label = tr!("Memory (shared with CPU)");
        charts.push(fitting(label, vec![memory], 1e8, describe_size));
        figures.push(figure(tr!("Memory"), describe_size(used)));
    }
    let heat = gpu
        .heat
        .map(|h| tr!("{number} °C", number = formats::number(h, 0)));
    figures.extend(heat.clone().map(|h| figure(tr!("Temperature"), h)));
    // Translators: Electrical power, such as in watts
    figures.extend(gpu.power.map(|p| figure(tr!("Power"), describe_watts(p))));
    let used = gpu.load.map(|load| percent(Some(load)));
    let value: Vec<String> = used.into_iter().chain(heat).collect();
    Resource {
        id,
        color: GPU,
        name,
        model: gpu.name.clone(),
        value: value.join("  "),
        charts,
        figures,
        facts: Vec::new(),
    }
}

/// Who does it, by the names of our apps where there is one, and why
fn describe_awake(all: &[Awake], apps: &[&Object]) -> String {
    let show = |awake: &Awake| {
        let app = apps.iter().find(|a| local(&a.id) == awake.name);
        let name = app.map_or(&*awake.name, |a| byo_kit::objects::text(a, "name"));
        match awake.why.is_empty() {
            true => name.to_owned(),
            false => format!("{name} ({})", awake.why),
        }
    };
    formats::list(&all.iter().map(show).collect::<Vec<_>>())
}

fn draw_frame(page: &mut Page) {
    let class = "w-full flex-1 min-h-0 flex flex-col md:flex-row";
    page.view("res", class, |page| {
        let class = "hidden md:flex flex-col w-60 h-full shrink-0 border-e border-line-faint";
        page.view("side-box", class, |page| {
            let props = [
                val("count", "0"),
                val("item-height", "56"),
                val("class", "w-full flex-1 min-h-0"),
            ];
            page.put("list-view", "side", &props);
        });
        // The same if there is no space for it
        page.view(
            "side-top",
            "flex md:hidden w-full shrink-0 px-4 pt-3",
            |page| {
                page.put("select", "side-menu", &[val("class", "w-full")]);
            },
        );
        let class = "flex-col gap-4 p-page pb-safe-or-page";
        page.scroll("res-main", "flex-1 min-w-0 min-h-0", class, |_| ());
    });
}

fn draw_plot(id: &str, height: &str, has_frame: bool, picture: Option<Prop>, page: &mut Page) {
    let frame = if has_frame {
        "border border-line rounded-sm overflow-clip"
    } else {
        ""
    };
    let class = format!("w-full {height} shrink-0 {frame}");
    let mut props = vec![val("class", class.trim_end()), val("events", "resize")];
    props.extend(picture);
    page.put("view", id, &props);
}

fn draw_item(index: usize, resource: &Resource, pictures: &mut Pictures) -> Part {
    let id = &resource.id;
    let graph = resource.charts.first().map(|c| &c.graph);
    let png = graph.and_then(|g| plot::one(SMALL, g, resource.color, false));
    let picture = png.map(|png| pictures.put(&format!("small-{id}"), png));
    Part::new("list-item", format!("side-{index}"), |part, page| {
        page.put_with(
            "list-item",
            part,
            &[val("index", index.to_string())],
            |page| {
                let class = "w-full h-full flex-row items-center gap-3";
                page.view(&format!("{part}-row"), class, |page| {
                    let class = "shrink-0 border border-line rounded-sm overflow-clip bg-surface";
                    let mut props = vec![
                        val("class", class),
                        val("width", SMALL.width.to_string()),
                        val("height", SMALL.height.to_string()),
                    ];
                    props.extend(picture);
                    page.put("view", &format!("{part}-plot"), &props);
                    let class = "flex-1 min-w-0 flex-col";
                    page.view(&format!("{part}-texts"), class, |page| {
                        let class = "text-sm text-fg truncate w-full";
                        page.text(&format!("{part}-name"), &resource.name, class);
                        let class = "text-xs text-fg-muted truncate w-full";
                        page.text(&format!("{part}-value"), &resource.value, class);
                    });
                });
            },
        );
    })
}

/// The large figures, and next to them or below what doesn't change
fn draw_facts(resource: &Resource) -> Part {
    Part::new("view", "res-facts", |id, page| {
        let class = "w-full flex flex-col lg:flex-row gap-x-8 gap-y-4 shrink-0";
        page.view(id, class, |page| {
            let class = "flex flex-row flex-wrap gap-x-8 gap-y-3 lg:flex-1 min-w-0";
            page.view("res-figures", class, |page| {
                for (i, (label, value)) in resource.figures.iter().enumerate() {
                    let id = format!("figure-{i}");
                    page.view(&id, "flex-col shrink-0", |page| {
                        page.text(&format!("{id}-label"), label, "text-xs text-fg-muted");
                        let class = "text-xl text-fg whitespace-nowrap";
                        page.text(&format!("{id}-value"), value, class);
                    });
                }
            });
            if !resource.facts.is_empty() {
                let class = "flex-col gap-1 min-w-0 lg:w-72 shrink-0";
                page.view("res-table", class, |page| {
                    let facts = resource.facts.iter().flat_map(|(label, value)| {
                        // Some have several, such as addresses.
                        let lines = value.lines().enumerate();
                        lines.map(move |(i, v)| (if i == 0 { &**label } else { "" }, v))
                    });
                    for (i, (label, value)) in facts.enumerate() {
                        let label = match label {
                            "" => String::new(),
                            label => format!("{label}:"),
                        };
                        draw_fact(&format!("fact-{i}"), &label, value, page);
                    }
                });
            }
        });
    })
}

fn draw_fact(id: &str, label: &str, value: &str, page: &mut Page) {
    page.view(id, "w-full shrink-0 flex-row gap-3", |page| {
        let class = "text-xs text-fg-muted w-40 shrink-0";
        page.text(&format!("{id}-label"), label, class);
        let class = "text-xs text-fg break-words flex-1 min-w-0";
        page.text(&format!("{id}-value"), value, class);
    });
}

/// What the page has to say about where the numbers come from
pub fn energy_note(is_measured: bool) -> &'static str {
    match is_measured {
        true => tr!("Measured by macOS, only for your own processes."),
        false => {
            tr!(
                "Estimated from processor and graphics use and wake-ups. 100 equals one core at full load."
            )
        }
    }
}

/// For the flags of controls
pub fn cores_item(is_on: bool) -> Vec<Prop> {
    let mut props = vec![val("type", "checkbox")];
    props.extend(is_on.then(|| flag("checked")));
    props
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::Chip;
    use crate::plot::Shared;
    use crate::power::Battery;

    fn sample(at: Instant, read: u64) -> Sample {
        let disk = Disk {
            name: "nvme0n1".into(),
            model: "Fast one".into(),
            kind: "SSD".into(),
            size: 1_000_000_000_000,
            read,
            written: 0,
            busy: Some(read / 10_000),
            mount: "/".into(),
        };
        let network = Network {
            name: "wlan0".into(),
            kind: "Wi-Fi",
            addresses: vec!["10.0.0.2".into(), "fe80::1".into()],
            ..Network::default()
        };
        let chip = Chip {
            name: "Chip 9".into(),
            facts: vec![("Sockets".into(), "1".into())],
        };
        Sample {
            at,
            chip: chip.into(),
            cpu: 25.0,
            cores: vec![50.0, 0.0],
            speed: 3400,
            counts: Some((200, 1500)),
            memory: (4_000_000_000, 16_000_000_000),
            swap: (0, 0),
            facts: vec![("Free".into(), "1.0 GB".into())],
            disks: vec![disk],
            networks: vec![network],
            uptime: 90,
            processes: None,
            is_measured: None,
        }
    }

    fn draw(all: &mut Performance) -> String {
        let mut page = Page::new(());
        let mut pictures = Pictures::new(Shared::new(std::io::sink()));
        all.draw("stage", &mut pictures, &mut page);
        String::from_utf8(page.commands).unwrap()
    }

    #[test]
    fn resources() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut all = Performance::default();
        assert!(!draw(&mut all).contains("list-item"), "nothing is known");
        all.learn(sample(start, 0));
        all.learn(sample(at(1), 6_000_000));
        let ids: Vec<_> = all.resources().into_iter().map(|r| r.id).collect();
        assert_eq!(ids, ["cpu", "memory", "disk-nvme0n1", "network-wlan0"]);
        let out = draw(&mut all);
        assert!(out.contains("content=\"25%  3.40 GHz\""), "{out}");
        assert!(
            out.contains("content=\"Chip 9\"") && out.contains("content=1500"),
            "{out}"
        );
        assert!(out.contains("content=\"4.0 of 16.0 GB (25%)\""), "{out}");
        assert!(out.contains("content=\"60%  6.0 MB/s\""), "{out}");
        assert!(out.contains("content=\"Disk (/)\""), "{out}");
        assert!(
            out.contains("+view side-0-plot") && out.contains("$img(1)"),
            "{out}"
        );
        assert!(out.contains("content=\"60 seconds\""), "{out}");
        assert!(!out.contains("GPU") && !out.contains("Battery"), "{out}");
        // The large one only comes once someone knows how large it is.
        let plot = |out: &str| {
            let line = out.lines().find(|l| l.starts_with("+view plot-cpu-0 "));
            line.is_some_and(|l| l.contains("background-image"))
        };
        assert!(!plot(&out));
        let size = Size {
            width: 500.0,
            height: 256.0,
            scale: 1.0,
        };
        assert!(all.resize("plot-cpu-0", size) && !all.resize("body", size));
        assert!(plot(&draw(&mut all)));
        all.each_core = true;
        let out = draw(&mut all);
        assert!(plot(&out) && out.contains("per core"), "{out}");
    }

    #[test]
    fn choosing() {
        let mut all = Performance::default();
        all.learn(sample(Instant::now(), 0));
        draw(&mut all);
        all.choose_at(Some(3));
        let out = draw(&mut all);
        assert!(
            out.contains("selected=3") && out.contains("value=network-wlan0"),
            "{out}"
        );
        assert!(out.contains("content=fe80::1"), "{out}");
        assert!(out.contains("-view chart-cpu-0"), "{out}");
        all.choose_at(None);
        assert!(draw(&mut all).contains("selected=\"3 \""));
        // It was unplugged.
        let mut other = sample(Instant::now(), 0);
        other.networks.clear();
        all.learn(other);
        assert!(draw(&mut all).contains("selected=\"0 \"") && all.shows_cpu());
    }

    #[test]
    fn cards_and_batteries() {
        let start = Instant::now();
        let mut all = Performance::default();
        let gpu = Gpu {
            load: Some(30.0),
            shared: Some(2e9),
            power: Some(4.2),
            ..Gpu::default()
        };
        all.learn_gpus(vec![gpu], start);
        let power = Power {
            used: Some((7.4, Source::Computer)),
            battery: Some(Battery {
                level: 64.0,
                state: "On battery".into(),
                ..Battery::default()
            }),
            ..Power::default()
        };
        all.learn_power(power, start);
        all.learn(sample(start, 0));
        let ids = |all: &Performance| {
            let ids = all.resources().into_iter().map(|r| r.id);
            ids.skip(4).collect::<Vec<_>>()
        };
        assert_eq!(ids(&all), ["gpu-0", "power"]);
        all.choose("power");
        let out = draw(&mut all);
        assert!(out.contains("content=\"64%  7.4 W\""), "{out}");
        assert!(out.contains("content=\"System power\""), "{out}");
        assert_eq!(all.gpu_histories[0][0].last(), Some(30.0));
        // Nobody has looked for a while.
        all.learn(sample(start + Duration::from_secs(20), 0));
        assert_eq!(all.cpu.tail(21)[0].1, Some(25.0));
        assert_eq!(all.cpu.tail(20)[0].1, None);
        assert_eq!(all.gpu_histories[0][0].last(), None);
        all.learn_power(Power::default(), start);
        assert_eq!(ids(&all), ["gpu-0"]);
    }

    #[test]
    fn energy() {
        let mut all = Performance::default();
        let awake = Awake {
            pid: Some(4),
            name: "Player".into(),
            why: "A film".into(),
        };
        let power = Power {
            awake: vec![awake],
            missing: Some("Nobody knows it."),
            ..Power::default()
        };
        all.learn_power(power, Instant::now());
        let mut page = Page::new(());
        let mut pictures = Pictures::new(Shared::new(std::io::sink()));
        let note = energy_note(false);
        all.draw_energy(note, &[], &mut pictures, &mut page, &mut Parts::default());
        let out = String::from_utf8(page.commands).unwrap();
        assert!(out.contains("content=\"Player (A film)\""), "{out}");
        assert!(
            out.contains("Estimated from")
                && out.contains("Nobody knows it.")
                && !out.contains("+view plot-"),
            "{out}"
        );
    }
}
