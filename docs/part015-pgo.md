# Part 015 — PGO, one line, and the branch of the next block

**Dates:** 2026-11-25 –
**Video progress:** the end of the stream, [10:33:47](https://www.youtube.com/watch?v=tCY7p6dVAGE&t=38027s), when this part was published
**Code:** git tag [`part015`](https://github.com/davidhruby/brrr/tree/part015). To get the code exactly as it was for this part: `git checkout part015`

New here? Start with the [Introduction](intro.md).

## What changed

From 0.497 s to 0.398 s on 8 threads, with two small changes. At the end of
[Part 014](part014-zero-collisions.md) brrr was at 17.60 cycles per row. This part first builds the
same code with profile-guided optimization (PGO), as Jakub Beránek describes in
[Optimizing Rust programs with PGO and BOLT using cargo-pgo](https://kobzol.github.io/rust/cargo/2023/07/28/rust-cargo-pgo.html),
then reads in the assembly what PGO changed, and gets the same with one `std::hint::cold_path()`
in the ordinary build: 16.33 cycles per row and 0.464 – 0.468 s. Then the branch that switches to
the next block of 64 bytes, the one that mispredicted, goes away: **12.75 cycles per row and
0.398 s**.

Measured as in Part 014: the 1B file in `tmpfs` with 2 MB pages, `perf stat` on one thread divided
by 10⁹ for the numbers per row, the wall time of 8 threads from `time`, the builds in turns in one
session, and the output compared with `cmp`. The annotates are in [`pgo/`](pgo/).

### 1. What PGO does

Three steps:

1. **an instrumented build**: the compiler adds counters for how often every branch and function
   runs;
2. **a training run** on representative data: the counters are written to `.profraw` files, and
   the instrumented program is slower while it counts;
3. **the optimized build** with the profile: LLVM knows which paths are hot, and lays out the code
   and gives out the registers with the real counts.

### 2. Running it

[`cargo-pgo`](https://github.com/Kobzol/cargo-pgo) does the three steps; `llvm-tools-preview`
brings `llvm-profdata`, which merges the profiles, for the same toolchain:

```sh
cargo install cargo-pgo
rustup component add llvm-tools-preview
```

`cargo-pgo` passes its flags through `RUSTFLAGS`, and `RUSTFLAGS` overrides the `rustflags` of
`.cargo/config.toml`, so without it the build would lose `target-cpu=znver5` of
[Part 014, change #11](part014-zero-collisions.md#11--c-target-cpuznver5). It goes in by hand,
for both builds:

```sh
RUSTFLAGS="-C target-cpu=znver5" cargo pgo build -- --bin david
/home/ubuntu/brrr/target/x86_64-unknown-linux-gnu/release/david /mnt/ramdisk/1B_measurements.txt 8 > /dev/null
RUSTFLAGS="-C target-cpu=znver5" cargo pgo optimize -- --bin david
```

`cargo-pgo` builds for an explicit target, so the binary is in
`target/x86_64-unknown-linux-gnu/release/`, not in `target/release/`. The optimized build warns
`PGO profile data was not found for 74 functions`: the ones the training run never called, the
tests, the tools of `src/analyze/`, the paths of errors.

### 3. The results of PGO

| Per row, 1 thread | Without PGO | **With PGO** | |
|---|---|---|---|
| Cycles | 17.60 | **16.44** | **−1.16 (−6.6 %)** |
| Instructions | 74.51 | **62.95** | **−11.56 (−15.5 %)** |
| Branches | 6.79 | 6.23 | −0.56 |
| Mispredicted | 0.111 | 0.112 | 0 |
| Instructions per cycle | 4.23 | 3.83 | |
| 8 threads | 0.496 s | **0.467 s** | **−29 ms (−5.8 %)** |
| `user`, 8 threads | 3.939 s | 3.654 – 3.660 s | −7.2 % |

The output is identical to hashbrown's (`cmp`).

- **The biggest step since the key of 32 bytes, without a line of code.** ~10 % ahead of
  thomaswue's 0.516 s on the same instance.
- **11.6 instructions fewer per row**, more than I expected (0 to −3 % of the cycles).
- **The mispredictions don't change**: they come from the data, the branch of the next block.
- **A first measurement had 17.04 cycles** with the same 62.95 instructions, in a session in which
  both builds also waited ~15 – 25 ms more on 8 threads than usual (`real` against `user` / 8);
  in a quiet session it was 16.44. The cycles of the same code were not the same in two sessions.

### 4. What PGO changed

`perf annotate` of the thread function of both builds
([`annotate-nopgo-1.txt`](pgo/annotate-nopgo-1.txt), [`annotate-pgo-1.txt`](pgo/annotate-pgo-1.txt)),
counted on the hot path of one row: the station found, the mask of `;` not empty, no new minimum
or maximum.

| One row | Without PGO | With PGO |
|---|---|---|
| Instructions on the hot path | 73 | **62** |
| Accesses to the stack (spills) | **11** (7 loads, 4 stores) | **2** (2 loads) |
| Jumps taken | **4** | **1** (back to the start of the loop) |

The algorithm is the same, and so is the chain to the slot: `vpand` → `vmovq` → `xor` → `imul` →
`shr` → `shl` → `lea` → the load of the slot → `vpxor` / `vptest`, with the samples in the same
places. Two things are different:

- **The spills.** Without PGO the mask of `;`, `block_start`, the position of `;`, the word of the
  temperature and even the address of the map go to the stack and back on every row, the word of
  the temperature across the whole lookup (`movq %rax, 0x10(%rsp)`, and `movq 0x10(%rsp), %rdi`
  with 8.3 % of the samples). With PGO only the end of the fast loop and the address of the table
  are on the stack.
- **The layout.** Without PGO a found station is a jump, a minimum that isn't new is a jump, and
  after the load of the name there is a jump over the load of the next block. With PGO every
  common case goes on, the rare ones jump away, and the load of the next block is after the end of
  the loop.

### 5. The layout by hand: 5 × `cold_path`, no gain

PGO only tells the compiler how often each branch goes which way, and
[`std::hint::cold_path()`](https://doc.rust-lang.org/std/hint/fn.cold_path.html) says the same in
the code: the branch it is in is rare. Unlike `#[cold]` on a function, which I tried in
[Part 014, change #24](part014-zero-collisions.md#24-six-more-experiments-kept-none), it works on
the branches inside the loop. Five of them, on the branches PGO moved away: a new minimum, a new
maximum, the load of the next block, a new station, a collision.

| Per row, 1 thread | Part 014 | **5 × `cold_path`** | PGO |
|---|---|---|---|
| Cycles | 17.60 | **17.68** | 16.44 |
| Instructions | 74.51 | 67.17 | 62.95 |
| Branches | 6.79 | **6.23** | 6.23 |
| 8 threads | 0.497 s | 0.503 s | 0.467 s |

The branches are exactly those of PGO, so the layout is the same, and 7.3 instructions fewer, but
not a cycle. The annotate ([`annotate-cold-1.txt`](pgo/annotate-cold-1.txt)) has 66 instructions on
the hot path, 2 jumps taken, and **still 11 accesses to the stack**. The word of the temperature is
in a register now, but the mask of `;`, `block_start`, the position of `;`, the address of the
table and the address of the slot are on the stack, and two of them carry from row to row: the
mask (`blsr` → store → load → `tzcnt`) and the position of `;` (store → load → `lea` → the start of
the next row).

Instead, five constants have registers for the whole loop: the multiplier of the hash, the two
masks of the parser, the control of its `bextr` and the address of `KEY_MASK_WINDOWS`. PGO keeps
only the multiplier and makes the others again inside the loop (`movabs` is one instruction with
no input), so the registers go to the state of the loop.

### 6. The one branch that matters

The reason was the branch I left without a hint: **the compare of a name longer than 32 bytes**.
It is `self.names[index] == station_name.as_bytes()`, a call of `bcmp`, and a call overwrites 9
registers. Without a hint the compiler takes that branch as taken half of the time, so everything
alive across the call has to be in the 6 registers a call keeps, or on the stack. It gave those
registers to the constants and the state of the loop went to the stack. With a profile the
compiler knows the call almost never happens and puts the spills only around it.

One `cold_path` in that branch, as a block inside the condition:

```rust
// a name longer than 32 bytes is rare, and its compare calls bcmp: without the hint the
// compiler keeps the registers free for that call and spills the loop state instead
if self.slots.0[index].key == key && (station_name.len <= 32 || { std::hint::cold_path(); self.names[index] == station_name.as_bytes() }) {
```

| Per row, 1 thread | Part 014 | 6 × `cold_path` | **1 × `cold_path`** | PGO |
|---|---|---|---|---|
| Cycles | 17.60 | 16.60 | **16.33** | 16.44 |
| Instructions | 74.51 | 63.95 | **63.51** | 62.95 |
| Branches | 6.79 | 6.23 | **6.79** | 6.23 |
| Mispredicted | 0.111 | 0.111 | 0.111 | 0.112 |
| Instructions per cycle | 4.23 | 3.85 | 3.89 | 3.83 |
| 8 threads | 0.497 s | 0.471 – 0.472 s | **0.464 – 0.468 s** | 0.466 – 0.467 s |

The output is identical (`cmp`).

- **−1.27 cycles (−7.2 %) and ~30 ms from one line**, with a plain `cargo build`; on 8 threads the
  same as PGO, on one thread a little faster.
- **The six hints together were slower than the one** (16.60 against 16.33). The branches are back
  at 6.79, the layout of Part 014, so the layout didn't matter or hurt a little. The whole gain of
  PGO was one decision: where the registers go because of the call of `bcmp`.
- **11 instructions fewer without a new layout**: the spills and the moves around them. The
  annotate ([`annotate-cold1-1.txt`](pgo/annotate-cold1-1.txt)) has **no access to the stack on
  the hot path**, against the 2 of PGO.

### 7. PGO on top of the one `cold_path`: worse

Whether the profile still adds anything when the compiler already knows the main thing:

| Per row, 1 thread | **1 × `cold_path`** | 1 × `cold_path` + PGO |
|---|---|---|
| Cycles | **16.33** | 16.77 |
| Instructions | 63.51 | 62.95 |
| 8 threads | **0.464 – 0.468 s** | 0.476 s |

The same 62.95 instructions as PGO alone, so the profile again took the layout of PGO, and it was
slower than without it. PGO stays out of the build: one line in the code does more, and the build
is a plain `cargo build`.

### 8. The alignment of loops: no gain

One more flag of LLVM I found while looking for something like PGO: `-C llvm-args=-align-loops=N`
aligns the start of every loop to N bytes, so that the hot loop starts at the start of a block the
CPU fetches at once.

| Per row, 1 thread | Default | `align-loops=32` | `align-loops=64` |
|---|---|---|---|
| Cycles | **16.33** | 16.46 | 16.78 |
| Instructions | 63.51 | | 65.51 |

The alignment is done with `nop`s before the start of the loop, and the inner loop of the probe of
the table is entered on every row, so its `nop`s run on every row: 2 instructions more with 64.
Not a gain with either, the default stays.

### 9. The next block without a branch

The mispredictions didn't change in any build of this part: 0.111 per row. They come from one
branch of `next_fast`, the one that loads the mask of `;` of the next block of 64 bytes when the
mask of this one is empty. A block has ~4 – 5 rows, but how many depends on the lengths of the
names, so the CPU can't learn when it comes. It was
[Part 014, next step #2](part014-zero-collisions.md#next-steps).

A [`select_unpredictable`](https://doc.rust-lang.org/std/hint/fn.select_unpredictable.html) (a
`cmov`) can't load anything, it only chooses between two values that are already computed. So the
mask of the next block has to be there before it is needed: a second mask,
`next_delimiter_bit_mask`, always the mask of the block after `block_start`.

```rust
let delimiter_index = self.delimiter_bit_mask.trailing_zeros() as usize;
let delimiter = self.block_start + delimiter_index;
// the next block without a branch: when the last ';' of this one is taken, the mask of the
// next one, computed in advance, takes over with a cmov, and the mask of the block after
// it is computed for the next switch, in every row
let rest = self.delimiter_bit_mask & (self.delimiter_bit_mask - 1);
let block_done = rest == 0;
self.delimiter_bit_mask = std::hint::select_unpredictable(block_done, self.next_delimiter_bit_mask, rest);
self.block_start = std::hint::select_unpredictable(block_done, self.block_start + 64, self.block_start);
self.next_delimiter_bit_mask = self.delimiter_mask_at(self.block_start + 64);
```

With `;` at 10, 30 and 50 of the block A and at 5 and 25 of the block B:

| Row | `;` of the row | `rest` | `block_done` | New mask | New `block_start` | New next mask |
|---|---|---|---|---|---|---|
| 1 | 0 + 10 | {30, 50} | no | {30, 50} | 0 | B (the same) |
| 2 | 0 + 30 | {50} | no | {50} | 0 | B (the same) |
| 3 | 0 + 50 | {} | **yes** | **B = {5, 25}** | **64** | **C** (new) |
| 4 | 64 + 5 | {25} | no | {25} | 64 | C (the same) |
| 5 | 64 + 25 | {} | **yes** | **C** | **128** | **D** (new) |

- **The mask of the block after is computed on every row**, in most rows the same value again: a
  load of 64 bytes from L1, a compare, a `kmov`. Computing it only when the block is done would be
  the branch again.
- **The order matters**: the `cmov` of the mask reads the next mask of the row before, and only then
  it is overwritten.
- **The `if` of an empty mask stays**, rare now: at the start of a chunk, where it loads both masks,
  and when the block after had no `;` at all, a name of ~64 bytes or longer.
- **The fast rows read further**: the block after the next one is up to 192 bytes after `at`, so
  `FAST_MARGIN` went from 128 to `MAX_NAME_LEN + 192` = 320 bytes, and the rows of the last 320
  bytes of a chunk go through the checked `next`. The test of the fast and the last rows has line
  counts around the new margin (301, 302).

| Per row, 1 thread | 1 × `cold_path` | **The next block without a branch** | |
|---|---|---|---|
| Cycles | 16.33 | **12.75** | **−3.58 (−21.9 %)** |
| Instructions | 63.51 | 74.06 | +10.55 |
| Branches | 6.79 | 7.01 | +0.22 |
| Mispredicted | 0.111 | **0.000117** | **−99.9 %** |
| Instructions per cycle | 3.89 | **5.81** | |
| 8 threads | 0.464 – 0.468 s | **0.398 s** | **−~68 ms (−14.6 %)** |

The output is identical (`cmp`).

- **The biggest step of this part, and of all of them since the key of 32 bytes**: 10.5
  instructions more per row, and 3.6 cycles fewer.
- **The mispredictions are almost gone**: 0.000117 per row is one in ~8 500 rows. 3.6 cycles for
  0.111 mispredictions is ~32 cycles each, with the instructions added.
- **IPC 5.81**: the core does almost 6 instructions per cycle; nothing waits for a guess now.
- **On this instance**: ~23 % ahead of thomaswue's 0.516 s, and ahead of Ragnar's 0.453 – 0.470 s
  on 16 threads (see [Part 016](part016-against-other-solutions.md)).

### 10. Is it allowed?

As I remember the rules of 1BRC (worth checking in its README): the computation has to happen at
run time, not at build time with the result baked into the binary, and a solution must not rely on
the data, it has to work for any valid names and any distribution of the measurements.

The `cold_path` is no question: it says only that names longer than 32 bytes are rare, and the
program is right for any file. Neither is the second mask. For PGO: a profile has only counts of
branches and calls, no names and no temperatures, and the program still computes everything at run
time and is right for any file; on other data it can only be slower. The grey part is that **the
training run was on the same file** as the measurement, the same kind of thing as the constant of
the hash tuned to the 413 names in
[Part 014, change #3](part014-zero-collisions.md#3-searching-for-a-constant). GraalVM, which built
thomaswue's Java, has the same thing (`--pgo`, its build recommended it), and 1BRC was for Java
only, so brrr wasn't in it anyway. And PGO isn't in the build in the end (section 7).

### 11. The rest of the code

- **Every `unsafe` has a `SAFETY` comment** in `main.rs` and `lib.rs`: why the index is in the
  map, why the read of 8, 32 or 64 bytes ends before its end, why `mmap` and `madvise` are right.
- **The tests are in `src/david/main_tests.rs`**, under `#[cfg(test)]`, so the solution itself is
  still one file. `one()` is now `process_chunk()`.

## What I learned

- **PGO showed me where to look.** Its gain wasn't the layout of the code but one decision about
  the registers, and the diff of two annotates found it. One `cold_path` in the right branch did
  the same, five in the wrong ones did nothing.
- **A call in a branch the compiler thinks is common costs registers for the whole loop**, even
  when it never happens.
- **A misprediction costs more than the instructions to avoid it.** Computing a mask that is thrown
  away 4 times of 5 was much cheaper than guessing when to compute it.
- **Not every flag helps**: PGO on top of the hint and the alignment of loops were both slower.

## Next steps

1. **Names of 64 bytes and longer** (see TODO): with no `;` in a block the mask is 0. The rules of
   1BRC allow 100 bytes.
2. **What is on the critical path now**, with IPC 5.81 and almost no mispredictions: an annotate of
   the build without the branch.

## TODO

- `cargo test --release --bin david` after the change of section 9.
- Names of 64 bytes or longer break both the fast and the checked path: with no `;` in the block of
  64 bytes, `trailing_zeros` is 64 and `mask - 1` overflows. In the checked `next` it can read past
  the end of the map in release.
- The TODO of [Part 014](part014-zero-collisions.md#todo).
