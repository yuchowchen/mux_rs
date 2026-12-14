# mux3-rs — Rust rewrite of the MUX3 server

Rust rewrite of the MUX3 data-relay in this repository. The originals are kept
untouched; this directory is a drop-in replacement for the production binaries.

## What the system does

The C project (latest: `2023_0716_server_42_14.c`, plus the older 2019/2020
generations and `test.c`) is a relay between a Beckhoff TwinCAT controller
("mux") and downstream consumer processes (Java/C):

```
TwinCAT/mux ──UDP:31000──▶ mux3 server ──30 MB batches──▶ /dev/shm/shmem-MUX_3 ──▶ consumers
              ◀─16 bytes─ (retransmit    (500 frames ×          ▲
                          requests)       60200 B, every 3 s)   sem_read / sem_write
```

* Each UDP frame is 60 200 bytes: `frame number (u64 LE)` at `[0..8]`,
  `TwinCAT DC time in ns (u64 LE)` at `[8..16]` (epoch 2000-01-01T00:00:00Z).
* Frames from source port **3001** are live data; frames from port **3002**
  are retransmissions.
* On a frame-number gap the server answers the sender with a 16-byte
  retransmit request `[wanted u64, received u64]`, and repeats the previous
  request when two losses are within 10 frame numbers ("2nd time resend").
* Every 5000 frames it compares the frame DC time against local time and
  maintains an adjustment `dT` (ms resolution) that is subtracted from every
  frame before it is buffered.
* 500 frames (3 s, ~30 MB) are buffered, then published through POSIX shared
  memory guarded by two process-shared semaphores (producer/consumer);
  `sequence` counts published batches.
* Diagnostics go to `/home/super/mux_3.log`, `mux3.log` (rotated past 100 MB),
  `mux3_time_compare.log` and `mux3_dc.log`.

## File mapping

| C original                    | Rust                                             |
| ----------------------------- | ------------------------------------------------ |
| `2023_0716_server_42_14.c`    | `src/main.rs` (server binary `mux3`)             |
| `Protocol.h`                  | `src/protocol.rs`                                |
| `Linuxtimestamp.h`            | `src/dctime.rs`                                  |
| `Request.c`                   | `src/bin/request.rs`                             |
| `Work.c`                      | `src/bin/worker.rs`                              |
| log file handling (inline C)  | `src/applog.rs`                                  |
| *(new, test tool)*            | `src/bin/simulator.rs`                           |

## Compatibility

* **Shared memory is byte-compatible**: `/dev/shm/shmem-MUX_3` keeps the packed
  C layout `sem_t sem_read; sem_t sem_write; u64 sequence; u8 data[30_100_000]`
  (offsets `0 / sizeof(sem_t) / 2*sizeof(sem_t) / +8`). The Rust `request` and
  `worker` talk to the C ones and vice versa.
* **Wire protocol unchanged** (ports 31000/3001/3002, 60 200-byte frames,
  16-byte retransmit requests, little-endian).
* **Log formats are byte-for-byte identical**, including historical typos
  (`lcoal`, `devation`, `printcyle`) so logs stay diffable against the C
  version. Only the startup banner names the new build.
* The server, like the C version, does **not** initialize the semaphores — the
  consumer (`request`) creates and initializes the segment. Start order:
  `request` first, then `mux3`.

## Build & run

```sh
cargo build --release

# 1. consumer: creates + initializes the shared memory, then waits
./target/release/request &

# 2. server: UDP :31000, logs to $MUX3_LOG_DIR (default /home/super)
MUX3_LOG_DIR=/home/super ./target/release/mux3 [PORT]

# 3. (test) stand-in for the TwinCAT side: sends frames from :3001,
#    drops every Nth frame number, prints retransmit requests
./target/release/simulator 1100 4

# demo of the consumer-side processor (doubles payload bytes, 10 cycles)
./target/release/worker
```

`mux3` takes an optional port argument (default 31000). `MUX3_LOG_DIR`
relocates all log files (default `/home/super`).

## Improvements over the C version (behaviour preserved)

* Batch hand-off uses a bounded, buffer-recycling mailbox instead of a mutex +
  flag polled every 500 ms: the writer wakes immediately, one 30 MB `memcpy`
  and all per-batch allocations are saved, and a stalled consumer cannot make
  memory grow without bound.
* `sem_wait` retries on `EINTR`; semaphore failures are reported instead of
  silently ignored (the server still continues, as before).
* Unopenable log files no longer crash the process (C wrote through a
  `NULL FILE *`); the problem is reported on stderr.
* stdout diagnostics are batched into one write per frame and ignore write
  errors (a closed pipe no longer kills the server).
* A process-wide panic hook records unhandled panics (timestamp, PID, thread,
  source location, message, and full backtrace) to both `stderr` and
  `$MUX3_LOG_DIR/mux3_panic.log`.
* The DC-deviation ring for *SHM-written* timestamps has its own index; the C
  code advanced two rings through one shared counter (`i_DC5140`), so resent
  frames overwrote arbitrary slots.
* Work.c's busy-wait for the shared memory became a 100 ms poll; frame
  counters use wrapping arithmetic (C had `abs()` on `uint64_t` and signed
  overflow in the doubling loop).
* One bug-compatible quirk is deliberately kept: the first-ever frame loss
  triggers a bogus "2nd time" retransmit request `[0, 0]` because the history
  ring starts zeroed — identical to the C server.

## Verified against the original behaviour

`request` + `mux3` + `simulator 1100 4` (every 4th frame number dropped):

* 2 batches (3 s of frames each) published and consumed with correct local
  timestamps and 6 ms DC spacing;
* 551 retransmit requests issued (first-time + "2nd time" retries, including
  the `[0,0]` first-loss quirk);
* `mux_3.log`, `mux3.log`, `mux3_dc.log` filled with the exact C formats.
