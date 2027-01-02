//! An Android phone that speaks the protocol of KDE Connect.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AndroidCfg {
    pub on: bool,
}
impl AndroidCfg {
    /// Brings what somebody wrote into the file by hand back to what can be used.
    pub fn repair(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nothing_is_on_by_itself() {
        assert!(!AndroidCfg::default().on);
    }
}
