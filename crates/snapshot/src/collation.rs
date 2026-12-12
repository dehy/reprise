// SPDX-License-Identifier: AGPL-3.0-or-later

//! MusicBrainz's collation (`COLLATE musicbrainz`): ICU's root order with
//! numbers compared by value and lowercase first.

use std::sync::LazyLock;

use icu_collator::options::CollatorOptions;
use icu_collator::preferences::{CollationCaseFirst, CollationNumericOrdering};
use icu_collator::{Collator, CollatorBorrowed, CollatorPreferences};

static COLLATOR: LazyLock<CollatorBorrowed<'static>> = LazyLock::new(|| {
    let mut prefs = CollatorPreferences::default();
    prefs.numeric_ordering = Some(CollationNumericOrdering::True);
    prefs.case_first = Some(CollationCaseFirst::Lower);
    // The root collation is compiled in: building it cannot fail.
    #[allow(clippy::expect_used)]
    Collator::try_new(prefs, CollatorOptions::default()).expect("compiled collation data")
});

/// The sort key of `s`: keys compared as bytes order their strings as
/// MusicBrainz does. Strings that collate as equal have equal keys.
pub fn sort_key(s: &str) -> Vec<u8> {
    let mut key = Vec::with_capacity(s.len() * 2);
    // Writing into a Vec cannot fail.
    let _ = COLLATOR.write_sort_key_to(s, &mut key);
    key
}

#[cfg(test)]
mod tests {
    use super::sort_key;

    #[test]
    fn sorts_like_musicbrainz() {
        let mut names = [
            "Series 21",
            "series 9",
            "Series 9",
            "Éclair",
            "eclair",
            "Zebra",
            "Series 100",
        ];
        names.sort_by_key(|n| sort_key(n));
        assert_eq!(
            names,
            [
                "eclair",
                "Éclair",
                "series 9",
                "Series 9",
                "Series 21",
                "Series 100",
                "Zebra"
            ]
        );
    }
}
