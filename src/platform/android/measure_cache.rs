//! Fitting sizes Kotlin measured, kept so layout asks it once per distinct control. Bounded, so
//! a label that shows a clock cannot grow it for the life of the process, and emptied whenever
//! anything outside the key changes how text measures.

use std::collections::HashMap;
use std::hash::Hash;

/// Everything besides a control's own props that changes its measured size: density and font
/// scale bits, and the theme record's text key (locales, 12 or 24 hour clock, bold text).
pub(crate) type MeasureEnv = (u32, u32, u32);

/// Entries kept at most.
pub(crate) const CAPACITY: usize = 256;

/// Two generations: lookups promote into `current`, and when it fills, the older generation is
/// dropped whole. Entries used within the last `CAPACITY / 2` insertions always survive.
pub(crate) struct MeasureCache<K> {
    env: Option<MeasureEnv>,
    current: HashMap<K, (f32, f32)>,
    previous: HashMap<K, (f32, f32)>,
}

impl<K: Hash + Eq> MeasureCache<K> {
    pub(crate) fn new() -> Self {
        Self {
            env: None,
            current: HashMap::new(),
            previous: HashMap::new(),
        }
    }

    /// The size cached for `key` under `env`. A different `env` from the last call empties the
    /// cache first, since every size in it was measured under the old one.
    pub(crate) fn get(&mut self, env: MeasureEnv, key: K) -> Option<(f32, f32)> {
        if self.env != Some(env) {
            self.env = Some(env);
            self.current.clear();
            self.previous.clear();
            return None;
        }
        if let Some(size) = self.current.get(&key) {
            return Some(*size);
        }
        let size = self.previous.remove(&key)?;
        self.insert(key, size);
        Some(size)
    }

    /// Caches `size` for `key` under the env of the last [`Self::get`].
    pub(crate) fn insert(&mut self, key: K, size: (f32, f32)) {
        if self.current.len() >= CAPACITY / 2 {
            self.previous = std::mem::take(&mut self.current);
        }
        self.current.insert(key, size);
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.current.len() + self.previous.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENV: MeasureEnv = (1, 2, 3);

    #[test]
    fn a_label_that_changes_every_second_stays_within_capacity() {
        let mut cache = MeasureCache::new();
        for second in 0..86_400u32 {
            assert_eq!(cache.get(ENV, second), None);
            cache.insert(second, (10., 10.));
        }
        assert!(cache.len() <= CAPACITY, "{} entries", cache.len());
    }

    #[test]
    fn a_size_is_reused_under_the_same_env() {
        let mut cache = MeasureCache::new();
        assert_eq!(cache.get(ENV, "OK"), None);
        cache.insert("OK", (64., 40.));
        assert_eq!(cache.get(ENV, "OK"), Some((64., 40.)));
    }

    #[test]
    fn a_locale_or_clock_change_measures_again() {
        let mut cache = MeasureCache::new();
        assert_eq!(cache.get(ENV, "Dec 28"), None);
        cache.insert("Dec 28", (90., 40.));
        let german = (ENV.0, ENV.1, ENV.2 + 1);
        assert_eq!(cache.get(german, "Dec 28"), None);
        assert_eq!(cache.len(), 0);
    }

    #[test]
    fn a_density_or_font_scale_change_measures_again() {
        let mut cache = MeasureCache::new();
        assert_eq!(cache.get(ENV, 1), None);
        cache.insert(1, (90., 40.));
        assert_eq!(cache.get((ENV.0, 9, ENV.2), 1), None);
        cache.insert(1, (120., 52.));
        assert_eq!(cache.get((9, 9, ENV.2), 1), None);
    }

    #[test]
    fn an_entry_in_use_survives_many_others() {
        let mut cache = MeasureCache::new();
        assert_eq!(cache.get(ENV, u32::MAX), None);
        cache.insert(u32::MAX, (1., 1.));
        for other in 0..10 * CAPACITY as u32 {
            assert_eq!(cache.get(ENV, u32::MAX), Some((1., 1.)));
            if cache.get(ENV, other).is_none() {
                cache.insert(other, (2., 2.));
            }
        }
    }
}
