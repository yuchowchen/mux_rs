//! Rewrite of `Request.c` — shared-memory consumer demo.
//!
//! Creates `/dev/shm/shmem-MUX_3`, initializes the two process-shared
//! semaphores (`sem_read` = 0, `sem_write` = 1) and then loops: wait for a
//! batch (`sem_read`), print the sequence number and the local time decoded
//! from the first frame's TwinCAT DC timestamp, then release the writer
//! (`sem_post(sem_write)`).

use std::process::ExitCode;
use std::time::Duration;

use mux3::applog::Logger;
use mux3::dctime;
use mux3::panichook;
use mux3::protocol;
use mux3::shm::{shm_unlink, ShmMap};

fn main() -> ExitCode {
    panichook::install("request", Logger::new());

    // Start from a guaranteed-fresh segment (Request.c: shm_unlink + O_EXCL).
    let _ = shm_unlink(protocol::SHM_NAME);

    let mut shm = match ShmMap::create_exclusive(protocol::SHM_NAME) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("shm_open(): {e}");
            return ExitCode::FAILURE;
        }
    };
    shm.set_sequence(0);
    if let Err(e) = shm.init_semaphores() {
        eprintln!("sem_init: {e}");
        return ExitCode::FAILURE;
    }

    loop {
        if let Err(e) = shm.wait_read() {
            eprintln!("sem_wait(sem_read): {e}");
            std::thread::sleep(Duration::from_millis(100));
            continue;
        }

        let sequence = shm.sequence();
        println!("data sequence is {sequence}");

        // Frame header of the first frame in the batch: DC time at `[8..16]`.
        let dc = protocol::frame_dc(shm.data());
        print!("Current local time and date: {}", dctime::asctime_from_unix_ms(dctime::dc_to_unix_ms(dc)));
        // C printed `dwDataTime % 1000`; DC time is nanoseconds, so this is
        // really the sub-millisecond (i.e. microsecond) part. Kept as-is.
        let reminder = dc % 1000;
        println!(" milliseconds:{reminder}");

        if let Err(e) = shm.post_write() {
            eprintln!("sem_post(sem_write): {e}");
        }
    }
}
