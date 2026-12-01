use std::{collections::HashSet, time::{Duration, Instant}};

/// An observation from the local camera, keyed by teammate ID.
#[derive(Default)]
pub struct VisibleHealth {
    previous: HashSet<u32>,
    confirmed: HashSet<u32>,
    observed_at: Option<Instant>,
}

impl VisibleHealth {
    const MAX_AGE: Duration = Duration::from_millis(400);

    pub fn observe(&mut self, now: Instant, visible: HashSet<u32>) {
        let continuous = self.observed_at.is_some_and(|at| now.duration_since(at) < Self::MAX_AGE);
        self.confirmed = if continuous {
            self.previous.intersection(&visible).copied().collect()
        } else {
            HashSet::new()
        };
        self.previous = visible;
        self.observed_at = Some(now);
    }

    pub fn hides(&self, id: u32, now: Instant) -> bool {
        self.observed_at.is_some_and(|at| now.duration_since(at) < Self::MAX_AGE)
            && self.confirmed.contains(&id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requires_two_frames_and_restores_each_teammate_independently() {
        let start = Instant::now();
        let mut visibility = VisibleHealth::default();
        visibility.observe(start, HashSet::from([1, 2]));
        assert!(!visibility.hides(1, start));
        let next = start + Duration::from_millis(200);
        visibility.observe(next, HashSet::from([1, 2]));
        assert!(visibility.hides(1, next) && visibility.hides(2, next));
        let pan_away = next + Duration::from_millis(200);
        visibility.observe(pan_away, HashSet::from([2]));
        assert!(!visibility.hides(1, pan_away));
        assert!(visibility.hides(2, pan_away));
        assert!(!visibility.hides(2, pan_away + Duration::from_millis(400)));
    }

    #[test]
    fn frames_across_an_overdue_gap_do_not_confirm_visibility() {
        let start = Instant::now();
        let mut visibility = VisibleHealth::default();
        visibility.observe(start, HashSet::from([1]));
        let next = start + Duration::from_millis(401);
        visibility.observe(next, HashSet::from([1]));
        assert!(!visibility.hides(1, next));
    }
}
