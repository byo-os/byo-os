//! Windows that come and go: one for each monitor if they fill it, or as many as someone wants.

use std::time::Duration;

use bevy::prelude::*;
use bevy::window::{
    Monitor, OnMonitor, PrimaryMonitor, PrimaryWindow, RawHandleWrapper, WindowMode,
};

use super::{Screens, Source, Wish};
use crate::render::skip::wake_after;
use crate::wake::Waker;

/// The windows fill monitors, one for each, or one for all of them if the system wants it that way.
#[derive(Resource)]
pub struct FollowsMonitors;

/// Open a window for each of these at the start, of this size, if it is a certain one. Each is a screen. The first one is
/// there already.
#[derive(Resource)]
pub struct StartScreens(pub Vec<Option<(u32, u32)>>);

/// Which monitor a window fills
#[derive(Component, Clone, Debug, PartialEq)]
pub struct ForMonitor {
    monitor: Entity,
    pub name: String,
}

impl ForMonitor {
    #[cfg_attr(not(all(target_os = "linux", feature = "kms")), allow(dead_code))]
    pub fn new(monitor: Entity, name: String) -> Self {
        Self { monitor, name }
    }
}

/// More windows than this are a mistake.
const MOST: usize = 8;

/// After a change, a window gets this much time until it has its size. In a session, the first one
/// may turn out to cover all monitors.
const SETTLES: Duration = Duration::from_millis(500);

/// What is in the title bar, which is something else if there are several desktops (`./try-devices.sh`)
fn title() -> String {
    std::env::var("BYO_WINDOW_TITLE").unwrap_or_else(|_| "BYO/OS".to_owned())
}

/// A window of the compositor as an app
pub fn window(number: usize) -> Window {
    Window {
        title: match number {
            1 => title(),
            _ => format!("{} — Display {number}", title()),
        },
        resolution: (1280, 720).into(),
        ..default()
    }
}

/// On Linux, a window only says that it fills a monitor once it is there. cage ends at once if the first thing that it hears
/// about a window is that (0.2.1 with wlroots 0.19, as in Ubuntu 26.04). It makes all windows as large as the screen anyway.
const FILLS_LATER: bool = cfg!(target_os = "linux");

/// The window will fill this monitor as soon as it is there.
#[derive(Component)]
pub struct WillFill(MonitorSelection);

/// Update system: have new windows fill their monitors.
pub fn fill(
    mut windows: Query<(Entity, &mut Window, &WillFill), With<RawHandleWrapper>>,
    mut commands: Commands,
) {
    for (entity, mut window, fills) in &mut windows {
        // It may have another monitor by now.
        if window.mode == WindowMode::Windowed {
            window.mode = WindowMode::BorderlessFullscreen(fills.0);
        }
        commands.entity(entity).remove::<WillFill>();
    }
}

/// Update system: remember that for the first window, which bevy makes.
pub fn first_will_fill(
    windows: Query<Entity, (With<PrimaryWindow>, Without<WillFill>)>,
    mut commands: Commands,
) {
    if FILLS_LATER {
        for entity in &windows {
            commands
                .entity(entity)
                .insert(WillFill(MonitorSelection::Current));
        }
    }
}

/// One that fills a monitor
pub fn full_window(monitor: MonitorSelection) -> Window {
    Window {
        title: title(),
        resolution: (1280, 720).into(),
        mode: match FILLS_LATER {
            true => WindowMode::Windowed,
            false => WindowMode::BorderlessFullscreen(monitor),
        },
        // Some Wayland servers for a single program, such as cage, leave space for a title bar even
        // so.
        decorations: false,
        ..default()
    }
}

/// Update system: open and close windows, for monitors or for someone who wants that.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub fn open_and_close(
    mut screens: ResMut<Screens>,
    start: Option<Res<StartScreens>>,
    follows: Option<Res<FollowsMonitors>>,
    mut windows: Query<(
        Entity,
        &mut Window,
        Option<&mut ForMonitor>,
        Option<&OnMonitor>,
    )>,
    monitors: Query<(Entity, &Monitor, Has<PrimaryMonitor>)>,
    time: Res<Time<Real>>,
    waker: Option<Res<Waker>>,
    mut last: Local<Option<(Vec<Entity>, Vec<UVec2>, Duration)>>,
    mut commands: Commands,
) {
    let wishes = std::mem::take(&mut screens.bypass_change_detection().wishes);
    if follows.is_none() {
        let mut count = windows.iter().len();
        if let Some(start) = start {
            commands.remove_resource::<StartScreens>();
            for (i, size) in start.0.iter().enumerate().take(MOST).skip(count) {
                commands.spawn(sized(window(i + 1), *size));
            }
            return;
        }
        for wish in wishes {
            match wish {
                Wish::Add if count > 0 && count < MOST => {
                    count += 1;
                    commands.spawn(window(count));
                }
                Wish::Remove(id) if count > 1 => {
                    if let Some(Source::Window(window, _)) = screens.get(&id).map(|s| s.source) {
                        count -= 1;
                        commands.entity(window).try_despawn();
                    }
                }
                _ => {}
            }
        }
        return;
    }

    let mut all: Vec<(Entity, &Monitor, bool)> = monitors.iter().collect();
    all.sort_by_key(|(entity, ..)| *entity);
    if all.is_empty() {
        return;
    }
    let name = |m: &Monitor| m.name.clone().unwrap_or_default();
    let mut free: Vec<Entity> = all.iter().map(|m| m.0).collect();
    for (_, _, on, _) in &windows {
        free.retain(|m| on.is_none_or(|on| on.monitor != *m));
    }
    let mut left = windows.iter().len();
    for (entity, mut window, on, is_at) in &mut windows {
        let is_there = |m: Entity| all.iter().any(|a| a.0 == m);
        if on.as_ref().is_some_and(|on| is_there(on.monitor)) {
            continue;
        }
        // Where it is, where it was before that monitor went away, or any that has none
        let is_wanted = |(entity, monitor, is_primary): &&(Entity, &Monitor, bool)| match &on {
            Some(on) => on.name == name(monitor),
            None => is_at.map_or(*is_primary, |at| at.0 == *entity),
        };
        let mut can = all.iter().filter(|m| free.contains(&m.0));
        let new = can.clone().find(is_wanted).or_else(|| can.next());
        let Some((monitor, info, _)) = new else {
            if left > 1 {
                left -= 1;
                commands.entity(entity).try_despawn();
            }
            continue;
        };
        free.retain(|m| m != monitor);
        let new = ForMonitor {
            monitor: *monitor,
            name: name(info),
        };
        match on {
            Some(mut on) => {
                *on = new;
                window.mode = WindowMode::BorderlessFullscreen(MonitorSelection::Entity(*monitor));
            }
            // It fills this one already.
            None => {
                commands.entity(entity).insert(new);
            }
        }
    }

    let monitors: Vec<Entity> = all.iter().map(|m| m.0).collect();
    let sizes: Vec<UVec2> = windows.iter().map(|w| w.1.physical_size()).collect();
    let now = time.elapsed();
    let is_same =
        |last: &&(Vec<Entity>, Vec<UVec2>, Duration)| last.0 == monitors && last.1 == sizes;
    let Some((.., since)) = last.as_ref().filter(is_same) else {
        *last = Some((monitors, sizes, now));
        if let Some(waker) = waker.filter(|_| !free.is_empty()) {
            wake_after(&waker, SETTLES);
        }
        return;
    };
    if free.is_empty() || now - *since < SETTLES {
        return;
    }
    let rect = |m: &Monitor| {
        IRect::from_corners(
            m.physical_position,
            m.physical_position + m.physical_size().as_ivec2(),
        )
    };
    let known: Vec<_> = all.iter().map(|(_, m, _)| (name(m), rect(m))).collect();
    if sizes
        .iter()
        .any(|size| super::parts(*size, &known).is_some())
    {
        return;
    }
    for (entity, monitor, _) in all.iter().filter(|m| free.contains(&m.0)) {
        let on = ForMonitor {
            monitor: *entity,
            name: name(monitor),
        };
        let monitor = MonitorSelection::Entity(*entity);
        let mut new = commands.spawn((full_window(monitor), on));
        if FILLS_LATER {
            new.insert(WillFill(monitor));
        }
    }
}

/// The windows that there are when the app starts. Someone may want one of a certain size.
pub fn first_window(is_full: bool, size: Option<(u32, u32)>) -> Window {
    let window = match is_full {
        true => full_window(MonitorSelection::Current),
        false => window(1),
    };
    sized(window, size)
}

fn sized(mut window: Window, size: Option<(u32, u32)>) -> Window {
    if let Some(size) = size {
        window.resolution = size.into();
    }
    window
}

/// The size of the window for a phone, in logical pixels
const PHONE: (u32, u32) = (390, 844);

/// The sizes of the windows for `--screens 2`, or `--screens phone,desktop`, and `--size 390x844`, which is for the phone if
/// there is one, or else for the first one
pub fn wanted_windows(args: &[String]) -> Vec<Option<(u32, u32)>> {
    let at = args.iter().position(|arg| arg == "--screens");
    let wanted = at.and_then(|at| args.get(at + 1));
    let wanted = wanted.map_or("1", String::as_str);
    let size = wanted_size(args);
    if let Ok(count) = wanted.parse::<usize>() {
        let mut all = vec![None; count.clamp(1, MOST)];
        all[0] = size;
        return all;
    }
    let is_phone = |name: &str| byo::screens::is_phone(name.trim());
    let names = || wanted.split(',').take(MOST);
    let mut all: Vec<_> = names().map(|n| is_phone(n).then_some(PHONE)).collect();
    if size.is_some() {
        let at = names().position(is_phone).unwrap_or(0);
        all[at] = size;
    }
    all
}

/// `--size 390x844`, in logical pixels
fn wanted_size(args: &[String]) -> Option<(u32, u32)> {
    let at = args.iter().position(|arg| arg == "--size")?;
    let (width, height) = args.get(at + 1)?.split_once('x')?;
    let read = |text: &str| Some(text.parse::<u32>().ok()?.clamp(200, 8192));
    Some((read(width)?, read(height)?))
}

/// Whether one of them has the keyboard
#[cfg(feature = "windows")]
pub fn has_focus<'a>(windows: impl IntoIterator<Item = &'a Window>) -> bool {
    windows.into_iter().any(|w| w.focused)
}

/// The window that the mouse is in, or else the main one
pub fn window_of_mouse<'a>(
    windows: impl IntoIterator<Item = (Entity, &'a Window, bool)>,
) -> Option<Entity> {
    let mut main = None;
    for (entity, window, is_main) in windows {
        if window.physical_cursor_position().is_some() {
            return Some(entity);
        }
        if is_main || main.is_none() {
            main = Some(entity);
        }
    }
    main
}

#[cfg(test)]
mod tests {
    use bevy::window::PrimaryWindow;

    use super::*;

    fn app() -> App {
        let mut app = App::new();
        app.init_resource::<Screens>()
            .init_resource::<Time<Real>>()
            .add_systems(Update, open_and_close);
        app.world_mut()
            .spawn((first_window(true, None), PrimaryWindow));
        app
    }

    fn monitor(app: &mut App, name: &str, x: i32) -> Entity {
        let monitor = Monitor {
            name: Some(name.to_owned()),
            physical_height: 720,
            physical_width: 1280,
            physical_position: IVec2::new(x, 0),
            refresh_rate_millihertz: None,
            scale_factor: 1.0,
            video_modes: Vec::new(),
        };
        app.world_mut().spawn(monitor).id()
    }

    fn wait(app: &mut App) {
        app.update();
        app.world_mut()
            .resource_mut::<Time<Real>>()
            .advance_by(SETTLES);
        app.update();
        app.update();
    }

    fn filled(app: &mut App) -> Vec<String> {
        let mut windows = app.world_mut().query::<(&Window, &ForMonitor)>();
        let mut names: Vec<String> = windows
            .iter(app.world())
            .map(|w| w.1.name.clone())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn one_window_for_each_monitor() {
        let mut app = app();
        app.insert_resource(FollowsMonitors);
        monitor(&mut app, "DP-1", 0);
        wait(&mut app);
        assert_eq!(filled(&mut app), ["DP-1"]);
        let second = monitor(&mut app, "DP-2", 1280);
        app.update();
        assert_eq!(filled(&mut app), ["DP-1"], "it takes a moment");
        wait(&mut app);
        assert_eq!(filled(&mut app), ["DP-1", "DP-2"]);
        app.world_mut().despawn(second);
        wait(&mut app);
        assert_eq!(filled(&mut app), ["DP-1"]);
        monitor(&mut app, "DP-2", 1280);
        wait(&mut app);
        assert_eq!(filled(&mut app), ["DP-1", "DP-2"]);
    }

    #[test]
    fn one_window_for_all_monitors() {
        let mut app = app();
        app.insert_resource(FollowsMonitors);
        let mut windows = app.world_mut().query::<&mut Window>();
        let mut window = windows.single_mut(app.world_mut()).unwrap();
        window.resolution.set_physical_resolution(2560, 720);
        monitor(&mut app, "DP-1", 0);
        monitor(&mut app, "DP-2", 1280);
        wait(&mut app);
        assert_eq!(filled(&mut app).len(), 1);
    }

    #[test]
    fn windows_that_someone_wants() {
        let mut app = app();
        let count = |app: &mut App| {
            let mut windows = app.world_mut().query::<&Window>();
            windows.iter(app.world()).count()
        };
        app.insert_resource(StartScreens(vec![None; 2]));
        app.update();
        assert_eq!(count(&mut app), 2);
        app.world_mut().resource_mut::<Screens>().wishes = vec![Wish::Add];
        app.update();
        assert_eq!(count(&mut app), 3);
        app.update();
        assert_eq!(count(&mut app), 3);
    }

    #[test]
    fn windows_for_phones() {
        let wanted = |text: &str| {
            let args: Vec<String> = text.split(' ').map(str::to_owned).collect();
            wanted_windows(&args)
        };
        let phone = Some(PHONE);
        assert_eq!(wanted("--fullscreen"), [None]);
        assert_eq!(wanted("--size 400x700"), [Some((400, 700))]);
        assert_eq!(
            wanted("--screens 2 --size 400x700"),
            [Some((400, 700)), None]
        );
        assert_eq!(wanted("--screens 0"), [None]);
        assert_eq!(wanted("--screens phone,desktop"), [phone, None]);
        assert_eq!(wanted("--screens desktop,phone"), [None, phone]);
        assert_eq!(wanted("--screens phone"), [phone]);
        let sized = wanted("--screens desktop,phone --size 360x640");
        assert_eq!(sized, [None, Some((360, 640))]);

        let mut app = app();
        app.insert_resource(StartScreens(wanted("--screens desktop,phone")));
        app.update();
        let mut windows = app.world_mut().query::<&Window>();
        let mut sizes: Vec<_> = windows
            .iter(app.world())
            .map(|w| w.physical_size())
            .collect();
        sizes.sort_by_key(|s| s.x);
        assert_eq!(sizes, [UVec2::new(390, 844), UVec2::new(1280, 720)]);
    }
}
