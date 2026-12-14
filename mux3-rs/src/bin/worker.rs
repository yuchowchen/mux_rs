//! Rewrite of `Work.c` — shared-memory processor demo.
//!
//! Attaches to `/dev/shm/shmem-MUX_3` (waiting until it exists), then loops:
//! wait for write access (`sem_write`), double the first `MAX` (= 500) payload
//! bytes, bump the sequence number and release the reader (`sem_read`).
//! Stops once the sequence reaches 10 ("for test reason, in reality this part
//! will run forever" — Work.c).

use std::process::ExitCode;
use std::time::Duration;

use mux3::applog::Logger;
use mux3::panichook;
use mux3::protocol::{self, MAX};
use mux3::shm::ShmMap;

fn main() -> ExitCode {
    panichook::install("worker", Logger::new());

    // Work.c busy-looped on shm_open until the segment appeared; we poll
    // every 100 ms instead.
    let mut shm = match ShmMap::open_existing(protocol::SHM_NAME, Duration::from_millis(100)) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("shm_open(): {e}");
            return ExitCode::FAILURE;
        }
    };

    loop {
        if let Err(e) = shm.wait_write() {
            eprintln!("sem_wait(sem_write): {e}");
            return ExitCode::FAILURE;
        }

        let sequence = shm.sequence();
        println!("chen update data at {sequence} cycle");

        // C: data->data[i] = data->data[i] * 2 for i in 0..MAX (signed-char
        // overflow in C; wrapping u8 arithmetic is the safe equivalent).
        for byte in shm.data().iter_mut().take(MAX) {
            *byte = byte.wrapping_mul(2);
        }

        let new_sequence = sequence.wrapping_add(1);
        shm.set_sequence(new_sequence);

        if let Err(e) = shm.post_read() {
            eprintln!("sem_post(sem_read): {e}");
            return ExitCode::FAILURE;
        }

        if new_sequence > 9 {
            break; // C: while (data->sequence <= 9)
        }
    }

    ExitCode::SUCCESS
}
