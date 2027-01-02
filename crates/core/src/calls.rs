//! The call that goes on, told from the programs that use the microphone.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CallsCfg {
    pub on: bool,
}
impl CallsCfg {
    /// Brings what somebody wrote into the file by hand back to what can be used.
    pub fn repair(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nothing_is_on_by_itself() {
        assert!(!CallsCfg::default().on);
    }
}
