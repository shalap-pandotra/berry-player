
use crate::{App, Help, Hit, PromptKind, Repeat, SortTarget, Tab, COMMANDS};
use ratatui::{
    layout::{Constraint, Layout, Rect},
    style::Style,
    text::{Line, Span},
    widgets::{Block, Clear, List, ListItem, ListState, Padding, Paragraph, Wrap},
    Frame,
};
use crate::theme;
use std::time::{Duration, Instant};

fn fmt(d: Duration) -> String {
    let s = d.as_secs();
    format!("{}:{:02}", s / 60, s % 60)
}

/// The playing marker for a list row (or blank space of the same width), from the theme.
fn marker(playing: bool) -> (String, Style) {
    let th = theme::get();
    let sym = &th.theme.symbols.playing;
    if playing { (format!("{sym} "), th.playing) } else { (" ".repeat(width(sym) + 1), Style::new()) }
}

/// The progress bar, in the theme's symbols: the played part, then the track for the rest.
fn bar(ratio: f64, width: u16) -> Line<'static> {
    let th = theme::get();
    let sym = &th.theme.symbols;
    let width = width as usize;
    let (done_w, track_w) = (crate::ui::width(&sym.progress_done).max(1), crate::ui::width(&sym.progress_track).max(1));
    let filled = width as f64 * ratio.clamp(0.0, 1.0);
    let full = (filled / done_w as f64).floor() as usize;
    let mut done = sym.progress_done.repeat(full);
    let mut used = full * done_w;
    // the smooth tip: eighths of a block (only makes sense with a full block)
    if sym.progress_smooth && sym.progress_done == "█" && used < width {
        const TIPS: [&str; 8] = ["", "▏", "▎", "▍", "▌", "▋", "▊", "▉"];
        let tip = TIPS[((filled - full as f64) * 8.0) as usize];
        if !tip.is_empty() { done.push_str(tip); used += 1; }
    }
    let rest = sym.progress_track.repeat(width.saturating_sub(used) / track_w);
    Line::from(vec![Span::styled(done, th.progress), Span::styled(rest, th.progress_track)])
}

pub fn dim() -> Style { theme::get().dim }
pub fn bold() -> Style { theme::get().bold }

/// Where you're typing, in the theme's cursor.
fn cursor() -> Span<'static> { Span::styled(theme::get().theme.symbols.cursor.clone(), bold()) }

/// A box with the theme's borders.
pub fn bordered() -> Block<'static> {
    let th = theme::get();
    // titles in the text colour, rather than inheriting the border's
    let text = Style::new().fg(th.base.fg.unwrap_or(ratatui::style::Color::Reset));
    Block::bordered().border_set(th.set).border_style(th.border).title_style(text)
}

/// Wipe an area (for a popup or toast), leaving the theme's background rather than the terminal's.
pub fn clear(f: &mut Frame, area: Rect) {
    f.render_widget(Clear, area);
    f.render_widget(Block::new().style(theme::get().base), area);
}

/// A bordered list. The focused one highlights its row; unfocused ones show it more quietly.
fn list(f: &mut Frame, area: Rect, title: &str, items: Vec<ListItem<'static>>, state: &mut ListState, focused: bool) {
    let th = theme::get();
    let highlight = if focused { th.selected } else { th.selected_unfocused };
    let title_style = if focused { th.title } else { th.title_unfocused };
    f.render_stateful_widget(
        List::new(items)
            .block(bordered().title(format!(" {title} ")).title_style(title_style))
            .highlight_style(highlight),
        area,
        state,
    );
}

pub fn draw(f: &mut Frame, app: &mut App) {
    // the theme's background and text colour, under everything
    let base = theme::get().base;
    if base != Style::new() { f.render_widget(Block::new().style(base), f.area()); }
    draw_screen(f, app);
    draw_picker(f, app);
    draw_prompt(f, app);
    draw_chooser(f, app);
    draw_command_line(f, app);
}

/// A "choose one" popup, drawn like the playlist picker: each option with its note on the right.
fn draw_chooser(f: &mut Frame, app: &App) {
    let Some(c) = app.chooser.as_ref() else { return };
    let label_w = c.options.iter().map(|(l, _)| width(l)).max().unwrap_or(0);
    let note_w = c.options.iter().map(|(_, n)| width(n)).max().unwrap_or(0);
    let wide = (label_w + note_w + 8).max(width(&c.title) + 6).clamp(40, 76) as u16;
    let inner = popup(f, wide, (c.options.len() as u16).min(14) + 2, &c.title);
    let items: Vec<ListItem> = c
        .options
        .iter()
        .map(|(label, note)| ListItem::new(row(None, vec![(label.clone(), Style::new())], vec![col(note.clone(), dim(), note_w, true)], inner.width, None)))
        .collect();
    let mut state = c.state.clone();
    f.render_stateful_widget(List::new(items).highlight_style(theme::get().selected), inner, &mut state);
}

/// A small box centred on the screen, cleared and titled; returns the space inside.
fn popup(f: &mut Frame, width: u16, height: u16, title: &str) -> Rect {
    let area = f.area();
    let (w, h) = (width.min(area.width.saturating_sub(4)), height.min(area.height.saturating_sub(2)));
    let rect = Rect { x: area.x + (area.width - w) / 2, y: area.y + (area.height - h) / 3, width: w, height: h };
    clear(f, rect);
    let block = bordered().title(format!(" {title} ")).padding(Padding::horizontal(1));
    let inner = block.inner(rect);
    f.render_widget(block, rect);
    inner
}

/// `s`: which playlist to add to. Typing narrows the list; "new playlist" is always on top.
fn draw_picker(f: &mut Frame, app: &mut App) {
    let Some(picker) = app.picker.as_ref() else { return };
    let matches = app.picker_matches();
    let n = picker.songs.len();
    let title = format!("add {n} song{} to a playlist", if n == 1 { "" } else { "s" });
    let rows = (matches.len() as u16 + 1).min(12);
    let inner = popup(f, 50, rows + 4, &title);
    let [typed, gap, list_area] = Layout::vertical([Constraint::Length(1), Constraint::Length(1), Constraint::Min(1)]).areas(inner);
    let _ = gap;
    f.render_widget(
        Paragraph::new(Line::from(vec![Span::styled("/ ", dim()), Span::raw(picker.query.clone()), cursor()])),
        typed,
    );
    let new_label = if picker.query.trim().is_empty() { "+ new playlist".to_string() } else { format!("+ new playlist \"{}\"", picker.query.trim()) };
    let mut items = vec![ListItem::new(Line::styled(new_label, dim()))];
    for &i in &matches {
        let p = &app.playlists[i];
        items.push(ListItem::new(row(None, vec![(p.name.clone(), Style::new())], vec![col(p.songs.len().to_string(), dim(), 5, true)], list_area.width, None)));
    }
    let mut state = picker.state.clone();
    f.render_stateful_widget(List::new(items).highlight_style(theme::get().selected), list_area, &mut state);
}

/// Naming a new playlist, renaming one, or confirming a delete.
fn draw_prompt(f: &mut Frame, app: &App) {
    let Some(prompt) = app.prompt.as_ref() else { return };
    let (title, line) = match &prompt.kind {
        PromptKind::NewPlaylist(songs) => (
            format!("new playlist with {} song{}", songs.len(), if songs.len() == 1 { "" } else { "s" }),
            Line::from(vec![Span::styled("name: ", dim()), Span::raw(prompt.text.clone()), cursor()]),
        ),
        PromptKind::NewTheme => (
            "new theme, made from the default".to_string(),
            Line::from(vec![Span::styled("name: ", dim()), Span::raw(prompt.text.clone()), cursor()]),
        ),
        PromptKind::Rename(_) => (
            "rename playlist".to_string(),
            Line::from(vec![Span::styled("name: ", dim()), Span::raw(prompt.text.clone()), cursor()]),
        ),
        PromptKind::Delete(i) => (
            "delete playlist".to_string(),
            Line::from(vec![
                Span::raw(format!("delete {}? ", app.playlists[*i].name)),
                Span::styled("y to delete, anything else to keep it", dim()),
            ]),
        ),
    };
    let width = (line.width() as u16 + 4).clamp(44, 70);
    let inner = popup(f, width, 3, &title);
    f.render_widget(Paragraph::new(line), inner);
}

/// The `:` prompt, along the bottom edge while it's open, with the commands that match so far.
fn draw_command_line(f: &mut Frame, app: &App) {
    let Some(line) = &app.command else { return };
    let area = f.area();
    let bar = Rect { x: area.x, y: area.bottom().saturating_sub(1), width: area.width, height: 1 };
    let mut spans = vec![Span::styled(":", bold()), Span::raw(line.clone()), cursor()];
    if !line.contains(' ') {
        let hints: Vec<&str> = COMMANDS.iter().copied().filter(|c| c.starts_with(line.as_str())).collect();
        if !hints.is_empty() && hints.len() < COMMANDS.len() {
            spans.push(Span::styled(format!("   {}", hints.join("  ")), dim()));
        }
    }
    clear(f, bar);
    f.render_widget(Paragraph::new(Line::from(spans)), bar);
}

/// The screen, as the theme lays it out: the home layout on the queue tab, browse everywhere
/// else (YouTube mode included). Toasts, help and the sort menu float over the Content pane.
fn draw_screen(f: &mut Frame, app: &mut App) {
    #[cfg(feature = "youtube")]
    let yt = app.yt.active && app.yt.on_search;
    #[cfg(not(feature = "youtube"))]
    let yt = false;
    let th = theme::get();
    let layout = if !yt && app.shown_tab() == Tab::Queue { &th.theme.layouts.home } else { &th.theme.layouts.browse };
    // no cover pane drawn this time means no cover
    app.cover_area = Rect::default();
    let mut content = None;
    draw_pane(f, app, layout, f.area(), yt, &mut content);
    let Some(body) = content else { return };
    draw_toasts(f, app, body);
    if let Some(which) = app.help { draw_help(f, body, which); }
    if !yt { draw_sort_menu(f, app, body); }
}

fn draw_pane(f: &mut Frame, app: &mut App, pane: &theme::Pane, area: Rect, yt: bool, content: &mut Option<Rect>) {
    use theme::Pane;
    match pane {
        Pane::Tabs => draw_tabs(f, app, area),
        Pane::Content => {
            *content = Some(area);
            draw_content(f, app, area, yt);
        }
        Pane::NowPlaying => draw_now_playing(f, app, area),
        Pane::Cover => draw_cover_box(f, app, area),
        Pane::Info => draw_info(f, app, area, yt),
        Pane::Gap => {}
        Pane::Split { direction, panes } => {
            let across = *direction == theme::Direction::Across;
            let (along, side) = if across { (area.width, area.height) } else { (area.height, area.width) };
            // how long the cover needs to be along this split, given the other side
            let wide = app.cover_wide;
            let cover = || {
                let inner = side.saturating_sub(2) as u32;
                let n = match (across, wide) {
                    (true, true) => inner * 32 / 9,
                    (true, false) => inner * 2,
                    (false, true) => inner * 9 / 32,
                    (false, false) => inner / 2,
                };
                (n as u16).saturating_add(2)
            };
            let sizes: Vec<(theme::Size, Option<u16>, Option<u16>)> =
                panes.iter().map(|p| (theme::size(&p.size).unwrap_or(theme::Size::Rest), p.min, p.max)).collect();
            let lengths = theme::split_sizes(&sizes, along, cover);
            let mut at = 0u16;
            for (part, len) in panes.iter().zip(lengths) {
                let rect = if across {
                    Rect { x: area.x + at, y: area.y, width: len, height: area.height }
                } else {
                    Rect { x: area.x, y: area.y + at, width: area.width, height: len }
                };
                at += len;
                if rect.width == 0 || rect.height == 0 { continue; }
                // a box around it, if the theme asks
                let rect = if part.border {
                    let block = match &part.title {
                        Some(t) => bordered().title(format!(" {t} ")),
                        None => bordered(),
                    };
                    let inner = block.inner(rect);
                    f.render_widget(block, rect);
                    inner
                } else {
                    rect
                };
                draw_pane(f, app, &part.pane, rect, yt, content);
            }
        }
    }
}

/// Whatever the tab shows: lyrics if they're open, YouTube mode's page, or the tab's lists.
fn draw_content(f: &mut Frame, app: &mut App, area: Rect, yt: bool) {
    if app.lyrics_shown() { return draw_lyrics(f, app, area); }
    #[cfg(feature = "youtube")]
    if yt { return crate::youtube::draw(f, app, area); }
    let _ = yt;
    match app.shown_tab() {
        Tab::Queue => draw_queue(f, app, area),
        Tab::Albums => draw_albums(f, app, area),
        Tab::Artists => draw_artists(f, app, area),
        Tab::Playlists => draw_playlists(f, app, area),
        _ => draw_search(f, app, area),
    }
}

fn draw_blocks(f: &mut Frame, app: &mut App) {
    if app.sixel { return; }
    let area = app.cover_area;
    if area.width == 0 || area.height == 0 { return; }
    let key = (area.width, area.height);
    if app.blocks.as_ref().is_none_or(|(k, _)| *k != key) {
        use ratatui::style::Color;
        let rgb = |[r, g, b]: [u8; 3]| Color::Rgb(r, g, b);
        let lines = app
            .cover
            .as_deref()
            .and_then(|c| berry_core::art::mosaic(c, key.0, key.1))
            .map(|m| {
                m.cells
                    .chunks(m.cols as usize)
                    .map(|row| {
                        Line::from(
                            row.iter()
                                .map(|cell| match cell {
                                    Some((top, bottom)) => Span::styled("▀", Style::new().fg(rgb(*top)).bg(bottom.map_or(Color::Reset, rgb))),
                                    None => Span::raw(" "),
                                })
                                .collect::<Vec<_>>(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        app.blocks = Some((key, lines));
    }
    if let Some((_, lines)) = &app.blocks {
        f.render_widget(Paragraph::new(lines.clone()), area);
    }
}

/// The now playing boxes' title, from the theme: words, the moving {equalizer}, and any of the
/// song's details. The equalizer moves with the song's position, so it freezes when paused.
fn now_playing_title(app: &App) -> String {
    let th = theme::get();
    let format = th.icons(app.nerd_icons).title.clone();
    let text = theme::fill(&format, |key| match key {
        "equalizer" => equalizer(app),
        _ => app.playing().filter(|_| !app.waiting).map_or(String::new(), |t| detail(t, key)),
    })
    .unwrap_or_default();
    if text.trim().is_empty() { String::new() } else { format!(" {} ", text.trim()) }
}

fn equalizer(app: &App) -> String {
    let th = theme::get();
    let (levels, n) = (&th.theme.symbols.equalizer, th.theme.symbols.equalizer_width);
    if app.playing().is_none() || app.waiting { return levels[0].repeat(n); }
    let top = (levels.len() - 1) as f64;
    let t = (app.sink.get_pos().as_secs_f64() * 8.0).floor() / 8.0;
    (0..n)
        .map(|i| {
            let i = i as f64;
            let h = 0.5 + 0.3 * (t * (2.1 + i * 0.37) + i * 1.3).sin() + 0.2 * (t * (5.3 + i * 0.61) + i * 0.7).sin();
            levels[(h.clamp(0.0, 1.0) * top).round() as usize].as_str()
        })
        .collect()
}

/// One of a song's details, by its name in theme formats.
fn detail(t: &berry_core::library::Track, key: &str) -> String {
    match key {
        "title" => t.title.clone(),
        "artist" => t.artist.clone(),
        "album" => t.album.clone(),
        "year" if t.year > 0 => t.year.to_string(),
        "track" if t.number > 0 => t.number.to_string(),
        "disc" if t.disc > 0 => t.disc.to_string(),
        "length" if !t.duration.is_zero() => fmt(t.duration),
        _ => String::new(),
    }
}

/// The song's lines under the cover, as the theme lays them out.
fn song_lines(t: &berry_core::library::Track) -> Vec<Line<'static>> {
    theme::get().now_playing.iter().filter_map(|(format, style)| theme::fill(format, |k| detail(t, k)).map(|s| Line::styled(s, *style))).collect()
}


/// The cover in a box of its own, filling the pane.
fn draw_cover_box(f: &mut Frame, app: &mut App, area: Rect) {
    let cover_block = bordered().border_style(theme::get().cover_border);
    app.cover_area = cover_block.inner(area);
    f.render_widget(cover_block, area);
    draw_blocks(f, app);
}

/// The song, progress and controls, in a box titled like the big now playing box. In YouTube
/// mode, songs being downloaded take the right of it.
fn draw_info(f: &mut Frame, app: &mut App, area: Rect, yt: bool) {
    #[cfg(feature = "youtube")]
    let area = if yt && crate::youtube::has_fetches(app) {
        let [main, side] = Layout::horizontal([Constraint::Min(20), Constraint::Length(46)]).areas(area);
        crate::youtube::draw_fetches(f, app, side);
        main
    } else {
        area
    };
    let _ = yt;
    let block = bordered().title(now_playing_title(app)).padding(Padding::horizontal(1));
    let inner = block.inner(area);
    f.render_widget(block, area);
    draw_track_info(f, app, inner);
}

fn draw_tabs(f: &mut Frame, app: &App, area: Rect) {
    #[cfg(feature = "youtube")]
    if app.yt.active {
        f.render_widget(Paragraph::new(crate::youtube::tab_line(app, area.width)), area);
        return;
    }
    let mut spans = vec![Span::raw(" ")];
    let full: usize = Tab::ALL.iter().enumerate().map(|(i, t)| width(&format!(" [{}] {} ", i + 1, t.name())) + 1).sum::<usize>() + 1;
    let compact = full > area.width as usize;
    for (i, t) in Tab::ALL.iter().enumerate() {
        let label = if compact && *t != app.tab { format!(" [{}] ", i + 1) } else { format!(" [{}] {} ", i + 1, t.name()) };
        spans.push(if *t == app.tab {
            Span::styled(label, theme::get().tab_active)
        } else {
                Span::styled(label, dim())
            });
        spans.push(Span::raw(" "));
    }
    let mut used: usize = spans.iter().map(|s| width(&s.content)).sum();
    if app.tab == Tab::Search || !app.query.is_empty() {
        // the search, its end kept in view if it's longer than the room left
        let room = (area.width as usize).saturating_sub(used + 3 + 1 + 10).max(8);
        let c = cells(&app.query);
        let shown: String = if c.len() > room { format!("…{}", c[c.len() - (room - 1)..].concat()) } else { app.query.clone() };
        used += 3 + width(&shown) + usize::from(app.editing);
        spans.push(Span::styled(" / ", dim()));
        spans.push(Span::raw(shown));
        if app.editing { spans.push(cursor()); }
    }
    // "? help" only if there's room for it, rather than half of it
    if used + 10 <= area.width as usize { spans.push(Span::styled("    ? help", dim())); }
    f.render_widget(Paragraph::new(Line::from(spans)), area);
}

/// A fixed-width column on the right of a list row (an artist, a duration). Longer text ends in "…".
struct Col {
    text: String,
    style: Style,
    width: usize,
    right: bool, // right-aligned (numbers) or left-aligned (names)
}

fn col(text: String, style: Style, width: usize, right: bool) -> Col {
    Col { text, style, width, right }
}
pub fn cells(s: &str) -> Vec<String> {
    use unicode_segmentation::UnicodeSegmentation;
    use unicode_width::UnicodeWidthStr;
    let mut out: Vec<String> = Vec::new();
    for g in s.graphemes(true) {
        match g.width() {
            0 => {
                // a stray mark with nothing to sit on: onto the symbol before it
                let at = if out.last().is_some_and(String::is_empty) { out.len().checked_sub(2) } else { out.len().checked_sub(1) };
                if let Some(i) = at { out[i].push_str(g); }
            }
            1 => out.push(g.to_string()),
            _ => {
                out.push(g.to_string());
                out.push(String::new());
            }
        }
    }
    out
}

/// How many columns text takes on screen.
pub fn width(s: &str) -> usize {
    cells(s).len()
}

/// After cutting cells out of a line, any wide character that lost one of its halves becomes a
/// space, so nothing spills into the next column.
fn mend<T>(cells: &mut [(String, T)]) {
    use unicode_width::UnicodeWidthStr;
    let n = cells.len();
    for i in 0..n {
        let wide = cells[i].0.width() >= 2;
        if wide && cells.get(i + 1).is_none_or(|next| !next.0.is_empty()) { cells[i].0 = " ".into(); }
        if cells[i].0.is_empty() && (i == 0 || cells[i - 1].0.width() < 2) { cells[i].0 = " ".into(); }
    }
}

/// Text cut or padded to exactly `w` columns, ending in "…" if it had to be cut.
pub fn fit(text: &str, w: usize) -> String {
    let mut c: Vec<(String, ())> = cells(text).into_iter().map(|x| (x, ())).collect();
    if c.len() <= w {
        let pad = w - c.len();
        return format!("{text}{}", " ".repeat(pad));
    }
    c.truncate(w.saturating_sub(1));
    mend(&mut c);
    let mut out: String = c.into_iter().map(|(x, _)| x).collect();
    if w > 0 { out.push('…'); }
    out
}

fn names_width<'a>(names: impl Iterator<Item = &'a str>, row_width: u16) -> usize {
    names.map(width).max().unwrap_or(0).min(row_width as usize / 3)
}
fn row(prefix: Option<(String, Style)>, left: Vec<(String, Style)>, cols: Vec<Col>, width: u16, scroll: Option<usize>) -> Line<'static> {
    let width = width as usize;
    let prefix_w = prefix.as_ref().map_or(0, |(t, _)| self::width(t));
    let cols_w: usize = cols.iter().map(|c| c.width + 2).sum();
    let room = width.saturating_sub(cols_w + prefix_w);
    let chars: Vec<(String, Style)> = left.iter().flat_map(|(t, st)| cells(t).into_iter().map(move |c| (c, *st))).collect();
    let blank = (" ".to_string(), Style::new());
    let shown: Vec<(String, Style)> = if chars.len() <= room {
        let mut v = chars;
        v.resize(room, blank);
        v
    } else if let Some(ticks) = scroll {
        let mut v = slide(&chars, room, ticks, blank);
        mend(&mut v);
        v
    } else {
        let mut v: Vec<(String, Style)> = chars[..room.saturating_sub(1)].to_vec();
        mend(&mut v);
        if room > 0 { v.push(("…".to_string(), chars[room - 1].1)); }
        v
    };
    // regroup into spans of the same style
    let mut spans: Vec<Span<'static>> = Vec::new();
    if let Some((t, st)) = prefix { spans.push(Span::styled(t, st)); }
    let mut text = String::new();
    let mut style = shown.first().map_or(Style::new(), |c| c.1);
    for (c, st) in shown {
        if st != style {
            spans.push(Span::styled(std::mem::take(&mut text), style));
            style = st;
        }
        text.push_str(&c);
    }
    spans.push(Span::styled(text, style));
    for c in cols {
        let n = self::width(&c.text);
        let fitted = if n > c.width {
            match scroll {
                // the highlighted row scrolls long names too, in step with its title
                Some(ticks) => {
                    let all: Vec<(String, ())> = cells(&c.text).into_iter().map(|x| (x, ())).collect();
                    let mut v = slide(&all, c.width, ticks, (" ".to_string(), ()));
                    mend(&mut v);
                    v.into_iter().map(|(x, _)| x).collect()
                }
                None => fit(&c.text, c.width),
            }
        } else if c.right {
            format!("{}{}", " ".repeat(c.width - n), c.text)
        } else {
            format!("{}{}", c.text, " ".repeat(c.width - n))
        };
        spans.push(Span::raw("  "));
        spans.push(Span::styled(fitted, c.style));
    }
    Line::from(spans)
}
fn slide<T: Clone>(items: &[T], room: usize, ticks: usize, blank: T) -> Vec<T> {
    const GAP: usize = 4;
    const REST: usize = 6;
    let cycle = items.len() + GAP;
    let offset = (ticks % (cycle + REST)).saturating_sub(REST);
    (0..room).map(|i| items.get((offset + i) % cycle).cloned().unwrap_or_else(|| blank.clone())).collect()
}

/// How far the highlighted row's ribbon has scrolled
fn ticks(app: &mut App, list: u8, selected: Option<usize>) -> usize {
    let key = (list, selected.unwrap_or(usize::MAX));
    if app.marquee_key != key {
        app.marquee_key = key;
        app.marquee_since = Instant::now();
    }
    (app.marquee_since.elapsed().as_millis() / 200) as usize
}

/// The scroll position for row `i` of a list: only the highlighted row of the focused list moves.
fn scroll_for(i: usize, selected: Option<usize>, ticks: Option<usize>) -> Option<usize> {
    if Some(i) == selected { ticks } else { None }
}

fn draw_queue(f: &mut Frame, app: &mut App, area: Rect) {
    let width = area.width.saturating_sub(2);
    let sel = app.queue_state.selected();
    let t = Some(ticks(app, 0, sel));
    let artist_w = names_width(app.queue.iter().map(|tr| tr.artist.as_str()), width);
    // a song that isn't ready yet shows its status where its length would go
    let right = |tr: &crate::library::Track| app.statuses.get(&tr.path).map_or_else(|| fmt(tr.duration), |s| s.label.clone());
    let dur_w = app.queue.iter().map(|tr| self::width(&right(tr))).max().unwrap_or(0);
    let items: Vec<ListItem> = app
        .queue
        .iter()
        .enumerate()
        .map(|(i, tr)| {
            let (mark, mark_style) = marker(Some(i) == app.current);
            ListItem::new(row(
                Some((mark.clone(), mark_style)),
                vec![(tr.title.clone(), Style::new())],
                vec![col(tr.artist.clone(), dim(), artist_w, false), col(right(tr), dim(), dur_w, true)],
                width,
                scroll_for(i, sel, t),
            ))
        })
        .collect();
    let title = if app.queue.is_empty() {
        "queue · empty, press enter or a on something".to_string()
    } else {
        format!("queue · {} songs · J/K move · d remove", app.queue.len())
    };
    list(f, area, &title, items, &mut app.queue_state, true);
}

fn album_items(app: &App, indices: &[usize], with_artist: bool, width: u16, sel: Option<usize>, t: Option<usize>) -> Vec<ListItem<'static>> {
    let artist_w = if with_artist { names_width(indices.iter().map(|&i| app.albums[i].artist.as_str()), width) } else { 0 };
    indices
        .iter()
        .enumerate()
        .map(|(row_i, &i)| {
            let a = &app.albums[i];
            let cols = if with_artist { vec![col(a.artist.clone(), dim(), artist_w, false)] } else { vec![] };
            ListItem::new(row(None, vec![(a.title.clone(), Style::new())], cols, width, scroll_for(row_i, sel, t)))
        })
        .collect()
}

fn track_items(app: &App, album: Option<usize>, width: u16, sel: Option<usize>, t: Option<usize>) -> Vec<ListItem<'static>> {
    let playing = app.playing().map(|tr| tr.path.clone());
    album
        .map(|a| {
            let dur_w = app.albums[a].tracks.iter().map(|tr| fmt(tr.duration).len()).max().unwrap_or(0);
            app.albums[a]
                .tracks
                .iter()
                .enumerate()
                .map(|(i, tr)| {
                    let (mark, mark_style) = marker(Some(&tr.path) == playing.as_ref());
                    // untagged songs have no track number: leave the space blank rather than show 0
                    let number = if tr.number > 0 { format!("{:>2}", tr.number) } else { "  ".to_string() };
                    ListItem::new(row(
                        Some((format!("{mark}{number}  "), mark_style)),
                        vec![(tr.title.clone(), Style::new())],
                        vec![col(fmt(tr.duration), dim(), dur_w, true)],
                        width,
                        scroll_for(i, sel, t),
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Playlists on the left (sortable, and filterable with /), the selected one's songs on the right.
/// Songs whose files have gone missing are greyed out.
fn draw_playlists(f: &mut Frame, app: &mut App, area: Rect) {
    let [l, r] = Layout::horizontal([Constraint::Percentage(40), Constraint::Percentage(60)]).areas(area);
    let focus = app.col();
    let sel = app.playlist_state.selected();
    let t = (focus == 0).then(|| ticks(app, 7, sel));
    let width = l.width.saturating_sub(2);
    let count_w = app.playlist_order.iter().map(|&i| app.playlists[i].songs.len().to_string().len()).max().unwrap_or(0);
    let lists: Vec<ListItem<'static>> = app
        .playlist_order
        .iter()
        .enumerate()
        .map(|(row_i, &i)| {
            let p = &app.playlists[i];
            ListItem::new(row(None, vec![(p.name.clone(), Style::new())], vec![col(p.songs.len().to_string(), dim(), count_w, true)], width, scroll_for(row_i, sel, t)))
        })
        .collect();
    let mut title = format!("playlists · {}", sort_label(app, SortTarget::Playlists));
    if app.filtering || !app.playlist_filter.is_empty() {
        title = format!("{title} · /{}{}", app.playlist_filter, if app.filtering { theme::get().theme.symbols.cursor.clone() } else { String::new() });
    }
    app.sort_anchors[SortTarget::Playlists as usize] = l;
    if lists.is_empty() {
        let hint = if app.playlists.is_empty() {
            "no playlists yet.\n\npress s on a song, album or artist to start one, or :save name to save the queue."
        } else {
            "no playlists match. Esc clears the filter."
        };
        f.render_widget(Paragraph::new(hint).style(dim()).wrap(Wrap { trim: true }).block(bordered().title(format!(" {title} ")).padding(Padding::uniform(1))), l);
    } else {
        list(f, l, &title, lists, &mut app.playlist_state, focus == 0);
    }

    let sel = app.playlist_song_state.selected();
    let t = (focus == 1).then(|| ticks(app, 8, sel));
    let width = r.width.saturating_sub(2);
    let playing = app.playing().map(|tr| tr.path.clone());
    let (name, songs) = match app.selected_playlist() {
        Some(p) => (app.playlists[p].name.clone(), app.playlist_tracks(p)),
        None => (String::new(), Vec::new()),
    };
    let artist_w = names_width(songs.iter().map(|t| t.artist.as_str()), width);
    let dur_w = songs.iter().map(|t| fmt(t.duration).len()).max().unwrap_or(0);
    let items: Vec<ListItem<'static>> = songs
        .iter()
        .enumerate()
        .map(|(i, tr)| {
            let (mark, mark_style) = marker(Some(&tr.path) == playing.as_ref());
            if app.in_library(&tr.path) {
                ListItem::new(row(
                    Some((mark.clone(), mark_style)),
                    vec![(tr.title.clone(), Style::new())],
                    vec![col(tr.artist.clone(), dim(), artist_w, false), col(fmt(tr.duration), dim(), dur_w, true)],
                    width,
                    scroll_for(i, sel, t),
                ))
            } else {
                // the file's gone: keep its place in the playlist, but greyed out
                ListItem::new(row(Some((mark.to_string(), dim())), vec![(format!("{} (missing)", tr.title), dim())], vec![], width, scroll_for(i, sel, t)))
            }
        })
        .collect();
    let title = if name.is_empty() { "songs".to_string() } else { format!("{name} · {} song{}", songs.len(), if songs.len() == 1 { "" } else { "s" }) };
    list(f, r, &title, items, &mut app.playlist_song_state, focus == 1);
}

fn draw_albums(f: &mut Frame, app: &mut App, area: Rect) {
    let [l, r] = Layout::horizontal([Constraint::Percentage(45), Constraint::Percentage(55)]).areas(area);
    let col = app.col();
    let sel = app.album_state.selected();
    let t = (col == 0).then(|| ticks(app, 1, sel));
    let order = app.album_order.clone();
    let albums = album_items(app, &order, true, l.width.saturating_sub(2), sel, t);
    let title = format!("albums · {}", sort_label(app, SortTarget::Albums));
    app.sort_anchors[SortTarget::Albums as usize] = l;
    list(f, l, &title, albums, &mut app.album_state, col == 0);
    let sel = app.album_track_state.selected();
    let t = (col == 1).then(|| ticks(app, 2, sel));
    let tracks = track_items(app, app.selected_album(), r.width.saturating_sub(2), sel, t);
    list(f, r, "tracks", tracks, &mut app.album_track_state, col == 1);
}

fn draw_artists(f: &mut Frame, app: &mut App, area: Rect) {
    let [a, b, c] = Layout::horizontal([Constraint::Percentage(30), Constraint::Percentage(35), Constraint::Percentage(35)])
        .areas(area);
    let col = app.col();
    let sel = app.artist_state.selected();
    let t = (col == 0).then(|| ticks(app, 3, sel));
    let width = a.width.saturating_sub(2);
    let artists: Vec<ListItem> = app
        .artist_order
        .iter()
        .enumerate()
        .map(|(row_i, &i)| ListItem::new(row(None, vec![(app.artists[i].name.clone(), Style::new())], vec![], width, scroll_for(row_i, sel, t))))
        .collect();
    let title = format!("artists · {}", sort_label(app, SortTarget::Artists));
    app.sort_anchors[SortTarget::Artists as usize] = a;
    list(f, a, &title, artists, &mut app.artist_state, col == 0);
    let sel = app.artist_album_state.selected();
    let t = (col == 1).then(|| ticks(app, 4, sel));
    let albums = app
        .selected_artist()
        .map(|s| album_items(app, &app.artists[s].albums.clone(), false, b.width.saturating_sub(2), sel, t))
        .unwrap_or_default();
    let title = format!("albums · {}", sort_label(app, SortTarget::ArtistAlbums));
    app.sort_anchors[SortTarget::ArtistAlbums as usize] = b;
    list(f, b, &title, albums, &mut app.artist_album_state, col == 1);
    let sel = app.artist_track_state.selected();
    let t = (col == 2).then(|| ticks(app, 5, sel));
    let tracks = track_items(app, app.artist_album(), c.width.saturating_sub(2), sel, t);
    list(f, c, "tracks", tracks, &mut app.artist_track_state, col == 2);
}

fn draw_search(f: &mut Frame, app: &mut App, area: Rect) {
    if app.query.is_empty() {
        let hint = Paragraph::new("type to search artists, albums and songs.\nenter plays a song or opens an album or artist; a adds to the queue.")
            .style(dim())
            .block(bordered().title(" search ").padding(Padding::uniform(1)));
        f.render_widget(hint, area);
        return;
    }
    let width = area.width.saturating_sub(2);
    let sel = app.hit_state.selected();
    let t = (!app.editing).then(|| ticks(app, 6, sel));
    let items: Vec<ListItem> = app
        .hits
        .iter()
        .enumerate()
        .map(|(i, h)| {
            let (kind, main, extra) = match *h {
                Hit::Artist(a) => ("artist", app.artists[a].name.clone(), String::new()),
                Hit::Album(a) => ("album ", app.albums[a].title.clone(), app.albums[a].artist.clone()),
                Hit::Song(a, s) => {
                    let tr = &app.albums[a].tracks[s];
                    ("song  ", tr.title.clone(), format!("{} · {}", tr.artist, tr.album))
                }
            };
            ListItem::new(row(
                Some((format!("{kind}  "), dim())),
                vec![(main, Style::new()), (format!("  {extra}"), dim())],
                vec![],
                width,
                scroll_for(i, sel, t),
            ))
        })
        .collect();
    let title = format!("search · {} results", app.hits.len());
    list(f, area, &title, items, &mut app.hit_state, !app.editing);
}

fn draw_now_playing(f: &mut Frame, app: &mut App, area: Rect) {
    let block = bordered().title(now_playing_title(app));
    let inner = block.inner(area);
    f.render_widget(block, area);

    const INFO_ROWS: u16 = 8;
    let max_rows = inner.height.saturating_sub(INFO_ROWS + 3);
    let (rows, cols) = if app.cover_wide {
        let cols = inner.width.saturating_sub(4);
        let rows = (cols as u32 * 9 / 32).min(max_rows as u32) as u16;
        (rows, (rows as u32 * 32 / 9) as u16)
    } else {
        let rows = (inner.width.saturating_sub(4) / 2).min(max_rows);
        (rows, rows * 2)
    };
    let frame = Rect {
        x: inner.x + inner.width.saturating_sub(cols + 2) / 2,
        y: inner.y + 1,
        width: cols + 2,
        height: rows + 2,
    };
    if rows >= 4 {
        let cover_block = bordered().border_style(theme::get().cover_border);
        app.cover_area = cover_block.inner(frame);
        f.render_widget(cover_block, frame);
        draw_blocks(f, app);
    } else {
        app.cover_area = Rect::default();
    }

    let info_top = if rows >= 4 { frame.bottom() + 1 } else { inner.y + 1 };
    let info = Rect {
        x: inner.x + 2,
        y: info_top,
        width: inner.width.saturating_sub(4),
        height: inner.bottom().saturating_sub(info_top),
    };
    draw_track_info(f, app, info);
}

/// Title, artist, album, progress, and controls: shared by the big column and the bottom bar.
fn draw_track_info(f: &mut Frame, app: &App, info: Rect) {
    let [text, gauge, time, controls] = Layout::vertical([
        Constraint::Min(3),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(2),
    ])
        .areas(info);

    match app.playing() {
        // the song is still being fetched: it starts the moment it's ready
        Some(t) if app.waiting => {
            let label = app.statuses.get(&t.path).map_or(String::new(), |s| s.label.clone());
            f.render_widget(Paragraph::new(song_lines(t)).wrap(Wrap { trim: true }), text);
            f.render_widget(Paragraph::new(Line::styled(format!("getting it ready · {label}"), dim())), time);
        }
        Some(t) => {
            let pos = app.sink.get_pos();
            let ratio = if t.duration.is_zero() { 0.0 } else { (pos.as_secs_f64() / t.duration.as_secs_f64()).min(1.0) };
            f.render_widget(Paragraph::new(song_lines(t)).wrap(Wrap { trim: true }), text);
            f.render_widget(Paragraph::new(bar(ratio, gauge.width)), gauge);
            f.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::raw(fmt(pos)),
                    Span::styled(format!(" / {}", fmt(t.duration)), dim()),
                ])),
                time,
            );
        }
        None => f.render_widget(Paragraph::new("nothing playing").style(dim()), text),
    }

    // controls from the theme's icons (plain or Nerd Font), each with its key underneath
    let th = theme::get();
    let ic = th.icons(app.nerd_icons);
    let playing = app.current.is_some() && !app.sink.is_paused();
    let vol = format!("vol {}%", (app.volume * 100.0).round());
    let play = if playing { &ic.pause } else { &ic.play };
    // the icons spaced as always; each key centred under its icon (never overlapping the last)
    let (mut icons, mut keys) = (String::new(), String::new());
    let (mut at, mut keys_end) = (0usize, 0usize);
    for (icon, key, gap) in [(ic.prev.as_str(), "p", 3), (play.as_str(), "spc", 3), (ic.next.as_str(), "n", 5), (vol.as_str(), "- =", 0)] {
        let (iw, kw) = (width(icon), width(key));
        icons.push_str(icon);
        icons.push_str(&" ".repeat(gap));
        // (the volume's keys start where "vol" does)
        let centre = if key == "- =" { at + kw.saturating_sub(1) / 2 } else { at + iw.saturating_sub(1) / 2 };
        let start = centre.saturating_sub(kw.saturating_sub(1) / 2).max(keys_end + usize::from(keys_end > 0));
        keys.push_str(&" ".repeat(start - keys_end));
        keys.push_str(key);
        keys_end = start + kw;
        at += iw + gap;
    }
    // repeat and shuffle, each only if it fits whole (a narrow box drops them rather than cut them)
    let room = controls.width as usize;
    let mut icons = icons.trim_end().to_string();
    let repeat = match app.repeat {
        Repeat::Off => None,
        Repeat::All => Some(&ic.repeat_all),
        Repeat::One => Some(&ic.repeat_one),
    };
    let shuffled = app.unshuffled.is_some().then_some(&ic.shuffled);
    for label in [repeat, shuffled].into_iter().flatten() {
        if width(&icons) + 3 + width(label) <= room { icons.push_str(&format!("   {label}")); }
    }
    f.render_widget(Paragraph::new(vec![Line::raw(icons.trim_end().to_string()), Line::styled(keys.trim_end().to_string(), dim())]), controls);
}

fn draw_lyrics(f: &mut Frame, app: &mut App, area: Rect) {
    let playing = app.playing().map(|t| (t.path.clone(), t.title.clone()));
    let lyrics = app.lyrics.as_ref().filter(|(p, _)| playing.as_ref().is_some_and(|(pp, _)| pp == p)).map(|(_, l)| l);
    let title = match (&playing, lyrics) {
        (Some((_, t)), Some(l)) if l.synced => format!(" lyrics · {t} · synced "),
        (Some((_, t)), _) => format!(" lyrics · {t} "),
        _ => " lyrics ".to_string(),
    };
    let block = bordered().title(title).padding(Padding::new(2, 2, 1, 0));
    let inner = block.inner(area);
    f.render_widget(block, area);
    let message = |f: &mut Frame, lines: Vec<&str>| {
        f.render_widget(Paragraph::new(lines.into_iter().map(|l| Line::styled(l.to_string(), dim())).collect::<Vec<_>>()).wrap(Wrap { trim: true }), inner);
    };
    let Some(lyrics) = lyrics.filter(|_| !app.waiting) else {
        let msg = if app.waiting { "lyrics show up once the song is ready" } else { "nothing playing" };
        return message(f, vec![msg]);
    };
    if lyrics.lines.is_empty() {
        return message(f, vec![
            "no lyrics for this song.",
            "",
            "berry reads lyrics embedded in the file's tags, or a synced .lrc file with the same name next to it.",
        ]);
    }
    // every lyric line wrapped to the panel, remembering which line each row belongs to
    let width = inner.width as usize;
    let mut rows: Vec<(usize, String)> = Vec::new();
    for (i, l) in lyrics.lines.iter().enumerate() {
        for r in crate::lyrics::wrap(&l.text, width) { rows.push((i, r)); }
    }
    let height = inner.height as usize;
    let current = lyrics.current(app.sink.get_pos());
    let top = if lyrics.synced {
        // keep the current line a third of the way down, so what's coming is visible
        let first_row = current.and_then(|c| rows.iter().position(|(i, _)| *i == c)).unwrap_or(0);
        first_row.saturating_sub(height / 3)
    } else {
        let max = rows.len().saturating_sub(height);
        app.lyrics_scroll = app.lyrics_scroll.min(max);
        app.lyrics_scroll
    };
    let lines: Vec<Line> = rows
        .iter()
        .skip(top)
        .take(height)
        .map(|(i, text)| {
            let style = match current {
                Some(c) if *i == c => theme::get().lyrics_current,
                Some(c) if *i < c => theme::get().lyrics_sung, // already sung
                _ if lyrics.synced && current.is_none() => theme::get().lyrics_sung, // before the first line
                _ => Style::new(),
            };
            Line::styled(text.clone(), style)
        })
        .collect();
    f.render_widget(Paragraph::new(lines), inner);
}

fn draw_toasts(f: &mut Frame, app: &mut App, area: Rect) {
    app.toast_spots.clear();
    let width = (area.width / 2).clamp(24, 48).min(area.width.saturating_sub(2));
    let mut y = area.y + 2;
    for t in app.toasts.iter().rev().take(4) {
        let text_w = width.saturating_sub(4).max(1) as usize; // borders and padding
        let lines = t.text.chars().count().div_ceil(text_w).max(1) as u16;
        let height = lines + 3; // borders, plus a blank row for the bottom of the icon
        if height > area.bottom().saturating_sub(y) { break; }
        let rect = Rect { x: area.right().saturating_sub(width + 1), y, width, height };
        clear(f, rect);
        f.render_widget(
            Paragraph::new(t.text.as_str())
                .wrap(Wrap { trim: true })
                // the title is one bit of border then a 4-cell gap, right where the icon goes
                .block(bordered().title(format!("{}    ", theme::get().set.horizontal_top)).padding(Padding::new(1, 1, 1, 0))),
            rect,
        );
        // the icon's box: 4 cells wide, from the row above the toast down into its first row
        app.toast_spots.push(Rect { x: rect.x + 2, y: rect.y - 1, width: 4, height: 3 });
        y += height + 1;
    }
}

fn sort_label(app: &App, target: SortTarget) -> &'static str {
    target.options()[app.sorts[target as usize]]
}

/// The `o` menu: the sort options for the list under the cursor, the current one marked.
fn draw_sort_menu(f: &mut Frame, app: &mut App, area: Rect) {
    let current = match &app.menu { Some(m) => app.sorts[m.target as usize], None => return };
    let Some(menu) = app.menu.as_mut() else { return };
    let items: Vec<ListItem> = menu
        .target
        .options()
        .iter()
        .enumerate()
        .map(|(i, o)| ListItem::new(format!("{} {o}", if i == current { "●" } else { " " })))
        .collect();
    // tucked into the top-right corner of the list it sorts
    let anchor = app.sort_anchors[menu.target as usize];
    let w = 30.min(area.width.saturating_sub(2));
    let h = (items.len() as u16 + 2).min(area.height);
    let x = anchor.right().saturating_sub(w + 1).max(anchor.x + 1);
    let y = (anchor.y + 1).min(area.bottom().saturating_sub(h));
    let rect = Rect { x, y, width: w, height: h };
    clear(f, rect);
    f.render_stateful_widget(
        List::new(items)
            .block(bordered().title(format!(" sort {} ", menu.target.noun())).title_style(bold()))
            .highlight_style(theme::get().selected),
        rect,
        &mut menu.state,
    );
}

fn draw_help(f: &mut Frame, area: Rect, which: Help) {
    let lines = |rows: &[(&str, &str)], key_w: usize| -> Vec<Line<'static>> {
        rows.iter()
            .map(|(k, v)| {
                if k.is_empty() {
                    Line::styled(v.to_string(), bold())
                } else {
                    Line::from(vec![Span::raw(format!("{k:<key_w$}")), Span::styled(v.to_string(), dim())])
                }
            })
            .collect()
    };
    // a centred box of the given size, cleared, with a title; returns the space inside it
    let mut panel = |w: u16, h: u16, title: &str| -> Rect {
        let w = w.min(area.width.saturating_sub(2));
        let h = h.min(area.height);
        let rect = Rect { x: area.x + (area.width.saturating_sub(w)) / 2, y: area.y + (area.height.saturating_sub(h)) / 2, width: w, height: h };
        clear(f, rect);
        let block = bordered().title(format!(" {title} ")).padding(Padding::horizontal(1));
        let inner = block.inner(rect);
        f.render_widget(block, rect);
        inner
    };
    match which {
        Help::Keys => {
            let left: &[(&str, &str)] = &[
                ("", "playback"),
                ("enter", "play now"),
                ("a", "add to queue"),
                ("A", "add the whole album / artist"),
                ("space", "pause / resume"),
                ("n  p", "next / previous"),
                (",  .", "seek back / forward 5s"),
                ("-  =", "volume down / up"),
                ("L", "lyrics (j/k scroll, q closes)"),
                ("", ""),
                ("", "queue"),
                ("J  K", "move song down / up"),
                ("d", "remove song"),
                ("D", "clear queue (any tab)"),
                ("", ""),
                ("", "playlists"),
                ("s", "add to a playlist"),
                ("r", "rename (in playlists)"),
                ("d", "delete it / remove a song"),
                ("J  K", "move a song down / up"),
            ];
            let right: &[(&str, &str)] = &[
                ("", "moving around"),
                ("1-5", "jump to a tab"),
                ("tab", "next tab (shift+tab back)"),
                ("`", "back to the last tab"),
                ("j  k", "down / up"),
                ("h  l", "left / right column"),
                ("/", "search"),
                ("o", "sort this list"),
                (":", "command line (:help lists them)"),
                ("", ""),
                ("q", "quit"),
                ("? esc", "close this"),
            ];
            let inner = panel(84, left.len().max(right.len()) as u16 + 2, "keys");
            let [l, r] = Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).areas(inner);
            f.render_widget(Paragraph::new(lines(left, 7)), l);
            f.render_widget(Paragraph::new(lines(right, 7)), r);
        }
        Help::Commands => {
            let rows: &[(&str, &str)] = &[
                ("", "type : then a command. tab completes, up / down for earlier ones"),
                ("", ""),
                (":volume 60", "set the volume to 60, from 0 to 150"),
                (":seek 1:30", "jump to 1:30 in the song"),
                (":shuffle", "shuffle the queue; again to put it back"),
                (":repeat", "cycle off / all / one, or :repeat all"),
                (":lyrics", "show or hide the lyrics"),
                (":save mix", "save the queue as a playlist called mix"),
                (":video", "show videos' picture in the cover box (needs ffmpeg)"),
                (":clear", "clear the queue"),
                (":folder D:\\Music", "switch to another music folder (remembered)"),
                (":rescan", "reread the current folder"),
                (":icons nerd", "Nerd Font control icons (:icons plain to undo)"),
                (":art blocks", "covers in blocks, for terminals without Sixel (auto / sixel)"),
                (":theme", "pick a theme (:theme name to switch, :theme new name to make one)"),
                (":help", "this list"),
                (":q", "quit"),
                ("", ""),
                ("", "a unique start works too: :vol 60, :shuf, :rep one"),
            ];
            let inner = panel(76, rows.len() as u16 + 2, "commands");
            f.render_widget(Paragraph::new(lines(rows, 19)), inner);
        }
    }
}
