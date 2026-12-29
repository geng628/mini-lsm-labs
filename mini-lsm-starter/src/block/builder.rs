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

use bytes::BufMut;

use crate::key::{KeySlice, KeyVec};

use super::Block;

/// Builds a block.
pub struct BlockBuilder {
    /// Offsets of each key-value entries.
    offsets: Vec<u16>,
    /// All serialized key-value pairs in the block.
    data: Vec<u8>,
    /// The expected block size.
    block_size: usize,
    /// The first key in the block
    first_key: KeyVec,
}

impl BlockBuilder {
    /// Creates a new block builder.
    pub fn new(block_size: usize) -> Self {
        Self {
            offsets: Vec::new(),
            data: Vec::new(),
            block_size,
            first_key: KeyVec::new(),
        }
    }

    /// Adds a key-value pair to the block. Returns false when the block is full.
    /// You may find the `bytes::BufMut` trait useful for manipulating binary data.
    #[must_use]
    pub fn add(&mut self, key: KeySlice, value: &[u8]) -> bool {
        assert!(!key.is_empty(), "block keys must be nonempty");
        assert!(u16::try_from(key.len()).is_ok(), "key exceeds u16 length");
        let value_len = u16::try_from(value.len()).expect("value exceeds u16 length");
        let overlap = self
            .first_key
            .raw_ref()
            .iter()
            .zip(key.raw_ref())
            .take_while(|(a, b)| a == b)
            .count();
        let suffix = &key.raw_ref()[overlap..];

        // Three u16 fields per entry; the footer includes the new offset and one count.
        let entry_size = 3 * size_of::<u16>() + suffix.len() + value.len();
        let footer_size = (self.offsets.len() + 2) * size_of::<u16>();
        let encoded_size = self.data.len() + entry_size + footer_size;
        if !self.is_empty() && encoded_size > self.block_size {
            return false;
        }
        let Ok(offset) = u16::try_from(self.data.len()) else {
            return false;
        };

        if self.is_empty() {
            self.first_key.set_from_slice(key);
        }
        self.offsets.push(offset);
        // Both lengths are bounded by the checked full key length.
        self.data.put_u16(overlap as u16);
        self.data.put_u16(suffix.len() as u16);
        self.data.extend_from_slice(suffix);
        self.data.put_u16(value_len);
        self.data.extend_from_slice(value);
        true
    }

    /// Check if there is no key-value pair in the block.
    pub fn is_empty(&self) -> bool {
        self.offsets.is_empty()
    }

    /// Finalize the block.
    pub fn build(self) -> Block {
        assert!(!self.is_empty(), "cannot build an empty block");
        Block {
            data: self.data,
            offsets: self.offsets,
        }
    }
}
