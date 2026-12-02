//! What a mirror of the title's memory on the card would take off the CPU, counted
//! (`VICTORY_MIRROR_STATS=1`, off by default; `=2` also looks up the copy of every constant
//! buffer a fresh table copies, which costs time of its own).
//!
//! Nothing here changes what the layer does: the counters sit beside the work, count since the last
//! frame-rate line, and are shown per frame by [`log`]. They answer the questions the design asks
//! before anything is built (`ideia-D-design.md`, phase 0): which kinds of view the draws read through
//! tables, how many tables are made afresh and why, what that costs, which copies the buffer views
//! land in, and how much goes to the card.

use crate::descriptor::View;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

/// `VICTORY_MIRROR_STATS`: 0 (off), 1, or 2 (also the constant buffers' copies).
pub(crate) fn level() -> u8 {
    static LEVEL: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    *LEVEL.get_or_init(|| match std::env::var("VICTORY_MIRROR_STATS").as_deref() {
        Ok("1") => 1,
        Ok("2") => 2,
        _ => 0,
    })
}

pub(crate) fn on() -> bool {
    level() > 0
}

/// The kinds of access, as [`crate::descriptor::host::mirror_class`] tells them.
const CLASSES: [&str; 7] = [
    "constant",
    "srv raw",
    "srv structured",
    "srv typed",
    "uav buffer",
    "texture",
    "other",
];
const N: usize = CLASSES.len();
pub(crate) const CBV: usize = 0;
pub(crate) const OTHER: usize = 6;

/// Where a table is read: in the title's own slots of the host heap, or made afresh for the draw.
pub(crate) const DIRECT: usize = 0;
pub(crate) const FRESH: usize = 1;

/// How a fresh table's entry was made: the list's own copy of a view made before, a view made in the
/// driver, a constant buffer copied to upload memory, a null.
pub(crate) const LISTED: usize = 0;
pub(crate) const CREATED: usize = 1;
pub(crate) const CONSTANT: usize = 2;
pub(crate) const NULL: usize = 3;

const ZERO: AtomicU64 = AtomicU64::new(0);
const ROW: [AtomicU64; N] = [ZERO; N];
const ROW3: [AtomicU64; 3] = [ZERO; 3];

/// Groups of table entries a draw reads, by how they were read: direct; fresh for a constant buffer
/// only; fresh for the span only (the table lies past the host heap); fresh for both.
static GROUPS: [AtomicU64; 4] = [ZERO; 4];
/// Of the fresh groups: a table made new, one made before in the list and skipped, one made before
/// and read again.
static FRESH_KIND: [AtomicU64; 3] = [ZERO; 3];
/// Nanoseconds in the direct entries, and in the fresh groups.
static NANOS: [AtomicU64; 2] = [ZERO; 2];
/// Entries read, by path and class.
static ENTRIES: [[AtomicU64; N]; 2] = [ROW; 2];
/// Fresh tables' entries by how they were made, and class.
static MADE: [[AtomicU64; N]; 4] = [ROW; 4];
/// Slots made in new fresh tables, and entries the used-resource lists name in them.
static RANGE: [AtomicU64; 2] = [ZERO; 2];
/// Bytes of constants copied for fresh tables.
static CONSTANT_BYTES: AtomicU64 = ZERO;
/// Buffer views by class, and where the copy they read is: in the card's memory, in PC memory, none.
static HOMES: [[AtomicU64; 3]; N] = [ROW3; N];
/// Bytes of the ranges those views read, by where the copy is.
static HOME_BYTES: [AtomicU64; 3] = [ZERO; 3];
/// Constant buffers of fresh tables (`=2`) by where the copy holding them is.
static CONSTANT_HOMES: [AtomicU64; 3] = [ZERO; 3];
/// Unordered access views of buffers: how many, how many over 16 MiB, bytes they read (up to 4 GiB each).
static UAV: [AtomicU64; 3] = [ZERO; 3];
/// What went to the card: takes of the copies with changed bytes, copies, ranges, bytes.
static CARD_SENT: [AtomicU64; 4] = [ZERO; 4];

fn bump(counter: &AtomicU64) {
    counter.fetch_add(1, Relaxed);
}

/// A group of table entries, read directly or made afresh: `fresh` is whether it is, `cbv` whether it
/// holds a constant buffer, `span` whether the table lies past the host heap.
pub(crate) fn group(fresh: bool, cbv: bool, span: bool) {
    bump(
        &GROUPS[match (fresh, cbv, span) {
            (false, ..) => 0,
            (true, true, false) => 1,
            (true, false, _) => 2,
            (true, true, true) => 3,
        }],
    );
}

/// What a fresh group found: 0 a table made new, 1 one made before in the list and skipped, 2 made
/// before and read again.
pub(crate) fn fresh(kind: usize) {
    bump(&FRESH_KIND[kind]);
}

/// A new fresh table of `slots` slots, `named` of them named by the used-resource list.
pub(crate) fn range(slots: u32, named: usize) {
    RANGE[0].fetch_add(u64::from(slots), Relaxed);
    RANGE[1].fetch_add(named as u64, Relaxed);
}

/// An entry read, of `class`.
pub(crate) fn entry(path: usize, class: usize) {
    bump(&ENTRIES[path][class]);
}

/// A fresh table's entry, made as `how`.
pub(crate) fn made(how: usize, class: usize) {
    bump(&MADE[how][class]);
}

pub(crate) fn constant_bytes(bytes: u64) {
    CONSTANT_BYTES.fetch_add(bytes, Relaxed);
}

/// The class of a view that is not known by its view: a constant buffer by its kind, else other.
pub(crate) fn class_of(view: Option<&View>, constant: bool) -> usize {
    match view {
        Some(view) => crate::descriptor::host::mirror_class(view),
        None if constant => CBV,
        None => OTHER,
    }
}

/// A buffer view, read by a draw: whether its copy is in the card's memory (`Some(true)`), in PC memory,
/// or there is none (`None`), and the bytes it reads.
pub(crate) fn home(view: &View, found: Option<(bool, u64)>) {
    let class = crate::descriptor::host::mirror_class(view);
    if !(1..=4).contains(&class) {
        return;
    }
    let (home, len) = match found {
        Some((true, len)) => (0, len),
        Some((false, len)) => (1, len),
        None => (
            2,
            crate::descriptor::host::buffer_range(view).map_or(0, |range| range.1),
        ),
    };
    bump(&HOMES[class][home]);
    HOME_BYTES[home].fetch_add(len, Relaxed);
    if class == 4 {
        bump(&UAV[0]);
        if len >= 16 << 20 {
            bump(&UAV[1]);
        }
        UAV[2].fetch_add(len.min(4 << 30), Relaxed);
    }
}

/// A constant buffer of a fresh table (`=2`): the copy that holds it.
pub(crate) fn constant_home(address: u64, size: u64) {
    if level() < 2 {
        return;
    }
    let home = match crate::shadow::find(address, size.max(1)) {
        Some(shadow) if shadow.carded() => 0,
        Some(_) => 1,
        None => 2,
    };
    bump(&CONSTANT_HOMES[home]);
}

/// Copies whose changed bytes went to the card, with the number of ranges and bytes.
pub(crate) fn card_sent(taken: &[(std::sync::Arc<crate::shadow::Shadow>, Vec<(usize, usize)>)]) {
    bump(&CARD_SENT[0]);
    CARD_SENT[1].fetch_add(taken.len() as u64, Relaxed);
    let ranges: usize = taken.iter().map(|(_, r)| r.len()).sum();
    let bytes: usize = taken
        .iter()
        .flat_map(|(_, r)| r.iter())
        .map(|&(from, to)| to - from)
        .sum();
    CARD_SENT[2].fetch_add(ranges as u64, Relaxed);
    CARD_SENT[3].fetch_add(bytes as u64, Relaxed);
}

/// Time in a path, counted when dropped.
pub(crate) struct Timer(Option<(usize, Instant)>);

impl Timer {
    pub(crate) fn start(path: usize) -> Timer {
        Timer(on().then(|| (path, Instant::now())))
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        if let Some((path, started)) = self.0 {
            NANOS[path].fetch_add(started.elapsed().as_nanos() as u64, Relaxed);
        }
    }
}

fn take<const K: usize>(counters: &[AtomicU64; K], frames: f64) -> [f64; K] {
    std::array::from_fn(|i| counters[i].swap(0, Relaxed) as f64 / frames)
}

fn per_class(rows: &[[AtomicU64; N]], frames: f64) -> Vec<[f64; N]> {
    rows.iter().map(|row| take(row, frames)).collect()
}

fn shown(row: &[f64; N]) -> String {
    row.iter()
        .zip(CLASSES)
        .filter(|(n, _)| **n >= 0.05)
        .map(|(n, name)| format!("{name} {n:.0}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// For the frame-rate line.
pub(crate) fn log(frames: f64) {
    if !on() {
        return;
    }
    let frames = frames.max(1.0);
    let groups = take(&GROUPS, frames);
    let kinds = take(&FRESH_KIND, frames);
    let nanos = take(&NANOS, frames);
    let entries = per_class(&ENTRIES, frames);
    let made = per_class(&MADE, frames);
    let range = take(&RANGE, frames);
    let constant = CONSTANT_BYTES.swap(0, Relaxed) as f64 / frames;
    tracing::info!(
        "mirror stats (VICTORY_MIRROR_STATS), table groups per frame: {:.0} read direct ({:.2} ms); {:.0} fresh in all ({:.2} ms): {:.0} \
         only for a constant buffer, {:.0} only past the host heap's span, {:.0} for both; of the fresh, {:.0} made new, {:.0} found \
         made in the list and skipped, {:.0} found made and read again; new fresh tables took {:.0} slots, {:.0} named by their lists",
        groups[0],
        nanos[0] / 1e6,
        groups[1] + groups[2] + groups[3],
        nanos[1] / 1e6,
        groups[1],
        groups[2],
        groups[3],
        kinds[0],
        kinds[1],
        kinds[2],
        range[0],
        range[1],
    );
    tracing::info!(
        "mirror stats, entries read per frame: direct {}; in new fresh tables {}",
        shown(&entries[DIRECT]),
        shown(&entries[FRESH]),
    );
    tracing::info!(
        "mirror stats, entries of new fresh tables by how they were made, per frame: a view the list made before copied: {}; made in \
         the driver: {}; constant buffer copied ({:.2} MB): {}; null: {}",
        shown(&made[LISTED]),
        shown(&made[CREATED]),
        constant / (1 << 20) as f64,
        shown(&made[CONSTANT]),
        shown(&made[NULL]),
    );
    let homes: Vec<[f64; 3]> = HOMES.iter().map(|row| take(row, frames)).collect();
    let bytes = take(&HOME_BYTES, frames);
    let lines: Vec<String> = (1..=4)
        .filter(|&c| homes[c].iter().sum::<f64>() >= 0.05)
        .map(|c| {
            format!(
                "{}: {:.0} in the card's memory, {:.0} in PC memory, {:.0} in none",
                CLASSES[c], homes[c][0], homes[c][1], homes[c][2]
            )
        })
        .collect();
    let constants = take(&CONSTANT_HOMES, frames);
    let uav = take(&UAV, frames);
    tracing::info!(
        "mirror stats, buffer views read per frame, by the copy they read: {}; ranges read {:.1} MB in the card's memory, {:.1} MB in PC \
         memory, {:.1} MB with none{}; unordered access to buffers {:.0}, {:.0} of them over 16 MiB, {:.1} MB",
        lines.join("; "),
        bytes[0] / (1 << 20) as f64,
        bytes[1] / (1 << 20) as f64,
        bytes[2] / (1 << 20) as f64,
        if level() >= 2 {
            format!(
                "; constant buffers of fresh tables (=2): {:.0} in the card's memory, {:.0} in PC memory, {:.0} in none",
                constants[0], constants[1], constants[2]
            )
        } else {
            String::new()
        },
        uav[0],
        uav[1],
        uav[2] / (1 << 20) as f64,
    );
    let sent = take(&CARD_SENT, frames);
    let (live, live_bytes, carded, carded_bytes) = crate::shadow::mirror_census();
    tracing::info!(
        "mirror stats, to the card per frame: {:.1} takes with {:.1} copies, {:.0} ranges, {:.2} MB; copies now: {live} live ({:.0} MB), {carded} \
         in the card's memory ({:.0} MB)",
        sent[0],
        sent[1],
        sent[2],
        sent[3] / (1 << 20) as f64,
        live_bytes as f64 / (1 << 20) as f64,
        carded_bytes as f64 / (1 << 20) as f64,
    );
}
