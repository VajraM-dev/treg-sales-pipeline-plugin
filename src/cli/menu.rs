//! A menu for the terminal.

use std::io::{self, Write};

use crossterm::style::Print;
use crossterm::{
    cursor::{Hide, MoveTo, Show},
    event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    execute, queue,
    terminal::{self, Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen},
};

use super::output::clean;
use crate::Result;

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// The key that picks it, such as `1` or `q`.
    pub key: char,
    pub label: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The item now highlighted.
    Move(usize),
    Choose(usize),
    Quit,
}

/// What one key press does. Needs no terminal, so tests call it directly.
pub fn step(items: &[Item], selected: usize, key: KeyEvent) -> Step {
    let code = key.code;
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        if matches!(code, KeyCode::Char('c') | KeyCode::Char('C')) {
            return Step::Quit;
        }
        return Step::Move(selected);
    }
    if matches!(code, KeyCode::Char('q') | KeyCode::Char('Q')) {
        return Step::Quit;
    }
    match code {
        KeyCode::Up => {
            if items.is_empty() {
                return Step::Move(selected);
            }
            let current = selected.min(items.len() - 1);
            Step::Move(if current == 0 {
                items.len() - 1
            } else {
                current - 1
            })
        }
        KeyCode::Down => {
            if items.is_empty() {
                return Step::Move(selected);
            }
            let current = selected.min(items.len() - 1);
            Step::Move(if current + 1 == items.len() {
                0
            } else {
                current + 1
            })
        }
        KeyCode::Enter => {
            if selected < items.len() {
                Step::Choose(selected)
            } else {
                Step::Move(selected)
            }
        }
        KeyCode::Char(c) => {
            if let Some((i, _)) = items
                .iter()
                .enumerate()
                .find(|(_, item)| item.key.eq_ignore_ascii_case(&c))
            {
                Step::Choose(i)
            } else {
                Step::Move(selected.min(items.len().saturating_sub(1)))
            }
        }
        _ => Step::Move(selected),
    }
}

struct Restore;

impl Drop for Restore {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
        let mut out = io::stdout();
        let _ = execute!(out, Show, LeaveAlternateScreen);
        let _ = out.flush();
    }
}

/// Shows the menu and returns the chosen item, or `None` for quit. Always restores the terminal.
pub fn choose(heading: &str, items: &[Item]) -> Result<Option<usize>> {
    if items.is_empty() {
        return Ok(None);
    }
    terminal::enable_raw_mode()?;
    let _restore = Restore;
    let mut out = io::stdout();
    execute!(out, EnterAlternateScreen, Hide)?;

    let mut selected = 0;
    loop {
        draw(heading, items, selected)?;
        match event::read()? {
            Event::Key(key) if matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) => {
                match step(items, selected, key) {
                    Step::Move(i) => selected = i,
                    Step::Choose(i) => return Ok(Some(i)),
                    Step::Quit => return Ok(None),
                }
            }
            _ => {}
        }
    }
}

fn is_press(event: &Event) -> bool {
    matches!(event, Event::Key(key) if key.kind == KeyEventKind::Press)
}

/// Keeps what was printed on the screen until a key is pressed, because the menu covers it.
pub fn pause() -> Result<()> {
    println!("\nPress any key to go back to the menu.");
    terminal::enable_raw_mode()?;
    let pressed = loop {
        match event::read() {
            Ok(event) if !is_press(&event) => {}
            other => break other,
        }
    };
    terminal::disable_raw_mode()?;
    pressed?;
    Ok(())
}

fn draw(heading: &str, items: &[Item], selected: usize) -> io::Result<()> {
    let width = match terminal::size() {
        Ok((w, _)) => usize::from(w).max(1),
        Err(_) => 80,
    };
    let heading = clean(heading);
    let mut screen = String::new();
    for line in heading.lines() {
        screen.push_str(&clip(line, width));
        screen.push_str("\r\n");
    }
    screen.push_str("\r\n");
    for (i, item) in items.iter().enumerate() {
        let marker = if i == selected { ">" } else { " " };
        let label = clean(&item.label);
        let line = format!("{marker} {}  {label}", item.key);
        screen.push_str(&clip(&line, width));
        screen.push_str("\r\n");
    }
    screen.push_str("\r\nUse the arrow keys or type a number.\r\n");

    let mut out = io::stdout();
    queue!(out, Clear(ClearType::All), MoveTo(0, 0), Print(screen))?;
    out.flush()
}

fn clip(line: &str, width: usize) -> String {
    line.chars().take(width).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items() -> Vec<Item> {
        vec![
            Item {
                key: '1',
                label: "Open the dashboard".into(),
            },
            Item {
                key: '2',
                label: "See who to contact today".into(),
            },
        ]
    }

    fn press(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn only_a_key_press_ends_a_pause() {
        let released = KeyEvent {
            kind: KeyEventKind::Release,
            ..press(KeyCode::Enter)
        };
        assert!(is_press(&Event::Key(press(KeyCode::Enter))));
        assert!(!is_press(&Event::Key(released)));
        assert!(!is_press(&Event::Resize(80, 24)));
    }

    #[test]
    fn arrows_move_and_wrap() {
        let items = items();
        assert_eq!(step(&items, 0, press(KeyCode::Down)), Step::Move(1));
        assert_eq!(step(&items, 1, press(KeyCode::Down)), Step::Move(0));
        assert_eq!(step(&items, 0, press(KeyCode::Up)), Step::Move(1));
    }

    #[test]
    fn numbers_and_enter_choose() {
        let items = items();
        assert_eq!(step(&items, 0, press(KeyCode::Char('2'))), Step::Choose(1));
        assert_eq!(step(&items, 1, press(KeyCode::Enter)), Step::Choose(1));
    }

    #[test]
    fn q_and_ctrl_c_quit() {
        let items = items();
        assert_eq!(step(&items, 0, press(KeyCode::Char('q'))), Step::Quit);
        let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert_eq!(step(&items, 0, ctrl_c), Step::Quit);
    }
}
