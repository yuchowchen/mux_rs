//! Test harness standing in for the TwinCAT/mux sender (new code, not part of
//! the original C project). Sends `FRAME_LENGTH`-sized frames from UDP source
//! port 3001 to the server, each carrying `[frame number, TwinCAT DC ns]`
//! with a nominal 6 ms spacing, and prints the 16-byte retransmit requests
//! the server sends back.
//!
//! Usage: `simulator [COUNT] [SKIP_EVERY]`
//! `SKIP_EVERY > 0` silently drops every Nth frame number to exercise the
//! server's missing-packet / retransmission logic.

use std::io;
use std::net::UdpSocket;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use mux3::applog::Logger;
use mux3::dctime;
use mux3::panichook;
use mux3::protocol::{self, FRAME_LENGTH};

const SERVER_ADDR: &str = "127.0.0.1:31000";
const SIM_SOURCE_PORT: u16 = 3001; // must match the server's DATA_PORT
/// Default frame count: > 2 batches of 500 frames.
const DEFAULT_COUNT: usize = 1100;
/// Nominal TwinCAT cycle: one frame every 6 ms.
const FRAME_SPACING: Duration = Duration::from_millis(6);
/// How long the final drain waits for late retransmit requests.
const FINAL_DRAIN: Duration = Duration::from_secs(2);
/// Longest wait for a single request during the final drain.
const FINAL_RECV_WAIT: Duration = Duration::from_millis(200);

fn usage() -> ExitCode {
    eprintln!("usage: simulator [COUNT] [SKIP_EVERY]   (defaults: {DEFAULT_COUNT} 0; drops every SKIP_EVERY-th frame number)");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    panichook::install("simulator", Logger::new());

    // Optional positional arguments; unparsable values are a usage error.
    let mut args = std::env::args().skip(1);
    let count = match args.next().map(|s| s.parse::<usize>()) {
        None => DEFAULT_COUNT,
        Some(Ok(v)) => v,
        Some(Err(_)) => return usage(),
    };
    let skip_every = match args.next().map(|s| s.parse::<u64>()) {
        None => 0,
        Some(Ok(v)) => v,
        Some(Err(_)) => return usage(),
    };

    let sock = match UdpSocket::bind(("127.0.0.1", SIM_SOURCE_PORT)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("simulator: cannot bind 127.0.0.1:{SIM_SOURCE_PORT}: {e}");
            return ExitCode::FAILURE;
        }
    };
    if let Err(e) = sock.connect(SERVER_ADDR) {
        eprintln!("simulator: cannot connect to {SERVER_ADDR}: {e}");
        return ExitCode::FAILURE;
    }
    // Non-blocking while sending: draining must not cost a read timeout per
    // frame (a 1 ms timeout turned the 6 ms pacing into 7 ms).
    if let Err(e) = sock.set_nonblocking(true) {
        eprintln!("simulator: cannot set non-blocking mode: {e}");
        return ExitCode::FAILURE;
    }

    let mut frame = vec![0u8; FRAME_LENGTH];
    let base_dc = dctime::unix_ns_to_dc(dctime::unix_ns_now());
    let mut frame_no: u64 = 0;
    let mut sent = 0usize;
    let mut retransmit_requests = 0usize;

    let start = Instant::now();
    for n in 0..count {
        if skip_every != 0 && (n as u64 + 1) % skip_every == 0 {
            frame_no += 1; // this number is never sent -> gap at the server
            eprintln!("sim: dropping frame number {frame_no}");
        }

        // DC time is stamped from the frame number (as the TwinCAT PLC does),
        // so a dropped number leaves a 12 ms gap between received frames.
        let dc = base_dc.wrapping_add(frame_no.wrapping_mul(protocol::FRAME_DC_STEP_NS));
        frame[0..8].copy_from_slice(&frame_no.to_le_bytes());
        frame[8..16].copy_from_slice(&dc.to_le_bytes());
        if let Err(e) = sock.send(&frame) {
            eprintln!("simulator: send failed: {e}");
            return ExitCode::FAILURE;
        }
        if n % 100 == 0 {
            println!("sim: sent frame {frame_no}");
        }

        sent += 1;
        frame_no += 1;

        // Print the retransmit requests that arrived for earlier frames (the
        // answer to the frame just sent shows up in the next iteration).
        match drain_requests(&sock) {
            Ok(seen) => retransmit_requests += seen,
            Err(e) => {
                eprintln!("simulator: receive failed: {e}");
                return ExitCode::FAILURE;
            }
        }

        std::thread::sleep(FRAME_SPACING);
    }

    // Final drain: give the server a moment to answer the last frames.
    if let Err(e) = sock
        .set_nonblocking(false)
        .and_then(|()| sock.set_read_timeout(Some(FINAL_RECV_WAIT)))
    {
        eprintln!("simulator: cannot set read timeout: {e}");
        return ExitCode::FAILURE;
    }
    let deadline = Instant::now() + FINAL_DRAIN;
    while Instant::now() < deadline {
        match drain_requests(&sock) {
            Ok(seen) => retransmit_requests += seen,
            Err(e) => {
                eprintln!("simulator: receive failed: {e}");
                return ExitCode::FAILURE;
            }
        }
    }

    println!(
        "sim: done — {sent} frames sent in {:.1}s, {retransmit_requests} retransmit requests received",
        start.elapsed().as_secs_f32()
    );
    ExitCode::SUCCESS
}

/// Print pending retransmit requests; returns how many were seen.
///
/// While the socket is non-blocking this returns as soon as nothing is
/// pending; during the final drain (blocking with `FINAL_RECV_WAIT`) it
/// returns when a receive times out.
fn drain_requests(sock: &UdpSocket) -> io::Result<usize> {
    let mut seen = 0;
    let mut buf = [0u8; protocol::REPLY_LEN];
    loop {
        match sock.recv_from(&mut buf) {
            Ok((len, _from)) => {
                if len == protocol::REPLY_LEN {
                    let (wanted, received) = protocol::reply_parts(&buf);
                    println!("sim: retransmit request  wanted={wanted} received={received}");
                    seen += 1;
                }
            }
            // Nothing pending (non-blocking) or timed out (final drain).
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                return Ok(seen)
            }
            Err(e) => return Err(e),
        }
    }
}
