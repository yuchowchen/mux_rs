use libc::{sem_t, sem_init, sem_wait, sem_post, sem_destroy};
use std::mem;

pub const MAX: usize = 500; // 500*6ms = 3 seconds
pub const FRAME_LENGTH: usize = 60200;
pub const DATA_LENGTH: usize = 30100000; // 500*60200

pub const SHM_NAME: &str = "/shmem-MUX_3";
pub const SERVER_PORT: u16 = 31000; // mux3
pub const PORT_NORMAL: u16 = 3001;
pub const PORT_RESEND: u16 = 3002;


#[repr(C)]
pub struct SharedData {
    pub sem_read: sem_t,
    pub sem_write: sem_t,
    pub sequence: u64,
    pub data: [u8; DATA_LENGTH],
}


impl SharedData {
    pub unsafe fn init(&mut self) {
        // sem_t must be aligned, so we use repr(C) and direct pointer access
        sem_init(&mut self.sem_read as *mut _, 1, 0);
        sem_init(&mut self.sem_write as *mut _, 1, 1);
        std::ptr::write_volatile(&mut self.sequence, 0);
    }

    pub unsafe fn wait_read(&mut self) {
        sem_wait(&mut self.sem_read as *mut _);
    }

    pub unsafe fn post_read(&mut self) {
        sem_post(&mut self.sem_read as *mut _);
    }

    pub unsafe fn wait_write(&mut self) {
        sem_wait(&mut self.sem_write as *mut _);
    }

    pub unsafe fn post_write(&mut self) {
        sem_post(&mut self.sem_write as *mut _);
    }

    pub unsafe fn destroy(&mut self) {
        sem_destroy(&mut self.sem_read as *mut _);
        sem_destroy(&mut self.sem_write as *mut _);
    }

    pub unsafe fn get_sequence(&self) -> u64 {
        std::ptr::read_volatile(&self.sequence)
    }

    pub unsafe fn set_sequence(&mut self, val: u64) {
        std::ptr::write_volatile(&mut self.sequence, val);
    }
}

pub fn shared_data_size() -> usize {
    mem::size_of::<SharedData>()
}
