
use ratatui::style::{Color, Modifier, Style};
use ratatui::symbols::border;
use serde::Deserialize;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::SystemTime;

#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Theme {
    pub background: String,
    pub text: String,
    pub borders: Borders,
    pub styles: Styles,
    pub symbols: Symbols,
    pub plain_icons: Icons,
    pub nerd_icons: Icons,
    pub now_playing: Vec<(String, String)>,
    /// Where things go: home is the queue screen, browse is every other screen (and YouTube mode).
    pub layouts: Layouts,
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Layouts {
    pub home: Pane,
    pub browse: Pane,
}

/// A piece of the screen: one of berry's parts, empty space, or a split into more panes.
#[derive(Deserialize, Clone, Debug, PartialEq)]
pub enum Pane {
    Tabs,       // the tab line
    Content,    // whatever the tab shows: the queue, the lists, search, lyrics (exactly one)
    NowPlaying, // the big box: cover on top, the song and controls underneath
    Cover,      // just the cover, in its own box
    Info,       // just the song and controls, in their own box
    Gap,        // empty space
    Split { direction: Direction, panes: Vec<Part> },
}

#[derive(Deserialize, Clone, Copy, Debug, PartialEq)]
pub enum Direction {
    #[serde(alias = "Horizontal")]
    Across,
    #[serde(alias = "Vertical")]
    Down,
}

/// One pane in a split, and how much room it gets: a number of cells ("30"), a share of the
/// split ("40%"), whatever's left ("*", shared equally), or "cover" (as much as the cover needs
/// for the other side of the pane). min and max bound it, in cells. border puts a box around it.
#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Part {
    #[serde(default = "Part::star")]
    pub size: String,
    #[serde(default)]
    pub min: Option<u16>,
    #[serde(default)]
    pub max: Option<u16>,
    #[serde(default)]
    pub border: bool,
    #[serde(default)]
    pub title: Option<String>,
    pub pane: Pane,
}

impl Part {
    fn star() -> String { "*".into() }
    fn new(size: &str, pane: Pane) -> Self {
        Part { size: size.into(), min: None, max: None, border: false, title: None, pane }
    }
}

impl Default for Layouts {
    fn default() -> Self {
        let mut queue_side = Part::new("*", Pane::Split {
            direction: Direction::Down,
            panes: vec![Part::new("1", Pane::Tabs), Part::new("1", Pane::Gap), Part::new("*", Pane::Content)],
        });
        queue_side.min = Some(30);
        let mut cover_side = Part::new("40%", Pane::NowPlaying);
        (cover_side.min, cover_side.max) = (Some(28), Some(64));
        let mut info = Part::new("*", Pane::Info);
        info.min = Some(20);
        Layouts {
            home: Pane::Split { direction: Direction::Across, panes: vec![queue_side, cover_side] },
            browse: Pane::Split {
                direction: Direction::Down,
                panes: vec![
                    Part::new("1", Pane::Tabs),
                    Part::new("*", Pane::Content),
                    Part::new("12", Pane::Split { direction: Direction::Across, panes: vec![Part::new("cover", Pane::Cover), info] }),
                ],
            },
        }
    }
}

/// What a size says, once read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Size {
    Cells(u16),
    Percent(u16),
    Rest,
    Cover,
}

pub fn size(text: &str) -> Result<Size, String> {
    let t = text.trim();
    if t == "*" { return Ok(Size::Rest); }
    if t.eq_ignore_ascii_case("cover") { return Ok(Size::Cover); }
    if let Some(p) = t.strip_suffix('%') {
        if let Ok(n) = p.trim().parse::<u16>() { if n <= 100 { return Ok(Size::Percent(n)); } }
    } else if let Ok(n) = t.parse::<u16>() {
        return Ok(Size::Cells(n));
    }
    Err(format!("\"{text}\" isn't a size (try \"30\", \"40%\", \"*\" or \"cover\")"))
}

/// How many cells each pane in a split gets, out of `total`. Fixed sizes and shares come first,
/// within their min and max; whatever's left is shared by the "*" panes. When that leaves a "*"
/// pane below its min, the others give way, last first. `cover(side)` is how long the cover needs
/// to be along the split, given the pane's other side.
pub fn split_sizes(parts: &[(Size, Option<u16>, Option<u16>)], total: u16, cover: impl Fn() -> u16) -> Vec<u16> {
    let clamp = |v: u16, min: Option<u16>, max: Option<u16>| {
        let v = max.map_or(v, |m| v.min(m));
        min.map_or(v, |m| v.max(m))
    };
    let mut sizes: Vec<u16> = parts
        .iter()
        .map(|&(s, min, max)| match s {
            Size::Cells(n) => clamp(n, min, max),
            Size::Percent(p) => clamp((total as u32 * p as u32 / 100) as u16, min, max),
            Size::Cover => clamp(cover(), min, max),
            Size::Rest => 0,
        })
        .collect();
    let stars: Vec<usize> = (0..parts.len()).filter(|&i| parts[i].0 == Size::Rest).collect();
    let fixed: u32 = sizes.iter().map(|&s| s as u32).sum();
    let mut left = (total as u32).saturating_sub(fixed);
    // the "*" panes' minimums come out of the fixed ones, last first
    let wanted: u32 = stars.iter().map(|&i| parts[i].1.unwrap_or(0) as u32).sum();
    if left < wanted {
        let mut short = wanted - left;
        for i in (0..parts.len()).rev().filter(|i| !stars.contains(i)) {
            let give = short.min(sizes[i] as u32);
            sizes[i] -= give as u16;
            short -= give;
            left += give;
        }
    }
    for (k, &i) in stars.iter().enumerate() {
        let share = if k + 1 == stars.len() { left } else { left / (stars.len() - k) as u32 };
        let share = parts[i].2.map_or(share, |m| share.min(m as u32));
        sizes[i] = share as u16;
        left -= share;
    }
    // never more than there is: the last panes give way
    let mut over = sizes.iter().map(|&s| s as u32).sum::<u32>().saturating_sub(total as u32);
    for s in sizes.iter_mut().rev() {
        let give = over.min(*s as u32);
        *s -= give as u16;
        over -= give;
    }
    sizes
}

/// A layout's mistakes: unreadable sizes, not exactly one Content, more than one cover.
fn check_layout(name: &str, pane: &Pane) -> Result<(), String> {
    fn walk(p: &Pane, content: &mut u32, covers: &mut u32) -> Result<(), String> {
        match p {
            Pane::Content => *content += 1,
            Pane::Cover | Pane::NowPlaying => *covers += 1,
            Pane::Split { panes, .. } => {
                if panes.is_empty() { return Err("a Split needs at least one pane".into()); }
                for part in panes {
                    size(&part.size)?;
                    walk(&part.pane, content, covers)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    let (mut content, mut covers) = (0, 0);
    walk(pane, &mut content, &mut covers).map_err(|e| format!("theme.ron, layouts.{name}: {e}"))?;
    if content != 1 { return Err(format!("theme.ron, layouts.{name}: needs exactly one Content (it has {content})")); }
    if covers > 1 { return Err(format!("theme.ron, layouts.{name}: only one cover fits (Cover or NowPlaying), it has {covers}")); }
    Ok(())
}

#[derive(Deserialize, Clone, Copy, Debug, PartialEq)]
pub enum Borders {
    Plain,
    Rounded,
    Double,
    Thick,
    Hidden,
}

#[derive(Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Look {
    pub fg: Option<String>,
    pub bg: Option<String>,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underlined: bool,
    pub reversed: bool,
}

impl Look {
    fn of(bold: bool, dim: bool, reversed: bool) -> Self {
        Look { bold, dim, reversed, ..Default::default() }
    }
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Styles {
    pub dim: Look,                        // quieter text: artists, albums, hints, counts
    pub bold: Look,                       // emphasis: the song title, the typing cursor
    pub selected: Look,                   // the row under the cursor, in the list you're in
    pub selected_unfocused: Option<Look>, // the row under the cursor in the other lists (bold)
    pub tab: Option<Look>,                // (dim)
    pub tab_active: Look,
    pub title: Option<Look>,              // the title of the list you're in (bold)
    pub title_unfocused: Option<Look>,    // (dim)
    pub border: Look,
    pub cover_border: Option<Look>,       // (dim)
    pub playing: Look,                    // the playing marker in lists
    pub progress: Look,                   // the played part of the progress bar
    pub progress_track: Option<Look>,     // the rest of it (dim)
    pub lyrics_current: Option<Look>,     // (bold)
    pub lyrics_sung: Option<Look>,        // (dim)
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Symbols {
    pub playing: String,          // marks the playing song in lists
    pub progress_done: String,
    pub progress_track: String,
    pub progress_smooth: bool,    // finer steps at the tip (only with a full block as progress_done)
    pub equalizer: Vec<String>,   // the equalizer's levels, lowest first
    pub equalizer_width: usize,   // how many bars
    pub cursor: String,           // where you're typing
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Icons {
    pub prev: String,
    pub play: String,
    pub pause: String,
    pub next: String,
    pub repeat_all: String,
    pub repeat_one: String,
    pub shuffled: String,
    pub title: String,
}

impl Default for Theme {
    fn default() -> Self {
        Theme {
            background: "terminal".into(),
            text: "terminal".into(),
            borders: Borders::Plain,
            styles: Styles::default(),
            symbols: Symbols::default(),
            plain_icons: Icons::plain(),
            nerd_icons: Icons::nerd(),
            now_playing: vec![("{title}".into(), "bold".into()), ("{artist}".into(), "text".into()), ("{album}".into(), "dim".into())],
            layouts: Layouts::default(),
        }
    }
}

impl Default for Styles {
    fn default() -> Self {
        Styles {
            dim: Look::of(false, true, false),
            bold: Look::of(true, false, false),
            selected: Look::of(false, false, true),
            selected_unfocused: None,
            tab: None,
            tab_active: Look::of(true, false, true),
            title: None,
            title_unfocused: None,
            border: Look::default(),
            cover_border: None,
            playing: Look::default(),
            progress: Look::default(),
            progress_track: None,
            lyrics_current: None,
            lyrics_sung: None,
        }
    }
}

impl Default for Symbols {
    fn default() -> Self {
        Symbols {
            playing: "♪".into(),
            progress_done: "█".into(),
            progress_track: " ".into(),
            progress_smooth: true,
            equalizer: ["▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"].map(String::from).to_vec(),
            equalizer_width: 8,
            cursor: "▏".into(),
        }
    }
}

impl Icons {
    fn plain() -> Self {
        Icons {
            prev: "|◀".into(),
            play: "▶".into(),
            pause: "‖".into(),
            next: "▶|".into(),
            repeat_all: "repeat all".into(),
            repeat_one: "repeat one".into(),
            shuffled: "shuffled".into(),
            title: "now playing".into(),
        }
    }

    fn nerd() -> Self {
        Icons {
            prev: "\u{f04ae}".into(),
            play: "\u{f040a}".into(),
            pause: "\u{f03e4}".into(),
            next: "\u{f04ad}".into(),
            repeat_all: "\u{f0456}".into(),
            repeat_one: "\u{f0458}".into(),
            shuffled: "\u{f049d}".into(),
            title: "{equalizer}".into(),
        }
    }
}

impl Default for Icons {
    fn default() -> Self { Icons::plain() }
}

// ---------- the theme in use ----------

pub struct Active {
    pub theme: Theme,
    pub base: Style, // background and text, under everything
    pub set: border::Set,
    pub dim: Style,
    pub bold: Style,
    pub selected: Style,
    pub selected_unfocused: Style,
    pub tab: Style,
    pub tab_active: Style,
    pub title: Style,
    pub title_unfocused: Style,
    pub border: Style,
    pub cover_border: Style,
    pub playing: Style,
    pub progress: Style,
    pub progress_track: Style,
    pub lyrics_current: Style,
    pub lyrics_sung: Style,
    pub now_playing: Vec<(String, Style)>,
}

static ACTIVE: RwLock<Option<Arc<Active>>> = RwLock::new(None);
static LOADED: RwLock<Option<Option<SystemTime>>> = RwLock::new(None); // the file's time when last read

pub fn get() -> Arc<Active> {
    if let Some(a) = ACTIVE.read().ok().and_then(|a| a.clone()) { return a; }
    let a = Arc::new(activate(Theme::default()).expect("the default theme is valid"));
    if let Ok(mut slot) = ACTIVE.write() { *slot = Some(a.clone()); }
    a
}

// ---------- themes: a folder of them, one in use ----------

/// berry's folder: %LOCALAPPDATA%\berry (or ~/.config/berry).
fn berry_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from))
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(std::env::temp_dir)
        .join("berry")
}

/// Where the themes live: one .ron file each, named by the file (cottage.ron is "cottage").
pub fn themes_dir() -> PathBuf {
    berry_dir().join("themes")
}

/// The themes there are, by name, in alphabetical order.
pub fn list() -> Vec<String> {
    list_in(&themes_dir())
}

fn list_in(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|d| {
            d.filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("ron")))
                .filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
                .collect()
        })
        .unwrap_or_default();
    names.sort_by_key(|n| n.to_lowercase());
    names
}

/// The theme in use, by name; None for berry's own look.
pub fn active() -> Option<String> {
    move_old_file();
    crate::library::setting("theme").filter(|n| !n.is_empty())
}

/// Before there were several themes, there was one: %LOCALAPPDATA%\berry\theme.ron. It moves into
/// the themes folder (as "theme"), and stays the one in use.
fn move_old_file() {
    static DONE: std::sync::Once = std::sync::Once::new();
    DONE.call_once(|| {
        if move_old_file_in(&berry_dir()) && crate::library::setting("theme").is_none() {
            crate::library::save_setting("theme", "theme");
        }
    });
}

/// Moves berry_dir/theme.ron into berry_dir/themes (if there's nothing by that name there). True
/// if it moved.
fn move_old_file_in(berry: &std::path::Path) -> bool {
    let old = berry.join("theme.ron");
    let new = berry.join("themes").join("theme.ron");
    if !old.is_file() || new.exists() { return false; }
    let _ = std::fs::create_dir_all(berry.join("themes"));
    std::fs::rename(&old, &new).is_ok()
}

/// The file of the theme in use, if there is one.
pub fn path() -> Option<PathBuf> {
    active().map(|name| themes_dir().join(format!("{name}.ron")))
}

fn modified() -> Option<SystemTime> {
    path().and_then(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok())
}

/// Read the theme in use and start using it. On a mistake, the look on screen stays and the reason
/// comes back, to show. Called at startup, on switching, and whenever the file changes.
pub fn load() -> Result<(), String> {
    let stamp = modified();
    if let Ok(mut l) = LOADED.write() { *l = Some(stamp); }
    let theme = match (active(), path()) {
        (Some(name), Some(p)) => match std::fs::read_to_string(&p) {
            Ok(text) => parse(&text).map_err(|e| e.replacen("theme.ron", &format!("{name}.ron"), 1))?,
            Err(_) => return Err(format!("the theme \"{name}\" isn't in {} anymore (pick another with :theme)", themes_dir().display())),
        },
        _ => Theme::default(), // berry's own look
    };
    let active = activate(theme).map_err(|e| e.replacen("theme.ron", &format!("{}.ron", self::active().unwrap_or_default()), 1))?;
    if let Ok(mut slot) = ACTIVE.write() { *slot = Some(Arc::new(active)); }
    Ok(())
}

/// Switch to a theme (None: berry's own look), and remember it. A theme with a mistake in it isn't
/// switched to: the reason comes back instead.
pub fn switch(name: Option<&str>) -> Result<(), String> {
    if let Some(n) = name {
        let p = themes_dir().join(format!("{n}.ron"));
        let text = std::fs::read_to_string(&p).map_err(|_| format!("there's no theme called \"{n}\" (:theme shows them)"))?;
        // check it before using it, so a broken theme never replaces a working one
        let named = |e: String| e.replacen("theme.ron", &format!("{n}.ron"), 1);
        activate(parse(&text).map_err(named)?).map_err(named)?;
    }
    move_old_file();
    crate::library::save_setting("theme", name.unwrap_or(""));
    load()
}

/// Whether a name works as a theme's (and as a file's): letters, numbers, spaces, - and _.
pub fn valid_name(name: &str) -> bool {
    !name.trim().is_empty() && name.len() <= 60 && name.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
}

pub fn reload_if_changed() -> Option<Result<(), String>> {
    // a look at the file twice a second is plenty
    static CHECKED: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
    if let Ok(mut c) = CHECKED.lock() {
        if c.is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(500)) { return None; }
        *c = Some(std::time::Instant::now());
    }
    let seen = LOADED.read().ok().and_then(|l| *l);
    let now = modified();
    if seen == Some(now) { return None; }
    Some(load())
}

/// Make a theme (the full, commented default) if there isn't one by that name yet. Never
/// overwrites: returns where it is, and whether it was just made.
pub fn create(name: &str) -> Result<(PathBuf, bool), String> {
    let name = name.trim();
    if !valid_name(name) { return Err(format!("\"{name}\" won't work as a theme name (letters, numbers, spaces, - and _)")); }
    create_in(&themes_dir(), name)
}

fn create_in(dir: &std::path::Path, name: &str) -> Result<(PathBuf, bool), String> {
    let p = dir.join(format!("{name}.ron"));
    if p.exists() { return Ok((p, false)); }
    std::fs::create_dir_all(dir).map_err(|e| format!("couldn't make {}: {e}", dir.display()))?;
    std::fs::write(&p, DEFAULT).map_err(|e| format!("couldn't write {}: {e}", p.display()))?;
    Ok((p, true))
}

pub fn parse(text: &str) -> Result<Theme, String> {
    ron::Options::default()
        .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
        .from_str::<Theme>(text)
        .map_err(|e| format!("theme.ron, line {}: {}", e.position.line, e.code))
}

fn activate(theme: Theme) -> Result<Active, String> {
    let s = &theme.styles;
    let look = |name: &str, l: &Look| style(l).map_err(|e| format!("theme.ron, styles.{name}: {e}"));
    // a style left out follows dim or bold
    let or_dim = |name: &str, l: &Option<Look>| look(name, l.as_ref().unwrap_or(&s.dim));
    let or_bold = |name: &str, l: &Option<Look>| look(name, l.as_ref().unwrap_or(&s.bold));
    let base_fg = colour(&theme.text).map_err(|e| format!("theme.ron, text: {e}"))?;
    let base_bg = colour(&theme.background).map_err(|e| format!("theme.ron, background: {e}"))?;
    let mut base = Style::new();
    if base_fg != Color::Reset { base = base.fg(base_fg); }
    if base_bg != Color::Reset { base = base.bg(base_bg); }
    if theme.symbols.equalizer.is_empty() { return Err("theme.ron, symbols.equalizer: needs at least one level".into()); }
    check_layout("home", &theme.layouts.home)?;
    check_layout("browse", &theme.layouts.browse)?;
    for icons in [&theme.plain_icons, &theme.nerd_icons] {
        check_format(&icons.title, true).map_err(|e| format!("theme.ron, icons title: {e}"))?;
    }
    let mut active = Active {
        base,
        set: match theme.borders {
            Borders::Plain => border::PLAIN,
            Borders::Rounded => border::ROUNDED,
            Borders::Double => border::DOUBLE,
            Borders::Thick => border::THICK,
            Borders::Hidden => border::Set {
                top_left: " ", top_right: " ", bottom_left: " ", bottom_right: " ",
                vertical_left: " ", vertical_right: " ", horizontal_top: " ", horizontal_bottom: " ",
            },
        },
        dim: look("dim", &s.dim)?,
        bold: look("bold", &s.bold)?,
        selected: look("selected", &s.selected)?,
        selected_unfocused: or_bold("selected_unfocused", &s.selected_unfocused)?,
        tab: or_dim("tab", &s.tab)?,
        tab_active: look("tab_active", &s.tab_active)?,
        title: or_bold("title", &s.title)?,
        title_unfocused: or_dim("title_unfocused", &s.title_unfocused)?,
        border: look("border", &s.border)?,
        cover_border: or_dim("cover_border", &s.cover_border)?,
        playing: look("playing", &s.playing)?,
        progress: look("progress", &s.progress)?,
        progress_track: or_dim("progress_track", &s.progress_track)?,
        lyrics_current: or_bold("lyrics_current", &s.lyrics_current)?,
        lyrics_sung: or_dim("lyrics_sung", &s.lyrics_sung)?,
        now_playing: Vec::new(),
        theme: theme.clone(),
    };
    for (format, name) in &theme.now_playing {
        check_format(format, false).map_err(|e| format!("theme.ron, now_playing: {e}"))?;
        let style = active.named(name).ok_or_else(|| format!("theme.ron, now_playing: there's no style called \"{name}\""))?;
        active.now_playing.push((format.clone(), style));
    }
    Ok(active)
}

impl Active {
    pub fn named(&self, name: &str) -> Option<Style> {
        Some(match name {
            "text" => Style::new(),
            "dim" => self.dim,
            "bold" => self.bold,
            "selected" => self.selected,
            "selected_unfocused" => self.selected_unfocused,
            "tab" => self.tab,
            "tab_active" => self.tab_active,
            "title" => self.title,
            "title_unfocused" => self.title_unfocused,
            "border" => self.border,
            "cover_border" => self.cover_border,
            "playing" => self.playing,
            "progress" => self.progress,
            "progress_track" => self.progress_track,
            "lyrics_current" => self.lyrics_current,
            "lyrics_sung" => self.lyrics_sung,
            _ => return None,
        })
    }

    pub fn icons(&self, nerd: bool) -> &Icons {
        if nerd { &self.theme.nerd_icons } else { &self.theme.plain_icons }
    }

    pub fn animated(&self, nerd: bool) -> bool {
        self.icons(nerd).title.contains("{equalizer}")
    }
}

const DETAILS: [&str; 7] = ["title", "artist", "album", "year", "track", "disc", "length"];

fn check_format(format: &str, title: bool) -> Result<(), String> {
    let mut rest = format;
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}') else { return Err(format!("\"{format}\" has a {{ without its }}")) };
        let key = &rest[open + 1..open + close];
        if !(DETAILS.contains(&key) || (title && key == "equalizer")) {
            return Err(format!("\"{format}\": berry doesn't know {{{key}}} (it knows {})", DETAILS.join(", ")));
        }
        rest = &rest[open + close + 1..];
    }
    Ok(())
}

pub fn fill(format: &str, lookup: impl Fn(&str) -> String) -> Option<String> {
    let mut out = String::new();
    let (mut named, mut found) = (false, false);
    let mut rest = format;
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}') else { break };
        out.push_str(&rest[..open]);
        let value = lookup(&rest[open + 1..open + close]);
        named = true;
        found |= !value.is_empty();
        out.push_str(&value);
        rest = &rest[open + close + 1..];
    }
    out.push_str(rest);
    (!named || found).then_some(out)
}

fn colour(name: &str) -> Result<Color, String> {
    let n = name.trim().to_ascii_lowercase();
    if let Some(hex) = n.strip_prefix('#') {
        let digits: Vec<u8> = match hex.len() {
            6 => (0..3).filter_map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()).collect(),
            3 => hex.chars().filter_map(|c| c.to_digit(16).map(|d| (d * 17) as u8)).collect(),
            _ => Vec::new(),
        };
        if digits.len() == 3 { return Ok(Color::Rgb(digits[0], digits[1], digits[2])); }
        return Err(format!("\"{name}\" isn't a colour (try \"#rrggbb\")"));
    }
    if let Ok(i) = n.parse::<u8>() { return Ok(Color::Indexed(i)); }
    Ok(match n.replace(['_', '-', ' '], "").as_str() {
        "terminal" | "default" | "reset" | "none" => Color::Reset,
        "black" => Color::Black,
        "red" => Color::Red,
        "green" => Color::Green,
        "yellow" => Color::Yellow,
        "blue" => Color::Blue,
        "magenta" | "purple" => Color::Magenta,
        "cyan" => Color::Cyan,
        "gray" | "grey" => Color::Gray,
        "white" => Color::White,
        "darkgray" | "darkgrey" | "brightblack" => Color::DarkGray,
        "lightred" | "brightred" => Color::LightRed,
        "lightgreen" | "brightgreen" => Color::LightGreen,
        "lightyellow" | "brightyellow" => Color::LightYellow,
        "lightblue" | "brightblue" => Color::LightBlue,
        "lightmagenta" | "brightmagenta" | "lightpurple" | "brightpurple" => Color::LightMagenta,
        "lightcyan" | "brightcyan" => Color::LightCyan,
        "brightwhite" => Color::White,
        _ => return Err(format!("\"{name}\" isn't a colour berry knows (a name like \"cyan\", \"#rrggbb\", or 0 to 255)")),
    })
}

fn style(look: &Look) -> Result<Style, String> {
    let mut s = Style::new();
    if let Some(fg) = &look.fg { s = s.fg(colour(fg)?); }
    if let Some(bg) = &look.bg { s = s.bg(colour(bg)?); }
    for (on, m) in [(look.bold, Modifier::BOLD), (look.dim, Modifier::DIM), (look.italic, Modifier::ITALIC), (look.underlined, Modifier::UNDERLINED), (look.reversed, Modifier::REVERSED)] {
        if on { s = s.add_modifier(m); }
    }
    Ok(s)
}

// ---------- the default theme, for berry --theme ----------

pub const DEFAULT: &str = r##"// A berry theme. Themes live in %LOCALAPPDATA%\berry\themes (on Windows), one file each, and
// :theme in berry switches between them. Change what you like here, and berry picks it up the
// moment you save. Anything you delete goes back to berry's own look,
// so a theme can be as short as one line.
//
// Colours: "terminal" (the terminal's own), "#rrggbb", "#rgb", a number from 0 to 255, or a name:
// black, red, green, yellow, blue, magenta, cyan, gray, darkgray, white, and "light" versions
// like lightblue.
(
    // the whole screen: "terminal" keeps the terminal's own (transparency and all)
    background: "terminal",
    text: "terminal",

    // Plain, Rounded, Double, Thick or Hidden
    borders: Plain,

    // each has any of: fg (colour), bg (background), bold, dim, italic, underlined, reversed.
    // The ones commented out follow dim or bold until you set them, so changing those two
    // carries through everywhere quiet or emphasised.
    styles: (
        dim: (dim: true),                    // quieter text: artists, albums, hints, counts
        bold: (bold: true),                  // emphasis: the song title, the typing cursor
        selected: (reversed: true),          // the row under the cursor, in the list you're in
        tab_active: (bold: true, reversed: true),
        border: (),
        playing: (),                         // the playing marker in lists
        progress: (),                        // the played part of the progress bar
        // selected_unfocused: (bold: true), // the row under the cursor in the other lists (bold)
        // tab: (dim: true),                 // the other tabs (dim)
        // title: (bold: true),              // the title of the list you're in (bold)
        // title_unfocused: (dim: true),     // the other lists' titles (dim)
        // cover_border: (dim: true),        // (dim)
        // progress_track: (dim: true),      // the unplayed part of the progress bar (dim)
        // lyrics_current: (bold: true),     // (bold)
        // lyrics_sung: (dim: true),         // lines already sung (dim)
    ),

    symbols: (
        playing: "♪",
        progress_done: "█",
        progress_track: " ",                 // try "─" for a visible track
        progress_smooth: true,               // finer steps at the tip (with "█" only)
        equalizer: ["▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"],
        equalizer_width: 8,
        cursor: "▏",
    ),

    // :icons plain and :icons nerd. The title is the now playing box's: words, or {equalizer}
    // for the moving bars, and it can show the song's details too, like " {artist} ".
    plain_icons: (
        prev: "|◀", play: "▶", pause: "‖", next: "▶|",
        repeat_all: "repeat all", repeat_one: "repeat one", shuffled: "shuffled",
        title: "now playing",
    ),
    nerd_icons: (
        prev: "\u{f04ae}", play: "\u{f040a}", pause: "\u{f03e4}", next: "\u{f04ad}",
        repeat_all: "\u{f0456}", repeat_one: "\u{f0458}", shuffled: "\u{f049d}",
        title: "{equalizer}",
    ),

    // the lines under the cover: what each says, and its style ("text" for plain, or any style
    // above). Details: {title} {artist} {album} {year} {track} {disc} {length}. A line whose
    // details are all missing is left out.
    now_playing: [
        ("{title}", "bold"),
        ("{artist}", "text"),
        ("{album}", "dim"),
    ],

    // Where everything goes. home is the queue screen; browse is every other screen (and
    // YouTube mode). Each is a pane, or a Split of panes Across or Down.
    //
    // Panes: Tabs, Content (whatever the tab shows: exactly one per layout), NowPlaying (the big
    // box, cover on top and the song underneath), Cover and Info (the same two, in boxes of their
    // own), Gap (empty space), and Split.
    //
    // Each pane in a Split has a size: "30" (cells), "40%" (of the split), "*" (whatever's left,
    // shared), or "cover" (as much as the cover needs); and optionally min and max (in cells),
    // border: true for a box around it, and a title for that box.
    layouts: (
        home: Split(direction: Across, panes: [
            (size: "*", min: 30, pane: Split(direction: Down, panes: [
                (size: "1", pane: Tabs),
                (size: "1", pane: Gap),
                (size: "*", pane: Content),
            ])),
            (size: "40%", min: 28, max: 64, pane: NowPlaying),
        ]),
        browse: Split(direction: Down, panes: [
            (size: "1", pane: Tabs),
            (size: "*", pane: Content),
            (size: "12", pane: Split(direction: Across, panes: [
                (size: "cover", pane: Cover),
                (size: "*", min: 20, pane: Info),
            ])),
        ]),
    ),
)
"##;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn printed_default_is_berrys_own_look() {
        assert_eq!(parse(DEFAULT).unwrap(), Theme::default());
        assert!(activate(Theme::default()).is_ok());
    }

    #[test]
    fn a_short_theme_keeps_the_rest() {
        let t = parse(r##"(background: "#1a1a1a", styles: (selected: (fg: "#000000", bg: "#f0b429")), borders: Rounded)"##).unwrap();
        assert_eq!(t.background, "#1a1a1a");
        assert_eq!(t.styles.selected.bg.as_deref(), Some("#f0b429"));
        assert_eq!(t.styles.dim, Theme::default().styles.dim);
        // a quiet style left out follows dim, wherever dim goes
        let follows = activate(parse(r##"(styles: (dim: (fg: "#6e6a86")))"##).unwrap()).unwrap();
        assert_eq!(follows.title_unfocused.fg, Some(Color::Rgb(0x6e, 0x6a, 0x86)));
        assert_eq!(follows.tab, follows.dim);
        assert_eq!(t.symbols, Theme::default().symbols);
        let a = activate(t).unwrap();
        assert_eq!(a.base.bg, Some(Color::Rgb(0x1a, 0x1a, 0x1a)));
        assert_eq!(a.selected.bg, Some(Color::Rgb(0xf0, 0xb4, 0x29)));
        assert_eq!(a.set.top_left, "╭");
    }

    #[test]
    fn mistakes_are_explained() {
        let typo = parse("(\n  styles: (\n    selectd: (bold: true),\n  ),\n)").unwrap_err();
        assert!(typo.starts_with("theme.ron, line 3:"), "{typo}");
        let colour = activate(parse(r#"(styles: (dim: (fg: "pinkish")))"#).unwrap()).err().unwrap();
        assert!(colour.contains("styles.dim") && colour.contains("pinkish"), "{colour}");
        let detail = activate(parse(r#"(now_playing: [("{mood}", "text")])"#).unwrap()).err().unwrap();
        assert!(detail.contains("{mood}"), "{detail}");
        let style = activate(parse(r#"(now_playing: [("{title}", "shiny")])"#).unwrap()).err().unwrap();
        assert!(style.contains("shiny"), "{style}");
    }

    #[test]
    fn formats_fill_in_and_drop_empty_lines() {
        let get = |k: &str| match k { "artist" => "Big Thief".to_string(), "year" => String::new(), _ => "x".to_string() };
        assert_eq!(fill("{artist} · live", get).as_deref(), Some("Big Thief · live"));
        assert_eq!(fill("{year}", get), None);
        assert_eq!(fill("released {year}", get), None);
        assert_eq!(fill("just words", get).as_deref(), Some("just words"));
    }

    #[test]
    fn creates_the_file_once() {
        let dir = std::env::temp_dir().join("berry-theme-create-test");
        let _ = std::fs::remove_dir_all(&dir);
        let (p, made) = create_in(&dir, "cottage").unwrap();
        assert!(made && p == dir.join("cottage.ron"));
        assert_eq!(parse(&std::fs::read_to_string(&p).unwrap()).unwrap(), Theme::default());
        // a theme of your own is never overwritten
        std::fs::write(&p, "(borders: Rounded)").unwrap();
        let (_, made_again) = create_in(&dir, "cottage").unwrap();
        assert!(!made_again);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "(borders: Rounded)");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lists_themes_and_moves_the_old_file_in() {
        let berry = std::env::temp_dir().join("berry-theme-list-test");
        let _ = std::fs::remove_dir_all(&berry);
        std::fs::create_dir_all(&berry).unwrap();
        // one theme from before there were several
        std::fs::write(berry.join("theme.ron"), "(borders: Double)").unwrap();
        assert!(move_old_file_in(&berry));
        assert!(!berry.join("theme.ron").exists());
        assert_eq!(std::fs::read_to_string(berry.join("themes").join("theme.ron")).unwrap(), "(borders: Double)");
        assert!(!move_old_file_in(&berry), "only once");
        for n in ["cottage", "Amber night", "dawn"] { create_in(&berry.join("themes"), n).unwrap(); }
        std::fs::write(berry.join("themes").join("notes.txt"), "not a theme").unwrap();
        assert_eq!(list_in(&berry.join("themes")), vec!["Amber night", "cottage", "dawn", "theme"]);
        assert!(valid_name("cottage") && valid_name("Amber night") && !valid_name("../etc") && !valid_name("a/b") && !valid_name("  "));
        let _ = std::fs::remove_dir_all(&berry);
    }

    #[test]
    fn sizes_share_the_room() {
        let s = |t: &str| size(t).unwrap();
        // today's home screen: the cover column is 40%, at least 28 and at most 64, and the queue
        // side keeps at least 30 (taking it from the cover column if it must)
        for w in [50u16, 80, 120, 200] {
            let got = split_sizes(&[(s("*"), Some(30), None), (s("40%"), Some(28), Some(64))], w, || 0);
            let right = ((w as u32 * 2 / 5) as u16).clamp(28, 64).min(w.saturating_sub(30));
            assert_eq!(got, vec![w - right, right], "width {w}");
        }
        // two "*" share what's left; "cover" asks the cover
        assert_eq!(split_sizes(&[(s("10"), None, None), (s("*"), None, None), (s("*"), None, None)], 31, || 0), vec![10, 10, 11]);
        assert_eq!(split_sizes(&[(s("cover"), None, None), (s("*"), None, None)], 80, || 22), vec![22, 58]);
        assert!(size("40 %").is_ok() && size("150%").is_err() && size("big").is_err());
    }

    #[test]
    fn layout_mistakes_are_explained() {
        let none = activate(parse("(layouts: (home: Split(direction: Down, panes: [(size: \"1\", pane: Tabs)])))").unwrap()).err().unwrap();
        assert!(none.contains("layouts.home") && none.contains("exactly one Content"), "{none}");
        let two = activate(parse("(layouts: (browse: Split(direction: Across, panes: [(pane: Content), (pane: Cover), (pane: NowPlaying)])))").unwrap()).err().unwrap();
        assert!(two.contains("only one cover"), "{two}");
        let bad = activate(parse("(layouts: (browse: Split(direction: Down, panes: [(size: \"lots\", pane: Content)])))").unwrap()).err().unwrap();
        assert!(bad.contains("\"lots\""), "{bad}");
        // a size left out means "*", and the old names for directions work too
        assert!(activate(parse("(layouts: (browse: Split(direction: Vertical, panes: [(pane: Content)])))").unwrap()).is_ok());
    }

    #[test]
    fn colours() {
        assert_eq!(colour("#f0b429").unwrap(), Color::Rgb(0xf0, 0xb4, 0x29));
        assert_eq!(colour("#fff").unwrap(), Color::Rgb(255, 255, 255));
        assert_eq!(colour("Light Blue").unwrap(), Color::LightBlue);
        assert_eq!(colour("208").unwrap(), Color::Indexed(208));
        assert_eq!(colour("terminal").unwrap(), Color::Reset);
        assert!(colour("#12").is_err() && colour("pinkish").is_err());
    }
}
