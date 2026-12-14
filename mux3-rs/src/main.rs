//! MUX3 server — Rust rewrite of `2023_0716_server_42_14_mux_3.c`.
//!
//! Behaviour (kept faithful to the C version):
//! * Binds UDP `0.0.0.0:31000` with a 1 MB receive buffer.
//! * Accepts 60 200-byte frames. Frames arriving from source port 3001 are
//!   live mux data; frames from port 3002 are retransmissions (logged only).
//! * Tracks the expected frame number. On a gap it answers the sender with a
//!   16-byte retransmit request `[wanted u64, received u64]`, and repeats a
//!   previous request when two losses happen within 10 frame numbers.
//! * Compares the TwinCAT DC timestamp (ns since 2000-01-01, at frame offset
//!   8) against local time every 5000 frames and maintains an adjustment `dT`
//!   that is subtracted from every frame before it is buffered.
//! * Buffers 500 frames (~30 MB = 3 s) and publishes each full batch through
//!   the `/shmem-MUX_3` shared-memory segment guarded by two process-shared
//!   semaphores (`sem_read`/`sem_write`), incrementing `sequence`.
//! * Writes the same diagnostic logs as the C version into `MUX3_LOG_DIR`
//!   (default `/home/super`), rotating `mux3.log` past 100 MB.
//!
//! Differences from the C version (improvements, semantics preserved):
//! * The batch hand-off keeps at most one finished batch; a newer batch
//!   supersedes an older unpublished one, exactly as the C `bData_ready` flag
//!   did — but the writer is woken immediately instead of polling every
//!   500 ms, and batches cannot be torn. Buffers are recycled, so nothing is
//!   allocated per batch and a stalled or dead consumer cannot make the
//!   process grow without bound.
//! * `sem_wait` retries on `EINTR`; failures of the semaphore calls are
//!   reported instead of silently ignored, but do not stop the server.
//! * Unopenable log files no longer crash the process (C dereferenced a NULL
//!   `FILE *`).
//! * The DC-deviation rings for received vs. SHM-written timestamps use
//!   separate indices; the C code advanced two rings through one shared index.
//! * stdout diagnostics are collected per frame and written with a single
//!   `write(2)`; a failing stdout no longer terminates the server.

use std::fmt::Write as _;
use std::io::{self, Write};
use std::net::{SocketAddr, UdpSocket};
use std::os::unix::io::AsRawFd;
use std::process::ExitCode;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use mux3::applog::{self, Logger};
use mux3::dctime;
use mux3::panichook;
use mux3::protocol::{self, FRAME_LENGTH};
use mux3::shm::ShmMap;

/// UDP port the server listens on (C: `SERVER_PORT = 31000`).
const DEFAULT_PORT: u16 = 31000;
/// Source port of live mux data frames (C: `portnum == 3001`).
const DATA_PORT: u16 = 3001;
/// Source port of retransmitted frames (C: `portnum == 3002`).
const RESEND_PORT: u16 = 3002;
/// Receive scratch buffer, as in the C version.
const RECV_BUF_SIZE: usize = 600_000;
/// `SO_RCVBUF`, as in the C version.
const SOCKET_RCVBUF: usize = 1024 * 1024;
/// `mux3.log` rotation threshold: 100 MB (C: `size > 100000000`).
const LOG_ROTATION_LIMIT: u64 = 100_000_000;
/// Pause after a failed `recvfrom`, so that a persistent socket error can
/// never turn the receive loop into a busy loop.
const RECV_ERROR_PAUSE: Duration = Duration::from_millis(10);

const VERSION: &str = concat!(
    "V-rust-mux3-",
    env!("CARGO_PKG_VERSION"),
    " (rewrite of 2023_0716_server_42_14_mux_3.c)"
);

/// Append a stdout diagnostic line to the per-frame buffer `out` (written
/// once per frame by the receive loop; writing to a `String` cannot fail).
macro_rules! say {
    ($out:expr, $($arg:tt)*) => {{
        let _ = writeln!($out, $($arg)*);
    }};
}

/// `setsockopt(SOL_SOCKET, SO_RCVBUF)` — the C server sized the UDP receive
/// buffer to 1 MB; std has no wrapper for this, so call libc directly.
fn set_socket_rcvbuf(sock: &UdpSocket, bytes: usize) -> io::Result<()> {
    let value = bytes as libc::c_int;
    // SAFETY: fd belongs to a live socket, value/len match SO_RCVBUF.
    let rc = unsafe {
        libc::setsockopt(
            sock.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_RCVBUF,
            &value as *const libc::c_int as *const libc::c_void,
            std::mem::size_of::<libc::c_int>() as libc::socklen_t,
        )
    };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn main() -> ExitCode {
    let log = Logger::new();
    panichook::install("mux3", log.clone());

    let port = match std::env::args().nth(1).map(|a| a.parse::<u16>()) {
        None => DEFAULT_PORT,
        Some(Ok(p)) => p,
        Some(Err(_)) => {
            eprintln!(
                "usage: mux3 [PORT]   (default {DEFAULT_PORT}; logs go to $MUX3_LOG_DIR, default /home/super)"
            );
            return ExitCode::from(2);
        }
    };

    // C: `fprintf(fdmux, "Current time is %s\n", asctime(...))` — asctime()
    // already ends in '\n', so the C log has a blank line here.
    log.append(applog::MUX_LOG, &format!("mux_3.log receive start SW Version: {VERSION}...\n"));
    log.append(applog::MUX_LOG, &format!("Current time is {}\n", dctime::asctime_now()));

    let sock = match UdpSocket::bind(("0.0.0.0", port)) {
        Ok(s) => s,
        Err(e) => {
            println!("MUX3 could not bind socket ({e})");
            return ExitCode::FAILURE;
        }
    };
    match set_socket_rcvbuf(&sock, SOCKET_RCVBUF) {
        Ok(()) => println!("MUX3 setsockopt OK!"),
        Err(_) => println!("MUX3 setsockopt failure"),
    }

    // Shared memory: retry-loop open of /dev/shm/shmem-MUX_3 (500 ms between
    // attempts, as in the C version). Note that — exactly like the C server —
    // the semaphores are *not* initialized here; the consumer (`request`)
    // creates and initializes the segment.
    let shm = match ShmMap::open_or_create(protocol::SHM_NAME, Duration::from_millis(500)) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("MUX3 shm_open(): {e}");
            return ExitCode::FAILURE;
        }
    };
    shm.set_sequence(0);

    let mailbox = Arc::new(BatchMailbox::new(protocol::DATA_LENGTH));
    let writer = {
        let mailbox = Arc::clone(&mailbox);
        let writer_log = log.clone();
        thread::Builder::new()
            .name("shm-writer".to_string())
            .spawn(move || writer_loop(&mailbox, &writer_log, shm))
            .expect("failed to spawn SHM writer thread")
    };

    let code = receive_loop(&sock, &log, &mailbox, &writer);
    mailbox.close();
    let _ = writer.join();
    code
}

/// Bounded hand-off of finished batches from the receive loop to the SHM
/// writer thread (replaces the C `bData_ready` flag + `ptr_write` copy).
///
/// * At most one finished batch waits to be published; a newer batch
///   supersedes an older unpublished one, as the C flag did, so the consumer
///   always gets the freshest data and the process stays bounded in memory
///   when the consumer stalls or dies.
/// * Buffers are recycled: the receive loop gets back the buffer the writer
///   has just emptied, so nothing is allocated or zeroed once running.
struct BatchMailbox {
    buf_len: usize,
    state: Mutex<MailboxState>,
    ready: Condvar,
}

#[derive(Default)]
struct MailboxState {
    /// Finished batch waiting for the writer thread (at most one).
    pending: Option<Vec<u8>>,
    /// Emptied buffer ready to be refilled (at most one is kept).
    free: Option<Vec<u8>>,
    /// Set once the receive loop has ended: no further batches will arrive.
    closed: bool,
}

impl BatchMailbox {
    fn new(buf_len: usize) -> Self {
        BatchMailbox {
            buf_len,
            state: Mutex::new(MailboxState::default()),
            ready: Condvar::new(),
        }
    }

    /// The state holds only byte buffers, so a panicking thread cannot leave
    /// it inconsistent — poisoning is ignored.
    fn lock(&self) -> MutexGuard<'_, MailboxState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Receive side: hand over a finished batch and get an empty buffer to
    /// fill next. Returns `true` if an older, still unpublished batch was
    /// superseded by this one.
    fn exchange(&self, full: Vec<u8>) -> (Vec<u8>, bool) {
        let (next, superseded) = {
            let mut st = self.lock();
            let stale = st.pending.replace(full);
            let superseded = stale.is_some(); // an older batch was still waiting
            // The superseded buffer (if any) is handed straight back;
            // otherwise reuse what the writer returned last.
            (stale.or_else(|| st.free.take()), superseded)
        };
        self.ready.notify_one();
        // No spare buffer (the writer holds one, one is pending): grow by
        // one. At most three buffers exist at any time.
        (next.unwrap_or_else(|| vec![0u8; self.buf_len]), superseded)
    }

    /// Writer side: wait for the next finished batch. Returns `None` once the
    /// receive loop has ended and nothing is pending.
    fn take(&self) -> Option<Vec<u8>> {
        let mut st = self.lock();
        while st.pending.is_none() && !st.closed {
            st = self.ready.wait(st).unwrap_or_else(PoisonError::into_inner);
        }
        st.pending.take()
    }

    /// Writer side: return the emptied buffer for reuse.
    fn release(&self, buf: Vec<u8>) {
        let mut st = self.lock();
        if st.free.is_none() {
            st.free = Some(buf);
        } // else: a spare is already waiting; `buf` is dropped
    }

    /// Called when the receive loop ends.
    fn close(&self) {
        self.lock().closed = true;
        self.ready.notify_all();
    }
}

/// Rewrite of `thr_func`: publishes finished batches into shared memory,
/// logs every cycle and rotates `mux3.log`. The C thread polled a flag every
/// 500 ms; the mailbox wakes it the moment a batch is ready.
fn writer_loop(mailbox: &BatchMailbox, log: &Logger, mut shm: ShmMap) {
    log.append(applog::MUX3_LOG, "mux3.log record start...\n");

    let mut shm_cycles: i32 = 0; // `SHM_j`: verbose dump for the first 11 cycles
    while let Some(batch) = mailbox.take() {
        // Wait until readers are done with the previous batch. The C version
        // ignored failures here (e.g. before `request` initialized the
        // semaphores); so do we, but loudly.
        if let Err(e) = shm.wait_write() {
            eprintln!("mux3: sem_wait(sem_write) failed: {e} (continuing)");
        }

        shm.data().copy_from_slice(&batch);
        shm.set_sequence(shm.sequence().wrapping_add(1));
        mailbox.release(batch);

        if let Err(e) = shm.post_read() {
            eprintln!("mux3: sem_post(sem_read) failed: {e} (continuing)");
        }

        // C: `fprintf("%lu    ")` + `fprintf("Current time is %s\n", asctime())`.
        log.append(
            applog::MUX3_LOG,
            &format!("{}    Current time is {}\n", shm.sequence(), dctime::asctime_now()),
        );

        // 20200404 print dc time in SHM: dump the DC timestamp of every frame
        // in the freshly published batch (cycles 0..=10).
        if shm_cycles <= 10 {
            let mut text = format!("SHM_j is:{shm_cycles} \n");
            let data = shm.data();
            for frame in data.chunks_exact(FRAME_LENGTH) {
                let dc = protocol::frame_dc(frame);
                let _ = writeln!(text, "SHM DCtime is:{dc} nanoseconds");
            }
            log.append(applog::MUX3_LOG, &text);
            shm_cycles += 1;
        }

        log.rotate_if_over(applog::MUX3_LOG, LOG_ROTATION_LIMIT);
    }
}

/// All mutable state of the receive path, with the original C names noted.
struct ReceiverState {
    /// `packnum`: next frame number expected from the mux.
    expected_packnum: u64,
    /// `firstPack`: no data frame seen yet.
    first_pack: bool,
    /// `missedpack[]`/`receivedpack[]`: last two gap records.
    missed_pack: [u64; 2],
    received_pack: [u64; 2],
    /// `index_missed`: 0/1 ring index into the gap records.
    missed_index: usize,
    /// `dT`: ns subtracted from frame DC times before they reach the SHM.
    d_t: i64,
    /// `delt0`: reference deviation in ms.
    delt0: i32,
    /// `compare`: `delt0` not set yet.
    have_delt0: bool,
    /// `printcycle`: data-frame counter, wraps at 5000.
    print_cycle: u32,
    /// `frameDCtime5140[]` + index: last two received DC times.
    dc_ring: [u64; 2],
    dc_ring_index: usize,
    /// `frameadjusttime5140[]` + index: last two DC times written to SHM.
    shm_dc_ring: [u64; 2],
    shm_dc_ring_index: usize,
    /// Frames written to SHM so far (saturating); the ring can only be
    /// compared once it holds two samples.
    shm_dc_samples: u32,
    /// `ptr_read` accumulation buffer for the next batch.
    batch: Vec<u8>,
    /// `pack_cnt`: frames accumulated in the current batch.
    pack_cnt: usize,
}

/// `writer` is the SHM writer thread (the only consumer of the batches);
/// the receive loop gives up once it has ended.
fn receive_loop(sock: &UdpSocket, log: &Logger, mailbox: &BatchMailbox, writer: &thread::JoinHandle<()>) -> ExitCode {
    let mut st = ReceiverState {
        expected_packnum: 0,
        first_pack: true,
        missed_pack: [0; 2],
        received_pack: [0; 2],
        missed_index: 0,
        d_t: 0,
        delt0: 0,
        have_delt0: false,
        print_cycle: 0,
        dc_ring: [0; 2],
        dc_ring_index: 0,
        shm_dc_ring: [0; 2],
        shm_dc_ring_index: 0,
        shm_dc_samples: 0,
        batch: vec![0u8; protocol::DATA_LENGTH],
        pack_cnt: 0,
    };

    let mut recv_buf = vec![0u8; RECV_BUF_SIZE];
    // stdout text of the current frame; written with one `write(2)` at the
    // end of each iteration. The lock is held for the whole loop: nothing
    // else in this process writes to stdout.
    let mut out = String::with_capacity(256);
    let mut stdout = io::stdout().lock();
    let mut recv_errors: u32 = 0;

    // Run indefinitely for UDP receiving and sending back.
    loop {
        let (len, peer) = match sock.recv_from(&mut recv_buf) {
            Ok(x) => x,
            Err(e) => {
                recv_errors = recv_errors.wrapping_add(1);
                if recv_errors == 1 || recv_errors % 1000 == 0 {
                    eprintln!("mux3: recvfrom failed ({recv_errors}x): {e}; retrying");
                }
                thread::sleep(RECV_ERROR_PAUSE);
                continue;
            }
        };
        if len != FRAME_LENGTH {
            continue; // any other datagram length is silently ignored, as in C
        }

        let port = peer.port();
        let frame_no = protocol::frame_no(&recv_buf);
        let frame_dc = protocol::frame_dc(&recv_buf);

        out.clear();
        if port == DATA_PORT {
            handle_data_frame(&mut st, sock, log, peer, frame_no, frame_dc, &mut out);
        }

        if port == RESEND_PORT {
            log.append(
                applog::MUX_LOG,
                &format!("received MUX resent package number:{frame_no}\n"),
            );
        }

        // Batch complete? Hand it to the writer thread. (C: copy `ptr_read`
        // to `ptr_write` under the mutex and set `bData_ready`.)
        if st.pack_cnt == protocol::MAX {
            st.pack_cnt = 0;
            if writer.is_finished() {
                eprintln!("mux3: SHM writer thread is gone; exiting");
                return ExitCode::FAILURE;
            }
            let (empty, superseded) = mailbox.exchange(std::mem::take(&mut st.batch));
            if superseded {
                eprintln!("mux3: SHM writer still busy with the previous batch; publishing only the newest");
            }
            st.batch = empty;
        }

        // 2020-3-22 adjust twincat DC time (unconditional in C: `if (1 > 0)`).
        let adjusted_dc = dctime::adjust_dc(frame_dc, st.d_t);
        protocol::put_frame_dc(&mut recv_buf[..FRAME_LENGTH], adjusted_dc);
        say!(out, "mux3 SHM DC Time is adjusted!");

        // Deviation check on the DC times written to SHM. (C wrote this ring
        // through the *received*-ring's index, so resent frames overwrote
        // arbitrary slots; a dedicated index restores the obvious intent.)
        st.shm_dc_ring[st.shm_dc_ring_index] = adjusted_dc;
        st.shm_dc_ring_index = (st.shm_dc_ring_index + 1) % 2;
        st.shm_dc_samples = st.shm_dc_samples.saturating_add(1);
        if st.shm_dc_samples >= 2 && st.shm_dc_ring[0].abs_diff(st.shm_dc_ring[1]) != protocol::FRAME_DC_STEP_NS
        {
            // C: `fprintf("Current time is %s\n", asctime(...))` — blank line included.
            log.append(
                applog::DC_LOG,
                &format!(
                    "Current time is {}\n\
                     frame No. write to SHM is:{frame_no} \n\
                     frame DC time write to SHM devation != 6ms per frame !\n\
                     DC write to SHM Time n-1 is:{} \n\
                     DC write to SHM  Time n  is:{} \n\n",
                    dctime::asctime_now(),
                    st.shm_dc_ring[0],
                    st.shm_dc_ring[1]
                ),
            );
        }

        let offset = st.pack_cnt * FRAME_LENGTH;
        st.batch[offset..offset + FRAME_LENGTH].copy_from_slice(&recv_buf[..FRAME_LENGTH]);
        st.pack_cnt += 1; // resent or normal frames both advance the counter

        // Diagnostics must never kill the relay: ignore write errors (C's
        // printf did the same; `println!` would panic on a closed pipe).
        let _ = stdout.write_all(out.as_bytes());
    }
}

/// Per-frame handling for live mux data (C: the `portnum == 3001` branch).
/// Stdout lines are appended to `out` (written once per frame by the caller).
fn handle_data_frame(
    st: &mut ReceiverState,
    sock: &UdpSocket,
    log: &Logger,
    peer: SocketAddr,
    frame_no: u64,
    frame_dc: u64,
    out: &mut String,
) {
    //----- 20200318 twincat frame time and Linux time sync -----
    st.print_cycle = st.print_cycle.wrapping_add(1);
    let local_dc = dctime::unix_ns_to_dc(dctime::unix_ns_now());
    say!(out, "mux3 frame tc    DCtime is:{frame_dc}");
    // C: int32_t delt = frameDCtime/1e6 - localDCtime/1e6 (truncating).
    let delt = ((frame_dc / 1_000_000).wrapping_sub(local_dc / 1_000_000) as i64) as i32;
    say!(out, "mux3 The cycle is {}", st.print_cycle);

    if !st.have_delt0 {
        st.delt0 = delt;
        st.have_delt0 = true;
    }

    if st.print_cycle == 5000 {
        st.print_cycle = 0;
        say!(out, "mux3 printcyle==5000"); // typo kept from the C version

        // C: `fprintf("Current time is %s\n", asctime(...))` — blank line included.
        let mut text = format!("Current time is {}\n", dctime::asctime_now());
        let _ = writeln!(text, "local linux DCtime is:{local_dc} nanoseconds");
        let _ = writeln!(text, "frame tc    DCtime is:{frame_dc} nanoseconds");
        let _ = writeln!(text, "the delt  is: {delt} millionseconds");
        let _ = writeln!(text, "the delt0 is: {} millionseconds", st.delt0);
        let _ = writeln!(text, " dT is:{} nanoseconds", st.d_t);

        if (delt - st.delt0).wrapping_abs() >= 2 {
            st.d_t = delt as i64 * 1_000_000;
            st.delt0 = delt;
            say!(out, " mux3 dT is:{} nanoseconds", st.d_t);
            let _ = writeln!(text, "delt0 changed!");
        }

        let adjusted = dctime::adjust_dc(frame_dc, st.d_t);
        let _ = writeln!(text, "After adjust DCtime is:{adjusted} nanoseconds");
        text.push('\n');

        if !log.append(applog::TIME_COMPARE_LOG, &text) {
            say!(out, "mux3 open fdmux3 failure!");
        }
    }

    say!(out, "mux3 received package number:{frame_no}");

    //----- 20200403 check that received DC times are 6 ms apart -----
    st.dc_ring[st.dc_ring_index] = frame_dc;
    st.dc_ring_index = (st.dc_ring_index + 1) % 2;
    if !st.first_pack && st.dc_ring[0].abs_diff(st.dc_ring[1]) != protocol::FRAME_DC_STEP_NS {
        // C: `fprintf("Current time is %s\n", asctime(...))` — blank line included.
        log.append(
            applog::DC_LOG,
            &format!(
                "Current time is {}\n\
                 Received frame No. is:{frame_no} \n\
                 frame twincat DC time devation != 6ms per frame !\n\
                 Received TwincatDC Time n-1 is:{} \n\
                 Received TwincatDC Time n is:  {} \n\n",
                dctime::asctime_now(),
                st.dc_ring[0],
                st.dc_ring[1]
            ),
        );
    }

    if st.first_pack {
        st.expected_packnum = frame_no;
        st.first_pack = false;
    }

    // Frame gap: answer the mux with the retransmit request
    // `[expected, received]`.
    if st.expected_packnum != frame_no {
        match sock.send_to(&protocol::make_reply(st.expected_packnum, frame_no), peer) {
            Ok(_) => say!(
                out,
                "mux3 send back received package No. {frame_no} to MUX OK!-----------------"
            ),
            Err(_) => say!(out, "mux3 send to Mux error!"),
        }

        let mut text = String::new();
        text.push('\n');
        let _ = writeln!(text, "********missing package:{}", st.expected_packnum);
        let _ = writeln!(text, "received package number:{frame_no}******");

        st.missed_pack[st.missed_index] = st.expected_packnum;
        st.received_pack[st.missed_index] = frame_no;
        st.expected_packnum = frame_no;

        // C: GetTimeAndDate((offsets + dwDataTime) / 1e6) — "lcoal" typo kept.
        let _ = writeln!(
            text,
            "Current lcoal time and date:{}",
            dctime::asctime_from_unix_ms(dctime::dc_to_unix_ms(frame_dc))
        );

        // 2nd time resent losing packets with very short time disturbance:
        // if the previous gap was within 10 frame numbers, repeat its request.
        if st.missed_index == 0 && st.missed_pack[0].abs_diff(st.missed_pack[1]) < 10 {
            append_second_retry(sock, peer, &mut text, st.missed_pack[1], st.received_pack[1], frame_no);
        }
        if st.missed_index == 1 && st.missed_pack[1].abs_diff(st.missed_pack[0]) < 10 {
            append_second_retry(sock, peer, &mut text, st.missed_pack[0], st.received_pack[0], frame_no);
        }

        log.append(applog::MUX_LOG, &text);
        st.missed_index = (st.missed_index + 1) % 2;
    }

    st.expected_packnum = st.expected_packnum.wrapping_add(1); // `packnum++`
}

/// C: the "2nd time sent ... to Mux" retransmission retry inside the
/// missing-packet block; outcome is appended to the mux_3.log entry.
fn append_second_retry(
    sock: &UdpSocket,
    peer: SocketAddr,
    text: &mut String,
    wanted: u64,
    received: u64,
    logged_no: u64,
) {
    match sock.send_to(&protocol::make_reply(wanted, received), peer) {
        // (C prints the outcome to mux_3.log only, not to stdout.)
        Ok(_) => {
            let _ = writeln!(text, "2nd time sent back received package No. {logged_no} to MUX OK!-----------------");
        }
        Err(_) => text.push_str("2nd time sent missing packnum to Mux error!\n"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batches_are_published_in_order_and_buffers_recycled() {
        let mb = BatchMailbox::new(4);

        // First batch: no spare buffer yet, so a fresh (zeroed) one is returned.
        let (mut buf, superseded) = mb.exchange(vec![1, 1, 1, 1]);
        assert!(!superseded);
        assert_eq!(buf, vec![0; 4]);
        assert_eq!(mb.take().unwrap(), vec![1, 1, 1, 1]);

        // While the writer still holds batch 1, another fresh buffer is needed.
        buf.fill(2);
        let (buf, superseded) = mb.exchange(buf);
        assert!(!superseded);
        assert_eq!(buf, vec![0; 4]);
        assert_eq!(mb.take().unwrap(), vec![2, 2, 2, 2]);

        // Once the writer returns an emptied batch, its buffer is reused as-is
        // instead of allocating a new one.
        mb.release(vec![1, 1, 1, 1]);
        let (buf, superseded) = mb.exchange(vec![3, 3, 3, 3]);
        assert!(!superseded);
        assert_eq!(buf, vec![1, 1, 1, 1]);
        assert_eq!(mb.take().unwrap(), vec![3, 3, 3, 3]);
        mb.close();
        assert_eq!(mb.take(), None);
    }

    #[test]
    fn newer_batch_supersedes_older_unpublished_one() {
        let mb = BatchMailbox::new(2);
        let (buf, superseded) = mb.exchange(vec![7, 7]);
        assert!(!superseded);
        assert_eq!(buf, vec![0, 0]);

        // The writer has not taken [7,7] yet: the new batch replaces it and
        // the superseded buffer is handed back for refilling.
        let (stale, superseded) = mb.exchange(vec![9, 9]);
        assert!(superseded);
        assert_eq!(stale, vec![7, 7]);
        assert_eq!(mb.take().unwrap(), vec![9, 9]);
        mb.close();
        assert_eq!(mb.take(), None);
    }

    #[test]
    fn take_returns_none_after_close_and_wakes_the_waiter() {
        let mb = BatchMailbox::new(2);
        thread::scope(|s| {
            s.spawn(|| {
                assert_eq!(mb.take(), None);
            });
            thread::sleep(Duration::from_millis(20));
            mb.close();
        });

        // A batch published before close is still drained.
        let mb = BatchMailbox::new(2);
        let _ = mb.exchange(vec![1, 1]);
        mb.close();
        assert_eq!(mb.take(), Some(vec![1, 1]));
        assert_eq!(mb.take(), None);
    }
}
