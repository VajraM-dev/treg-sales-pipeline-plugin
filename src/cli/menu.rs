//! A menu for the terminal.

use crossterm::event::KeyEvent;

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
    todo!()
}

/// Shows the menu and returns the chosen item, or `None` for quit. Always restores the terminal.
pub fn choose(heading: &str, items: &[Item]) -> Result<Option<usize>> {
    todo!()
}
