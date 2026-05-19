use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct TokenBucket {
    capacity: u32,
    tokens: f64,
    refill_per_second: f64,
    last_refill: Option<Instant>,
    disabled: bool,
}

impl TokenBucket {
    pub fn new(capacity: u32, refill_per_minute: u32) -> Self {
        if capacity == 0 || refill_per_minute == 0 {
            return Self::disabled();
        }

        Self {
            capacity,
            tokens: f64::from(capacity),
            refill_per_second: f64::from(refill_per_minute) / 60.0,
            last_refill: None,
            disabled: false,
        }
    }

    pub fn disabled() -> Self {
        Self {
            capacity: 0,
            tokens: 0.0,
            refill_per_second: 0.0,
            last_refill: None,
            disabled: true,
        }
    }

    pub fn try_take(&mut self) -> bool {
        self.try_take_at(Instant::now())
    }

    pub fn try_take_at(&mut self, now: Instant) -> bool {
        if self.disabled {
            return true;
        }

        self.refill(now);

        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }

    fn refill(&mut self, now: Instant) {
        let Some(last_refill) = self.last_refill.replace(now) else {
            return;
        };

        let elapsed = now
            .checked_duration_since(last_refill)
            .unwrap_or(Duration::ZERO);
        let refill = elapsed.as_secs_f64() * self.refill_per_second;
        self.tokens = (self.tokens + refill).min(f64::from(self.capacity));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bucket_allows_capacity_then_rejects_until_refill() {
        let now = Instant::now();
        let mut bucket = TokenBucket::new(2, 60);

        assert!(bucket.try_take_at(now));
        assert!(bucket.try_take_at(now));
        assert!(!bucket.try_take_at(now));
        assert!(bucket.try_take_at(now + Duration::from_secs(1)));
    }

    #[test]
    fn disabled_bucket_never_rejects() {
        let now = Instant::now();
        let mut bucket = TokenBucket::disabled();

        for _ in 0..1000 {
            assert!(bucket.try_take_at(now));
        }
    }
}
