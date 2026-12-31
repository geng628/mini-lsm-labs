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

#![allow(dead_code)] // TODO(you): remove this lint after implementing this mod

pub(crate) mod bloom;
mod builder;
mod iterator;

use std::fs::File;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result, ensure};
pub use builder::SsTableBuilder;
use bytes::{Buf, BufMut};
pub use iterator::SsTableIterator;

use crate::block::Block;
use crate::key::{KeyBytes, KeySlice};
use crate::lsm_storage::BlockCache;

use self::bloom::Bloom;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockMeta {
    /// Offset of this data block.
    pub offset: usize,
    /// The first key of the data block.
    pub first_key: KeyBytes,
    /// The last key of the data block.
    pub last_key: KeyBytes,
}

impl BlockMeta {
    /// Each record is offset:u32 followed by two u16-length-prefixed keys.
    pub fn encode_block_meta(block_meta: &[BlockMeta], buf: &mut Vec<u8>) {
        for meta in block_meta {
            buf.put_u32(u32::try_from(meta.offset).expect("SST offset exceeds u32"));
            for key in [&meta.first_key, &meta.last_key] {
                buf.put_u16(u16::try_from(key.len()).expect("SST key length exceeds u16"));
                buf.extend_from_slice(key.raw_ref());
            }
        }
    }

    pub fn decode_block_meta(buf: impl Buf) -> Vec<BlockMeta> {
        Self::try_decode(buf).expect("invalid SST metadata")
    }

    fn try_decode(mut buf: impl Buf) -> Result<Vec<BlockMeta>> {
        fn read_key(buf: &mut impl Buf) -> Result<KeyBytes> {
            ensure!(buf.remaining() >= 2, "missing SST key length");
            let len = usize::from(buf.get_u16());
            ensure!(len > 0 && len <= buf.remaining(), "invalid SST key length");
            Ok(KeyBytes::from_bytes(buf.copy_to_bytes(len)))
        }

        let mut result = Vec::new();
        while buf.has_remaining() {
            ensure!(buf.remaining() >= 4, "truncated SST block offset");
            result.push(Self {
                offset: buf.get_u32() as usize,
                first_key: read_key(&mut buf)?,
                last_key: read_key(&mut buf)?,
            });
        }
        Ok(result)
    }
}

/// A file object.
pub struct FileObject(Option<File>, u64);

impl FileObject {
    pub fn read(&self, offset: u64, len: u64) -> Result<Vec<u8>> {
        use std::os::unix::fs::FileExt;
        let mut data = vec![0; len as usize];
        self.0
            .as_ref()
            .unwrap()
            .read_exact_at(&mut data[..], offset)?;
        Ok(data)
    }

    pub fn size(&self) -> u64 {
        self.1
    }

    /// Create a new file object (day 2) and write the file to the disk (day 4).
    pub fn create(path: &Path, data: Vec<u8>) -> Result<Self> {
        std::fs::write(path, &data)?;
        File::open(path)?.sync_all()?;
        Ok(FileObject(
            Some(File::options().read(true).write(false).open(path)?),
            data.len() as u64,
        ))
    }

    pub fn open(path: &Path) -> Result<Self> {
        let file = File::options().read(true).write(false).open(path)?;
        let size = file.metadata()?.len();
        Ok(FileObject(Some(file), size))
    }
}

/// An SSTable.
pub struct SsTable {
    /// The actual storage unit of SsTable, the format is as above.
    pub(crate) file: FileObject,
    /// The meta blocks that hold info for data blocks.
    pub(crate) block_meta: Vec<BlockMeta>,
    /// The offset that indicates the start point of meta blocks in `file`.
    pub(crate) block_meta_offset: usize,
    id: usize,
    block_cache: Option<Arc<BlockCache>>,
    first_key: KeyBytes,
    last_key: KeyBytes,
    pub(crate) bloom: Option<Bloom>,
    /// The maximum timestamp stored in this SST, implemented in week 3.
    max_ts: u64,
}

impl SsTable {
    #[cfg(test)]
    pub(crate) fn open_for_test(file: FileObject) -> Result<Self> {
        Self::open(0, None, file)
    }

    /// Open SSTable from a file.
    pub fn open(id: usize, block_cache: Option<Arc<BlockCache>>, file: FileObject) -> Result<Self> {
        // Read the two trailer pointers before loading either variable-sized section.
        let bloom_end = file.size().checked_sub(4).context("missing Bloom offset")?;
        let bloom_start = u64::from(file.read(bloom_end, 4)?.as_slice().get_u32());
        ensure!(bloom_start < bloom_end, "invalid Bloom offset");
        let meta_end = bloom_start
            .checked_sub(4)
            .context("missing metadata offset")?;
        let meta_start = u64::from(file.read(meta_end, 4)?.as_slice().get_u32());
        ensure!(meta_start < meta_end, "invalid metadata offset");

        let metadata = file.read(meta_start, meta_end - meta_start)?;
        let block_meta = BlockMeta::try_decode(bytes::Bytes::from(metadata))?;
        let bloom = Bloom::decode(&file.read(bloom_start, bloom_end - bloom_start)?)?;
        Self::from_parts(
            id,
            block_cache,
            file,
            block_meta,
            meta_start as usize,
            bloom,
        )
    }

    fn from_parts(
        id: usize,
        block_cache: Option<Arc<BlockCache>>,
        file: FileObject,
        block_meta: Vec<BlockMeta>,
        block_meta_offset: usize,
        bloom: Bloom,
    ) -> Result<Self> {
        let first = block_meta.first().context("SST has no blocks")?;
        ensure!(first.offset == 0, "first block must start at zero");
        for (idx, meta) in block_meta.iter().enumerate() {
            ensure!(
                meta.offset < block_meta_offset && meta.first_key <= meta.last_key,
                "invalid block metadata at index {idx}"
            );
            if idx > 0 {
                let prev = &block_meta[idx - 1];
                ensure!(
                    prev.offset < meta.offset && prev.last_key <= meta.first_key,
                    "out-of-order block at index {idx}"
                );
            }
        }
        Ok(Self {
            first_key: first.first_key.clone(),
            last_key: block_meta
                .last()
                .context("missing final block")?
                .last_key
                .clone(),
            file,
            block_meta,
            block_meta_offset,
            id,
            block_cache,
            bloom: Some(bloom),
            max_ts: 0,
        })
    }

    /// Create a mock SST with only first key + last key metadata
    pub fn create_meta_only(
        id: usize,
        file_size: u64,
        first_key: KeyBytes,
        last_key: KeyBytes,
    ) -> Self {
        Self {
            file: FileObject(None, file_size),
            block_meta: vec![],
            block_meta_offset: 0,
            id,
            block_cache: None,
            first_key,
            last_key,
            bloom: None,
            max_ts: 0,
        }
    }

    /// Read a block from the disk.
    pub fn read_block(&self, block_idx: usize) -> Result<Arc<Block>> {
        let start = self
            .block_meta
            .get(block_idx)
            .context("block index out of range")?
            .offset;
        let end = self
            .block_meta
            .get(block_idx + 1)
            .map_or(self.block_meta_offset, |next| next.offset);
        let data = self.file.read(start as u64, (end - start) as u64)?;
        Ok(Arc::new(Block::decode(&data)))
    }

    /// Read a block from disk, with block cache. (Day 4)
    pub fn read_block_cached(&self, block_idx: usize) -> Result<Arc<Block>> {
        let Some(cache) = &self.block_cache else {
            return self.read_block(block_idx);
        };
        // Concurrent misses for the same SST block share one load.
        cache
            .try_get_with((self.id, block_idx), || self.read_block(block_idx))
            .map_err(anyhow::Error::msg)
    }

    /// First block whose last key is >= key, or num_of_blocks() past the end.
    pub fn find_block_idx(&self, key: KeySlice) -> usize {
        self.block_meta
            .partition_point(|meta| meta.last_key.as_key_slice() < key)
    }

    /// Get number of data blocks.
    pub fn num_of_blocks(&self) -> usize {
        self.block_meta.len()
    }

    pub fn first_key(&self) -> &KeyBytes {
        &self.first_key
    }

    pub fn last_key(&self) -> &KeyBytes {
        &self.last_key
    }

    pub fn table_size(&self) -> u64 {
        self.file.1
    }

    pub fn sst_id(&self) -> usize {
        self.id
    }

    pub fn max_ts(&self) -> u64 {
        self.max_ts
    }
}
