# brrr

Learning Rust by working through the [One Billion Row Challenge](https://github.com/gunnarmorling/1brc),
following Jon Gjengset's ([@jonhoo](https://github.com/jonhoo)) stream
[*"One Billion Row Challenge"*](https://www.youtube.com/watch?v=tCY7p6dVAGE) and his
[`jonhoo/brrr`](https://github.com/jonhoo/brrr) repository. On top of that I measure how the
code works with the hardware: CPU, caches, memory and the SSD.

The repo holds two binaries side by side: `david` (my own code) and `jonhoo` (Jon's code,
lightly adapted, used as the reference).

📓 **The learning notes live in [`docs/`](docs/README.md).** Start with the
[Introduction](docs/intro.md), then [Part 001 — The first naive version](docs/part001-first-naive-version.md):

- [Goal](docs/intro.md#goal): the challenge and what I want to learn from it
- [Setup](docs/notes/setup-generating-the-input-file.md): generating the 100M and 1B input files
- [My machine](docs/notes/my-machine.md): the laptop all numbers come from
- [Measurements](docs/part001-first-naive-version.md#measurements): `david` vs `jonhoo`

## The parts

Wall time of `david` on the 1B file at the end of each part. Parts 001 – 011 are one thread on
my MacBook (Apple M4, 16 GB RAM), with the file read from the SSD. From Part 012 on, the 1B file
doesn't fit in the RAM of the laptop next to everything else, so the numbers are from an AWS
`r8a.2xlarge` (AMD Zen 5, 8 cores, 64 GB RAM) with the file in `tmpfs`, the way the original
challenge measured.

| Part | Topic | What's inside | 1B |
|---|---|---|---|
| [001](docs/part001-first-naive-version.md) | The first naive version | `BufReader`, `String` per line, `BTreeMap`, `f64`; 13.8 GB of memory and swapping on 1B | 266 s (Jon's: 107 s) |
| [002](docs/part002-just-poslishments.md) | Next steps from Part 001 | No more `String` per line, `or_insert` vs `or_insert_with`, the swapping gone | 108 s |
| [003](docs/part003-hashmap-bytes-and-lto.md) | HashMap, bytes and LTO | `HashMap` instead of `BTreeMap`, `get_mut` first, `Vec<u8>` keys, `from_utf8_unchecked`, `lto = "fat"` | 49 s |
| [004](docs/part004-mmap.md) | `mmap` | The file mapped instead of read, `MADV_WILLNEED` / `MADV_DONTNEED` on macOS, a helper thread that touches the pages ahead | 28 s |
| [005](docs/part005-parsing-temperature.md) | Parsing the temperature | Integers instead of `f64`, a parser without branches | 24.7 s |
| [006](docs/part006-finding-the-end-of-a-line.md) | Finding the end of a line | `memchr`, SWAR (8 bytes at a time), a SIMD iterator that finds the `;` and `\n` of several lines at once | 18.5 s |
| [007](docs/part007-hashing.md) | Hashing | SipHash vs my own hashers, counting collisions, the capacity of the `HashMap` | 13.6 s |
| [008](docs/part008-short-strings.md) | Short strings inline | Jon's `StrVec` (names inside the key) and a `u128` key, both slower, not kept | 13.6 s |
| [009](docs/part009-masked-loads-and-dtlb-misses.md) | Masked loads and dTLB misses | Why Jon's code is 4.6× slower on a Graviton: `load_or_default` without a masked load on ARM, AVX-512 on x86, dTLB misses on Zen 5 | (no change; on AWS Graviton3, Intel SPR, AMD Zen 5) |
| [010](docs/part010-build-settings-and-simd-name-comparison.md) | Build settings and SIMD name comparison | `codegen-units = 1`, `panic = "abort"`, the cleanup at the exit, comparing station names with SIMD instead of `memcmp` | 9.93 s |
| [011](docs/part011-ideas-from-other-solutions.md) | Ideas from other solutions | SWAR temperature parser (not kept), the exit in a child process (not kept), branches for min/max | 9.88 s |
| [012](docs/part012-threads-and-4kb-pages.md) | Threads, and what 4 KB pages cost them | 8 threads on equal chunks, scaling 1 – 10 threads, page walks and the exit with 4 KB pages, huge pages for `tmpfs`, how a few `eprintln!` changed hashbrown's inlining by 20 % | 1.36 s (8 threads, AWS) |
| [013](docs/part013-own-hash-table.md) | My own hash table | A floor before writing anything, an open table instead of hashbrown, `perf annotate` of `get_mut`, 16,384 slots, arrays of a fixed size | 0.809 s |
| [014](docs/part014-zero-collisions.md) | The hot loop | A hash without collisions, `#[inline(always)]` on `next`, a SWAR parser, the table on a 2 MB page, `target-cpu=znver5`, a key of 32 bytes | 0.499 s |
| [015](docs/part015-pgo.md) | PGO, one line, and the branch of the next block | PGO with `cargo-pgo`, what it changed in the assembly, the same with one `cold_path()`, the next block switched in with a `cmov` | **0.398 s** |
| [016](docs/part016-against-other-solutions.md) | Against other solutions | Six other solutions in C, C++, Java and Rust on the same instance, what each does differently, all of them in one `hyperfine` | (no change) |

Every part has a git tag with the code as it was at the end of that part, for example
`git checkout part007`.


## Highlights

What surprised me most, with links to the parts where it happened.

### `mmap` and pages

- **`mmap` instead of reading the file**: no `read` calls and no copy, the rows point straight into
  the file. The price is a page fault on the first touch of every page: 842,009 of them for the
  13.8 GB file on the Mac. [Part 004](docs/part004-mmap.md#1-using-mmap-on-macos)
- **`madvise` is only advice, and it can hurt.** `MADV_WILLNEED` on the whole file ran out of RAM
  and the kernel read pages again (47 s → 63 s); a helper thread that touches the pages ahead
  helped instead (37 s → 28 s). [Part 004, #2](docs/part004-mmap.md#2-madv_willneed-on-the-whole-file),
  [#4](docs/part004-mmap.md#4-a-helper-thread-that-touches-the-pages-ahead)
- **The threads weren't slow, the pages were.** With 4 KB pages 8 threads reached 87 – 89 % of the
  ideal, with 2 MB pages in `tmpfs` 99.5 % (1.42 s → 1.14 s).
  [Part 012, #5](docs/part012-threads-and-4kb-pages.md#5-where-the-13--goes),
  [#6](docs/part012-threads-and-4kb-pages.md#6-huge-pages-for-tmpfs)
- **The hash table on a 2 MB page** too: fewer misses of the TLB per lookup.
  [Part 014, #9](docs/part014-zero-collisions.md#9-the-slots-on-a-2-mb-page)

### SIMD

- **SIMD pays off only when it's used the right way.** The same idea came out from 6× slower to 2×
  faster; what decided it was one block of 64 bytes shared by the 4 – 5 rows in it (2.85 ns per row
  instead of 17 ns). [Part 006](docs/part006-finding-the-end-of-a-line.md#1-simd-pays-off-only-when-its-used-the-right-way)
- **`mask &= mask - 1` and `trailing_zeros()`**, one `blsr` and one `tzcnt`, are the bridge from a
  SIMD compare back to plain code. [Part 006, #4](docs/part006-finding-the-end-of-a-line.md#4-finding-the--and-the-n-of-several-lines-at-once-simd-iterator)
- **A masked load is one instruction with AVX-512 and up to 64 loads without it**: 1.8 ns or 33 ns
  per line on the same Intel CPU, only because of a flag of the compiler.
  [Part 009](docs/part009-masked-loads-and-dtlb-misses.md#6-summary)
- **`-C target-cpu`**: the default x86-64 target uses no AVX-512 even on a CPU that has it. Jon's
  code got 41 – 44 % faster with `native`, mine 10 % with `znver5`.
  [Part 009](docs/part009-masked-loads-and-dtlb-misses.md#4-jons-whole-program-on-x86),
  [Part 014, #11](docs/part014-zero-collisions.md#11--c-target-cpuznver5)
- **A key of 32 bytes in one register**: the whole name compared with one instruction instead of two
  `u64` and a `memcmp`, −8.6 %. [Part 014, #12](docs/part014-zero-collisions.md#12-a-key-of-32-bytes)

### SWAR

- **SIMD inside a plain `u64`**: 8 bytes at once without special instructions.
  [Part 006, #2](docs/part006-finding-the-end-of-a-line.md#2-finding-the-n-8-bytes-at-a-time-swar)
- **The temperature from one word of 8 bytes, without a branch**, and the position of the dot from
  it, so the end of the row isn't searched but computed: the dot + 4.
  [Part 014, #6](docs/part014-zero-collisions.md#6-a-swar-parser-of-the-temperature),
  [#19](docs/part014-zero-collisions.md#19-the-dot-in-bits)
- **The same parser was not worth it on one thread earlier**: what pays off depends on what the
  bottleneck is at the time. [Part 011, #1](docs/part011-ideas-from-other-solutions.md#1-parsing-the-temperature-from-8-bytes-at-once-swar-not-kept)

### Hashing and the table

- **SipHash is safe, and slow for this**; a hash with a folded multiply takes 8 bytes at a time.
  [Part 007](docs/part007-hashing.md#2-a-hash-with-a-folded-multiply-8-bytes-at-a-time)
- **A floor before writing anything**: replacing the lookup with an array by length took ten minutes
  and said what any table could give at most.
  [Part 013, #2](docs/part013-own-hash-table.md#2-a-floor-how-much-can-any-table-give)
- **My own table instead of hashbrown**: the lookup from 30.4 cycles per row over the floor to 11.0,
  1.36 s → 0.809 s. [Part 013](docs/part013-own-hash-table.md#8-summary)
- **A bigger table removed almost no instructions and 12 % of the cycles**: fewer collisions, fewer
  mispredictions. [Part 013, #6](docs/part013-own-hash-table.md#6-the-number-of-slots)
- **A multiplier with zero collisions on the 413 names**: only −1.4 %, the probing was already rare.
  [Part 014, #3](docs/part014-zero-collisions.md#3-searching-for-a-constant)

### PGO

- **PGO gave −6.6 % without a line of code**, and not by the layout: by the registers, 2 accesses to
  the stack per row instead of 11. [Part 015, #3](docs/part015-pgo.md#3-the-results-of-pgo),
  [#4](docs/part015-pgo.md#4-what-pgo-changed)
- **The cause was one branch**: a call of `bcmp` for names longer than 32 bytes, which the compiler
  took as common and spilled the state of the loop for. **One `std::hint::cold_path()` there did the
  same as PGO**, five in other places did nothing, and PGO on top was slower.
  [Part 015, #5](docs/part015-pgo.md#5-the-layout-by-hand-5--cold_path-no-gain),
  [#6](docs/part015-pgo.md#6-the-one-branch-that-matters),
  [#7](docs/part015-pgo.md#7-pgo-on-top-of-the-one-cold_path-worse)

### Branches and mispredictions

- **A parser without branches** was faster with almost the same instructions: fewer mispredictions,
  more instructions per cycle. [Part 005, #3](docs/part005-parsing-temperature.md#3-parsing-without-branches)
- **Work that is thrown away 4 times of 5 is cheaper than a guess.** The mask of the next block
  computed in advance on every row and switched in with two `cmov`s: mispredictions 0.111 → 0.0001
  per row, cycles 16.33 → 12.75 (−22 %), with 10 instructions more.
  [Part 015, #9](docs/part015-pgo.md#9-the-next-block-without-a-branch)

### Measuring

- **Count all four: cycles, instructions, branches, mispredictions.** Inlining removed 9 % of the
  instructions and 3 % of the cycles; a bigger table did the opposite.
  [Part 013](docs/part013-own-hash-table.md#8-summary)
- **`perf annotate` shows what the source doesn't**: calls, bounds checks, spills, three copies of
  a loop. [Part 013, #4](docs/part013-own-hash-table.md#4-reading-get_mut-in-perf-annotate),
  [Part 015, #4](docs/part015-pgo.md#4-what-pgo-changed)
- **Top-down analysis** says whether a row waits for the frontend, a misprediction or memory.
  [Part 013, #1](docs/part013-own-hash-table.md#1-where-hashbrown-loses-top-down-and-branches-on-zen-5),
  [Part 014, #8](docs/part014-zero-collisions.md#8-where-a-row-waits-top-down-again)
- **Inlining is fragile**: whether hashbrown's lookup got inlined changed the time by 20 %, and a few
  `eprintln!` outside the loop decided it.
  [Part 012, #7](docs/part012-threads-and-4kb-pages.md#7-the-same-code-a-different-inlining)
- **A micro-benchmark is not the program**: a load 94 % faster made the whole program 41 % faster.
  [Part 009](docs/part009-masked-loads-and-dtlb-misses.md#6-summary)
- **The compiler is often smarter than the source**: `or_insert` and `or_insert_with` gave the same
  assembly. [Part 002](docs/part002-just-poslishments.md#1-arguments-are-evaluated-before-the-call-or_insert-vs-or_insert_with)

## Against other solutions

All of them on the same AWS `r8a.2xlarge` (Zen 5, 8 cores), the 1B file in `tmpfs`, in one run of
`hyperfine`, measured the way the official 1BRC did: 5 runs, the fastest and the slowest dropped,
the mean of the other three. [Part 016](docs/part016-against-other-solutions.md#9-side-by-side)

| 1B, 8 threads | Language | Time | Relative |
|---|---|---|---|
| [austindonisan](docs/part016-against-other-solutions.md#1-austindonisan-c-0311-s) | C | **0.311 s** | 1.00 |
| [**My brrr**](docs/part016-against-other-solutions.md#2-my-brrr-rust-0398-s) | **Rust** | **0.398 s** | 1.28 |
| [Ragnar Groot Koerkamp](docs/part016-against-other-solutions.md#3-ragnar-groot-koerkamp-rust-0460-s-16-threads), 16 threads | Rust | 0.460 s | 1.49 |
| [thomaswue](docs/part016-against-other-solutions.md#4-thomaswue-java-0514-s), the winner of 1BRC | Java | 0.514 s | 1.65 |
| [lehuyduc](docs/part016-against-other-solutions.md#5-lehuyduc-c-0712-s) | C++ | 0.712 s | 2.29 |
| [barr-israel](docs/part016-against-other-solutions.md#6-barr-israel-rust-0730-s), `compliant_multi_thread` | Rust | 0.730 s | 2.36 |
| [Jon's brrr](docs/part016-against-other-solutions.md#7-jons-brrr-rust-1221-s), written live on the stream, not for 1BRC | Rust | 1.221 s | 3.93 |

From 266 s on the laptop in Part 001 to 0.398 s: the fastest Rust solution I measured, and 23 %
ahead of the winner of 1BRC on the same machine. Only austindonisan's C is faster, with 8 rows at
once in the lanes of AVX2.

## Quick start

The 1M-row input file is committed, so this works right after cloning:

```sh
cargo build --release
./target/release/david  input/1M_measurements.txt 8
./target/release/jonhoo input/1M_measurements.txt
```

The second argument of `david` is the number of threads.
