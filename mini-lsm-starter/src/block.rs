// Copyright (c) 2022-2026 Alex Chi Z
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

mod builder;
mod iterator;

pub use builder::BlockBuilder;
use bytes::{Buf, BufMut, Bytes};
pub use iterator::BlockIterator;

/// A block is the smallest unit of read and caching in LSM tree. It is a collection of sorted key-value pairs.
pub struct Block {
    pub(crate) data: Vec<u8>,
    pub(crate) offsets: Vec<u16>,
}

impl Block {
    /// Encode the internal data to the data layout illustrated in the course
    /// All lengths, offsets and the trailing count are big-endian u16 values.
    pub fn encode(&self) -> Bytes {
        let count = u16::try_from(self.offsets.len()).expect("too many block entries");
        let footer_size = (self.offsets.len() + 1) * size_of::<u16>();
        let mut encoded = Vec::with_capacity(self.data.len() + footer_size);
        encoded.extend_from_slice(&self.data);
        for &offset in &self.offsets {
            encoded.put_u16(offset);
        }
        encoded.put_u16(count);
        Bytes::from(encoded)
    }

    /// Decode from the data layout, transform the input `data` to a single `Block`
    pub fn decode(data: &[u8]) -> Self {
        let (body, count_bytes) = data
            .split_last_chunk::<2>()
            .expect("missing block entry count");
        let count = usize::from(u16::from_be_bytes(*count_bytes));
        assert!(count > 0, "empty block");
        let data_len = body
            .len()
            .checked_sub(count * 2)
            .expect("truncated offset array");
        let (entries, mut footer) = body.split_at(data_len);
        let offsets: Vec<u16> = (0..count).map(|_| footer.get_u16()).collect();
        assert_eq!(offsets[0], 0, "first entry must start at zero");

        // Validate boundaries without reconstructing keys or allocating individual values.
        let mut first_key_len = 0;
        for (i, &offset) in offsets.iter().enumerate() {
            let start = usize::from(offset);
            let end = offsets
                .get(i + 1)
                .copied()
                .map(usize::from)
                .unwrap_or(data_len);
            assert!(
                start < end && end <= data_len,
                "invalid block offsets at entry {i}"
            );
            let mut entry = &entries[start..end];
            assert!(entry.len() >= 6, "truncated entry {i}");
            let overlap = usize::from(entry.get_u16());
            let suffix_len = usize::from(entry.get_u16());
            assert!(overlap <= first_key_len, "invalid prefix at entry {i}");
            assert!(
                (1..=u16::MAX as usize).contains(&(overlap + suffix_len)),
                "invalid key length at entry {i}"
            );
            if i == 0 {
                first_key_len = suffix_len;
            }
            assert!(suffix_len + 2 <= entry.len(), "truncated key at entry {i}");
            entry.advance(suffix_len);
            let value_len = usize::from(entry.get_u16());
            assert_eq!(entry.len(), value_len, "invalid value length at entry {i}");
        }
        Self {
            data: entries.to_vec(),
            offsets,
        }
    }
}
