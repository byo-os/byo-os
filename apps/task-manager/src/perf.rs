//! The page with how busy the computer is.

use std::time::Instant;

use byo_kit::out::val;
use byo_kit::page::Page;

use crate::gpu::{self, Gpu};
use crate::history::{Counter, History, missed};
use crate::plot::{self, Plot, Texts};
use crate::sampler::Sample;
use crate::words::{describe_duration, describe_part, describe_rate, describe_size, scale_for};

/// With two seconds each, this is three minutes.
const BARS: usize = 90;
/// Cores have less space. With more of them than `MANY`, only how busy they are now is shown.
const CORE_BARS: usize = 30;
const MANY: usize = 24;

/// Less than that isn't worth a graph that fills everything.
const LEAST_RATE: f64 = 100_000.0;

pub struct Performance {
    last: Option<Sample>,
    cpu: History,
    cores: Vec<History>,
    memory: History,
    swap: History,
    /// Read, written, received and sent
    counters: [Counter; 4],
    rates: [History; 4],
    /// When they were read, how busy they are, and how much memory they use
    gpus: Option<(Instant, Vec<Gpu>)>,
    gpu_histories: Vec<(History, History)>,
    /// Which graphs there are, in the order in which they are drawn
    shape: Option<String>,
    plots: Vec<Plot>,
    texts: Texts,
}

struct Graph<'a> {
    id: String,
    label: &'a str,
    value: String,
    history: &'a History,
    scale: f64,
    /// What is at the top and in the middle
    marks: [String; 2],
}

struct Card<'a> {
    id: String,
    title: &'a str,
    note: String,
    graphs: Vec<Graph<'a>>,
    cores: &'a [History],
}

fn percent(value: Option<f64>) -> String {
    value.map_or("–".to_owned(), |v| format!("{v:.0} %"))
}

fn in_percent<'a>(id: impl Into<String>, label: &'a str, history: &'a History) -> Graph<'a> {
    Graph {
        id: id.into(),
        label,
        value: percent(history.last()),
        history,
        scale: 100.0,
        marks: ["100 %".into(), "50 %".into()],
    }
}

/// Something with sizes, of which there are `total`, if anyone knows
fn in_bytes<'a>(
    id: impl Into<String>,
    label: &'a str,
    history: &'a History,
    total: Option<f64>,
) -> Graph<'a> {
    let total = total.filter(|t| *t > 0.0);
    let value = match (history.last(), total) {
        (None, _) => "–".to_owned(),
        (Some(used), Some(total)) => describe_part(used, total),
        (Some(used), None) => describe_size(used),
    };
    let scale = total.unwrap_or_else(|| scale_for(history.most(), 1e8));
    Graph {
        id: id.into(),
        label,
        value,
        history,
        scale,
        marks: [describe_size(scale), describe_size(scale / 2.0)],
    }
}

impl Default for Performance {
    fn default() -> Self {
        let new = || History::new(BARS);
        Self {
            last: None,
            cpu: new(),
            cores: Vec::new(),
            memory: new(),
            swap: new(),
            counters: Default::default(),
            rates: [new(), new(), new(), new()],
            gpus: None,
            gpu_histories: Vec::new(),
            shape: None,
            plots: Vec::new(),
            texts: Texts::default(),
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

    pub fn learn(&mut self, sample: Sample) {
        let time = self.last.as_ref().map(|l| sample.at - l.at);
        if self.cores.len() != sample.cores.len() {
            self.cores = vec![History::new(CORE_BARS); sample.cores.len()];
        }
        let gpus = self.gpus.as_ref().map_or(0, |(_, all)| all.len());
        // They are still there if nobody asks for them at the moment.
        let new = || (History::new(BARS), History::new(BARS));
        if gpus > 0 {
            self.gpu_histories.resize_with(gpus, new);
        }
        let gap = time.map_or(0, missed);
        if gap > 0 {
            let single = [&mut self.cpu, &mut self.memory, &mut self.swap];
            let gpus = self.gpu_histories.iter_mut().flat_map(|(a, b)| [a, b]);
            let all = single.into_iter().chain(&mut self.cores);
            all.chain(&mut self.rates)
                .chain(gpus)
                .for_each(|h| h.skip(gap));
        }
        self.cpu.push(Some(sample.cpu));
        for (history, busy) in self.cores.iter_mut().zip(&sample.cores) {
            history.push(Some(*busy));
        }
        self.memory.push(Some(sample.memory.0 as f64));
        self.swap.push(Some(sample.swap.0 as f64));
        let totals = [
            sample.disk.0,
            sample.disk.1,
            sample.network.0,
            sample.network.1,
        ];
        for ((counter, rates), total) in self.counters.iter_mut().zip(&mut self.rates).zip(totals) {
            rates.push(counter.rate(sample.at, total));
        }
        let fresh = self
            .gpus
            .as_ref()
            .filter(|(at, _)| sample.at.saturating_duration_since(*at) < gpu::FRESH);
        for (i, (load, memory)) in self.gpu_histories.iter_mut().enumerate() {
            let gpu = fresh.and_then(|(_, all)| all.get(i));
            load.push(gpu.and_then(|g| g.load));
            memory.push(gpu.and_then(|g| g.memory.map(|(used, _)| used).or(g.shared)));
        }
        self.last = Some(sample);
    }

    fn cards(&self) -> Vec<Card<'_>> {
        let Some(sample) = &self.last else {
            return Vec::new();
        };
        let count = sample.cores.len();
        let cores = match count {
            1 => "1 core".to_owned(),
            count => format!("{count} cores"),
        };
        let up = format!("up for {}", describe_duration(sample.uptime));
        let parts = [&*sample.chip, &*cores, &*up];
        let parts: Vec<_> = parts.into_iter().filter(|p| !p.is_empty()).collect();
        let mut cards = vec![Card {
            id: "cpu".into(),
            title: "CPU",
            note: parts.join(" · "),
            graphs: vec![in_percent("cpu-all", "All cores", &self.cpu)],
            // A single one has the same graph.
            cores: if count > 1 { &self.cores } else { &[] },
        }];
        let gpus = self.gpus.iter().flat_map(|(_, all)| all);
        for (i, (gpu, (load, memory))) in gpus.zip(&self.gpu_histories).enumerate() {
            let mut graphs = Vec::new();
            if gpu.load.is_some() {
                graphs.push(in_percent(format!("gpu{i}-load"), "Use", load));
            }
            if gpu.memory.is_some() || gpu.shared.is_some() {
                let total = gpu.memory.map(|(_, total)| total);
                graphs.push(in_bytes(format!("gpu{i}-memory"), "Memory", memory, total));
            }
            cards.push(Card {
                id: format!("gpu{i}"),
                title: "GPU",
                note: gpu::describe(gpu),
                graphs,
                cores: &[],
            });
        }
        let total = |of: (u64, u64)| Some(of.1 as f64);
        let mut graphs = vec![in_bytes(
            "memory-ram",
            "In use",
            &self.memory,
            total(sample.memory),
        )];
        if sample.swap.1 > 0 {
            graphs.push(in_bytes(
                "memory-swap",
                "Swap",
                &self.swap,
                total(sample.swap),
            ));
        }
        cards.push(Card {
            id: "memory".into(),
            title: "Memory",
            note: String::new(),
            graphs,
            cores: &[],
        });
        let pairs = [
            ("disk", "Disk", ["Read", "Written"], 0),
            ("network", "Network", ["Received", "Sent"], 2),
        ];
        for (id, title, labels, at) in pairs {
            // Both have the same scale, so that one can compare them.
            let rates = &self.rates[at..at + 2];
            let most = rates[0].most().max(rates[1].most());
            let scale = scale_for(most, LEAST_RATE);
            let graphs = labels.into_iter().zip(rates).enumerate();
            let graphs = graphs.map(|(i, (label, history))| Graph {
                id: format!("{id}-{i}"),
                label,
                value: history.last().map_or("–".to_owned(), describe_rate),
                history,
                scale,
                marks: [describe_rate(scale), describe_rate(scale / 2.0)],
            });
            cards.push(Card {
                id: id.into(),
                title,
                note: String::new(),
                graphs: graphs.collect(),
                cores: &[],
            });
        }
        cards
    }

    /// Where it was is gone.
    pub fn redraw(&mut self) {
        self.shape = None;
    }

    /// Everything is in the view `place`, which is in `parent`.
    pub fn draw(&mut self, parent: &str, place: &str, page: &mut Page) {
        // They are changed while the cards look at the rest.
        let mut plots = std::mem::take(&mut self.plots);
        let mut texts = std::mem::take(&mut self.texts);
        let cards = self.cards();
        if cards.is_empty() {
            return;
        }
        let ids = cards.iter().flat_map(|c| c.graphs.iter().map(|g| &*g.id));
        let shape = ids.collect::<Vec<_>>().join(" ") + &format!(" {}", self.cores.len());
        if self.shape.as_ref() != Some(&shape) {
            // Only the frames. What is in them comes below, as always.
            if self.shape.is_some() {
                page.remove("view", place);
            }
            page.patch_with("view", parent, |page| {
                page.view(place, "w-full flex-col gap-3 p-4 shrink-0", |page| {
                    cards.iter().for_each(|card| draw_card(card, page));
                });
            });
            plots = cards.iter().flat_map(plots_of).collect();
            texts = Texts::default();
        }
        let mut all = plots.iter_mut();
        for card in &cards {
            texts.set(&format!("{}-note", card.id), &card.note, page);
            for graph in &card.graphs {
                texts.set(&format!("{}-value", graph.id), &graph.value, page);
                texts.set(&format!("{}-top", graph.id), &graph.marks[0], page);
                texts.set(&format!("{}-middle", graph.id), &graph.marks[1], page);
            }
            let graphs = card.graphs.iter().map(|g| (g.history, g.scale));
            let cores = card.cores.iter().map(|core| (core, 100.0));
            for ((history, scale), plot) in graphs.chain(cores).zip(&mut all) {
                plot.update(history, scale, page);
            }
        }
        self.shape = Some(shape);
        self.plots = plots;
        self.texts = texts;
    }
}

fn plots_of(card: &Card) -> Vec<Plot> {
    let graphs = card.graphs.iter().map(|g| Plot::new(&*g.id, BARS));
    let count = if card.cores.len() > MANY {
        1
    } else {
        CORE_BARS
    };
    let cores = (0..card.cores.len()).map(|i| Plot::new(format!("core{i}"), count));
    graphs.chain(cores).collect()
}

fn draw_card(card: &Card, page: &mut Page) {
    let id = &card.id;
    let class = "w-full flex-col gap-3 p-4 shrink-0 rounded-card border border-line-faint bg-raised \
                 @container";
    page.view(&format!("{id}-card"), class, |page| {
        let class = "w-full flex-row items-baseline justify-between gap-3";
        page.view(&format!("{id}-head"), class, |page| {
            page.text(
                &format!("{id}-title"),
                card.title,
                "text-sm font-semibold text-fg",
            );
            let class = "text-xs text-fg-muted truncate min-w-0";
            page.text(&format!("{id}-note"), "", class);
        });
        let class = "w-full flex flex-col @lg:flex-row gap-4";
        page.view(&format!("{id}-graphs"), class, |page| {
            let width = match card.graphs.len() {
                1 => "w-full",
                _ => "w-full @lg:w-1/2",
            };
            for graph in &card.graphs {
                draw_graph(graph, width, page);
            }
        });
        if !card.cores.is_empty() {
            draw_cores(card.cores.len(), page);
        }
    });
}

fn draw_graph(graph: &Graph, width: &str, page: &mut Page) {
    let id = &graph.id;
    let class = format!("{width} min-w-0 flex-col gap-1");
    page.view(&format!("{id}-box"), &class, |page| {
        let class = "w-full flex-row justify-between gap-2";
        page.view(&format!("{id}-line"), class, |page| {
            page.text(&format!("{id}-label"), graph.label, "text-xs text-fg-muted");
            let class = "text-xs font-medium text-fg whitespace-nowrap";
            page.text(&format!("{id}-value"), "", class);
        });
        page.view(&format!("{id}-row"), "w-full h-28 flex-row gap-2", |page| {
            let class = "relative flex-1 min-w-0 h-full rounded-md border border-line-faint \
                         bg-field overflow-clip";
            page.view(&format!("{id}-area"), class, |page| {
                for part in [25, 50, 75] {
                    let class = format!("absolute left-0 top-[{part}%] w-full h-px bg-line-faint");
                    page.view(&format!("{id}-grid{part}"), &class, |_| ());
                }
                plot::frame(id, page);
            });
            let class = "w-16 shrink-0 h-full flex-col justify-between";
            page.view(&format!("{id}-scale"), class, |page| {
                let faint = "text-xs text-fg-faint whitespace-nowrap";
                page.text(&format!("{id}-top"), "", faint);
                page.text(&format!("{id}-middle"), "", faint);
                page.text(&format!("{id}-bottom"), "0", faint);
            });
        });
        // As wide as the graph, without the scale
        let class = "w-full flex-row justify-between pr-[72px]";
        page.view(&format!("{id}-times"), class, |page| {
            let faint = "text-xs text-fg-faint whitespace-nowrap";
            page.text(&format!("{id}-then"), "3 minutes ago", faint);
            page.text(&format!("{id}-now"), "Now", faint);
        });
    });
}

fn draw_cores(count: usize, page: &mut Page) {
    let is_many = count > MANY;
    let size = if is_many { "w-3" } else { "w-[86px]" };
    page.view("cores", "w-full flex flex-row flex-wrap gap-1.5", |page| {
        for i in 0..count {
            let class = format!(
                "relative {size} h-10 shrink-0 rounded-sm border border-line-faint bg-field \
                 overflow-clip"
            );
            page.view(&format!("core{i}-area"), &class, |page| {
                plot::frame(&format!("core{i}"), page);
                if !is_many {
                    let props = [
                        val("content", (i + 1).to_string()),
                        val("class", "absolute left-1 top-0 text-xs text-fg-muted"),
                    ];
                    page.put("text", &format!("core{i}-number"), &props);
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn sample(at: Instant, read: u64) -> Sample {
        Sample {
            at,
            chip: "Chip".into(),
            cpu: 25.0,
            cores: vec![50.0, 0.0],
            memory: (4_000_000_000, 16_000_000_000),
            swap: (0, 0),
            disk: (read, 0),
            network: (0, 0),
            uptime: 90,
            processes: None,
        }
    }

    fn draw(all: &mut Performance) -> String {
        let mut page = Page::new(());
        all.draw("stage", "perf", &mut page);
        String::from_utf8(page.commands).unwrap()
    }

    #[test]
    fn graphs() {
        let start = Instant::now();
        let mut all = Performance::default();
        assert_eq!(draw(&mut all), "");
        all.learn(sample(start, 0));
        let out = draw(&mut all);
        assert!(out.contains("Chip · 2 cores · up for 1 min"), "{out}");
        assert!(
            out.contains("@text memory-ram-value content=\"4.0 of 16.0 GB\""),
            "{out}"
        );
        assert!(
            !out.contains("Swap") && !out.contains("GPU"),
            "there is none"
        );
        all.learn(sample(start + Duration::from_secs(2), 6_000_000));
        let out = draw(&mut all);
        assert!(
            out.contains("@text disk-0-value content=\"3.0 MB/s\""),
            "{out}"
        );
        assert!(
            out.contains("@text disk-1-top content=\"5.0 MB/s\""),
            "{out}"
        );
        assert!(out.contains("height=60.0%"), "{out}");
        assert!(!out.contains("memory-ram-value"), "it is the same: {out}");
        assert_eq!(out.matches("+view cpu-all-").count(), 1, "{out}");

        let gpu = Gpu {
            load: Some(30.0),
            shared: Some(2e9),
            ..Gpu::default()
        };
        all.learn_gpus(vec![gpu], start + Duration::from_secs(4));
        all.learn(sample(start + Duration::from_secs(4), 6_000_000));
        let out = draw(&mut all);
        assert!(out.contains("+view gpu0-load-area"), "{out}");
        assert!(
            out.contains("@text gpu0-memory-value content=\"2.0 GB\""),
            "{out}"
        );
        // Nobody has looked for a while.
        all.learn(sample(start + Duration::from_secs(24), 6_000_000));
        assert_eq!(all.cpu.tail(11)[0].1, Some(25.0));
        assert_eq!(all.cpu.tail(10)[0].1, None);
        assert_eq!(all.gpu_histories[0].0.last(), None);
    }
}
