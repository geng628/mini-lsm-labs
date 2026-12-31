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

use std::cmp::Ordering;

use anyhow::Result;

use super::StorageIterator;

#[derive(Clone, Copy)]
enum Current {
    A,
    B,
    // A supplies the visible entry. Both inputs advance on the next call.
    Both,
    End,
}

/// Merges two iterators of different types into one. If the two iterators have the same key, only
/// produce the key once and prefer the entry from A.
pub struct TwoMergeIterator<A: StorageIterator, B: StorageIterator> {
    a: A,
    b: B,
    current: Current,
}

impl<
    A: 'static + StorageIterator,
    B: 'static + for<'a> StorageIterator<KeyType<'a> = A::KeyType<'a>>,
> TwoMergeIterator<A, B>
{
    pub fn create(a: A, b: B) -> Result<Self> {
        let current = Self::select(&a, &b);
        Ok(Self { a, b, current })
    }

    fn select(a: &A, b: &B) -> Current {
        match (a.is_valid(), b.is_valid()) {
            (false, false) => Current::End,
            (true, false) => Current::A,
            (false, true) => Current::B,
            (true, true) => match a.key().cmp(&b.key()) {
                Ordering::Less => Current::A,
                Ordering::Greater => Current::B,
                Ordering::Equal => Current::Both,
            },
        }
    }
}

impl<
    A: 'static + StorageIterator,
    B: 'static + for<'a> StorageIterator<KeyType<'a> = A::KeyType<'a>>,
> StorageIterator for TwoMergeIterator<A, B>
{
    type KeyType<'a> = A::KeyType<'a>;

    fn key(&self) -> Self::KeyType<'_> {
        match self.current {
            Current::A | Current::Both => self.a.key(),
            Current::B => self.b.key(),
            Current::End => panic!("key requires a valid cursor"),
        }
    }

    fn value(&self) -> &[u8] {
        match self.current {
            Current::A | Current::Both => self.a.value(),
            Current::B => self.b.value(),
            Current::End => panic!("value requires a valid cursor"),
        }
    }

    fn is_valid(&self) -> bool {
        !matches!(self.current, Current::End)
    }

    fn next(&mut self) -> Result<()> {
        // Leave the cursor invalid if either input fails partway through a step.
        match std::mem::replace(&mut self.current, Current::End) {
            Current::A => self.a.next()?,
            Current::B => self.b.next()?,
            Current::Both => {
                self.a.next()?;
                self.b.next()?;
            }
            Current::End => return Ok(()),
        }
        self.current = Self::select(&self.a, &self.b);
        Ok(())
    }

    fn num_active_iterators(&self) -> usize {
        self.a.num_active_iterators() + self.b.num_active_iterators()
    }
}
