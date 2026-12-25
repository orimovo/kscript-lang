//! Checked at binding time. These are permissions to generate specific host
//! operations, never paths, connections or runtime authority.
use super::{Result, manifest_error};
use crate::maps::BTreeSet;
use serde_json::Value;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Grants {
    bits: u16,
    // Each name is its own delegation. There is no wildcard.
    env: BTreeSet<String>,
}

pub(super) const NAMES: [&str; 11] = [
    "read", "write", "connect", "listen", "exec", "service", "clock", "edit", "ask", "random",
    "settings",
];
const MAX_ENV: usize = 16;

/// Whether a manifest may delegate this name.
pub(super) fn known(name: &str) -> bool {
    match name.strip_prefix("env:") {
        Some(name) => crate::system::env_name(name),
        None => NAMES.contains(&name),
    }
}

impl Grants {
    pub(super) fn parse(value: &Value) -> Result<Self> {
        let list = value
            .as_array()
            .filter(|v| !v.is_empty() && v.len() <= NAMES.len() + MAX_ENV)
            .ok_or_else(manifest_error)?;
        let mut grants = Self::default();
        for name in list {
            let name = name.as_str().ok_or_else(manifest_error)?;
            if let Some(name) = name.strip_prefix("env:") {
                if !crate::system::env_name(name)
                    || grants.env.len() == MAX_ENV
                    || !grants.env.insert(name.into())
                {
                    return Err(manifest_error());
                }
                continue;
            }
            let bit = Self::bit(name).ok_or_else(manifest_error)?;
            if grants.bits & bit != 0 {
                return Err(manifest_error());
            }
            grants.bits |= bit;
        }
        Ok(grants)
    }

    fn bit(name: &str) -> Option<u16> {
        NAMES.iter().position(|&n| n == name).map(|i| 1 << i)
    }

    pub(super) fn names(&self) -> Vec<String> {
        NAMES
            .into_iter()
            .filter(|n| self.has(n))
            .map(str::to_owned)
            .chain(self.env.iter().map(|n| format!("env:{n}")))
            .collect()
    }

    pub(crate) fn listens(&self) -> bool {
        self.has("listen")
    }

    pub(crate) fn asks(&self) -> bool {
        self.has("ask")
    }

    pub(crate) fn tells_time(&self) -> bool {
        self.has("clock")
    }

    pub(crate) fn draws(&self) -> bool {
        self.has("random")
    }

    pub(crate) fn reads(&self) -> bool {
        self.has("read")
    }

    pub(crate) fn writes(&self) -> bool {
        self.has("write")
    }

    pub(crate) fn edits(&self) -> bool {
        self.has("edit")
    }

    pub(crate) fn settings(&self) -> bool {
        self.has("settings")
    }

    pub(crate) fn any(&self) -> bool {
        self.bits != 0 || !self.env.is_empty()
    }

    /// The rights of `called` that these lack.
    pub(super) fn lacking(&self, called: &Self) -> Vec<String> {
        let own = self.names();
        let names = called.names().into_iter();
        names.filter(|n| !own.contains(n)).collect()
    }

    pub(crate) fn covers(&self, called: &Self) -> bool {
        self.bits & called.bits == called.bits && called.env.is_subset(&self.env)
    }

    fn has(&self, grant: &str) -> bool {
        Self::bit(grant).is_some_and(|bit| self.bits & bit != 0)
    }

    pub(crate) fn env(&self) -> &BTreeSet<String> {
        &self.env
    }

    pub(crate) fn reads_env(&self, name: &str) -> bool {
        self.env.contains(name)
    }

    /// The rights a host operation needs, all of them.
    fn rights(primitive: &str) -> &'static [&'static str] {
        match primitive {
            "hostRead" | "hostReadBytes" | "hostReadLines" | "hostReadOrNull" | "hostStat"
            | "hostList" => &["read"],
            "hostWrite" | "hostCreateFolder" => &["write"],
            // What it creates is a copy of what it reads.
            "hostCopy" => &["read", "write"],
            "hostReplace" | "hostAppend" | "hostMove" | "hostDelete" => &["edit"],
            "hostAsk" | "hostAskHidden" => &["ask"],
            "hostExchange" | "hostRedisRead" => &["connect"],
            "hostReceive" | "hostReceiveBytes" | "hostSend" | "hostSocket" => &["listen"],
            "hostProcess" => &["exec"],
            // `RIGHTS` asks more of who calls the last two.
            "hostService" | "hostServiceRead" | "hostServiceBytes" | "hostServiceSave"
            | "hostServiceReplace" => &["service"],
            "hostClock" | "hostNow" | "hostUuidSorted" => &["clock"],
            "hostUuid" | "hostEntropy" | "hostRandom" | "hostFixRandom" => &["random"],
            _ => &[],
        }
    }

    /// The rights that a host operation needs and these lack.
    pub(crate) fn short(&self, primitive: &str) -> Vec<String> {
        let rights = Self::rights(primitive).iter();
        rights
            .filter(|right| !self.has(right))
            .map(|right| right.to_string())
            .collect()
    }

    pub(crate) fn allows(&self, primitive: &str) -> bool {
        match primitive {
            "hostEnv" => !self.env.is_empty(),
            "hostSetting" | "hostSettings" | "hostSettingKept" | "hostSettingOverride" => {
                self.has("settings")
            }
            "hostByteLength" | "hostInRequest" | "hostTerminal" | "hostPrintError"
            | "hostRunning" => self.any(),
            // A line for whoever runs the program, with nothing hidden in it.
            "hostLog" | "hostLogs" | "hostLogged" => true,
            _ => !Self::rights(primitive).is_empty() && self.short(primitive).is_empty(),
        }
    }
}

#[test]
fn a_caller_needs_each_environment_name() {
    let parse = |v| Grants::parse(&v).unwrap();
    let callee = parse(serde_json::json!(["env:A"]));
    assert!(!parse(serde_json::json!(["env:B"])).covers(&callee));
    assert!(!parse(serde_json::json!(["clock"])).covers(&callee));
    assert!(parse(serde_json::json!(["env:A", "env:B"])).covers(&callee));
}
