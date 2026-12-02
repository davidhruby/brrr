# Part 016 — Against other solutions

**Dates:** 2026-11-25 –
**Video progress:** the end of the stream, [10:33:47](https://www.youtube.com/watch?v=tCY7p6dVAGE&t=38027s), when this part was published
**Code:** git tag [`part016`](https://github.com/davidhruby/brrr/tree/part016). To get the code exactly as it was for this part: `git checkout part016`

New here? Start with the [Introduction](intro.md).

## The comparison

My brrr at the end of [Part 015](part015-pgo.md) against six other solutions, on the same instance
and the same file, in the order of their wall time, and what they do differently:
[austindonisan/1brc](https://github.com/austindonisan/1brc) in C (#1), my brrr (#2),
[RagnarGrootKoerkamp/1brc](https://github.com/RagnarGrootKoerkamp/1brc) (#3),
thomaswue in Java (#4),
[lehuyduc/1brc-simd](https://github.com/lehuyduc/1brc-simd) in C++ (#5),
[barr-israel/1brc](https://github.com/barr-israel/1brc) (#6) and Jon's own
[jonhoo/brrr](https://github.com/jonhoo/brrr) from the stream (#7). Then the ideas from them I
tried in my brrr, on the code of [Part 014](part014-zero-collisions.md) (#8), and all of them side by
side (#9).

Measured as in Part 014: the 1B file in `tmpfs` with 2 MB pages, `perf stat` on one thread divided
by 10⁹ for the numbers per row. **The wall time as the official 1BRC measured it**: all of them in
one run of `hyperfine` (#9), 5 runs each, the fastest and the slowest dropped, the mean of the
other three. **Only a solution with the right output counts.**

### 1. austindonisan (C), 0.311 s

[austindonisan/1brc](https://github.com/austindonisan/1brc), C with AVX2 by hand.

- **SIMD across rows, not inside one row.** My brrr uses SIMD for one row at a time (the mask of `;`
  of 64 bytes, the key of 32 bytes). austindonisan splits the chunk of a process into 8 parts and
  takes one row from each per step, each row in one lane of a register of 256 bits: one instruction
  does the same step for 8 rows. Half the instructions of my brrr per row (35.41 against 74.06) and a
  fifth of the branches (1.44 against 7.01).
- **No mask of a block and no search of `\n`.** The `;` is found in a load of 32 bytes from the
  start of the row, like Ragnar; the end of the row follows from the shape of the temperature.
  My brrr keeps a mask of `;` of a block of 64 bytes and switches to the next block with a `cmov`.
- **The temperature of 8 rows at once**: `maddubs` and `madd` on the digits, the sign with
  `_mm256_sign_epi32`, no branch. My brrr parses one word of 8 bytes with SWAR.
- **The hash from the first 8 bytes of the name**, for 8 names at once. My brrr hashes the key of 32
  bytes with a constant tuned to zero collisions.
- **The table is about the same**: a name of up to 31 bytes in a slot of 32 bytes, compared with
  one `xor` and `vptest`, the longer names in a table of their own.
- **Min, max, sum and count without a branch**: the sum and the count packed into one `i64`, one
  add; the minimum and the maximum as one `min` of (min, −max); 8 copies of the statistics per
  station, one per lane, added up at the end. My brrr has a compare and a branch for a new minimum
  and maximum.
- **Processes, not threads**, forked in a tree and pinned to one core each; the result comes back
  through shared memory, and the first process exits before the others end.
- **The file on 4 KB pages** (210,991 page faults), the tables on huge pages, a `prefetch` of each
  lane 127 bytes ahead. My brrr has the file on 2 MB pages.

### 2. My brrr (Rust), 0.398 s

This repo at the end of [Part 015](part015-pgo.md), the reference for the others:

- `mmap` of the file in `tmpfs` with 2 MB pages, `MADV_WILLNEED`; 8 threads, one equal chunk each,
  no fork.
- Per row: the `;` from a mask of a block of 64 bytes (`tzcnt`, `blsr`), the next block switched
  in with a `cmov`; the temperature from one word of 8 bytes with SWAR.
- Its own table: a key of the first 32 bytes of the name, a hash with a constant tuned to zero
  collisions on the data, a slot found with one compare of 32 bytes; a longer name also compared in
  full.
- Min and max with a compare each, the sum and the count apart.

### 3. Ragnar Groot Koerkamp (Rust), 0.460 s (16 threads)

[RagnarGrootKoerkamp/1brc](https://github.com/RagnarGrootKoerkamp/1brc), from January 2024,
[blog post](https://curiouscoding.nl/posts/1brc).

- **It never compares the name.** A perfect hash (`ptr_hash`) of the first and the last 8 bytes,
  built from the cities in the first 4 MB of the file, gives the index; a name that wasn't there,
  or two names with the same first and last 8 bytes, go to another station without an error. Its
  README assumes lines of at most 33 bytes and cities uniformly random. My brrr compares every name.
- **No mask of a block**: every row finds its `;` and its `\n` with a load of 32 bytes from where
  the row before ended, so no branch of the next block.
- **Four streams in one thread**: the chunk in four parts, a row of each per step, written out by
  a macro with four sets of variables; the chain from one row to the next is hidden behind them.
- **No sign in the parser**: a negative temperature goes to a station of its own, the name with the
  `;` (`Abha;`).
- **The sum as three fields of 21 bits**, the tenths, the ones and the tens of the digits, put
  there by `_pdep_u64`. A field overflows after ~233,000 rows of one station in one thread, and the
  1B file has ~302,000 per thread with 8 threads: **with 8 threads, and with 1, the averages are
  wrong** (Abha `-34.5/2.2/69.7` with 8). It fits from 11 threads on, so it's measured with 16.

### 4. thomaswue (Java), 0.514 s

The winner of 1BRC: Thomas Würthinger, with merykitty and mukel, in Java compiled by GraalVM
`native-image`, measured in [Part 014, change #15](part014-zero-collisions.md#15-against-the-winner).

- **No SIMD blocks**: every row loads the first 16 bytes of its name as two words and finds the `;`
  in them with SWAR, without a branch; only names longer than 16 bytes take one.
- **Three scanners per thread** interleave the chain from one row to the next.
- **Segments of 2 MB from an atomic counter**, where my brrr gives every thread one equal chunk.
- **More instructions per row than my brrr** (103.57), at 5.71 per cycle.
- **It starts itself again as a subprocess**, which does the work, and the parent exits as soon as
  it has the result.
- Its counters are of all 8 threads, not of 1 as for the others.

### 5. lehuyduc (C++), 0.712 s

[lehuyduc/1brc-simd](https://github.com/lehuyduc/1brc-simd), C++ with AVX2, 0.145 s in
[discussion #138](https://github.com/gunnarmorling/1brc/discussions/138) on another machine with
more threads.

- **Two interleaved streams per thread**, one equal chunk per thread, no pinning.
- **A table of 131,072 slots of 64 bytes per thread**, on 4 KB pages, a multiplicative hash of the
  bytes of the name; a fast path for names of up to 16 bytes, the names compared.
- **The file without `madvise`**, `MAP_SHARED`, the pages faulted in while parsing.
- **The number of threads is fixed when compiling**; it forks, and the child signals the parent
  when the result is written.
- **2.75 instructions per cycle**: fewer instructions per row than my brrr (67.44), twice the cycles.
  Not the pages (8,893 page faults, 32,691 dTLB misses) and not the threads (7.7× from 1 to 8);
  ~3 – 5 cycles are the mispredictions (0.105 per row), the rest I haven't measured.

### 6. barr-israel (Rust), 0.730 s

[barr-israel/1brc](https://github.com/barr-israel/1brc), `compliant_multi_thread.rs`, its fastest
step that follows the rules.

- **`FxHashMap` of `rustc-hash`**, a key of a pointer into the map and a length, a hash of the
  first 4 bytes, the name compared with AVX2; where my brrr was before its own table in Part 013.
- **Per row one load of 32 bytes** and two compares, for `;` and for `\n`; no mask of a block kept.
- **The temperature from a table of 65,536 values**, the index from `_pext_u32` of 4 bytes; a
  branch for the sign.
- **`rayon` with 16 chunks per thread**, the maps merged by its `reduce`.
- **It forks**: the child does the work and writes the result to a pipe.
- **Two possible bugs in my reading, not tested**: a `\n` 32 or more bytes after the start of the
  row is not looked for in the next 32 bytes, and two different names of exactly 32 bytes could
  compare equal (`1 << 32` of a `u32`). Its output on the default data is right.

### 7. Jon's brrr (Rust), 1.221 s

Jon's solution from the stream, [jonhoo/brrr](https://github.com/jonhoo/brrr). **Jon didn't
compete in 1BRC.** He wrote it live on [his YouTube stream](https://www.youtube.com/watch?v=tCY7p6dVAGE),
explaining every step, and stopped where the stream ended; the solutions above were tuned for weeks
for the fastest time. That stream is what this whole series follows, and without it there would be
no series and no brrr of mine. Thank you, Jon.

- **`std::collections::HashMap`** with its own hasher of the first 4 bytes of the name, a key of 16
  bytes with a short name inline and a longer one in a `Box`. My brrr has its own table.
- **Per row a search of `\n`** with SIMD of 32 bytes, then **the `;` backwards** from the end of the
  line byte by byte.
- **The temperature** with `select_unpredictable`, no SWAR.
- **`MADV_SEQUENTIAL`, 4 KB pages**, the threads from `available_parallelism()`, no fork.
- About where my brrr was at the end of [Part 012](part012-threads-and-4kb-pages.md) (47.74 cycles,
  0.545 mispredictions); its output not compared yet.

### 8. What I tried from them, kept nothing

All of them in my brrr, the table and the key as in Part 014, measured with the output compared
(`cmp`) where the counters are given:

| Experiment | Cycles | Instructions | Mispredicted | 8 threads |
|---|---|---|---|---|
| My brrr (Part 014) | 17.60 | 74.5 | 0.111 | 0.497 – 0.499 s |
| Rows from their start, 2 streams | 17.63 | 71.6 | **0.0002** | 0.504 – 0.505 s |
| Rows from their start, 4 streams | **17.01** | 71.6 | **0.0002** | 0.486 – 0.490 s |
| Batches of the positions of `\n`, the temperature from the end | | | | **0.476 – 0.477 s** |
| Two masks per load of 128 bytes, the second switched in with a `cmov` | | | | 0.493 s |
| A thread that touches the pages of the file ahead of the others | | | | no change |

- **Rows from their start** (Ragnar's way): every row loads 32 bytes from its start, finds the `;`
  in them and builds the key from the same register; the next row starts after the temperature.
  The streams are written out (`at_0`, `at_1`, …, the body of a row as a macro), no arrays: the
  instructions are the same with 2 and with 4, so no spills. **The mispredictions are gone, as with
  Ragnar, but with 2 streams the cycles stay**, the CPU waits instead (instructions per cycle
  4.06), and with 4 they're down by 0.59. The chain from row to row is longer than two rows of
  work. Something else stays: 4.21 instructions per cycle against Ragnar's 4.63, and I didn't
  measure what.
- **Batches**: the positions of the `\n` of 64 bytes with one
  `_mm512_maskz_compress_epi8`, the first 8 widened to `u64` and stored at once, 256 rows per
  batch; a row from the `\n` before it to its own, the temperature read from its end with
  `_pext_u32` and a table of 4,096 values. No branch of the next block and no chain from row to
  row, since both ends of a row come from the batch. The best of them, −23 ms. One trap: for `d.d`
  the byte before the tens is the last byte of the name, so a name that ends with `-` must not
  make its temperature negative.
- **Two masks**: the branch of the next block once per 128 bytes, the switch to the second mask
  with `std::hint::select_unpredictable`.
- **The thread for the page faults**: with 2 MB pages the file has ~6,900 of them, ~10 ms of
  `sys` for all 8 threads together, so there's little to take, and the extra thread takes one of
  the 8 cores.

**I kept none of them.** The streams and the batches make `one` and the iterator much longer and
harder to read (the four streams ~110 lines, the batches as many, with `std::arch` and a second
version for the Mac), for 11 to 23 ms, 2 to 5 %.

### 9. Side by side

All seven in one run of `hyperfine` on 2026-11-30, the way the official 1BRC measured: 5 runs
each after 1 warm-up, the fastest and the slowest dropped, the mean of the other three.

| 1B, 8 threads | **1BRC time** | The 5 runs, sorted | Mean ± σ (`hyperfine`) | Relative |
|---|---|---|---|---|
| **austindonisan (C)** | **0.311 s** | 0.310, 0.311, 0.311, 0.311, 0.312 | 310.8 ± 0.6 ms | **1.00** |
| My brrr (Rust) | 0.398 s | 0.397, 0.398, 0.398, 0.398, 0.399 | 398.0 ± 0.4 ms | 1.28 |
| Ragnar (Rust), 16 threads | 0.460 s | 0.455, 0.455, 0.461, 0.464, 0.478 | 462.5 ± 9.2 ms | 1.49 |
| thomaswue (Java) | 0.514 s | 0.514, 0.514, 0.514, 0.514, 0.515 | 514.4 ± 0.5 ms | 1.65 |
| lehuyduc (C++) | 0.712 s | 0.710, 0.711, 0.712, 0.713, 0.719 | 712.9 ± 3.5 ms | 2.29 |
| barr-israel (Rust), `compliant_multi_thread` | 0.730 s | 0.726, 0.727, 0.730, 0.732, 0.750 | 733.0 ± 9.8 ms | 2.36 |
| Jon's brrr (Rust), written live on the stream, not for 1BRC | 1.221 s | 1.219, 1.221, 1.221, 1.221, 1.221 | 1220.7 ± 1.0 ms | 3.93 |

- **The times are the same as the single runs before**, within a few ms: the order didn't change,
  and the spread of most is under 1 %.
- **Ragnar and barr-israel spread the most** (σ 9 – 10 ms): Ragnar runs 16 threads on 8 cores,
  barr-israel hands out its chunks with `rayon`.
- **thomaswue and my brrr are the steadiest**, σ under 0.5 ms.

Per row, `perf stat` with 1 thread divided by 10⁹ (thomaswue: all 8 threads), and whether the
output is right for any valid file:

| 1B, the same instance | Cycles | Instructions | Branches | Mispredicted | IPC | Follows the rules |
|---|---|---|---|---|---|---|
| **austindonisan (C)** | **10.59** | **35.41** | **1.44** | 0.0046 | 3.34 | **yes** |
| My brrr (Part 015) | 12.75 | 74.06 | 7.01 | **0.000117** | **5.81** | yes |
| Ragnar | 14.32 | 66.3 | 4.80 | 0.00085 | 4.63 | no: with 8 threads the averages are wrong |
| My brrr (Part 014) | 17.60 | 74.5 | 6.79 | 0.111 | 4.23 | yes |
| thomaswue (Java) | 18.14 (all 8 threads) | 103.57 | 7.58 | 0.030 | 5.71 | yes |
| lehuyduc (C++) | 24.52 | 67.44 | 6.47 | 0.105 | 2.75 | yes |
| barr-israel, `compliant_multi_thread` | 25.53 | 101.1 | 12.43 | 0.130 | 3.96 | yes |
| Jon's brrr | 42.83 | 140.0 | 17.30 | 0.364 | 3.27 | yes |

The outputs compared with `cmp` (Ragnar with 8 threads wrong, Jon's brrr not yet).

Of the solutions that give the right result for any file, austindonisan's is the fastest on this
instance, 1.28× faster than my brrr, with half its instructions per row. My brrr is the fastest in Rust,
and ahead of the winner of 1BRC, thomaswue, by 23 %. With the code of Part 014 Ragnar's was faster
than my brrr: it skips the comparison of the name and has no branch of the next block. In my brrr
removing that branch cost more code than it gave, until the two `cmov`s of
[Part 015](part015-pgo.md#9-the-next-block-without-a-branch).

## How I ran them

On the same instance, the 1B file on the RAM disk; the outputs compared with
`/home/ubuntu/output-hashbrown.txt`. Each built as below, then all of them in one `hyperfine`, from
a directory with a link to the file as `measurements.txt`, which barr-israel, Jon and thomaswue
read from the current directory:

```sh
sudo apt install hyperfine
mkdir -p /home/ubuntu/bench
ln -s /mnt/ramdisk/1B_measurements.txt /home/ubuntu/bench/measurements.txt
cd /home/ubuntu/bench
hyperfine -N --warmup 1 --runs 5 \
  --export-json /home/ubuntu/bench/all.json --export-markdown /home/ubuntu/bench/all.md \
  -n austindonisan '/home/ubuntu/austindonisan-1brc/1brc /mnt/ramdisk/1B_measurements.txt 8' \
  -n brrr '/home/ubuntu/brrr/target/release/david /mnt/ramdisk/1B_measurements.txt 8' \
  -n ragnar-16 '/home/ubuntu/ragnar-1brc/target/release/one-billion-row-challenge /mnt/ramdisk/1B_measurements.txt -j 16' \
  -n thomaswue '/home/ubuntu/1brc/target/CalculateAverage_thomaswue_image' \
  -n lehuyduc '/home/ubuntu/lehuyduc-1brc/main /mnt/ramdisk/1B_measurements.txt' \
  -n barr-israel '/home/ubuntu/barr-1brc/target/max/one-billion-row-challange 8' \
  -n jonhoo '/home/ubuntu/jon-brrr/target/release/brrr'
python3 -c "import json; d=json.load(open('/home/ubuntu/bench/all.json')); [print(r['command'], round(sum(sorted(r['times'])[1:-1])/(len(r['times'])-2), 3), [round(t,3) for t in sorted(r['times'])]) for r in d['results']]"
```

`-N` runs the programs without a shell, so its start isn't in the time. `hyperfine` waits for the
process it started, as `time` does: the solutions that fork have the end of their children outside
of the time, as they had in 1BRC. The last line is the time of 1BRC: the mean of the 5 runs
without the fastest and the slowest.

**austindonisan.** Its README recommends `clang-17` (GCC ~15 % slower); here the `clang` 18.1.3 of
Ubuntu. The counters are of a copy with `UNMAP true`, which waits for its children, 1 worker, `sys`
included; with it 8 workers take 0.315 – 0.316 s.

```sh
sudo apt install clang
git clone https://github.com/austindonisan/1brc.git /home/ubuntu/austindonisan-1brc
cd /home/ubuntu/austindonisan-1brc
clang 1brc.c -std=c17 -march=native -mtune=native -Ofast -o 1brc
time /home/ubuntu/austindonisan-1brc/1brc /mnt/ramdisk/1B_measurements.txt 8 > /home/ubuntu/austindonisan-output.txt
sed 's/#define UNMAP false/#define UNMAP true/' /home/ubuntu/austindonisan-1brc/1brc.c > /home/ubuntu/austindonisan-1brc/1brc-wait.c
clang 1brc-wait.c -std=c17 -march=native -mtune=native -Ofast -o 1brc-wait
sudo LC_NUMERIC=en_US.UTF-8 perf stat -e cycles,instructions,branches,branch-misses /home/ubuntu/austindonisan-1brc/1brc-wait /mnt/ramdisk/1B_measurements.txt 1 > /dev/null
```

Its output, like lehuyduc's, is `{Abha=…, Abidjan=…}` on one line. Split at a `, ` after a digit
only, since a value always ends with one and `Washington, D.C.` has a `, ` in its name:

```sh
perl -pe 's/^\{//; s/\}$//; s/(\d), /$1\n/g' /home/ubuntu/austindonisan-output.txt > /home/ubuntu/austindonisan-output-lines.txt
cmp /home/ubuntu/austindonisan-output-lines.txt /home/ubuntu/output-hashbrown.txt
```

**My brrr.**

```sh
cd /home/ubuntu/brrr
cargo build --release --bin david
time /home/ubuntu/brrr/target/release/david /mnt/ramdisk/1B_measurements.txt 8 > /dev/null
```

**Ragnar.** It needs a nightly of its time: with today's one `common_traits` 0.10.2, through
`ptr_hash`, imports both its own trait `Atomic` and `core::sync::atomic::*`, which has a type
`Atomic` now. It has no `target-cpu` of its own, so it's built for this CPU too, and prints the
results only with `--print`.

```sh
git clone https://github.com/RagnarGrootKoerkamp/1brc.git /home/ubuntu/ragnar-1brc
cd /home/ubuntu/ragnar-1brc
rustup toolchain install nightly-2024-02-01
RUSTFLAGS="-C target-cpu=native" cargo +nightly-2024-02-01 build --release
./target/release/one-billion-row-challenge /mnt/ramdisk/1B_measurements.txt -j 16 --print
```

**thomaswue.** As in [Part 014, change #15](part014-zero-collisions.md#15-against-the-winner):
Oracle GraalVM `21.0.0.0-graal` (the `21.0.2-graal` of its `prepare_thomaswue.sh` is no longer in
SDKMAN), `zlib1g-dev` to link, and `-march=x86-64-v4`, since with `-march=native` the image didn't
start on this CPU.

**lehuyduc.** The command of its `run.sh`; the counters from a build with `-DN_THREADS_PARAM=1
-DN_CORES_PARAM=1`. It writes `result.txt`, converted as above.

```sh
git clone https://github.com/lehuyduc/1brc-simd.git /home/ubuntu/lehuyduc-1brc
cd /home/ubuntu/lehuyduc-1brc
g++ -o main main.cpp -O3 -std=c++17 -march=native -m64 -lpthread -DN_THREADS_PARAM=8 -DN_CORES_PARAM=8 -g
time /home/ubuntu/lehuyduc-1brc/main /mnt/ramdisk/1B_measurements.txt
```

**barr-israel.** A profile `max` (`lto = true`, `codegen-units = 1`, `panic = "abort"`) and
`-Ctarget-cpu=native`; `measurements.txt` from the current directory, the threads as the only
argument. Its `main.rs` runs another step, so `use crate::latest::run;` and `mod latest;` become
`use crate::compliant_multi_thread::run;` and `mod compliant_multi_thread;`.

```sh
git clone https://github.com/barr-israel/1brc.git /home/ubuntu/barr-1brc
cd /home/ubuntu/barr-1brc
cargo build --profile max
ln -s /mnt/ramdisk/1B_measurements.txt /home/ubuntu/barr-1brc/measurements.txt
time ./target/max/one-billion-row-challange 8 > /dev/null
```

**Jon's brrr.** Its `main` as of 2026-11-15, nightly, `-Ctarget-cpu=native`, `measurements.txt`
from the current directory, the threads from `available_parallelism()`; 1 thread for `perf stat`
with `taskset -c 0`.

```sh
git clone https://github.com/jonhoo/brrr.git /home/ubuntu/jon-brrr
cd /home/ubuntu/jon-brrr
cargo build --release
ln -s /mnt/ramdisk/1B_measurements.txt /home/ubuntu/jon-brrr/measurements.txt
time ./target/release/brrr > /dev/null
```