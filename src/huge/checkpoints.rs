//! Delta-encoded bracket stacks stored at each checkpoint.

use crate::scanner;

/// Every this many checkpoints one stores its whole stack; the others store
/// only what differs from it.
pub(super) const KEY_EVERY: usize = 16;

/// Bracket stacks at every checkpoint, delta-encoded against the nearest
/// earlier key checkpoint: a deep stack that barely changes costs its
/// depth once per `KEY_EVERY` checkpoints instead of at each of them.
#[derive(Default)]
pub(crate) struct Checkpoints {
    keys: Vec<Vec<scanner::Open>>,
    /// Per checkpoint: `key[skip..skip + shared]` (the depth cap drops the
    /// bottom of a stack), then its own entries.
    deltas: Vec<(u16, u16, Box<[scanner::Open]>)>,
}

impl Checkpoints {
    pub(crate) fn len(&self) -> usize {
        self.deltas.len()
    }

    pub(crate) fn push(&mut self, stack: Vec<scanner::Open>) {
        let i = self.deltas.len();
        if i.is_multiple_of(KEY_EVERY) {
            self.deltas.push((0, stack.len() as u16, Box::default()));
            self.keys.push(stack);
            return;
        }
        let key = &self.keys[i / KEY_EVERY];
        let skip = stack.first().and_then(|f| key.iter().position(|o| o == f)).unwrap_or(key.len());
        let shared = key[skip..].iter().zip(&stack).take_while(|(a, b)| a == b).count();
        self.deltas.push((skip as u16, shared as u16, stack[shared..].into()));
    }

    /// The stack open at the start of checkpoint `i`.
    pub(crate) fn get(&self, i: usize) -> Vec<scanner::Open> {
        let Some(&(skip, shared, ref own)) = self.deltas.get(i) else { return Vec::new() };
        let (skip, shared) = (skip as usize, shared as usize);
        let key = &self.keys[i / KEY_EVERY];
        let mut v = Vec::with_capacity(shared + own.len());
        v.extend_from_slice(&key[skip..skip + shared]);
        v.extend_from_slice(own);
        v
    }

    pub(crate) fn truncate(&mut self, n: usize) {
        self.deltas.truncate(n);
        self.keys.truncate(n.div_ceil(KEY_EVERY));
    }

    /// Heap bytes held by the stacks.
    #[cfg(test)]
    pub(crate) fn bytes(&self) -> usize {
        let open = std::mem::size_of::<scanner::Open>();
        self.keys.iter().map(|k| k.capacity() * open).sum::<usize>()
            + self.deltas.iter().map(|(_, _, d)| d.len() * open + std::mem::size_of::<(u16, u16, Box<[scanner::Open]>)>()).sum::<usize>()
    }

    #[cfg(test)]
    pub(crate) fn iter(&self) -> impl Iterator<Item = Vec<scanner::Open>> + '_ {
        (0..self.len()).map(|i| self.get(i))
    }
}
