use crate::{CriticalIncident, FixedList, StepNotice};

pub const MAX_CONTROLLERS: usize = 4;
pub const CODE_LIFETIME_MS: u64 = 120_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceId(pub u16);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CodeId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reauthenticated(pub DeviceId);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    Lan,
    Tailscale,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoiceLink {
    pub host: DeviceId,
    pub route: Route,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessEvent {
    PairingGesture(CodeId),
    PairController {
        device: DeviceId,
        code: CodeId,
        approved_by: Option<Reauthenticated>,
    },
    Configure {
        by: Reauthenticated,
        change: Configuration,
    },
    HostConfirmed {
        host: DeviceId,
        invitation: CodeId,
    },
    RevokeVoiceLocally,
    ConfirmedLocalReset,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Configuration {
    SelectHost(DeviceId),
    InviteHost { host: DeviceId, invitation: CodeId },
    Authorize { link: VoiceLink, revision: u64 },
    Revoke(VoiceLink),
    RemoveController(DeviceId),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Purpose {
    Controller,
    Host(DeviceId),
}

#[derive(Default)]
struct Challenge {
    last_code: u32,
    issued_ms: u64,
    pending: Option<Purpose>,
}

impl Challenge {
    fn issue(&mut self, code: CodeId, purpose: Purpose, now_ms: u64) -> Result<(), StepNotice> {
        if code.0 <= self.last_code || code.0 == u32::MAX {
            return Err(StepNotice::AccessDenied);
        }
        self.last_code = code.0;
        self.issued_ms = now_ms;
        self.pending = Some(purpose);
        Ok(())
    }

    fn redeem(&mut self, code: CodeId, purpose: Purpose, now_ms: u64) -> Result<(), StepNotice> {
        if self.pending != Some(purpose)
            || code.0 != self.last_code
            || now_ms.saturating_sub(self.issued_ms) >= CODE_LIFETIME_MS
        {
            return Err(StepNotice::AccessDenied);
        }
        self.pending = None;
        Ok(())
    }
}

#[derive(Default)]
pub struct Access {
    pub(crate) incident: Option<CriticalIncident>,
    revision: u64,
    controllers: FixedList<DeviceId, MAX_CONTROLLERS>,
    challenge: Challenge,
    host: Option<DeviceId>,
    lan: bool,
    tailscale: bool,
}

impl Access {
    #[must_use]
    pub fn controllers(&self) -> &FixedList<DeviceId, MAX_CONTROLLERS> {
        &self.controllers
    }

    #[must_use]
    pub fn can_configure(&self, by: Reauthenticated) -> bool {
        self.controllers.contains(&by.0)
    }

    #[must_use]
    pub fn host(&self) -> Option<DeviceId> {
        self.host
    }

    #[must_use]
    pub fn allows(&self, link: VoiceLink) -> bool {
        self.host == Some(link.host)
            && match link.route {
                Route::Lan => self.lan,
                Route::Tailscale => self.tailscale,
            }
    }

    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub(crate) fn revoke_voice(&mut self) {
        self.revision = self.revision.saturating_add(1);
        self.lan = false;
        self.tailscale = false;
        self.challenge
            .pending
            .take_if(|purpose| matches!(purpose, Purpose::Host(_)));
    }

    fn select_host(&mut self, host: DeviceId) {
        if self.host != Some(host) {
            self.revoke_voice();
            self.host = Some(host);
        }
    }

    fn set_grant(&mut self, link: VoiceLink, allowed: bool) -> Result<(), StepNotice> {
        if self.host != Some(link.host) {
            return Err(StepNotice::AccessDenied);
        }
        if !allowed {
            self.revision = self.revision.saturating_add(1);
        }
        match link.route {
            Route::Lan => self.lan = allowed,
            Route::Tailscale => self.tailscale = allowed,
        }
        Ok(())
    }

    fn remove_controller(&mut self, device: DeviceId) -> Result<(), StepNotice> {
        if !self.controllers.contains(&device) || self.controllers.len() == 1 {
            return Err(StepNotice::AccessDenied);
        }
        let mut kept = FixedList::new();
        for &other in self.controllers.iter().filter(|other| **other != device) {
            kept.push(other).map_err(|_| StepNotice::AccessDenied)?;
        }
        self.controllers = kept;
        if self.host == Some(device) {
            self.revoke_voice();
            self.host = None;
        }
        Ok(())
    }

    fn configure(&mut self, change: Configuration, now_ms: u64) -> Result<(), StepNotice> {
        match change {
            Configuration::InviteHost { host, invitation } => {
                self.challenge
                    .issue(invitation, Purpose::Host(host), now_ms)
            }
            Configuration::SelectHost(host) => {
                if !self.controllers.contains(&host) {
                    return Err(StepNotice::AccessDenied);
                }
                self.select_host(host);
                Ok(())
            }
            Configuration::Authorize { link, revision } => {
                if self.incident.is_some()
                    || revision != self.revision
                    || revision == u64::MAX
                    || self.allows(link)
                {
                    return Err(StepNotice::AccessDenied);
                }
                self.set_grant(link, true)
            }
            Configuration::Revoke(link) => self.set_grant(link, false),
            Configuration::RemoveController(device) => self.remove_controller(device),
        }
    }

    pub(crate) fn apply(&mut self, event: AccessEvent, now_ms: u64) -> Result<(), StepNotice> {
        match event {
            AccessEvent::PairingGesture(code) => {
                self.challenge.issue(code, Purpose::Controller, now_ms)?;
            }
            AccessEvent::PairController {
                device,
                code,
                approved_by,
            } => {
                let approved = approved_by.is_some_and(|by| self.can_configure(by));
                if self.controllers.contains(&device) || (!self.controllers.is_empty() && !approved)
                {
                    return Err(StepNotice::AccessDenied);
                }
                self.challenge.redeem(code, Purpose::Controller, now_ms)?;
                self.controllers
                    .push(device)
                    .map_err(|_| StepNotice::ControllerLimitReached)?;
            }
            AccessEvent::Configure { by, change } => {
                if !self.can_configure(by) {
                    return Err(StepNotice::AccessDenied);
                }
                self.configure(change, now_ms)?;
            }
            AccessEvent::HostConfirmed { host, invitation } => {
                self.challenge
                    .redeem(invitation, Purpose::Host(host), now_ms)?;
                self.select_host(host);
            }
            AccessEvent::RevokeVoiceLocally => self.revoke_voice(),
            AccessEvent::ConfirmedLocalReset => {
                self.revoke_voice();
                self.challenge.pending = None;
                self.controllers.clear();
                self.host = None;
            }
        }
        Ok(())
    }
}
