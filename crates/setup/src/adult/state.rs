use mayoli_core::{Difficulty, questions_for_difficulty_count};
use mayoli_modules::{Hex, quiz::Settings};
use serde::{Deserialize, Serialize};
#[cfg(test)]
use ts_rs::TS;

use super::voice::Readiness;
use super::{Contact, Worker};
use crate::wire::{Network, Status, Trouble};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(TS), ts(export))]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Command {
    JoinRobotWifi {
        password: String,
    },
    Pair {
        address: Option<String>,
        code: String,
        name: String,
    },
    ClosePairing,
    SetWifi {
        #[cfg_attr(test, ts(type = "string"))]
        robot: Hex,
        ssid: String,
        password: String,
    },
    SetAddress {
        #[cfg_attr(test, ts(type = "string"))]
        robot: Hex,
        address: String,
    },
    Forget {
        #[cfg_attr(test, ts(type = "string"))]
        robot: Hex,
    },
    Approve {
        #[cfg_attr(test, ts(type = "string"))]
        robot: Hex,
        #[cfg_attr(test, ts(type = "string"))]
        key: Hex,
    },
    Refuse {
        #[cfg_attr(test, ts(type = "string"))]
        robot: Hex,
        #[cfg_attr(test, ts(type = "string"))]
        key: Hex,
    },
    InviteHost {
        #[cfg_attr(test, ts(type = "string"))]
        robot: Hex,
    },
    SelectHost {
        #[cfg_attr(test, ts(type = "string"))]
        robot: Hex,
        device: u16,
    },
    Authorize {
        #[cfg_attr(test, ts(type = "string"))]
        robot: Hex,
        host: u16,
        network: Network,
        #[cfg_attr(test, ts(type = "number"))]
        revision: u64,
    },
    Revoke {
        #[cfg_attr(test, ts(type = "string"))]
        robot: Hex,
        host: u16,
        network: Network,
    },
    RemoveDevice {
        #[cfg_attr(test, ts(type = "string"))]
        robot: Hex,
        device: u16,
    },
    Import {
        path: String,
    },
    Discard {
        #[cfg_attr(test, ts(type = "string"))]
        fingerprint: Hex,
    },
    Install {
        #[cfg_attr(test, ts(type = "string"))]
        robot: Hex,
        #[cfg_attr(test, ts(type = "string"))]
        fingerprint: Hex,
    },
    RemoveGame {
        #[cfg_attr(test, ts(type = "string"))]
        robot: Hex,
        game: String,
    },
    Apply {
        #[cfg_attr(test, ts(type = "string"))]
        robot: Hex,
        change: u32,
        stop: bool,
    },
    Cancel {
        #[cfg_attr(test, ts(type = "string"))]
        robot: Hex,
        change: u32,
    },
    ChooseNext {
        #[cfg_attr(test, ts(type = "string"))]
        robot: Hex,
        game: String,
    },
    Tune {
        #[cfg_attr(test, ts(type = "string"))]
        robot: Hex,
        game: String,
        #[cfg_attr(test, ts(type = "import('../settings').Settings"))]
        settings: Settings,
    },
    SetCalm {
        #[cfg_attr(test, ts(type = "string"))]
        robot: Hex,
        calm: bool,
    },
    PrepareVoice,
    StopPreparing,
    ImportVoice {
        paths: Vec<String>,
    },
    RetryVoice,
    Rehearse {
        #[cfg_attr(test, ts(type = "string"))]
        robot: Hex,
    },
}

impl Command {
    pub(super) fn consent_reason(&self) -> Option<&'static str> {
        Some(match self {
            Self::Pair { .. } => "Donner à cet appareil le contrôle du robot",
            Self::Forget { .. } => "Oublier ce robot",
            Self::Approve { .. } => "Autoriser un nouvel appareil",
            Self::InviteHost { .. } => "Inviter un ordinateur pour la voix",
            Self::SelectHost { .. } => "Choisir l’appareil qui comprend la voix",
            Self::Authorize { network, .. } => match network {
                Network::Lan => "Autoriser la voix sur le réseau de la maison",
                Network::Tailscale => "Autoriser la voix par Tailscale, hors de la maison",
            },
            Self::Revoke { .. } => "Retirer un accord pour la voix",
            Self::RemoveDevice { .. } => "Retirer l’accès d’un appareil",
            Self::Install { .. } => "Installer un jeu",
            Self::RemoveGame { .. } => "Retirer un jeu",
            Self::Apply { .. } => "Appliquer un changement prévu",
            Self::JoinRobotWifi { .. }
            | Self::ClosePairing
            | Self::SetWifi { .. }
            | Self::SetAddress { .. }
            | Self::Refuse { .. }
            | Self::Import { .. }
            | Self::Discard { .. }
            | Self::Cancel { .. }
            | Self::ChooseNext { .. }
            | Self::Tune { .. }
            | Self::SetCalm { .. }
            | Self::PrepareVoice
            | Self::StopPreparing
            | Self::ImportVoice { .. }
            | Self::RetryVoice
            | Self::Rehearse { .. } => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Plan {
    Install {
        #[cfg_attr(test, ts(type = "string"))]
        fingerprint: Hex,
        game: String,
        title: String,
        version: u32,
        #[cfg_attr(test, ts(type = "string | null"))]
        expected: Option<Hex>,
    },
    RemoveGame {
        game: String,
        title: String,
        #[cfg_attr(test, ts(type = "string"))]
        expected: Hex,
    },
    Revoke {
        host: u16,
        network: Network,
    },
    RemoveDevice {
        device: u16,
        name: String,
    },
}

impl Plan {
    fn game(&self) -> Option<&str> {
        match self {
            Self::Install { game, .. } | Self::RemoveGame { game, .. } => Some(game),
            Self::Revoke { .. } | Self::RemoveDevice { .. } => None,
        }
    }

    pub(super) fn concerns_same(&self, other: &Self) -> bool {
        self == other || (self.game().is_some() && self.game() == other.game())
    }

    pub(super) fn renew(&mut self, status: &Status) {
        match self {
            Self::Install { game, expected, .. } => {
                *expected = status.game(game).map(|game| game.fingerprint);
            }
            Self::RemoveGame { game, expected, .. } => {
                if let Some(installed) = status.game(game) {
                    *expected = installed.fingerprint;
                }
            }
            Self::Revoke { .. } | Self::RemoveDevice { .. } => {}
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub struct Change {
    pub id: u32,
    pub plan: Plan,
    pub trouble: Option<Trouble>,
}

impl Change {
    pub(super) fn retries_alone(&self) -> bool {
        self.trouble.is_none()
            || (self.plan.game().is_none() && self.trouble == Some(Trouble::Storage))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
pub enum Reach {
    Searching,
    Online,
    Offline,
    Removed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
pub enum Pairing {
    Connecting,
    Waiting,
    Failed(Trouble),
    Joined(#[cfg_attr(test, ts(type = "string"))] Hex),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
pub struct Sheet {
    pub id: String,
    pub title: String,
    pub author: String,
    #[cfg_attr(test, ts(type = "string"))]
    pub author_key: Hex,
    pub version: u32,
    pub changes: String,
    pub minimum_age: u8,
    pub language: String,
    pub reading_required: bool,
    pub hardware: String,
    pub report_url: Option<String>,
    #[cfg_attr(test, ts(type = "string"))]
    pub fingerprint: Hex,
    pub size: u32,
    pub computes: bool,
    pub motion: bool,
    pub bundled: bool,
    pub blocked: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub struct Offer {
    #[cfg_attr(test, ts(type = "string"))]
    pub fingerprint: Hex,
    pub installed: bool,
    pub trouble: Option<Trouble>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
pub enum Rehearsal {
    Running,
    Passed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
pub struct RobotView {
    #[cfg_attr(test, ts(type = "string"))]
    pub key: Hex,
    pub address: String,
    pub reach: Reach,
    pub me: Option<u16>,
    pub status: Option<Status>,
    pub changes: Vec<Change>,
    pub offers: Vec<Offer>,
    pub recall_pending: bool,
    pub rehearsal: Option<Rehearsal>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub struct Levels {
    pub easy: u8,
    pub medium: u8,
    pub hard: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
#[serde(rename_all = "camelCase")]
pub enum Stage {
    Missing,
    Preparing,
    Stored,
    Loading,
    Ready,
    Failed(Trouble),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS))]
pub struct Voice {
    pub stage: Stage,
    #[cfg_attr(test, ts(type = "number"))]
    pub received: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(TS), ts(export))]
pub struct State {
    pub robots: Vec<RobotView>,
    pub library: Vec<Sheet>,
    pub pairing: Option<Pairing>,
    pub trouble: Option<Trouble>,
    pub busy: bool,
    pub levels: Levels,
    pub voice: Voice,
    pub awake: bool,
}

impl State {
    pub(super) fn of(worker: &Worker) -> Self {
        let library = worker.library.sheets(&worker.registry);
        let robots = worker
            .contacts
            .iter()
            .enumerate()
            .map(|(index, contact)| {
                let status = contact.robot.status.as_ref();
                let offer = |sheet: &Sheet| {
                    let status = status?;
                    let installed = status
                        .game(&sheet.id)
                        .is_some_and(|game| game.fingerprint == sheet.fingerprint);
                    Some(Offer {
                        fingerprint: sheet.fingerprint,
                        installed,
                        trouble: sheet
                            .obstacle(&worker.registry, status)
                            .filter(|_| !installed),
                    })
                };
                RobotView {
                    key: contact.robot.key,
                    address: contact.robot.address.clone(),
                    reach: contact.reach,
                    me: worker.own_id(index),
                    status: contact.robot.status.clone(),
                    changes: contact.robot.changes.clone(),
                    offers: library.iter().filter_map(offer).collect(),
                    recall_pending: status.map_or(0, |status| status.notices)
                        < worker.registry.revision(),
                    rehearsal: if contact.rehearsing {
                        Some(Rehearsal::Running)
                    } else {
                        let tried = contact.rehearsed;
                        let passed = tried.is_some() && tried == status.map(Status::setup);
                        passed.then_some(Rehearsal::Passed)
                    },
                }
            })
            .collect();
        let preparing = worker.models.preparing();
        let stage = match worker.desk.readiness() {
            _ if preparing => Stage::Preparing,
            _ if !worker.models.stored() => Stage::Missing,
            Readiness::Idle => Stage::Stored,
            Readiness::Loading => Stage::Loading,
            Readiness::Ready => Stage::Ready,
            Readiness::Failed(trouble) => Stage::Failed(trouble),
        };
        let hosts_a_turn = |(index, contact): (usize, &Contact)| {
            let playing = |status: &Status| status.playing;
            let playing = contact.robot.status.as_ref().is_some_and(playing);
            worker.is_host(index) && (playing || contact.rehearsing)
        };
        let questions = |level| questions_for_difficulty_count(level) as u8;
        Self {
            robots,
            library,
            pairing: worker.pairing,
            trouble: worker.trouble,
            busy: worker.busy,
            levels: Levels {
                easy: questions(Difficulty::Easy),
                medium: questions(Difficulty::Medium),
                hard: questions(Difficulty::Hard),
            },
            voice: Voice {
                stage,
                received: worker.models.received(),
                size: worker.models.size(),
            },
            awake: preparing || worker.contacts.iter().enumerate().any(hosts_a_turn),
        }
    }
}
