use std::{ops::Bound::Unbounded, thread};

use anyhow::Result;
use mini_lsm_starter::{iterators::StorageIterator, mem_table::MemTable};

fn observe(stop: &[u8]) -> Result<String> {
    let table = MemTable::create(0);
    for (key, value) in [(b"A", b"1"), (b"C", b"3"), (b"E", b"5")] {
        table.put(key, value)?;
    }

    let mut iter = table.scan(Unbounded, Unbounded);
    let mut seen = String::new();
    let mut inserted = false;
    while iter.is_valid() {
        let key = iter.key().raw_ref();
        seen.push_str(std::str::from_utf8(key)?);
        if !inserted && key == stop {
            // The scoped writer finishes before the reader calls next().
            thread::scope(|scope| {
                scope
                    .spawn(|| -> Result<()> {
                        table.put(b"B", b"2")?;
                        table.put(b"D", b"4")
                    })
                    .join()
                    .expect("writer panicked")
            })?;
            inserted = true;
            seen.push('|');
        }
        iter.next()?;
    }
    assert!(inserted);
    assert_eq!(table.get(b"B").as_deref(), Some(&b"2"[..]));
    assert_eq!(table.get(b"D").as_deref(), Some(&b"4"[..]));
    Ok(seen)
}

fn main() -> Result<()> {
    for stop in [b"A", b"C"] {
        let mut counts = std::collections::BTreeMap::new();
        for _ in 0..100 {
            *counts.entry(observe(stop)?).or_insert(0) += 1;
        }
        println!(
            "Insert B,D after {}: {counts:?}",
            std::str::from_utf8(stop)?
        );
    }
    Ok(())
}
