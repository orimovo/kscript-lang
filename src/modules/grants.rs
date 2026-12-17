//! Checked at binding time. These are permissions to generate specific host
//! operations, never paths, connections or runtime authority.
use super::{Result, manifest_error};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Grants(u8);

const NAMES: [&str; 6] = ["read", "write", "connect", "listen", "exec", "service"];

impl Grants {
    pub(super) fn parse(value: &Value) -> Result<Self> {
        let list = value
            .as_array()
            .filter(|v| !v.is_empty() && v.len() <= NAMES.len())
            .ok_or_else(manifest_error)?;
        let mut grants = Self::default();
        for name in list {
            let bit =
                Self::bit(name.as_str().ok_or_else(manifest_error)?).ok_or_else(manifest_error)?;
            if grants.0 & bit != 0 {
                return Err(manifest_error());
            }
            grants.0 |= bit;
        }
        Ok(grants)
    }

    fn bit(name: &str) -> Option<u8> {
        NAMES.iter().position(|&n| n == name).map(|i| 1 << i)
    }

    pub(super) fn names(self) -> Vec<&'static str> {
        NAMES.into_iter().filter(|n| self.has(n)).collect()
    }

    pub(crate) fn listens(self) -> bool {
        self.has("listen")
    }

    pub(crate) fn any(self) -> bool {
        self.0 != 0
    }

    pub(crate) fn covers(self, called: Self) -> bool {
        self.0 & called.0 == called.0
    }

    fn has(self, grant: &str) -> bool {
        Self::bit(grant).is_some_and(|bit| self.0 & bit != 0)
    }

    pub(crate) fn allows(self, primitive: &str) -> bool {
        match primitive {
            "hostRead" => self.has("read"),
            "hostWrite" => self.has("write"),
            "hostExchange" => self.has("connect"),
            "hostReceive" | "hostReceiveBytes" | "hostSend" => self.has("listen"),
            "hostProcess" => self.has("exec"),
            "hostService" => self.has("service"),
            "hostByteLength" => self.any(),
            _ => false,
        }
    }
}
