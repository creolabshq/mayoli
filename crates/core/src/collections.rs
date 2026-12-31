use core::array;
use core::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapacityExceeded;

impl fmt::Display for CapacityExceeded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("fixed list capacity exceeded")
    }
}

impl core::error::Error for CapacityExceeded {}

#[derive(Clone)]
pub struct FixedList<T, const N: usize> {
    items: [Option<T>; N],
    len: usize,
}

impl<T: Copy, const N: usize> Copy for FixedList<T, N> {}

impl<T, const N: usize> Default for FixedList<T, N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T, const N: usize> FixedList<T, N> {
    #[must_use]
    pub fn new() -> Self {
        Self {
            items: array::from_fn(|_| None),
            len: 0,
        }
    }

    pub fn push(&mut self, value: T) -> Result<(), CapacityExceeded> {
        let Some(slot) = self.items.get_mut(self.len) else {
            return Err(CapacityExceeded);
        };
        *slot = Some(value);
        self.len += 1;
        Ok(())
    }

    pub fn pop_front(&mut self) -> Option<T> {
        if self.len == 0 {
            return None;
        }
        let first = self.items.get_mut(0)?.take();
        let last_index = self.len - 1;
        for index in 0..last_index {
            let next = self.items.get_mut(index + 1).and_then(Option::take);
            if let Some(slot) = self.items.get_mut(index) {
                *slot = next;
            }
        }
        self.len = last_index;
        first
    }

    pub fn remove(&mut self, target: &T) -> bool
    where
        T: PartialEq,
    {
        let before = self.len;
        for _ in 0..before {
            let kept = self.pop_front().filter(|value| value != target);
            if kept.is_some_and(|value| self.push(value).is_err()) {
                break;
            }
        }
        self.len < before
    }

    pub fn clear(&mut self) {
        for index in 0..self.len {
            if let Some(slot) = self.items.get_mut(index) {
                *slot = None;
            }
        }
        self.len = 0;
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[must_use]
    pub fn get(&self, index: usize) -> Option<&T> {
        if index >= self.len {
            return None;
        }
        self.items.get(index)?.as_ref()
    }

    pub fn iter(&self) -> FixedListIter<'_, T, N> {
        FixedListIter {
            list: self,
            index: 0,
        }
    }

    #[must_use]
    pub fn contains(&self, target: &T) -> bool
    where
        T: PartialEq,
    {
        self.iter().any(|item| item == target)
    }
}

impl<T: PartialEq, const N: usize> PartialEq for FixedList<T, N> {
    fn eq(&self, other: &Self) -> bool {
        self.len == other.len && self.iter().eq(other.iter())
    }
}

impl<T: Eq, const N: usize> Eq for FixedList<T, N> {}

impl<T: fmt::Debug, const N: usize> fmt::Debug for FixedList<T, N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

pub struct FixedListIter<'a, T, const N: usize> {
    list: &'a FixedList<T, N>,
    index: usize,
}

impl<'a, T, const N: usize> Iterator for FixedListIter<'a, T, N> {
    type Item = &'a T;

    fn next(&mut self) -> Option<Self::Item> {
        let item = self.list.get(self.index)?;
        self.index += 1;
        Some(item)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.list.len.saturating_sub(self.index);
        (remaining, Some(remaining))
    }
}

impl<T, const N: usize> ExactSizeIterator for FixedListIter<'_, T, N> {}

impl<'a, T, const N: usize> IntoIterator for &'a FixedList<T, N> {
    type Item = &'a T;
    type IntoIter = FixedListIter<'a, T, N>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
