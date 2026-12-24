//! A fixed capacity vector that lives entirely inline (no heap).
//!
//! `new` is a `const fn` so a `Vec` can be placed in a `static`. A trait can
//! not have a `const fn`, so instead of requiring `T: Default` the caller
//! supplies the value used to fill the unused slots.

use core::ops::{Index, IndexMut};

#[derive(Copy, Clone, PartialEq, Eq)]
pub struct Vec<T: Copy, const N: usize> {
    pub data: [T; N],
    pub len: usize,
}

impl<T: Copy, const N: usize> Index<usize> for Vec<T, N> {
    type Output = T;

    fn index(&self, index: usize) -> &Self::Output {
        &self.data[index]
    }
}

impl<T: Copy, const N: usize> IndexMut<usize> for Vec<T, N> {
    fn index_mut(&mut self, index: usize) -> &mut Self::Output {
        &mut self.data[index]
    }
}

impl<T: Copy, const N: usize> Vec<T, N> {
    /// Create an empty vector. `fill` is the value stored in unused slots.
    pub const fn new(fill: T) -> Self {
        Vec::<T, N> {
            data: [fill; N],
            len: 0,
        }
    }

    pub fn capacity(&self) -> usize {
        N
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Append `value`. Panics if the vector is full.
    pub fn push(&mut self, value: T) {
        if self.len < N {
            self.data[self.len] = value;
            self.len += 1;
        } else {
            panic!("push: full vector");
        }
    }

    /// Remove and return the last element. Panics if the vector is empty.
    pub fn pop(&mut self) -> T {
        if self.len > 0 {
            self.len -= 1;
            self.data[self.len]
        } else {
            panic!("pop: empty vector");
        }
    }

    /// Remove and return the first element, shifting the rest down.
    /// Panics if the vector is empty.
    pub fn pop_front(&mut self) -> T {
        if self.len > 0 {
            let value = self.data[0];
            self.data.copy_within(1..self.len, 0);
            self.len -= 1;
            value
        } else {
            panic!("pop_front: empty vector");
        }
    }

    pub fn clear(&mut self) {
        self.len = 0;
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;

    #[test]
    fn push_pop_index() {
        let mut v = Vec::<u8, 4>::new(0);
        assert!(v.is_empty());
        assert_eq!(v.capacity(), 4);
        v.push(7);
        v.push(9);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0], 7);
        v[1] = 10;
        assert_eq!(v.pop(), 10);
        assert_eq!(v.pop(), 7);
        assert!(v.is_empty());
    }

    #[test]
    fn clear_resets_len() {
        let mut v = Vec::<u32, 2>::new(0);
        v.push(1);
        v.clear();
        assert_eq!(v.len(), 0);
    }

    #[test]
    fn const_new_in_static() {
        static V: Vec<u8, 3> = Vec::new(0);
        assert_eq!(V.len(), 0);
    }

    #[test]
    #[should_panic(expected = "push: full vector")]
    fn push_full_panics() {
        let mut v = Vec::<u8, 1>::new(0);
        v.push(1);
        v.push(2);
    }

    #[test]
    #[should_panic(expected = "pop: empty vector")]
    fn pop_empty_panics() {
        let mut v = Vec::<u8, 1>::new(0);
        v.pop();
    }
}
