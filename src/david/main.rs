#![feature(portable_simd)]

// this challenge has a rule that all code has to be in one file
use std::{env, thread};
use std::collections::BTreeMap;
use std::fs::File;
use std::hash::{Hash, Hasher};
use std::os::fd::AsRawFd;
use std::simd::{u8x16, u8x32, u8x64};
use std::simd::prelude::SimdPartialEq;
use std::simd::cmp::SimdPartialOrd;
use std::sync::mpsc;

#[derive(Debug, Clone, Copy)]
pub struct MeasurementStats {
    min: i16,
    max: i16,
    sum: i64,
    count: u32
}

impl MeasurementStats {
    pub fn update(&mut self, measurement: i16) {
        if measurement < self.min {
            self.min = measurement;
        }
        if measurement > self.max {
            self.max = measurement;
        }
        self.sum += i64::from(measurement);
        self.count += 1;
    }

    pub fn update_stats(&mut self, measurement_stats: &MeasurementStats) {
        if measurement_stats.min < self.min {
            self.min = measurement_stats.min;
        }
        if measurement_stats.max > self.max {
            self.max = measurement_stats.max;
        }
        self.sum += measurement_stats.sum;
        self.count += measurement_stats.count;
    }
}

impl Default for MeasurementStats {
    fn default() -> Self {
        MeasurementStats {
            min: i16::MAX,
            max: i16::MIN,
            sum: 0,
            count: 0
        }
    }
}

#[inline(always)]
pub fn dot_index(temperature: &[u8]) -> u8 {
    let temperature_in_number = u32::from_le_bytes(temperature[..4].try_into().unwrap());
    let masked = !temperature_in_number & 0b00010000_00010000_00010000_00000000u32;
    let trailing_zeros = masked.trailing_zeros() as u8;
    trailing_zeros / 8
}

// if 4th bit is 0 it's negative because otherwise it's number from 0 to 9 and those have 4th bit 1
// return -1 for minus on first byt and 0 for everything else
#[inline(always)]
pub fn positive_or_negative(temperature: &[u8]) -> i8 {
    ((!temperature[0] as i8) << 3) >> 7
}

pub fn parse_temperature_swar_with_dot_index(input: &[u8]) -> (i16, usize) {
    let word = if input.len() >= 8 {
        u64::from_le_bytes(input[..8].try_into().unwrap())
    } else {
        let mut helper_array = [0u8; 8];
        helper_array[..input.len()].copy_from_slice(input);
        u64::from_le_bytes(helper_array)
    };
    parse_temperature_word(word)
}

// the 8 bytes from the start of the temperature, already loaded
#[inline(always)]
pub fn parse_temperature_word(word: u64) -> (i16, usize) {
    // 12, 20 or 28: bit 4 of the byte of the dot
    let dot_bits = (!word & 0x1010_1000).trailing_zeros();
    let dot_index = (dot_bits / 8) as usize;
    let sign =  ((!word << 59) as i64) >> 63;
    let without_sign = word & !((sign as u64) & 0xFF);
    // 8 * (3 - dot_index) is 28 - dot_bits, one subtraction
    let aligned = without_sign << (28 - dot_bits);
    let digits = aligned & 0x0F_000F_0F00;
    let value = (digits.wrapping_mul(0x640A_0001) >> 32) & 0x3FF;
    let temperature = ((value as i64 ^ sign) - sign) as i16;
    (temperature, dot_index)
}

pub struct StationTemperatureIterator<'a>{
    map: &'a [u8],
    at: usize,
    block_start: usize,
    delimiter_bit_mask: u64,
    // next_fast only: the mask of ';' of the block after block_start, computed in advance
    next_delimiter_bit_mask: u64
}

impl <'a> StationTemperatureIterator<'a> {
    pub fn new(map: &'a [u8]) -> StationTemperatureIterator<'a> {
        Self {
            map,
            at: 0,
            block_start: 0,
            delimiter_bit_mask: 0,
            next_delimiter_bit_mask: 0
        }
    }
}

// process_chunk(): the rows of a chunk until this many bytes before its end go through next_fast. The ';'
// of a row is at most MAX_NAME_LEN bytes after at, its block starts at most 64 bytes before it, and
// the mask of the block after the next one is read 128 bytes after that start: within at + 320
const FAST_MARGIN: usize = MAX_NAME_LEN + 192;

impl <'a> StationTemperatureIterator<'a> {
    // next without the checks of the end of the chunk, only while at + FAST_MARGIN <= map.len()
    #[inline(always)]
    fn next_fast(&mut self) -> (StationName<'a>, i16) {
        if self.delimiter_bit_mask == 0 {
            // at the start of the chunk, and when the next block had no ';' either
            self.block_start = self.at;
            self.delimiter_bit_mask = self.delimiter_mask_at(self.at);
            self.next_delimiter_bit_mask = self.delimiter_mask_at(self.at + 64);
        }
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
        // SAFETY: process_chunk() calls next_fast only while at + FAST_MARGIN < map.len(), so at is in the map
        let station_name = StationName{ rest: unsafe { self.map.get_unchecked(self.at..) }, len: delimiter - self.at};
        // SAFETY: block_start < at + 64 (it is at, or the block after the one of the ';' of the row
        // before, which ended before at), so delimiter < block_start + 64 < at + 128, and the 8
        // bytes from delimiter + 1 end before at + 137 < at + FAST_MARGIN < map.len()
        let word = unsafe { std::ptr::read_unaligned(self.map.as_ptr().add(delimiter + 1) as *const u64) };
        let (parsed_temperature, dot_index) = parse_temperature_word(u64::from_le(word));
        self.at = delimiter + dot_index + 4;
        (station_name, parsed_temperature)
    }

    // the mask of ';' of the 64 bytes from index, without a check: index + 64 <= map.len()
    #[inline(always)]
    fn delimiter_mask_at(&self, index: usize) -> u64 {
        const DELIMITER: u8x64 = u8x64::splat(b';');
        // SAFETY: next_fast calls it with index < at + 192 (at + 64 for a new block, block_start + 64
        // < at + 128 + 64 for the block after the next one), so index + 64 < at + 256 < map.len()
        let block = unsafe { std::ptr::read_unaligned(self.map.as_ptr().add(index) as *const u8x64) };
        DELIMITER.simd_eq(block).to_bitmask()
    }
}

impl <'a> Iterator for StationTemperatureIterator<'a> {
    type Item = (StationName<'a>, i16);

    #[inline(always)]
    fn next(&mut self) -> Option<Self::Item> {
        const SIZE_64: usize = 64;
        const DELIMITER: u8x64 = u8x64::splat(b';');

        if self.at >= self.map.len() {
            return None;
        }

        if self.delimiter_bit_mask == 0 {
            self.block_start = self.at;
            let simd_value = if self.at + SIZE_64 <= self.map.len() {
                u8x64::from_slice(&self.map[self.at..self.at + SIZE_64])
            } else {
                u8x64::load_or_default(&self.map[self.at..self.map.len()])
            };
            let del_eq = DELIMITER.simd_eq(simd_value);
            self.delimiter_bit_mask = del_eq.to_bitmask();
        }
        let delimiter_index = self.delimiter_bit_mask.trailing_zeros() as usize;
        self.delimiter_bit_mask &= self.delimiter_bit_mask - 1;
        let delimiter = self.block_start + delimiter_index;
        let station_name = StationName{ rest: &self.map[self.at..], len: delimiter - self.at};
        // SAFETY: the ';' was found in the map (at the end of the chunk the mask has bits only for
        // its bytes), so delimiter < len and delimiter + 1 <= len. Only if the ';' is within 64 bytes
        // of at: with no ';' in the block the mask is 0 and delimiter is at + 64, maybe past the end
        let temperature = unsafe { self.map.get_unchecked(delimiter + 1..) };
        let (parsed_temperature, dot_index) = parse_temperature_swar_with_dot_index(temperature);
        self.at = delimiter + dot_index + 4;
        Some((station_name, parsed_temperature))
    }
}

impl Hash for StationName<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.rest[..self.len].hash(state);
    }
}

#[derive(Clone, Copy)]
pub struct StationName<'a> {
    pub rest: &'a [u8],
    pub len: usize,
}

impl<'a> StationName<'a> {
    pub fn as_bytes(&self) -> &'a [u8] {
        &self.rest[..self.len]
    }
}

const fn indices<const N: usize>() -> [u8; N] {
    let mut indicies = [0u8; N];
    let mut i = 0;
    while i < N {
        indicies[i] = i as u8;
        i += 1;
    }
    indicies
}

const SIMD_INDICES_16: u8x16 = u8x16::from_array(indices::<16usize>());
impl PartialEq for StationName<'_> {
    fn eq(&self, other: &Self) -> bool {
        if self.len != other.len {
            false
        } else {
            if self.len <= 16 && self.rest.len() >= 16 && other.rest.len() >= 16 {
                let indices = u8x16::splat(self.len as u8);
                let valid = SIMD_INDICES_16.simd_lt(indices);
                let a = u8x16::from_slice(self.rest);
                let b = u8x16::from_slice(other.rest);
                let equal = a.simd_eq(b);
                (equal | !valid).all()
            } else {
                self.rest[..self.len] == other.rest[..other.len]
            }
        }
    }
}

impl Eq for StationName<'_> {}

#[inline(always)]
fn process_chunk(map: &[u8]) -> Vec<(&[u8], MeasurementStats)> {
    let mut stats = StationTable::new();
    let mut rows = StationTemperatureIterator::new(map);
    // all rows but the last ~320 bytes of the chunk without the checks of its end
    let fast_end = map.len().saturating_sub(FAST_MARGIN);
    while rows.at < fast_end {
        let (station, temperature) = rows.next_fast();
        stats.get_mut_fast(station).update(temperature);
    }
    // the last rows with them
    for (station, temperature) in rows {
        stats.get_mut(station).update(temperature);
    }
    stats.into_entries()
}

fn find_new_line(bytes: &[u8]) -> Option<usize> {
    const NEW_LINES: u64 = u64::from_ne_bytes([b'\n'; 8]);
    const ONES: u64 = 0x0101_0101_0101_0101;
    const HIGH_BITS: u64 = 0x8080_8080_8080_8080;

    let mut i = 0;
    while i + 8 <= bytes.len() {
        // first byte in memory is the lowest byte of the number
        let chunk = u64::from_le_bytes(bytes[i..i + 8].try_into().unwrap());
        // bytes that were '\n' are 0 now
        let x = chunk ^ NEW_LINES;
        // highest bit set in every byte that is 0
        let mask = x.wrapping_sub(ONES) & !x & HIGH_BITS;
        if mask != 0 {
            // the lowest set bit is the first '\n'
            return Some(i + (mask.trailing_zeros() / 8) as usize);
        }
        i += 8;
    }
    // fewer than 8 bytes left, only at the end of the file
    bytes[i..].iter().position(|&b| b == b'\n').map(|position| i + position)
}

pub const SLOT_BITS: usize = 14;
//14 => 16_384 so it will cover the max 10K station names from 1BRC rules
pub const SLOTS: usize = 1 << SLOT_BITS;
pub const SLOT_MASK: usize = SLOTS - 1;

pub fn key_words(station: &StationName) -> (u64, u64) {
    if station.rest.len() < 16 {
        let mut station_name_with_zeros = [0u8; 16];
        station_name_with_zeros[..station.len].copy_from_slice(&station.rest[..station.len]);
        let station_first_16_bytes = u128::from_le_bytes(station_name_with_zeros);
        let word_1 = station_first_16_bytes as u64;
        let word_2 = (station_first_16_bytes >> 64) as u64;
        (word_1, word_2)
    } else {
        let mask = u128::MAX >> (128 - (8 * station.len.min(16)));
        let station_first_16_bytes = u128::from_le_bytes(station.rest[..16].try_into().unwrap());
        let masked_station = station_first_16_bytes & mask;
        let word_1 = masked_station as u64;
        let word_2 = (masked_station >> 64) as u64;
        (word_1, word_2)
    }
}

// first 32 of FF and last 32 of 0
static KEY_MASK_BYTES: [[u8; 32]; 2] = [[0xFF; 32], [0; 32]];

// 128 of FF and 32 of 0: the 32 bytes from 128 - len have FF in the first min(len, 32) of them,
// for every len from 1 to 128, so the window needs no min; the rules allow names of up to 100 bytes
const MAX_NAME_LEN: usize = 128;
static KEY_MASK_WINDOWS: [u8; MAX_NAME_LEN + 32] = {
    let mut bytes = [0u8; MAX_NAME_LEN + 32];
    let mut i = 0;
    while i < MAX_NAME_LEN {
        bytes[i] = 0xFF;
        i += 1;
    }
    bytes
};

#[inline(always)]
pub fn key(station: &StationName) -> u8x32 {
    let in_key = station.len.min(32);
    let mask = u8x32::from_slice(&KEY_MASK_BYTES.as_flattened()[32 - in_key..64 - in_key]);
    let bytes = if station.rest.len() < 32 {
        u8x32::load_or_default(station.rest)
    } else {
        u8x32::from_slice(&station.rest[..32])
    };
    bytes & mask
}

#[inline(always)]
pub fn key_hash_words(key: u8x32) -> (u64, u64) {
    let key_array = key.to_array();
    let word_1 = u64::from_le_bytes(key_array[..8].try_into().unwrap());
    let word_2 = u64::from_le_bytes(key_array[8..16].try_into().unwrap());
    (word_1, word_2)
}

// the first 8 bytes of the name are unique for 412 of the 413 names, and the two that share them
// (Alexandra, Alexandria) differ in length; the multiplier is the first one from splitmix64 with
// no collision on the 413 names (analyze-collision-hashtable, find_first_word_constant)
#[inline(always)]
pub fn hash(word_1: u64, len: usize) -> usize {
    let multiplied_by_magic_constant = (word_1 ^ len as u64).wrapping_mul(0x4BF2_D035_8334_1075);
    (multiplied_by_magic_constant as usize) >> (64 - SLOT_BITS)
}

// the first 8 bytes of the key: the low lane of its register, one move
#[inline(always)]
pub fn key_first_word(key: u8x32) -> u64 {
    u64::from_le_bytes(key.to_array()[..8].try_into().unwrap())
}

// one cpu cache line per slot to reduce slower split load
#[derive(Debug)]
#[repr(C, align(64))]
pub struct Slot {
    pub key: u8x32,
    pub stats: MeasurementStats,
}

impl Default for Slot {
    fn default() -> Self {
        Self {
            key: u8x32::splat(0),
            stats: MeasurementStats::default(),
        }
    }
}

// 2MB page size
#[repr(C, align(2_097_152))]
pub struct HugePageAligned<T>(pub T);

pub struct StationTable<'a> {
    pub slots: Box<HugePageAligned<[Slot; SLOTS]>>,
    pub names: Box<[&'a [u8]; SLOTS]>,
}

impl <'a> StationTable<'a> {
    pub fn new() -> Self {
        // allocated, nothing written yet, so no 2 MiB on the stack
        let mut slots = Box::<HugePageAligned<[Slot; SLOTS]>>::new_uninit();
        let ptr = slots.as_mut_ptr();
        // SAFETY: ptr is the allocation of exactly size_of::<HugePageAligned<…>>() bytes, aligned to
        // 2 MiB, so to a page, as madvise needs; the writes go through raw pointers to the slots
        // i < SLOTS of it, without a reference to the memory that isn't initialized yet
        unsafe {
            // before the first write: the page fault then gets a 2 MiB page
            #[cfg(target_os = "linux")]
            if libc::madvise(ptr as *mut libc::c_void, size_of::<HugePageAligned<[Slot; SLOTS]>>(), libc::MADV_HUGEPAGE) != 0 {
                panic!("madvise MADV_HUGEPAGE failed: {:?}", std::io::Error::last_os_error());
            }
            for i in 0..SLOTS {
                (&raw mut (*ptr).0[i]).write(Slot::default());
            }
        }
        Self {
            // SAFETY: the loop above wrote all SLOTS slots, and HugePageAligned has nothing else
            slots: unsafe { slots.assume_init() },
            // this way it's not created on stack before boxing
            names: (0..SLOTS).map(|_| &[][..])
                .collect::<Vec<_>>()
                .into_boxed_slice()
                .try_into()
                .unwrap(),
        }
    }

    #[inline(always)]
    pub fn get_mut(&mut self, station_name: StationName<'a>) -> &mut MeasurementStats {
        self.get_mut_with_key(station_name, key(&station_name))
    }

    // the key without the check of the end of the chunk: station_name.rest has at least 32 bytes
    #[inline(always)]
    fn get_mut_fast(&mut self, station_name: StationName<'a>) -> &mut MeasurementStats {
        // one subtraction for the start of the window instead of a min and a subtraction, on the
        // way from the length of the name to the hash and the slot
        debug_assert!(station_name.len >= 1 && station_name.len <= MAX_NAME_LEN);
        // SAFETY: with 1 <= len <= MAX_NAME_LEN the 32 bytes from MAX_NAME_LEN - len end at most at
        // MAX_NAME_LEN + 31, inside KEY_MASK_WINDOWS of MAX_NAME_LEN + 32 bytes (next_fast gives
        // len < 128 = MAX_NAME_LEN; a name of 0 bytes would read 128..160, still inside)
        let mask = unsafe {
            std::ptr::read_unaligned(KEY_MASK_WINDOWS.as_ptr().add(MAX_NAME_LEN - station_name.len) as *const u8x32)
        };
        // SAFETY: rest starts at at, and process_chunk() calls get_mut_fast only while at + FAST_MARGIN <
        // map.len(), so the 32 bytes from at are in the map
        let bytes = unsafe { std::ptr::read_unaligned(station_name.rest.as_ptr() as *const u8x32) };
        self.get_mut_with_key(station_name, bytes & mask)
    }

    #[inline(always)]
    fn get_mut_with_key(&mut self, station_name: StationName<'a>, key: u8x32) -> &mut MeasurementStats {
        let mut index = hash(key_first_word(key), station_name.len);
        loop {
            // a name longer than 32 bytes is rare, and its compare calls bcmp: without the hint the
            // compiler keeps the registers free for that call and spills the loop state instead
            if self.slots.0[index].key == key && (station_name.len <= 32 || { std::hint::cold_path(); self.names[index] == station_name.as_bytes() }) {
                return &mut self.slots.0[index].stats;
            } else if self.slots.0[index].key == u8x32::splat(0) {
                self.slots.0[index].key = key;
                self.names[index] = station_name.as_bytes();
                return &mut self.slots.0[index].stats;
            } else {
                index = (index + 1) & SLOT_MASK;
            }
        }
    }

    fn into_entries(self) -> Vec<(&'a [u8], MeasurementStats)> {
        self.names.iter().zip(self.slots.0.iter())
            .filter(|(_, slot)| slot.key != u8x32::splat(0))
            .map(|(name, slot)| (*name, slot.stats))
            .collect()
    }
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let input_file_path = &args[1];
    let number_of_threads = args[2].parse::<usize>().unwrap();

    let file = File::open(input_file_path).unwrap();
    let file_len: usize = file.metadata().unwrap().len() as usize;

    // SAFETY: a call of mmap with an open file, its length and no address; its result is checked
    let m_map_ptr = unsafe {
        let ptr = libc::mmap(
            std::ptr::null_mut(),
            file_len as libc::size_t,
            libc::PROT_READ,
            libc::MAP_SHARED,
            file.as_raw_fd(),
            0,
        );
        if ptr == libc::MAP_FAILED {
            panic!("mmap failed: {:?}", std::io::Error::last_os_error());
        } else {
            ptr
        }
    };
    // SAFETY: the address and the length of the mapping just made, page-aligned from mmap
    if unsafe { libc::madvise(m_map_ptr, file_len as libc::size_t, libc::MADV_WILLNEED) } != 0 {
        panic!("madvise MADV_WILLNEED failed: {:?}", std::io::Error::last_os_error());
    }
    // SAFETY: file_len readable bytes from a successful mmap, never unmapped while the threads run;
    // the file must not be changed during the run (MAP_SHARED would show the change)
    let m_map = unsafe { std::slice::from_raw_parts(m_map_ptr as *const u8, file_len) };
    let chunk_size = file_len / number_of_threads;

    thread::scope(|scope| {
        let (tx, rx) = mpsc::sync_channel(number_of_threads);

        let mut start = 0;
        for thread_number in 0..number_of_threads {
            if thread_number == (number_of_threads - 1) {
                // last chunk
                let chunk = &m_map[start..file_len];
                let tx = tx.clone();
                scope.spawn(move || {
                    tx.send(process_chunk(&chunk))
                });
            } else {
                let end = find_new_line(&m_map[start + chunk_size..]).unwrap();
                let chunk = &m_map[start..(start + chunk_size + end + 1).min(file_len)];
                let tx = tx.clone();
                scope.spawn(move || {
                    tx.send(process_chunk(&chunk))
                });
                start = start + chunk_size + end + 1;
            };
        }
        drop(tx);

        // handle threads' result
        let mut stats_map = BTreeMap::<&[u8], MeasurementStats>::new();
        for one_stats in rx {
            for (station_name, measurement_stats) in one_stats {
                let ms = stats_map.entry(station_name).or_default();
                ms.update_stats(&measurement_stats);
            }
        }

        // print result to standard output
        for (station_name, measurement_stats) in stats_map.iter() {
            println!(
                "{}={:.1}/{:.1}/{:.1}",
                std::str::from_utf8(station_name).unwrap(),
                (measurement_stats.min as f64) / 10.,
                (measurement_stats.sum as f64) / 10. / (measurement_stats.count as f64),
                (measurement_stats.max as f64) / 10.
            );
        }
    });
}

#[cfg(test)]
mod main_tests;