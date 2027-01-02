//! Notebooks with longer notes than the quick ones of Home.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotebooksCfg {
    pub on: bool,
}
impl NotebooksCfg {
    /// Brings what somebody wrote into the file by hand back to what can be used.
    pub fn repair(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nothing_is_on_by_itself() {
        assert!(!NotebooksCfg::default().on);
    }
}
