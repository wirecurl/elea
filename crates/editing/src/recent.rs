//! What takes a while to work out, kept for the few things it was last asked of.

use std::sync::{Arc, Mutex, PoisonError};

/// The last few answers, by what they are the answers to.
#[derive(Debug)]
pub struct Recent<K, V> {
    most: usize,
    /// The one asked for last at the end.
    known: Mutex<Vec<(K, Arc<V>)>>,
}

impl<K: PartialEq, V> Recent<K, V> {
    /// Keeps `most` of them.
    #[must_use]
    pub fn new(most: usize) -> Self {
        Self { most, known: Mutex::default() }
    }

    /// The answer to `key`, which `make` works out if it is not known.
    pub fn get<E>(&self, key: K, make: impl FnOnce(&K) -> Result<V, E>) -> Result<Arc<V>, E> {
        // Whoever else asks meanwhile most likely wants the same.
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        let found = known.iter().position(|(other, _)| *other == key).map(|index| known.remove(index).1);
        let answer = match found {
            Some(answer) => answer,
            None => Arc::new(make(&key)?),
        };
        if known.len() == self.most {
            known.remove(0);
        }
        known.push((key, Arc::clone(&answer)));
        Ok(answer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answers_asked_for_last_are_kept() {
        let recent = Recent::new(2);
        let tenfold = |key: &i32| Ok::<_, &str>(key * 10);
        let first = recent.get(1, tenfold).expect("an answer");
        assert_eq!(*first, 10);
        recent.get(2, tenfold).expect("an answer");
        assert!(Arc::ptr_eq(&first, &recent.get(1, |_| Err("unknown")).expect("known")));
        recent.get(3, tenfold).expect("an answer");
        assert_eq!(recent.get(2, |_| Err("unknown")), Err("unknown"), "it was asked for the longest ago");
        assert!(Arc::ptr_eq(&first, &recent.get(1, |_| Err("unknown")).expect("known")));
    }
}
