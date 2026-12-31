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

use anyhow::Result;

use super::SsTable;
use crate::{block::BlockIterator, iterators::StorageIterator, key::KeySlice};

/// An iterator over the contents of an SSTable.
pub struct SsTableIterator {
    table: Arc<SsTable>,
    blk_iter: Option<BlockIterator>,
    blk_idx: usize,
}

impl SsTableIterator {
    fn new(table: Arc<SsTable>) -> Self {
        Self {
            blk_idx: table.num_of_blocks(),
            blk_iter: None,
            table,
        }
    }

    /// None as a target means the first entry of this block.
    fn position(&mut self, idx: usize, target: Option<KeySlice<'_>>) -> Result<()> {
        if idx == self.blk_idx
            && let Some(iter) = &mut self.blk_iter
        {
            match target {
                Some(key) => iter.seek_to_key(key),
                None => iter.seek_to_first(),
            }
            return Ok(());
        }

        self.blk_iter = None;
        self.blk_idx = self.table.num_of_blocks();
        if idx == self.table.num_of_blocks() {
            return Ok(());
        }
        let block = self.table.read_block_cached(idx)?;
        self.blk_iter = Some(match target {
            Some(key) => BlockIterator::create_and_seek_to_key(block, key),
            None => BlockIterator::create_and_seek_to_first(block),
        });
        self.blk_idx = idx;
        Ok(())
    }

    /// Create a new iterator and seek to the first key-value pair in the first data block.
    pub fn create_and_seek_to_first(table: Arc<SsTable>) -> Result<Self> {
        let mut iter = Self::new(table);
        iter.seek_to_first()?;
        Ok(iter)
    }

    /// Seek to the first key-value pair in the first data block.
    pub fn seek_to_first(&mut self) -> Result<()> {
        self.position(0, None)
    }

    /// Create a new iterator and seek to the first key-value pair which >= `key`.
    pub fn create_and_seek_to_key(table: Arc<SsTable>, key: KeySlice) -> Result<Self> {
        let mut iter = Self::new(table);
        iter.seek_to_key(key)?;
        Ok(iter)
    }

    /// Seek to the first key-value pair which >= `key`.
    pub fn seek_to_key(&mut self, key: KeySlice) -> Result<()> {
        let idx = self.table.find_block_idx(key);
        self.position(idx, Some(key))
    }
}

impl StorageIterator for SsTableIterator {
    type KeyType<'a> = KeySlice<'a>;

    /// Return the `key` that's held by the underlying block iterator.
    fn key(&self) -> KeySlice<'_> {
        self.blk_iter
            .as_ref()
            .expect("key requires a valid cursor")
            .key()
    }

    /// Return the `value` that's held by the underlying block iterator.
    fn value(&self) -> &[u8] {
        self.blk_iter
            .as_ref()
            .expect("value requires a valid cursor")
            .value()
    }

    /// Return whether the current block iterator is valid or not.
    fn is_valid(&self) -> bool {
        self.blk_iter.as_ref().is_some_and(BlockIterator::is_valid)
    }

    /// Advance within this block or load the next block on demand.
    fn next(&mut self) -> Result<()> {
        let Some(iter) = &mut self.blk_iter else {
            return Ok(());
        };
        iter.next();
        if !iter.is_valid() {
            self.position(self.blk_idx + 1, None)?;
        }
        Ok(())
    }
}
