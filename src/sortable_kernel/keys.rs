//! Render keys: the Dioxus keys a sortable gives its rows must be unique, or
//! keyed diffing reuses the wrong row's state. Duplicates are a caller bug
//! (usually duplicate ids in server data), so debug builds panic with a clear
//! message; release builds log one warning and make the keys unique so the
//! app keeps running.
//!
//! The one way in is [`unique_render_keys`]; [`dedupe_keys`] is its pure,
//! build-independent core, tested directly.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};

/// Which sortable produced the keys, for the duplicate-key message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeySource {
    /// `SortableList` / `SortableGrid` `item_key`.
    ItemKey,
    /// `SortableCollection` `item_key`.
    Collection,
}

impl KeySource {
    /// The debug-build panic, naming the row (not the key: keys are often
    /// user data, and debug logs get shared too).
    fn panic_message(self, duplicate: &DuplicateKey) -> String {
        let row = duplicate.row;
        match self {
            Self::ItemKey => {
                format!("SortableList/Grid item_key returned a duplicate key for row {row}")
            }
            Self::Collection => {
                format!("SortableCollection render keys must be unique (row {row} repeats one)")
            }
        }
    }

    /// The release-build warning, naming only the row: keys are often user
    /// data (emails, usernames) that must not reach logs.
    fn warning(self, duplicate: &DuplicateKey) -> String {
        let row = duplicate.row;
        let component = match self {
            Self::ItemKey => "SortableList/Grid item_key",
            Self::Collection => "SortableCollection item_key",
        };
        format!(
            "{component} returned a key at row {row} that an earlier row already uses; \
             later duplicates were renamed to keep rows distinct"
        )
    }

    fn warned(self) -> &'static AtomicBool {
        static ITEM_KEY: AtomicBool = AtomicBool::new(false);
        static COLLECTION: AtomicBool = AtomicBool::new(false);
        match self {
            Self::ItemKey => &ITEM_KEY,
            Self::Collection => &COLLECTION,
        }
    }
}

/// The first row whose key an earlier row already used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DuplicateKey {
    pub(crate) row: usize,
    pub(crate) key: String,
}

/// `keys` with every later duplicate renamed `key~2`, `key~3`, ... (skipping
/// any name already taken), so the first occurrence keeps its key and the
/// result is the same for the same input. Also returns the first duplicate
/// found, if any.
pub(crate) fn dedupe_keys(mut keys: Vec<String>) -> (Vec<String>, Option<DuplicateKey>) {
    let mut taken: HashSet<String> = HashSet::with_capacity(keys.len());
    let mut duplicates = Vec::new();
    for (index, key) in keys.iter().enumerate() {
        if !taken.insert(key.clone()) {
            duplicates.push(index);
        }
    }
    let first_duplicate = duplicates.first().map(|&row| DuplicateKey {
        row,
        key: keys[row].clone(),
    });
    for index in duplicates {
        let base = std::mem::take(&mut keys[index]);
        let renamed = (2..)
            .map(|n| format!("{base}~{n}"))
            .find(|candidate| !taken.contains(candidate))
            .expect("an unbounded suffix range always finds a free key");
        taken.insert(renamed.clone());
        keys[index] = renamed;
    }
    (keys, first_duplicate)
}

/// Which build a duplicate is reported for: debug builds panic, release
/// builds warn and carry on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Build {
    Debug,
    Release,
}

const BUILD: Build = if cfg!(debug_assertions) {
    Build::Debug
} else {
    Build::Release
};

/// `keys`, guaranteed unique. A duplicate panics in debug builds; in release
/// builds it is logged once per [`KeySource`] and renamed by [`dedupe_keys`].
///
/// # Panics
/// In debug builds, when `keys` contains a duplicate.
pub(crate) fn unique_render_keys(keys: Vec<String>, source: KeySource) -> Vec<String> {
    unique_render_keys_in(BUILD, keys, source)
}

fn unique_render_keys_in(build: Build, keys: Vec<String>, source: KeySource) -> Vec<String> {
    let (keys, duplicate) = dedupe_keys(keys);
    if let Some(duplicate) = duplicate {
        if build == Build::Debug {
            panic!("{}", source.panic_message(&duplicate));
        }
        if !source.warned().swap(true, Ordering::Relaxed) {
            tracing::warn!("{}", source.warning(&duplicate));
        }
    }
    keys
}

/// Two `SortableCollection` items share an id. Debug builds panic; release
/// builds warn once and carry on (the kernel tracks items by id, so the later
/// item is skipped by live previews and multi-select batches).
///
/// # Panics
/// Always, in debug builds.
pub(crate) fn report_duplicate_item_ids() {
    report_duplicate_item_ids_in(BUILD);
}

fn report_duplicate_item_ids_in(build: Build) {
    const MESSAGE: &str = "SortableCollection item ids must be unique";
    if build == Build::Debug {
        panic!("{MESSAGE}");
    }
    static WARNED: AtomicBool = AtomicBool::new(false);
    if !WARNED.swap(true, Ordering::Relaxed) {
        tracing::warn!("{MESSAGE}; later duplicates are skipped by previews and selections");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owned(keys: &[&str]) -> Vec<String> {
        keys.iter().map(|key| (*key).to_owned()).collect()
    }

    fn duplicate_at(row: usize, key: &str) -> Option<DuplicateKey> {
        Some(DuplicateKey {
            row,
            key: key.to_owned(),
        })
    }

    #[test]
    fn the_release_warning_names_the_row_but_not_the_key() {
        let duplicate = DuplicateKey {
            row: 4,
            key: "ada@example.com".to_owned(),
        };
        for source in [KeySource::ItemKey, KeySource::Collection] {
            for message in [source.warning(&duplicate), source.panic_message(&duplicate)] {
                assert!(message.contains("row 4"), "{message}");
                assert!(!message.contains("ada@example.com"), "{message}");
            }
        }
    }

    #[test]
    fn unique_keys_pass_through_untouched() {
        assert_eq!(
            dedupe_keys(owned(&["a", "b", "c"])),
            (owned(&["a", "b", "c"]), None)
        );
        assert_eq!(dedupe_keys(Vec::new()), (Vec::new(), None));
    }

    #[test]
    fn later_duplicates_are_renamed_and_the_first_keeps_its_key() {
        assert_eq!(
            dedupe_keys(owned(&["a", "b", "a", "a"])),
            (owned(&["a", "b", "a~2", "a~3"]), duplicate_at(2, "a"))
        );
    }

    #[test]
    fn renaming_skips_names_other_rows_already_use() {
        // "a~2" is a real key, so the duplicate "a" must not take it.
        assert_eq!(
            dedupe_keys(owned(&["a", "a~2", "a"])),
            (owned(&["a", "a~2", "a~3"]), duplicate_at(2, "a"))
        );
    }

    #[test]
    #[should_panic(expected = "SortableList/Grid item_key returned a duplicate key for row 1")]
    fn debug_builds_fail_loudly_on_a_duplicate() {
        let _ = unique_render_keys_in(Build::Debug, owned(&["a", "a"]), KeySource::ItemKey);
    }

    #[test]
    fn release_builds_rename_a_duplicate_and_carry_on() {
        let keys =
            unique_render_keys_in(Build::Release, owned(&["a", "b", "a"]), KeySource::ItemKey);
        assert_eq!(keys, ["a", "b", "a~2"]);
        report_duplicate_item_ids_in(Build::Release);
    }
}
