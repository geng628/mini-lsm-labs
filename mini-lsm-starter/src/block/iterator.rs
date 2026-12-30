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

use std::sync::Arc;

use bytes::Buf;

use crate::key::{KeySlice, KeyVec};

use super::Block;

/// Iterates on a block.
pub struct BlockIterator {
    /// The internal `Block`, wrapped by an `Arc`
    block: Arc<Block>,
    /// The current key, empty represents the iterator is invalid
    key: KeyVec,
    /// the current value range in the block.data, corresponds to the current key
    value_range: (usize, usize),
    /// Current index of the key-value pair, should be in range of [0, num_of_elements)
    idx: usize,
    /// The first key in the block
    first_key: KeyVec,
}

impl BlockIterator {
    fn new(block: Arc<Block>) -> Self {
        let mut cursor = Self {
            block,
            key: KeyVec::new(),
            value_range: (0, 0),
            idx: 0,
            first_key: KeyVec::new(),
        };
        // The first entry has zero overlap and can be read without a prefix.
        cursor.seek_to_first();
        cursor.first_key.set_from_slice(cursor.key.as_key_slice());
        cursor
    }

    fn seek_to(&mut self, idx: usize) {
        self.idx = idx;
        self.key.clear();
        let Some(&offset) = self.block.offsets.get(idx) else {
            self.value_range = (0, 0);
            return;
        };

        let mut entry = &self.block.data[usize::from(offset)..];
        let overlap = usize::from(entry.get_u16());
        let suffix_len = usize::from(entry.get_u16());
        self.key.append(&self.first_key.raw_ref()[..overlap]);
        self.key.append(&entry[..suffix_len]);
        entry.advance(suffix_len);

        let value_len = usize::from(entry.get_u16());
        let start = self.block.data.len() - entry.len();
        self.value_range = (start, start + value_len);
    }

    /// Creates a block iterator and seek to the first entry.
    pub fn create_and_seek_to_first(block: Arc<Block>) -> Self {
        Self::new(block)
    }

    /// Creates a block iterator and seek to the first key that >= `key`.
    pub fn create_and_seek_to_key(block: Arc<Block>, key: KeySlice) -> Self {
        let mut cursor = Self::new(block);
        cursor.seek_to_key(key);
        cursor
    }

    /// Returns the key of the current entry.
    pub fn key(&self) -> KeySlice<'_> {
        self.key.as_key_slice()
    }

    /// Returns the value of the current entry.
    pub fn value(&self) -> &[u8] {
        &self.block.data[self.value_range.0..self.value_range.1]
    }

    /// Returns true if the iterator is valid.
    /// Note: You may want to make use of `key`
    pub fn is_valid(&self) -> bool {
        !self.key.is_empty()
    }

    /// Seeks to the first key in the block.
    pub fn seek_to_first(&mut self) {
        self.seek_to(0);
    }

    /// Move to the next key in the block.
    pub fn next(&mut self) {
        if self.is_valid() {
            self.seek_to(self.idx + 1);
        }
    }

    /// Seek to the first key that >= `key`.
    /// Note: You should assume the key-value pairs in the block are sorted when being added by
    /// callers.
    pub fn seek_to_key(&mut self, key: KeySlice) {
        let mut left = 0;
        let mut right = self.block.offsets.len();
        // Keys before left are smaller; keys at or after right are >= target.
        while left < right {
            let mid = left + (right - left) / 2;
            self.seek_to(mid);
            if self.key() < key {
                left = mid + 1;
            } else {
                right = mid;
            }
        }
        self.seek_to(left);
    }
}
