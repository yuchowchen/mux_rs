//! MUX3 — Rust rewrite of the MUX3 relay (see `2023_0716_server_42_14_mux_3.c`).
//!
//! Layout of this crate:
//! * [`protocol`]  — frame format + shared-memory layout (mirror of `Protocol.h`)
//! * [`shm`]       — POSIX shared memory + process-shared semaphores
//! * [`dctime`]    — TwinCAT DC time helpers (replaces `Linuxtimestamp.h`)
//! * [`applog`]    — append-only diagnostic logs with 100 MB rotation
//! * [`panichook`] — process-wide panic hook writing crash reports + backtraces
//!
//! Binaries: `mux3` (server), `request`/`worker` (SHM demos), `simulator` (test).

pub mod applog;
pub mod dctime;
pub mod panichook;
pub mod protocol;
pub mod shm;
