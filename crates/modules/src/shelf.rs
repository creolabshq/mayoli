use alloc::{borrow::Cow, string::String, vec::Vec};
use core::mem;
use mayoli_core::{
    Access, Action, DrawStrategy, Event, QuizConfig, Reauthenticated, StepOutput,
    TargetCapabilities,
};

use crate::{Error, Limits, Package, Registry, Slot};

pub struct Shelf<'a> {
    current: Slot<'a>,
    others: Vec<Slot<'a>>,
    next: Option<String>,
    target: TargetCapabilities,
    draw: DrawStrategy,
    limits: Limits,
    registry: Registry,
}

impl<'a> Shelf<'a> {
    pub fn new(
        id: &str,
        target: TargetCapabilities,
        draw: DrawStrategy,
        limits: Limits,
        registry: Registry,
    ) -> Result<Self, Error> {
        Ok(Self {
            current: Slot::new(id, target, draw, limits, registry.clone())?,
            others: Vec::new(),
            next: None,
            target,
            draw,
            limits,
            registry,
        })
    }

    pub fn current(&self) -> &Slot<'a> {
        &self.current
    }

    pub fn current_mut(&mut self) -> &mut Slot<'a> {
        &mut self.current
    }

    pub fn access(&self) -> &Access {
        self.current.access()
    }

    pub fn slots(&self) -> impl Iterator<Item = &Slot<'a>> {
        core::iter::once(&self.current).chain(&self.others)
    }

    pub fn slot(&self, id: &str) -> Option<&Slot<'a>> {
        self.slots().find(|slot| slot.id() == id)
    }

    pub fn next(&self) -> &str {
        self.next.as_deref().unwrap_or(self.current.id())
    }

    pub fn is_playing(&self) -> bool {
        !self.current.is_idle()
    }

    fn slot_mut(&mut self, id: &str) -> Option<&mut Slot<'a>> {
        core::iter::once(&mut self.current)
            .chain(&mut self.others)
            .find(|slot| slot.id() == id)
    }

    fn blank<'b>(&self, id: &str) -> Result<Slot<'b>, Error> {
        Slot::new(
            id,
            self.target,
            self.draw,
            self.limits,
            self.registry.clone(),
        )
    }

    pub fn bind(&mut self, id: &str, author: [u8; 32]) -> Result<(), Error> {
        if self.slot(id).is_none() {
            let slot = self.blank(id)?;
            self.others.push(slot);
        }
        self.slot_mut(id).ok_or(Error::Identity)?.bind(author)
    }

    pub fn restore(&mut self, bytes: impl Into<Cow<'a, [u8]>>) -> Result<(), Error> {
        let mut slot = Slot::restore(
            bytes,
            self.target,
            self.draw,
            self.limits,
            self.registry.clone(),
        )?;
        match self.slot_mut(slot.id()) {
            Some(place) => {
                if place.author().is_some() && place.author() != slot.author() {
                    return Err(Error::Author);
                }
                if !slot.adopt(place) {
                    return Err(Error::Shutdown);
                }
                *place = slot;
            }
            None => self.others.push(slot),
        }
        Ok(())
    }

    pub fn configure(&mut self, id: &str, settings: QuizConfig) -> Result<(), Error> {
        let slot = self.slot_mut(id).filter(|slot| slot.settings().is_some());
        slot.ok_or(Error::Identity)?.configure(settings);
        Ok(())
    }

    pub fn choose(&mut self, id: &str) -> Result<(), Error> {
        self.slot(id)
            .and_then(Slot::active)
            .ok_or(Error::Identity)?;
        self.next = Some(id.into());
        self.turn();
        Ok(())
    }

    fn turn(&mut self) {
        let Some(next) = &self.next else { return };
        if self.current.id() != next {
            let Some(slot) = self.others.iter_mut().find(|slot| slot.id() == next) else {
                return;
            };
            if !slot.adopt(&mut self.current) {
                return;
            }
            mem::swap(slot, &mut self.current);
        }
        self.next = None;
    }

    pub fn handle(&mut self, event: Event) -> Option<StepOutput> {
        if matches!(event, Event::Ready | Event::WakeGesture) {
            self.turn();
        }
        self.current.handle(event)
    }

    pub fn prepare<'b>(&self, bytes: impl Into<Cow<'b, [u8]>>) -> Result<Package<'b>, Error> {
        let bytes = bytes.into();
        if bytes.len() > self.limits.file {
            return Err(Error::Resources);
        }
        let id = Package::open(Cow::Borrowed(&bytes), self.limits.fuel > 0)?
            .manifest()
            .id
            .clone();
        let occupied: usize = self
            .slots()
            .filter(|slot| slot.id() != id)
            .filter_map(|slot| slot.active())
            .map(|package| package.bytes().len())
            .sum();
        if bytes.len() > self.limits.storage.saturating_sub(occupied) {
            return Err(Error::Space);
        }
        match self.slot(&id) {
            Some(slot) => slot.prepare(bytes),
            None => self.blank(&id)?.prepare(bytes),
        }
    }

    pub fn install(
        &mut self,
        by: Reauthenticated,
        bytes: impl Into<Cow<'a, [u8]>>,
        mut perform: impl FnMut(&Package<'_>, Action) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let bytes = bytes.into();
        if !self.access().can_configure(by) {
            return Err(Error::AccessDenied);
        }
        let id = self.prepare(bytes.as_ref())?.manifest().id.clone();
        if !self.current.can_launch() {
            return Err(Error::Launch);
        }
        if self.current.id() == id {
            return self.current.install(by, bytes, perform);
        }
        self.current.stop(&mut perform)?;
        let mut slot = match self.others.iter().position(|slot| slot.id() == id) {
            Some(index) => self.others.swap_remove(index),
            None => self.blank(&id)?,
        };
        let installed = if slot.adopt(&mut self.current) {
            slot.install(by, bytes, perform)
        } else {
            Err(Error::Shutdown)
        };
        let deserted = self.current.active().is_none() && slot.active().is_some();
        if deserted || !(slot.access().controllers().is_empty() || self.current.adopt(&mut slot)) {
            mem::swap(&mut slot, &mut self.current);
            if !deserted {
                self.next = Some(slot.id().into());
            }
        }
        if slot.author().is_some() {
            self.others.push(slot);
        }
        installed
    }

    pub fn remove(
        &mut self,
        by: Reauthenticated,
        id: &str,
        perform: impl FnMut(&Package<'_>, Action) -> Result<(), Error>,
    ) -> Result<(), Error> {
        if !self.access().can_configure(by) {
            return Err(Error::AccessDenied);
        }
        self.slot(id)
            .and_then(Slot::active)
            .ok_or(Error::Identity)?;
        if self.current.id() == id {
            self.current.remove(by, perform)?;
            let next = self.others.iter().find(|slot| slot.active().is_some());
            self.next = self.next.take().or(next.map(|slot| slot.id().into()));
            self.turn();
        } else {
            self.others
                .iter_mut()
                .filter(|slot| slot.id() == id)
                .for_each(Slot::clear);
            self.next.take_if(|next| next == id);
        }
        Ok(())
    }

    pub fn enforce(
        &mut self,
        registry: &Registry,
        perform: impl FnMut(&Package<'_>, Action) -> Result<(), Error>,
    ) -> Result<(), Error> {
        for slot in &mut self.others {
            slot.enforce(registry, |_, _| Ok(()))?;
        }
        self.current.enforce(registry, perform)?;
        if registry.revision() > self.registry.revision() {
            self.registry = registry.clone();
        }
        Ok(())
    }
}
