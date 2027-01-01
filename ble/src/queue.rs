/// A first-in, first-out queue of fixed size.
pub struct Queue<T, const N: usize> {
    items: [T; N],
    first: usize,
    len: usize,
}

impl<T: Copy, const N: usize> Queue<T, N> {
    /// `filler` initializes the unused slots.
    pub const fn new(filler: T) -> Self {
        Self { items: [filler; N], first: 0, len: 0 }
    }

    pub fn clear(&mut self) {
        self.len = 0;
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn free(&self) -> usize {
        N - self.len
    }

    /// Drops the item if the queue is full.
    pub fn push(&mut self, item: T) {
        if self.len < N {
            self.items[(self.first + self.len) % N] = item;
            self.len += 1;
        }
    }

    /// As `push`, but the item is the next one to come out.
    pub fn push_front(&mut self, item: T) {
        if self.len < N {
            self.first = (self.first + N - 1) % N;
            self.items[self.first] = item;
            self.len += 1;
        }
    }

    pub fn front(&mut self) -> Option<&mut T> {
        (self.len > 0).then(|| &mut self.items[self.first % N])
    }

    pub fn get(&self, position: usize) -> Option<&T> {
        (position < self.len).then(|| &self.items[(self.first + position) % N])
    }

    pub fn pop(&mut self) -> Option<T> {
        let item = *self.front()?;
        self.first = (self.first + 1) % N;
        self.len -= 1;
        Some(item)
    }
}
