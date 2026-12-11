//! Configurable application shortcuts.
//!
//! Key presses arrive as Qt "portable text" key sequences (e.g. `Ctrl+Shift+T`, produced by
//! `QKeySequence` in `terminalview.cpp`), and the settings UI records shortcuts with the same
//! conversion, so a recorded shortcut always matches the key press that created it.

use std::collections::HashMap;

/// Something a shortcut can do. The string ids are stored in the user's settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    NewTab,
    NewWindow,
    CloseTab,
    NextTab,
    PreviousTab,
    MoveTabLeft,
    MoveTabRight,
    MoveTabToNewWindow,
    RenameTab,
    Find,
    ClearScrollback,
    SaveOutput,
    Copy,
    Paste,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    ScrollPageUp,
    ScrollPageDown,
    ScrollTop,
    ScrollBottom,
    PreviousPrompt,
    NextPrompt,
    CopyLastOutput,
    SplitLeftRight,
    SplitTopBottom,
    ClosePane,
    ZoomPane,
    FocusPaneLeft,
    FocusPaneRight,
    FocusPaneUp,
    FocusPaneDown,
    SshPanel,
}

impl Action {
    pub(crate) const ALL: [Action; 33] = [
        Action::NewTab,
        Action::NewWindow,
        Action::CloseTab,
        Action::NextTab,
        Action::PreviousTab,
        Action::MoveTabLeft,
        Action::MoveTabRight,
        Action::MoveTabToNewWindow,
        Action::RenameTab,
        Action::Find,
        Action::ClearScrollback,
        Action::SaveOutput,
        Action::Copy,
        Action::Paste,
        Action::ZoomIn,
        Action::ZoomOut,
        Action::ZoomReset,
        Action::ScrollPageUp,
        Action::ScrollPageDown,
        Action::ScrollTop,
        Action::ScrollBottom,
        Action::PreviousPrompt,
        Action::NextPrompt,
        Action::CopyLastOutput,
        Action::SplitLeftRight,
        Action::SplitTopBottom,
        Action::ClosePane,
        Action::ZoomPane,
        Action::FocusPaneLeft,
        Action::FocusPaneRight,
        Action::FocusPaneUp,
        Action::FocusPaneDown,
        Action::SshPanel,
    ];

    pub(crate) fn id(self) -> &'static str {
        match self {
            Action::NewTab => "new-tab",
            Action::NewWindow => "new-window",
            Action::CloseTab => "close-tab",
            Action::NextTab => "next-tab",
            Action::PreviousTab => "previous-tab",
            Action::MoveTabLeft => "move-tab-left",
            Action::MoveTabRight => "move-tab-right",
            Action::MoveTabToNewWindow => "move-tab-to-new-window",
            Action::RenameTab => "rename-tab",
            Action::Find => "find",
            Action::ClearScrollback => "clear-scrollback",
            Action::SaveOutput => "save-output",
            Action::Copy => "copy",
            Action::Paste => "paste",
            Action::ZoomIn => "zoom-in",
            Action::ZoomOut => "zoom-out",
            Action::ZoomReset => "zoom-reset",
            Action::ScrollPageUp => "scroll-page-up",
            Action::ScrollPageDown => "scroll-page-down",
            Action::ScrollTop => "scroll-top",
            Action::ScrollBottom => "scroll-bottom",
            Action::PreviousPrompt => "previous-prompt",
            Action::NextPrompt => "next-prompt",
            Action::CopyLastOutput => "copy-last-output",
            Action::SplitLeftRight => "split-left-right",
            Action::SplitTopBottom => "split-top-bottom",
            Action::ClosePane => "close-pane",
            Action::ZoomPane => "zoom-pane",
            Action::FocusPaneLeft => "focus-pane-left",
            Action::FocusPaneRight => "focus-pane-right",
            Action::FocusPaneUp => "focus-pane-up",
            Action::FocusPaneDown => "focus-pane-down",
            Action::SshPanel => "ssh-panel",
        }
    }

    pub(crate) fn from_id(id: &str) -> Option<Action> {
        Action::ALL.into_iter().find(|a| a.id() == id)
    }

    /// Default shortcuts: the primary first, then optional alternates.
    pub(crate) fn defaults(self) -> &'static [&'static str] {
        match self {
            Action::NewTab => &["Ctrl+Shift+T"],
            // As in Konsole.
            Action::NewWindow => &["Ctrl+Shift+N"],
            Action::CloseTab => &["Ctrl+Shift+W"],
            Action::NextTab => &["Ctrl+PgDown", "Ctrl+Tab"],
            Action::PreviousTab => &["Ctrl+PgUp", "Ctrl+Shift+Backtab"],
            // As in Konsole.
            Action::MoveTabLeft => &["Ctrl+Shift+PgUp"],
            Action::MoveTabRight => &["Ctrl+Shift+PgDown"],
            // Konsole's "Detach Current Tab".
            Action::MoveTabToNewWindow => &["Ctrl+Shift+L"],
            // As in Konsole.
            Action::RenameTab => &["Ctrl+Alt+S"],
            Action::Find => &["Ctrl+Shift+F"],
            // As in Konsole.
            Action::ClearScrollback => &["Ctrl+Shift+K"],
            Action::SaveOutput => &["Ctrl+Shift+S"],
            Action::Copy => &["Ctrl+Shift+C"],
            Action::Paste => &["Ctrl+Shift+V", "Shift+Ins"],
            Action::ZoomIn => &["Ctrl+=", "Ctrl+Shift++", "Ctrl++"],
            Action::ZoomOut => &["Ctrl+-"],
            Action::ZoomReset => &["Ctrl+0"],
            Action::ScrollPageUp => &["Shift+PgUp"],
            Action::ScrollPageDown => &["Shift+PgDown"],
            Action::ScrollTop => &["Shift+Home"],
            Action::ScrollBottom => &["Shift+End"],
            // Shell integration (OSC 133 prompt marks).
            Action::PreviousPrompt => &["Ctrl+Shift+Up"],
            Action::NextPrompt => &["Ctrl+Shift+Down"],
            // As in kitty.
            Action::CopyLastOutput => &["Ctrl+Shift+G"],
            // Split and pane navigation keys as in Terminator.
            Action::SplitLeftRight => &["Ctrl+Shift+E"],
            Action::SplitTopBottom => &["Ctrl+Shift+O"],
            Action::ClosePane => &["Ctrl+Shift+X"],
            Action::ZoomPane => &["Ctrl+Shift+Z"],
            Action::FocusPaneLeft => &["Alt+Left"],
            Action::FocusPaneRight => &["Alt+Right"],
            Action::FocusPaneUp => &["Alt+Up"],
            Action::FocusPaneDown => &["Alt+Down"],
            // H for hosts.
            Action::SshPanel => &["Ctrl+Shift+H"],
        }
    }
}

/// Key sequence (portable text) → action.
#[derive(PartialEq, Eq)]
pub(crate) struct Shortcuts(HashMap<String, Action>);

impl Default for Shortcuts {
    fn default() -> Self {
        Self::from_bindings(
            Action::ALL
                .iter()
                .flat_map(|a| a.defaults().iter().map(move |seq| (a.id(), *seq))),
        )
    }
}

impl Shortcuts {
    /// Build from `(action id, key sequence)` pairs. Unknown ids and empty sequences are ignored;
    /// if a sequence is bound twice, the first binding wins.
    pub(crate) fn from_bindings<'a>(
        bindings: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Self {
        let mut map = HashMap::new();
        for (id, sequence) in bindings {
            if let (Some(action), false) = (Action::from_id(id), sequence.is_empty()) {
                map.entry(sequence.to_owned()).or_insert(action);
            }
        }
        Self(map)
    }

    pub(crate) fn lookup(&self, sequence: &str) -> Option<Action> {
        self.0.get(sequence).copied()
    }

    /// The default bindings as `"id\tsequence"` entries (primary before alternate), for the UI.
    pub(crate) fn default_entries() -> Vec<String> {
        Action::ALL
            .iter()
            .flat_map(|a| {
                a.defaults()
                    .iter()
                    .map(move |seq| format!("{}\t{seq}", a.id()))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_cover_every_action_without_conflicts() {
        let shortcuts = Shortcuts::default();
        let total: usize = Action::ALL.iter().map(|a| a.defaults().len()).sum();
        assert_eq!(
            shortcuts.0.len(),
            total,
            "two actions share a default shortcut"
        );
        for action in Action::ALL {
            assert_eq!(Action::from_id(action.id()), Some(action));
            for seq in action.defaults() {
                assert_eq!(shortcuts.lookup(seq), Some(action));
            }
        }
    }

    #[test]
    fn custom_bindings_replace_defaults() {
        let shortcuts =
            Shortcuts::from_bindings([("find", "Ctrl+F"), ("copy", ""), ("bogus", "F1")]);
        assert_eq!(shortcuts.lookup("Ctrl+F"), Some(Action::Find));
        assert_eq!(shortcuts.lookup("Ctrl+Shift+F"), None);
        assert_eq!(shortcuts.lookup("F1"), None);
    }
}
