//! Chance, without a library: a small xorshift generator. Seeded, so tests always see the same.

pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }

    /// 0 up to (never quite) 1.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    pub fn chance(&mut self, p: f64) -> bool {
        self.next() < p
    }

    pub fn pick<'a, T>(&mut self, list: &'a [T]) -> &'a T {
        &list[(self.next() * list.len() as f64) as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_stays_in_range_and_spreads_out() {
        let mut r = Rng::new(3);
        let mut seen = [0; 4];
        for _ in 0..4000 {
            let v = r.next();
            assert!((0.0..1.0).contains(&v));
            seen[(v * 4.0) as usize] += 1;
        }
        assert!(seen.iter().all(|&n| n > 850), "{seen:?}");
    }
}
