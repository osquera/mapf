//! A small hash table, mostly from cell and time to agent
use crate::world::NO;

const EMPTY: u64 = u64::MAX;

pub struct Table {
    slots: Vec<(u64, u32)>,
    len: usize,
    used: Vec<u32>,
}

impl Table {
    pub fn new(size: usize) -> Self {
        Self {
            slots: vec![(EMPTY, NO); size],
            len: 0,
            used: vec![],
        }
    }
    fn home(&self, key: u64) -> usize {
        (key.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> (64 - self.slots.len().trailing_zeros()))
            as usize
    }
    /// Where the key is, or would go
    fn find(&self, key: u64) -> usize {
        let mut i = self.home(key);
        while self.slots[i].0 != key && self.slots[i].0 != EMPTY {
            i = (i + 1) & (self.slots.len() - 1);
        }
        i
    }
    pub fn get(&self, key: u64) -> u32 {
        self.slots[self.find(key)].1
    }
    fn grow(&mut self) {
        if self.len * 2 >= self.slots.len() {
            let size = self.slots.len() * 4;
            let old = std::mem::replace(&mut self.slots, vec![(EMPTY, NO); size]);
            for slot in old.into_iter().filter(|slot| slot.0 != EMPTY) {
                let i = self.find(slot.0);
                self.slots[i] = slot;
            }
            self.used.clear();
            self.used
                .extend((0..size as u32).filter(|&i| self.slots[i as usize].0 != EMPTY));
        }
    }
    pub fn insert(&mut self, key: u64, value: u32) {
        self.grow();
        let i = self.find(key);
        self.len += (self.slots[i].0 == EMPTY) as usize;
        self.slots[i] = (key, value);
    }
    /// For use as a set that is only cleared as a whole
    pub fn insert_new(&mut self, key: u64) -> bool {
        self.grow();
        let i = self.find(key);
        if self.slots[i].0 == key {
            return false;
        }
        self.slots[i] = (key, 0);
        self.used.push(i as u32);
        self.len += 1;
        true
    }
    /// Add one to a number. Like `insert_new`, only for tables that are cleared as a whole.
    pub fn count(&mut self, key: u64) {
        if self.insert_new(key) {
            let i = self.find(key);
            self.slots[i].1 = 1;
        } else {
            let i = self.find(key);
            self.slots[i].1 += 1;
        }
    }
    pub fn clear(&mut self) {
        for i in self.used.drain(..) {
            self.slots[i as usize] = (EMPTY, NO);
        }
        self.len = 0;
    }
    pub fn remove(&mut self, key: u64) {
        let mask = self.slots.len() - 1;
        let mut hole = self.find(key);
        if self.slots[hole].0 == EMPTY {
            return;
        }
        self.len -= 1;
        let mut i = hole;
        loop {
            i = (i + 1) & mask;
            if self.slots[i].0 == EMPTY {
                break;
            }
            // Move it back unless it would end up before its home
            let home = self.home(self.slots[i].0);
            if (i.wrapping_sub(home) & mask) >= (i.wrapping_sub(hole) & mask) {
                self.slots[hole] = self.slots[i];
                hole = i;
            }
        }
        self.slots[hole] = (EMPTY, NO);
    }
}
