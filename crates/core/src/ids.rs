use core::num::NonZeroU64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ActionId(NonZeroU64);

impl ActionId {
    #[must_use]
    pub const fn new(value: NonZeroU64) -> Self {
        Self(value)
    }

    #[must_use]
    pub const fn get(self) -> u64 {
        self.0.get()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ListenId(NonZeroU64);

impl ListenId {
    #[must_use]
    pub const fn new(value: NonZeroU64) -> Self {
        Self(value)
    }

    #[must_use]
    pub const fn get(self) -> u64 {
        self.0.get()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ReplyId(pub u16);

impl ReplyId {
    #[must_use]
    pub const fn raw(self) -> u16 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct QuestionId(pub u16);

impl QuestionId {
    #[must_use]
    pub const fn raw(self) -> u16 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActionIdGenerator {
    next: NonZeroU64,
}

impl ActionIdGenerator {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            next: NonZeroU64::MIN,
        }
    }

    #[must_use]
    pub fn allocate(&mut self) -> ActionId {
        let current = self.next;
        self.next = current.checked_add(1).unwrap_or(NonZeroU64::MIN);
        ActionId(current)
    }
}

impl Default for ActionIdGenerator {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListenIdGenerator {
    next: NonZeroU64,
}

impl ListenIdGenerator {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            next: NonZeroU64::MIN,
        }
    }

    #[must_use]
    pub fn allocate(&mut self) -> ListenId {
        let current = self.next;
        self.next = current.checked_add(1).unwrap_or(NonZeroU64::MIN);
        ListenId(current)
    }
}

impl Default for ListenIdGenerator {
    fn default() -> Self {
        Self::new()
    }
}
