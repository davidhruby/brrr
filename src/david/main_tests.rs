use super::*;

#[cfg(test)]
mod parse_temperature_tests {
    use super::{dot_index, positive_or_negative};

    #[test]
    fn how_to() {
        let input = "0.1;abcd";
        let input_bytes = input.as_bytes();
        let dot_index = dot_index(input_bytes) as usize;

        //-1 or 0
        let positive_or_negative = positive_or_negative(input.as_bytes());
        let shift = (positive_or_negative & 1) as usize;
        let without_sign = u32::from_le_bytes(input_bytes[shift..shift + 4].try_into().unwrap());
        // asci 0 = 00110000
        // asci 1 = 00110001
        // asci . = 00101110
        assert_eq!(format!("{:032b}", without_sign), "00111011001100010010111000110000");
        // dot_index can be 1 or 2 or 3 where shift is 0 or 1
        // 1.3 => 1 - 0 - 1 = 0
        // -1.3 => 2 - 1 - 1 = 0
        // 11.3 => 2 - 0 - 1 = 1
        // -11.3 => 3 - 1 - 1 = 1
        let mask_index = dot_index - shift - 1;
        // so values from <0; 1>
        let bound_safe_mask_index = mask_index & 1;
        // len can be 3 (for example number 1.8) or 4 (for example number 99.8) only as this number is without sign
        const MASKS: [u32; 2] = [
            0x00FF_FFFF, // len 4 so mask index 4 so 5th index is ;
            0xFFFF_FFFF, // len 4 so mask index 5 as it's full number there
        ];
        let masked = without_sign & MASKS[bound_safe_mask_index];
        assert_eq!(format!("{:032b}", masked), "00000000001100010010111000110000");
        // align numbers
        let align_shift = 8 * (1 - bound_safe_mask_index);
        let align = masked << align_shift;
        // asci 0 = 00110000
        // asci 1 = 00110001
        // asci . = 00101110
        assert_eq!(format!("{:032b}", align), "00110001001011100011000000000000");
        let dot_to_zero = align &  0xFF00_FFFF;
        // value 0 = 00000000
        assert_eq!(format!("{:032b}", dot_to_zero), "00110001000000000011000000000000");
        let from_text_to_numbers = dot_to_zero & 0x0F00_0F0F;
        assert_eq!(format!("{:032b}", from_text_to_numbers), "00000001000000000000000000000000");
        let tens = from_text_to_numbers & 0xFF;
        assert_eq!(format!("{:032b}", tens), "00000000000000000000000000000000");
        let ones = (from_text_to_numbers >> 8) & 0xFF;
        assert_eq!(format!("{:032b}", ones), "00000000000000000000000000000000");
        let tenths = (from_text_to_numbers >> 24) & 0xFF;
        assert_eq!(format!("{:032b}", tenths), "00000000000000000000000000000001");
        let value = tens * 100 + ones * 10 + tenths;
        assert_eq!(value, 1);

        // zkus tohle pro 99.9
        let a = from_text_to_numbers.wrapping_mul(0x640A_0001);
        assert_eq!(format!("{:032b}", a), "00000001000000000000000000000000");

        assert_eq!(100u64 << 24, 0x6400_0000);
        assert_eq!(10u64 << 16, 0x000A_0000);
        assert_eq!((100u64 << 24) + (10u64 << 16) + 1, 0x640A_0001);

        // and
        // byte:                    6     5     4     3     2     1     0
        // digits * 1                                 3     0     2     1
        // digits * 10 << 16              30     0    20    10
        // digits * 100 << 24      300     0   200   100
        //                                          ---
        //                                          123   <- column of byte 3
        let value = (from_text_to_numbers.wrapping_mul(0x640A_0001) >> 24) & 0x3FF;
        assert_eq!(value, 1);
    }

    #[test]
    fn positive_or_negative_test() {
        assert_eq!(positive_or_negative("0.0;abcd".as_bytes()), 0);
        assert_eq!(positive_or_negative("10.0;abcd".as_bytes()), 0);
        assert_eq!(positive_or_negative("-10.0;abcd".as_bytes()), -1);
    }

    #[test]
    fn sign_complement_test() {
        assert_eq!(format!("{:08b}", 1i8), "00000001");
        assert_eq!(format!("{:08b}", 2i8), "00000010");
        assert_eq!(format!("{:08b}", -1i8), "11111111");
        assert_eq!(format!("{:08b}", -2i8), "11111110");
        assert_eq!(!1i8, -2);
        assert_eq!(!-1i8, 0);
        assert_eq!(!0i8, -1);
        assert_eq!(-1i8 as u8, 255);
    }

    #[test]
    fn arithmetic_shift_test() {
        assert_eq!((0b1100_0000u8 as i8) >> 1, 0b1110_0000u8 as i8);
        assert_eq!((0b0100_0000u8 as i8) >> 1, 0b0010_0000u8 as i8);
    }

    #[test]
    fn parse_temperature_swar_intro() {
        // 4th bit is 0 for . and -
        assert_eq!(format!("{:08b}", b'.'), "00101110");
        assert_eq!(format!("{:08b}", b'-'), "00101101");
        assert_eq!(format!("{:08b}", !b'-'), "11010010");

        assert_eq!(format!("{:08b}", !(b'-' as i8) << 3), "10010000");
        assert_eq!(format!("{:08b}", (!(b'-' as i8) << 3) >> 7), "11111111");

        // 4th bit is 1 for numbers from 0 to 9
        assert_eq!(format!("{:08b}", b'0'), "00110000");
        assert_eq!(format!("{:08b}", b'1'), "00110001");
        assert_eq!(format!("{:08b}", b'2'), "00110010");
        assert_eq!(format!("{:08b}", b'3'), "00110011");
        assert_eq!(format!("{:08b}", b'4'), "00110100");
        assert_eq!(format!("{:08b}", b'5'), "00110101");
        assert_eq!(format!("{:08b}", b'6'), "00110110");
        assert_eq!(format!("{:08b}", b'7'), "00110111");
        assert_eq!(format!("{:08b}", b'8'), "00111000");
        assert_eq!(format!("{:08b}", b'9'), "00111001");

        assert_eq!(format!("0x{:x}", b'.'), "0x2e");
        assert_eq!(format!("0x{:x}", b'-'), "0x2d");
        assert_eq!(format!("0x{:x}", b';'), "0x3b");
        assert_eq!(format!("0x{:x}", b'0'), "0x30");
        assert_eq!(format!("0x{:x}", b'1'), "0x31");
        assert_eq!(format!("0x{:x}", b'2'), "0x32");
        assert_eq!(format!("0x{:x}", b'3'), "0x33");
        assert_eq!(format!("0x{:x}", b'4'), "0x34");
        assert_eq!(format!("0x{:x}", b'5'), "0x35");
        assert_eq!(format!("0x{:x}", b'6'), "0x36");
        assert_eq!(format!("0x{:x}", b'7'), "0x37");
        assert_eq!(format!("0x{:x}", b'8'), "0x38");
        assert_eq!(format!("0x{:x}", b'9'), "0x39");

        assert_eq!(format!("{:08b}", b'1' - b'0'), "00000001");
        assert_eq!(format!("{:08b}", b'2' - b'0'), "00000010");
        assert_eq!(format!("{:08b}", b'3' - b'0'), "00000011");
        assert_eq!(format!("{:08b}", b'4' - b'0'), "00000100");
        assert_eq!(format!("{:08b}", b'5' - b'0'), "00000101");
        assert_eq!(format!("{:08b}", b'6' - b'0'), "00000110");
        assert_eq!(format!("{:08b}", b'7' - b'0'), "00000111");
        assert_eq!(format!("{:08b}", b'8' - b'0'), "00001000");
        assert_eq!(format!("{:08b}", b'9' - b'0'), "00001001");

        assert_eq!(format!("{:08b}", b'.'), "00101110");
        let dot_on_index_1 = u32::from_le_bytes("0.0;abcd"[..4].as_bytes().try_into().unwrap());
        assert_eq!(format!("{:032b}", dot_on_index_1), "00111011001100000010111000110000");
        assert_eq!(format!("{:032b}", dot_on_index_1 & 0b00000000_00000000_00101110_00000000u32), "00000000000000000010111000000000");
        assert_eq!(format!("{:032b}", dot_on_index_1 & 0b00000000_00000000_00101110_00000000u32), "00000000000000000010111000000000");

        let dot_on_index_2 = u32::from_le_bytes("10.0;abcd"[..4].as_bytes().try_into().unwrap());
        assert_eq!(format!("{:032b}", dot_on_index_2), "00110000001011100011000000110001");
        assert_eq!(format!("{:032b}", dot_on_index_2 & 0b00000000_00101110_00000000_00000000u32), "00000000001011100000000000000000");

        let dot_on_index_3 = u32::from_le_bytes("-10.0;abcd"[..4].as_bytes().try_into().unwrap());
        assert_eq!(format!("{:032b}", dot_on_index_3), "00101110001100000011000100101101");
        assert_eq!(format!("{:032b}", dot_on_index_3 & 0b00101110_00000000_00000000_00000000u32), "00101110000000000000000000000000");

        // unified mask: 0b00001000_00001000_00001000_00000000u32
        let masked_dot_on_index_1 = dot_on_index_1 & 0b00001000_00001000_00001000_00000000u32;
        assert_eq!(format!("{:032b}", masked_dot_on_index_1), "00001000000000000000100000000000");
        let masked_dot_on_index_2 = dot_on_index_2 & 0b00001000_00001000_00001000_00000000u32;
        assert_eq!(format!("{:032b}", masked_dot_on_index_2), "00000000000010000000000000000000");
        let masked_dot_on_index_3 = dot_on_index_3 & 0b00001000_00001000_00001000_00000000u32;
        assert_eq!(format!("{:032b}", masked_dot_on_index_3), "00001000000000000000000000000000");

        assert_eq!(masked_dot_on_index_1.trailing_zeros(), 11);
        assert_eq!(masked_dot_on_index_2.trailing_zeros(), 19);
        assert_eq!(masked_dot_on_index_3.trailing_zeros(), 27);
    }

    #[test]
    fn dot_index_test() {
        assert_eq!(dot_index("0.0;abcd".as_bytes()), 1);
        assert_eq!(dot_index("10.0;abcd".as_bytes()), 2);
        assert_eq!(dot_index("-10.0;abcd".as_bytes()), 3);
    }
}

#[cfg(test)]
mod station_temperature_iterator_tests {
    use super::StationTemperatureIterator;

    #[test]
    fn next_stations_and_temperatures_merged_simd_64_test_last_line() {
        let data = "Chihuahua;16.7\n";
        let mut iterator = StationTemperatureIterator::new(data.as_bytes());
        let next_opt = iterator.next();
        assert_eq!(next_opt.is_some(), true);

        let next = next_opt.unwrap();
        assert_eq!(next.0.as_bytes()  , b"Chihuahua");
        assert_eq!(next.1, 167);

        let next_opt = iterator.next();
        assert_eq!(next_opt.is_none(), true);
    }

    #[test]
    fn next_stations_and_temperatures_merged_simd_64_test_more_line() {
        let data = "Chihuahua;16.7\nBata;15.0\nDurban;12.2\nVientiane;13.9\nKarachi;12.6\nDurban;13.4\nLaunceston;-3.4\nBishkek;15.9\nKuwait City;39.3\nValletta;18.9\n";

        let mut iterator = StationTemperatureIterator::new(data.as_bytes());
        let mut next_opt = iterator.next();
        assert_eq!(next_opt.is_some(), true);
        let mut next = next_opt.unwrap();
        assert_eq!(next.0.as_bytes(), b"Chihuahua");
        assert_eq!(next.1, 167);

        next_opt = iterator.next();
        assert_eq!(next_opt.is_some(), true);
        next = next_opt.unwrap();
        assert_eq!(next.0.as_bytes(), b"Bata");
        assert_eq!(next.1, 150);

        next_opt = iterator.next();
        assert_eq!(next_opt.is_some(), true);
        next = next_opt.unwrap();
        assert_eq!(next.0.as_bytes(), b"Durban");
        assert_eq!(next.1, 122);

        next_opt = iterator.next();
        assert_eq!(next_opt.is_some(), true);
        next = next_opt.unwrap();
        assert_eq!(next.0.as_bytes(), b"Vientiane");
        assert_eq!(next.1, 139);

        next_opt = iterator.next();
        assert_eq!(next_opt.is_some(), true);
        next = next_opt.unwrap();
        assert_eq!(next.0.as_bytes(), b"Karachi");
        assert_eq!(next.1, 126);

        next_opt = iterator.next();
        assert_eq!(next_opt.is_some(), true);
        next = next_opt.unwrap();
        assert_eq!(next.0.as_bytes(), b"Durban");
        assert_eq!(next.1, 134);

        next_opt = iterator.next();
        assert_eq!(next_opt.is_some(), true);
        next = next_opt.unwrap();
        assert_eq!(next.0.as_bytes(), b"Launceston");
        assert_eq!(next.1, -34);

        next_opt = iterator.next();
        assert_eq!(next_opt.is_some(), true);
        next = next_opt.unwrap();
        assert_eq!(next.0.as_bytes(), b"Bishkek");
        assert_eq!(next.1, 159);

        next_opt = iterator.next();
        assert_eq!(next_opt.is_some(), true);
        next = next_opt.unwrap();
        assert_eq!(next.0.as_bytes(), b"Kuwait City");
        assert_eq!(next.1, 393);

        next_opt = iterator.next();
        assert_eq!(next_opt.is_some(), true);
        next = next_opt.unwrap();
        assert_eq!(next.0.as_bytes(), b"Valletta");
        assert_eq!(next.1, 189);

        next_opt = iterator.next();
        assert_eq!(next_opt.is_none(), true);
    }
}

#[cfg(test)]
mod key_words_tests {
    use std::simd::u8x32;
    use super::{key_words, key, key_hash_words, StationName};

    #[test]
    fn key_hash_words_test() {
        let data = b"Petropavlovsk-Kamchatsky;1.0\nBata;15.0\n";
        let simd_data = u8x32::from_slice(&data[..32]);
        let (word_1, word_2) = key_hash_words(simd_data);
        assert_eq!(word_1, u64::from_le_bytes(*b"Petropav"));
        assert_eq!(word_2, u64::from_le_bytes(*b"lovsk-Ka"));
    }

    #[test]
    fn smaller_key_test() {
        let data = b"Petropavlovsk-Kamchatsky;1.0\nBata;15.0\n";
        let station = StationName { rest: &data[..], len: 24 };
        let result = key(&station).to_array();
        assert_eq!(&result[..24], b"Petropavlovsk-Kamchatsky");
        assert!(result[24..].iter().all(|&b| b == 0));
    }

    #[test]
    fn bigger_key_test() {
        let data =  b"Llanfairpwllgwyngyllgogerychwyrndrobwll;1.0\n";
        let station = StationName { rest: &data[..], len: 39 };
        let result = key(&station).to_array();
        assert_eq!(&result[..], &b"Llanfairpwllgwyngyllgogerychwyrndrobwll"[..32]);
    }

    #[test]
    fn name_of_4_bytes() {
        let data = b"Bata;15.0\nDurban;12.2\n";
        let station = StationName { rest: &data[..], len: 4 };
        let (word1, word2) = key_words(&station);
        assert_eq!(word1, u64::from_le_bytes(*b"Bata\0\0\0\0"));
        assert_eq!(word2, 0);
    }

    #[test]
    fn name_of_11_bytes() {
        let data = b"Kuwait City;39.3\nBata;15.0\n";
        let station = StationName { rest: &data[..], len: 11 };
        let (word1, word2) = key_words(&station);
        assert_eq!(word1, u64::from_le_bytes(*b"Kuwait C"));
        assert_eq!(word2, u64::from_le_bytes(*b"ity\0\0\0\0\0"));
    }

    #[test]
    fn name_of_16_bytes() {
        let data = b"Petropavlovsk-Ka;1.2\nBata;15.0\n";
        let station = StationName { rest: &data[..], len: 16 };
        let (word1, word2) = key_words(&station);
        assert_eq!(word1, u64::from_le_bytes(*b"Petropav"));
        assert_eq!(word2, u64::from_le_bytes(*b"lovsk-Ka"));
    }

    #[test]
    fn name_of_24_bytes() {
        let data = b"Petropavlovsk-Kamchatsky;1.2\nBata;15.0\n";
        let station = StationName { rest: &data[..], len: 24 };
        let (word1, word2) = key_words(&station);
        assert_eq!(word1, u64::from_le_bytes(*b"Petropav"));
        assert_eq!(word2, u64::from_le_bytes(*b"lovsk-Ka"));
    }

    #[test]
    fn name_end_chunk() {
        let data = b"Bata;15.0\n";
        let station = StationName { rest: &data[..], len: 4 };
        let (word1, word2) = key_words(&station);
        assert_eq!(word1, u64::from_le_bytes(*b"Bata\0\0\0\0"));
        assert_eq!(word2, 0);
    }
}

#[cfg(test)]
mod hash_tests {
    use super::*;

    #[test]
    fn test_hash() {
        assert!(hash(0, 0) < SLOTS);
        assert!(hash(u64::MAX, 100) < SLOTS);
        assert!(hash(u64::MAX, 0) < SLOTS);
    }
}

#[cfg(test)]
mod keys_with_hash_test {
    use super::*;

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

#[cfg(test)]
mod station_table_tests {
    use super::*;

    #[test]
    fn key_mask_windows_test() {
        // the window without min is the same mask as the one with min, for every length
        for len in 1..=MAX_NAME_LEN {
            let without_min = &KEY_MASK_WINDOWS[MAX_NAME_LEN - len..MAX_NAME_LEN - len + 32];
            let in_key = len.min(32);
            let with_min = &KEY_MASK_BYTES.as_flattened()[32 - in_key..64 - in_key];
            assert_eq!(without_min, with_min, "len {}", len);
        }
    }

    #[test]
    fn one_fast_and_last_rows_test() {
        let names = ["A", "Kuwait City", "Bata", "Petropavlovsk-Kamchatsky", "Llanfairpwllgwyngyllgogerychwyrndrobwll", "Ab"];
        let temperatures = ["-99.9", "0.0", "12.3", "-1.5", "99.9", "5.0", "-12.3"];
        // shorter than FAST_MARGIN (only the checked rows), and longer (both)
        for lines in [0, 1, 2, 3, 10, 301, 302, 5000] {
            let mut data = String::new();
            for i in 0..lines {
                data.push_str(&format!("{};{}\n", names[i % names.len()], temperatures[i % temperatures.len()]));
            }

            // the same with only the checked iterator
            let mut expected = StationTable::new();
            for (station, temperature) in StationTemperatureIterator::new(data.as_bytes()) {
                expected.get_mut(station).update(temperature);
            }
            let as_tuples = |entries: Vec<(&[u8], MeasurementStats)>| {
                let mut tuples: Vec<_> = entries.into_iter()
                    .map(|(name, stats)| (name.to_vec(), stats.min, stats.max, stats.sum, stats.count))
                    .collect();
                tuples.sort();
                tuples
            };
            assert_eq!(as_tuples(process_chunk(data.as_bytes())), as_tuples(expected.into_entries()), "{} lines", lines);
        }
    }

    #[test]
    fn into_entries_empty_test() {
        let table = StationTable::new();
        assert!(table.into_entries().is_empty());
    }

    #[test]
    fn new_test() {
        let station_table = StationTable::new();
        assert_eq!(station_table.slots.0.len(), SLOTS);
        assert_eq!(station_table.names.len(), SLOTS);
        assert!(station_table.slots.0.iter().all(|s| s.key == u8x32::splat(0)));
    }

    #[test]
    fn get_mut_test() {
        let mut station_table = StationTable::new();
        let station_name = StationName { rest: b"Kuwait City;1.0\n", len: 11 };
        let stats = station_table.get_mut(station_name);
        assert_eq!(stats.min, i16::MAX);
        assert_eq!(stats.max, i16::MIN);
        assert_eq!(stats.sum, 0);
        assert_eq!(stats.count, 0);

        stats.min = 1;
        stats.max = 2;
        stats.sum = 3;
        stats.count = 4;

        let station_name = StationName { rest: b"Kuwait City;2.0\n", len: 11 };
        let stats = station_table.get_mut(station_name);
        assert_eq!(stats.min, 1);
        assert_eq!(stats.max, 2);
        assert_eq!(stats.sum, 3);
        assert_eq!(stats.count, 4);
    }

    #[test]
    fn into_entries_test() {
        let mut station_table = StationTable::new();
        let station_name = StationName { rest: b"Kuwait City;1.0\n", len: 11 };
        let stats = station_table.get_mut(station_name);
        stats.count = 1;

        let station_name = StationName { rest: b"Petropavlovsk-Kamchatsky;2.0\n", len: 24 };
        let stats = station_table.get_mut(station_name);
        stats.count = 2;

        let mut entries = station_table.into_entries();
        entries.sort_by(|a, b| a.0.cmp(b.0));
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].0, b"Kuwait City");
        assert_eq!(entries[0].1.count, 1);
        assert_eq!(entries[1].0, b"Petropavlovsk-Kamchatsky");
        assert_eq!(entries[1].1.count, 2);
    }

    #[test]
    fn into_entries_two_same_stations_test() {
        let mut station_table = StationTable::new();
        let station_name = StationName { rest: b"Kuwait City;1.0\n", len: 11 };
        let stats = station_table.get_mut(station_name);
        stats.count = 1;

        let station_name = StationName { rest: b"Kuwait City;2.0\n", len: 11 };
        let stats = station_table.get_mut(station_name);
        stats.count = 2;

        let mut entries = station_table.into_entries();
        entries.sort_by(|a, b| a.0.cmp(b.0));
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].0, b"Kuwait City");
        assert_eq!(entries[0].1.count, 2);
    }

    #[test]
    fn get_mut_same_prefix_test() {
        let mut station_table = StationTable::new();
        let station_name = StationName { rest: b"Petropavlovsk-Kamchatsky;1.0\n", len: 24 };
        let stats = station_table.get_mut(station_name);
        assert_eq!(stats.min, i16::MAX);
        assert_eq!(stats.max, i16::MIN);
        assert_eq!(stats.sum, 0);
        assert_eq!(stats.count, 0);

        stats.min = 1;
        stats.max = 2;
        stats.sum = 3;
        stats.count = 4;

        let station_name = StationName { rest: b"Petropavlovsk-Ka ;2.0\n", len: 16 };
        let stats = station_table.get_mut(station_name);
        assert_eq!(stats.min, i16::MAX);
        assert_eq!(stats.max, i16::MIN);
        assert_eq!(stats.sum, 0);
        assert_eq!(stats.count, 0);

        let mut entries = station_table.into_entries();
        entries.sort_by(|a, b| a.0.cmp(b.0));
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].0, b"Petropavlovsk-Ka");
        assert_eq!(entries[0].1.count, 0);
        assert_eq!(entries[1].0, b"Petropavlovsk-Kamchatsky");
        assert_eq!(entries[1].1.count, 4);
    }
}