//! Downloads that are still coming.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TransfersCfg {
    pub on: bool,
}
impl TransfersCfg {
    /// Brings what somebody wrote into the file by hand back to what can be used.
    pub fn repair(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nothing_is_on_by_itself() {
        assert!(!TransfersCfg::default().on);
    }
}
