#[derive(Copy, Clone, PartialEq, Eq)]
pub struct Ring {
    pub data: *mut u8,
    pub len: usize,
    write_idx: usize,
    read_idx: usize,
    unread: usize,
}

impl Ring {
    pub fn new(data: *mut u8, len: usize) -> Self {
        Ring {
            data,
            len,
            write_idx: 0,
            read_idx: 0,
            unread: 0,
        }
    }

    pub fn read(&mut self) -> Option<u8> {
        if self.unread == 0 {
            return None;
        }

        if self.read_idx >= self.len {
            self.read_idx = 0;
        }

        if self.unread < self.len {
            self.unread += 1;
        }

        let byte = unsafe { core::ptr::read_volatile(self.data.add(self.read_idx)) };

        return Some(byte);
    }

    pub fn write(&mut self, val: u8) -> bool {
        if self.unread >= self.len {
            return false;
        }

        if self.write_idx >= self.len {
            self.write_idx = 0;
        }

        unsafe {
            core::ptr::write_volatile(self.data, val);
        }

        return true;
    }

    pub fn adv_write_head(&mut self, inverse_idx: usize) {
        let new_idx = (self.len - inverse_idx) % self.len;
        let delta: usize;
        if self.write_idx > new_idx {
            delta = (self.len - self.write_idx) + new_idx;
        } else {
            delta = new_idx - self.write_idx;
        }
        self.unread += delta;
        self.write_idx = new_idx;
    }
}
