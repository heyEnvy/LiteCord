//! What LiteCord fetches from Discord when something on screen wants it
//! (games' names and icons, profiles). Drawing code, which only borrows the
//! app, notes a miss with [`Remote::want`] (or reads and notes in one go with
//! [`Remote::get_or_want`]). Once a frame the app sends for what was noted
//! ([`Remote::drain_wanted`]) and files the answers ([`Remote::insert`]).
//!
//! Each key is sent for once: one Discord doesn't answer stays unknown
//! instead of being asked for every frame. It's sent for again only once
//! [`Remote::forget`]-ten, trimmed away ([`Remote::trim`]) or cleared
//! (another account).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::Hash;

pub struct Remote<K, V> {
    known: HashMap<K, V>,
    /// The keys of `known` in the order their answers came, oldest first,
    /// for [`Remote::trim`].
    order: VecDeque<K>,
    /// Missed while drawing since the last [`Remote::drain_wanted`].
    wanted: RefCell<HashSet<K>>,
    /// Sent for, answered or not.
    asked: HashSet<K>,
}

impl<K, V> Default for Remote<K, V> {
    fn default() -> Self {
        Self { known: HashMap::new(), order: VecDeque::new(), wanted: RefCell::new(HashSet::new()), asked: HashSet::new() }
    }
}

impl<K: Copy + Eq + Hash, V> Remote<K, V> {
    /// What's known about `key` (nothing is sent for).
    pub fn get(&self, key: &K) -> Option<&V> {
        self.known.get(key)
    }

    /// Have `key` sent for at the next [`Remote::drain_wanted`], unless it's
    /// known or was sent for already.
    pub fn want(&self, key: &K) {
        if !self.known.contains_key(key) && !self.asked.contains(key) {
            self.wanted.borrow_mut().insert(*key);
        }
    }

    /// Everything known, in no order.
    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.known.iter()
    }

    /// Everything known, to change in place (in no order).
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&K, &mut V)> {
        self.known.iter_mut()
    }

    /// [`Remote::get`], and [`Remote::want`] it when it isn't known.
    pub fn get_or_want(&self, key: &K) -> Option<&V> {
        self.want(key);
        self.get(key)
    }

    /// The keys to send for now: missed since the last call and never sent
    /// for before. They count as sent from here on.
    pub fn drain_wanted(&mut self) -> Vec<K> {
        let wanted = std::mem::take(self.wanted.get_mut());
        wanted.into_iter().filter(|k| self.asked.insert(*k)).collect()
    }

    /// Discord's answer for `key` (or one put in its place); the one it
    /// replaces, if any.
    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        let old = self.known.insert(key, value);
        if old.is_none() {
            self.order.push_back(key);
        }
        old
    }

    /// Take `key`'s answer out. It still counts as sent for: it isn't asked
    /// for again (see [`Remote::forget`]).
    pub fn remove(&mut self, key: &K) -> Option<V> {
        let old = self.known.remove(key);
        if old.is_some() {
            self.order.retain(|k| k != key);
        }
        old
    }

    /// Drop `key` altogether: wanted again, it's sent for again (after a
    /// change Discord's next answer will show).
    pub fn forget(&mut self, key: &K) {
        self.remove(key);
        self.asked.remove(key);
    }

    /// Have `key` sent for again at the next [`Remote::drain_wanted`],
    /// keeping its answer until the new one comes (one on screen doesn't
    /// blank meanwhile).
    pub fn refresh(&mut self, key: &K) {
        self.asked.remove(key);
        self.wanted.get_mut().insert(*key);
    }

    /// Keep at most `limit` answers: the oldest go first, except those `keep`
    /// holds on to (on screen, which wouldn't ask for them again). One that
    /// went is sent for again when wanted.
    pub fn trim(&mut self, limit: usize, keep: impl Fn(&K) -> bool) {
        let mut turns = self.order.len();
        while self.known.len() > limit && turns > 0 {
            turns -= 1;
            let Some(key) = self.order.pop_front() else { break };
            if keep(&key) {
                self.order.push_back(key);
                continue;
            }
            self.known.remove(&key);
            self.asked.remove(&key);
        }
    }

    /// Forget everything (another account's session): what's wanted again is
    /// sent for again.
    pub fn clear(&mut self) {
        self.known.clear();
        self.order.clear();
        self.wanted.get_mut().clear();
        self.asked.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::Remote;

    #[test]
    fn a_miss_is_sent_for_once_and_the_answer_is_kept() {
        let mut games: Remote<u64, &str> = Remote::default();
        assert_eq!(games.get_or_want(&7), None);
        assert_eq!(games.get_or_want(&7), None);
        assert_eq!(games.get_or_want(&8), None);
        let mut sent = games.drain_wanted();
        sent.sort();
        assert_eq!(sent, [7, 8]);
        // Drawn again before the answer: not sent again.
        assert_eq!(games.get_or_want(&7), None);
        assert!(games.drain_wanted().is_empty());
        games.insert(7, "Minecraft");
        assert_eq!(games.get_or_want(&7), Some(&"Minecraft"));
        assert!(games.drain_wanted().is_empty());
    }

    #[test]
    fn an_unanswered_key_stays_unknown_until_cleared() {
        let mut games: Remote<u64, &str> = Remote::default();
        games.get_or_want(&9);
        assert_eq!(games.drain_wanted(), [9]);
        games.get_or_want(&9);
        assert!(games.drain_wanted().is_empty());
        games.clear();
        games.get_or_want(&9);
        assert_eq!(games.drain_wanted(), [9]);
    }

    #[test]
    fn get_alone_never_sends_for_anything() {
        let mut people: Remote<u64, &str> = Remote::default();
        assert_eq!(people.get(&5), None);
        assert!(people.drain_wanted().is_empty());
        people.want(&5);
        assert_eq!(people.drain_wanted(), [5]);
    }

    #[test]
    fn remove_keeps_it_sent_for_and_forget_has_it_sent_for_again() {
        let mut people: Remote<u64, &str> = Remote::default();
        people.want(&1);
        people.want(&2);
        people.drain_wanted();
        people.insert(1, "Ann");
        people.insert(2, "Bo");
        // A stand-in put in and taken out again (the profile editor's draft).
        assert_eq!(people.insert(1, "draft"), Some("Ann"));
        assert_eq!(people.insert(1, "Ann"), Some("draft"));
        assert_eq!(people.remove(&2), Some("Bo"));
        people.want(&2);
        assert!(people.drain_wanted().is_empty());
        // Saved: the next answer is wanted.
        people.forget(&1);
        assert_eq!(people.get(&1), None);
        people.want(&1);
        assert_eq!(people.drain_wanted(), [1]);
    }

    #[test]
    fn refresh_sends_again_and_keeps_the_answer_meanwhile() {
        let mut people: Remote<u64, &str> = Remote::default();
        people.want(&1);
        people.drain_wanted();
        people.insert(1, "Ann");
        people.refresh(&1);
        assert_eq!(people.get(&1), Some(&"Ann"));
        assert_eq!(people.drain_wanted(), [1]);
        assert!(people.drain_wanted().is_empty(), "once");
        people.insert(1, "Ann (new roles)");
        assert_eq!(people.get(&1), Some(&"Ann (new roles)"));
    }

    #[test]
    fn trim_drops_the_oldest_answers_but_not_the_kept_ones() {
        let mut people: Remote<u64, u64> = Remote::default();
        for id in 1..=5 {
            people.want(&id);
            people.drain_wanted();
            people.insert(id, id);
        }
        // 1 is on screen: kept although oldest.
        people.trim(3, |k| *k == 1);
        let mut left: Vec<u64> = (1..=5).filter(|id| people.get(id).is_some()).collect();
        left.sort();
        assert_eq!(left, [1, 4, 5]);
        // One that went is sent for again when wanted.
        people.want(&2);
        assert_eq!(people.drain_wanted(), [2]);
    }

    #[test]
    fn a_known_key_is_not_wanted_and_clear_forgets_answers() {
        let mut games: Remote<u64, &str> = Remote::default();
        games.insert(1, "Osu");
        assert_eq!(games.get_or_want(&1), Some(&"Osu"));
        assert!(games.drain_wanted().is_empty());
        games.clear();
        assert_eq!(games.get_or_want(&1), None);
        assert_eq!(games.drain_wanted(), [1]);
    }
}
