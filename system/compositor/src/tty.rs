//! TTY terminal emulation state and systems.
//!
//! Uses `alacritty_terminal` to process VT100/ANSI byte streams and renders
//! the terminal grid as Bevy Text entities (one per row).

use std::time::Instant;

use bevy::prelude::*;
use bevy::window::RequestRedraw;

use alacritty_terminal::Term;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::term::Config as TermConfig;
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::Flags as CellFlags;
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color as AnsiColor, CursorShape, NamedColor, Rgb};

use crate::components::ByoTty;
use crate::font::{FontQuery, FontStyleRequest};
use crate::id_map::IdMap;
use crate::props::tty::TtyProps;
use crate::terminal::{Listener, Told};
use crate::tree;
use crate::wake::Waker;

/// Terminal dimensions for `alacritty_terminal`.
struct TermSize {
    cols: usize,
    lines: usize,
}

impl Dimensions for TermSize {
    fn total_lines(&self) -> usize {
        self.lines
    }
    fn screen_lines(&self) -> usize {
        self.lines
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

// ---------------------------------------------------------------------------
// Render cache — keeps entity IDs so reconcile can update in place.
// ---------------------------------------------------------------------------

/// Cached state for a single styled run (cell container + text child).
struct CachedRun {
    cell_entity: Entity,
    text_entity: Entity,
    col: usize,
    cells: usize,
    text: String,
    /// As they are drawn, since programs can change what a color stands for
    fg: Color,
    bg: Color,
    looks: Looks,
}

/// How text looks besides its color
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Looks {
    bold: bool,
    italic: bool,
    underline: bool,
    strikeout: bool,
    dim: bool,
}

/// Cached state for a rendered row.
struct CachedRow {
    entity: Entity,
    runs: Vec<CachedRun>,
}

/// A cell of the grid, as far as drawing it goes.
#[derive(Clone, Copy)]
struct GridCell<'a> {
    c: char,
    /// Characters that combine with `c`.
    combining: &'a [char],
    fg: AnsiColor,
    bg: AnsiColor,
    /// Whether it also takes the next cell.
    wide: bool,
    looks: Looks,
}

/// Size of a tty's cells in logical pixels.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct CellSize(pub Vec2);

impl Default for CellSize {
    fn default() -> Self {
        Self(Vec2::new(8.4, 16.8))
    }
}

/// What a tty's text is drawn with.
#[derive(Debug, Clone, Default, PartialEq)]
struct TtyFont {
    size: f32,
    /// Upright, bold, italic, and both
    handles: [Option<Handle<Font>>; 4],
    /// The same with more fonts, for text that isn't ASCII.
    fallback: Option<FontSource>,
    cell: Vec2,
}

/// A freshly-built run with pre-resolved Bevy colors.
struct NewRun {
    text: String,
    /// Where it starts, and how many columns it takes.
    col: usize,
    cells: usize,
    #[cfg(test)]
    fg_ansi: AnsiColor,
    bg_ansi: AnsiColor,
    fg_color: Color,
    bg_color: Color,
    looks: Looks,
}

// ---------------------------------------------------------------------------
// TtyState component
// ---------------------------------------------------------------------------

/// VTE processor + terminal state, stored as a Bevy component.
#[derive(Component)]
#[require(CellSize)]
pub struct TtyState {
    term: Term<Listener>,
    events: Listener,
    pub told: Told,
    /// How far a program in it says that it is
    progress: crate::terminal::ProgressReader,
    /// It has a size that comes from the layout.
    pub is_laid_out: bool,
    /// Lines end with CR and LF, as a real terminal gets them.
    is_raw: bool,
    caret: Caret,
    /// What shows where the caret is, if it isn't a block
    caret_entity: Option<Entity>,
    processor: alacritty_terminal::vte::ansi::Processor,
    /// When someone looks whether an update is complete, if a program has only begun one
    looks_at: Option<Instant>,
    cols: usize,
    rows: usize,
    dirty: bool,
    /// Cached row/run entities for incremental reconciliation.
    rendered: Vec<CachedRow>,
    scrollback: usize,
    font: TtyFont,
    /// Set by resize() and font changes to force a full rebuild on next reconcile.
    force_rebuild: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
enum Caret {
    #[default]
    None,
    Outline,
    /// As programs want it
    Full,
}

/// Limit the size of a grid. A wide character needs two columns, and each cell
/// takes memory.
fn usable_grid(cols: usize, rows: usize) -> (usize, usize) {
    (cols.clamp(2, 1000), rows.clamp(1, 1000))
}

/// Most lines of scrollback that a tty can have.
const MAX_SCROLLBACK: usize = 10_000;

impl TtyState {
    /// Create a new terminal state with the given dimensions and scrollback.
    pub fn new(cols: usize, rows: usize, scrollback: usize) -> Self {
        let (cols, rows) = usable_grid(cols, rows);
        let scrollback = scrollback.min(MAX_SCROLLBACK);
        let size = TermSize { cols, lines: rows };
        let config = TermConfig {
            scrolling_history: scrollback,
            ..TermConfig::default()
        };
        let events = Listener::default();
        let term = Term::new(config, &size, events.clone());
        Self {
            term,
            events,
            told: Told::default(),
            progress: Default::default(),
            is_laid_out: false,
            is_raw: false,
            caret: Caret::None,
            caret_entity: None,
            processor: alacritty_terminal::vte::ansi::Processor::new(),
            looks_at: None,
            cols,
            rows,
            dirty: true, // render on first frame
            rendered: Vec::new(),
            scrollback,
            font: TtyFont::default(),
            force_rebuild: false,
        }
    }

    /// Feed raw bytes into the terminal emulator.
    ///
    /// Translates lone `\n` (LF) into `\r\n` (CR+LF) to mimic the kernel tty
    /// driver's `onlcr` behaviour, since passthrough bypasses the real tty.
    pub fn feed(&mut self, data: &[u8]) {
        self.progress.read(data);
        // Fast path: no newlines at all.
        if self.is_raw || !data.contains(&b'\n') {
            self.processor.advance(&mut self.term, data);
        } else {
            let mut start = 0;
            for i in 0..data.len() {
                if data[i] == b'\n' {
                    // Feed everything up to (not including) the LF.
                    if i > start {
                        self.processor.advance(&mut self.term, &data[start..i]);
                    }
                    // Insert CR+LF.
                    self.processor.advance(&mut self.term, b"\r\n");
                    start = i + 1;
                }
            }
            // Feed any remaining bytes after the last LF.
            if start < data.len() {
                self.processor.advance(&mut self.term, &data[start..]);
            }
        }
        self.dirty = true;
    }

    /// Until when what a program writes is held back, as it has said with `ESC [ ? 2026 h` that it
    /// isn't done.
    fn held_until(&self) -> Option<Instant> {
        self.processor.sync_timeout().sync_timeout()
    }

    /// Show what is held back, even if the program never says that it is done.
    fn release(&mut self) {
        self.processor.stop_sync(&mut self.term);
        self.dirty = true;
    }

    pub fn grid_size(&self) -> (usize, usize) {
        (self.cols, self.rows)
    }

    /// What programs in it have asked for since the last time
    pub fn term_events(&self) -> Vec<alacritty_terminal::event::Event> {
        self.events.take()
    }

    /// What is new about how far it is
    pub fn take_progress(&mut self) -> Option<crate::terminal::Progress> {
        self.progress.new.take()
    }

    pub fn mode(&self) -> &TermMode {
        self.term.mode()
    }

    pub fn term(&self) -> &Term<Listener> {
        &self.term
    }

    pub fn term_mut(&mut self) -> &mut Term<Listener> {
        &mut self.term
    }

    #[cfg(test)]
    pub fn has_caret_entity(&self) -> bool {
        self.caret_entity.is_some()
    }

    pub fn redraw(&mut self) {
        self.dirty = true;
    }

    /// Change how many lines are kept that scrolled out of view.
    fn set_scrollback(&mut self, scrollback: usize) {
        let scrollback = scrollback.min(MAX_SCROLLBACK);
        if scrollback != self.scrollback {
            self.scrollback = scrollback;
            self.term.set_options(TermConfig {
                scrolling_history: scrollback,
                ..TermConfig::default()
            });
        }
    }

    /// Read the current cursor position as (column, row).
    pub fn cursor_point(&self) -> (usize, usize) {
        let content = self.term.renderable_content();
        (
            content.cursor.point.column.0,
            content.cursor.point.line.0 as usize,
        )
    }

    /// Resize the terminal grid.
    pub fn resize(&mut self, cols: usize, rows: usize) {
        let (cols, rows) = usable_grid(cols, rows);
        if cols != self.cols || rows != self.rows {
            self.cols = cols;
            self.rows = rows;
            let size = TermSize { cols, lines: rows };
            self.term.resize(size);
            self.dirty = true;
            self.force_rebuild = true;
        }
    }
}

// ---------------------------------------------------------------------------
// Systems
// ---------------------------------------------------------------------------

/// PostUpdate system: resolves the font of each tty, which gives the size of its
/// cells. Fonts load in the background, so that can change by itself.
pub fn update_tty_fonts(
    mut ttys: Query<(&TtyProps, &mut TtyState, &mut CellSize)>,
    mut font_store: ResMut<crate::font::FontStore>,
    fonts: Res<Assets<Font>>,
    asset_server: Res<AssetServer>,
) {
    for (props, mut state, mut cell_size) in &mut ttys {
        let resolved = crate::style::resolve_tty_props(props);

        // The cells have the size of the first font, so it has to be a known one.
        let default = &font_store.default_tty_family;
        let families = font_store.families(resolved.font_family.as_deref(), default);
        let family = families.iter().find(|f| font_store.has(f));
        let handles =
            [(400, false), (700, false), (400, true), (700, true)].map(|(weight, italic)| {
                let query = FontQuery {
                    weight,
                    style: match italic {
                        true => FontStyleRequest::Italic,
                        false => FontStyleRequest::Normal,
                    },
                    ..FontQuery::default()
                };
                font_store.resolve_font(family?, &query, &asset_server)
            });
        let handle = handles[0].clone();
        let advance = handle
            .as_ref()
            .and_then(|h| font_store.digit_width(h, &fonts))
            .unwrap_or(DEFAULT_ADVANCE);
        let size = resolved.font_size;
        let mut cell = Vec2::new(size * advance, size * 1.2);
        let theme = crate::style::theme::current();
        if theme.smoothing(size) == bevy::text::FontSmoothing::None {
            // Letters are a whole number of pixels wide then.
            cell.x = (cell.x * theme.density).round().max(1.0) / theme.density;
        }
        if state.font.handles != handles || state.font.size != size || state.font.cell != cell {
            let first = handle.clone();
            state.font = TtyFont {
                size,
                handles,
                fallback: first.map(|h| font_store.tty_font_source(h, &asset_server)),
                cell,
            };
            state.force_rebuild = true;
            state.dirty = true;
        }
        if state.scrollback != (resolved.scrollback as usize).min(MAX_SCROLLBACK) {
            state.set_scrollback(resolved.scrollback as usize);
        }
        let caret = match (props.caret.as_deref(), props.interactive) {
            (Some("none"), _) | (None, false) => Caret::None,
            (Some("outline"), _) => Caret::Outline,
            _ => Caret::Full,
        };
        if state.caret != caret || state.is_raw != props.interactive {
            state.caret = caret;
            state.is_raw = props.interactive;
            state.dirty = true;
        }
        cell_size.set_if_neq(CellSize(cell));
    }
}

/// How wide the characters of most monospace fonts are, in em.
const DEFAULT_ADVANCE: f32 = 0.6;

/// PostUpdate system: calculates terminal grid size from layout dimensions.
///
/// If the tty has fixed `cols`/`rows` (via wire prop or class), those are used directly.
/// Otherwise, dimensions are auto-calculated from the container's computed size and font metrics.
#[allow(clippy::type_complexity)]
pub fn resize_tty(
    mut ttys: Query<
        (&ComputedNode, &TtyProps, &CellSize, &mut TtyState),
        Or<(Changed<ComputedNode>, Changed<TtyProps>, Changed<CellSize>)>,
    >,
) {
    for (computed, props, CellSize(cell), mut state) in &mut ttys {
        let resolved = crate::style::resolve_tty_props(props);
        // Without borders and padding
        let space = computed.content_box().size() * computed.inverse_scale_factor;
        // A bit more, so that a size that was made for a number of cells fits it.
        let fitting = |space: f32, cell: f32| (space / cell + 0.01).floor().max(1.0) as usize;

        let cols = match resolved.cols {
            Some(cols) => cols as usize,
            None => fitting(space.x, cell.x),
        };
        let rows = match resolved.rows {
            Some(rows) => rows as usize,
            None => fitting(space.y, cell.y),
        };
        // Before its first layout it has no size.
        if computed.size() == Vec2::ZERO && (resolved.cols.is_none() || resolved.rows.is_none()) {
            continue;
        }
        state.is_laid_out = true;
        if (cols, rows) != (state.cols, state.rows) {
            state.resize(cols, rows);
        }
    }
}

/// PostUpdate system: incrementally reconciles text children for dirty TTY entities.
///
/// Reuses existing row/run entities when possible — only updates `Text`, `TextColor`,
/// and `BackgroundColor` in place. Spawns/despawns entities only when the row count
/// or run structure within a row actually changes.
pub fn reconcile_tty(
    mut commands: Commands,
    mut ttys: Query<(Entity, &mut TtyState), With<ByoTty>>,
    mut texts: Query<&mut Text, Without<ByoTty>>,
    mut text_colors: Query<&mut TextColor, Without<ByoTty>>,
    mut cells: Query<(&mut Node, &mut BackgroundColor), Without<ByoTty>>,
    mut redraw: MessageWriter<RequestRedraw>,
    waker: Option<Res<Waker>>,
) {
    let now = Instant::now();
    let default_bg = AnsiColor::Named(alacritty_terminal::vte::ansi::NamedColor::Background);

    for (entity, mut state) in &mut ttys {
        if let Some(until) = state.held_until() {
            if until <= now {
                state.release();
            } else if state.looks_at != Some(until) {
                state.looks_at = Some(until);
                if let Some(waker) = &waker {
                    crate::render::skip::wake_after(waker, until - now);
                }
            }
        }
        if !state.dirty {
            continue;
        }
        state.dirty = false;
        let font = state.font.clone();

        if state.force_rebuild {
            for row in state.rendered.drain(..) {
                commands.entity(row.entity).despawn();
            }
            state.force_rebuild = false;
        }

        // Phase 1: build new row/run data from the terminal grid.
        // This borrows `state.term` via `renderable_content()`, so we collect
        // everything into owned data before touching `state.rendered`.
        let mut caret = None;
        let new_rows = {
            let content = state.term.renderable_content();
            let colors = content.colors;
            let num_cols = state.cols;
            let num_rows = state.rows;

            // Collect cells into rows.
            let blank = GridCell {
                c: ' ',
                combining: &[],
                fg: AnsiColor::Named(alacritty_terminal::vte::ansi::NamedColor::Foreground),
                bg: default_bg,
                wide: false,
                looks: Looks::default(),
            };
            let mut rows = vec![vec![blank; num_cols]; num_rows];

            // What scrolled out of view has negative lines.
            let offset = content.display_offset as i32;
            let selection = content.selection;
            for cell in content.display_iter {
                let point = cell.point;
                let row = (point.line.0 + offset) as usize;
                let col = point.column.0;
                if row < num_rows && col < num_cols {
                    let flags = cell.flags;
                    if flags.contains(CellFlags::WIDE_CHAR_SPACER) {
                        continue;
                    }
                    let (fg, bg) = if flags.contains(CellFlags::INVERSE) {
                        (cell.bg, cell.fg)
                    } else {
                        (cell.fg, cell.bg)
                    };
                    let bg = match selection {
                        Some(s) if s.contains(point) => AnsiColor::Spec(SELECTED),
                        _ => bg,
                    };
                    let is_hidden = flags.contains(CellFlags::HIDDEN);
                    rows[row][col] = GridCell {
                        // Tabs are in the grid so that they can be copied.
                        c: match cell.c.is_control() || is_hidden {
                            true => ' ',
                            false => cell.c,
                        },
                        combining: cell.zerowidth().unwrap_or_default(),
                        fg,
                        bg,
                        wide: flags.contains(CellFlags::WIDE_CHAR),
                        looks: Looks::of(flags),
                    };
                }
            }

            let cursor = content.cursor;
            let at = (cursor.point.line.0 + offset, cursor.point.column.0);
            let shape = match state.caret {
                Caret::None => CursorShape::Hidden,
                Caret::Outline if cursor.shape != CursorShape::Hidden => CursorShape::HollowBlock,
                _ => cursor.shape,
            };
            let cell = usize::try_from(at.0).ok().and_then(|r| rows.get_mut(r));
            if let Some(cell) = cell.and_then(|r| r.get_mut(at.1)) {
                match shape {
                    CursorShape::Hidden => {}
                    CursorShape::Block => (cell.fg, cell.bg) = (cell.bg, cell.fg),
                    shape => caret = Some((shape, at.0 as usize, at.1, cell.wide)),
                }
            }

            // Build runs per row with pre-resolved Bevy colors.
            build_all_runs(&rows, colors, &default_bg)
        };
        // `content` is dropped — `state.term` borrow released.

        // Phase 2: diff new_rows against the cache and update in place.
        let old_count = state.rendered.len();
        let new_count = new_rows.len();

        // Update/reuse existing rows.
        for (i, new_runs) in new_rows.iter().enumerate().take(old_count.min(new_count)) {
            // What isn't ASCII has another font.
            let old = state.rendered[i].runs.iter();
            let old = old.map(|r| (r.looks, r.text.is_ascii()));
            if old.eq(new_runs.iter().map(|r| (r.looks, r.text.is_ascii()))) {
                // Same run structure — update components in place.
                for (j, new_r) in new_runs.iter().enumerate() {
                    let text_entity = state.rendered[i].runs[j].text_entity;
                    let cell_entity = state.rendered[i].runs[j].cell_entity;

                    if state.rendered[i].runs[j].text != new_r.text {
                        if let Ok(mut t) = texts.get_mut(text_entity) {
                            t.0.clone_from(&new_r.text);
                        }
                        state.rendered[i].runs[j].text.clone_from(&new_r.text);
                    }
                    if state.rendered[i].runs[j].fg != new_r.fg_color {
                        if let Ok(mut tc) = text_colors.get_mut(text_entity) {
                            *tc = TextColor(new_r.fg_color);
                        }
                        state.rendered[i].runs[j].fg = new_r.fg_color;
                    }
                    let old = &mut state.rendered[i].runs[j];
                    let moved = (old.col, old.cells) != (new_r.col, new_r.cells);
                    if (old.bg != new_r.bg_color || moved)
                        && let Ok((mut node, mut background)) = cells.get_mut(cell_entity)
                    {
                        *background = BackgroundColor(new_r.bg_color);
                        *node = run_node(new_r, font.cell);
                    }
                    old.bg = new_r.bg_color;
                    old.col = new_r.col;
                    old.cells = new_r.cells;
                }
            } else {
                // Different run count — rebuild this row's children.
                let row_entity = state.rendered[i].entity;
                for old_run in &state.rendered[i].runs {
                    commands.entity(old_run.cell_entity).despawn();
                }
                state.rendered[i].runs = spawn_runs(&mut commands, row_entity, new_runs, &font);
            }
        }

        // Spawn new rows beyond old count.
        for new_runs in new_rows.iter().skip(old_count) {
            let cols = state.cols;
            let cached = spawn_full_row(&mut commands, entity, new_runs, cols, &font);
            state.rendered.push(cached);
        }

        // Despawn excess old rows.
        for row in state.rendered.drain(new_count..) {
            commands.entity(row.entity).despawn();
        }

        if let Some(old) = state.caret_entity.take() {
            commands.entity(old).try_despawn();
        }
        if let Some((shape, row, col, wide)) = caret
            && let Some(row) = state.rendered.get(row)
        {
            let row = row.entity;
            let node = caret_node(shape, col, wide, font.cell);
            let color = default_named_color(NamedColor::Cursor);
            let is_hollow = shape == CursorShape::HollowBlock;
            let back = if is_hollow { Color::NONE } else { color };
            let entity = commands.spawn((
                node,
                BackgroundColor(back),
                BorderColor::all(color),
                Pickable::IGNORE,
                ChildOf(row),
            ));
            state.caret_entity = Some(entity.id());
        }

        redraw.write(RequestRedraw);
    }
}

/// What is selected
const SELECTED: Rgb = Rgb {
    r: 38,
    g: 79,
    b: 140,
};

impl Looks {
    fn of(flags: CellFlags) -> Self {
        Self {
            bold: flags.contains(CellFlags::BOLD),
            italic: flags.contains(CellFlags::ITALIC),
            underline: flags.intersects(CellFlags::ALL_UNDERLINES),
            strikeout: flags.contains(CellFlags::STRIKEOUT),
            dim: flags.contains(CellFlags::DIM),
        }
    }
}

fn caret_node(shape: CursorShape, col: usize, wide: bool, cell: Vec2) -> Node {
    let width = if wide { cell.x * 2.0 } else { cell.x };
    let line = (cell.y / 10.0).round().max(1.0);
    let (width, height, border) = match shape {
        CursorShape::Beam => (line, cell.y, 0.0),
        CursorShape::Underline => (width, line, 0.0),
        _ => (width, cell.y, 1.0),
    };
    Node {
        position_type: PositionType::Absolute,
        left: Val::Px(col as f32 * cell.x),
        top: Val::Px(cell.y - height),
        width: Val::Px(width),
        height: Val::Px(height),
        border: UiRect::all(Val::Px(border)),
        ..default()
    }
}

// ---------------------------------------------------------------------------
// Run building helpers
// ---------------------------------------------------------------------------

/// Build runs for all rows, pre-resolving AnsiColor → Bevy Color.
fn build_all_runs(
    rows: &[Vec<GridCell>],
    colors: &alacritty_terminal::term::color::Colors,
    default_bg: &AnsiColor,
) -> Vec<Vec<NewRun>> {
    rows.iter()
        .map(|row| build_row_runs(row, colors, default_bg))
        .collect()
}

/// Group consecutive same-styled cells into runs, trimming trailing blanks.
///
/// Wide characters get a run of their own: they come from another font, whose
/// characters needn't be exactly two cells wide. So what follows isn't moved.
fn build_row_runs(
    row: &[GridCell],
    colors: &alacritty_terminal::term::color::Colors,
    default_bg: &AnsiColor,
) -> Vec<NewRun> {
    let mut runs = Vec::new();
    let mut start = 0;

    while start < row.len() {
        let GridCell {
            fg,
            bg,
            wide,
            looks,
            ..
        } = row[start];
        let cells = if wide {
            2.min(row.len() - start)
        } else {
            let same = |c: &&GridCell| (c.fg, c.bg, c.looks) == (fg, bg, looks) && !c.wide;
            row[start..].iter().take_while(same).count()
        };
        let end = start + cells;
        let drawn = if wide { start + 1 } else { end };
        let text: String = row[start..drawn]
            .iter()
            .flat_map(|cell| std::iter::once(&cell.c).chain(cell.combining))
            .collect();
        let fg_color = ansi_color_to_bevy(fg, colors);
        let fg_color = match looks.dim {
            true => fg_color.with_alpha(0.6),
            false => fg_color,
        };
        let bg_color = if bg != *default_bg {
            ansi_color_to_bevy(bg, colors)
        } else {
            Color::NONE
        };
        runs.push(NewRun {
            text,
            col: start,
            cells,
            #[cfg(test)]
            fg_ansi: fg,
            bg_ansi: bg,
            fg_color,
            bg_color,
            looks,
        });
        start = end;
    }

    // Trim trailing whitespace-only runs with default styling.
    while let Some(run) = runs.last() {
        let is_plain = !run.looks.underline && !run.looks.strikeout;
        if is_plain && run.bg_ansi == *default_bg && run.text.chars().all(|c| c == ' ') {
            runs.pop();
        } else {
            break;
        }
    }

    runs
}

// ---------------------------------------------------------------------------
// Entity spawning helpers
// ---------------------------------------------------------------------------

/// Spawn a complete row entity with its run children. Returns the cache entry.
///
/// None of these can be hit by the pointer, only the tty itself.
fn spawn_full_row(
    commands: &mut Commands,
    tty_entity: Entity,
    runs: &[NewRun],
    cols: usize,
    font: &TtyFont,
) -> CachedRow {
    let row_entity = commands
        .spawn((
            Node {
                width: Val::Px(cols as f32 * font.cell.x),
                height: Val::Px(font.cell.y),
                flex_shrink: 0.0,
                align_self: AlignSelf::FlexStart,
                overflow: Overflow::clip(),
                ..default()
            },
            Pickable::IGNORE,
            ChildOf(tty_entity),
        ))
        .id();

    let cached_runs = spawn_runs(commands, row_entity, runs, font);
    CachedRow {
        entity: row_entity,
        runs: cached_runs,
    }
}

/// The node of a run: exactly the cells that it takes.
fn run_node(run: &NewRun, cell: Vec2) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: Val::Px(run.col as f32 * cell.x),
        width: Val::Px(run.cells as f32 * cell.x),
        height: Val::Px(cell.y),
        ..default()
    }
}

/// Spawn run children (cell + text) inside an existing row entity.
fn spawn_runs(
    commands: &mut Commands,
    row_entity: Entity,
    runs: &[NewRun],
    font: &TtyFont,
) -> Vec<CachedRun> {
    runs.iter()
        .map(|run| {
            let cell_entity = commands
                .spawn((
                    run_node(run, font.cell),
                    BackgroundColor(run.bg_color),
                    Pickable::IGNORE,
                    ChildOf(row_entity),
                ))
                .id();

            let mut text_font = TextFont {
                font_size: FontSize::Px(font.size),
                font_smoothing: crate::style::theme::current().smoothing(font.size),
                ..default()
            };
            if !run.text.is_ascii()
                && let Some(fallback) = &font.fallback
            {
                text_font.font = fallback.clone();
            } else {
                let Looks { bold, italic, .. } = run.looks;
                let handle = &font.handles[usize::from(bold) + 2 * usize::from(italic)];
                if let Some(handle) = handle.as_ref().or(font.handles[0].as_ref()) {
                    text_font.font = handle.clone().into();
                }
            }
            if run.looks.bold {
                text_font.weight = bevy::text::FontWeight(700);
            }

            let text_entity = commands
                .spawn((
                    Text::new(&run.text),
                    text_font,
                    TextColor(run.fg_color),
                    // Rounding must not make the end of a run wrap.
                    TextLayout::no_wrap(),
                    Pickable::IGNORE,
                    ChildOf(cell_entity),
                ))
                .id();
            let mut text = commands.entity(text_entity);
            if run.looks.underline {
                text.insert(bevy::text::Underline);
            }
            if run.looks.strikeout {
                text.insert(bevy::text::Strikethrough);
            }

            CachedRun {
                cell_entity,
                text_entity,
                col: run.col,
                cells: run.cells,
                text: run.text.clone(),
                fg: run.fg_color,
                bg: run.bg_color,
                looks: run.looks,
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Root tty setup
// ---------------------------------------------------------------------------

/// Spawn the implicit root tty entity — the default passthrough target.
/// Absolutely positioned and transparent so normal views show through it.
pub fn setup_root_tty(mut commands: Commands, mut id_map: ResMut<IdMap>) {
    // It also starts with a class, because its style is derived from that.
    let tty_props = TtyProps {
        class: Some("absolute".into()),
        ..default()
    };
    let resolved = crate::style::resolve_tty_props(&tty_props);
    let state = TtyState::new(80, 24, resolved.scrollback as usize);
    let entity = commands
        .spawn((
            ByoTty,
            tree::ByoNode::new(Some("/"), "tty"),
            tty_props,
            state,
            crate::kitty_gfx::placement::TtyPlacements::default(),
            Node::default(),
            BackgroundColor::default(),
            BorderColor::default(),
            BoxShadow::default(),
            crate::render::group::Effects::default(),
            crate::transition::state::ActiveTransitions::default(),
            GlobalZIndex(i32::MIN),
        ))
        .id();
    id_map.insert("/".to_string(), entity);
    info!("root tty spawned: {entity:?}");
}

// ---------------------------------------------------------------------------
// ANSI color conversion
// ---------------------------------------------------------------------------

/// Convert an alacritty ANSI color to a Bevy Color, using the terminal palette.
fn ansi_color_to_bevy(
    color: AnsiColor,
    palette: &alacritty_terminal::term::color::Colors,
) -> Color {
    match color {
        AnsiColor::Named(named) => {
            if let Some(rgb) = palette[named] {
                Color::srgb_u8(rgb.r, rgb.g, rgb.b)
            } else {
                default_named_color(named)
            }
        }
        AnsiColor::Spec(rgb) => Color::srgb_u8(rgb.r, rgb.g, rgb.b),
        AnsiColor::Indexed(idx) => {
            if let Some(rgb) = palette[idx as usize] {
                Color::srgb_u8(rgb.r, rgb.g, rgb.b)
            } else {
                default_indexed_color(idx)
            }
        }
    }
}

/// The color that a program asks for by its number. Those from 256 have names.
pub fn palette_color(index: usize, state: &TtyState) -> Color {
    let palette: &Colors = state.term.colors();
    let known = (index < alacritty_terminal::term::color::COUNT).then(|| palette[index]);
    if let Some(rgb) = known.flatten() {
        return Color::srgb_u8(rgb.r, rgb.g, rgb.b);
    }
    match index {
        0..=255 => default_indexed_color(index as u8),
        257 => default_named_color(NamedColor::Background),
        _ => default_named_color(NamedColor::Foreground),
    }
}

/// Default ANSI named colors when the palette doesn't override them.
fn default_named_color(named: alacritty_terminal::vte::ansi::NamedColor) -> Color {
    use alacritty_terminal::vte::ansi::NamedColor::*;
    match named {
        Black | DimBlack => Color::srgb_u8(0, 0, 0),
        Red => Color::srgb_u8(205, 49, 49),
        Green => Color::srgb_u8(13, 188, 121),
        Yellow => Color::srgb_u8(229, 229, 16),
        Blue => Color::srgb_u8(36, 114, 200),
        Magenta => Color::srgb_u8(188, 63, 188),
        Cyan => Color::srgb_u8(17, 168, 205),
        White => Color::srgb_u8(229, 229, 229),
        BrightBlack => Color::srgb_u8(102, 102, 102),
        BrightRed | DimRed => Color::srgb_u8(241, 76, 76),
        BrightGreen | DimGreen => Color::srgb_u8(35, 209, 139),
        BrightYellow | DimYellow => Color::srgb_u8(245, 245, 67),
        BrightBlue | DimBlue => Color::srgb_u8(59, 142, 234),
        BrightMagenta | DimMagenta => Color::srgb_u8(214, 112, 214),
        BrightCyan | DimCyan => Color::srgb_u8(41, 184, 219),
        BrightWhite | DimWhite => Color::srgb_u8(255, 255, 255),
        Foreground | BrightForeground | DimForeground => Color::srgb_u8(229, 229, 229),
        Background => Color::srgb_u8(0, 0, 0),
        Cursor => Color::srgb_u8(229, 229, 229),
    }
}

/// Default 256-color palette for indexed colors.
fn default_indexed_color(idx: u8) -> Color {
    match idx {
        // Standard colors (0-15) handled by Named, but may arrive here
        0 => Color::srgb_u8(0, 0, 0),
        1 => Color::srgb_u8(205, 49, 49),
        2 => Color::srgb_u8(13, 188, 121),
        3 => Color::srgb_u8(229, 229, 16),
        4 => Color::srgb_u8(36, 114, 200),
        5 => Color::srgb_u8(188, 63, 188),
        6 => Color::srgb_u8(17, 168, 205),
        7 => Color::srgb_u8(229, 229, 229),
        8 => Color::srgb_u8(102, 102, 102),
        9 => Color::srgb_u8(241, 76, 76),
        10 => Color::srgb_u8(35, 209, 139),
        11 => Color::srgb_u8(245, 245, 67),
        12 => Color::srgb_u8(59, 142, 234),
        13 => Color::srgb_u8(214, 112, 214),
        14 => Color::srgb_u8(41, 184, 219),
        15 => Color::srgb_u8(255, 255, 255),
        // 216-color cube (16-231)
        16..=231 => {
            let n = idx - 16;
            let r = (n / 36) % 6;
            let g = (n / 6) % 6;
            let b = n % 6;
            let to_val = |c: u8| if c == 0 { 0u8 } else { 55 + 40 * c };
            Color::srgb_u8(to_val(r), to_val(g), to_val(b))
        }
        // Grayscale (232-255)
        232..=255 => {
            let v = 8 + 10 * (idx - 232);
            Color::srgb_u8(v, v, v)
        }
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    const FG: AnsiColor = AnsiColor::Named(NamedColor::Foreground);
    const BG: AnsiColor = AnsiColor::Named(NamedColor::Background);
    const RED: AnsiColor = AnsiColor::Named(NamedColor::Red);
    const GREEN: AnsiColor = AnsiColor::Named(NamedColor::Green);
    const BLUE: AnsiColor = AnsiColor::Named(NamedColor::Blue);

    fn make_state(cols: usize, rows: usize) -> TtyState {
        TtyState::new(cols, rows, 100)
    }

    /// Read back the grid as one string per row, trailing spaces trimmed.
    fn grid_text(state: &TtyState) -> Vec<String> {
        let content = state.term.renderable_content();
        let mut rows = vec![vec![' '; state.cols]; state.rows];
        for cell in content.display_iter {
            let r = cell.point.line.0 as usize;
            let c = cell.point.column.0;
            if r < state.rows && c < state.cols {
                rows[r][c] = cell.c;
            }
        }
        rows.iter()
            .map(|r| r.iter().collect::<String>().trim_end().to_string())
            .collect()
    }

    /// Read back grid cells with fg/bg colors (applies inverse, skips spacers).
    fn grid_cells(state: &TtyState) -> Vec<Vec<(char, AnsiColor, AnsiColor)>> {
        let content = state.term.renderable_content();
        let mut rows = vec![vec![(' ', FG, BG); state.cols]; state.rows];
        for cell in content.display_iter {
            let r = cell.point.line.0 as usize;
            let c = cell.point.column.0;
            if r < state.rows && c < state.cols {
                let flags = cell.flags;
                if flags.contains(CellFlags::WIDE_CHAR_SPACER) {
                    continue;
                }
                let (fg, bg) = if flags.contains(CellFlags::INVERSE) {
                    (cell.bg, cell.fg)
                } else {
                    (cell.fg, cell.bg)
                };
                rows[r][c] = (cell.c, fg, bg);
            }
        }
        rows
    }

    /// Build runs from a manually-constructed row using a fresh terminal palette.
    fn test_runs(row: &[(char, AnsiColor, AnsiColor)]) -> Vec<NewRun> {
        let row = row.iter().map(|&(c, fg, bg)| GridCell {
            c,
            combining: &[],
            fg,
            bg,
            wide: false,
            looks: Looks::default(),
        });
        let state = make_state(10, 1);
        let content = state.term.renderable_content();
        build_row_runs(&row.collect::<Vec<_>>(), content.colors, &BG)
    }

    // -----------------------------------------------------------------------
    // feed() tests
    // -----------------------------------------------------------------------

    #[test]
    fn feed_simple_text() {
        let mut state = make_state(80, 24);
        state.feed(b"hello");
        let rows = grid_text(&state);
        assert_eq!(rows[0], "hello");
    }

    #[test]
    fn feed_newline_crlf() {
        let mut state = make_state(80, 24);
        state.feed(b"a\nb");
        let rows = grid_text(&state);
        assert_eq!(rows[0], "a");
        assert_eq!(rows[1], "b");
    }

    #[test]
    fn feed_no_newline_fast_path() {
        let mut state = make_state(80, 24);
        state.feed(b"abcdef");
        let rows = grid_text(&state);
        assert_eq!(rows[0], "abcdef");
        // No content on row 1
        assert_eq!(rows[1], "");
    }

    #[test]
    fn feed_ansi_color() {
        let mut state = make_state(80, 24);
        // ESC[31m = set fg red, ESC[0m = reset
        state.feed(b"\x1b[31mred\x1b[0m");
        let cells = grid_cells(&state);
        // First three cells should have red foreground
        assert_eq!(cells[0][0].0, 'r');
        assert_eq!(cells[0][0].1, RED);
        assert_eq!(cells[0][1].0, 'e');
        assert_eq!(cells[0][1].1, RED);
        assert_eq!(cells[0][2].0, 'd');
        assert_eq!(cells[0][2].1, RED);
    }

    #[test]
    fn feed_column_wrap() {
        let mut state = make_state(5, 3);
        state.feed(b"abcdefgh");
        let rows = grid_text(&state);
        assert_eq!(rows[0], "abcde");
        assert_eq!(rows[1], "fgh");
    }

    // -----------------------------------------------------------------------
    // cursor_point() tests
    // -----------------------------------------------------------------------

    #[test]
    fn cursor_point_initial() {
        let state = make_state(80, 24);
        assert_eq!(state.cursor_point(), (0, 0));
    }

    #[test]
    fn cursor_point_after_text() {
        let mut state = make_state(80, 24);
        state.feed(b"hello");
        assert_eq!(state.cursor_point(), (5, 0));
    }

    #[test]
    fn cursor_point_after_newline() {
        let mut state = make_state(80, 24);
        state.feed(b"hello\nworld");
        // After "hello\n" cursor is at col 0, row 1; after "world" it's at col 5, row 1
        assert_eq!(state.cursor_point(), (5, 1));
    }

    #[test]
    fn cursor_point_after_cup() {
        let mut state = make_state(80, 24);
        // VT100 CUP: \e[row;colH (1-based)
        state.feed(b"\x1b[10;20H");
        // cursor_point returns 0-based
        assert_eq!(state.cursor_point(), (19, 9));
    }

    // -----------------------------------------------------------------------
    // resize() tests
    // -----------------------------------------------------------------------

    #[test]
    fn resize_shrink() {
        let mut state = make_state(80, 24);
        state.dirty = false;
        state.resize(40, 12);
        assert_eq!(state.cols, 40);
        assert_eq!(state.rows, 12);
        assert!(state.dirty);
        assert!(state.force_rebuild);
    }

    #[test]
    fn resize_noop() {
        let mut state = make_state(80, 24);
        state.dirty = false;
        state.force_rebuild = false;
        state.resize(80, 24);
        assert!(!state.dirty, "same dimensions should not set dirty");
        assert!(!state.force_rebuild);
    }

    #[test]
    fn resize_sets_force_rebuild() {
        let mut state = make_state(80, 24);
        state.force_rebuild = false;
        state.resize(100, 30);
        assert!(state.force_rebuild);
        assert!(state.dirty);
    }

    // -----------------------------------------------------------------------
    // build_row_runs() tests
    // -----------------------------------------------------------------------

    #[test]
    fn runs_single_style() {
        let row = vec![('a', FG, BG), ('b', FG, BG), ('c', FG, BG)];
        let runs = test_runs(&row);
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].text, "abc");
        assert_eq!(runs[0].fg_ansi, FG);
        assert_eq!(runs[0].bg_ansi, BG);
    }

    #[test]
    fn runs_alternating_styles() {
        let row = vec![('r', RED, BG), ('g', GREEN, BG), ('b', BLUE, BG)];
        let runs = test_runs(&row);
        assert_eq!(runs.len(), 3);
        assert_eq!(runs[0].text, "r");
        assert_eq!(runs[0].fg_ansi, RED);
        assert_eq!(runs[1].text, "g");
        assert_eq!(runs[1].fg_ansi, GREEN);
        assert_eq!(runs[2].text, "b");
        assert_eq!(runs[2].fg_ansi, BLUE);
    }

    #[test]
    fn runs_empty_row() {
        // All spaces with default bg → trimmed to empty
        let row = vec![(' ', FG, BG), (' ', FG, BG), (' ', FG, BG)];
        let runs = test_runs(&row);
        assert!(runs.is_empty());
    }

    #[test]
    fn runs_trailing_whitespace_trimmed() {
        let row = vec![('a', FG, BG), (' ', FG, BG), (' ', FG, BG)];
        let runs = test_runs(&row);
        // "a" run + trailing spaces with default bg → trailing run trimmed
        // The first run "a  " is one run (same style), but trailing spaces
        // within a run don't get trimmed — only trailing RUNS are trimmed.
        // Since all three cells share the same style, it's one run "a  ".
        // "a  " has trailing spaces but is not all-spaces, so it stays.
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].text, "a  ");
    }

    #[test]
    fn runs_trailing_bg_not_trimmed() {
        // Trailing spaces with non-default bg should NOT be trimmed
        let row = vec![('a', FG, BG), (' ', FG, RED), (' ', FG, RED)];
        let runs = test_runs(&row);
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].text, "a");
        assert_eq!(runs[1].text, "  ");
        assert_eq!(runs[1].bg_ansi, RED);
    }

    #[test]
    fn runs_mixed_trim() {
        // Colored text followed by default-bg spaces: spaces trimmed
        let row = vec![('x', RED, BG), ('y', RED, BG), (' ', FG, BG), (' ', FG, BG)];
        let runs = test_runs(&row);
        // "xy" (red) + "  " (default) → trailing run trimmed
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].text, "xy");
    }

    // -----------------------------------------------------------------------
    // Color conversion tests
    // -----------------------------------------------------------------------

    #[test]
    fn color_named_red() {
        let c = default_named_color(NamedColor::Red);
        assert_eq!(c, Color::srgb_u8(205, 49, 49));
    }

    #[test]
    fn color_named_foreground() {
        let c = default_named_color(NamedColor::Foreground);
        assert_eq!(c, Color::srgb_u8(229, 229, 229));
    }

    #[test]
    fn color_spec_rgb() {
        let state = make_state(10, 1);
        let content = state.term.renderable_content();
        let rgb = alacritty_terminal::vte::ansi::Rgb {
            r: 100,
            g: 150,
            b: 200,
        };
        let c = ansi_color_to_bevy(AnsiColor::Spec(rgb), content.colors);
        assert_eq!(c, Color::srgb_u8(100, 150, 200));
    }

    #[test]
    fn color_indexed_cube() {
        // Index 16 = first entry of 6×6×6 cube: rgb(0,0,0)
        let c = default_indexed_color(16);
        assert_eq!(c, Color::srgb_u8(0, 0, 0));
        // Index 21 = (0,0,5) → rgb(0, 0, 255)
        let c = default_indexed_color(21);
        assert_eq!(c, Color::srgb_u8(0, 0, 255));
    }

    #[test]
    fn color_indexed_grayscale() {
        // Index 232 = first grayscale: 8 + 10*(232-232) = 8
        let c = default_indexed_color(232);
        assert_eq!(c, Color::srgb_u8(8, 8, 8));
        // Index 255 = last grayscale: 8 + 10*23 = 238
        let c = default_indexed_color(255);
        assert_eq!(c, Color::srgb_u8(238, 238, 238));
    }

    // -----------------------------------------------------------------------
    // Integration: feed + grid readback
    // -----------------------------------------------------------------------

    #[test]
    fn integration_colored_text_readback() {
        let mut state = make_state(80, 24);
        // Red "hi" then green "ok"
        state.feed(b"\x1b[31mhi\x1b[32mok\x1b[0m");
        let cells = grid_cells(&state);
        assert_eq!(cells[0][0], ('h', RED, BG));
        assert_eq!(cells[0][1], ('i', RED, BG));
        assert_eq!(cells[0][2], ('o', GREEN, BG));
        assert_eq!(cells[0][3], ('k', GREEN, BG));
    }

    #[test]
    fn integration_inverse_video() {
        let mut state = make_state(80, 24);
        // ESC[7m = reverse video
        state.feed(b"\x1b[7mflip\x1b[0m");
        let cells = grid_cells(&state);
        // In inverse mode, fg and bg swap. The default fg becomes bg and vice versa.
        assert_eq!(cells[0][0].0, 'f');
        // After inverse: fg should be Background, bg should be Foreground
        assert_eq!(cells[0][0].1, BG); // fg is now the background color
        assert_eq!(cells[0][0].2, FG); // bg is now the foreground color
    }

    #[test]
    fn integration_wide_char() {
        let mut state = make_state(80, 24);
        // Feed a CJK character (full-width) followed by a normal char
        state.feed("全a".as_bytes());
        let cells = grid_cells(&state);
        // '全' occupies col 0 (the spacer at col 1 is skipped by grid_cells)
        assert_eq!(cells[0][0].0, '全');
        // col 1 is the spacer — grid_cells skips it, leaving the default
        assert_eq!(cells[0][1].0, ' ');
        // 'a' is at col 2
        assert_eq!(cells[0][2].0, 'a');
    }
}
