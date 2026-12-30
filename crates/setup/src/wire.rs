use std::fmt;

use mayoli_core::{DeviceId, Route, VoiceLink};
use mayoli_modules::{Error, Hex, quiz::Settings};
use serde::{Deserialize, Serialize};
#[cfg(test)]
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
pub enum Trouble {
    Unreachable,
    Consent,
    File,
    Storage,
    Gesture,
    Code,
    Refused,
    Full,
    Access,
    Outdated,
    Playing,
    Wifi,
    Changed,
    Damaged,
    Contract,
    Author,
    Version,
    Capability,
    Size,
    Space,
    Recalled,
    Incompatible,
    Settings,
    Launch,
    Planned,
}

impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "setup: {self:?}")
    }
}

impl std::error::Error for Trouble {}

impl From<Error> for Trouble {
    fn from(error: Error) -> Self {
        match error {
            Error::Contract | Error::Compute => Self::Contract,
            Error::Version => Self::Version,
            Error::Author => Self::Author,
            Error::Missing(_) => Self::Capability,
            Error::Recalled => Self::Recalled,
            Error::Incompatible => Self::Incompatible,
            Error::Resources => Self::Size,
            Error::Space => Self::Space,
            Error::AccessDenied => Self::Access,
            Error::Shutdown | Error::Launch => Self::Launch,
            Error::Signature
            | Error::Format
            | Error::Identity
            | Error::Manifest
            | Error::Reply(_)
            | Error::Notices => Self::Damaged,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
pub enum Network {
    Lan,
    Tailscale,
}

impl From<Network> for Route {
    fn from(network: Network) -> Self {
        match network {
            Network::Lan => Self::Lan,
            Network::Tailscale => Self::Tailscale,
        }
    }
}

pub(crate) fn voice_link(host: u16, network: Network) -> VoiceLink {
    VoiceLink {
        host: DeviceId(host),
        route: network.into(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub struct Device {
    pub id: u16,
    pub name: String,
    #[cfg_attr(test, ts(type = "string"))]
    pub key: Hex,
    pub controller: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub struct Candidate {
    pub name: String,
    #[cfg_attr(test, ts(type = "string"))]
    pub key: Hex,
    pub controller: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub struct Invitation {
    pub code: String,
    pub seconds: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub struct Routes {
    pub lan: bool,
    pub tailscale: bool,
}

impl Routes {
    pub(crate) fn allows(self, network: Network) -> bool {
        match network {
            Network::Lan => self.lan,
            Network::Tailscale => self.tailscale,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
pub struct Installed {
    pub id: String,
    pub title: String,
    pub author: String,
    #[cfg_attr(test, ts(type = "string"))]
    pub author_key: Hex,
    pub version: u32,
    #[cfg_attr(test, ts(type = "string"))]
    pub fingerprint: Hex,
    pub report_url: Option<String>,
    #[cfg_attr(test, ts(type = "import('../settings').Settings | null"))]
    pub settings: Option<Settings>,
    pub blocked: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub struct Limits {
    pub file: u32,
    pub free: u32,
    pub computes: bool,
    pub motion: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub devices: Vec<Device>,
    pub host: Option<u16>,
    pub routes: Routes,
    #[cfg_attr(test, ts(type = "number"))]
    pub revision: u64,
    pub host_ready: bool,
    pub listening: bool,
    pub playing: bool,
    pub alert: bool,
    pub address: Option<String>,
    pub candidate: Option<Candidate>,
    pub invitation: Option<Invitation>,
    pub games: Vec<Installed>,
    pub next: Option<String>,
    pub calm: bool,
    pub notices: u32,
    pub limits: Limits,
}

impl Status {
    pub(crate) fn game(&self, id: &str) -> Option<&Installed> {
        self.games.iter().find(|game| game.id == id)
    }
}

#[derive(Serialize, Deserialize)]
pub(crate) enum Request {
    Status,
    JoinWifi {
        ssid: String,
        password: String,
    },
    Approve(Hex),
    Refuse(Hex),
    InviteHost,
    SelectHost(u16),
    Authorize {
        host: u16,
        network: Network,
        revision: u64,
    },
    Revoke {
        host: u16,
        network: Network,
    },
    RemoveDevice(u16),
    Install(Install),
    RemoveGame {
        id: String,
        expected: Hex,
        interrupt: bool,
    },
    Next(String),
    Tune(String, Settings),
    Calm(bool),
    Notices {
        size: usize,
    },
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Install {
    pub id: String,
    pub fingerprint: Hex,
    pub size: usize,
    pub expected: Option<Hex>,
    pub interrupt: bool,
}

impl Request {
    pub fn needs_consent(&self) -> bool {
        !matches!(
            self,
            Self::Status
                | Self::JoinWifi { .. }
                | Self::Refuse(_)
                | Self::Next(_)
                | Self::Tune(..)
                | Self::Calm(_)
                | Self::Notices { .. }
        )
    }

    pub fn is_slow(&self) -> bool {
        matches!(
            self,
            Self::JoinWifi { .. }
                | Self::Install(_)
                | Self::RemoveGame { .. }
                | Self::Notices { .. }
        )
    }
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Envelope {
    pub consent: bool,
    pub request: Request,
}

#[derive(Serialize, Deserialize)]
pub(crate) enum Answer {
    SendFile,
    Status(Box<Status>),
}

#[derive(Serialize, Deserialize)]
pub(crate) enum Welcome {
    AwaitApproval,
    Accepted,
}

pub fn hostname(robot: &Hex) -> String {
    let mut name = robot.to_string();
    name.truncate(8);
    format!("mayoli-{name}.local")
}
