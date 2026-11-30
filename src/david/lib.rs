#![feature(portable_simd)]
#![feature(slice_split_once)]

#[allow(dead_code, unused_attributes)]
#[path = "main.rs"]
pub mod app;

use std::collections::HashMap;
use std::ffi::{c_int, c_void};
use std::hash::{BuildHasher, Hasher};
use std::iter;
use libc::size_t;
use std::simd::{u8x16, u8x32, u8x64};
use std::simd::prelude::SimdPartialEq;
use crate::app::{positive_or_negative, MeasurementStats, dot_index, SLOT_BITS, StationName, key, key_hash_words, SLOT_MASK, Slot, SLOTS, HugePageAligned};

pub fn parse_f32(temperature: &[u8]) -> f32 {
    // SAFETY: a temperature of the file is ASCII ('-', digits and '.'), so valid UTF-8
    unsafe { str::from_utf8_unchecked(temperature).parse().unwrap() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_f32() {
        assert_eq!(parse_f32(b"99.9"), 99.9);
        assert_eq!(parse_f32(b"2.5"), 2.5);
        assert_eq!(parse_f32(b"0.1"), 0.1);
        assert_eq!(parse_f32(b"0.0"), 0.);
        assert_eq!(parse_f32(b"-0.1"), -0.1);
        assert_eq!(parse_f32(b"-2.5"), -2.5);
        assert_eq!(parse_f32(b"-99.9"), -99.9);
    }

    #[test]
    fn test_parse_temperature_v2() {
        assert_eq!(parse_temperature_jon_version(b"99.9"), 999);
        assert_eq!(parse_temperature_jon_version(b"2.5"), 25);
        assert_eq!(parse_temperature_jon_version(b"0.1"), 1);
        assert_eq!(parse_temperature_jon_version(b"0.0"), 0);
        assert_eq!(parse_temperature_jon_version(b"-0.1"), -1);
        assert_eq!(parse_temperature_jon_version(b"-2.5"), -25);
        assert_eq!(parse_temperature_jon_version(b"-99.9"), -999);
    }
}

pub fn parse_temperature_jon_version(temperature: &[u8]) -> i16 {
    let mut t: i16 = 0;
    let mut mul = 1;
    for &d in temperature.iter().rev() {
        match d {
            b'.' => {
                continue;
            }
            b'-' => {
                t = -t;
                break;
            }
            _ => {
                t += i16::from(d - b'0') * mul;
                mul *= 10;
            }
        }
    }
    t
}

// SWAR: tests 8 bytes at once for '\n'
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

pub fn next_line_swar<'a>(map: &'a [u8], at: &mut usize) -> Option<&'a [u8]> {
    let rest = &map[*at..];
    let line_len = find_new_line(rest)?;
    // line_len is count without \n therefore +1 in the end
    *at += line_len + 1;
    Some(&rest[..line_len])
}

pub fn split_semicolon(line: &[u8]) -> (&[u8], &[u8]) {
    let mut fields = line.rsplitn(2, |c| *c == b';');
    let (Some(temperature), Some(station)) = (fields.next(), fields.next()) else {
        panic!("unexpected line: {:?}", String::from_utf8_lossy(line));
    };
    (station, temperature)
}

#[cfg(test)]
mod split_semicolon_tests {
    use crate::split_semicolon;

    #[test]
    fn test_split_semicolon() {
        let line = "Chihuahua;16.7";
        let (station, temperature) = split_semicolon(line.as_bytes());
        assert_eq!(station, b"Chihuahua");
        assert_eq!(temperature, b"16.7");
    }
}

pub fn split_semicolon_simd(line: &[u8]) -> (&[u8], &[u8]) {
    const DELIMITER: u8x64 = u8x64::splat(b';');
    if line.len() > 64 {
        // fallback to normal not optimized approach
        line.rsplit_once(|c| *c == b';').unwrap()
    } else {
        let del_eq = DELIMITER.simd_eq(u8x64::load_or_default(line));
        // SAFETY: we are promised there is a ; in every line
        let index_of_delim = unsafe { del_eq.first_set().unwrap_unchecked() };
        (&line[..index_of_delim], &line[index_of_delim + 1..])
    }
}

pub fn split_semicolon_simd_copy(line: &[u8]) -> (&[u8], &[u8]) {
    const DELIMITER: u8x64 = u8x64::splat(b';');
    if line.len() > 64 {
        return line.rsplit_once(|c| *c == b';').unwrap();
    } else {
        let mut buf = [0u8; 64];
        buf[..line.len()].copy_from_slice(line);
        let del_eq = DELIMITER.simd_eq(u8x64::from_array(buf));
        // SAFETY: we are promised there is a ; in every line
        let index_of_delim = unsafe { del_eq.first_set().unwrap_unchecked() };
        (&line[..index_of_delim], &line[index_of_delim + 1..])
    }
}

pub fn split_semicolon_simd_from_data<'a>(data: &'a [u8], start: usize, line: &'a [u8]) -> (&'a [u8], &'a [u8]) {
    const DELIMITER: u8x64 = u8x64::splat(b';');
    if line.len() > 64 {
        return line.rsplit_once(|c| *c == b';').unwrap();
    } else {
        let simd_value = if start + 64 <= data.len() {
            u8x64::from_slice(&data[start..start + 64])
        } else {
            u8x64::load_or_default(line)
        };
        let del_eq = DELIMITER.simd_eq(simd_value);
        // SAFETY: we are promised there is a ; in every line
        let index_of_delim = unsafe { del_eq.first_set().unwrap_unchecked() };
        (&line[..index_of_delim], &line[index_of_delim + 1..])
    }
}

pub fn next_line_jon_version<'a>(map: &'a [u8], at: &mut usize) -> Option<&'a [u8]> {
    let rest = &map[*at..];
    // SAFETY: the pointer and the length of rest, memchr reads at most rest.len() bytes from it
    let next_new_line = unsafe { libc::memchr(rest.as_ptr() as *const c_void, b'\n' as c_int, rest.len() as size_t) };
    if next_new_line.is_null() {
        None
    } else {
        // SAFETY: memchr found the '\n' in rest, so the pointer is in the same slice, not before it
        let line_len = unsafe { (next_new_line as *const u8).offset_from_unsigned(rest.as_ptr()) };
        // line_len is count wihthout \n therefore +1 in the end
        *at += line_len + 1;
        Some(&rest[..line_len])
    }
}

pub fn next_station_and_temperature_2_fns<'a>(map: &'a [u8], at: &mut usize) -> Option<(&'a [u8], &'a [u8])> {
    let line = next_line_swar(map, at)?;
    if line.is_empty() {
        None
    } else {
        let (temperature, station) = split_semicolon(&line);
        Some((station, temperature))
    }
}

fn next_station_and_temperature_merged_fallback<'a>(map: &'a [u8], at: &mut usize) -> Option<(&'a [u8], &'a [u8])> {
    //fallback to two two fns
    let line = next_line_swar(map, at)?;
    Some(split_semicolon(&line))
}

pub fn next_station_and_temperature_merged_simd_16<'a>(map: &'a [u8], at: &mut usize) -> Option<(&'a [u8], &'a [u8])> {
    if *at + 16 <= map.len() {
        const DELIMITER: u8x16 = u8x16::splat(b';');
        const END_LINE: u8x16 = u8x16::splat(b'\n');
        let simd_value = u8x16::from_slice(&map[*at..*at + 16]);
        let del_eq = DELIMITER.simd_eq(simd_value);
        let end_line_eq = END_LINE.simd_eq(simd_value);
        let (Some(index_of_delim), Some(index_of_end_line)) = (del_eq.first_set(), end_line_eq.first_set()) else {
            return next_station_and_temperature_merged_fallback(map, at);
        };
        let station = &map[*at..*at + index_of_delim];
        let temperature = &map[*at + index_of_delim + 1..*at + index_of_end_line];
        // index_of_end_line is index of \n therefore +1 in the end
        *at += index_of_end_line + 1;
        Some((station, temperature))
    } else {
        next_station_and_temperature_merged_fallback(map, at)
    }
}

pub fn next_station_and_temperature_merged_simd_32<'a>(map: &'a [u8], at: &mut usize) -> Option<(&'a [u8], &'a [u8])> {
    if *at + 32 <= map.len() {
        const DELIMITER: u8x32 = u8x32::splat(b';');
        const END_LINE: u8x32 = u8x32::splat(b'\n');
        let simd_value = u8x32::from_slice(&map[*at..*at + 32]);
        let del_eq = DELIMITER.simd_eq(simd_value);
        let end_line_eq = END_LINE.simd_eq(simd_value);
        let (Some(index_of_delim), Some(index_of_end_line)) = (del_eq.first_set(), end_line_eq.first_set()) else {
            return next_station_and_temperature_merged_fallback(map, at);
        };
        let station = &map[*at..*at + index_of_delim];
        let temperature = &map[*at + index_of_delim + 1..*at + index_of_end_line];
        // index_of_end_line is index of \n therefore +1 in the end
        *at += index_of_end_line + 1;
        Some((station, temperature))
    } else {
        next_station_and_temperature_merged_fallback(map, at)
    }
}

pub fn next_station_and_temperature_merged_simd_64<'a>(map: &'a [u8], at: &mut usize) -> Option<(&'a [u8], &'a [u8])> {
    if *at + 64 <= map.len() {
        const DELIMITER: u8x64 = u8x64::splat(b';');
        const END_LINE: u8x64 = u8x64::splat(b'\n');
        let simd_value = u8x64::from_slice(&map[*at..*at + 64]);
        let del_eq = DELIMITER.simd_eq(simd_value);
        let end_line_eq = END_LINE.simd_eq(simd_value);
        let (Some(index_of_delim), Some(index_of_end_line)) = (del_eq.first_set(), end_line_eq.first_set()) else {
            return next_station_and_temperature_merged_fallback(map, at);
        };
        let station = &map[*at..*at + index_of_delim];
        let temperature = &map[*at + index_of_delim + 1..*at + index_of_end_line];
        // index_of_end_line is index of \n therefore +1 in the end
        *at += index_of_end_line + 1;
        Some((station, temperature))
    } else {
        next_station_and_temperature_merged_fallback(map, at)
    }
}

pub struct Helper<'a> {
    pub first: Option<(&'a [u8], &'a [u8])>,
    pub second: Option<(&'a [u8], &'a [u8])>,
    pub third: Option<(&'a [u8], &'a [u8])>,
    pub fallback_result: bool
}

pub fn next_stations_and_temperatures_merged_simd_64<'a>(map: &'a [u8], at: &mut usize) -> Helper<'a> {
    if *at + 64 <= map.len() {
        const DELIMITER: u8x64 = u8x64::splat(b';');
        const END_LINE: u8x64 = u8x64::splat(b'\n');

        let simd_value = u8x64::from_slice(&map[*at..*at + 64]);
        let del_eq = DELIMITER.simd_eq(simd_value);
        let end_line_eq = END_LINE.simd_eq(simd_value);
        let mut delimiters = del_eq.to_bitmask();
        let mut end_lines = end_line_eq.to_bitmask();

        if end_lines == 0 {
            return Helper {
                first: next_station_and_temperature_merged_fallback(map, at),
                second: None,
                third: None,
                fallback_result: true,
            }
        }

        let first_end_line_index = end_lines.trailing_zeros() as usize;
        end_lines &= end_lines - 1;
        let first_delimiter_index = delimiters.trailing_zeros() as usize;
        let first_station = &map[*at..*at + first_delimiter_index];
        let first_temperature = &map[*at + first_delimiter_index + 1..*at + first_end_line_index];

        if end_lines == 0 {
            *at += first_end_line_index + 1;
            Helper {
                first: Some((first_station, first_temperature)),
                second: None,
                third: None,
                fallback_result: false,
            }
        } else {
            delimiters &= delimiters - 1;

            let second_end_line_index = end_lines.trailing_zeros() as usize;
            end_lines &= end_lines - 1;
            let second_delimiter_index = delimiters.trailing_zeros() as usize;
            let second_station = &map[*at + first_end_line_index + 1..*at + second_delimiter_index];
            let second_temperature = &map[*at + second_delimiter_index + 1..*at + second_end_line_index];
            if end_lines == 0 {
                *at += second_end_line_index + 1;
                Helper {
                    first: Some((first_station, first_temperature)),
                    second: Some((second_station, second_temperature)),
                    third: None,
                    fallback_result: false,
                }
            } else {
                delimiters &= delimiters - 1;

                let third_end_line_index = end_lines.trailing_zeros() as usize;
                let third_delimiter_index = delimiters.trailing_zeros() as usize;
                let third_station = &map[*at + second_end_line_index + 1..*at + third_delimiter_index];
                let third_temperature = &map[*at + third_delimiter_index + 1..*at + third_end_line_index];
                *at += third_end_line_index + 1;
                Helper {
                    first: Some((first_station, first_temperature)),
                    second: Some((second_station, second_temperature)),
                    third: Some((third_station, third_temperature)),
                    fallback_result: false,
                }
            }
        }
        // }
    } else {
        Helper {
            first: next_station_and_temperature_merged_fallback(map, at),
            second: None,
            third: None,
            fallback_result: true,
        }
    }
}

#[cfg(test)]
mod next_stations_and_temperatures_merged_simd_64_tests {
    use crate::next_stations_and_temperatures_merged_simd_64;

    #[test]
    fn next_stations_and_temperatures_merged_simd_64_test_fallback() {
        let data = "Chihuahua;16.7\nBata";
        let mut at: usize = 0;
        let result = next_stations_and_temperatures_merged_simd_64(data.as_bytes(), &mut at);
        assert_eq!(result.first, Some((b"Chihuahua".as_slice(), b"16.7".as_slice())));
        assert_eq!(result.second, None);
        assert_eq!(result.third, None);
        assert_eq!(result.fallback_result, true);
    }

    #[test]
    fn next_stations_and_temperatures_merged_simd_64_test_1_value() {
        let data = "Chihuahua;16.7\nBataaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let mut at: usize = 0;
        let result = next_stations_and_temperatures_merged_simd_64(data.as_bytes(), &mut at);
        assert_eq!(result.first, Some((b"Chihuahua".as_slice(), b"16.7".as_slice())));
        assert_eq!(result.second, None);
        assert_eq!(result.third, None);
        assert_eq!(result.fallback_result, false);
    }

    #[test]
    fn next_stations_and_temperatures_merged_simd_64_test_1_2_values() {
        let data = "Chihuahua;16.7\nBata;15.0\nBataaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let mut at: usize = 0;
        let result = next_stations_and_temperatures_merged_simd_64(data.as_bytes(), &mut at);
        assert_eq!(result.first, Some((b"Chihuahua".as_slice(), b"16.7".as_slice())));
        assert_eq!(result.second, Some((b"Bata".as_slice(), b"15.0".as_slice())));
        assert_eq!(result.third, None);
        assert_eq!(result.fallback_result, false);
    }

    #[test]
    fn next_stations_and_temperatures_merged_simd_64_test_3_values() {
        let data = "Chihuahua;16.7\nBata;15.0\nDurban;12.2\nVientiane;13.9\nKarachi;12.6\nDurban;13.4\nLaunceston;-3.4\nBishkek;15.9\nKuwait City;39.3\nValletta;18.9";
        let mut at: usize = 0;
        let result = next_stations_and_temperatures_merged_simd_64(data.as_bytes(), &mut at);
        assert_eq!(result.first, Some((b"Chihuahua".as_slice(), b"16.7".as_slice())));
        assert_eq!(result.second, Some((b"Bata".as_slice(), b"15.0".as_slice())));
        assert_eq!(result.third, Some((b"Durban".as_slice(), b"12.2".as_slice())));
        assert_eq!(result.fallback_result, false);
    }
}

pub fn hashmap_upsert(stats: &mut HashMap<Vec<u8>, MeasurementStats>, station: &[u8], temperature: i16) {
    let stat = match stats.get_mut(station) {
        Some(stat) => stat,
        None => stats.entry(station.to_vec()).or_insert(MeasurementStats::default())
    };
    stat.update(temperature);
}

pub fn hashmap_upsert_custom_hash_builder(stats: &mut HashMap<Vec<u8>, MeasurementStats, FastHasherBuilder>, station: &[u8], temperature: i16) {
    let stat = match stats.get_mut(station) {
        Some(stat) => stat,
        None => stats.entry(station.to_vec()).or_insert(MeasurementStats::default())
    };
    stat.update(temperature);
}

pub fn hashmap_upsert_ideal_hash_builder(stats: &mut HashMap<Vec<u8>, MeasurementStats, IdealHasherBuilder>, station: &[u8], temperature: i16) {
    let stat = match stats.get_mut(station) {
        Some(stat) => stat,
        None => stats.entry(station.to_vec()).or_insert(MeasurementStats::default())
    };
    stat.update(temperature);
}

pub struct FastHasherBuilder;
pub struct FastHasher(u64);

impl BuildHasher for FastHasherBuilder {
    type Hasher = FastHasher;

    fn build_hasher(&self) -> Self::Hasher {
        FastHasher(0xcbf29ce484222325)
    }
}

impl Hasher for FastHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        let (chunks,remainder) = bytes.as_chunks::<8>();
        let mut last = [1u8; 8];
        (last[..remainder.len()].copy_from_slice(remainder));
        for &chunk in chunks.iter().chain(iter::once(&last)) {
            let mixed = self.0 as u128 * (u64::from_ne_bytes(chunk) as u128);
            self.0 = (mixed >> 64) as u64 ^ mixed as u64;
        }
    }
}
pub fn parse_temperature(temperature: &[u8]) -> i16 {
    let is_negative = (temperature[0] == b'-') as usize;
    let digits = &temperature[is_negative..];
    let len = digits.len();

    let tenths = (digits[len - 1] - b'0') as i16;
    let ones = (digits[len - 3] - b'0') as i16;
    let tens = (digits[0] - b'0') as i16 * (len == 4) as i16;

    let value = tens * 100 + ones * 10 + tenths;
    // is_negative has 0 or 1 value therefore 1 - (2 * 0) = 1, 1 - (2 * 1) = -1
    value * (1 - (2 * is_negative as i16))
}



#[inline(always)]
pub fn parse_temperature_swar(input: &[u8]) -> i16 {
    let word = if input.len() >= 8 {
        u64::from_le_bytes(input[..8].try_into().unwrap())
    } else {
        let mut helper_array = [0u8; 8];
        helper_array[..input.len()].copy_from_slice(input);
        u64::from_le_bytes(helper_array)
    };
    let dot_index =  (!word & 0x1010_1000).trailing_zeros() / 8;
    let sign =  ((!word << 59) as i64) >> 63;
    let without_sign = word & !((sign as u64) & 0xFF);
    let aligned = without_sign << (8 * (3 - dot_index));
    let digits = aligned & 0x0F_000F_0F00;
    let value = (digits.wrapping_mul(0x640A_0001) >> 32) & 0x3FF;
    ((value as i64 ^ sign) - sign) as i16
}

#[inline(always)]
pub fn parse_temperature_swar_full_version(input: &[u8]) -> i32 {
    const MASKS: [u64; 2] = [
        0x00FF_FFFF, // len 4 so mask index 4 so 5th index is ;
        0xFFFF_FFFF, // len 4 so mask index 5 as it's full number there
    ];

    let positive_or_negative = positive_or_negative(input);
    let shift = (positive_or_negative & 1) as usize;
    let without_sign = u64::from_le_bytes(input[shift..shift + 8].try_into().unwrap());
    let dot_index = dot_index(input) as usize;
    let mask_index = dot_index - shift - 1;
    let bound_safe_mask_index = mask_index & 1;
    let masked = without_sign & MASKS[bound_safe_mask_index];
    let align_shift = 8 * (1 - bound_safe_mask_index);
    let align = masked << align_shift;
    let dot_to_zero = align &  0xFF00_FFFF;
    let from_text_to_numbers = dot_to_zero & 0x0F00_0F0F;
    let unsigned_result = (from_text_to_numbers.wrapping_mul(0x640A_0001) >> 24) & 0x3FF;
    let signed_result = unsigned_result as i32 * (1 - (2 * shift as i32));
    signed_result
}

#[cfg(test)]
mod parse_temperature_test {
    use crate::{parse_temperature, parse_temperature_swar, parse_temperature_swar_full_version};

    #[test]
    fn parse_temperature_test() {
        assert_eq!(parse_temperature(b"99.9"), 999);
        assert_eq!(parse_temperature(b"2.5"), 25);
        assert_eq!(parse_temperature(b"0.1"), 1);
        assert_eq!(parse_temperature(b"0.0"), 0);
        assert_eq!(parse_temperature(b"-0.1"), -1);
        assert_eq!(parse_temperature(b"-2.5"), -25);
        assert_eq!(parse_temperature(b"-99.9"), -999);
    }

    #[test]
    fn parse_temperature_swar_test() {
        assert_eq!(parse_temperature_swar("0.0;abcd".as_bytes()), 0);
        assert_eq!(parse_temperature_swar("0.1;abcd".as_bytes()), 1);
        assert_eq!(parse_temperature_swar("0.2;abcd".as_bytes()), 2);
        assert_eq!(parse_temperature_swar("1.0;abcd".as_bytes()), 10);
        assert_eq!(parse_temperature_swar("99.9;abcd".as_bytes()), 999);

        assert_eq!(parse_temperature_swar("-0.1;abcd".as_bytes()), -1);
        assert_eq!(parse_temperature_swar("-0.2;abcd".as_bytes()), -2);
        assert_eq!(parse_temperature_swar("-1.0;abcd".as_bytes()), -10);
        assert_eq!(parse_temperature_swar("-99.9;abcd".as_bytes()), -999);

        assert_eq!(parse_temperature_swar(b"-12.3\n"), -123);
        assert_eq!(parse_temperature_swar(b"1.5\n"), 15);
        assert_eq!(parse_temperature_swar(b"1.5"), 15);

        assert_eq!(parse_temperature_swar_full_version("0.0;abcd".as_bytes()), 0);
        assert_eq!(parse_temperature_swar_full_version("0.1;abcd".as_bytes()), 1);
        assert_eq!(parse_temperature_swar_full_version("0.2;abcd".as_bytes()), 2);
        assert_eq!(parse_temperature_swar_full_version("1.0;abcd".as_bytes()), 10);
        assert_eq!(parse_temperature_swar_full_version("99.9;abcd".as_bytes()), 999);

        assert_eq!(parse_temperature_swar_full_version("-0.1;abcd".as_bytes()), -1);
        assert_eq!(parse_temperature_swar_full_version("-0.2;abcd".as_bytes()), -2);
        assert_eq!(parse_temperature_swar_full_version("-1.0;abcd".as_bytes()), -10);
        assert_eq!(parse_temperature_swar_full_version("-99.9;abcd".as_bytes()), -999);
    }

    #[test]
    fn parse_temperature_swar_all_values_test() {
        for tenths in -999i16..=999 {
            let sign = if tenths < 0 { "-" } else { "" };
            let text = format!("{}{}.{}\nAbcdefgh", sign, tenths.abs() / 10, tenths.abs() % 10);
            let temperature = &text.as_bytes()[..text.find('\n').unwrap()];
            assert_eq!(parse_temperature(temperature), tenths, "{}", text);
            assert_eq!(parse_temperature_swar(text.as_bytes()), tenths, "{}", text);
        }
    }
}

pub struct IdealHasherBuilder;
pub struct IdealHasher(u64);

impl BuildHasher for IdealHasherBuilder {
    type Hasher = IdealHasher;

    fn build_hasher(&self) -> Self::Hasher {
        IdealHasher(0x243F_6A88_85A3_08D3)
    }
}

impl IdealHasher {
    const K: u64 = 0x9E37_79B9_7F4A_7C15;

    fn folded_multiply(a: u64, b: u64) -> u64 {
        let m = a as u128 * b as u128;
        (m >> 64) as u64 ^ m as u64
    }

    fn read_u64(bytes: &[u8]) -> u64 {
        u64::from_le_bytes(bytes[..8].try_into().unwrap())
    }
}

impl Hasher for IdealHasher {
    fn finish(&self) -> u64 {
        // final mix, so that the top bits (hashbrown's tag) depend on everything
        Self::folded_multiply(self.0, Self::K)
    }

    // Hash for [u8] writes the length first; mix it in cheaply instead of as a whole block
    fn write_usize(&mut self, len: usize) {
        self.0 ^= len as u64;
    }

    fn write(&mut self, bytes: &[u8]) {
        let len = bytes.len();
        let (a, b) = if len >= 8 {
            // first 8 and last 8 bytes, they overlap for names of 8 – 15 bytes
            let mut a = Self::read_u64(bytes);
            let b = Self::read_u64(&bytes[len - 8..]);
            // the middle of names longer than 16 bytes (rare)
            let mut i = 8;
            while i + 8 < len - 8 {
                a = Self::folded_multiply(a ^ Self::read_u64(&bytes[i..]), Self::K);
                i += 8;
            }
            (a, b)
        } else if len >= 4 {
            // first 4 and last 4 bytes, they overlap for names of 4 – 7 bytes
            let a = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as u64;
            let b = u32::from_le_bytes(bytes[len - 4..].try_into().unwrap()) as u64;
            (a, b)
        } else if len > 0 {
            // 1 – 3 bytes: first, middle and last byte
            let a = bytes[0] as u64 | (bytes[len / 2] as u64) << 8 | (bytes[len - 1] as u64) << 16;
            (a, 0)
        } else {
            (0, 0)
        };
        self.0 = Self::folded_multiply(a ^ self.0, b ^ Self::K);
    }
}

pub fn hash_analyse(word_1: u64, word_2: u64, rotate: u32, magic_const: u64) -> usize {
    // reduce overlapping by rotating second word
    let words = word_1 ^ word_2.rotate_left(rotate);
    let multiplied_by_magic_constant = words.wrapping_mul(magic_const);
    //reduce to numbers from 0 to 2_047
    (multiplied_by_magic_constant as usize) >> (64 - SLOT_BITS)
}

#[cfg(test)]
mod hash_tests {
    use crate::app::{hash, SLOTS};

    #[test]
    fn test_hash() {
        assert!(hash(0, 0) < SLOTS);
        assert!(hash(u64::MAX, 100) < SLOTS);
        assert!(hash(u64::MAX, 0) < SLOTS);
    }
}

#[cfg(test)]
mod keys_with_hash_test {
    use crate::app::{key_words, StationName, hash};

    #[test]
    fn test_hash() {
        let hash_1 = {
            let data = b"Bata;15.0\nDurban;12.2\n";
            let station = StationName { rest: &data[..], len: 4 };
            let (word1, _) = key_words(&station);
            hash(word1, station.len)
        };
        let hash_2 = {
            let data = b"Bata;17.0\n";
            let station = StationName { rest: &data[..], len: 4 };
            let (word1, _) = key_words(&station);
            hash(word1, station.len)
        };
        assert_eq!(hash_1, hash_2);
    }
}


pub struct StationTableAnalyse<'a> {
    pub slots: Box<HugePageAligned<[Slot; SLOTS]>>,
    pub names: Box<[&'a [u8]; SLOTS]>,
}

impl <'a> StationTableAnalyse<'a> {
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

    pub fn get_mut_analyse(&mut self, station_name: StationName<'a>, rotate: u32, magic_const: u64) -> (&mut MeasurementStats, usize, usize) {
        let key = key(&station_name);
        let (word_1, word_2) = key_hash_words(key);
        let mut index = hash_analyse(word_1, word_2, rotate, magic_const);
        let mut extra_loop = 0;
        loop {
            if self.slots.0[index].key == key && (station_name.len <= 32 || self.names[index] == station_name.as_bytes()) {
                return (&mut self.slots.0[index].stats, index, extra_loop);
            } else if self.slots.0[index].key == u8x32::splat(0) {
                self.slots.0[index].key = key;
                self.names[index] = station_name.as_bytes();
                return (&mut self.slots.0[index].stats, index, extra_loop);
            } else {
                index = (index + 1) & SLOT_MASK;
                extra_loop += 1;
            }
        }
    }
}