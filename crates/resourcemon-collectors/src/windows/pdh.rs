//! A safe wrapper for Performance Data Helper queries with wildcard counters.
#![allow(unsafe_code)]

use std::mem::size_of;

use windows::{
    Win32::{
        Foundation::ERROR_SUCCESS,
        System::Performance::{
            PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA, PDH_FMT, PDH_FMT_COUNTERVALUE_ITEM_W,
            PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA, PdhAddEnglishCounterW,
            PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
        },
    },
    core::{HSTRING, Owned, PCWSTR},
};

/// Without this, PDH cuts each instance off at 100%.
const PDH_FMT_NOCAP100: u32 = 0x8000;

/// More than any real machine needs; stops a corrupt size from exhausting memory.
const MAX_BUFFER_BYTES: u32 = 16 * 1024 * 1024;

pub struct Query {
    /// Closes the query, and every counter in it, when dropped.
    handle: Owned<PDH_HQUERY>,
    /// Reused between passes. Items, not bytes, so that it is aligned for them.
    buffer: Vec<PDH_FMT_COUNTERVALUE_ITEM_W>,
    name: String,
}

/// A counter in the query that made it.
pub struct Counter(PDH_HCOUNTER);

impl Query {
    pub fn open() -> Option<Self> {
        let mut handle = PDH_HQUERY::default();
        // SAFETY: a null source means live data, and `handle` outlives the call that writes it.
        let status = unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut handle) };
        (status == ERROR_SUCCESS.0).then(|| Self {
            // SAFETY: PDH just returned this handle and nothing else closes it.
            handle: unsafe { Owned::new(handle) },
            buffer: Vec::new(),
            name: String::new(),
        })
    }

    /// Adds a counter by its English path, whatever the display language.
    pub fn add(&self, path: &str) -> Option<Counter> {
        let mut counter = PDH_HCOUNTER::default();
        // SAFETY: the query is open, and the path and `counter` outlive the call.
        let status =
            unsafe { PdhAddEnglishCounterW(*self.handle, &HSTRING::from(path), 0, &mut counter) };
        if status != ERROR_SUCCESS.0 {
            tracing::warn!("counter {path} unavailable: {status:#x}");
            return None;
        }
        Some(Counter(counter))
    }

    /// Takes one reading of every counter. Rates need two.
    pub fn collect(&mut self) -> bool {
        // SAFETY: the query is open.
        unsafe { PdhCollectQueryData(*self.handle) == ERROR_SUCCESS.0 }
    }

    /// Visits each instance with a valid value. Returns whether any values were read.
    pub fn read(&mut self, counter: &Counter, visit: &mut dyn FnMut(&str, f64)) -> bool {
        let Some(count) = self.fill(counter) else {
            return false;
        };
        for item in &self.buffer[..count] {
            let status = item.FmtValue.CStatus;
            if status != PDH_CSTATUS_VALID_DATA && status != PDH_CSTATUS_NEW_DATA {
                continue;
            }
            // SAFETY: the query asked for doubles, so this is the field PDH wrote.
            let value = unsafe { item.FmtValue.Anonymous.doubleValue };
            if !value.is_finite() || item.szName.is_null() {
                continue;
            }
            // SAFETY: PDH points each name at a null-terminated string in `buffer`, which is not touched here.
            let name = unsafe { item.szName.as_wide() };
            self.name.clear();
            self.name.extend(
                char::decode_utf16(name.iter().copied())
                    .map(|unit| unit.unwrap_or(char::REPLACEMENT_CHARACTER)),
            );
            visit(&self.name, value);
        }
        true
    }

    /// Reads a counter's instances into the buffer and returns how many there are.
    fn fill(&mut self, counter: &Counter) -> Option<usize> {
        const ITEM: usize = size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
        // Instances can appear between asking for the size and reading, so allow a few attempts.
        for _ in 0..4 {
            let mut bytes = (self.buffer.len() * ITEM) as u32;
            let mut count = 0;
            let items = (bytes > 0).then_some(self.buffer.as_mut_ptr());
            // SAFETY: `items` is null with a zero size, or points to `bytes` writable, aligned bytes.
            let status = unsafe {
                PdhGetFormattedCounterArrayW(
                    counter.0,
                    PDH_FMT(PDH_FMT_DOUBLE.0 | PDH_FMT_NOCAP100),
                    &mut bytes,
                    &mut count,
                    items,
                )
            };
            if status == ERROR_SUCCESS.0 {
                let count = count as usize;
                return (count <= self.buffer.len()).then_some(count);
            }
            // PDH does not reliably report the size it needs into a buffer that is too small, so ask with none.
            if items.is_some() {
                self.buffer.clear();
                continue;
            }
            if status != PDH_MORE_DATA || bytes > MAX_BUFFER_BYTES {
                return None;
            }
            // Spare room, so that a few new instances do not force another resize.
            let items = (bytes as usize).div_ceil(ITEM) * 5 / 4;
            self.buffer.resize_with(items, Default::default);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_counter_every_machine_has() {
        let mut query = Query::open().unwrap();
        let counter = query.add(r"\System\Processes").unwrap();
        assert!(query.collect());
        let mut values = Vec::new();
        assert!(query.read(&counter, &mut |_, value| values.push(value)));
        assert_eq!(values.len(), 1);
        assert!(values[0] >= 1.0);
    }

    #[test]
    fn reads_wildcard_instances_with_names_and_reuses_the_buffer() {
        let mut query = Query::open().unwrap();
        let counter = query.add(r"\Process(*)\ID Process").unwrap();
        for _ in 0..3 {
            assert!(query.collect());
            let mut names = 0;
            let mut found = false;
            assert!(query.read(&counter, &mut |name, value| {
                names += usize::from(!name.is_empty());
                found |= value == f64::from(std::process::id());
            }));
            assert!(names > 1);
            assert!(found);
        }
    }

    #[test]
    fn unknown_counters_are_unavailable() {
        assert!(Query::open().unwrap().add(r"\No Such\Counter").is_none());
    }
}
