//! Icons of apps, which are called `app:org_byo_Notes`. What an app has as its icon is in an `app-icon` object of `byo-apps`,
//! which nobody else can observe, so that all of them look as people have chosen. See “Apps” in `ICONS.md`.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use byo::Prop;
use byo_kit::icons::{self, Picture};
use byo_kit::out::Image;
use byo_kit::props::get;

use crate::tiles::{self, Shape, Tiles};

pub const KIND: &str = "app-icon";

/// If an app has none
const ANY: &str = "application-x-executable";

/// How large they are drawn, in pixels. The next one that is large enough is used, so that not each size has its own.
const SIZES: [u32; 4] = [48, 96, 144, 256];
/// This one is there from the beginning, as it is what the dock and lists of apps need.
const USUAL: u32 = 96;

/// In which size, and from which other theme and in which other shape than those that people have chosen
type Way = (u32, Option<String>, Option<String>);

/// What `byo-apps` says about one
#[derive(Debug, Clone, Default, PartialEq)]
struct Source {
    /// A name as in files of apps, or a path
    name: String,
    /// What counts more here, if it is there, like the `name` of an `icon`
    own: String,
    background: Option<[u8; 3]>,
}

#[derive(Default)]
struct App {
    source: Source,
    pictures: BTreeMap<Way, Drawn>,
}

struct Drawn {
    image: Option<Image>,
    /// The job for what should be there. Until that is done, the old one is shown.
    wants: u64,
}

/// Something to draw
#[derive(Debug, PartialEq)]
pub struct Job {
    pub app: String,
    source: Source,
    way: Way,
    tiles: Tiles,
    version: u64,
}

impl Job {
    pub fn draw(&self) -> Option<Picture> {
        let (size, theme, shape) = &self.way;
        // What is behind it takes some of the space, but it should be sharp, too.
        let large = size * 2;
        let picture = icons::with_themes(&[theme.clone(), None], || {
            let Source { name, own, .. } = &self.source;
            // An emoji of ours doesn't look like the icons of another theme that has one for it.
            let is_known = own.starts_with("emoji:") && icons::has_own(name);
            let names = [name.as_str(), ANY].into_iter();
            let mut names = names.filter(|n| !n.is_empty());
            let own = (!is_known).then(|| icons::by_name(own, large)).flatten();
            own.or_else(|| names.find_map(|n| icons::load(n, None, large)))
        });
        let picture = picture.unwrap_or_else(|| icons::of_file(&[ANY.to_owned()], large));
        let mut tiles = self.tiles;
        if let Some(shape) = shape {
            tiles.shape = Shape::parse(shape);
        }
        Some(tiles.draw(picture, self.source.background, *size))
    }
}

/// What the thread that draws has to do. What is shown now comes first.
#[derive(Default)]
pub struct Jobs {
    all: Mutex<VecDeque<Job>>,
    is_new: Condvar,
}

impl Jobs {
    fn add(&self, job: Job, is_shown: bool) {
        let mut all = self.all.lock().unwrap_or_else(PoisonError::into_inner);
        all.retain(|old| (&old.app, &old.way) != (&job.app, &job.way));
        match is_shown {
            true => all.push_front(job),
            false => all.push_back(job),
        }
        self.is_new.notify_one();
    }

    /// Waits until there is one.
    pub fn next(&self) -> Job {
        let mut all = self.all.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if let Some(job) = all.pop_front() {
                return job;
            }
            all = (self.is_new.wait(all)).unwrap_or_else(PoisonError::into_inner);
        }
    }

    #[cfg(test)]
    pub fn take(&self) -> Option<Job> {
        self.all.lock().unwrap().pop_front()
    }
}

#[derive(Default)]
pub struct Apps {
    /// By the names of their `application` objects
    all: HashMap<String, App>,
    tiles: Tiles,
    pub jobs: Arc<Jobs>,
    version: u64,
}

/// The name of the app that an object is about: `app-icon-org_byo_Notes`
fn app_of(id: &str) -> &str {
    let local = id.split_once(':').map_or(id, |(_, local)| local);
    local.strip_prefix("app-icon-").unwrap_or(local)
}

impl Apps {
    pub fn has(&self, app: &str) -> bool {
        self.all.contains_key(app)
    }

    pub fn names(&self) -> Vec<String> {
        self.all.keys().cloned().collect()
    }

    /// Returns whether it is a new app.
    pub fn put(&mut self, id: &str, props: &[Prop]) -> bool {
        let text = |name| get(props, name).unwrap_or_default().to_owned();
        let source = Source {
            name: text("name"),
            own: text("own"),
            background: get(props, "background").and_then(tiles::color_of),
        };
        let name = app_of(id);
        let is_new = !self.has(name);
        let app = self.all.entry(name.to_owned()).or_default();
        if !is_new && app.source == source {
            return false;
        }
        app.source = source;
        let usual = (USUAL, None, None);
        let ways: Vec<Way> = match is_new {
            true => vec![usual],
            false => app.pictures.keys().cloned().collect(),
        };
        ways.into_iter().for_each(|w| self.want(name, w, false));
        is_new
    }

    /// Returns its name, and the pictures that aren't needed any more.
    pub fn remove(&mut self, id: &str) -> (String, Vec<Image>) {
        let name = app_of(id).to_owned();
        let app = self.all.remove(&name);
        let pictures = app.into_iter().flat_map(|a| a.pictures.into_values());
        (name, pictures.filter_map(|p| p.image).collect())
    }

    /// Learn how people want them from the `appearance`. Returns whether that is new.
    pub fn follow(&mut self, look: &[Prop], is_patch: bool) -> bool {
        self.tiles.follow(look, is_patch)
    }

    pub fn tiles(&self) -> Tiles {
        self.tiles
    }

    /// All of them look different now.
    pub fn load_again(&mut self) {
        let all = self.all.iter();
        let all = all.flat_map(|(n, a)| a.pictures.keys().map(|w| (n.clone(), w.clone())));
        for (name, way) in all.collect::<Vec<_>>() {
            self.want(&name, way, false);
        }
    }

    fn want(&mut self, name: &str, way: Way, is_shown: bool) {
        let Some(app) = self.all.get_mut(name) else {
            return;
        };
        self.version += 1;
        let drawn = app.pictures.entry(way.clone()).or_insert(Drawn {
            image: None,
            wants: 0,
        });
        drawn.wants = self.version;
        let job = Job {
            app: name.to_owned(),
            source: app.source.clone(),
            way,
            tiles: self.tiles,
            version: self.version,
        };
        self.jobs.add(job, is_shown);
    }

    /// The picture of an app for a size in px, or `None` until it is drawn
    pub fn picture(
        &mut self,
        name: &str,
        size: u32,
        theme: &Option<String>,
        shape: &Option<String>,
    ) -> Option<&Image> {
        // Screens can have two pixels for each.
        let wanted = SIZES.into_iter().find(|s| *s >= size * 2);
        let wanted = wanted.unwrap_or(SIZES[SIZES.len() - 1]);
        let way = (wanted, theme.clone(), shape.clone());
        if !self.all.get(name)?.pictures.contains_key(&way) {
            self.want(name, way.clone(), true);
        }
        let pictures = &self.all.get(name)?.pictures;
        let exact = pictures.get(&way).and_then(|p| p.image.as_ref());
        // Another size is better than nothing.
        let mut others = pictures
            .iter()
            .filter(|((_, t, s), _)| (t, s) == (theme, shape))
            .rev();
        exact.or_else(|| others.find_map(|(_, p)| p.image.as_ref()))
    }

    /// Something is drawn. Returns the picture that isn't needed any more, which can be the new one.
    pub fn loaded(&mut self, job: &Job, image: Option<Image>) -> Option<Image> {
        let app = self.all.get_mut(&job.app);
        let Some(drawn) = app.and_then(|a| a.pictures.get_mut(&job.way)) else {
            return image;
        };
        // There is a newer one.
        if job.version != drawn.wants {
            return image;
        }
        std::mem::replace(&mut drawn.image, image)
    }
}
